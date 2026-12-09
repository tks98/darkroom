//! Streaming strip-based stacking orchestrator (cross-platform wgpu GPU + Rayon CPU fallback).
//! Stores calibrated CFA frames in IEEE 754 f16 (2 B/px) for 2x denser RAM/GPU usage and
//! writes zero intermediate FITS files to disk.

use std::path::PathBuf;
use std::time::Instant;

use rayon::prelude::*;

use crate::calib::{debayer_rcd_band_f16, pack_cfa_f16, BayerPattern, CalibrationContext};
use crate::error::{Result, StageError};
use crate::fits::{read_fits, write_rgb_f32_fits, FitsHeader};
use crate::gpu::GpuStacker;
use crate::register::{
    choose_reference, compute_canvas, compute_wfwhm, filter_frames, register_frame, Canvas,
    Framing, Homography, RefIndex, Registration,
};
use crate::stars::{analyze_cfa, FrameMetrics};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interp {
    Bilinear = 0,
    Bicubic = 1,
}

pub struct StackConfig {
    pub subs: Vec<PathBuf>,
    pub out: PathBuf,
    pub dark: Option<PathBuf>,
    pub bias: Option<PathBuf>,
    pub flat: Option<PathBuf>,
    pub bayer_override: Option<BayerPattern>,
    pub framing: Framing,
    pub interp: Interp,
    pub keep_fwhm: f64,
    pub keep_round: f64,
    pub keep_bkg: f64,
    pub keep_stars: f64,
    pub sigma_low: f32,
    pub sigma_high: f32,
    pub cc_sigma: f32,
    pub force_cpu: bool,
    pub ram_budget_bytes: usize,
    pub mosaic: bool,
    pub focal: f64,
    pub pixel: f64,
}

pub struct StackSummary {
    pub total_subs: usize,
    pub registered: usize,
    pub stacked: usize,
    pub width: usize,
    pub height: usize,
    pub backend: String,
    pub streaming: bool,
    pub mean_rms_px: f64,
    pub pass1_secs: f64,
    pub register_secs: f64,
    pub stack_secs: f64,
    pub total_secs: f64,
}

#[inline]
fn catmull_rom_weights(t: f32) -> [f32; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        -0.5 * t3 + t2 - 0.5 * t,
        1.5 * t3 - 2.5 * t2 + 1.0,
        -1.5 * t3 + 2.0 * t2 + 0.5 * t,
        0.5 * t3 - 0.5 * t2,
    ]
}

/// Compute the source CFA row band `[band_y0 .. band_y0 + band_h)` needed to RCD-debayer
/// and bicubic-warp an output strip `[y0 .. y0 + strip_h)` under `h`, padded by ±6 rows.
pub fn source_band_for_strip(
    src_h: usize,
    canvas: Canvas,
    y0: usize,
    strip_h: usize,
    h: &Homography,
) -> (usize, usize) {
    let corners = [
        (canvas.ox as f64, (y0 as f64) + canvas.oy as f64),
        (
            (canvas.width.saturating_sub(1)) as f64 + canvas.ox as f64,
            (y0 as f64) + canvas.oy as f64,
        ),
        (
            canvas.ox as f64,
            (y0 + strip_h.saturating_sub(1)) as f64 + canvas.oy as f64,
        ),
        (
            (canvas.width.saturating_sub(1)) as f64 + canvas.ox as f64,
            (y0 + strip_h.saturating_sub(1)) as f64 + canvas.oy as f64,
        ),
    ];
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    for (rx, ry) in corners {
        if let Some((_, sy)) = h.apply(rx, ry) {
            y_min = y_min.min(sy);
            y_max = y_max.max(sy);
        }
    }
    if !y_min.is_finite() || !y_max.is_finite() {
        return (0, src_h);
    }
    let lo = (y_min.floor() as isize - 6).clamp(0, (src_h - 1) as isize) as usize;
    let hi = (y_max.ceil() as isize + 6).clamp(0, (src_h - 1) as isize) as usize;
    (lo, (hi.saturating_sub(lo)) + 1)
}

#[inline]
fn sample_rgb_band(
    rgb: &[[f32; 3]],
    x: isize,
    y: isize,
    w: usize,
    band_y0: usize,
    band_h: usize,
) -> [f32; 3] {
    let cx = x.clamp(0, (w - 1) as isize) as usize;
    let cy = (y - band_y0 as isize).clamp(0, (band_h - 1) as isize) as usize;
    rgb[cy * w + cx]
}

#[inline]
fn sample_warped_rgb_band(
    rgb: &[[f32; 3]],
    sx: f64,
    sy: f64,
    src_w: usize,
    src_h: usize,
    band_y0: usize,
    band_h: usize,
    interp: Interp,
) -> [f32; 3] {
    let x0 = sx.floor() as isize;
    let y0 = sy.floor() as isize;
    let fx = (sx - x0 as f64) as f32;
    let fy = (sy - y0 as f64) as f32;

    match interp {
        Interp::Bilinear => {
            let x1 = (x0 + 1).min((src_w - 1) as isize);
            let y1 = (y0 + 1).min((src_h - 1) as isize);
            let c00 = sample_rgb_band(rgb, x0, y0, src_w, band_y0, band_h);
            let c10 = sample_rgb_band(rgb, x1, y0, src_w, band_y0, band_h);
            let c01 = sample_rgb_band(rgb, x0, y1, src_w, band_y0, band_h);
            let c11 = sample_rgb_band(rgb, x1, y1, src_w, band_y0, band_h);
            let mut out = [0.0f32; 3];
            for ch in 0..3 {
                let top = c00[ch] * (1.0 - fx) + c10[ch] * fx;
                let bot = c01[ch] * (1.0 - fx) + c11[ch] * fx;
                out[ch] = top * (1.0 - fy) + bot * fy;
            }
            out
        }
        Interp::Bicubic => {
            let wx = catmull_rom_weights(fx);
            let wy = catmull_rom_weights(fy);
            let mut acc = [0.0f32; 3];
            let mut c_min = [f32::INFINITY; 3];
            let mut c_max = [f32::NEG_INFINITY; 3];
            for j in 0..4isize {
                let sy_i = (y0 + j - 1).clamp(0, (src_h - 1) as isize);
                let mut row_acc = [0.0f32; 3];
                for i in 0..4isize {
                    let sx_i = (x0 + i - 1).clamp(0, (src_w - 1) as isize);
                    let s = sample_rgb_band(rgb, sx_i, sy_i, src_w, band_y0, band_h);
                    if (i == 1 || i == 2) && (j == 1 || j == 2) {
                        for ch in 0..3 {
                            c_min[ch] = c_min[ch].min(s[ch]);
                            c_max[ch] = c_max[ch].max(s[ch]);
                        }
                    }
                    let wxi = wx[i as usize];
                    for ch in 0..3 {
                        row_acc[ch] += s[ch] * wxi;
                    }
                }
                let wyj = wy[j as usize];
                for ch in 0..3 {
                    acc[ch] += row_acc[ch] * wyj;
                }
            }
            let mut out = [0.0f32; 3];
            for ch in 0..3 {
                let hi = (c_max[ch] * 1.25).max(c_max[ch]);
                out[ch] = acc[ch].clamp(c_min[ch], hi);
            }
            out
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn cpu_stack_strip(
    frames_cfa: &[&[u16]],
    src_w: usize,
    src_h: usize,
    bayer: BayerPattern,
    interp: Interp,
    canvas: Canvas,
    y0: usize,
    homographies: &[Homography],
    scales: &[[f32; 3]],
    offsets: &[[f32; 3]],
    weights: &[f32],
    sigma_low: f32,
    sigma_high: f32,
    out_r: &mut [f32],
    out_g: &mut [f32],
    out_b: &mut [f32],
) {
    let n_frames = frames_cfa.len();
    let out_w = canvas.width;
    let strip_h = out_r.len() / out_w;
    let wf = (src_w - 1) as f64;
    let hf = (src_h - 1) as f64;

    let bands: Vec<(usize, usize, Vec<[f32; 3]>)> = (0..n_frames)
        .into_par_iter()
        .map(|f| {
            let (by0, bh) = source_band_for_strip(src_h, canvas, y0, strip_h, &homographies[f]);
            let rgb = debayer_rcd_band_f16(frames_cfa[f], src_w, src_h, by0, bh, bayer);
            (by0, bh, rgb)
        })
        .collect();

    out_r
        .par_chunks_mut(out_w)
        .zip(out_g.par_chunks_mut(out_w))
        .zip(out_b.par_chunks_mut(out_w))
        .enumerate()
        .for_each(|(dy, ((row_r, row_g), row_b))| {
            let ry = (y0 + dy) as f64 + canvas.oy as f64;
            let mut vals_r = Vec::with_capacity(n_frames);
            let mut vals_g = Vec::with_capacity(n_frames);
            let mut vals_b = Vec::with_capacity(n_frames);
            let mut vals_w = Vec::with_capacity(n_frames);

            for x in 0..out_w {
                let rx = x as f64 + canvas.ox as f64;
                vals_r.clear();
                vals_g.clear();
                vals_b.clear();
                vals_w.clear();

                for f in 0..n_frames {
                    let Some((sx, sy)) = homographies[f].apply(rx, ry) else {
                        continue;
                    };
                    if sx < 0.0 || sy < 0.0 || sx > wf || sy > hf {
                        continue;
                    }
                    let (by0, bh, ref rgb) = bands[f];
                    let c = sample_warped_rgb_band(rgb, sx, sy, src_w, src_h, by0, bh, interp);
                    vals_r.push(c[0] * scales[f][0] + offsets[f][0]);
                    vals_g.push(c[1] * scales[f][1] + offsets[f][1]);
                    vals_b.push(c[2] * scales[f][2] + offsets[f][2]);
                    vals_w.push(weights[f]);
                }

                row_r[x] = winsorized_weighted_mean(&vals_r, &vals_w, sigma_low, sigma_high);
                row_g[x] = winsorized_weighted_mean(&vals_g, &vals_w, sigma_low, sigma_high);
                row_b[x] = winsorized_weighted_mean(&vals_b, &vals_w, sigma_low, sigma_high);
            }
        });
}

fn winsorized_weighted_mean(vals: &[f32], weights: &[f32], sigma_low: f32, sigma_high: f32) -> f32 {
    let n = vals.len();
    if n == 0 {
        return 0.0;
    }
    if n <= 2 {
        let mut ws = 0.0f32;
        let mut vs = 0.0f32;
        for (&v, &w) in vals.iter().zip(weights.iter()) {
            vs += v * w;
            ws += w;
        }
        return if ws > 0.0 { vs / ws } else { 0.0 };
    }
    let inv_n = 1.0 / n as f32;
    let mut center = 0.0f32;
    let mut m2 = 0.0f32;
    for (k, &v) in vals.iter().enumerate() {
        let d = v - center;
        center += d / (k + 1) as f32;
        m2 += d * (v - center);
    }
    let mut sigma = (m2 * inv_n).max(0.0).sqrt();
    for _ in 0..10 {
        if sigma < 1e-7 {
            break;
        }
        let lo = center - 1.5 * sigma;
        let hi = center + 1.5 * sigma;
        let mut nc = 0.0f32;
        let mut nm2 = 0.0f32;
        for (k, &v) in vals.iter().enumerate() {
            let vc = v.clamp(lo, hi);
            let d = vc - nc;
            nc += d / (k + 1) as f32;
            nm2 += d * (vc - nc);
        }
        let ns = 1.134 * (nm2 * inv_n).max(0.0).sqrt();
        let conv = (ns - sigma).abs() <= 1e-5 * sigma.max(1e-6);
        center = nc;
        sigma = ns;
        if conv {
            break;
        }
    }
    if sigma < 1e-7 {
        return center;
    }
    let lo = center - sigma_low * sigma;
    let hi = center + sigma_high * sigma;
    let mut ws = 0.0f32;
    let mut vs = 0.0f32;
    for (&v, &w) in vals.iter().zip(weights.iter()) {
        if v >= lo && v <= hi {
            vs += v * w;
            ws += w;
        }
    }
    if ws > 0.0 { vs / ws } else { center }
}

pub fn run_stack<F: FnMut(&str)>(cfg: &StackConfig, mut log: F) -> Result<StackSummary> {
    let t_total = Instant::now();
    if cfg.subs.is_empty() {
        return Err(StageError::new("no subs provided"));
    }

    let first = read_fits(&cfg.subs[0])?;
    let w = first.header.width;
    let h = first.header.height;
    if first.header.channels != 1 {
        return Err(StageError::new(format!(
            "{}: expected 2D raw CFA light frame, got {} channels",
            cfg.subs[0].display(),
            first.header.channels
        )));
    }
    let bayer = cfg
        .bayer_override
        .or_else(|| first.header.get_str("BAYERPAT").and_then(BayerPattern::parse))
        .ok_or_else(|| {
            StageError::new(format!(
                "{}: missing or unsupported BAYERPAT header (expected RGGB/GRBG/GBRG/BGGR)",
                cfg.subs[0].display()
            ))
        })?;
    let ref_header: FitsHeader = first.header.clone();

    let dark_data = match &cfg.dark {
        Some(p) => Some(read_fits(p)?.data),
        None => None,
    };
    let bias_data = match &cfg.bias {
        Some(p) => Some(read_fits(p)?.data),
        None => None,
    };
    let flat_data = match &cfg.flat {
        Some(p) => Some(read_fits(p)?.data),
        None => None,
    };
    let calib = CalibrationContext::new(w, h, bayer, dark_data, bias_data, flat_data, cfg.cc_sigma)?;
    log(&format!(
        "stack: {} subs, {w}x{h} {:?}, {} hot/cold dark pixels flagged",
        cfg.subs.len(),
        bayer,
        calib.bad_pixels.len()
    ));

    // Decide whether all calibrated f16 CFA frames fit in RAM budget (2 B/px)
    let per_frame_bytes = w * h * 2;
    let total_cfa_bytes = per_frame_bytes.saturating_mul(cfg.subs.len());
    let cache_in_ram = total_cfa_bytes <= cfg.ram_budget_bytes;

    // Pass 1: parallel read + calibrate + star detection (+ optional f16 CFA cache)
    let t_p1 = Instant::now();
    let pass1: Vec<Result<(FrameMetrics, Option<Vec<u16>>)>> = cfg
        .subs
        .par_iter()
        .map(|path| {
            let mut img = read_fits(path)?;
            if img.header.width != w || img.header.height != h || img.header.channels != 1 {
                return Err(StageError::new(format!(
                    "{}: frame size {}x{}x{} does not match {}x{}x1",
                    path.display(),
                    img.header.width,
                    img.header.height,
                    img.header.channels,
                    w,
                    h
                )));
            }
            calib.calibrate_cfa(&mut img.data);
            let m = analyze_cfa(&img.data, w, h, bayer, 200);
            let cached = if cache_in_ram {
                Some(pack_cfa_f16(&img.data))
            } else {
                None
            };
            Ok((m, cached))
        })
        .collect();

    let mut metrics = Vec::with_capacity(cfg.subs.len());
    let mut cached_cfa: Vec<Option<Vec<u16>>> = Vec::with_capacity(cfg.subs.len());
    for res in pass1 {
        let (m, c) = res?;
        metrics.push(m);
        cached_cfa.push(c);
    }
    compute_wfwhm(&mut metrics);
    let pass1_secs = t_p1.elapsed().as_secs_f64();
    log(&format!(
        "pass 1 (read+calibrate+stars): {:.2}s ({})",
        pass1_secs,
        if cache_in_ram {
            format!("cached {:.2} GB f16 CFA in RAM", total_cfa_bytes as f64 / 1e9)
        } else {
            "streaming mode".to_string()
        }
    ));

    // Pass 2: registration against best reference frame (or per-frame WCS plate solve for mosaics)
    let t_reg = Instant::now();
    let ref_idx_num = choose_reference(&metrics);
    let mut mosaic_wcs: Option<crate::color::TanWcs> = None;

    let regs: Vec<Option<Registration>> = if cfg.mosaic {
        let frames_pts = crate::mosaic::read_frames(&cfg.subs, None);
        if frames_pts.is_empty() {
            return Err(StageError::new(
                "mosaic: subs have no RA/DEC headers; cannot plate-solve mosaic frames",
            ));
        }
        let pts: Vec<(f64, f64)> = frames_pts.iter().map(|f| (f.ra, f.dec)).collect();
        let (cra, cdec) = crate::mosaic::mean_pointing(&pts);
        let scale_deg = crate::mosaic::scale_arcsec(cfg.focal, cfg.pixel) / 3600.0;
        let frame_rad = 0.5 * (w as f64).hypot(h as f64) * scale_deg;
        let max_sep = pts
            .iter()
            .map(|&(r, d)| crate::mosaic::separation_deg(r, d, cra, cdec))
            .fold(0.0f64, f64::max);
        let total_rad = (max_sep + frame_rad + 0.5).clamp(1.0, 20.0);
        log(&format!(
            "mosaic: fetching Gaia XP catalogue (center RA {cra:.3}, Dec {cdec:+.3}, radius {total_rad:.2} deg)"
        ));
        let store = crate::gaia_xp::Store::new(None);
        store.ensure(cra, cdec, total_rad, &mut log)?;
        let cat = store.query_disc(cra, cdec, total_rad)?;

        // Unified tangent-plane WCS centered at mosaic mean pointing (north up, east left)
        let ref_wcs = crate::color::TanWcs {
            crval1: cra,
            crval2: cdec,
            crpix1: (w as f64) * 0.5 + 0.5,
            crpix2: (h as f64) * 0.5 + 0.5,
            cd: [[-scale_deg, 0.0], [0.0, scale_deg]],
        };
        mosaic_wcs = Some(ref_wcs);

        let wf = (w - 1) as f64;
        let hf = (h - 1) as f64;
        let sample_pts = [
            (0.0, 0.0), (wf, 0.0), (0.0, hf), (wf, hf),
            (wf * 0.5, 0.0), (wf * 0.5, hf), (0.0, hf * 0.5), (wf, hf * 0.5),
            (wf * 0.5, hf * 0.5),
        ];

        cfg.subs
            .par_iter()
            .enumerate()
            .map(|(i, path)| {
                let hdr = crate::fits::read_header(path).ok()?;
                let ra0 = hdr.get_f64("RA")?;
                let dec0 = hdr.get_f64("DEC")?;
                let xy: Vec<(f64, f64)> = metrics[i].stars.iter().map(|s| (s.x, s.y)).collect();
                let (fwcs, inliers, rms_px) =
                    crate::color::plate_solve(&xy, &cat, ra0, dec0, w, h, cfg.focal, cfg.pixel)
                        .ok()?;
                let mut pairs = Vec::with_capacity(sample_pts.len());
                for &(sx, sy) in &sample_pts {
                    let (ra, dec) = fwcs.pixel_to_sky(sx, sy);
                    let (rx, ry) = ref_wcs.sky_to_pixel(ra, dec)?;
                    pairs.push((rx, ry, sx, sy));
                }
                let ref_to_src = crate::register::fit_homography(&pairs)?;
                let src_to_ref = ref_to_src.invert()?;
                Some(Registration {
                    ref_to_src,
                    src_to_ref,
                    inliers,
                    rms_px,
                })
            })
            .collect()
    } else {
        let ref_index = RefIndex::new(&metrics[ref_idx_num].stars);
        metrics
            .par_iter()
            .enumerate()
            .map(|(i, m)| {
                if i == ref_idx_num {
                    Some(Registration {
                        ref_to_src: Homography::identity(),
                        src_to_ref: Homography::identity(),
                        inliers: m.nbstars,
                        rms_px: 0.0,
                    })
                } else {
                    register_frame(&ref_index, &m.stars)
                }
            })
            .collect()
    };

    let reg_indices: Vec<usize> = regs
        .iter()
        .enumerate()
        .filter_map(|(i, r)| r.as_ref().map(|_| i))
        .collect();
    if reg_indices.is_empty() {
        return Err(StageError::new("no frames could be registered"));
    }

    let kept_indices = filter_frames(
        &reg_indices,
        &metrics,
        cfg.keep_fwhm,
        cfg.keep_round,
        cfg.keep_bkg,
        cfg.keep_stars,
    );
    if kept_indices.is_empty() {
        return Err(StageError::new(
            "all registered frames were rejected by quality filters",
        ));
    }

    let mean_rms_px = kept_indices
        .iter()
        .map(|&i| regs[i].as_ref().unwrap().rms_px)
        .sum::<f64>()
        / kept_indices.len() as f64;
    let register_secs = t_reg.elapsed().as_secs_f64();
    log(&format!(
        "register: {}/{} registered, {} kept (ref #{}, mean RMS {:.3} px) in {:.2}s",
        reg_indices.len(),
        cfg.subs.len(),
        kept_indices.len(),
        ref_idx_num,
        mean_rms_px,
        register_secs
    ));

    let kept_regs: Vec<&Registration> = kept_indices
        .iter()
        .map(|&i| regs[i].as_ref().unwrap())
        .collect();
    let canvas = compute_canvas(w, h, &kept_regs, cfg.framing);
    log(&format!(
        "canvas: {}x{} (offset {}, {}) framing {:?}",
        canvas.width, canvas.height, canvas.ox, canvas.oy, cfg.framing
    ));

    // Per-channel add+scale normalization relative to reference frame + wFWHM weights
    let ref_med = metrics[ref_idx_num].rgb_median;
    let ref_mad = metrics[ref_idx_num].rgb_mad;
    let mut homographies = Vec::with_capacity(kept_indices.len());
    let mut scales = Vec::with_capacity(kept_indices.len());
    let mut offsets = Vec::with_capacity(kept_indices.len());
    let mut weights = Vec::with_capacity(kept_indices.len());
    for &i in &kept_indices {
        homographies.push(regs[i].as_ref().unwrap().ref_to_src);
        let m = &metrics[i];
        let mut sc = [1.0f32; 3];
        let mut of = [0.0f32; 3];
        for c in 0..3 {
            let s = (ref_mad[c] / m.rgb_mad[c].max(1e-6)).clamp(0.5, 2.0);
            sc[c] = s;
            of[c] = ref_med[c] - m.rgb_median[c] * s;
        }
        scales.push(sc);
        offsets.push(of);
        weights.push((1.0 / m.wfwhm.max(0.5).powi(2)) as f32);
    }

    // Collect kept f16 CFA frames (dropping unkept frames to free RAM!)
    let mut kept_cfa: Vec<Vec<u16>> = Vec::with_capacity(kept_indices.len());
    if cache_in_ram {
        for &i in &kept_indices {
            if let Some(buf) = cached_cfa[i].take() {
                kept_cfa.push(buf);
            }
        }
        drop(cached_cfa);
    } else {
        kept_cfa = kept_indices
            .par_iter()
            .map(|&i| -> Result<Vec<u16>> {
                let mut img = read_fits(&cfg.subs[i])?;
                calib.calibrate_cfa(&mut img.data);
                Ok(pack_cfa_f16(&img.data))
            })
            .collect::<Result<Vec<_>>>()?;
    }

    // Pass 3: GPU (wgpu) or Rayon CPU strip stacking
    let t_stack = Instant::now();
    let gpu = if cfg.force_cpu {
        None
    } else {
        match GpuStacker::try_new() {
            Ok(g) => Some(g),
            Err(e) => {
                log(&format!("stack: GPU unavailable ({e}); falling back to Rayon CPU"));
                None
            }
        }
    };

    let (backend, mut out_r, mut out_g, mut out_b) = if let Some(gpu) = gpu {
        let label = gpu.label();
        log(&format!("stack: {label} backend"));
        let bufs = gpu.upload_frames(&kept_cfa);
        drop(kept_cfa);
        let (r, g, b) = gpu.stack_all_strips(
            &bufs,
            w,
            h,
            bayer,
            cfg.interp,
            canvas,
            &homographies,
            &scales,
            &offsets,
            &weights,
            cfg.sigma_low,
            cfg.sigma_high,
        )?;
        (label, r, g, b)
    } else {
        log("stack: Rayon CPU backend");
        let npix = canvas.width * canvas.height;
        let mut r = vec![0.0f32; npix];
        let mut g = vec![0.0f32; npix];
        let mut b = vec![0.0f32; npix];
        let refs: Vec<&[u16]> = kept_cfa.iter().map(|v| v.as_slice()).collect();
        let strip_h_max = 128usize.min(canvas.height);
        let mut y0 = 0usize;
        while y0 < canvas.height {
            let sh = strip_h_max.min(canvas.height - y0);
            let off = y0 * canvas.width;
            let len = sh * canvas.width;
            cpu_stack_strip(
                &refs,
                w,
                h,
                bayer,
                cfg.interp,
                canvas,
                y0,
                &homographies,
                &scales,
                &offsets,
                &weights,
                cfg.sigma_low,
                cfg.sigma_high,
                &mut r[off..off + len],
                &mut g[off..off + len],
                &mut b[off..off + len],
            );
            y0 += sh;
        }
        ("Rayon CPU".to_string(), r, g, b)
    };

    // Output normalization matching Siril `-output_norm`: rescale [min, max] of populated
    // pixels into [0, 1] so downstream BGE / SPCC / stretch see the exact same dynamic range.
    let out_npix = canvas.width * canvas.height;
    let (min_val, max_val) = (0..out_npix)
        .into_par_iter()
        .map(|i| {
            let (r, g, b) = (out_r[i], out_g[i], out_b[i]);
            if r == 0.0 && g == 0.0 && b == 0.0 {
                (f32::INFINITY, f32::NEG_INFINITY)
            } else {
                (r.min(g).min(b), r.max(g).max(b))
            }
        })
        .reduce(
            || (f32::INFINITY, f32::NEG_INFINITY),
            |(a_lo, a_hi), (b_lo, b_hi)| (a_lo.min(b_lo), a_hi.max(b_hi)),
        );
    if min_val.is_finite() && max_val.is_finite() && max_val > min_val {
        let inv = 1.0 / (max_val - min_val);
        out_r
            .par_iter_mut()
            .zip(out_g.par_iter_mut())
            .zip(out_b.par_iter_mut())
            .for_each(|((r, g), b)| {
                if *r == 0.0 && *g == 0.0 && *b == 0.0 {
                    return;
                }
                *r = ((*r - min_val) * inv).clamp(0.0, 1.0);
                *g = ((*g - min_val) * inv).clamp(0.0, 1.0);
                *b = ((*b - min_val) * inv).clamp(0.0, 1.0);
            });
    } else {
        out_r.par_iter_mut().for_each(|v| *v = v.clamp(0.0, 1.0));
        out_g.par_iter_mut().for_each(|v| *v = v.clamp(0.0, 1.0));
        out_b.par_iter_mut().for_each(|v| *v = v.clamp(0.0, 1.0));
    }

    let stack_secs = t_stack.elapsed().as_secs_f64();
    log(&format!("stack phase done in {:.2}s", stack_secs));

    let mut out_hdr = ref_header.clone();
    if let Some(mwcs) = mosaic_wcs {
        out_hdr.set_str("CTYPE1", "RA---TAN");
        out_hdr.set_str("CTYPE2", "DEC--TAN");
        out_hdr.set_f64("EQUINOX", 2000.0);
        out_hdr.set_f64("CRVAL1", mwcs.crval1);
        out_hdr.set_f64("CRVAL2", mwcs.crval2);
        out_hdr.set_f64("CRPIX1", mwcs.crpix1 - canvas.ox as f64);
        out_hdr.set_f64("CRPIX2", mwcs.crpix2 - canvas.oy as f64);
        out_hdr.set_f64("CD1_1", mwcs.cd[0][0]);
        out_hdr.set_f64("CD1_2", mwcs.cd[0][1]);
        out_hdr.set_f64("CD2_1", mwcs.cd[1][0]);
        out_hdr.set_f64("CD2_2", mwcs.cd[1][1]);
        out_hdr.set_f64("RA", mwcs.crval1);
        out_hdr.set_f64("DEC", mwcs.crval2);
    }

    write_rgb_f32_fits(
        &cfg.out,
        canvas.width,
        canvas.height,
        &out_r,
        &out_g,
        &out_b,
        Some(&out_hdr),
        Some(kept_indices.len()),
        &[format!(
            "darkroom v2 stack ({backend}, {} of {} frames, 2-pass RCD, Winsorized)",
            kept_indices.len(),
            cfg.subs.len()
        )],
    )?;

    let total_secs = t_total.elapsed().as_secs_f64();
    Ok(StackSummary {
        total_subs: cfg.subs.len(),
        registered: reg_indices.len(),
        stacked: kept_indices.len(),
        width: canvas.width,
        height: canvas.height,
        backend,
        streaming: !cache_in_ram,
        mean_rms_px,
        pass1_secs,
        register_secs,
        stack_secs,
        total_secs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgpu_and_cpu_stack_match_on_synthetic_frames() {
        // Synthetic 64x64 GRBG Bayer frames with a bright star + sky
        let w = 64;
        let h = 64;
        let bayer = BayerPattern::Grbg;
        let mut frames = Vec::new();
        for f in 0..5 {
            let mut cfa = vec![0.05f32; w * h];
            for y in 0..h {
                for x in 0..w {
                    let dx = x as f32 - 32.0;
                    let dy = y as f32 - 32.0;
                    let star = 0.4 * (-(dx * dx + dy * dy) / 6.0).exp();
                    cfa[y * w + x] = 0.05 + star + 0.001 * (f as f32);
                }
            }
            frames.push(pack_cfa_f16(&cfa));
        }
        let canvas = Canvas { ox: 0, oy: 0, width: w, height: h };
        let homs = vec![Homography::identity(); 5];
        let scales = vec![[1.0f32; 3]; 5];
        let offsets = vec![[0.0f32; 3]; 5];
        let weights = vec![1.0f32; 5];

        let mut cr = vec![0.0f32; w * h];
        let mut cg = vec![0.0f32; w * h];
        let mut cb = vec![0.0f32; w * h];
        let refs: Vec<&[u16]> = frames.iter().map(|v| v.as_slice()).collect();
        cpu_stack_strip(
            &refs, w, h, bayer, Interp::Bicubic, canvas, 0, &homs, &scales, &offsets, &weights,
            3.0, 3.0, &mut cr, &mut cg, &mut cb,
        );

        if let Ok(gpu) = GpuStacker::try_new() {
            let bufs = gpu.upload_frames(&frames);
            let (gr, gg, gb) = gpu
                .stack_all_strips(
                    &bufs, w, h, bayer, Interp::Bicubic, canvas, &homs, &scales, &offsets,
                    &weights, 3.0, 3.0,
                )
                .unwrap();
            let mut max_diff = 0.0f32;
            for i in 0..w * h {
                max_diff = max_diff
                    .max((cr[i] - gr[i]).abs())
                    .max((cg[i] - gg[i]).abs())
                    .max((cb[i] - gb[i]).abs());
            }
            assert!(max_diff < 1e-4, "wgpu vs CPU max_diff = {max_diff}");
        }
    }
}

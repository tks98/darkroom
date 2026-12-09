//! Streaming strip-based stacking orchestrator (Metal GPU on macOS, Rayon CPU fallback).
//! Stores calibrated CFA frames in IEEE 754 f16 (2 B/px) for 2x denser RAM/GPU usage and
//! writes zero intermediate FITS files to disk.

use std::path::PathBuf;
use std::time::Instant;

use rayon::prelude::*;

use crate::calib::{debayer_rcd_band_f16, pack_cfa_f16, BayerPattern, CalibrationContext};
use crate::fits::{read_fits, write_rgb_f32_fits, FitsHeader};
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

impl Interp {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "bilinear" | "linear" => Some(Self::Bilinear),
            "bicubic" | "cubic" => Some(Self::Bicubic),
            _ => None,
        }
    }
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
    pub json_stats: Option<PathBuf>,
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

impl StackSummary {
    pub fn to_json(&self) -> String {
        let escaped_backend = self.backend.replace('\\', "\\\\").replace('"', "\\\"");
        format!(
            "{{\n  \"total_subs\": {},\n  \"registered\": {},\n  \"stacked\": {},\n  \"width\": {},\n  \"height\": {},\n  \"backend\": \"{}\",\n  \"streaming\": {},\n  \"mean_rms_px\": {:.6},\n  \"pass1_secs\": {:.6},\n  \"register_secs\": {:.6},\n  \"stack_secs\": {:.6},\n  \"total_secs\": {:.6},\n  \"temp_disk_bytes\": 0\n}}\n",
            self.total_subs,
            self.registered,
            self.stacked,
            self.width,
            self.height,
            escaped_backend,
            self.streaming,
            self.mean_rms_px,
            self.pass1_secs,
            self.register_secs,
            self.stack_secs,
            self.total_secs,
        )
    }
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
        ((canvas.width.saturating_sub(1)) as f64 + canvas.ox as f64, (y0 as f64) + canvas.oy as f64),
        (canvas.ox as f64, (y0 + strip_h.saturating_sub(1)) as f64 + canvas.oy as f64),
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
fn sample_rgb_band(rgb: &[[f32; 3]], x: isize, y: isize, w: usize, band_y0: usize, band_h: usize) -> [f32; 3] {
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

    // Pre-debayer each frame's source band with 2-pass RCD in parallel across frames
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
            let ry = (y0 + dy) as f64 + (canvas.oy as f64);
            let mut vals_r = Vec::with_capacity(n_frames);
            let mut vals_g = Vec::with_capacity(n_frames);
            let mut vals_b = Vec::with_capacity(n_frames);
            let mut ws = Vec::with_capacity(n_frames);

            for gx in 0..out_w {
                let rx = (gx as f64) + (canvas.ox as f64);
                vals_r.clear();
                vals_g.clear();
                vals_b.clear();
                ws.clear();

                for f in 0..n_frames {
                    let Some((sx, sy)) = homographies[f].apply(rx, ry) else {
                        continue;
                    };
                    if sx < 0.0 || sy < 0.0 || sx > wf || sy > hf {
                        continue;
                    }
                    let (by0, bh, ref rgb_band) = bands[f];
                    let mut rgb = sample_warped_rgb_band(
                        rgb_band, sx, sy, src_w, src_h, by0, bh, interp,
                    );
                    for ch in 0..3 {
                        rgb[ch] = rgb[ch] * scales[f][ch] + offsets[f][ch];
                    }
                    vals_r.push(rgb[0]);
                    vals_g.push(rgb[1]);
                    vals_b.push(rgb[2]);
                    ws.push(weights[f]);
                }

                row_r[gx] = winsorized_weighted_mean(&vals_r, &ws, sigma_low, sigma_high);
                row_g[gx] = winsorized_weighted_mean(&vals_g, &ws, sigma_low, sigma_high);
                row_b[gx] = winsorized_weighted_mean(&vals_b, &ws, sigma_low, sigma_high);
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn cpu_stack_all_streaming<F>(
    n_frames: usize,
    mut load_frame: F,
    src_w: usize,
    src_h: usize,
    bayer: BayerPattern,
    interp: Interp,
    canvas: Canvas,
    max_strip_h: usize,
    homographies: &[Homography],
    scales: &[[f32; 3]],
    offsets: &[[f32; 3]],
    weights: &[f32],
    sigma_low: f32,
    sigma_high: f32,
    out_r: &mut [f32],
    out_g: &mut [f32],
    out_b: &mut [f32],
) -> Result<(), String>
where
    F: FnMut(usize) -> Result<Vec<u16>, String>,
{
    let out_w = canvas.width;
    let wf = (src_w - 1) as f64;
    let hf = (src_h - 1) as f64;
    let max_pixels = max_strip_h * out_w;
    let mut strip_all: Vec<[f32; 4]> = vec![[0.0; 4]; n_frames * max_pixels];

    let mut y0 = 0usize;
    while y0 < canvas.height {
        let sh = max_strip_h.min(canvas.height - y0);
        let n_pixels = sh * out_w;

        for f in 0..n_frames {
            let cfa = load_frame(f)?;
            let h = homographies[f];
            let (by0, bh) = source_band_for_strip(src_h, canvas, y0, sh, &h);
            let rgb_band = debayer_rcd_band_f16(&cfa, src_w, src_h, by0, bh, bayer);
            let slice = &mut strip_all[f * n_pixels..(f + 1) * n_pixels];
            let sc = scales[f];
            let off = offsets[f];
            slice
                .par_chunks_mut(out_w)
                .enumerate()
                .for_each(|(dy, row)| {
                    let ry = (y0 + dy) as f64 + (canvas.oy as f64);
                    for gx in 0..out_w {
                        let rx = (gx as f64) + (canvas.ox as f64);
                        let Some((sx, sy)) = h.apply(rx, ry) else {
                            row[gx] = [0.0; 4];
                            continue;
                        };
                        if sx < 0.0 || sy < 0.0 || sx > wf || sy > hf {
                            row[gx] = [0.0; 4];
                            continue;
                        }
                        let mut rgb = sample_warped_rgb_band(
                            &rgb_band, sx, sy, src_w, src_h, by0, bh, interp,
                        );
                        for ch in 0..3 {
                            rgb[ch] = rgb[ch] * sc[ch] + off[ch];
                        }
                        row[gx] = [rgb[0], rgb[1], rgb[2], 1.0];
                    }
                });
        }

        let start = y0 * out_w;
        let end = start + n_pixels;
        let active = &strip_all[..n_frames * n_pixels];
        out_r[start..end]
            .par_iter_mut()
            .zip(out_g[start..end].par_iter_mut())
            .zip(out_b[start..end].par_iter_mut())
            .enumerate()
            .for_each(|(pix, ((r, g), b))| {
                let mut vr = Vec::with_capacity(n_frames);
                let mut vg = Vec::with_capacity(n_frames);
                let mut vb = Vec::with_capacity(n_frames);
                let mut ws = Vec::with_capacity(n_frames);
                for f in 0..n_frames {
                    let s = active[f * n_pixels + pix];
                    if s[3] > 0.5 {
                        vr.push(s[0]);
                        vg.push(s[1]);
                        vb.push(s[2]);
                        ws.push(weights[f]);
                    }
                }
                *r = winsorized_weighted_mean(&vr, &ws, sigma_low, sigma_high);
                *g = winsorized_weighted_mean(&vg, &ws, sigma_low, sigma_high);
                *b = winsorized_weighted_mean(&vb, &ws, sigma_low, sigma_high);
            });

        y0 += sh;
    }
    Ok(())
}

pub fn winsorized_weighted_mean(
    vals: &[f32],
    weights: &[f32],
    sigma_low: f32,
    sigma_high: f32,
) -> f32 {
    let n = vals.len();
    if n == 0 {
        return 0.0;
    }
    if n <= 2 {
        let mut wsum = 0.0f32;
        let mut vsum = 0.0f32;
        for (&v, &w) in vals.iter().zip(weights.iter()) {
            vsum += v * w;
            wsum += w;
        }
        return if wsum > 0.0 { vsum / wsum } else { 0.0 };
    }
    let mut center = 0.0f32;
    let mut m2 = 0.0f32;
    for (k, &v) in vals.iter().enumerate() {
        let d = v - center;
        center += d / ((k + 1) as f32);
        m2 += d * (v - center);
    }
    let mut sigma = (m2 / (n as f32)).max(0.0).sqrt();

    for _ in 0..5 {
        if sigma < 1e-7 {
            break;
        }
        let lo = center - 1.5 * sigma;
        let hi = center + 1.5 * sigma;
        let mut new_c = 0.0f32;
        let mut new_m2 = 0.0f32;
        for (k, &v) in vals.iter().enumerate() {
            let vc = v.clamp(lo, hi);
            let d = vc - new_c;
            new_c += d / ((k + 1) as f32);
            new_m2 += d * (vc - new_c);
        }
        let new_s = 1.134 * (new_m2 / (n as f32)).max(0.0).sqrt();
        if (new_s - sigma).abs() <= 1e-5 * sigma.max(1e-6) {
            center = new_c;
            sigma = new_s;
            break;
        }
        center = new_c;
        sigma = new_s;
    }

    let lo_cut = center - sigma_low * sigma;
    let hi_cut = center + sigma_high * sigma;
    let mut wsum = 0.0f32;
    let mut vsum = 0.0f32;
    for (&v, &w) in vals.iter().zip(weights.iter()) {
        if sigma < 1e-7 || (v >= lo_cut && v <= hi_cut) {
            vsum += v * w;
            wsum += w;
        }
    }
    if wsum > 0.0 { vsum / wsum } else { center }
}

pub fn run_stack(cfg: &StackConfig) -> Result<StackSummary, String> {
    let t_total = Instant::now();
    if cfg.subs.is_empty() {
        return Err("no sub-frames to stack".to_string());
    }

    let first = read_fits(&cfg.subs[0])?;
    if first.header.channels != 1 {
        return Err(format!(
            "{}: prototype stacker expects 2D raw CFA subs (NAXIS=2), got {} channels",
            cfg.subs[0].display(),
            first.header.channels
        ));
    }
    let src_w = first.header.width;
    let src_h = first.header.height;
    let bayer = cfg
        .bayer_override
        .or_else(|| first.header.get_str("BAYERPAT").and_then(BayerPattern::parse))
        .unwrap_or(BayerPattern::Grbg);
    let ref_header_fallback: FitsHeader = first.header.clone();

    let dark = match &cfg.dark {
        Some(p) => Some(read_fits(p)?.data),
        None => None,
    };
    let bias = match &cfg.bias {
        Some(p) => Some(read_fits(p)?.data),
        None => None,
    };
    let flat = match &cfg.flat {
        Some(p) => Some(read_fits(p)?.data),
        None => None,
    };
    let cal = CalibrationContext::new(src_w, src_h, bayer, dark, bias, flat, cfg.cc_sigma)?;
    println!(
        "darkroom-stack: {} subs ({}x{}, Bayer {:?}, {:?}, {} dark hot/cold px fixed)",
        cfg.subs.len(),
        src_w,
        src_h,
        bayer,
        cfg.interp,
        cal.bad_pixels.len()
    );

    // Calibrated CFA frames are cached as IEEE 754 f16 (2 B/px), halving RAM/GPU footprint
    let frame_bytes_f16 = src_w * src_h * std::mem::size_of::<u16>();
    let cache_in_ram = cfg.subs.len().saturating_mul(frame_bytes_f16) <= cfg.ram_budget_bytes;
    println!(
        "pass 1: calibrating & surveying {} subs ({})...",
        cfg.subs.len(),
        if cache_in_ram {
            format!(
                "caching {:.2} GB f16 CFA in RAM, 0 B temp disk",
                (cfg.subs.len() * frame_bytes_f16) as f64 / 1e9
            )
        } else {
            "streaming from disk, 0 B temp disk".to_string()
        }
    );

    let t1 = Instant::now();
    let pass1: Result<Vec<(FrameMetrics, Option<Vec<u16>>)>, String> = cfg
        .subs
        .par_iter()
        .map(|path| {
            let mut img = read_fits(path)?;
            if img.header.width != src_w || img.header.height != src_h || img.header.channels != 1 {
                return Err(format!(
                    "{}: size {}x{}x{} differs from first sub {}x{}x1",
                    path.display(),
                    img.header.width,
                    img.header.height,
                    img.header.channels,
                    src_w,
                    src_h
                ));
            }
            cal.calibrate_cfa(&mut img.data);
            let m = analyze_cfa(&img.data, src_w, src_h, bayer, 200);
            let packed = if cache_in_ram {
                Some(pack_cfa_f16(&img.data))
            } else {
                None
            };
            Ok((m, packed))
        })
        .collect();
    let pass1 = pass1?;
    let mut metrics: Vec<FrameMetrics> = Vec::with_capacity(pass1.len());
    let mut cached_cfas: Vec<Option<Vec<u16>>> = Vec::with_capacity(pass1.len());
    for (m, cfa) in pass1 {
        metrics.push(m);
        cached_cfas.push(cfa);
    }
    compute_wfwhm(&mut metrics);
    let pass1_secs = t1.elapsed().as_secs_f64();

    // Pass 2: registration against best reference frame
    let t_reg = Instant::now();
    let ref_i = choose_reference(&metrics);
    let ref_idx = RefIndex::new(&metrics[ref_i].stars);
    println!(
        "register: reference frame #{} ({}, {} stars, wFWHM {:.2} px)",
        ref_i + 1,
        cfg.subs[ref_i].file_name().unwrap_or_default().to_string_lossy(),
        metrics[ref_i].nbstars,
        metrics[ref_i].wfwhm
    );

    let regs: Vec<Option<Registration>> = metrics
        .par_iter()
        .enumerate()
        .map(|(i, m)| {
            if i == ref_i {
                Some(Registration {
                    ref_to_src: Homography::identity(),
                    src_to_ref: Homography::identity(),
                    inliers: m.nbstars,
                    rms_px: 0.0,
                })
            } else {
                register_frame(&ref_idx, &m.stars)
            }
        })
        .collect();

    let reg_indices: Vec<usize> = regs
        .iter()
        .enumerate()
        .filter_map(|(i, r)| r.as_ref().map(|_| i))
        .collect();
    if reg_indices.is_empty() {
        return Err("no frames could be registered".to_string());
    }
    let kept = filter_frames(
        &reg_indices,
        &metrics,
        cfg.keep_fwhm,
        cfg.keep_round,
        cfg.keep_bkg,
        cfg.keep_stars,
    );
    if kept.is_empty() {
        return Err("all registered frames were rejected by quality filters".to_string());
    }
    let register_secs = t_reg.elapsed().as_secs_f64();

    let kept_regs: Vec<&Registration> = kept.iter().map(|&i| regs[i].as_ref().unwrap()).collect();
    let canvas = compute_canvas(src_w, src_h, &kept_regs, cfg.framing);
    let mean_rms = kept_regs.iter().map(|r| r.rms_px).sum::<f64>() / (kept_regs.len() as f64);
    println!(
        "register: {}/{} registered, {} kept (mean RMS {:.3} px), canvas {}x{} (origin {}, {}) in {:.2}s",
        reg_indices.len(),
        cfg.subs.len(),
        kept.len(),
        mean_rms,
        canvas.width,
        canvas.height,
        canvas.ox,
        canvas.oy,
        register_secs
    );

    // Drop unkept cached CFAs immediately to free RAM
    let mut keep_flag = vec![false; cfg.subs.len()];
    for &i in &kept {
        keep_flag[i] = true;
    }
    for (i, slot) in cached_cfas.iter_mut().enumerate() {
        if !keep_flag[i] {
            *slot = None;
        }
    }

    // Per-frame add+scale normalization & wFWHM weights
    let ref_med = metrics[ref_i].rgb_median;
    let ref_mad = metrics[ref_i].rgb_mad;
    let mut homographies = Vec::with_capacity(kept.len());
    let mut scales = Vec::with_capacity(kept.len());
    let mut offsets = Vec::with_capacity(kept.len());
    let mut weights = Vec::with_capacity(kept.len());
    for &i in &kept {
        homographies.push(regs[i].as_ref().unwrap().ref_to_src);
        let m = &metrics[i];
        let mut sc = [1.0f32; 3];
        let mut off = [0.0f32; 3];
        for c in 0..3 {
            sc[c] = (ref_mad[c] / m.rgb_mad[c].max(1e-6)).clamp(0.25, 4.0);
            off[c] = ref_med[c] - m.rgb_median[c] * sc[c];
        }
        scales.push(sc);
        offsets.push(off);
        let w = (1.0 / (m.wfwhm.max(1.0) * m.wfwhm.max(1.0))) as f32;
        weights.push(w);
    }

    // Decide whether the kept f16 frames fit in RAM budget (single upload) or stream per strip
    let kept_fit_in_ram = kept.len().saturating_mul(frame_bytes_f16) <= cfg.ram_budget_bytes;
    let kept_cfas_owned: Option<Vec<Vec<u16>>> = if cache_in_ram {
        Some(
            kept.iter()
                .map(|&i| cached_cfas[i].take().unwrap())
                .collect(),
        )
    } else if kept_fit_in_ram {
        Some(
            kept.par_iter()
                .map(|&i| {
                    let mut img = read_fits(&cfg.subs[i])?;
                    cal.calibrate_cfa(&mut img.data);
                    Ok(pack_cfa_f16(&img.data))
                })
                .collect::<Result<Vec<_>, String>>()?,
        )
    } else {
        None
    };
    let streaming = kept_cfas_owned.is_none();

    #[cfg(target_os = "macos")]
    let metal = if cfg.force_cpu {
        None
    } else {
        match crate::metal_gpu::backend::MetalStacker::new() {
            Ok(m) => Some(m),
            Err(e) => {
                eprintln!("warning: Metal unavailable ({e}); falling back to CPU");
                None
            }
        }
    };
    #[cfg(not(target_os = "macos"))]
    let metal: Option<()> = None;

    let backend_label = {
        #[cfg(target_os = "macos")]
        {
            match &metal {
                Some(m) => format!("Metal ({})", m.device_name),
                None => format!("CPU (Rayon, {} threads)", rayon::current_num_threads()),
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            format!("CPU (Rayon, {} threads)", rayon::current_num_threads())
        }
    };

    // Strip size: 512 MB max float4 strip buffer
    let max_strip_bytes: usize = 512 * 1024 * 1024;
    let bytes_per_row = kept.len() * canvas.width * 4 * std::mem::size_of::<f32>();
    let strip_h = (max_strip_bytes / bytes_per_row.max(1)).clamp(16, canvas.height);

    println!(
        "stack: {} backend ({}, {:?}, {:.2} GB f16), strip height {} px ({} strips), rej w {:.1} {:.1}...",
        backend_label,
        if streaming { "streaming" } else { "RAM-cached" },
        cfg.interp,
        (kept.len() * frame_bytes_f16) as f64 / 1e9,
        strip_h,
        (canvas.height + strip_h - 1) / strip_h,
        cfg.sigma_low,
        cfg.sigma_high
    );

    let t_stack = Instant::now();
    let out_npix = canvas.width * canvas.height;
    let mut out_r = vec![0.0f32; out_npix];
    let mut out_g = vec![0.0f32; out_npix];
    let mut out_b = vec![0.0f32; out_npix];

    let mut handled_by_metal = false;
    #[cfg(target_os = "macos")]
    if let Some(ref m) = metal {
        if let Some(cfas) = kept_cfas_owned {
            m.stack_all_cached(
                cfas,
                src_w,
                src_h,
                bayer,
                cfg.interp,
                canvas,
                strip_h,
                &homographies,
                &scales,
                &offsets,
                &weights,
                cfg.sigma_low,
                cfg.sigma_high,
                &mut out_r,
                &mut out_g,
                &mut out_b,
            )?;
        } else {
            m.stack_all_streaming(
                kept.len(),
                |f| {
                    let mut img = read_fits(&cfg.subs[kept[f]])?;
                    cal.calibrate_cfa(&mut img.data);
                    Ok(pack_cfa_f16(&img.data))
                },
                src_w,
                src_h,
                bayer,
                cfg.interp,
                canvas,
                strip_h,
                &homographies,
                &scales,
                &offsets,
                &weights,
                cfg.sigma_low,
                cfg.sigma_high,
                &mut out_r,
                &mut out_g,
                &mut out_b,
            )?;
        }
        handled_by_metal = true;
    } else if let Some(cfas) = kept_cfas_owned {
        let cfa_refs: Vec<&[u16]> = cfas.iter().map(|v| v.as_slice()).collect();
        let mut y0 = 0usize;
        while y0 < canvas.height {
            let sh = strip_h.min(canvas.height - y0);
            let start = y0 * canvas.width;
            let end = (y0 + sh) * canvas.width;
            cpu_stack_strip(
                &cfa_refs,
                src_w,
                src_h,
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
                &mut out_r[start..end],
                &mut out_g[start..end],
                &mut out_b[start..end],
            );
            y0 += sh;
        }
        handled_by_metal = true;
    }

    if !handled_by_metal {
        #[cfg(not(target_os = "macos"))]
        if let Some(cfas) = kept_cfas_owned {
            let cfa_refs: Vec<&[u16]> = cfas.iter().map(|v| v.as_slice()).collect();
            let mut y0 = 0usize;
            while y0 < canvas.height {
                let sh = strip_h.min(canvas.height - y0);
                let start = y0 * canvas.width;
                let end = (y0 + sh) * canvas.width;
                cpu_stack_strip(
                    &cfa_refs,
                    src_w,
                    src_h,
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
                    &mut out_r[start..end],
                    &mut out_g[start..end],
                    &mut out_b[start..end],
                );
                y0 += sh;
            }
            handled_by_metal = true;
        }
        if !handled_by_metal {
            cpu_stack_all_streaming(
                kept.len(),
                |f| {
                    let mut img = read_fits(&cfg.subs[kept[f]])?;
                    cal.calibrate_cfa(&mut img.data);
                    Ok(pack_cfa_f16(&img.data))
                },
                src_w,
                src_h,
                bayer,
                cfg.interp,
                canvas,
                strip_h,
                &homographies,
                &scales,
                &offsets,
                &weights,
                cfg.sigma_low,
                cfg.sigma_high,
                &mut out_r,
                &mut out_g,
                &mut out_b,
            )?;
        }
    }

    // Output normalization (matching Siril -output_norm): rescale [min, max] of populated
    // pixels into [0, 1] so downstream BGE / SPCC / stretch see the same dynamic range.
    let (min_val, max_val) = (0..out_npix)
        .into_par_iter()
        .map(|i| {
            let (r, g, b) = (out_r[i], out_g[i], out_b[i]);
            if r == 0.0 && g == 0.0 && b == 0.0 {
                (f32::INFINITY, f32::NEG_INFINITY)
            } else {
                let lo = r.min(g).min(b);
                let hi = r.max(g).max(b);
                (lo, hi)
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

    let history = vec![
        format!("darkroom-stack ({backend_label})"),
        format!(
            "stacked {} of {} frames, framing {:?}, interp {:?}, rej w {:.1} {:.1}",
            kept.len(),
            cfg.subs.len(),
            cfg.framing,
            cfg.interp,
            cfg.sigma_low,
            cfg.sigma_high
        ),
    ];
    write_rgb_f32_fits(
        &cfg.out,
        canvas.width,
        canvas.height,
        &out_r,
        &out_g,
        &out_b,
        Some(&ref_header_fallback),
        kept.len(),
        &history,
    )?;

    let total_secs = t_total.elapsed().as_secs_f64();
    println!(
        "done: wrote {} ({}x{}, {} frames) in {:.2}s (pass1 {:.2}s, register {:.2}s, stack {:.2}s)",
        cfg.out.display(),
        canvas.width,
        canvas.height,
        kept.len(),
        total_secs,
        pass1_secs,
        register_secs,
        stack_secs
    );

    let summary = StackSummary {
        total_subs: cfg.subs.len(),
        registered: reg_indices.len(),
        stacked: kept.len(),
        width: canvas.width,
        height: canvas.height,
        backend: backend_label,
        streaming,
        mean_rms_px: mean_rms,
        pass1_secs,
        register_secs,
        stack_secs,
        total_secs,
    };
    if let Some(ref path) = cfg.json_stats {
        std::fs::write(path, summary.to_json())
            .map_err(|e| format!("write {}: {e}", path.display()))?;
    }
    Ok(summary)
}

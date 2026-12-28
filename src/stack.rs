//! Streaming strip-based stacking orchestrator (cross-platform wgpu GPU + Rayon CPU fallback).
//! Stores calibrated CFA frames in IEEE 754 f16 (2 B/px) for 2x denser RAM/GPU usage and
//! writes zero intermediate FITS files to disk.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use rayon::prelude::*;

use crate::calib::{debayer_rcd_rows_f16, f16_to_f32, pack_cfa_f16, BayerPattern, CalibrationContext};
use crate::framestore::{FitsFrameSource, FrameStore};
use crate::error::{Result, StageError};
use crate::fits::{decode_pixels, read_fits, read_fits_raw, write_rgb_f32_fits, FitsHeader};
use crate::gpu::GpuStacker;
use crate::stack_maps::{MapWriter, PixelMaps};
use crate::register::{
    choose_reference, compute_canvas, compute_wfwhm, select_frames, register_frame,
    register_frame_with_seed, Canvas, Framing, Homography, RefIndex, Registration,
};
use crate::stars::{
    analyze_cfa_with_count, analyze_lum_with_count, FrameMetrics, QUALITY_STAR_LIMIT,
    REGISTRATION_STAR_LIMIT,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interp {
    Bilinear = 0,
    Bicubic = 1,
}

pub struct StackConfig {
    pub subs: Vec<PathBuf>,
    pub out: PathBuf,
    pub dark: Option<PathBuf>,
    /// Optional list of `(temp_c, path)` master darks from `--dark-library` for per-sub
    /// temperature matching across multi-night sessions. When len <= 1, `dark` is used.
    pub dark_candidates: Vec<(f64, PathBuf)>,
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
    /// How frames over the RAM budget reach the stacking pass.
    pub overflow: Overflow,
    pub mosaic: bool,
    pub focal: f64,
    pub pixel: f64,
    pub drizzle: usize,
    pub pixfrac: f32,
}

/// Where calibrated frames come from during stacking when they do not fit the RAM budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overflow {
    /// Pass 1 writes them to a temporary f16 file next to the output, and stacking reads it
    /// back. Only used when DARKROOM_STACK_OVERFLOW=tempfile.
    TempFile,
    /// No temporary file: stacking reads row windows of the kept subs again and calibrates them
    /// on the fly, a block of rows at a time.
    ReadSubs,
}

impl Overflow {
    /// The faster choice, measured on M31 (1,467 subs, 24 GB of frames) on 10 December 2026:
    /// reading the subs again took 17 to 21 s against 26 s with the temporary file on an
    /// M1 Max, and 23 s against 108 s on a Windows PC. It also writes nothing to disk.
    pub fn for_platform() -> Self {
        Overflow::ReadSubs
    }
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

/// Source CFA row range `[y0 .. y0 + rows)` needed to Bayer-drizzle an upsampled output strip
/// `[strip_y0 .. strip_y0 + strip_h)` on a `scale`x canvas under `h`.
pub fn source_band_for_strip_scaled(
    src_h: usize,
    canvas: Canvas,
    scale: usize,
    strip_y0: usize,
    strip_h: usize,
    h: &Homography,
) -> (usize, usize) {
    let inv = 1.0 / (scale.max(1) as f64);
    let out_w = canvas.width * scale.max(1);
    let x0 = canvas.ox as f64 + 0.5 * inv - 0.5;
    let x1 = canvas.ox as f64 + (out_w.saturating_sub(1) as f64 + 0.5) * inv - 0.5;
    let y0 = canvas.oy as f64 + (strip_y0 as f64 + 0.5) * inv - 0.5;
    let y1 = canvas.oy as f64 + ((strip_y0 + strip_h.saturating_sub(1)) as f64 + 0.5) * inv - 0.5;
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    for (rx, ry) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
        if let Some((_, sy)) = h.apply(rx, ry) {
            y_min = y_min.min(sy);
            y_max = y_max.max(sy);
        }
    }
    if !y_min.is_finite() || !y_max.is_finite() {
        return (0, src_h);
    }
    let lo = (y_min.floor() as isize - 3).clamp(0, (src_h - 1) as isize) as usize;
    let hi = (y_max.ceil() as isize + 3).clamp(0, (src_h - 1) as isize) as usize;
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

fn cpu_strip_height(width: usize, frames: usize) -> Result<usize> {
    // Retain just warped RGB and feather weight, independent of field rotation.
    let bytes = width.checked_mul(frames).and_then(|v| v.checked_mul(16))
        .ok_or_else(|| StageError::new("CPU strip dimensions overflow"))?;
    if bytes == 0 || bytes > 1 << 30 {
        return Err(StageError::new("one CPU strip row exceeds 1 GiB, reduce framing or frame count"));
    }
    Ok(((1 << 30) / bytes).min(128))
}

fn feather_weight(sx: f64, sy: f64, w: usize, h: usize, feather_px: f32) -> f32 {
    if feather_px <= 0.0 { return 1.0; }
    let edge = sx.min((w - 1) as f64 - sx).min(sy.min((h - 1) as f64 - sy)) as f32;
    let t = (edge / feather_px).clamp(0.0, 1.0);
    (t * t * (3.0 - 2.0 * t)).max(1e-3)
}

#[allow(clippy::too_many_arguments)]
fn cpu_stack_strip(
    frames: &FrameStore,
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
    feather_px: f32,
    out_r: &mut [f32],
    out_g: &mut [f32],
    out_b: &mut [f32],
    mut maps: Option<&mut [PixelMaps]>,
) -> Result<()> {
    let n_frames = frames.len();
    let out_w = canvas.width;
    let strip_h = out_r.len() / out_w;
    let wf = (src_w - 1) as f64;
    let hf = (src_h - 1) as f64;

    // A rotated strip can span most of the sensor. Warp each band immediately,
    // then drop it. Keep frame order for the clipping pass.
    let mut warped = vec![[0.0f32; 4]; out_r.len() * n_frames];
    let max_rows = homographies.iter().map(|hm| source_band_for_strip(src_h, canvas, y0, strip_h, hm).1)
        .max().unwrap_or(1);
    let scratch_per_frame = src_w * (max_rows + 2 * CFA_MARGIN) * 20;
    let batch = ((512 << 20) / scratch_per_frame.max(1)).max(1).min(n_frames);
    for (group, chunk) in warped.chunks_mut(batch * out_r.len()).enumerate() {
        chunk.par_chunks_mut(out_r.len()).enumerate().try_for_each(|(slot, pixels)| -> Result<()> {
            let f = group * batch + slot;
            let (by0, bh) = source_band_for_strip(src_h, canvas, y0, strip_h, &homographies[f]);
            let lo = by0.saturating_sub(CFA_MARGIN);
            let hi = (by0 + bh + CFA_MARGIN).min(src_h);
            let rows = frames.read_rows(f, lo, hi - lo)?;
            let rgb = debayer_rcd_rows_f16(&rows, lo, src_w, src_h, by0, bh, bayer);
            for (dy, row) in pixels.chunks_mut(out_w).enumerate() {
                let ry = (y0 + dy) as f64 + canvas.oy as f64;
                for (x, dst) in row.iter_mut().enumerate() {
                    let rx = x as f64 + canvas.ox as f64;
                    let Some((sx, sy)) = homographies[f].apply(rx, ry) else { continue };
                    if sx < 0.0 || sy < 0.0 || sx > wf || sy > hf { continue; }
                    let c = sample_warped_rgb_band(&rgb, sx, sy, src_w, src_h, by0, bh, interp);
                    *dst = [c[0], c[1], c[2], feather_weight(sx, sy, src_w, src_h, feather_px)];
                }
            }
            Ok(())
        })?;
    }

    out_r
        .par_chunks_mut(out_w)
        .zip(out_g.par_chunks_mut(out_w))
        .zip(out_b.par_chunks_mut(out_w))
        .zip(map_rows(maps.take(), out_w, strip_h))
        .enumerate()
        .for_each(|(dy, (((row_r, row_g), row_b), mut row_maps))| {
            let mut vals_r = Vec::with_capacity(n_frames);
            let mut vals_g = Vec::with_capacity(n_frames);
            let mut vals_b = Vec::with_capacity(n_frames);
            let mut vals_w = Vec::with_capacity(n_frames);

            for x in 0..out_w {
                vals_r.clear();
                vals_g.clear();
                vals_b.clear();
                vals_w.clear();

                for f in 0..n_frames {
                    let c = warped[(f * strip_h + dy) * out_w + x];
                    let fw = c[3];
                    if fw == 0.0 { continue; }
                    vals_r.push(c[0] * scales[f][0] + offsets[f][0]);
                    vals_g.push(c[1] * scales[f][1] + offsets[f][1]);
                    vals_b.push(c[2] * scales[f][2] + offsets[f][2]);
                    vals_w.push(weights[f] * fw);
                }

                row_r[x] = winsorized_weighted_mean(&vals_r, &vals_w, sigma_low, sigma_high,
                    row_maps.as_deref_mut().map(|row| &mut row[x][0]));
                row_g[x] = winsorized_weighted_mean(&vals_g, &vals_w, sigma_low, sigma_high,
                    row_maps.as_deref_mut().map(|row| &mut row[x][1]));
                row_b[x] = winsorized_weighted_mean(&vals_b, &vals_w, sigma_low, sigma_high,
                    row_maps.as_deref_mut().map(|row| &mut row[x][2]));
            }
        });
    Ok(())
}

/// Source rows read above and below each band (see `gpu::CFA_MARGIN`).
const CFA_MARGIN: usize = 8;

fn map_rows(maps: Option<&mut [PixelMaps]>, width: usize, height: usize)
    -> impl IndexedParallelIterator<Item = Option<&mut [PixelMaps]>>
{
    match maps {
        Some(data) => rayon::iter::Either::Left(data.par_chunks_mut(width).map(Some)),
        None => rayon::iter::Either::Right((0..height).into_par_iter().map(|_| None)),
    }
}

fn winsorized_weighted_mean(
    vals: &[f32], weights: &[f32], sigma_low: f32, sigma_high: f32, map: Option<&mut [f32; 4]>,
) -> f32 {
    let n = vals.len();
    // Use the exact cuts from this reduction, including the no-clipping cases.
    let record = |lo: f32, hi: f32| {
        if let Some(dst) = map {
            let (mut low, mut high) = (0usize, 0usize);
            let (mut sum, mut sum2) = (0.0f32, 0.0f32);
            for (&v, &w) in vals.iter().zip(weights) {
                if v < lo {
                    low += 1;
                } else if v > hi {
                    high += 1;
                } else {
                    sum += w;
                    sum2 += w * w;
                }
            }
            let kept = (n - low - high) as f32;
            let effective = if sum2 > 0.0 { (sum * sum / sum2).min(kept) } else { 0.0 };
            *dst = [kept, low as f32, high as f32, effective];
        }
    };
    if n <= 2 {
        record(f32::NEG_INFINITY, f32::INFINITY);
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
    // Match both shader reductions. Only an initially flat sample set skips
    // rejection. A plateau reached by clipping still excludes its outliers.
    const MIN_SIGMA: f32 = 1e-7;
    let mut sigma = (m2 * inv_n).max(0.0).sqrt();
    let initially_flat = sigma < MIN_SIGMA;
    for _ in 0..10 {
        if sigma < MIN_SIGMA {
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
    let (lo, hi) = if initially_flat {
        (f32::NEG_INFINITY, f32::INFINITY)
    } else {
        // Allow for rounding of the centre when the final spread vanishes.
        let spread = sigma.max(MIN_SIGMA);
        (center - sigma_low * spread, center + sigma_high * spread)
    };
    record(lo, hi);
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

#[allow(clippy::too_many_arguments)]
fn cpu_drizzle_strip(
    frames: &FrameStore,
    src_w: usize,
    src_h: usize,
    bayer: BayerPattern,
    scale: usize,
    pixfrac: f32,
    feather_px: f32,
    canvas: Canvas,
    y0: usize,
    homographies: &[Homography],
    scales: &[[f32; 3]],
    offsets: &[[f32; 3]],
    weights: &[f32],
    sigma_low: f32,
    sigma_high: f32,
    window_budget: usize,
    out_r: &mut [f32],
    out_g: &mut [f32],
    out_b: &mut [f32],
    mut maps: Option<&mut [PixelMaps]>,
) -> Result<()> {
    let n_frames = frames.len();
    let out_w = canvas.width * scale;
    let strip_h = out_r.len() / out_w;
    let inv_scale = 1.0_f64 / (scale as f64);
    let h_out = 0.5 * inv_scale;
    let h_drop = 0.5 * (pixfrac as f64);
    let reach = h_out + h_drop;

    // Drizzle reads CFA windows directly. For a large rotation, subdivide the
    // output along X before acquiring all windows. Split only on source-pixel
    // boundaries so the output sample centres and Bayer phase stay unchanged.
    let window_bytes = homographies.iter().try_fold(0usize, |total, hm| {
        let rows = source_band_for_strip_scaled(src_h, canvas, scale, y0, strip_h, hm).1;
        rows.checked_mul(src_w)?.checked_mul(2)?.checked_add(total)
    }).ok_or_else(|| StageError::new("drizzle window dimensions overflow"))?;
    if window_bytes > window_budget {
        if canvas.width == 1 {
            return Err(StageError::new("drizzle windows exceed memory budget, reduce frame count"));
        }
        let half = canvas.width / 2;
        for (x0, width) in [(0, half), (half, canvas.width - half)] {
            let ox = canvas.ox.checked_add(x0 as i32)
                .ok_or_else(|| StageError::new("drizzle tile offset overflow"))?;
            let tile = Canvas { ox, width, ..canvas };
            let tw = width * scale;
            let mut r = vec![0.; tw * strip_h];
            let mut g = vec![0.; tw * strip_h];
            let mut b = vec![0.; tw * strip_h];
            let mut tile_maps = maps.as_ref().map(|_| vec![PixelMaps::default(); tw * strip_h]);
            cpu_drizzle_strip(frames, src_w, src_h, bayer, scale, pixfrac, feather_px, tile, y0,
                homographies, scales, offsets, weights, sigma_low, sigma_high, window_budget,
                &mut r, &mut g, &mut b, tile_maps.as_deref_mut())?;
            for y in 0..strip_h {
                let off = y * out_w + x0 * scale;
                let src = y * tw..(y + 1) * tw;
                out_r[off..off + tw].copy_from_slice(&r[src.clone()]);
                out_g[off..off + tw].copy_from_slice(&g[src.clone()]);
                if let (Some(dst), Some(data)) = (maps.as_deref_mut(), &tile_maps) {
                    dst[off..off + tw].copy_from_slice(&data[src.clone()]);
                }
                out_b[off..off + tw].copy_from_slice(&b[src]);
            }
        }
        return Ok(());
    }
    let windows: Vec<(usize, usize, Vec<u16>)> = (0..n_frames)
        .into_par_iter()
        .map(|f| -> Result<(usize, usize, Vec<u16>)> {
            let (wy0, wrows) = source_band_for_strip_scaled(src_h, canvas, scale, y0, strip_h, &homographies[f]);
            let rows = frames.read_rows(f, wy0, wrows)?;
            Ok((wy0, wrows, rows))
        })
        .collect::<Result<Vec<_>>>()?;

    out_r
        .par_chunks_mut(out_w)
        .zip(out_g.par_chunks_mut(out_w))
        .zip(out_b.par_chunks_mut(out_w))
        .zip(map_rows(maps.take(), out_w, strip_h))
        .enumerate()
        .for_each(|(dy, (((row_r, row_g), row_b), mut row_maps))| {
            let ry = canvas.oy as f64 + ((y0 + dy) as f64 + 0.5) * inv_scale - 0.5;
            let mut vr = Vec::with_capacity(n_frames);
            let mut wr = Vec::with_capacity(n_frames);
            let mut vg = Vec::with_capacity(n_frames);
            let mut wg = Vec::with_capacity(n_frames);
            let mut vb = Vec::with_capacity(n_frames);
            let mut wb = Vec::with_capacity(n_frames);

            for x in 0..out_w {
                let rx = canvas.ox as f64 + (x as f64 + 0.5) * inv_scale - 0.5;
                vr.clear(); wr.clear();
                vg.clear(); wg.clear();
                vb.clear(); wb.clear();

                for f in 0..n_frames {
                    let Some((sx, sy)) = homographies[f].apply(rx, ry) else {
                        continue;
                    };
                    if sx < -reach || sy < -reach || sx > (src_w - 1) as f64 + reach || sy > (src_h - 1) as f64 + reach {
                        continue;
                    }
                    let ix_min = (sx - reach + 1.0).floor().max(0.0) as isize;
                    let ix_max = (sx + reach).floor().min((src_w - 1) as f64) as isize;
                    let iy_min = (sy - reach + 1.0).floor().max(0.0) as isize;
                    let iy_max = (sy + reach).floor().min((src_h - 1) as f64) as isize;

                    let (wy0, wrows, ref cfa) = windows[f];
                    let mut sv = [0.0f32; 3];
                    let mut sw = [0.0f32; 3];
                    for iy in iy_min..=iy_max {
                        let oy = (sy + h_out).min(iy as f64 + h_drop) - (sy - h_out).max(iy as f64 - h_drop);
                        if oy <= 0.0 {
                            continue;
                        }
                        let ly = (iy - wy0 as isize).clamp(0, (wrows - 1) as isize) as usize;
                        for ix in ix_min..=ix_max {
                            let ox = (sx + h_out).min(ix as f64 + h_drop) - (sx - h_out).max(ix as f64 - h_drop);
                            if ox <= 0.0 {
                                continue;
                            }
                            let area = (ox * oy) as f32;
                            let raw = f16_to_f32(cfa[ly * src_w + ix as usize]);
                            let col = bayer.color(ix as usize, iy as usize) as usize;
                            let val = raw * scales[f][col] + offsets[f][col];
                            sv[col] += val * area;
                            sw[col] += area;
                        }
                    }
                    let weight = weights[f] * feather_weight(sx, sy, src_w, src_h, feather_px);
                    if sw[0] > 0.0 {
                        vr.push(sv[0] / sw[0]);
                        wr.push(weight * sw[0]);
                    }
                    if sw[1] > 0.0 {
                        vg.push(sv[1] / sw[1]);
                        wg.push(weight * sw[1]);
                    }
                    if sw[2] > 0.0 {
                        vb.push(sv[2] / sw[2]);
                        wb.push(weight * sw[2]);
                    }
                }

                row_r[x] = winsorized_weighted_mean(&vr, &wr, sigma_low, sigma_high,
                    row_maps.as_deref_mut().map(|row| &mut row[x][0]));
                row_g[x] = winsorized_weighted_mean(&vg, &wg, sigma_low, sigma_high,
                    row_maps.as_deref_mut().map(|row| &mut row[x][1]));
                row_b[x] = winsorized_weighted_mean(&vb, &wb, sigma_low, sigma_high,
                    row_maps.as_deref_mut().map(|row| &mut row[x][2]));
            }
        });
    Ok(())
}

fn fallback_dark_index(dark: Option<&Path>, candidates: &[(f64, PathBuf)]) -> usize {
    // The library is recursive. Different nights can have identically named masters.
    dark.and_then(|selected| candidates.iter().position(|(_, path)| path == selected))
        .unwrap_or(0)
}

pub fn run_stack<F: FnMut(&str)>(cfg: &StackConfig, log: F) -> Result<StackSummary> {
    run_stack_mode(cfg, None, false, 0, None, log)?.ok_or_else(|| StageError::new("missing stack result"))
}

struct MeasuredFrame {
    metrics: FrameMetrics,
    packed: Option<Vec<u16>>,
    source: FitsFrameSource,
    exposure: Option<f64>,
    observed: Option<chrono::NaiveDateTime>,
}

pub(crate) fn frame_weight(m: &FrameMetrics) -> f32 {
    (1.0 / m.wfwhm.max(0.5).powi(2)) as f32
}

pub(crate) fn run_stack_mode(
    cfg: &StackConfig,
    report: Option<crate::stack_report::Report>,
    write_maps: bool,
    crop_coverage: u8,
    mosaic_depth: Option<&mut Vec<u32>>,
    mut log: impl FnMut(&str),
) -> Result<Option<StackSummary>> {
    let preview = report.is_some_and(|r| r.only);
    if cfg.framing == Framing::Coverage && (cfg.mosaic || cfg.drizzle != 1) {
        return Err(StageError::new("coverage framing requires a single field at 1x"));
    }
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

    drop(first);

    let bias_data = match &cfg.bias {
        Some(p) => Some(read_fits(p)?.data),
        None => None,
    };
    let flat_data = match &cfg.flat {
        Some(p) => Some(read_fits(p)?.data),
        None => None,
    };
    // Support per-sub temperature master dark matching when multiple darks exist in dark_library.
    let (calibs, dark_temps): (Vec<Arc<CalibrationContext>>, Vec<f64>) =
        if cfg.dark_candidates.len() > 1 {
            let mut cs = Vec::with_capacity(cfg.dark_candidates.len());
            let mut ts = Vec::with_capacity(cfg.dark_candidates.len());
            for (temp_c, dp) in &cfg.dark_candidates {
                let d_data = Some(read_fits(dp)?.data);
                let c = CalibrationContext::new(
                    w,
                    h,
                    bayer,
                    d_data,
                    bias_data.clone(),
                    flat_data.clone(),
                    cfg.cc_sigma,
                )?;
                cs.push(Arc::new(c));
                ts.push(*temp_c);
            }
            log(&format!(
                "stack: {} subs, {w}x{h} {:?}, per-sub dark matching across {} master darks ({})",
                cfg.subs.len(),
                bayer,
                cs.len(),
                ts.iter()
                    .map(|t| format!("{t:.1}C"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            (cs, ts)
        } else {
            let dark_data = match &cfg.dark {
                Some(p) => Some(read_fits(p)?.data),
                None => None,
            };
            let calib =
                CalibrationContext::new(w, h, bayer, dark_data, bias_data, flat_data, cfg.cc_sigma)?;
            log(&format!(
                "stack: {} subs, {w}x{h} {:?}, {} hot/cold dark pixels flagged",
                cfg.subs.len(),
                bayer,
                calib.bad_pixels.len()
            ));
            (vec![Arc::new(calib)], Vec::new())
        };

    // A sub without CCD-TEMP gets the dark that `dark = "auto"` chose for the whole session
    // (nearest to the subs' median temperature), not simply the coldest one.
    let fallback_idx = if calibs.len() > 1 {
        fallback_dark_index(cfg.dark.as_deref(), &cfg.dark_candidates)
    } else {
        0
    };
    let pick_calib_idx = |hdr: &FitsHeader| -> usize {
        if calibs.len() <= 1 {
            return 0;
        }
        let Some(t) = hdr.get_f64("CCD-TEMP") else {
            return fallback_idx;
        };
        let mut best_i = 0usize;
        let mut best_d = f64::INFINITY;
        for (i, &dt) in dark_temps.iter().enumerate() {
            let d = (dt - t).abs();
            if d < best_d {
                best_d = d;
                best_i = i;
            }
        }
        best_i
    };

    // Decide whether all calibrated f16 CFA frames fit in RAM budget (2 B/px). When they do
    // not, `cfg.overflow` says whether Pass 1 writes them to a temporary file or the stacking
    // pass reads and calibrates the kept subs again (see [`Overflow`]).
    let per_frame_bytes = w * h * 2;
    let total_cfa_bytes = per_frame_bytes.saturating_mul(cfg.subs.len());
    let cache_in_ram = !preview && total_cfa_bytes <= cfg.ram_budget_bytes;
    // Leave room for row read-ahead and GPU staging when the full session cannot fit.
    let ram_slots = if preview {
        0
    } else if cache_in_ram {
        cfg.subs.len()
    } else if cfg.overflow == Overflow::ReadSubs {
        (cfg.ram_budget_bytes / 2) / per_frame_bytes
    } else {
        0
    };
    let cache_dir = cfg
        .out
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let disk_store = if !preview && !cache_in_ram && cfg.overflow == Overflow::TempFile {
        Some(FrameStore::new(cfg.subs.len(), w, h, false, &cache_dir)?)
    } else {
        None
    };
    let disk_ref = disk_store.as_ref();

    // Pass 1 for one sub. By default it decodes, calibrates, measures and packs the frame in
    // blocks of rows (`pass1_blocks`), which keeps the data in the CPU cache. DARKROOM_PASS1=whole
    // runs the same steps over the whole frame in turn, which gives the same numbers.
    let whole_frame = std::env::var("DARKROOM_PASS1").is_ok_and(|v| v.trim() == "whole");
    let count_limit = if report.is_some() || cfg.keep_stars < 100.0 {
        QUALITY_STAR_LIMIT
    } else {
        REGISTRATION_STAR_LIMIT
    };
    let process_sub = |path: &PathBuf,
                       raw_buf: &mut Vec<u8>,
                       data_buf: &mut Vec<f32>,
                       lum_buf: &mut Vec<f32>,
                       want_packed: bool|
     -> Result<MeasuredFrame> {
        let hdr = crate::profile::time(&crate::profile::P1_READ, || read_fits_raw(path, raw_buf))?;
        if hdr.width != w || hdr.height != h || hdr.channels != 1 {
            return Err(StageError::new(format!(
                "{}: frame size {}x{}x{} does not match {}x{}x1",
                path.display(),
                hdr.width,
                hdr.height,
                hdr.channels,
                w,
                h
            )));
        }
        if cfg.bayer_override.is_none() {
            bayer.check_header(&hdr, path)?;
        }
        let exposure = crate::darks::exposure_of(&hdr)
            .filter(|s| s.is_finite() && *s > 0.0);
        let observed = hdr.get_str("DATE-OBS").and_then(|s| {
            chrono::NaiveDateTime::parse_from_str(s.trim_end_matches('Z'), "%Y-%m-%dT%H:%M:%S%.f").ok()
        });
        let c_idx = pick_calib_idx(&hdr);
        let src = FitsFrameSource {
            path: path.clone(),
            data_offset: hdr.data_offset,
            bitpix: hdr.bitpix,
            bscale: hdr.bscale,
            bzero: hdr.bzero,
            calib_idx: c_idx,
        };
        let calib = &calibs[c_idx];
        if whole_frame {
            data_buf.resize(w * h, 0.0);
            crate::profile::time(&crate::profile::P1_DECODE, || decode_pixels(raw_buf, hdr.bitpix, hdr.bscale, hdr.bzero, data_buf, path))?;
            crate::profile::time(&crate::profile::P1_CALIB, || calib.calibrate_cfa(data_buf));
            crate::calib::check_calibrated(data_buf, path)?;
            let m = crate::profile::time(&crate::profile::P1_STARS, || {
                analyze_cfa_with_count(data_buf, w, h, bayer, REGISTRATION_STAR_LIMIT, count_limit, lum_buf)
            });
            let packed = if want_packed { Some(crate::profile::time(&crate::profile::P1_PACK, || pack_cfa_f16(data_buf))) } else { None };
            return Ok(MeasuredFrame { metrics: m, packed, source: src, exposure, observed });
        }
        let mut packed = if want_packed { Some(vec![0u16; w * h]) } else { None };
        let (med, mad) = crate::profile::time(&crate::profile::P1_BLOCKS, || {
            pass1_blocks(raw_buf, &hdr, path, calib, bayer, data_buf, lum_buf, packed.as_deref_mut())
        })?;
        let m = crate::profile::time(&crate::profile::P1_STARS, || {
            analyze_lum_with_count(lum_buf, w / 2, h / 2, med, mad, REGISTRATION_STAR_LIMIT, count_limit)
        });
        Ok(MeasuredFrame { metrics: m, packed, source: src, exposure, observed })
    };

    // Pass 1: parallel read + calibrate + star detection (+ f16 CFA cache when in RAM).
    // Each Rayon worker reuses its own (raw_u8, cfa_f32, lum_f32) scratch buffers across
    // frames to avoid tens of GB of per-frame mmap/page-fault churn.
    // When spilling to a TempFile, funnel writes through one dedicated I/O thread (bounded
    // queue of 16 frames) so Rayon workers don't contend on filesystem extent locks.
    let t_p1 = Instant::now();
    let measured = std::sync::atomic::AtomicUsize::new(0);
    let total = cfg.subs.len();
    crate::pipeline::progress("frames", 0, total);
    let report_frame = || {
        let done = measured.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if done == total || done % total.div_ceil(100) == 0 {
            crate::pipeline::progress("frames", done, total);
        }
    };
    let pass1: Vec<Result<MeasuredFrame>> =
        if let Some(st) = disk_ref {
            let (tx, rx) = std::sync::mpsc::sync_channel::<(usize, Vec<u16>)>(16);
            std::thread::scope(|scope| {
                let writer = scope.spawn(move || -> Result<()> {
                    while let Ok((slot, packed)) = rx.recv() {
                        crate::profile::time(&crate::profile::P1_SPILL, || st.put_shared(slot, &packed))?;
                    }
                    Ok(())
                });
                let res: Vec<Result<MeasuredFrame>> = cfg
                    .subs
                    .par_iter()
                    .enumerate()
                    .map_init(
                        || (Vec::<u8>::new(), Vec::<f32>::new(), Vec::<f32>::new()),
                        |(raw_buf, data_buf, lum_buf), (slot, path)| {
                            let mut frame = process_sub(path, raw_buf, data_buf, lum_buf, true)?;
                            let packed = frame.packed.take().expect("process_sub packs when asked");
                            tx.send((slot, packed)).map_err(|_| {
                                StageError::new("stack cache writer thread terminated unexpectedly")
                            })?;
                            report_frame();
                            Ok(frame)
                        },
                    )
                    .collect();
                drop(tx);
                let write_res = writer.join().unwrap_or_else(|_| {
                    Err(StageError::new("stack cache writer thread panicked"))
                });
                if let Err(e) = write_res {
                    return vec![Err(e)];
                }
                res
            })
        } else {
            cfg.subs
                .par_iter()
                .enumerate()
                .map_init(
                    || (Vec::<u8>::new(), Vec::<f32>::new(), Vec::<f32>::new()),
                    |(raw_buf, data_buf, lum_buf), (slot, path)| {
                        process_sub(path, raw_buf, data_buf, lum_buf, slot < ram_slots).inspect(|_| report_frame())
                    },
                )
                .collect()
        };

    let (exposures, observed): (Vec<_>, Vec<_>) = pass1.iter()
        .map(|r| r.as_ref().map(|m| (m.exposure, m.observed)).unwrap_or_default()).unzip();
    let mut metrics = Vec::with_capacity(cfg.subs.len());
    let mut store = if let Some(st) = disk_store {
        for res in pass1 {
            metrics.push(res?.metrics);
        }
        st
    } else if cache_in_ram {
        let mut st = FrameStore::new(cfg.subs.len(), w, h, true, &cache_dir)?;
        for (slot, res) in pass1.into_iter().enumerate() {
            let frame = res?;
            metrics.push(frame.metrics);
            if let Some(c) = frame.packed {
                st.put(slot, c)?;
            }
        }
        st
    } else {
        let mut sources = Vec::with_capacity(cfg.subs.len());
        let mut packed = Vec::with_capacity(ram_slots);
        for (slot, res) in pass1.into_iter().enumerate() {
            let measured = res?;
            metrics.push(measured.metrics);
            sources.push(measured.source);
            if let Some(frame) = measured.packed {
                packed.push((slot, frame));
            }
        }
        let mut st = FrameStore::new_fits_direct_multi(sources, w, h, calibs.clone());
        for (slot, frame) in packed {
            st.put(slot, frame)?;
        }
        st
    };
    compute_wfwhm(&mut metrics);
    let pass1_secs = t_p1.elapsed().as_secs_f64();
    log(&format!(
        "pass 1 (read+calibrate+stars): {:.2}s ({})",
        pass1_secs,
        if preview {
            "preview, no frame cache".to_string()
        } else if cache_in_ram {
            format!("cached {:.2} GB f16 CFA in RAM", total_cfa_bytes as f64 / 1e9)
        } else if cfg.overflow == Overflow::TempFile {
            format!(
                "{:.2} GB f16 CFA over the {:.2} GB RAM budget: cached on disk in {}",
                total_cfa_bytes as f64 / 1e9,
                cfg.ram_budget_bytes as f64 / 1e9,
                cache_dir.display()
            )
        } else {
            format!(
                "{:.2} GB f16 CFA over the {:.2} GB RAM budget: cached {ram_slots} subs, rereading uncached subs without a temporary file",
                total_cfa_bytes as f64 / 1e9,
                cfg.ram_budget_bytes as f64 / 1e9,
            )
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

        let panels: Vec<Result<Registration>> = cfg.subs
            .par_iter()
            .enumerate()
            .map(|(i, path)| {
                let hdr = crate::fits::read_header(path)?;
                let ra0 = hdr.get_f64("RA").filter(|v| v.is_finite())
                    .ok_or_else(|| StageError::new("missing or invalid RA"))?;
                let dec0 = hdr.get_f64("DEC").filter(|v| (-90.0..=90.0).contains(v))
                    .ok_or_else(|| StageError::new("missing or invalid DEC"))?;
                let xy: Vec<(f64, f64)> = metrics[i].stars.iter().map(|s| (s.x, s.y)).collect();
                let (fwcs, inliers, rms_px) =
                    crate::color::solve_panel(&xy, &cat, ra0, dec0, w, h, cfg.focal, cfg.pixel)?;
                let mut pairs = Vec::with_capacity(sample_pts.len());
                for &(sx, sy) in &sample_pts {
                    let (ra, dec) = fwcs.pixel_to_sky(sx, sy);
                    let (rx, ry) = ref_wcs.sky_to_pixel(ra, dec)
                        .filter(|(x, y)| x.is_finite() && y.is_finite())
                        .ok_or_else(|| StageError::new("cannot project panel onto mosaic"))?;
                    pairs.push((rx, ry, sx, sy));
                }
                let ref_to_src = crate::register::fit_homography(&pairs)
                    .ok_or_else(|| StageError::new("cannot fit panel transform"))?;
                let src_to_ref = ref_to_src.invert()
                    .ok_or_else(|| StageError::new("singular panel transform"))?;
                Ok(Registration {
                    ref_to_src,
                    src_to_ref,
                    inliers,
                    rms_px,
                })
            })
            .collect();
        let mut accepted = 0;
        let mut regs = Vec::with_capacity(panels.len());
        for (i, panel) in panels.into_iter().enumerate() {
            match &panel {
                Ok(_) => accepted += 1,
                Err(reason) => log(&format!("mosaic: rejected sub #{}: {reason}", i + 1)),
            }
            regs.push(panel.ok());
        }
        if accepted < cfg.subs.len().min(2) {
            return Err(StageError::new(format!(
                "mosaic: registered {accepted} of {} subs. Check the rejection log, pointing and camera scale.",
                cfg.subs.len()
            )));
        }
        regs
    } else {
        let ref_index = RefIndex::new(&metrics[ref_idx_num].stars);
        // Register anchor frames (every 16th) in parallel first, then register all remaining
        // frames in parallel seeded by their nearest anchor's homography (fast-path skips
        // 11,480-triangle hashing for ~95%+ of frames while keeping exact 3-pass refinement).
        const ANCHOR_STRIDE: usize = 16;
        let anchor_indices: Vec<usize> = (0..metrics.len()).step_by(ANCHOR_STRIDE).collect();
        let anchors: Vec<Option<Registration>> = anchor_indices
            .par_iter()
            .map(|&i| {
                if i == ref_idx_num {
                    Some(Registration {
                        ref_to_src: Homography::identity(),
                        src_to_ref: Homography::identity(),
                        inliers: metrics[i].nbstars,
                        rms_px: 0.0,
                    })
                } else {
                    register_frame(&ref_index, &metrics[i].stars)
                }
            })
            .collect();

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
                } else if i % ANCHOR_STRIDE == 0 {
                    anchors[i / ANCHOR_STRIDE].clone()
                } else {
                    let a_idx = i / ANCHOR_STRIDE;
                    let seed = anchors
                        .get(a_idx)
                        .and_then(|r| r.as_ref().map(|reg| &reg.ref_to_src))
                        .or_else(|| {
                            anchors
                                .get(a_idx + 1)
                                .and_then(|r| r.as_ref().map(|reg| &reg.ref_to_src))
                        });
                    register_frame_with_seed(&ref_index, &m.stars, seed)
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
    // The reference always "registers" to itself, so one registered frame out of many means
    // nothing matched it: stacking it alone would quietly give a one-frame result.
    if cfg.subs.len() > 1 && reg_indices.len() < 2 {
        return Err(StageError::new(format!(
            "only the reference frame registered (of {} subs; reference #{} has {} stars): cloud, \
             trailing or a defocused session? Check the subs",
            cfg.subs.len(),
            ref_idx_num,
            metrics[ref_idx_num].nbstars
        )));
    }
    if reg_indices.len() * 2 < cfg.subs.len() {
        log(&format!(
            "WARNING: only {} of {} subs registered; look at the subs before trusting this stack",
            reg_indices.len(),
            cfg.subs.len()
        ));
    }

    let mut cuts = report.map(|_| vec![[false; 4]; metrics.len()]);
    let kept_indices = select_frames(
        &reg_indices,
        &metrics,
        cfg.keep_fwhm,
        cfg.keep_round,
        cfg.keep_bkg,
        cfg.keep_stars,
        |i, failed| {
            if let Some(cuts) = &mut cuts { cuts[i] = failed; }
        },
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
    if crop_coverage > 0 {
        log(&format!("stack: crop_coverage={crop_coverage}% uses max framing and an upright crop. Final bounds require integration."));
    }
    // Share the exact same rectangle between preview and integration. Partial
    // frames only affect the bounds, never kept_indices or the stack weights.
    let plan = (report.is_some() || cfg.framing == Framing::Coverage)
        .then(|| crate::coverage::CoveragePlan::new(w, h, &kept_regs));
    let canvas = match (&plan, cfg.framing) {
        (Some(plan), Framing::Coverage) => {
            let total = kept_regs.len();
            let partial = plan.wider.as_ref().map_or(0, |(_, ids)| ids.len());
            let full = total - partial;
            let canvas = plan.canvas()?;
            log(&format!(
                "coverage: {full}/{total} frames cover the full crop ({:.2}%), {partial} partial, all {total} retained before pixel rejection",
                100.0 * full as f64 / total as f64
            ));
            Ok(canvas)
        }
        _ => compute_canvas(w, h, &kept_regs, cfg.framing),
    };
    if let (Some(options), Some(cuts), Some(plan)) = (report, cuts, plan) {
        crate::stack_report::show(
            options, cfg, w, h, &metrics, &regs, &kept_indices, &cuts, &exposures,
            canvas.as_ref().ok().copied(), &plan, &mut log,
        );
        if preview {
            log("Preview complete. No stack written.");
            return Ok(None);
        }
    }
    let canvas = canvas?;
    log(&format!(
        "canvas: {}x{} (offset {}, {}) framing {:?}",
        canvas.width, canvas.height, canvas.ox, canvas.oy, cfg.framing
    ));

    // Per-channel normalization relative to reference frame + wFWHM weights.
    // For mosaics, use additive-only sky-floor matching (scale = 1.0) so bright-nebula
    // panels do not rescale dark-sky panels, plus 64-px smooth border feathering.
    let ref_med = metrics[ref_idx_num].rgb_median;
    let ref_mad = metrics[ref_idx_num].rgb_mad;
    let feather_px: f32 = if cfg.mosaic { 64.0 } else { 0.0 };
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
            if cfg.mosaic {
                sc[c] = 1.0;
                of[c] = ref_med[c] - m.rgb_median[c];
            } else {
                let s = (ref_mad[c] / m.rgb_mad[c].max(1e-6)).clamp(0.5, 2.0);
                sc[c] = s;
                of[c] = ref_med[c] - m.rgb_median[c] * s;
            }
        }
        scales.push(sc);
        offsets.push(of);
        weights.push(frame_weight(m));
    }

    // Keep only the selected frames (frees the RAM held by the others)
    store.keep(&kept_indices);
    // Read-ahead for the disk cache: a quarter of the RAM budget, at most 4 GB.
    store.set_read_budget((cfg.ram_budget_bytes as u64 / 4).min(4_000_000_000));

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

    let drizzle = cfg.drizzle.max(1);
    let out_w = canvas.width.checked_mul(drizzle).ok_or_else(|| StageError::new("stack width overflow"))?;
    let out_h = canvas.height.checked_mul(drizzle).ok_or_else(|| StageError::new("stack height overflow"))?;
    if out_w.checked_mul(out_h).is_none_or(|n| n > u32::MAX as usize) {
        return Err(StageError::new("stack exceeds 32-bit pixel indexing, reduce framing or drizzle"));
    }
    if drizzle > 1 {
        log(&format!(
            "stack: {drizzle}x CFA Bayer Drizzle (pixfrac {:.2}, output {out_w}x{out_h})",
            cfg.pixfrac
        ));
    }

    let mut maps = MapWriter::for_stack(
        &cfg.out, out_w, out_h, weights.len(), write_maps, crop_coverage > 0 || mosaic_depth.is_some(),
    )?;
    let gpu = gpu.filter(|g| {
        if let Err(e) = g.check_capacity(w, h, canvas, drizzle, &homographies, maps.is_some()) {
            log(&format!("stack: {e}. Falling back to Rayon CPU"));
            return false;
        }
        true
    });
    crate::pipeline::progress("rows", 0, out_h);
    let (backend, mut out_r, mut out_g, mut out_b) = if let Some(gpu) = gpu {
        let label = gpu.label();
        log(&format!("stack: {label} backend"));
        let (r, g, b) = if drizzle > 1 {
            gpu.stack_drizzle_with_maps(
                &store,
                w,
                h,
                bayer,
                drizzle,
                cfg.pixfrac,
                feather_px,
                canvas,
                &homographies,
                &scales,
                &offsets,
                &weights,
                cfg.sigma_low,
                cfg.sigma_high,
                maps.as_mut(),
            )?
        } else {
            gpu.stack_with_upload(
                &store,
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
                feather_px,
                true,
                maps.as_mut(),
                &mut log,
            )?
        };
        (label, r, g, b)
    } else {
        log("stack: Rayon CPU backend");
        let npix = out_w * out_h;
        let mut r = vec![0.0f32; npix];
        let mut g = vec![0.0f32; npix];
        let mut b = vec![0.0f32; npix];
        if drizzle > 1 {
            let strip_h_max = 64usize.min(out_h);
            let mut y0 = 0usize;
            while y0 < out_h {
                let sh = strip_h_max.min(out_h - y0);
                let off = y0 * out_w;
                let len = sh * out_w;
                let mut strip = maps.as_ref().map(|_| vec![PixelMaps::default(); len]);
                cpu_drizzle_strip(
                    &store,
                    w,
                    h,
                    bayer,
                    drizzle,
                    cfg.pixfrac,
                    feather_px,
                    canvas,
                    y0,
                    &homographies,
                    &scales,
                    &offsets,
                    &weights,
                    cfg.sigma_low,
                    cfg.sigma_high,
                    1 << 30,
                    &mut r[off..off + len],
                    &mut g[off..off + len],
                    &mut b[off..off + len],
                    strip.as_deref_mut(),
                )?;
                if let (Some(writer), Some(data)) = (&mut maps, strip) {
                    writer.write_strip(off, &data)?;
                }
                y0 += sh;
                crate::pipeline::progress("rows", y0, out_h);
            }
        } else {
            let strip_h_max = cpu_strip_height(canvas.width, homographies.len())?;
            let mut y0 = 0usize;
            while y0 < canvas.height {
                let sh = strip_h_max.min(canvas.height - y0);
                let off = y0 * canvas.width;
                let len = sh * canvas.width;
                let mut strip = maps.as_ref().map(|_| vec![PixelMaps::default(); len]);
                cpu_stack_strip(
                    &store,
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
                    feather_px,
                    &mut r[off..off + len],
                    &mut g[off..off + len],
                    &mut b[off..off + len],
                    strip.as_deref_mut(),
                )?;
                if let (Some(writer), Some(data)) = (&mut maps, strip) {
                    writer.write_strip(off, &data)?;
                }
                y0 += sh;
                crate::pipeline::progress("rows", y0, out_h);
            }
        }
        ("Rayon CPU".to_string(), r, g, b)
    };

    store.log_reads(&mut log);
    drop(store);

    // Output normalization matching Siril `-output_norm`: rescale [min, max] of populated
    // pixels into [0, 1] so downstream BGE / SPCC / stretch see the exact same dynamic range.
    let out_npix = out_w * out_h;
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
    crate::profile::report(|m| log(m));

    // The canvas uses the chosen reference grid even when selection later cuts that sub.
    let mut out_hdr = crate::fits::read_header(&cfg.subs[ref_idx_num])?;
    out_hdr.set_stack_exposures(kept_indices.iter().map(|&i| exposures[i]));
    // The sharpest frame can be from the last night. Only claim a start
    // time when all retained exposures have comparable FITS timestamps.
    out_hdr.remove("DATE-OBS");
    if let Some(Some(start)) = kept_indices.iter().map(|&i| observed[i]).min() {
        out_hdr.set_str("DATE-OBS", start.format("%Y-%m-%dT%H:%M:%S%.f").to_string());
    }
    if drizzle > 1 {
        let df = drizzle as f64;
        out_hdr.set_f64("DRIZZLE", df);
        if let Some(xp) = out_hdr.get_f64("XPIXSZ") {
            out_hdr.set_f64("XPIXSZ", xp / df);
        }
        if let Some(yp) = out_hdr.get_f64("YPIXSZ") {
            out_hdr.set_f64("YPIXSZ", yp / df);
        }
    }
    if let Some(mwcs) = mosaic_wcs {
        out_hdr.clear_wcs();
        out_hdr.set_str("CTYPE1", "RA---TAN");
        out_hdr.set_str("CTYPE2", "DEC--TAN");
        out_hdr.set_f64("EQUINOX", 2000.0);
        out_hdr.set_f64("CRVAL1", mwcs.crval1);
        out_hdr.set_f64("CRVAL2", mwcs.crval2);
        out_hdr.set_f64("CRPIX1", mwcs.crpix1);
        out_hdr.set_f64("CRPIX2", mwcs.crpix2);
        out_hdr.set_f64("CD1_1", mwcs.cd[0][0]);
        out_hdr.set_f64("CD1_2", mwcs.cd[0][1]);
        out_hdr.set_f64("CD2_1", mwcs.cd[1][0]);
        out_hdr.set_f64("CD2_2", mwcs.cd[1][1]);
        out_hdr.set_f64("RA", mwcs.crval1);
        out_hdr.set_f64("DEC", mwcs.crval2);
    }

    out_hdr.transform_wcs(canvas.ox, canvas.oy, drizzle);

    let method_str = if drizzle > 1 {
        format!("{drizzle}x CFA Bayer Drizzle pixfrac={:.2}", cfg.pixfrac)
    } else {
        "2-pass RCD".to_string()
    };
    let history = [format!(
        "darkroom v2 stack ({backend}, {} of {} frames, {method_str}, Winsorized)",
        kept_indices.len(), cfg.subs.len()
    )];
    if let Some(depth) = mosaic_depth {
        *depth = maps.as_mut().ok_or_else(|| StageError::new("missing mosaic coverage"))?
            .take_depth(out_w, out_h)?;
    }
    let (out_w, out_h) = if let Some(writer) = maps.as_mut().filter(|_| crop_coverage > 0) {
        let crop = writer.crop(out_w, out_h, crop_coverage)?;
        log(&format!(
            "coverage crop: {}x{} at x={}, y={} of {}x{}, at least {} of {} samples per colour before clipping ({}%)",
            crop.w, crop.h, crop.x, crop.y, out_w, out_h, crop.floor, crop.peak, crop.percent
        ));
        if crop.w * crop.h < out_w * out_h / 10 {
            log("WARNING: coverage crop keeps under 10% of the canvas. Check the result or lower --crop-coverage.");
        }
        if write_maps {
            let full = writer.full_path();
            write_rgb_f32_fits(&full, out_w, out_h, &out_r, &out_g, &out_b,
                Some(&out_hdr), Some(kept_indices.len()), &history)?;
        }
        crop.apply([&mut out_r, &mut out_g, &mut out_b], out_w, &mut out_hdr);
        (crop.w, crop.h)
    } else {
        (out_w, out_h)
    };
    write_rgb_f32_fits(&cfg.out, out_w, out_h, &out_r, &out_g, &out_b,
        Some(&out_hdr), Some(kept_indices.len()), &history)?;

    if let Some(writer) = maps.filter(|_| write_maps) {
        let dir = writer.finish(&cfg.out)?;
        log(&format!("stack: full-canvas diagnostic maps in {}", dir.display()));
    }
    let total_secs = t_total.elapsed().as_secs_f64();
    Ok(Some(StackSummary {
        total_subs: cfg.subs.len(),
        registered: reg_indices.len(),
        stacked: kept_indices.len(),
        width: out_w,
        height: out_h,
        backend,
        streaming: !cache_in_ram,
        mean_rms_px,
        pass1_secs,
        register_secs,
        stack_secs,
        total_secs,
    }))
}

/// Rows of a sub that `pass1_blocks` handles at a time: 32 rows of a 3840-pixel frame, with
/// the margins, are about 0.6 MB of f32, which stays in the CPU cache.
const PASS1_BLOCK_ROWS: usize = 32;

/// Pass 1 work on one sub whose pixel bytes are in `raw`, one block of rows at a time: decode,
/// calibrate, sample the colour statistics, bin the 2x2 luminance into `lum` and pack to f16
/// into `packed`. Doing all of it while a block is in the CPU cache moves far less data through
/// memory than whole-frame passes, which limit pass 1 on a PC with DDR4. The numbers are the
/// same as `decode_pixels`, `calibrate_cfa`, `cfa_channel_stats` and `pack_cfa_f16` on the
/// whole frame. Returns the per-colour median and MAD.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pass1_blocks(
    raw: &[u8],
    hdr: &crate::fits::FitsHeader,
    path: &std::path::Path,
    calib: &crate::calib::CalibrationContext,
    bayer: BayerPattern,
    block: &mut Vec<f32>,
    lum: &mut Vec<f32>,
    mut packed: Option<&mut [u16]>,
) -> Result<([f32; 3], [f32; 3])> {
    use crate::calib::{cfa_stats_step, channel_stats_from_samples, pack_cfa_f16_into};
    let (w, h) = (hdr.width, hdr.height);
    let eb = (hdr.bitpix.unsigned_abs() / 8) as usize;
    let (hw, hh) = (w / 2, h / 2);
    lum.resize(hw * hh, 0.0);
    let step = cfa_stats_step(w, h);
    let est = (w / step + 1) * (h / step + 1);
    let mut chans = [Vec::with_capacity(est), Vec::with_capacity(est * 2), Vec::with_capacity(est)];
    let mut y0 = 0;
    while y0 < h {
        let rows = PASS1_BLOCK_ROWS.min(h - y0);
        // Only bad-pixel repair reads samples outside the current block.
        let margin = if calib.bad_pixels.is_empty() { 0 } else { 2 };
        let src_y0 = y0.saturating_sub(margin);
        let src_y1 = (y0 + rows + margin).min(h);
        let src_rows = src_y1 - src_y0;
        block.resize(src_rows * w, 0.0);
        crate::fits::decode_pixels(
            &raw[src_y0 * w * eb..src_y1 * w * eb],
            hdr.bitpix,
            hdr.bscale,
            hdr.bzero,
            block,
            path,
        )?;
        calib.calibrate_cfa_rows(block, src_y0, src_rows, y0, rows);
        let v0 = (y0 - src_y0) * w;
        let valid = &block[v0..v0 + rows * w];
        crate::calib::check_calibrated(valid, path)?;

        // The pixels that `cfa_channel_stats` samples: rows k*step and k*step + 1, columns
        // j*step and j*step + 1.
        for r in 0..rows {
            let y = y0 + r;
            if y % step > 1 {
                continue;
            }
            let row = &valid[r * w..(r + 1) * w];
            let c0 = bayer.color(0, y) as usize;
            let c1 = bayer.color(1, y) as usize;
            for x in (0..w).step_by(step) {
                let v = row[x];
                if v.is_finite() {
                    chans[c0].push(v);
                }
                if x + 1 < w {
                    let v = row[x + 1];
                    if v.is_finite() {
                        chans[c1].push(v);
                    }
                }
            }
        }

        // 2x2 luminance for the row pairs that lie in this block (blocks start on even rows).
        let mut by = y0 / 2;
        while by < hh && 2 * by + 1 < y0 + rows {
            let r = 2 * by - y0;
            let row0 = &valid[r * w..(r + 1) * w];
            let row1 = &valid[(r + 1) * w..(r + 2) * w];
            let out = &mut lum[by * hw..(by + 1) * hw];
            for bx in 0..hw {
                let x = bx * 2;
                out[bx] = 0.25 * (row0[x] + row0[x + 1] + row1[x] + row1[x + 1]);
            }
            by += 1;
        }

        if let Some(p) = packed.as_deref_mut() {
            crate::profile::time(&crate::profile::P1_PACK, || {
                pack_cfa_f16_into(valid, &mut p[y0 * w..(y0 + rows) * w])
            });
        }
        y0 += rows;
    }
    Ok(channel_stats_from_samples(&mut chans))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_warped_strip_is_bounded_even_for_rotated_frames() {
        let sh = cpu_strip_height(3406, 1500).unwrap();
        assert_eq!(sh, 13);
        assert!(sh * 3406 * 1500 * 16 <= 1 << 30);
        assert!(cpu_strip_height(usize::MAX, 1500).is_err());
    }

    #[test]
    fn missing_temperature_uses_the_selected_master_even_with_duplicate_names() {
        let candidates = [
            (10.0, PathBuf::from("cold/master.fit")),
            (20.0, PathBuf::from("warm/master.fit")),
        ];
        assert_eq!(fallback_dark_index(Some(&candidates[1].1), &candidates), 1);
    }

    fn synthetic_frames(n: usize, w: usize, h: usize) -> Vec<Vec<u16>> {
        (0..n)
            .map(|f| {
                let mut cfa = vec![0.05f32; w * h];
                for y in 0..h {
                    for x in 0..w {
                        let mut v = 0.05 + 0.001 * f as f32 + 0.0002 * ((x * 7 + y * 13) % 11) as f32;
                        for &(sx, sy) in &[(32.0f32, 40.0f32), (90.0, 150.0), (20.0, 170.0)] {
                            let (dx, dy) = (x as f32 - sx, y as f32 - sy);
                            v += 0.4 * (-(dx * dx + dy * dy) / 6.0).exp();
                        }
                        cfa[y * w + x] = v;
                    }
                }
                pack_cfa_f16(&cfa)
            })
            .collect()
    }

    /// Small rotations and shifts, so each strip needs only part of each frame.
    fn turned(n: usize, w: usize, h: usize) -> Vec<Homography> {
        (0..n)
            .map(|f| {
                let a = 0.01 * f as f64;
                let (c, s) = (a.cos(), a.sin());
                let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
                Homography {
                    m: [c, -s, cx - c * cx + s * cy + 0.3 * f as f64, s, c, cy - s * cx - c * cy - 0.2 * f as f64, 0.0, 0.0, 1.0],
                }
            })
            .collect()
    }

    fn cpu_stack(store: &FrameStore, w: usize, h: usize, canvas: Canvas, homs: &[Homography], strip: usize) -> Vec<f32> {
        let n = store.len();
        let (scales, offsets, weights) = (vec![[1.0f32; 3]; n], vec![[0.0f32; 3]; n], vec![1.0f32; n]);
        let npix = canvas.width * canvas.height;
        let (mut r, mut g, mut b) = (vec![0.0f32; npix], vec![0.0f32; npix], vec![0.0f32; npix]);
        let mut y0 = 0;
        while y0 < canvas.height {
            let sh = strip.min(canvas.height - y0);
            let (o, l) = (y0 * canvas.width, sh * canvas.width);
            cpu_stack_strip(
                store, w, h, BayerPattern::Grbg, Interp::Bicubic, canvas, y0, homs, &scales, &offsets,
                &weights, 3.0, 3.0, 0.0, &mut r[o..o + l], &mut g[o..o + l], &mut b[o..o + l], None,
            )
            .unwrap();
            y0 += sh;
        }
        [r, g, b].concat()
    }

    fn store_of(frames: &[Vec<u16>], w: usize, h: usize, in_ram: bool, dir: &std::path::Path) -> FrameStore {
        let mut st = FrameStore::new(frames.len(), w, h, in_ram, dir).unwrap();
        for (i, f) in frames.iter().enumerate() {
            st.put(i, f.clone()).unwrap();
        }
        st
    }

    #[test]
    fn row_windows_match_the_whole_frame_ram_and_disk() {
        let (w, h, n) = (128usize, 200usize, 6usize);
        let frames = synthetic_frames(n, w, h);
        let homs = turned(n, w, h);
        let canvas = Canvas { ox: 4, oy: 6, width: w - 12, height: h - 16 };
        let dir = std::env::temp_dir().join(format!("darkroom-fs-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ram = store_of(&frames, w, h, true, &dir);
        let disk = store_of(&frames, w, h, false, &dir);
        // one strip covering the canvas reads (nearly) whole frames: the reference
        let whole = cpu_stack(&ram, w, h, canvas, &homs, canvas.height);
        let ram_strips = cpu_stack(&ram, w, h, canvas, &homs, 16);
        let disk_strips = cpu_stack(&disk, w, h, canvas, &homs, 16);
        assert_eq!(whole, ram_strips, "16-row strips differ from one strip");
        assert_eq!(ram_strips, disk_strips, "disk cache differs from RAM");
        drop(disk);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "disk cache file left behind");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn keep_selects_and_orders_frames() {
        let (w, h) = (16usize, 8usize);
        let frames: Vec<Vec<u16>> = (0..4).map(|i| vec![i as u16; w * h]).collect();
        let dir = std::env::temp_dir();
        for in_ram in [true, false] {
            let mut st = store_of(&frames, w, h, in_ram, &dir);
            st.keep(&[3, 1]);
            assert_eq!(st.len(), 2);
            assert_eq!(st.read_rows(0, 2, 3).unwrap(), vec![3u16; w * 3]);
            assert_eq!(st.read_rows(1, 0, 1).unwrap(), vec![1u16; w]);
            assert!(st.read_rows(0, 6, 3).is_err());
        }
    }

    #[test]
    fn disk_read_ahead_returns_the_same_rows_in_any_order() {
        let (w, h) = (16usize, 40usize);
        // Every pixel distinct: frame * 10000 + row * 100 + column
        let frames: Vec<Vec<u16>> =
            (0..3).map(|f| (0..w * h).map(|i| (f * 10000 + (i / w) * 100 + i % w) as u16).collect()).collect();
        let dir = std::env::temp_dir().join(format!("darkroom-readahead-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut st = store_of(&frames, w, h, false, &dir);
        st.keep(&[2, 0]);
        // 5 rows of read-ahead per frame: small enough to refill often, in both directions
        st.set_read_budget((2 * w * 2 * 5) as u64);
        let want = |f: usize, y0: usize, rows: usize| frames[f][y0 * w..(y0 + rows) * w].to_vec();
        for &(y0, rows) in &[(0, 3), (2, 3), (4, 2), (9, 7), (30, 10), (35, 5), (12, 4), (10, 3), (0, 40), (1, 1)] {
            assert_eq!(st.read_rows(0, y0, rows).unwrap(), want(2, y0, rows), "rows {y0}+{rows}");
            assert_eq!(st.read_rows(1, y0, rows).unwrap(), want(0, y0, rows), "rows {y0}+{rows}");
        }
        assert!(st.read_rows(0, 38, 3).is_err());
        drop(st);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rejection_and_effective_counts_follow_the_final_cuts() {
        let check = |values: &[f32], weights: &[f32], expected: [f32; 4]| {
            let mut counts = [f32::NAN; 4];
            let with = winsorized_weighted_mean(values, weights, 3., 3., Some(&mut counts));
            let without = winsorized_weighted_mean(values, weights, 3., 3., None);
            assert_eq!(with.to_bits(), without.to_bits());
            assert_eq!(counts, expected);
        };
        check(&[], &[], [0.; 4]);
        check(&[0.2], &[2.], [1., 0., 0., 1.]);
        check(&[0.1, 0.8], &[1., 3.], [2., 0., 0., 1.6]);
        check(&[0.3; 4], &[1.; 4], [4., 0., 0., 4.]);
        let mut values = [0.49, 0.51].repeat(20);
        values.extend([0., 1., 1.]);
        check(&values, &[1.; 43], [40., 1., 2., 40.]);
    }

    #[test]
    fn collapsed_spread_keeps_plateau_weights_and_rejects_spikes() {
        for n in [16, 64, 128, 256] {
            let mut weights = vec![1.; n];
            weights[0] = 3.;
            weights[n - 1] = 8.;
            for (level, spike, low, high) in [(0., 1., 0., 1.), (0.5, 0., 1., 0.)] {
                let mut values = vec![level; n];
                values[n - 1] = spike;
                let mut counts = [0.; 4];
                let value = winsorized_weighted_mean(&values, &weights, 3., 3., Some(&mut counts));
                assert_eq!(value, level);
                assert_eq!(value, winsorized_weighted_mean(&values, &weights, 3., 3., None));
                let kept = (n - 1) as f32;
                assert_eq!(counts, [kept, low, high, (kept + 2.).powi(2) / (kept + 8.)]);
            }
        }
        // Initially near-flat values still use all weights, even with tight cuts.
        let mut counts = [0.; 4];
        let value = winsorized_weighted_mean(&[0., 0., 1e-7], &[1., 1., 2.], 1., 1., Some(&mut counts));
        assert_eq!(value, 5e-8);
        assert_eq!(counts, [3., 0., 0., 16. / 6.]);
    }

    #[test]
    fn gpu_preserves_dim_samples_near_a_rejection_cut() {
        let Ok(gpu) = GpuStacker::try_new() else { return };
        let (w, h) = (32, 32);
        // At this brightness one binary16 step is 1/131072. Rounding these
        // quarter-step offsets to half pushes the brightest sample past 3σ.
        let samples = [163, 167, 159, 170, 176, 139, 189, 150, 222]
            .map(|q| (4096 + q) as f32 / 524288.);
        let n = samples.len();
        let frames = vec![vec![0; w * h]; n];
        let store = store_of(&frames, w, h, true, &std::env::temp_dir());
        let canvas = Canvas { ox: 0, oy: 0, width: w, height: h };
        let weights = [1.; 9];
        let rounded = samples.map(|v| f16_to_f32(crate::calib::f32_to_f16(v)));
        let mut counts = [0.; 4];
        winsorized_weighted_mean(&rounded, &weights, 3., 3., Some(&mut counts));
        assert_eq!(counts[2], 1.);
        let expected = winsorized_weighted_mean(&samples, &weights, 3., 3., Some(&mut counts));
        assert_eq!(counts, [9., 0., 0., 9.]);
        let (r, g, b) = gpu.stack_with_upload(
            &store, w, h, BayerPattern::Grbg, Interp::Bicubic, canvas,
            &vec![Homography::identity(); n], &[[1.; 3]; 9], &samples.map(|v| [v, -v, 2. * v]),
            &weights, 3., 3., 0., false, None, &mut |_| {},
        ).unwrap();
        for (plane, value) in [(r, expected), (g, -expected), (b, 2. * expected)] {
            assert!((plane[0] - value).abs() < 1e-8, "{} vs {value}", plane[0]);
        }
    }

    #[test]
    fn gpu_keeps_fractional_warp_at_large_canvas_coordinates() {
        let Ok(gpu) = GpuStacker::try_new() else { return };
        let (w, h) = (3104, 32);
        let mut cfa = vec![0.; w * h];
        for row in cfa.chunks_mut(w) {
            row[3072] = 0.25;
            row[3073..].fill(1.);
        }
        let store = store_of(&[pack_cfa_f16(&cfa)], w, h, true, &std::env::temp_dir());
        let canvas = Canvas { ox: 3072, oy: 0, width: 16, height: h };
        // This scale rounds to 1 in f32. Its displacement at x=3072 is still measurable.
        let mut hom = Homography::identity();
        hom.m[0] += 2f64.powi(-25);
        let expected = cpu_stack(&store, w, h, canvas, &[hom], h)[canvas.width * (h + 16)];
        assert!((expected - 0.25).abs() > 1e-5);
        let (_, green, _) = gpu.stack_with_upload(
            &store, w, h, BayerPattern::Grbg, Interp::Bicubic, canvas, &[hom],
            &[[1.; 3]], &[[0.; 3]], &[1.], 3., 3., 0., false, None, &mut |_| {},
        ).unwrap();
        assert!((green[16 * canvas.width] - expected).abs() < 3e-6);
    }

    #[test]
    fn gpu_collapsed_spread_matches_cpu_for_rgb_and_drizzle() {
        let Ok(gpu) = GpuStacker::try_new() else { return };
        eprintln!("Testing clipping on {} ({})", gpu.adapter_name, gpu.backend_name);
        let (w, h, n) = (48, 36, 64);
        let frames = vec![pack_cfa_f16(&vec![0.; w * h]); n];
        let dir = std::env::temp_dir();
        let store = store_of(&frames, w, h, true, &dir);
        let canvas = Canvas { ox: 0, oy: 0, width: w, height: h };
        let homs = vec![Homography::identity(); n];
        let scales = vec![[1.; 3]; n];
        // Green varies by one f16 step above the smallest normal value.
        // Red and blue have isolated spikes in opposite directions.
        let green = 1. / 16384.;
        let mut offsets = vec![[0., green, 0.5]; n];
        offsets[n - 1] = [1., green + 1. / 16777216., 0.];
        let mut weights = vec![1.; n];
        weights[0] = 3.;
        weights[n - 1] = 8.;
        let mut expected = [[0.; 4]; 3];
        let values: [f32; 3] = std::array::from_fn(|c| {
            let samples: Vec<_> = offsets.iter().map(|rgb| rgb[c]).collect();
            winsorized_weighted_mean(&samples, &weights, 3., 3., Some(&mut expected[c]))
        });
        for (scale, shared) in [(1, false), (1, true), (2, false)] {
            let (ow, oh) = (w * scale, h * scale);
            let path = crate::paths::temp_beside(&dir.join("clip-test.fit"));
            let mut writer = MapWriter::new(&path, ow, oh, n).unwrap();
            let (r, g, b) = if scale == 1 {
                gpu.stack_with_upload(
                    &store, w, h, BayerPattern::Grbg, Interp::Bicubic, canvas, &homs,
                    &scales, &offsets, &weights, 3., 3., 0., shared, Some(&mut writer), &mut |_| {},
                )
            } else {
                gpu.stack_drizzle_with_maps(
                    &store, w, h, BayerPattern::Grbg, scale, 1., 0., canvas, &homs,
                    &scales, &offsets, &weights, 3., 3., Some(&mut writer),
                )
            }.unwrap();
            // With identity drizzle, sample each colour at its own GRBG site.
            let pixels = [(25, 18), (24, 18), (24, 19)].map(|(x, y)| scale * (y * ow + x));
            for (c, plane) in [&r, &g, &b].iter().enumerate() {
                assert!((plane[pixels[c]] - values[c]).abs() < 1e-9, "scale {scale}, channel {c}");
            }
            write_rgb_f32_fits(&path, ow, oh, &r, &g, &b, None, Some(n), &[]).unwrap();
            let maps = writer.finish(&path).unwrap();
            for (k, name) in ["coverage", "rejected_low", "rejected_high", "effective"].iter().enumerate() {
                let data = read_fits(&maps.join(format!("{name}.fit"))).unwrap().data;
                for c in 0..3 {
                    let actual = data[c * ow * oh + pixels[c]];
                    assert!((actual - expected[c][k]).abs() < 1e-4, "scale {scale}, {name}[{c}] = {actual}");
                }
            }
            std::fs::remove_file(path).unwrap();
            std::fs::remove_dir_all(maps).unwrap();
        }
    }

    #[test]
    fn gpu_maps_count_clips_per_channel_and_exclude_missing_samples() {
        let Ok(gpu) = GpuStacker::try_new() else { return };
        let (w, h, n) = (48, 36, 43);
        let frames: Vec<_> = (0..n).map(|_| pack_cfa_f16(&vec![0.5; w * h])).collect();
        let dir = std::env::temp_dir();
        let store = store_of(&frames, w, h, true, &dir);
        let canvas = Canvas { ox: -4, oy: 0, width: w, height: h };
        let mut offsets = vec![[0.; 3]; n];
        for (i, offset) in offsets[..40].iter_mut().enumerate() {
            *offset = [if i % 2 == 0 { 0.01 } else { -0.01 }; 3];
        }
        offsets[40] = [-0.5, 0.5, 0.];
        offsets[41] = [0.5, -0.5, 0.];
        offsets[42] = [0.5, 0., 0.];
        let path = crate::paths::temp_beside(&dir.join("map-test.fit"));
        let mut writer = MapWriter::new(&path, w, h, n).unwrap();
        let run = |maps| gpu.stack_with_upload(
            &store, w, h, BayerPattern::Grbg, Interp::Bicubic, canvas, &vec![Homography::identity(); n],
            &vec![[1.; 3]; n], &offsets, &vec![1.; n], 3., 3., 0., true, maps, &mut |_| {},
        ).unwrap();
        let baseline = run(None);
        let (r, g, b) = run(Some(&mut writer));
        assert!(baseline == (r.clone(), g.clone(), b.clone()));
        write_rgb_f32_fits(&path, w, h, &r, &g, &b, None, Some(n), &[]).unwrap();
        let maps = writer.finish(&path).unwrap();
        for (name, expected) in [
            ("coverage", [40., 41., 43.]), ("effective", [40., 41., 43.]),
            ("rejected_low", [1., 1., 0.]), ("rejected_high", [2., 1., 0.]),
        ] {
            let data = read_fits(&maps.join(format!("{name}.fit"))).unwrap().data;
            for (plane, count) in data.chunks_exact(w * h).zip(expected) {
                for row in plane.chunks_exact(w) {
                    assert!(row[..4].iter().all(|&x| x == 0.));
                    assert!(row[4..].iter().all(|&x| (x - count).abs() < 1e-4), "{name}: {row:?}");
                }
            }
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir_all(maps).unwrap();
    }

    #[test]
    fn coverage_uses_partial_frame_only_where_it_overlaps() {
        let (w, h, n) = (64, 48, 20);
        // Alternating levels keep both values inside the clipping thresholds.
        // The last bright frame starts at column 7 in the reference.
        let frames: Vec<_> = (0..n).map(|i| {
            pack_cfa_f16(&vec![if i % 2 == 0 { 0.25 } else { 0.5 }; w * h])
        }).collect();
        let store = store_of(&frames, w, h, true, &std::env::temp_dir());
        let mut homs = vec![Homography::identity(); n];
        homs[n - 1].m[2] = -7.0;
        let regs: Vec<_> = homs.iter().map(|&ref_to_src| Registration {
            ref_to_src, src_to_ref: ref_to_src.invert().unwrap(), inliers: 10, rms_px: 0.,
        }).collect();
        let refs: Vec<_> = regs.iter().collect();
        let canvas = compute_canvas(w, h, &refs, Framing::Coverage).unwrap();
        assert_eq!((canvas.ox, canvas.oy, canvas.width, canvas.height), (0, 0, w, h));
        assert_eq!(compute_canvas(w, h, &refs, Framing::Min).unwrap().width, w - 7);
        let check = |pixels: &[f32]| {
            for (i, &value) in pixels.iter().enumerate() {
                let expected = if i % w < 7 { 7.0 / 19.0 } else { 7.5 / 20.0 };
                assert!((value - expected).abs() < 1e-5, "sample {i} = {value}, expected {expected}");
            }
        };
        check(&cpu_stack(&store, w, h, canvas, &homs, 13));
        if let Ok(gpu) = GpuStacker::try_new() {
            let (r, g, b) = gpu.stack_all_strips(
                &store, w, h, BayerPattern::Grbg, Interp::Bicubic, canvas, &homs,
                &vec![[1.; 3]; n], &vec![[0.; 3]; n], &vec![1.; n], 3., 3., 0., &mut |_| {},
            ).unwrap();
            for channel in [&r, &g, &b] { check(channel); }
        }
    }

    #[test]
    fn wgpu_and_cpu_stack_match_on_synthetic_frames() {
        let (w, h, n) = (128usize, 200usize, 6usize);
        let frames = synthetic_frames(n, w, h);
        let homs = turned(n, w, h);
        let canvas = Canvas { ox: 4, oy: 6, width: w - 12, height: h - 16 };
        let dir = std::env::temp_dir();
        let store = store_of(&frames, w, h, true, &dir);
        let cpu = cpu_stack(&store, w, h, canvas, &homs, 16);
        if let Ok(gpu) = GpuStacker::try_new() {
            let (scales, offsets, weights) = (vec![[1.0f32; 3]; n], vec![[0.0f32; 3]; n], vec![1.0f32; n]);
            let (gr, gg, gb) = gpu
                .stack_all_strips(
                    &store, w, h, BayerPattern::Grbg, Interp::Bicubic, canvas, &homs, &scales,
                    &offsets, &weights, 3.0, 3.0, 0.0, &mut |_| {},
                )
                .unwrap();
            let g = [gr, gg, gb].concat();
            // GPU stores warped strip_all in f16 (8 B/px) for 2x bandwidth and taller strips,
            // so 99.9%+ of pixels agree to < 1e-4 (f16 ULP), while a tiny number of pixels on
            // steep 6-frame star edges can cross the 3-sigma clip boundary by 1 f16 ULP.
            let mut diffs: Vec<f32> = cpu.iter().zip(&g).map(|(a, b)| (a - b).abs()).collect();
            diffs.sort_by(|a, b| a.total_cmp(b));
            let p999 = diffs[(diffs.len() * 999) / 1000];
            let mean_diff: f32 = diffs.iter().sum::<f32>() / diffs.len() as f32;
            assert!(p999 < 1e-4, "wgpu vs CPU p99.9 diff = {p999}");
            assert!(mean_diff < 1e-5, "wgpu vs CPU mean diff = {mean_diff}");
            assert!(g.iter().any(|&v| v > 0.2), "GPU stack lost the stars");
        }
    }

    #[test]
    fn rotated_gpu_batches_preserve_pixels_and_maps() {
        let Ok(mut gpu) = GpuStacker::try_new() else { return };
        let (w, h, n) = (96, 96, 10);
        let frames = synthetic_frames(n, w, h);
        let dir = std::env::temp_dir();
        let store = store_of(&frames, w, h, true, &dir);
        let mut homs = turned(n, w, h);
        homs[0].m = [0., -1., 95., 1., 0., 0., 0., 0., 1.];
        let canvas = Canvas { ox: 0, oy: 0, width: w, height: h };
        let make = |gpu: &GpuStacker| {
            gpu.check_capacity(w, h, canvas, 1, &homs, true).unwrap();
            let path = crate::paths::temp_beside(&dir.join("rotated-bands.fit"));
            let mut maps = MapWriter::new(&path, w, h, n).unwrap();
            let (r, g, b) = gpu.stack_with_upload(
                &store, w, h, BayerPattern::Grbg, Interp::Bicubic, canvas, &homs,
                &[[1.; 3]; 10], &[[0.; 3]; 10], &[1.; 10], 3., 3., 0., true,
                Some(&mut maps), &mut |_| {},
            ).unwrap();
            write_rgb_f32_fits(&path, w, h, &r, &g, &b, None, None, &[]).unwrap();
            let folder = maps.finish(&path).unwrap();
            let values = ["coverage", "rejected_low", "rejected_high", "effective"].map(|name| {
                std::fs::read(folder.join(format!("{name}.fit"))).unwrap()
            });
            std::fs::remove_dir_all(folder).unwrap();
            std::fs::remove_file(path).unwrap();
            (r, g, b, values)
        };
        let slot = (w * h * 8) as u64;
        gpu.max_storage_binding = 8 * slot;
        let reference = make(&gpu);
        for count in [2, 1] {
            gpu.max_storage_binding = count * slot;
            assert!(make(&gpu) == reference, "changed pixels or maps at {count} slots");
        }
        gpu.max_storage_binding = slot - 1;
        assert!(gpu.check_capacity(w, h, canvas, 1, &homs, true).is_err());
        assert!(gpu.check_capacity(w, h, canvas, 2, &homs, true).is_ok());
    }

    #[test]
    fn shared_cfa_rotates_across_groups_and_retries_with_staging() {
        let Ok(mut gpu) = GpuStacker::try_new() else {
            return;
        };
        if !gpu.supports_shared_cfa() {
            return;
        }

        let (w, h, n) = (128, 540, 5);
        let frames = synthetic_frames(n, w, h);
        let homs = turned(n, w, h);
        let canvas = Canvas { ox: 4, oy: 6, width: w - 12, height: 512 };
        let store = store_of(&frames, w, h, true, &std::env::temp_dir());
        let scales = vec![[1.0; 3]; n];
        let offsets = vec![[0.0; 3]; n];
        let weights = vec![1.0; n];
        // Five groups per strip make the next strip start on the other slot.
        gpu.test_cfa_group_cap = Some(40_000);
        let run = |gpu: &GpuStacker, request_shared| {
            let mut messages = Vec::new();
            let (r, g, b) = gpu.stack_with_upload(
                &store, w, h, BayerPattern::Grbg, Interp::Bicubic, canvas,
                &homs, &scales, &offsets, &weights, 3.0, 3.0, 0.0, request_shared, None,
                &mut |message| messages.push(message.to_owned()),
            ).unwrap();
            let pixels = r.into_iter().chain(g).chain(b).map(f32::to_bits).collect::<Vec<_>>();
            (pixels, messages)
        };

        let (staged, messages) = run(&gpu, false);
        assert!(messages.iter().any(|m| m.contains("staged CFA uploads (10 groups across 2 strips)")), "{messages:?}");
        let (shared, messages) = run(&gpu, true);
        assert!(messages.iter().any(|m| m.contains("shared CFA uploads (10 groups across 2 strips)")), "{messages:?}");
        assert!(!messages.iter().any(|m| m.contains("retrying")), "{messages:?}");
        assert!(shared == staged, "shared and staged pixels differ");

        gpu.test_fail_shared_upload = Some(7);
        let (retried, messages) = run(&gpu, true);
        assert!(messages.iter().any(|m| m.contains("injected shared upload failure") && m.contains("retrying")), "{messages:?}");
        assert!(messages.iter().any(|m| m.contains("staged CFA uploads (10 groups across 2 strips)")), "{messages:?}");
        assert!(retried == staged, "staged retry pixels differ");
        // A missing source is independent of the upload method.
        gpu.test_fail_shared_upload = None;
        let missing = FrameStore::new(n, w, h, true, &std::env::temp_dir()).unwrap();
        let mut messages = Vec::new();
        let error = gpu.stack_with_upload(
            &missing, w, h, BayerPattern::Grbg, Interp::Bicubic, canvas,
            &homs, &scales, &offsets, &weights, 3.0, 3.0, 0.0, true, None,
            &mut |message| messages.push(message.to_owned()),
        ).unwrap_err();
        assert!(error.to_string().contains("frame was dropped"), "{error}");
        assert!(!messages.iter().any(|m| m.contains("retrying") || m.contains("staged CFA")), "{messages:?}");
        println!("verified 10 shared groups across 2 strips and staged retry after the seventh upload failed");
    }

    #[test]
    fn drizzle_subdivision_preserves_sampling() {
        let (w, h, n) = (96, 128, 4);
        let store = store_of(&synthetic_frames(n, w, h), w, h, true, &std::env::temp_dir());
        let canvas = Canvas { ox: 5, oy: 7, width: 85, height: 108 };
        let homs = vec![Homography { m: [0., -1., 95., 1., 0., 0., 0., 0., 1.] }; n];
        let run = |budget| {
            let mut channels = vec![0.; 3 * 2 * canvas.width * 8];
            let mut maps = vec![PixelMaps::default(); 2 * canvas.width * 8];
            let (r, gb) = channels.split_at_mut(2 * canvas.width * 8);
            let (g, b) = gb.split_at_mut(r.len());
            cpu_drizzle_strip(&store, w, h, BayerPattern::Grbg, 2, 0.8, 64., canvas, 0, &homs,
                &[[1.; 3]; 4], &[[0.; 3]; 4], &[1.; 4], 3., 3., budget, r, g, b, Some(&mut maps)).unwrap();
            (channels, maps)
        };
        let expected = run(1 << 30);
        assert!(expected.0.iter().any(|&v| v > 0.));
        assert!(expected.1.iter().flatten().any(|v| v[0] > 0.));
        assert_eq!(expected, run(40_000));
    }

    #[test]
    fn wgpu_and_cpu_drizzle_match_on_synthetic_frames() {
        for feather in [0.0, 64.0] {
            compare_drizzle(feather);
        }
    }

    fn compare_drizzle(feather: f32) {
        let (w, h, n) = (96usize, 128usize, 16usize);
        let frames = synthetic_frames(n, w, h);
        // Dithered sub-pixel shifts + small rotations so every Bayer channel has dense 2x coverage
        let homs: Vec<Homography> = (0..n)
            .map(|f| {
                let a = 0.004 * f as f64;
                let (c, s) = (a.cos(), a.sin());
                let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
                let dx = ((f % 4) as f64) * 0.5 - 0.75;
                let dy = ((f / 4) as f64) * 0.5 - 0.75;
                Homography {
                    m: [c, -s, cx - c * cx + s * cy + dx, s, c, cy - s * cx - c * cy + dy, 0.0, 0.0, 1.0],
                }
            })
            .collect();
        let canvas = Canvas { ox: 4, oy: 6, width: w - 12, height: h - 16 };
        let scale = 2usize;
        let pixfrac = 0.8f32;
        let out_w = canvas.width * scale;
        let out_h = canvas.height * scale;
        let npix = out_w * out_h;
        let dir = std::env::temp_dir();
        let store = store_of(&frames, w, h, true, &dir);
        let (scales, offsets, weights) = (vec![[1.0f32; 3]; n], vec![[0.0f32; 3]; n], vec![1.0f32; n]);

        let (mut cr, mut cg, mut cb) = (vec![0.0f32; npix], vec![0.0f32; npix], vec![0.0f32; npix]);
        let mut y0 = 0;
        while y0 < out_h {
            let sh = 32.min(out_h - y0);
            let (o, l) = (y0 * out_w, sh * out_w);
            cpu_drizzle_strip(
                &store, w, h, BayerPattern::Grbg, scale, pixfrac, feather, canvas, y0, &homs, &scales,
                &offsets, &weights, 3.0, 3.0, 1 << 30, &mut cr[o..o + l], &mut cg[o..o + l], &mut cb[o..o + l], None,
            )
            .unwrap();
            y0 += sh;
        }
        let cpu = [cr, cg, cb].concat();
        assert!(cpu.iter().any(|&v| v > 0.2), "CPU drizzle lost the stars");

        if let Ok(gpu) = GpuStacker::try_new() {
            let (gr, gg, gb) = gpu
                .stack_all_strips_drizzle(
                    &store, w, h, BayerPattern::Grbg, scale, pixfrac, feather, canvas, &homs, &scales,
                    &offsets, &weights, 3.0, 3.0,
                )
                .unwrap();
            let mut writer = MapWriter::new(&dir.join("drizzle.fit"), out_w, out_h, n).unwrap();
            let with_maps = gpu.stack_drizzle_with_maps(
                &store, w, h, BayerPattern::Grbg, scale, pixfrac, feather, canvas, &homs, &scales,
                &offsets, &weights, 3., 3., Some(&mut writer),
            ).unwrap();
            assert!(with_maps.0 == gr && with_maps.1 == gg && with_maps.2 == gb);
            let g = [gr, gg, gb].concat();
            let mut diffs: Vec<f32> = cpu.iter().zip(&g).map(|(a, b)| (a - b).abs()).collect();
            diffs.sort_by(|a, b| a.total_cmp(b));
            let p999 = diffs[(diffs.len() * 999) / 1000];
            let mean_diff: f32 = diffs.iter().sum::<f32>() / diffs.len() as f32;
            assert!(p999 < 2e-4, "wgpu vs CPU drizzle p99.9 diff = {p999}");
            assert!(mean_diff < 2e-5, "wgpu vs CPU drizzle mean diff = {mean_diff}");
            assert!(g.iter().any(|&v| v > 0.2), "GPU drizzle lost the stars");
        }
    }
}

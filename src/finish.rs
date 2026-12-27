//! Recombine a StarNet starless image with reduced stars, plus final polish, crop, and Oklab recolour.

use std::path::Path;

use rayon::prelude::*;

use crate::config::CropSpec;
use crate::error::{Result, StageError};
use crate::image_io::{
    check_finite, gaussian_blur_2d, grey_erosion_box3, median_f32, percentile_f32, read_tiff_rgb,
    write_jpeg_rgb, write_tiff_u16_rgb, BorderMode, RgbImage,
};

#[derive(Debug, Clone, PartialEq)]
pub struct FinishParams {
    pub gamma: f64,
    pub star_strength: f64,
    pub mid: f64,
    pub sat: f64,
    pub yb: f64,
    pub core: f64,
    pub sharpen: f64,
    pub sharpen_radius: f64,
    pub black: f64,
    /// Width of a soft knee at `black` (0 = hard clip).
    pub black_knee: f64,
    pub chroma: f64,
    pub erode: usize,
    pub neutral: bool,
    pub crop: CropSpec,
    pub crop_center: Option<(usize, usize)>,
    pub crop_scale: f64,
    pub stars: String, // "reduce" | "keep"
    pub blue_shift: f64,
    pub core_white: f64,
    /// Compress the large-scale brightness of the bright parts of the starless layer and
    /// strengthen their small-scale detail (0 = off).
    pub hdr: f64,
    /// Take a green cast out of the finished image, 0 (off) to 1.
    pub green: f64,
    /// Dual-band colour palette for the nebula/starless layer: "rgb" | "hoo" | "foraxx".
    pub palette: String,
}

impl Default for FinishParams {
    fn default() -> Self {
        Self {
            gamma: 1.6,
            star_strength: 0.95,
            mid: 0.45,
            sat: 1.2,
            yb: 1.8,
            core: 0.3,
            sharpen: 0.8,
            sharpen_radius: 2.0,
            black: 0.02,
            black_knee: 0.0,
            chroma: 0.0,
            erode: 0,
            neutral: true,
            crop: CropSpec::None,
            crop_center: None,
            crop_scale: 1.0,
            stars: "reduce".into(),
            blue_shift: 0.0,
            core_white: 0.0,
            hdr: 0.0,
            green: 0.0,
            palette: "rgb".into(),
        }
    }
}

/// Remap an RGB buffer to a dual-band narrowband palette (`"hoo"` or `"foraxx"`).
/// For `"rgb"` (or any other value) the buffer is left untouched.
///
/// Assumes an OSC dual-band filter (e.g. Seestar LP / L-eXtreme / L-eNhance) where
/// H-alpha lands in R and OIII lands in G and B (`OIII = 0.5 * (G + B)`).
pub fn apply_palette(data: &mut [f32], palette: &str) {
    match palette {
        "hoo" => {
            data.par_chunks_mut(3).for_each(|px| {
                let ha = px[0].clamp(0.0, 1.0);
                let oiii = (0.5 * (px[1] + px[2])).clamp(0.0, 1.0);
                px[0] = ha;
                px[1] = oiii;
                px[2] = oiii;
            });
        }
        "foraxx" => {
            // Dynamic Foraxx HOO palette:
            //   R = Ha
            //   G = mix * Ha + (1 - mix) * OIII, where mix = (Ha * OIII)^(1 - Ha * OIII)
            //   B = OIII
            data.par_chunks_mut(3).for_each(|px| {
                let ha = px[0].clamp(0.0, 1.0);
                let oiii = (0.5 * (px[1] + px[2])).clamp(0.0, 1.0);
                let ho = (ha * oiii).clamp(0.0, 1.0);
                let mix = if ho > 0.0 { ho.powf(1.0 - ho) } else { 0.0 };
                let g = (mix * ha + (1.0 - mix) * oiii).clamp(0.0, 1.0);
                px[0] = ha;
                px[1] = g;
                px[2] = oiii;
            });
        }
        _ => {}
    }
}

/// Black point with an optional soft knee. With `knee` = 0 it is the plain clip
/// (x - b) / (1 - b). With a knee of width w it uses g(x) = ((x - b) + sqrt((x - b)^2 + w^2)) / 2,
/// rescaled so 0 stays 0 and 1 stays 1: values well below `b` are compressed toward 0 instead
/// of cut, so faint glow around a target fades into the sky without a step.
#[derive(Debug, Clone, Copy)]
pub struct BlackPoint {
    b: f32,
    w2: f32,
    g0: f32,
    inv: f32,
}

impl BlackPoint {
    pub fn new(b: f32, knee: f32) -> Self {
        let w2 = knee * knee;
        let g = |x: f32| 0.5 * ((x - b) + ((x - b) * (x - b) + w2).sqrt());
        let g0 = g(0.0);
        let inv = 1.0 / (g(1.0) - g0).max(1e-12);
        Self { b, w2, g0, inv }
    }

    #[inline]
    pub fn apply(&self, x: f32) -> f32 {
        if self.w2 == 0.0 {
            // The plain clip, computed exactly as before the knee existed.
            return ((x - self.b) * (1.0 / (1.0 - self.b))).clamp(0.0, 1.0);
        }
        let d = x - self.b;
        let g = 0.5 * (d + (d * d + self.w2).sqrt());
        ((g - self.g0) * self.inv).clamp(0.0, 1.0)
    }
}

#[inline]
fn mtf(m: f32, x: f32) -> f32 {
    ((m - 1.0) * x) / ((2.0 * m - 1.0) * x - m)
}

#[inline]
fn screen(a: f32, b: f32) -> f32 {
    1.0 - (1.0 - a) * (1.0 - b)
}

fn sky_sigma(lum: &[f32], sky: f32) -> f32 {
    let mut copy = lum.to_vec();
    let p60 = percentile_f32(&mut copy, 60.0);
    let mut devs: Vec<f32> = lum
        .iter()
        .filter(|&&v| v < p60)
        .map(|&v| (v - sky).abs())
        .collect();
    if devs.is_empty() {
        return 1e-3;
    }
    let s = 1.4826 * median_f32(&mut devs);
    if s.is_finite() { s.max(1e-3) } else { 1e-3 }
}

fn galaxy_mask(lum: &[f32], w: usize, h: usize, sky: f32, sig: f32) -> Vec<f32> {
    let blurred = gaussian_blur_2d(lum, w, h, 4.0, BorderMode::Reflect, None);
    let denom = 6.0 * sig;
    let offset = sky + 2.0 * sig;
    blurred
        .into_par_iter()
        .map(|v| ((v - offset) / denom).clamp(0.0, 1.0))
        .collect()
}

/// Box mean with half-sample symmetric borders. Keep the running sums
/// in f64 and round to f32 between passes, as in the transposed version.
pub fn box_mean(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let reflect = |i: isize, len: usize| {
        let period = 2 * len as isize;
        let k = i.rem_euclid(period);
        k.min(period - 1 - k) as usize
    };
    let n = (2 * r + 1) as f64;
    let radius = r as isize;
    // Reuse the column pairs for every row, including radii larger than w.
    let shifts: Vec<_> = (1..w).map(|x| {
        (reflect(x as isize + radius, w), reflect(x as isize - 1 - radius, w))
    }).collect();
    let mut rows = vec![0.0; w * h];
    rows.par_chunks_mut(w).enumerate().for_each(|(y, dst)| {
        let row = &src[y * w..(y + 1) * w];
        let mut sum: f64 = (-radius..=radius).map(|i| row[reflect(i, w)] as f64).sum();
        dst[0] = (sum / n) as f32;
        for (v, &(add, remove)) in dst[1..].iter_mut().zip(&shifts) {
            sum += row[add] as f64 - row[remove] as f64;
            *v = (sum / n) as f32;
        }
    });

    // One accumulator per column lets both input and output stream in row
    // order, without two full-image transposes or restarting sums mid-column.
    let row = |i| {
        let start = reflect(i, h) * w;
        &rows[start..start + w]
    };
    // Match the signed-zero identity of the horizontal iterator sum.
    let mut sums = vec![-0.0f64; w];
    for i in -radius..=radius {
        for (sum, &v) in sums.iter_mut().zip(row(i)) {
            *sum += v as f64;
        }
    }
    let mut out = vec![0.0; w * h];
    for (y, dst) in out.chunks_exact_mut(w).enumerate() {
        if y != 0 {
            let add = row(y as isize + radius);
            let remove = row(y as isize - 1 - radius);
            for x in 0..w {
                sums[x] += add[x] as f64 - remove[x] as f64;
            }
        }
        for (v, &sum) in dst.iter_mut().zip(&sums) {
            *v = (sum / n) as f32;
        }
    }
    out
}

/// Self-guided filter (He, Sun and Tang): an edge-preserving blur of `p`. Edges with a local
/// variance well above `eps` are kept, so a base layer made with it leaves no halo at the edge
/// of a bright region, unlike a Gaussian.
pub fn guided_self(p: &[f32], w: usize, h: usize, r: usize, eps: f32) -> Vec<f32> {
    let pp: Vec<f32> = p.par_iter().map(|v| v * v).collect();
    // Reuse the two moment planes for the linear coefficients. Keep the
    // operation order identical to the separate-plane guided filter.
    let mut a = box_mean(p, w, h, r);
    let mut b = box_mean(&pp, w, h, r);
    drop(pp);
    a.par_iter_mut().zip(b.par_iter_mut()).for_each(|(mi, mii)| {
        let var = (*mii - *mi * *mi).max(0.0);
        let coefficient = var / (var + eps);
        *mii = *mi - coefficient * *mi;
        *mi = coefficient;
    });
    let mut ma = box_mean(&a, w, h, r);
    drop(a);
    let mb = box_mean(&b, w, h, r);
    ma.par_iter_mut().zip(p.par_iter().zip(mb.par_iter()))
        .for_each(|(aa, (&v, &bb))| *aa = *aa * v + bb);
    ma
}

pub const HDR_RADIUS: usize = 30;
const HDR_EPS: f32 = 0.01;
const HDR_KNEE: f32 = 0.35;

/// High-dynamic-range compression of the bright parts of an RGB image in 0..1. The log
/// luminance is split into a base (edge-preserving guided filter, radius 30 px) and detail.
/// Above a knee (0.35 in display brightness), the base is compressed by `k` and the detail is
/// strengthened by up to 1 + 1.2 k, so a bright region keeps its brightness order but shows its
/// inner structure. Below the knee nothing changes. Colour ratios are kept.
pub fn hdr_compress(rgb: &[f32], w: usize, h: usize, k: f64) -> Vec<f32> {
    if k <= 0.0 {
        return rgb.to_vec();
    }
    let k = k as f32;
    let lg: Vec<f32> = rgb
        .par_chunks(3)
        .map(|c| ((c[0] + c[1] + c[2]) * (1.0 / 3.0) + 1e-4).ln())
        .collect();
    let r = HDR_RADIUS.min(w.min(h).saturating_sub(1) / 2).max(1);
    let base = guided_self(&lg, w, h, r, HDR_EPS);
    let knee = HDR_KNEE.ln();
    let boost = 1.0 + 1.2 * k;
    let mut out = vec![0.0f32; rgb.len()];
    out.par_chunks_mut(3)
        .zip(rgb.par_chunks(3))
        .enumerate()
        .for_each(|(i, (dst, src))| {
            let over = (base[i] - knee).max(0.0);
            let wgt = (over / 0.3).min(1.0);
            let detail = lg[i] - base[i];
            let new_lg = base[i] - k * over + detail * (1.0 + (boost - 1.0) * wgt);
            let ratio = (new_lg - lg[i]).exp();
            for c in 0..3 {
                dst[c] = (src[c] * ratio).clamp(0.0, 1.0);
            }
        });
    out
}

/// Average-neutral green removal (SCNR): green above the mean of red and blue is taken out,
/// by `amount` from 0 (off) to 1.
pub fn remove_green(rgb: &mut [f32], amount: f64) {
    if amount <= 0.0 {
        return;
    }
    let a = amount as f32;
    rgb.par_chunks_mut(3).for_each(|px| {
        let neutral = 0.5 * (px[0] + px[2]);
        if px[1] > neutral {
            px[1] -= a * (px[1] - neutral);
        }
    });
}

fn compress_core(g: &mut [f32], w: usize, h: usize, k: f64) {
    if k <= 0.0 {
        return;
    }
    let kf = k as f32;
    let knee = 0.55f32;
    let npix = w * h;
    let mut lum = vec![0.0f32; npix];
    for i in 0..npix {
        lum[i] = (g[i * 3] + g[i * 3 + 1] + g[i * 3 + 2]) * (1.0 / 3.0) + 1e-6;
    }
    let base = gaussian_blur_2d(&lum, w, h, 12.0, BorderMode::Reflect, None);
    let mask_raw: Vec<f32> = base
        .iter()
        .map(|&b| if b > knee - 0.1 { 1.0 } else { 0.0 })
        .collect();
    let weight = gaussian_blur_2d(&mask_raw, w, h, 6.0, BorderMode::Reflect, None);

    g.par_chunks_mut(3).enumerate().for_each(|(i, px)| {
        let b = base[i];
        let l = lum[i];
        let detail = l / b.max(1e-6);
        let over = ((b - knee) / (1.0 - knee)).clamp(0.0, 1.0);
        let newbase = if b > knee {
            knee + (b - knee) * (1.0 - kf * over.powf(0.7))
        } else {
            b
        };
        let ratio = newbase * detail.powf(1.0 + kf) / l;
        let r_eff = 1.0 + weight[i] * (ratio - 1.0);
        px[0] = (px[0] * r_eff).clamp(0.0, 1.0);
        px[1] = (px[1] * r_eff).clamp(0.0, 1.0);
        px[2] = (px[2] * r_eff).clamp(0.0, 1.0);
    });
}

fn neutralize<F: FnMut(&str)>(out: &mut [f32], gm: &[f32], mut log: F) {
    let npix = gm.len();
    let mut sky_idx: Vec<usize> = (0..npix).filter(|&i| gm[i] < 0.01).collect();
    if sky_idx.is_empty() {
        let mut gm_copy = gm.to_vec();
        let lo = percentile_f32(&mut gm_copy, 5.0);
        if !(lo < 1.0) {
            log("neutral: no part of the image counts as sky; sky neutralisation skipped");
            return;
        }
        sky_idx = (0..npix).filter(|&i| gm[i] <= lo).collect();
        log(&format!(
            "neutral: no pixel is outside the target mask; using the faintest 5% of the mask ({} pixels) as the sky",
            sky_idx.len()
        ));
    }
    let mut bg = [0.0f32; 3];
    for c in 0..3 {
        let mut vals: Vec<f32> = sky_idx.iter().map(|&i| out[i * 3 + c]).collect();
        bg[c] = median_f32(&mut vals);
    }
    let mean = (bg[0] + bg[1] + bg[2]) * (1.0 / 3.0);
    let shift = [bg[0] - mean, bg[1] - mean, bg[2] - mean];
    out.par_chunks_mut(3).for_each(|px| {
        px[0] = (px[0] - shift[0]).clamp(0.0, 1.0);
        px[1] = (px[1] - shift[1]).clamp(0.0, 1.0);
        px[2] = (px[2] - shift[2]).clamp(0.0, 1.0);
    });
    log(&format!(
        "sky RGB before neutralization [{:.4}, {:.4}, {:.4}]",
        bg[0], bg[1], bg[2]
    ));
}

fn target_center(img: &RgbImage) -> (usize, usize) {
    let lum = img.mean_luminance();
    let blurred = gaussian_blur_2d(&lum, img.width, img.height, 20.0, BorderMode::Reflect, None);
    let mut best_i = 0usize;
    let mut best_v = f32::NEG_INFINITY;
    for (i, &v) in blurred.iter().enumerate() {
        if v > best_v {
            best_v = v;
            best_i = i;
        }
    }
    (best_i % img.width, best_i / img.width)
}

pub fn aspect_box(
    width: usize,
    height: usize,
    aspect: (usize, usize),
    center: (usize, usize),
    scale: f64,
) -> (usize, usize, usize, usize) {
    let (aw, ah) = aspect;
    let (mut w, mut h) = if width * ah <= height * aw {
        (width, width * ah / aw)
    } else {
        (height * aw / ah, height)
    };
    if scale != 1.0 {
        w = (w as f64 * scale) as usize;
        h = (h as f64 * scale) as usize;
    }
    w = w.clamp(1, width);
    h = h.clamp(1, height);
    let x0 = center.0.saturating_sub(w / 2).min(width - w);
    let y0 = center.1.saturating_sub(h / 2).min(height - h);
    (x0, y0, w, h)
}

pub fn crop_rgb(img: &RgbImage, x0: usize, y0: usize, w: usize, h: usize) -> Result<RgbImage> {
    if w == 0 || h == 0 || x0.checked_add(w).is_none_or(|x| x > img.width)
        || y0.checked_add(h).is_none_or(|y| y > img.height) {
        return Err(StageError::new(format!(
            "crop {x0},{y0},{w},{h} does not fit in the {}x{} image",
            img.width, img.height
        )));
    }
    let mut data = vec![0.0f32; w * h * 3];
    for y in 0..h {
        let src_off = ((y0 + y) * img.width + x0) * 3;
        let dst_off = y * w * 3;
        data[dst_off..dst_off + w * 3].copy_from_slice(&img.data[src_off..src_off + w * 3]);
    }
    Ok(RgbImage::new(w, h, data))
}

#[inline]
fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c.max(0.0) + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_to_srgb(c: f64) -> f64 {
    if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.max(0.0).powf(1.0 / 2.4) - 0.055
    }
}

/// Cosmetic Oklab colour pass (`blue_shift` and `core_white`).
pub fn recolour(img: &mut RgbImage, blue_shift: f64, core_white: f64) {
    if blue_shift == 0.0 && core_white == 0.0 {
        return;
    }
    img.data.par_chunks_mut(3).for_each(|px| {
        let r = srgb_to_linear(px[0] as f64);
        let g = srgb_to_linear(px[1] as f64);
        let b = srgb_to_linear(px[2] as f64);

        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).max(0.0).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).max(0.0).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).max(0.0).cbrt();

        let ol = 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s;
        let oa = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
        let ob = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;

        let mut c = oa.hypot(ob);
        let mut h = ob.atan2(oa).to_degrees().rem_euclid(360.0);
        if blue_shift != 0.0 {
            let dh = (((h - 325.0 + 180.0).rem_euclid(360.0)) - 180.0).abs();
            let w = (1.0 - dh / 35.0).clamp(0.0, 1.0) * blue_shift;
            h += w * (((275.0 - h + 180.0).rem_euclid(360.0)) - 180.0);
        }
        if core_white != 0.0 {
            let t = ((ol - 0.5) / 0.3).clamp(0.0, 1.0);
            c *= 1.0 - core_white * t * t * (3.0 - 2.0 * t);
        }
        let hr = h.to_radians();
        let na = c * hr.cos();
        let nb = c * hr.sin();

        let l2 = (ol + 0.3963377774 * na + 0.2158037573 * nb).powi(3);
        let m2 = (ol - 0.1055613458 * na - 0.0638541728 * nb).powi(3);
        let s2 = (ol - 0.0894841775 * na - 1.2914855480 * nb).powi(3);

        let nr = (4.0767416621 * l2 - 3.3077115913 * m2 + 0.2309699292 * s2).clamp(0.0, 1.0);
        let ng = (-1.2684380046 * l2 + 2.6097574011 * m2 - 0.3413193965 * s2).clamp(0.0, 1.0);
        let nb_lin = (-0.0041960863 * l2 - 0.7034186147 * m2 + 1.7076147010 * s2).clamp(0.0, 1.0);

        px[0] = linear_to_srgb(nr).clamp(0.0, 1.0) as f32;
        px[1] = linear_to_srgb(ng).clamp(0.0, 1.0) as f32;
        px[2] = linear_to_srgb(nb_lin).clamp(0.0, 1.0) as f32;
    });
}

// Bilateral smoothing of colour differences, guided by display luma.
// Keep edges (especially stellar cores) sharp and avoid bleeding a strong
// colour boundary into a neighbouring region of similar brightness.
fn smooth_chroma(img: &mut RgbImage, amount: f32) {
    let w = img.width;
    let h = img.height;
    let samples: Vec<[f32; 3]> = img.data.par_chunks_exact(3).map(|p| {
        let y = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
        [y, p[0] - p[1], p[2] - p[1]]
    }).collect();
    // Gaussian spatial weights at sigma 2 px, truncated at two sigma.
    const SPACE: [f32; 5] = [1., 0.8825, 0.6065, 0.3247, 0.1353];
    const RADIUS: usize = SPACE.len() - 1;
    img.data.par_chunks_mut(3 * w).enumerate().for_each(|(y, row)| {
        for (x, pixel) in row.chunks_exact_mut(3).enumerate() {
            let [luma, rg, bg] = samples[y * w + x];
            let (mut sum, mut red, mut blue) = (0., 0., 0.);
            for sy in y.saturating_sub(RADIUS)..=(y + RADIUS).min(h - 1) {
                let line = &samples[sy * w..(sy + 1) * w];
                for sx in x.saturating_sub(RADIUS)..=(x + RADIUS).min(w - 1) {
                    let [l, r, b] = line[sx];
                    let dl = (l - luma) * 12.;
                    let dr = (r - rg) * 4.5;
                    let db = (b - bg) * 4.5;
                    let range = 1. + dl * dl + dr * dr + db * db;
                    let weight = SPACE[sy.abs_diff(y)] * SPACE[sx.abs_diff(x)] / (range * range);
                    red += weight * (r - rg);
                    blue += weight * (b - bg);
                    sum += weight;
                }
            }
            // Keep the weighted RGB sum fixed. Shorten the entire correction
            // to fit the gamut without clipping channels independently.
            let green = -0.2126 * red - 0.0722 * blue;
            let delta = [green + red, green, green + blue];
            let mut scale = amount / sum;
            for (&v, d) in pixel.iter().zip(delta) {
                if v + scale * d < 0. {
                    scale = -v / d;
                } else if v + scale * d > 1. {
                    scale = (1. - v) / d;
                }
            }
            for (v, d) in pixel.iter_mut().zip(delta) {
                *v = (*v + scale * d).clamp(0., 1.);
            }
        }
    });
}

pub fn run_finish<F: FnMut(&str)>(
    original_path: &Path,
    starless_path: Option<&Path>,
    out_base: &Path,
    p: &FinishParams,
    mut log: F,
) -> Result<()> {
    let out_img = render_finish(original_path, starless_path, p, &mut log)?;
    let tif_dst = Path::new(&format!("{}.tif", out_base.display())).to_path_buf();
    let jpg_dst = Path::new(&format!("{}.jpg", out_base.display())).to_path_buf();
    let (r_tif, r_jpg) = rayon::join(
        || write_tiff_u16_rgb(&tif_dst, &out_img),
        || write_jpeg_rgb(&jpg_dst, &out_img, 95),
    );
    r_tif?;
    r_jpg?;
    log(&format!(
        "saved {}.tif/.jpg ({}x{}x3)",
        out_base.display(),
        out_img.height,
        out_img.width
    ));
    Ok(())
}

/// Full precision finish pixels, without the pipeline's file encoders.
pub fn render_finish<F: FnMut(&str)>(
    original_path: &Path,
    starless_path: Option<&Path>,
    p: &FinishParams,
    log: F,
) -> Result<RgbImage> {
    let orig = read_tiff_rgb(original_path)?;
    let sl = starless_path.filter(|_| p.stars != "keep").map(read_tiff_rgb).transpose()?;
    render_loaded(&orig, sl.as_ref(), p, log)
}

/// A gallery can reuse the same decoded sources across all of its looks.
pub(crate) fn render_loaded<F: FnMut(&str)>(
    orig: &RgbImage,
    starless: Option<&RgbImage>,
    p: &FinishParams,
    mut log: F,
) -> Result<RgbImage> {
    let w = orig.width;
    let h = orig.height;
    let npix = w * h;

    let black_point = BlackPoint::new(p.black as f32, p.black_knee as f32);
    let mid = p.mid as f32;
    let sat = p.sat as f32;

    let apply_base_tone = |src: &[f32]| -> Vec<f32> {
        let compressed;
        let src = if p.hdr > 0.0 {
            compressed = hdr_compress(src, w, h, p.hdr);
            &compressed
        } else {
            src
        };
        let mut g = vec![0.0f32; src.len()];
        g.par_chunks_mut(3)
            .zip(src.par_chunks(3))
            .for_each(|(dst, s)| {
                let r = mtf(mid, black_point.apply(s[0]));
                let gv = mtf(mid, black_point.apply(s[1]));
                let b = mtf(mid, black_point.apply(s[2]));
                let l = (r + gv + b) * (1.0 / 3.0);
                dst[0] = (l + (r - l) * sat).clamp(0.0, 1.0);
                dst[1] = (l + (gv - l) * sat).clamp(0.0, 1.0);
                dst[2] = (l + (b - l) * sat).clamp(0.0, 1.0);
            });
        g
    };

    if p.hdr > 0.0 {
        log(&format!("hdr {} (radius {HDR_RADIUS} px)", p.hdr));
    }
    if p.palette != "rgb" {
        log(&format!("palette {}", p.palette));
    }
    let (mut out_img, ref_for_crop, ref_name) = if p.stars == "keep" {
        let mut g = apply_base_tone(&orig.data);
        apply_palette(&mut g, &p.palette);
        if p.neutral {
            let lum: Vec<f32> = g.chunks_exact(3).map(|c| (c[0] + c[1] + c[2]) * (1.0 / 3.0)).collect();
            let mut lcopy = lum.clone();
            let sky = median_f32(&mut lcopy);
            drop(lcopy);
            let gm = galaxy_mask(&lum, w, h, sky, sky_sigma(&lum, sky));
            neutralize(&mut g, &gm, &mut log);
        }
        (RgbImage::new(w, h, g), orig, "stretched")
    } else {
        let sl = starless
            .ok_or_else(|| StageError::new("starless image is required when stars == \"reduce\""))?;
        if (sl.width, sl.height) != (w, h) {
            return Err(StageError::new(format!(
                "stretched image ({w}x{h}) and starless image ({}x{}) must have the same shape",
                sl.width, sl.height
            )));
        }
        // Unscreen stars
        let mut stars = vec![0.0f32; orig.data.len()];
        stars
            .par_iter_mut()
            .zip(orig.data.par_iter().zip(sl.data.par_iter()))
            .for_each(|(dst, (&o, &s))| {
                *dst = ((o - s) / (1.0 - s).max(1e-4)).clamp(0.0, 1.0);
            });

        // HDR and palette mapping work on the starless nebula layer only, so recombined stars keep
        // their natural colour. (With stars = "keep" there is no starless layer, so the palette
        // above recolours the stars too.)
        let mut g = apply_base_tone(&sl.data);
        apply_palette(&mut g, &p.palette);
        let lum: Vec<f32> = g.chunks_exact(3).map(|c| (c[0] + c[1] + c[2]) * (1.0 / 3.0)).collect();
        let mut lcopy = lum.clone();
        let sky = median_f32(&mut lcopy);
        drop(lcopy);
        let gm = galaxy_mask(&lum, w, h, sky, sky_sigma(&lum, sky));

        compress_core(&mut g, w, h, p.core);

        if (p.yb - 1.0).abs() > 1e-9 {
            let mut yb_inside = Vec::new();
            for i in 0..npix {
                if gm[i] > 0.5 {
                    let ybv = 0.5 * (g[i * 3] + g[i * 3 + 1]) - g[i * 3 + 2];
                    yb_inside.push(ybv);
                }
            }
            if !yb_inside.is_empty() {
                let ref_yb = median_f32(&mut yb_inside);
                let yb_k = (p.yb - 1.0) as f32;
                g.par_chunks_mut(3).enumerate().for_each(|(i, px)| {
                    let ybv = 0.5 * (px[0] + px[1]) - px[2];
                    let d = (ybv - ref_yb) * yb_k * gm[i];
                    px[0] = (px[0] + d / 3.0).clamp(0.0, 1.0);
                    px[1] = (px[1] + d / 3.0).clamp(0.0, 1.0);
                    px[2] = (px[2] - 2.0 * d / 3.0).clamp(0.0, 1.0);
                });
            } else {
                log("yb: no pixel is inside the target mask; yellow/blue contrast skipped");
            }
        }

        if p.sharpen > 0.0 {
            let lum2: Vec<f32> = g.chunks_exact(3).map(|c| (c[0] + c[1] + c[2]) * (1.0 / 3.0)).collect();
            let blur = gaussian_blur_2d(&lum2, w, h, p.sharpen_radius, BorderMode::Reflect, None);
            let sh = p.sharpen as f32;
            g.par_chunks_mut(3).enumerate().for_each(|(i, px)| {
                let add = sh * (lum2[i] - blur[i]) * gm[i];
                px[0] = (px[0] + add).clamp(0.0, 1.0);
                px[1] = (px[1] + add).clamp(0.0, 1.0);
                px[2] = (px[2] + add).clamp(0.0, 1.0);
            });
        }

        // Star erosion (if requested) + gamma + star_strength
        if p.erode > 0 {
            for c in 0..3 {
                let mut plane: Vec<f32> = (0..npix).map(|i| stars[i * 3 + c]).collect();
                for _ in 0..p.erode {
                    plane = grey_erosion_box3(&plane, w, h);
                }
                for i in 0..npix {
                    stars[i * 3 + c] = plane[i];
                }
            }
        }
        let gamma = p.gamma as f32;
        let ss = p.star_strength as f32;
        let mut out = vec![0.0f32; orig.data.len()];
        out.par_iter_mut()
            .zip(g.par_iter().zip(stars.par_iter()))
            .for_each(|(dst, (&gv, &sv))| {
                let s_adj = sv.powf(gamma) * ss;
                *dst = screen(gv, s_adj);
            });

        if p.neutral {
            neutralize(&mut out, &gm, &mut log);
        }
        (RgbImage::new(w, h, out), sl, "starless")
    };

    // Crop
    match p.crop {
        CropSpec::None => {}
        CropSpec::Box(x, y, cw, ch) => {
            out_img = crop_rgb(&out_img, x, y, cw, ch)?;
        }
        CropSpec::Aspect(aw, ah) => {
            let center = p.crop_center.unwrap_or_else(|| target_center(ref_for_crop));
            let (x, y, cw, ch) = aspect_box(out_img.width, out_img.height, (aw, ah), center, p.crop_scale);
            log(&format!(
                "crop {aw}:{ah} around x={}, y={} ({}) -> {x},{y},{cw},{ch}",
                center.0,
                center.1,
                if p.crop_center.is_some() {
                    "given".to_string()
                } else {
                    format!("brightest point of the blurred {ref_name} image")
                }
            ));
            out_img = crop_rgb(&out_img, x, y, cw, ch)?;
        }
    }

    if p.blue_shift != 0.0 || p.core_white != 0.0 {
        log(&format!(
            "recolour: blue_shift {}, core_white {}",
            p.blue_shift, p.core_white
        ));
        recolour(&mut out_img, p.blue_shift, p.core_white);
    }
    if p.green > 0.0 {
        log(&format!("green removal {}", p.green));
        remove_green(&mut out_img.data, p.green);
    }

    if p.chroma > 0.0 {
        smooth_chroma(&mut out_img, p.chroma as f32);
    }
    check_finite(&out_img.data, "finish")?;
    Ok(out_img)
}

#[test]
fn chroma_preserves_luma_edges_and_gamut() {
    let luma = |p: &[f32]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    let mut data = [0.2, 0.2, 0.2].repeat(25);
    data[0..3].copy_from_slice(&[1., 0., 0.]);
    data[36..39].copy_from_slice(&[0.24, 0.19, 0.2]);
    data[72..75].copy_from_slice(&[0.9, 0.92, 1.]);
    let mut img = RgbImage::new(5, 5, data.clone());
    smooth_chroma(&mut img, 1.);
    assert!((img.data[36] - img.data[37]).abs() < 0.02);
    assert!(img.data[74] > 0.999);
    for (src, dst) in data.chunks_exact(3).zip(img.data.chunks_exact(3)) {
        assert!((luma(src) - luma(dst)).abs() < 1e-6);
        assert!(dst.iter().all(|v| (0.0..=1.0).contains(v)));
    }
}

#[test]
fn guided_filter_reused_planes_match_separate_moments() {
    let (w, h) = (37, 29);
    let input: Vec<f32> = (0..w * h)
        .map(|i| (((i * 83) % 509) as f32 / 509. + 1e-4).ln())
        .collect();
    let squared: Vec<_> = input.iter().map(|x| x * x).collect();
    for radius in [1, 7, 14] {
        let mean = box_mean(&input, w, h, radius);
        let second = box_mean(&squared, w, h, radius);
        let (a, b): (Vec<_>, Vec<_>) = mean.iter().zip(second).map(|(&m, m2)| {
            let v = (m2 - m * m).max(0.);
            let a = v / (v + HDR_EPS);
            (a, m - a * m)
        }).unzip();
        let ma = box_mean(&a, w, h, radius);
        let mb = box_mean(&b, w, h, radius);
        let actual = guided_self(&input, w, h, radius, HDR_EPS);
        for i in 0..input.len() {
            assert_eq!(actual[i].to_bits(), (ma[i] * input[i] + mb[i]).to_bits());
        }
    }
}

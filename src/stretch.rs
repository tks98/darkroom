//! Native image stretch stage (ccm balance, asinh -human, GHS/ght -human, linked MTF
//! autostretch, HSL saturation, sky_strength blend, and FITS/TIFF/JPEG export).

use std::path::Path;
use std::time::Instant;

use rayon::prelude::*;

use crate::config::{parse_balance, AutoNum};
use crate::error::{Result, StageError};
use crate::fits::{read_fits, write_computed_rgb_fits, write_rgb_f32_fits};
use crate::image_io::{
    bilinear_resize_hwc, check_finite, gaussian_blur_2d, median_f32, percentile_f32,
    write_jpeg_gray, write_jpeg_rgb, write_tiff_u16_rgb, BorderMode, RgbImage,
};
use crate::mosaic::valid_mask_planes;

const MAD_NORM: f64 = 1.4826;
const LUM_R: f32 = 0.2126;
const LUM_G: f32 = 0.7152;
const LUM_B: f32 = 0.0722;

const SKY_MASK_LO: f32 = 0.08;
const SKY_MASK_HI: f32 = 0.35;
const SKY_MASK_BLUR: f64 = 6.0;

#[inline]
fn rgbblend(sf: [f32; 3], tf: [f32; 3]) -> [f32; 3] {
    let sfmax = sf[0].max(sf[1]).max(sf[2]);
    let tfmax = tf[0].max(tf[1]).max(tf[2]);
    let d = sfmax - tfmax;
    let k = if tfmax + d > 1.0 && d != 0.0 {
        ((1.0 - tfmax) / d).min(1.0)
    } else {
        1.0
    };
    let ik = 1.0 - k;
    [
        (ik * tf[0] + k * sf[0]).clamp(0.0, 1.0),
        (ik * tf[1] + k * sf[1]).clamp(0.0, 1.0),
        (ik * tf[2] + k * sf[2]).clamp(0.0, 1.0),
    ]
}

pub fn apply_asinh_human(r: &mut [f32], g: &mut [f32], b: &mut [f32], beta: f64) {
    if beta <= 0.0 {
        for plane in [r, g, b] {
            plane.par_iter_mut().for_each(|v| *v = v.clamp(0.0, 1.0));
        }
        return;
    }
    let bf = beta as f32;
    let asinh_beta = bf.asinh();
    r.par_iter_mut()
        .zip(g.par_iter_mut())
        .zip(b.par_iter_mut())
        .for_each(|((rv, gv), bv)| {
            let pr = rv.max(0.0);
            let pg = gv.max(0.0);
            let pb = bv.max(0.0);
            let x = LUM_R * pr + LUM_G * pg + LUM_B * pb;
            let k = if x > 0.0 {
                (bf * x).asinh() / (x * asinh_beta)
            } else {
                0.0
            };
            let sf = [(pr * k).max(0.0), (pg * k).max(0.0), (pb * k).max(0.0)];
            let tf = [
                if pr > 0.0 { (bf * pr).asinh() / asinh_beta } else { 0.0 },
                if pg > 0.0 { (bf * pg).asinh() / asinh_beta } else { 0.0 },
                if pb > 0.0 { (bf * pb).asinh() / asinh_beta } else { 0.0 },
            ];
            let out = rgbblend(sf, tf);
            *rv = out[0];
            *gv = out[1];
            *bv = out[2];
        });
}

struct GhtCoeffs {
    d_eff: f64,
    b_val: f64,
    lp: f64,
    sp: f64,
    hp: f64,
    b1: f64,
    a2: f64, b2: f64, c2: f64, d2: f64, e2: f64,
    a3: f64, b3: f64, c3: f64, d3: f64, e3: f64,
    a4: f64, b4: f64,
}

impl GhtCoeffs {
    fn new(d_eff: f64, b_val: f64, lp: f64, sp: f64, hp: f64) -> Self {
        if b_val == -1.0 {
            let qlp = -(d_eff * (sp - lp)).ln_1p();
            let q0 = qlp - d_eff * lp / (1.0 + d_eff * (sp - lp));
            let qwp = (d_eff * (hp - sp)).ln_1p();
            let q1 = qwp + d_eff * (1.0 - hp) / (1.0 + d_eff * (hp - sp));
            let q = 1.0 / (q1 - q0);
            Self {
                d_eff, b_val, lp, sp, hp,
                b1: d_eff * q / (1.0 + d_eff * (sp - lp)),
                a2: -q0 * q, b2: -q, c2: 1.0 + d_eff * sp, d2: -d_eff, e2: 0.0,
                a3: -q0 * q, b3: q, c3: 1.0 - d_eff * sp, d3: d_eff, e3: 0.0,
                a4: (qwp - q0 - d_eff * hp / (1.0 + d_eff * (hp - sp))) * q,
                b4: q * d_eff / (1.0 + d_eff * (hp - sp)),
            }
        } else if b_val < 0.0 {
            let b = -b_val;
            let e = (b - 1.0) / b;
            let qlp = (1.0 - (1.0 + d_eff * b * (sp - lp)).powf(e)) / (b - 1.0);
            let q0 = qlp - d_eff * lp * (1.0 + d_eff * b * (sp - lp)).powf(-1.0 / b);
            let qwp = ((1.0 + d_eff * b * (hp - sp)).powf(e) - 1.0) / (b - 1.0);
            let q1 = qwp + d_eff * (1.0 - hp) * (1.0 + d_eff * b * (hp - sp)).powf(-1.0 / b);
            let q = 1.0 / (q1 - q0);
            Self {
                d_eff, b_val, lp, sp, hp,
                b1: d_eff * (1.0 + d_eff * b * (sp - lp)).powf(-1.0 / b) * q,
                a2: (1.0 / (b - 1.0) - q0) * q, b2: -q / (b - 1.0), c2: 1.0 + d_eff * b * sp, d2: -d_eff * b, e2: e,
                a3: (-1.0 / (b - 1.0) - q0) * q, b3: q / (b - 1.0), c3: 1.0 - d_eff * b * sp, d3: d_eff * b, e3: e,
                a4: (qwp - q0 - d_eff * hp * (1.0 + d_eff * b * (hp - sp)).powf(-1.0 / b)) * q,
                b4: d_eff * (1.0 + d_eff * b * (hp - sp)).powf(-1.0 / b) * q,
            }
        } else if b_val == 0.0 {
            let qlp = (-d_eff * (sp - lp)).exp();
            let q0 = qlp - d_eff * lp * qlp;
            let qwp = 2.0 - (-d_eff * (hp - sp)).exp();
            let q1 = qwp + d_eff * (1.0 - hp) * (-d_eff * (hp - sp)).exp();
            let q = 1.0 / (q1 - q0);
            Self {
                d_eff, b_val, lp, sp, hp,
                b1: d_eff * qlp * q,
                a2: -q0 * q, b2: q, c2: -d_eff * sp, d2: d_eff, e2: 0.0,
                a3: (2.0 - q0) * q, b3: -q, c3: d_eff * sp, d3: -d_eff, e3: 0.0,
                a4: (qwp - q0 - d_eff * hp * (-d_eff * (hp - sp)).exp()) * q,
                b4: d_eff * (-d_eff * (hp - sp)).exp() * q,
            }
        } else {
            let b = b_val;
            let qlp = (1.0 + d_eff * b * (sp - lp)).powf(-1.0 / b);
            let q0 = qlp - d_eff * lp * (1.0 + d_eff * b * (sp - lp)).powf(-(1.0 + b) / b);
            let qwp = 2.0 - (1.0 + d_eff * b * (hp - sp)).powf(-1.0 / b);
            let q1 = qwp + d_eff * (1.0 - hp) * (1.0 + d_eff * b * (hp - sp)).powf(-(1.0 + b) / b);
            let q = 1.0 / (q1 - q0);
            Self {
                d_eff, b_val, lp, sp, hp,
                b1: d_eff * (1.0 + d_eff * b * (sp - lp)).powf(-(1.0 + b) / b) * q,
                a2: -q0 * q, b2: q, c2: 1.0 + d_eff * b * sp, d2: -d_eff * b, e2: -1.0 / b,
                a3: (2.0 - q0) * q, b3: -q, c3: 1.0 - d_eff * b * sp, d3: d_eff * b, e3: -1.0 / b,
                a4: (qwp - q0 - d_eff * hp * (1.0 + d_eff * b * (hp - sp)).powf(-(b + 1.0) / b)) * q,
                b4: d_eff * (1.0 + d_eff * b * (hp - sp)).powf(-(b + 1.0) / b) * q,
            }
        }
    }

    #[inline]
    fn eval(&self, x_in: f32) -> f32 {
        let x = (x_in as f64).clamp(0.0, 1.0);
        if self.d_eff == 0.0 {
            return x as f32;
        }
        let v = if x < self.lp {
            self.b1 * x
        } else if x < self.sp {
            if self.b_val == -1.0 {
                self.a2 + self.b2 * (self.c2 + self.d2 * x).max(1e-30).ln()
            } else if self.b_val == 0.0 {
                self.a2 + self.b2 * (self.c2 + self.d2 * x).exp()
            } else {
                self.a2 + self.b2 * (self.c2 + self.d2 * x).max(1e-30).powf(self.e2)
            }
        } else if x < self.hp {
            if self.b_val == -1.0 {
                self.a3 + self.b3 * (self.c3 + self.d3 * x).max(1e-30).ln()
            } else if self.b_val == 0.0 {
                self.a3 + self.b3 * (self.c3 + self.d3 * x).exp()
            } else {
                self.a3 + self.b3 * (self.c3 + self.d3 * x).max(1e-30).powf(self.e3)
            }
        } else {
            self.a4 + self.b4 * x
        };
        v.clamp(0.0, 1.0) as f32
    }
}

pub fn apply_ght_human(r: &mut [f32], g: &mut [f32], b: &mut [f32], d: f64, b_val: f64, sp: f64, hp: f64) {
    if d <= 0.0 {
        for plane in [r, g, b] {
            plane.par_iter_mut().for_each(|v| *v = v.clamp(0.0, 1.0));
        }
        return;
    }
    let d_eff = d.exp_m1();
    let coeffs = GhtCoeffs::new(d_eff, b_val, 0.0, sp, hp);
    r.par_iter_mut()
        .zip(g.par_iter_mut())
        .zip(b.par_iter_mut())
        .for_each(|((rv, gv), bv)| {
            let cr = rv.clamp(0.0, 1.0);
            let cg = gv.clamp(0.0, 1.0);
            let cb = bv.clamp(0.0, 1.0);
            let fbar = LUM_R * cr + LUM_G * cg + LUM_B * cb;
            let sfbar = coeffs.eval(fbar);
            let factor = sfbar / fbar.max(1e-30);
            let sf = [cr * factor, cg * factor, cb * factor];
            let tf = [coeffs.eval(cr), coeffs.eval(cg), coeffs.eval(cb)];
            let out = rgbblend(sf, tf);
            *rv = out[0];
            *gv = out[1];
            *bv = out[2];
        });
}

#[inline]
fn mtf_scalar(x: f64, m: f64) -> f64 {
    if x <= 0.0 { return 0.0; }
    if x >= 1.0 { return 1.0; }
    ((m - 1.0) * x) / ((2.0 * m - 1.0) * x - m)
}

pub fn apply_linked_autostretch(r: &mut [f32], g: &mut [f32], b: &mut [f32], shadows_clip: f64, target_bg: f64) {
    let (c0, mid) = measure_linked_autostretch(r, g, b, shadows_clip, target_bg);
    apply_autostretch_curve(r, g, b, c0, mid);
}

/// The shadow clip and midtone of the linked autostretch, measured on this image.
pub fn measure_linked_autostretch(r: &[f32], g: &[f32], b: &[f32], shadows_clip: f64, target_bg: f64) -> (f64, f32) {
    let mut meds = [0.0f64; 3];
    let mut mads = [0.0f64; 3];
    for (c, plane) in [r, g, b].iter().enumerate() {
        let mut copy: Vec<f32> = plane.to_vec();
        let m = median_f32(&mut copy) as f64;
        let mut devs: Vec<f32> = plane.iter().map(|&v| (v - m as f32).abs()).collect();
        let mut d = MAD_NORM * median_f32(&mut devs) as f64;
        if d == 0.0 {
            d = 0.001;
        }
        meds[c] = m;
        mads[c] = d;
    }
    let c0 = (((meds[0] + shadows_clip * mads[0])
        + (meds[1] + shadows_clip * mads[1])
        + (meds[2] + shadows_clip * mads[2]))
        / 3.0)
        .max(0.0);
    // Fit the transfer at the same normalized coordinate the pixel loop uses.
    // Round the clip to f32 before subtraction there and here. A tiny sky
    // dispersion can otherwise amplify a rounding error in the black point.
    let median = (meds[0] + meds[1] + meds[2]) / 3.0;
    let clip = f64::from(c0 as f32);
    if clip >= 1.0 { return (0.0, 0.5); }
    let normalized = if median <= c0 { 0.0 } else { (median - clip) / (1.0 - clip) };
    let mid = mtf_scalar(normalized, target_bg) as f32;
    (c0, mid)
}

/// Clip the shadows at `c0` and apply the midtone transfer `mid` to all three planes.
pub fn apply_autostretch_curve(r: &mut [f32], g: &mut [f32], b: &mut [f32], c0: f64, mid: f32) {
    // At a clipped median (or a fit rounded to either endpoint) there is
    // no usable midtone. Keep the shadow clip and use the identity MTF.
    // If even white would be clipped, preserve the full input range.
    let (c0, mid) = if c0 as f32 >= 1.0 {
        (0.0, 0.5)
    } else if mid == 0.0 || mid == 1.0 {
        (c0, 0.5)
    } else {
        (c0, mid)
    };
    let c0f = c0 as f32;
    let inv_range = (1.0 / (1.0 - f64::from(c0f)).max(1e-12)) as f32;

    for plane in [r, g, b] {
        plane.par_iter_mut().for_each(|v| {
            let xp = ((*v - c0f) * inv_range).clamp(0.0, 1.0);
            let out = ((mid - 1.0) * xp) / ((2.0 * mid - 1.0) * xp - mid);
            *v = out.clamp(0.0, 1.0);
        });
    }
}

pub fn apply_saturation(r: &mut [f32], g: &mut [f32], b: &mut [f32], amount: f64, bg_factor: f64) {
    if amount == 0.0 {
        return;
    }
    let bg = saturation_floor(g, bg_factor);
    apply_saturation_above(r, g, b, amount, bg);
}

/// The lightness below which `apply_saturation` leaves pixels alone (the sky), from green.
pub fn saturation_floor(g: &[f32], bg_factor: f64) -> f32 {
    if bg_factor > 0.0 {
        let mut gcopy = g.to_vec();
        let med = median_f32(&mut gcopy) as f64;
        let mean = g.iter().map(|&v| v as f64).sum::<f64>() / g.len().max(1) as f64;
        let var = g.iter().map(|&v| { let d = v as f64 - mean; d * d }).sum::<f64>() / g.len().max(1) as f64;
        ((med + var.sqrt()) * bg_factor) as f32
    } else {
        0.0
    }
}

/// HSL saturation boost on pixels lighter than `bg`.
pub fn apply_saturation_above(r: &mut [f32], g: &mut [f32], b: &mut [f32], amount: f64, bg: f32) {
    let mult = (1.0 + amount) as f32;
    r.par_iter_mut()
        .zip(g.par_iter_mut())
        .zip(b.par_iter_mut())
        .for_each(|((rv, gv), bv)| {
            let (rc, gc, bc) = (*rv, *gv, *bv);
            let cmax = rc.max(gc).max(bc);
            let cmin = rc.min(gc).min(bc);
            let delta = cmax - cmin;
            let lum = 0.5 * (cmax + cmin);
            if lum > bg && delta > 1e-7 && lum > 1e-7 && lum < 1.0 - 1e-7 {
                let denom = (1.0 - (2.0 * lum - 1.0).abs()).max(1e-7);
                let s_old = delta / denom;
                if s_old > 1e-7 {
                    let s_new = (s_old * mult).clamp(0.0, 1.0);
                    let scale = s_new / s_old;
                    *rv = (lum + scale * (rc - lum)).clamp(0.0, 1.0);
                    *gv = (lum + scale * (gc - lum)).clamp(0.0, 1.0);
                    *bv = (lum + scale * (bc - lum)).clamp(0.0, 1.0);
                }
            }
        });
}

pub fn sky_level_planes(r: &[f32], g: &[f32], b: &[f32], w: usize, h: usize, bal: [f64; 3]) -> Result<f64> {
    let valid = valid_mask_planes(&[r, g, b], w, h, 0);
    let mut vals = Vec::with_capacity(w * h);
    let (br, bg, bb) = (bal[0] as f32, bal[1] as f32, bal[2] as f32);
    for i in 0..w * h {
        if valid[i] {
            let m = (r[i] * br + g[i] * bg + b[i] * bb) * (1.0 / 3.0);
            if m.is_finite() {
                vals.push(m);
            }
        }
    }
    if vals.is_empty() {
        return Err(StageError::new(
            "every pixel is 0; cannot measure the sky level for ghs_sp = \"auto\"",
        ));
    }
    Ok(median_f32(&mut vals) as f64)
}

// Smoothly roll off the brightest part of the display curve. The linear
// peak separates highlights even when the display peak has reached one.
// One scale per pixel keeps RGB ratios fixed. At the knee the slope is one.
fn highlight_scale(peak: f32, linear: f32, strength: f32) -> f32 {
    let width = 0.38 * strength;
    let knee = 1.0 - width;
    if peak <= knee {
        return 1.0;
    }
    let x = (peak - knee) / width;
    let shoulder = x / (1.0 + x) + 0.48 * x * x * linear.clamp(0.0, 1.0).cbrt();
    (knee + width * shoulder) / peak
}

pub struct StretchParams {
    pub asinh: f64,
    pub shadows: f64,
    pub target_bg: f64,
    pub sat: f64,
    pub method: String,
    pub ghs_d: f64,
    pub ghs_b: f64,
    pub ghs_hp: f64,
    pub highlights: f64,
    pub ghs_sp: AutoNum,
    pub balance: String,
}

/// Every value the stretch measures on the image. Reusing one `Curve` maps the same linear
/// value to the same display value in two images, whatever their noise.
#[derive(Debug, Clone, Copy)]
pub struct Curve {
    ghs_sp: f64,
    clip: f64,
    mid: f32,
    sat_floor: f32,
}

type Stretched = (RgbImage, crate::fits::FitsHeader, Curve);

/// Keep the display pixels for blending. Only the standalone stretch needs
/// full-sized FITS and TIFF files here. Both blend inputs get JPEG previews.
fn stretch_one<F: FnMut(&str)>(
    src: &Path,
    work: &Path,
    preview: Option<&str>,
    p: &StretchParams,
    fixed: Option<&Curve>,
    mut log: F,
) -> Result<Stretched> {
    let t0 = Instant::now();
    let bal = parse_balance(&p.balance)?;
    let img = read_fits(src)?;
    if img.header.channels != 3 {
        return Err(StageError::new(format!(
            "{}: expected 3-channel RGB FITS, got {} channels",
            src.display(),
            img.header.channels
        )));
    }
    let w = img.header.width;
    let h = img.header.height;
    let npix = w * h;
    let mut r = img.data[0..npix].to_vec();
    let mut g = img.data[npix..2 * npix].to_vec();
    let mut b = img.data[2 * npix..3 * npix].to_vec();

    if bal != [1.0, 1.0, 1.0] {
        let (br, bg, bb) = (bal[0] as f32, bal[1] as f32, bal[2] as f32);
        r.par_iter_mut().for_each(|v| *v = (*v * br).clamp(0.0, 1.0));
        g.par_iter_mut().for_each(|v| *v = (*v * bg).clamp(0.0, 1.0));
        b.par_iter_mut().for_each(|v| *v = (*v * bb).clamp(0.0, 1.0));
    }

    let mut ghs_sp = 0.0;
    if p.method == "ghs" {
        let sp = if let Some(c) = fixed {
            c.ghs_sp
        } else {
            match p.ghs_sp {
                AutoNum::Auto => {
                    let s = sky_level_planes(&r, &g, &b, w, h, [1.0, 1.0, 1.0])?;
                    if !(0.0..=p.ghs_hp).contains(&s) {
                        return Err(StageError::new(format!(
                            "the sky level of {} is {s:.4}, outside 0 to [stretch] ghs_hp ({})",
                            src.file_name().unwrap_or_default().to_string_lossy(),
                            p.ghs_hp
                        )));
                    }
                    log(&format!(
                        "[darkroom] ghs SP = {s:.6} (auto: sky median of {})",
                        src.file_name().unwrap_or_default().to_string_lossy()
                    ));
                    s
                }
                AutoNum::Num(s) => {
                    log(&format!("[darkroom] ghs SP = {s} (set)"));
                    s
                }
                }
        };
        ghs_sp = sp;
        apply_ght_human(&mut r, &mut g, &mut b, p.ghs_d, p.ghs_b, sp, p.ghs_hp);
    } else if p.method == "asinh" {
        apply_asinh_human(&mut r, &mut g, &mut b, p.asinh);
    } else {
        return Err(StageError::new(format!(
            "[stretch] method should be \"asinh\" or \"ghs\", got {:?}",
            p.method
        )));
    }

    let (clip, mid) = match fixed {
        Some(c) => (c.clip, c.mid),
        None => measure_linked_autostretch(&r, &g, &b, p.shadows, p.target_bg),
    };
    apply_autostretch_curve(&mut r, &mut g, &mut b, clip, mid);
    let sat_floor = match fixed {
        Some(c) => c.sat_floor,
        None => saturation_floor(&g, 1.5),
    };
    if p.sat != 0.0 {
        apply_saturation_above(&mut r, &mut g, &mut b, p.sat, sat_floor);
    }
    let curve = Curve { ghs_sp, clip, mid, sat_floor };
    if p.highlights > 0.0 {
        let balance = [bal[0] as f32, bal[1] as f32, bal[2] as f32];
        r.par_iter_mut().zip(&mut g).zip(&mut b).enumerate()
            .for_each(|(i, ((rv, gv), bv))| {
                let peak = (*rv).max(*gv).max(*bv);
                let linear = (img.data[i] * balance[0])
                    .max(img.data[i + npix] * balance[1])
                    .max(img.data[i + 2 * npix] * balance[2]);
                let scale = highlight_scale(peak, linear, p.highlights as f32);
                *rv *= scale;
                *gv *= scale;
                *bv *= scale;
            });
    }
    check_finite(&r, "stretch")?;
    check_finite(&g, "stretch")?;
    check_finite(&b, "stretch")?;

    let top_down = img.header.is_top_down();
    let mut hdr = img.header;
    drop(img.data);
    hdr.add_history(format!("darkroom v2 stretch ({})", p.method));

    if preview.is_none() {
        write_rgb_f32_fits(&work.join("stretched.fit"), w, h, &r, &g, &b, Some(&hdr), None, &[])?;
    }
    let rgb = RgbImage::from_planes(w, h, &r, &g, &b);
    drop((r, g, b));
    let disp = if top_down { rgb } else { rgb.flip_vertical() };
    if preview.is_none() {
        write_tiff_u16_rgb(&work.join("stretched.tif"), &disp)?;
    }
    write_jpeg_rgb(&work.join(preview.unwrap_or("stretched.jpg")), &disp, 95)?;

    log(&format!(
        "stretch: native ({}) done in {:.2}s",
        p.method,
        t0.elapsed().as_secs_f64()
    ));
    Ok((disp, hdr, curve))
}

pub fn sky_blend_mask(sky_disp: &RgbImage) -> Vec<f32> {
    let lum = sky_disp.mean_luminance();
    let blurred = gaussian_blur_2d(
        &lum,
        sky_disp.width,
        sky_disp.height,
        SKY_MASK_BLUR,
        BorderMode::Reflect,
        None,
    );
    let mut copy = blurred.clone();
    let sky = median_f32(&mut copy);
    let top = percentile_f32(&mut copy, 99.9);
    let span = (top - sky).max(1e-6);
    blurred
        .into_par_iter()
        .map(|v| {
            let z = (v - sky) / span;
            let m = ((z - SKY_MASK_LO) / (SKY_MASK_HI - SKY_MASK_LO)).clamp(0.0, 1.0);
            m * m * (3.0 - 2.0 * m)
        })
        .collect()
}

pub fn run_stretch<F: FnMut(&str)>(
    src: &Path,
    work: &Path,
    sky_src: Option<&Path>,
    p: &StretchParams,
    mut log: F,
) -> Result<()> {
    let Some(sky_path) = sky_src else {
        stretch_one(src, work, None, p, None, &mut log)?;
        return Ok(());
    };

    // The sky version gets the target's curve. Measured on itself, the cleaner sky would get a
    // harder stretch, and the faint glow around the target would differ between the two
    // versions, leaving a lighter ring where the mask hands over from one to the other.
    let (mut target, mut hdr, curve) =
        stretch_one(src, work, Some("stretched_target.jpg"), p, None, &mut log)?;
    let (sky, sky_hdr, _) =
        stretch_one(sky_path, work, Some("stretched_sky.jpg"), p, Some(&curve), &mut log)?;
    let (w, h) = (target.width, target.height);
    if (w, h) != (sky.width, sky.height) || hdr.is_top_down() != sky_hdr.is_top_down() {
        return Err(StageError::new("stretch: target and sky dimensions or row order do not match"));
    }

    // Both images are in display order. Reuse the target for the unclamped
    // blend, and reverse the rows only when the FITS convention requires it.
    let mask_disp = sky_blend_mask(&sky);
    target.data.par_chunks_mut(3).zip(sky.data.par_chunks(3)).zip(&mask_disp)
        .for_each(|((t, s), &m)| {
            for c in 0..3 {
                t[c] = m * t[c] + (1.0 - m) * s[c];
            }
        });
    drop(sky);
    let top_down = hdr.is_top_down();
    hdr.add_history(format!(
        "darkroom: target from {}, sky from {}, blended after the stretch",
        src.file_name().unwrap_or_default().to_string_lossy(),
        sky_path.file_name().unwrap_or_default().to_string_lossy()
    ));
    write_computed_rgb_fits(&work.join("stretched.fit"), &hdr, &[], |c, i| {
        let pixel = if top_down { i } else { (h - 1 - i / w) * w + i % w };
        target.data[pixel * 3 + c]
    })?;
    target.data.par_iter_mut().for_each(|v| *v = v.clamp(0.0, 1.0));
    write_tiff_u16_rgb(&work.join("stretched.tif"), &target)?;
    write_jpeg_rgb(&work.join("stretched.jpg"), &target, 95)?;

    // Save 1/3-size mask preview JPEG
    let mw = (w / 3).max(1);
    let mh = (h / 3).max(1);
    let small_mask = bilinear_resize_hwc(&mask_disp, w, h, 1, mw, mh);
    write_jpeg_gray(&work.join("stretched_mask.jpg"), mw, mh, &small_mask, 90)?;

    let mean_m = mask_disp.iter().sum::<f32>() / mask_disp.len().max(1) as f32;
    let pct_hi = 100.0 * mask_disp.iter().filter(|&&v| v > 0.5).count() as f64 / mask_disp.len().max(1) as f64;
    log(&format!(
        "[darkroom] blended after the stretch: mask mean {mean_m:.3}, {pct_hi:.1}% above 0.5 (preview stretched_mask.jpg)"
    ));
    Ok(())
}

#[test]
fn linked_stretch_keeps_degenerate_fields_and_boundary_settings_finite() {
    let ramp: Vec<_> = (0..256).map(|i| i as f32 / 255.).collect();
    let mostly_black = [0., 0., 0., 0., 0., 0., 0.01, 0.01, 0.01, 0.01];
    for input in [&[0.; 10][..], &[1.; 10], &[0.25; 10], &mostly_black, &ramp] {
        for shadows in [-2.5, 0., -10.] {
            for target in [0.10, 1e-12, 1. - 1e-12] {
                let (mut r, mut g, mut b) = (input.to_vec(), input.to_vec(), input.to_vec());
                apply_linked_autostretch(&mut r, &mut g, &mut b, shadows, target);
                assert!(r.iter().all(|v| (0.0..=1.0).contains(v)), "shadows={shadows} target={target}");
                assert!(r.windows(2).all(|w| w[0] <= w[1]));
                assert_eq!(r, g);
                assert_eq!(r, b);
                if input == mostly_black || input == [0.; 10] {
                    assert_eq!(r, input);
                }
                if input[0] == 1. { assert!(r[0] > 0.99); }
                if input == ramp && shadows == 0. {
                    assert_eq!(&r[..128], &[0.; 128]);
                    assert!(r[127..].windows(2).all(|w| w[0] < w[1]));
                    assert_eq!(r[255], 1.);
                }
            }
        }
    }
}

#[test]
fn linked_stretch_preserves_the_unclipped_curve() {
    let mut r = [0.0, 0.05, 0.10, 0.15, 1.0];
    let (mut g, mut b) = (r, r);
    apply_linked_autostretch(&mut r, &mut g, &mut b, -2.5, 0.10);
    assert_eq!(r, [0.0, 0.05, 0.10, 0.15, 1.0]);
}

#[test]
fn linked_stretch_hits_target_after_shadow_normalization() {
    for floor in [0.10, 0.25, 0.40] {
        let ramp: Vec<_> = (0..255).map(|i| floor + i as f32 * 0.00001).collect();
        for target in [0.05, 0.10, 0.25] {
            let (mut r, mut g, mut b) = (ramp.clone(), ramp.clone(), ramp.clone());
            apply_linked_autostretch(&mut r, &mut g, &mut b, -2.5, target);
            assert!((f64::from(r[127]) - target).abs() < 0.000005, "floor={floor} got {}", r[127]);
            assert!(r.windows(2).all(|w| w[0] <= w[1]));
            assert_eq!(r, g);
            assert_eq!(b, g);
        }
    }
}

#[test]
fn highlights_preserve_shadows_and_separate_display_whites() {
    for strength in [0.25, 0.55, 1.] {
        let mut previous = 0.;
        for i in 0..=1000 {
            let peak = i as f32 / 1000.;
            let scale = highlight_scale(peak, 0.5, strength);
            if peak <= 0.62 {
                assert_eq!(scale, 1.);
            }
            assert!(peak * scale >= previous && scale <= 1.);
            previous = peak * scale;
        }
        assert!(highlight_scale(1., 0.1, strength) < highlight_scale(1., 0.9, strength));
        assert!(highlight_scale(1., 1., strength) < 1.);
    }
}

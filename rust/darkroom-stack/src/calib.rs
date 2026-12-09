//! Calibration (dark/bias/flat), dark hot/cold pixel cosmetic correction (-cc=dark 3 3),
//! and Malvar-He-Cutler 5x5 CFA debayering.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BayerPattern {
    Rggb = 0,
    Grbg = 1,
    Gbrg = 2,
    Bggr = 3,
}

impl BayerPattern {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "RGGB" => Some(Self::Rggb),
            "GRBG" => Some(Self::Grbg),
            "GBRG" => Some(Self::Gbrg),
            "BGGR" => Some(Self::Bggr),
            _ => None,
        }
    }

    #[inline]
    pub fn color(self, x: usize, y: usize) -> u8 {
        let px = x & 1;
        let py = y & 1;
        match self {
            Self::Rggb => match (py, px) {
                (0, 0) => 0,
                (1, 1) => 2,
                _ => 1,
            },
            Self::Grbg => match (py, px) {
                (0, 1) => 0,
                (1, 0) => 2,
                _ => 1,
            },
            Self::Gbrg => match (py, px) {
                (1, 0) => 0,
                (0, 1) => 2,
                _ => 1,
            },
            Self::Bggr => match (py, px) {
                (1, 1) => 0,
                (0, 0) => 2,
                _ => 1,
            },
        }
    }

    pub fn as_u32(self) -> u32 {
        self as u32
    }
}

pub struct CalibrationContext {
    pub width: usize,
    pub height: usize,
    #[allow(dead_code)]
    pub bayer: BayerPattern,
    pub dark: Option<Vec<f32>>,
    pub bias: Option<Vec<f32>>,
    /// Normalized flat divisor per pixel (equalized per CFA plane, ~1.0).
    pub flat_norm: Option<Vec<f32>>,
    /// Indices of hot/cold pixels detected from master dark (> 3 sigma from CFA median).
    pub bad_pixels: Vec<usize>,
}

pub fn median_f32(vals: &mut [f32]) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    let mid = vals.len() / 2;
    let (_, m, _) = vals.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
    *m
}

impl CalibrationContext {
    pub fn new(
        width: usize,
        height: usize,
        bayer: BayerPattern,
        dark: Option<Vec<f32>>,
        bias: Option<Vec<f32>>,
        flat: Option<Vec<f32>>,
        cc_sigma: f32,
    ) -> Result<Self, String> {
        let npix = width * height;
        if let Some(ref d) = dark {
            if d.len() != npix {
                return Err(format!("master dark size {} does not match lights {width}x{height}", d.len()));
            }
        }
        if let Some(ref b) = bias {
            if b.len() != npix {
                return Err(format!("master bias size {} does not match lights {width}x{height}", b.len()));
            }
        }
        let flat_norm = if let Some(fl) = flat {
            if fl.len() != npix {
                return Err(format!("master flat size {} does not match lights {width}x{height}", fl.len()));
            }
            // Equalize per 2x2 Bayer sub-plane (equivalent to Siril -equalize_cfa)
            let mut plane_meds = [1.0f32; 4];
            for sub in 0..4 {
                let sy = sub / 2;
                let sx = sub % 2;
                let mut sample = Vec::with_capacity(npix / 16);
                for y in (sy..height).step_by(4) {
                    for x in (sx..width).step_by(4) {
                        let v = fl[y * width + x];
                        if v.is_finite() && v > 1e-6 {
                            sample.push(v);
                        }
                    }
                }
                let m = median_f32(&mut sample);
                plane_meds[sub] = if m > 1e-6 { m } else { 1.0 };
            }
            let mut norm = vec![1.0f32; npix];
            for y in 0..height {
                for x in 0..width {
                    let sub = (y & 1) * 2 + (x & 1);
                    let v = fl[y * width + x] / plane_meds[sub];
                    norm[y * width + x] = if v.is_finite() && v > 0.05 { v } else { 1.0 };
                }
            }
            Some(norm)
        } else {
            None
        };

        // Detect hot/cold pixels from master dark per Bayer sub-plane (-cc=dark 3 3)
        let mut bad_pixels = Vec::new();
        if let Some(ref d) = dark {
            if cc_sigma > 0.0 {
                for sub in 0..4 {
                    let sy = sub / 2;
                    let sx = sub % 2;
                    let mut sample = Vec::with_capacity(npix / 16);
                    for y in (sy..height).step_by(4) {
                        for x in (sx..width).step_by(4) {
                            let v = d[y * width + x];
                            if v.is_finite() {
                                sample.push(v);
                            }
                        }
                    }
                    let med = median_f32(&mut sample);
                    let mut devs: Vec<f32> = sample.iter().map(|&v| (v - med).abs()).collect();
                    let sigma = 1.4826 * median_f32(&mut devs);
                    if sigma > 1e-7 {
                        let hi = med + cc_sigma * sigma;
                        let lo = med - cc_sigma * sigma;
                        for y in (sy..height).step_by(2) {
                            for x in (sx..width).step_by(2) {
                                let idx = y * width + x;
                                let v = d[idx];
                                if v > hi || v < lo {
                                    bad_pixels.push(idx);
                                }
                            }
                        }
                    }
                }
            }
        }

        Ok(Self {
            width,
            height,
            bayer,
            dark,
            bias,
            flat_norm,
            bad_pixels,
        })
    }

    /// Calibrate a raw CFA frame in-place (dark/bias subtraction, flat division, hot/cold pixel fix).
    pub fn calibrate_cfa(&self, cfa: &mut [f32]) {
        if let Some(ref d) = self.dark {
            for (v, &dv) in cfa.iter_mut().zip(d.iter()) {
                *v = (*v - dv).max(0.0);
            }
        } else if let Some(ref b) = self.bias {
            for (v, &bv) in cfa.iter_mut().zip(b.iter()) {
                *v = (*v - bv).max(0.0);
            }
        }
        if let Some(ref fl) = self.flat_norm {
            for (v, &fv) in cfa.iter_mut().zip(fl.iter()) {
                *v /= fv;
            }
        }
        // Cosmetic correction: replace flagged hot/cold pixels with median of 4 same-color neighbors
        let w = self.width;
        let h = self.height;
        if !self.bad_pixels.is_empty() && w >= 4 && h >= 4 {
            let mut replacements = Vec::with_capacity(self.bad_pixels.len());
            for &idx in &self.bad_pixels {
                let y = idx / w;
                let x = idx % w;
                let mut nb = [0.0f32; 4];
                let mut n = 0;
                if x >= 2 {
                    nb[n] = cfa[idx - 2];
                    n += 1;
                }
                if x + 2 < w {
                    nb[n] = cfa[idx + 2];
                    n += 1;
                }
                if y >= 2 {
                    nb[n] = cfa[idx - 2 * w];
                    n += 1;
                }
                if y + 2 < h {
                    nb[n] = cfa[idx + 2 * w];
                    n += 1;
                }
                let rep = median_f32(&mut nb[..n]);
                replacements.push((idx, rep));
            }
            for (idx, rep) in replacements {
                cfa[idx] = rep;
            }
        }
    }
}

#[inline]
fn sample_cfa(src: &[f32], x: isize, y: isize, w: usize, h: usize) -> f32 {
    let cx = x.clamp(0, (w as isize) - 1) as usize;
    let cy = y.clamp(0, (h as isize) - 1) as usize;
    src[cy * w + cx]
}

/// CPU Malvar-He-Cutler 5x5 demosaicing at integer `(x, y)` (matches `shaders/stack.metal`).
#[inline]
pub fn debayer_mhc_pixel(src: &[f32], x: usize, y: usize, w: usize, h: usize, bayer: BayerPattern) -> [f32; 3] {
    let xi = x as isize;
    let yi = y as isize;
    let c = sample_cfa(src, xi, yi, w, h);
    let n1 = sample_cfa(src, xi, yi - 1, w, h);
    let s1 = sample_cfa(src, xi, yi + 1, w, h);
    let w1 = sample_cfa(src, xi - 1, yi, w, h);
    let e1 = sample_cfa(src, xi + 1, yi, w, h);
    let n2 = sample_cfa(src, xi, yi - 2, w, h);
    let s2 = sample_cfa(src, xi, yi + 2, w, h);
    let w2 = sample_cfa(src, xi - 2, yi, w, h);
    let e2 = sample_cfa(src, xi + 2, yi, w, h);
    let nw = sample_cfa(src, xi - 1, yi - 1, w, h);
    let ne = sample_cfa(src, xi + 1, yi - 1, w, h);
    let sw = sample_cfa(src, xi - 1, yi + 1, w, h);
    let se = sample_cfa(src, xi + 1, yi + 1, w, h);

    match bayer.color(x, y) {
        0 => {
            let g = (4.0 * c + 2.0 * (n1 + s1 + w1 + e1) - (n2 + s2 + w2 + e2)) * 0.125;
            let b = (6.0 * c + 2.0 * (nw + ne + sw + se) - 1.5 * (n2 + s2 + w2 + e2)) * 0.125;
            [c, g, b]
        }
        2 => {
            let g = (4.0 * c + 2.0 * (n1 + s1 + w1 + e1) - (n2 + s2 + w2 + e2)) * 0.125;
            let r = (6.0 * c + 2.0 * (nw + ne + sw + se) - 1.5 * (n2 + s2 + w2 + e2)) * 0.125;
            [r, g, c]
        }
        _ => {
            let r_on_row = bayer.color(x + 1, y) == 0;
            let h_val = (5.0 * c + 4.0 * (w1 + e1) - (nw + ne + sw + se + w2 + e2) + 0.5 * (n2 + s2)) * 0.125;
            let v_val = (5.0 * c + 4.0 * (n1 + s1) - (nw + ne + sw + se + n2 + s2) + 0.5 * (w2 + e2)) * 0.125;
            if r_on_row {
                [h_val, c, v_val]
            } else {
                [v_val, c, h_val]
            }
        }
    }
}

/// Measure per-channel (R, G, B) median and MAD directly from a raw calibrated CFA frame (4x4 stride).
pub fn cfa_channel_stats(cfa: &[f32], w: usize, h: usize, bayer: BayerPattern) -> ([f32; 3], [f32; 3]) {
    let mut chans = [Vec::with_capacity(w * h / 32), Vec::with_capacity(w * h / 16), Vec::with_capacity(w * h / 32)];
    for y in (0..h).step_by(4) {
        for x in (0..w).step_by(4) {
            let v00 = cfa[y * w + x];
            if v00.is_finite() {
                chans[bayer.color(x, y) as usize].push(v00);
            }
            if x + 1 < w {
                let v10 = cfa[y * w + x + 1];
                if v10.is_finite() {
                    chans[bayer.color(x + 1, y) as usize].push(v10);
                }
            }
            if y + 1 < h {
                let v01 = cfa[(y + 1) * w + x];
                if v01.is_finite() {
                    chans[bayer.color(x, y + 1) as usize].push(v01);
                }
                if x + 1 < w {
                    let v11 = cfa[(y + 1) * w + x + 1];
                    if v11.is_finite() {
                        chans[bayer.color(x + 1, y + 1) as usize].push(v11);
                    }
                }
            }
        }
    }
    let mut meds = [0.0f32; 3];
    let mut mads = [1e-5f32; 3];
    for c in 0..3 {
        let m = median_f32(&mut chans[c]);
        meds[c] = m;
        let mut devs: Vec<f32> = chans[c].iter().map(|&v| (v - m).abs()).collect();
        let d = median_f32(&mut devs);
        mads[c] = if d > 1e-6 { d } else { 1e-6 };
    }
    (meds, mads)
}

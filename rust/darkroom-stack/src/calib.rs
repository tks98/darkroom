//! Calibration (dark/bias/flat), dark hot/cold pixel cosmetic correction (-cc=dark 3 3),
//! Malvar-He-Cutler 5x5 CFA debayering, and pure-Rust IEEE 754 binary16 (f16) packing.

/// Convert an `f32` to IEEE 754 binary16 (`u16`), rounding to nearest-even and clamping
/// finite overflow to `±65504.0` (matches Apple Metal `half` natively).
#[inline]
pub fn f32_to_f16(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32;
    let mant = bits & 0x007F_FFFF;

    if exp == 0xFF {
        return if mant != 0 { 0 } else { sign | 0x7BFF };
    }
    let half_exp = exp - 127 + 15;
    if half_exp >= 31 {
        return sign | 0x7BFF;
    }
    if half_exp <= 0 {
        if half_exp < -10 {
            return sign;
        }
        let m = mant | 0x0080_0000;
        let shift = (14 - half_exp) as u32;
        let round_bit = 1u32 << (shift - 1);
        let sticky = m & (round_bit - 1);
        let mut h_mant = m >> shift;
        if (m & round_bit) != 0 && (sticky != 0 || (h_mant & 1) != 0) {
            h_mant += 1;
        }
        return sign | (h_mant as u16);
    }
    let round = mant + 0x0000_0FFF + ((mant >> 13) & 1);
    if (round & 0x0080_0000) != 0 {
        let next_exp = half_exp + 1;
        if next_exp >= 31 {
            return sign | 0x7BFF;
        }
        return sign | ((next_exp as u16) << 10);
    }
    sign | ((half_exp as u16) << 10) | ((round >> 13) as u16)
}

/// Convert an IEEE 754 binary16 (`u16`) back to `f32`.
#[inline]
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h & 0x8000) as u32) << 16;
    let exp = ((h >> 10) & 0x1F) as u32;
    let mant = (h & 0x03FF) as u32;
    if exp == 0 {
        if mant == 0 {
            return f32::from_bits(sign);
        }
        let mut m = mant;
        let mut e = 127 - 14;
        while (m & 0x0400) == 0 {
            m <<= 1;
            e -= 1;
        }
        m &= 0x03FF;
        return f32::from_bits(sign | (e << 23) | (m << 13));
    }
    if exp == 31 {
        return f32::from_bits(sign | 0x7F80_0000 | (mant << 13));
    }
    f32::from_bits(sign | ((exp + 127 - 15) << 23) | (mant << 13))
}

pub fn pack_cfa_f16(cfa: &[f32]) -> Vec<u16> {
    cfa.iter().map(|&v| f32_to_f16(v)).collect()
}

/// 2-pass RCD (directional color-difference) demosaicing on a source row band `[band_y0 .. band_y0 + band_h)`
/// from a packed `f16` CFA buffer (matches `rcd_green_band` + `rcd_chroma_band` in `shaders/stack.metal`).
pub fn debayer_rcd_band_f16(
    cfa: &[u16],
    w: usize,
    h: usize,
    band_y0: usize,
    band_h: usize,
    bayer: BayerPattern,
) -> Vec<[f32; 3]> {
    let at = |ix: isize, iy: isize| -> f32 {
        let cx = ix.clamp(0, (w - 1) as isize) as usize;
        let cy = iy.clamp(0, (h - 1) as isize) as usize;
        f16_to_f32(cfa[cy * w + cx])
    };
    let mut green = vec![0.0f32; band_h * w];
    let eps = 1e-6f32;

    // Pass 1: directional gradient-weighted green reconstruction
    for dy in 0..band_h {
        let y = band_y0 + dy;
        let iy = y as isize;
        for x in 0..w {
            let ix = x as isize;
            let c = at(ix, iy);
            if bayer.color(x, y) == 1 {
                green[dy * w + x] = c;
                continue;
            }
            let n1 = at(ix, iy - 1);
            let s1 = at(ix, iy + 1);
            let w1 = at(ix - 1, iy);
            let e1 = at(ix + 1, iy);
            let n2 = at(ix, iy - 2);
            let s2 = at(ix, iy + 2);
            let w2 = at(ix - 2, iy);
            let e2 = at(ix + 2, iy);
            let nw = at(ix - 1, iy - 1);
            let ne = at(ix + 1, iy - 1);
            let sw = at(ix - 1, iy + 1);
            let se = at(ix + 1, iy + 1);

            let dv = (n1 - s1) * (n1 - s1)
                + (2.0 * c - n2 - s2) * (2.0 * c - n2 - s2) * 0.5
                + 0.5 * ((nw - sw) * (nw - sw) + (ne - se) * (ne - se));
            let dh = (w1 - e1) * (w1 - e1)
                + (2.0 * c - w2 - e2) * (2.0 * c - w2 - e2) * 0.5
                + 0.5 * ((nw - ne) * (nw - ne) + (sw - se) * (sw - se));

            let g_v = 0.5 * (n1 + s1) + 0.25 * (2.0 * c - n2 - s2);
            let g_h = 0.5 * (w1 + e1) + 0.25 * (2.0 * c - w2 - e2);
            let wv = 1.0 / (dv + eps);
            let wh = 1.0 / (dh + eps);
            let g = (wv * g_v + wh * g_h) / (wv + wh);
            let g_min = n1.min(s1).min(w1.min(e1));
            let g_max = n1.max(s1).max(w1.max(e1));
            green[dy * w + x] = g.clamp(g_min * 0.5, (g_max * 1.5).max(g_max + 1e-5));
        }
    }

    let at_g = |ix: isize, iy: isize| -> f32 {
        let cx = ix.clamp(0, (w - 1) as isize) as usize;
        let cy = (iy - band_y0 as isize).clamp(0, (band_h - 1) as isize) as usize;
        green[cy * w + cx]
    };

    // Pass 2: directional color-difference (R-G, B-G) interpolation
    let mut rgb = vec![[0.0f32; 3]; band_h * w];
    for dy in 0..band_h {
        let y = band_y0 + dy;
        let iy = y as isize;
        for x in 0..w {
            let ix = x as isize;
            let g = green[dy * w + x];
            let c = at(ix, iy);
            let col = bayer.color(x, y);
            let (r, b) = if col == 0 || col == 2 {
                let d_nw = at(ix - 1, iy - 1) - at_g(ix - 1, iy - 1);
                let d_ne = at(ix + 1, iy - 1) - at_g(ix + 1, iy - 1);
                let d_sw = at(ix - 1, iy + 1) - at_g(ix - 1, iy + 1);
                let d_se = at(ix + 1, iy + 1) - at_g(ix + 1, iy + 1);
                let dp = (d_nw - d_se) * (d_nw - d_se);
                let dq = (d_ne - d_sw) * (d_ne - d_sw);
                let wp = 1.0 / (dp + eps);
                let wq = 1.0 / (dq + eps);
                let opp_diff = (wp * 0.5 * (d_nw + d_se) + wq * 0.5 * (d_ne + d_sw)) / (wp + wq);
                let opp = (g + opp_diff).max(0.0);
                if col == 0 {
                    (c, opp)
                } else {
                    (opp, c)
                }
            } else {
                let d_w = at(ix - 1, iy) - at_g(ix - 1, iy);
                let d_e = at(ix + 1, iy) - at_g(ix + 1, iy);
                let d_n = at(ix, iy - 1) - at_g(ix, iy - 1);
                let d_s = at(ix, iy + 1) - at_g(ix, iy + 1);
                let h_val = (g + 0.5 * (d_w + d_e)).max(0.0);
                let v_val = (g + 0.5 * (d_n + d_s)).max(0.0);
                if bayer.color(x + 1, y) == 0 {
                    (h_val, v_val)
                } else {
                    (v_val, h_val)
                }
            };
            rgb[dy * w + x] = [r, g, b];
        }
    }
    rgb
}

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

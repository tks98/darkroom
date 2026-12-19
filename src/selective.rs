use crate::{
    finish::box_mean,
    image_io::{maximum_filter_box, percentile_f32, RgbImage},
};
use rayon::prelude::*;

#[derive(Default)]
pub struct Adjustments {
    light: [f32; 3],
    color: [f32; 3],
    mask: usize,
    detail: f32,
    tone: crate::tone::Tone,
}

pub(crate) fn smooth(x: f32) -> f32 {
    let t = x.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub(crate) fn luma(p: &[f32]) -> f32 {
    0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
}

// Measure compact peaks against their brightest opposing pair. A simple
// high-pass also selects long ridges and the bright side of a dust lane.
pub(crate) fn masks(image: &RgbImage) -> (Vec<f32>, Vec<f32>) {
    let (w, h) = (image.width, image.height);
    let mut field: Vec<_> = image.data.par_chunks_exact(3).map(luma).collect();
    let peaks: Vec<_> = field
        .par_iter()
        .enumerate()
        .map(|(i, &v)| {
            let (x, y) = (i % w, i / w);
            let (l, r) = (x.saturating_sub(6), (x + 6).min(w - 1));
            let (t, b) = (y.saturating_sub(6), (y + 6).min(h - 1));
            let at = |x: usize, y: usize| field[y * w + x];
            let ridge = (at(l, y) + at(r, y))
                .max(at(x, t) + at(x, b))
                .max(at(l, t) + at(r, b))
                .max(at(r, t) + at(l, b))
                * 0.5;
            smooth((v - ridge - 0.035) / 0.10)
        })
        .collect();
    let stars = box_mean(&maximum_filter_box(&peaks, w, h, 2), w, h, 1);
    drop(peaks);
    // Suppress point sources before estimating extended structure.
    let local = box_mean(&field, w, h, 7);
    field
        .par_iter_mut()
        .enumerate()
        .for_each(|(i, v)| *v += stars[i] * (local[i] - *v));
    drop(local);
    let broad = box_mean(&field, w, h, 10);
    drop(field);
    let mut sample: Vec<_> = broad
        .iter()
        .step_by(broad.len().div_ceil(200000))
        .copied()
        .collect();
    let floor = percentile_f32(&mut sample, 25.);
    let spread = (percentile_f32(&mut sample, 50.) - floor).max(0.008);
    // Reject residual star halos. Extended light should continue on both
    // sides along at least one axis, even for a thin edge-on galaxy.
    let extended: Vec<_> = broad
        .par_iter()
        .enumerate()
        .map(|(i, &v)| {
            let (x, y) = (i % w, i / w);
            let at = |dx: isize, dy: isize| {
                broad[y.saturating_add_signed(dy).min(h - 1) * w
                    + x.saturating_add_signed(dx).min(w - 1)]
            };
            let support = at(-16, 0)
                .min(at(16, 0))
                .max(at(0, -16).min(at(0, 16)))
                .max(at(-12, -12).min(at(12, 12)))
                .max(at(12, -12).min(at(-12, 12)));
            smooth((v.min(support) - floor - 1.4 * spread) / (3. * spread).max(0.045))
        })
        .collect();
    drop(broad);
    (stars, box_mean(&extended, w, h, 8))
}

impl Adjustments {
    pub fn set(&mut self, key: &str, v: f64) -> Result<bool, &'static str> {
        if key == "subjectDetail" {
            if !(-1.0..=1.).contains(&v) { return Err("Invalid detail adjustment"); }
            self.detail = v as f32;
            return Ok(true);
        }
        if key == "showMask" {
            if !(0.0..=4.).contains(&v) || v.fract() != 0. {
                return Err("Invalid mask");
            }
            self.mask = v as usize;
            return Ok(true);
        }
        for (keys, values) in [
            (["subjectLight", "starsLight", "skyLight"], &mut self.light),
            (["subjectColor", "starsColor", "skyColor"], &mut self.color),
        ] {
            if let Some(i) = keys.iter().position(|&k| k == key) {
                if !(-1.0..=1.).contains(&v) {
                    return Err("Invalid selective adjustment");
                }
                values[i] = v as f32;
                return Ok(true);
            }
        }
        self.tone.set(key,v)
    }
    pub fn active(&self) -> bool {
        self.automatic() || self.tone.active() || self.mask == 4
    }
    pub(crate) fn automatic(&self) -> bool {
        self.mask != 4 && (self.detail != 0. || self.mask != 0 || self.light != [0.; 3] || self.color != [0.; 3])
    }

    pub fn apply(&self, image: &mut RgbImage) {
        if !self.active() {
            return;
        }
        if self.automatic() {
            self.apply_masks(image, &masks(image));
        } else {
            self.tone.apply(image, self.mask == 4);
        }
    }

    pub(crate) fn apply_masks(&self, image: &mut RgbImage, masks: &(Vec<f32>, Vec<f32>)) {
        self.apply_regions(image, masks);
        if self.mask == 0 { self.tone.apply(image, false); }
    }

    fn apply_regions(&self, image: &mut RgbImage, masks: &(Vec<f32>, Vec<f32>)) {
        let (stars, broad) = masks;
        if self.mask == 0 && self.detail != 0. {
            crate::detail::apply(image, stars, broad, self.detail);
            if self.light == [0.; 3] && self.color == [0.; 3] { return; }
        }
        image
            .data
            .par_chunks_exact_mut(3)
            .enumerate()
            .for_each(|(i, p)| {
                let s = stars[i];
                let weights = [(1. - s) * broad[i], s, (1. - s) * (1. - broad[i])];
                if self.mask != 0 {
                    p.fill(weights[self.mask - 1]);
                    return;
                }
                let mix = |v: [f32; 3]| weights[0] * v[0] + weights[1] * v[1] + weights[2] * v[2];
                let exposure = mix(self.light).exp2();
                let saturation = mix(self.color);
                let y = luma(p);
                for c in p {
                    let x = (*c + (*c - y) * saturation).clamp(0., 1.);
                    *c = x * exposure / (1. + x * (exposure - 1.));
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_regions_and_validate_controls() {
        let mut image = RgbImage {
            width: 128,
            height: 128,
            data: vec![0.1; 128 * 128 * 3],
        };
        for y in 40..88 {
            for x in 40..88 {
                let i = 3 * (y * 128 + x);
                image.data[i..i + 3].fill(0.4);
            }
        }
        let star = 16 * 128 + 16;
        image.data[3 * star..3 * star + 3].fill(0.8);
        let (s, b) = masks(&image);
        assert!(s[star] > 0.99 && b[star] < 0.01);
        assert!(b[64 * 128 + 64] > 0.99 && s[64 * 128 + 64] < 0.01);
        assert!(s[0] + b[0] < 0.01);
        let mut a = Adjustments::default();
        assert!(a.set("skyColor", 1.1).is_err() && a.set("showMask", 1.5).is_err());
        a.set("subjectLight", 1.).unwrap();
        a.apply(&mut image);
        assert!(image.data[3 * (64 * 128 + 64)] > 0.55);
        assert_eq!(image.data[3 * star], 0.8);
        assert_eq!(image.data[0], 0.1);
        let mut tiny = RgbImage {
            width: 1,
            height: 1,
            data: vec![0.2, 0.4, 0.6],
        };
        a.set("skyColor", -1.).unwrap();
        a.apply(&mut tiny);
        assert_eq!(tiny.data[0], tiny.data[2]);
    }
}

//! Display-space levels and piecewise-linear curves. A single ellipse is
//! anchored to the uncropped frame so reframing cannot move a local edit.
use crate::{image_io::RgbImage, selective::smooth};
use rayon::prelude::*;

pub const KEYS: [&str; 20] = [
    "curveRGB1",
    "curveRGB2",
    "curveRGB3",
    "curveRed1",
    "curveRed2",
    "curveRed3",
    "curveGreen1",
    "curveGreen2",
    "curveGreen3",
    "curveBlue1",
    "curveBlue2",
    "curveBlue3",
    "levelBlack",
    "levelWhite",
    "maskMode",
    "maskX",
    "maskY",
    "maskRX",
    "maskRY",
    "maskFeather",
];

#[derive(Default)]
pub struct Tone([f32; 20]);

// Fixed knots and bounded offsets guarantee a strictly increasing curve.
fn curve(x: f32, offsets: &[f32]) -> f32 {
    let t = x * 4.;
    let i = (t as usize).min(3);
    let a = if i == 0 { 0. } else { offsets[i - 1] };
    let b = if i == 3 { 0. } else { offsets[i] };
    x + 0.12 * (a + (t - i as f32) * (b - a))
}

impl Tone {
    pub fn set(&mut self, key: &str, value: f64) -> Result<bool, &'static str> {
        let Some(i) = KEYS.iter().position(|&k| k == key) else {
            return Ok(false);
        };
        let min = if matches!(i, 12 | 13 | 17 | 18) {
            0.
        } else {
            -1.
        };
        if !(min..=1.).contains(&value) || (i == 14 && value.fract() != 0.) {
            return Err("Invalid curve or mask value");
        }
        self.0[i] = value as f32;
        Ok(true)
    }
    pub fn active(&self) -> bool {
        self.0[..14].iter().any(|v| *v != 0.)
    }

    pub fn apply(&self, image: &mut RgbImage, show: bool) {
        if !show && !self.active() {
            return;
        }
        let v = &self.0;
        let (w, h) = (image.width, image.height);
        let (low, high) = (0.49 * v[12], 1. - 0.49 * v[13]);
        let radius = |r: f32| if r == 0. { 0.25 } else { r.max(0.000001) };
        let (rx, ry) = (radius(v[17]), radius(v[18]));
        let feather = (v[19] + 1.) * 0.5;
        image
            .data
            .par_chunks_exact_mut(w * 3)
            .enumerate()
            .for_each(|(y, row)| {
                let dy = ((y as f32 + 0.5) / h as f32 - (v[16] + 1.) * 0.5) / ry;
                for (x, p) in row.chunks_exact_mut(3).enumerate() {
                    let weight = if v[14] == 0. {
                        1.
                    } else {
                        let dx = ((x as f32 + 0.5) / w as f32 - (v[15] + 1.) * 0.5) / rx;
                        let d2 = dx * dx + dy * dy;
                        let inside = if d2 >= 1. {
                            0.
                        } else if feather == 0. {
                            1.
                        } else {
                            smooth((1. - d2.sqrt()) / feather)
                        };
                        if v[14] > 0. {
                            inside
                        } else {
                            1. - inside
                        }
                    };
                    if show {
                        p.fill(weight);
                        continue;
                    }
                    if weight == 0. {
                        continue;
                    }
                    for (c, a) in p.iter_mut().enumerate() {
                        let x = ((*a - low) / (high - low)).clamp(0., 1.);
                        let target = curve(curve(x, &v[..3]), &v[3 + c * 3..6 + c * 3]);
                        *a += weight * (target - *a);
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monotone_and_bounded() {
        for signs in 0..8 {
            let p: [f32; 3] = std::array::from_fn(|i| if signs & (1 << i) == 0 { -1. } else { 1. });
            let mut last = 0.;
            for i in 0..=65535 {
                let y = curve(i as f32 / 65535., &p);
                assert!((last..=1.).contains(&y));
                last = y;
            }
            assert_eq!(last, 1.);
        }
    }
    #[test]
    fn channel_levels_and_mask() {
        let mut t = Tone::default();
        assert!(t.set("maskMode", 0.2).is_err());
        assert!(t.set("levelBlack", -0.1).is_err());
        assert!(t.set("curveBlue3", f64::NAN).is_err());
        let mut im = RgbImage::new(5, 5, vec![0.5; 75]);
        t.set("curveRed2", 1.).unwrap();
        t.set("maskMode", 1.).unwrap();
        t.apply(&mut im, false);
        assert_eq!(&im.data[36..39], &[0.62, 0.5, 0.5]);
        assert_eq!(im.data[0], 0.5);
        t.set("maskMode", -1.).unwrap();
        t.apply(&mut im, true);
        assert_eq!((im.data[0], im.data[36]), (1., 0.));
        t.set("maskMode", 0.).unwrap();
        t.set("levelBlack", 1.).unwrap();
        t.set("levelWhite", 1.).unwrap();
        im.data[..3].copy_from_slice(&[0.48, 0.5, 0.52]);
        t.apply(&mut im, false);
        assert_eq!(&im.data[..3], &[0., 0.5, 1.]);
    }
}

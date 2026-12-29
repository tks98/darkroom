//! In-process selective editing. No files, UI, subprocesses or transport state.
use crate::{
    error::{Result, StageError},
    finish::crop_rgb,
    image_io::RgbImage,
    selective::{self, Adjustments},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Controls = BTreeMap<String, f64>;
pub const KEYS: [&str; 27] = {
    let mut keys = [""; 27];
    let regions = [
        "subjectDetail",
        "subjectLight",
        "subjectColor",
        "starsLight",
        "starsColor",
        "skyLight",
        "skyColor",
    ];
    let mut i = 0;
    while i < keys.len() {
        keys[i] = if i < regions.len() {
            regions[i]
        } else {
            crate::tone::KEYS[i - regions.len()]
        };
        i += 1;
    }
    keys
};

/// The native app and MCP use the same contract as the renderer.
#[derive(Serialize)]
pub struct Control {
    pub minimum: f64,
    pub maximum: f64,
    pub default: f64,
    pub integer: bool,
    pub tone: bool,
}

pub fn controls() -> BTreeMap<&'static str, Control> {
    KEYS.into_iter().map(|k| (k, control(k))).collect()
}

pub(crate) fn control(key: &str) -> Control {
    Control {
        minimum: if matches!(key, "levelBlack" | "levelWhite" | "maskRX" | "maskRY") {
            0.
        } else {
            -1.
        },
        maximum: 1.,
        default: 0.,
        integer: key == "maskMode",
        tone: crate::tone::KEYS.contains(&key),
    }
}

impl Control {
    pub fn accepts(&self, value: f64) -> bool {
        (self.minimum..=self.maximum).contains(&value) && (!self.integer || value.fract() == 0.)
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mask {
    Subject,
    Stars,
    Background,
    Manual,
}

fn adjustments(values: &Controls) -> Result<Adjustments> {
    let mut edits = Adjustments::default();
    for (k, &v) in values {
        if !KEYS.contains(&k.as_str()) || !edits.set(k, v).map_err(StageError::new)? {
            return Err(StageError::new("Unsupported selective control"));
        }
    }
    Ok(edits)
}

/// A fixed, full-resolution reference. Only one pair of masks is cached.
/// Coordinates in inspection requests are relative to the visible crop.
pub struct Experiment {
    base: RgbImage,
    current: Controls,
    crop: [usize; 4],
    masks: Option<(Vec<f32>, Vec<f32>)>,
}

impl Experiment {
    pub fn new(base: RgbImage, current: Controls, mut crop: [usize; 4]) -> Result<Self> {
        let (w, h) = (base.width, base.height);
        if w.checked_mul(h).and_then(|n| n.checked_mul(3)) != Some(base.data.len())
            || base.data.iter().any(|v| !(0.0..=1.).contains(v))
        {
            return Err(StageError::new("Expected normalized RGB pixels"));
        }
        adjustments(&current)?;
        if crop == [0; 4] {
            crop = [0, 0, w, h]
        }
        let [x, y, cw, ch] = crop;
        if cw == 0
            || ch == 0
            || x.checked_add(cw).is_none_or(|n| n > w)
            || y.checked_add(ch).is_none_or(|n| n > h)
        {
            return Err(StageError::new("Invalid snapshot crop"));
        }
        Ok(Self {
            base,
            current,
            crop,
            masks: None,
        })
    }

    pub fn dimensions(&self) -> [usize; 2] {
        [self.crop[2], self.crop[3]]
    }
    pub fn current(&self) -> &Controls {
        &self.current
    }
    pub fn settings(&self, patch: &Controls) -> Result<Controls> {
        adjustments(patch)?;
        let mut values = self.current.clone();
        values.extend(patch.clone());
        Ok(values)
    }

    /// Patches replace absolute settings, never compound previous trials.
    pub fn render(&mut self, patch: &Controls, mask: Option<Mask>) -> Result<RgbImage> {
        let edits = adjustments(&self.settings(patch)?)?;
        self.render_adjustments(edits, mask)
    }

    fn render_adjustments(
        &mut self,
        mut edits: Adjustments,
        mask: Option<Mask>,
    ) -> Result<RgbImage> {
        if let Some(region) = mask {
            let index = match region {
                Mask::Subject => 1.,
                Mask::Stars => 2.,
                Mask::Background => 3.,
                Mask::Manual => 4.,
            };
            edits.set("showMask", index).map_err(StageError::new)?;
        }
        let mut image = self.base.clone();
        if edits.active() {
            if edits.automatic() {
                let masks = self
                    .masks
                    .get_or_insert_with(|| selective::masks(&self.base));
                edits.apply_masks(&mut image, masks);
            } else {
                edits.apply(&mut image);
            }
            // Match the app's TIFF16 rounding before computing measurements.
            quantize(&mut image);
        }
        let [x, y, w, h] = self.crop;
        if w == image.width && h == image.height {
            Ok(image)
        } else {
            crop_rgb(&image, x, y, w, h)
        }
    }

    pub fn release_masks(&mut self) {
        self.masks = None
    }
}

pub(crate) fn quantize(image: &mut RgbImage) {
    use rayon::prelude::*;
    image.data.par_iter_mut().for_each(|v| {
        *v = ((*v).clamp(0., 1.) * 65535. + 0.5) as u16 as f32 / 65535.;
    });
}

// A finished base has already crossed the TIFF16 rounding boundary.
// Keeping those samples as u16 is lossless. Masks retain full f32 precision.
const PREVIEW_BYTES: usize = 192 << 20;
const MAX_CACHED_PIXELS: usize = PREVIEW_BYTES / (3 * size_of::<u16>() + 2 * size_of::<f32>());

struct CachedFrame {
    params: crate::finish::FinishParams,
    sources: [String; 2],
    width: usize,
    height: usize,
    pixels: Vec<u16>,
    masks: Option<(Vec<f32>, Vec<f32>)>,
}

#[derive(Default)]
pub struct Preview {
    cached: Option<CachedFrame>,
}

impl Preview {
    pub fn render(
        &mut self,
        original: &std::path::Path,
        starless: Option<&std::path::Path>,
        params: &crate::finish::FinishParams,
        edits: Adjustments,
        crop: [usize; 4],
    ) -> Result<RgbImage> {
        let fingerprint = || -> Result<[String; 2]> {
            Ok([
                crate::models::sha256_file(original)?,
                starless
                    .map(crate::models::sha256_file)
                    .transpose()?
                    .unwrap_or_default(),
            ])
        };
        let key = fingerprint()?;
        if let Some(work) = original.parent() {
            crate::finals::check_edit_sources(work, &key)?;
        }
        use rayon::prelude::*;
        let mut frame = if let Some(cached) = self
            .cached
            .as_ref()
            .filter(|c| c.params == *params && c.sources == key)
        {
            let rgb = cached
                .pixels
                .par_iter()
                .map(|&v| v as f32 / 65535.)
                .collect();
            RgbImage::new(cached.width, cached.height, rgb)
        } else {
            // Evict the old project before allocating the next full frame.
            self.cached = None;
            let mut base = crate::finish::render_finish(original, starless, params, |_| {})?;
            if fingerprint()? != key {
                return Err(StageError::new(
                    "The project changed during rendering. Retry the edit.",
                ));
            }
            if base.data.len() / 3 <= MAX_CACHED_PIXELS {
                let pixels = base
                    .data
                    .par_iter_mut()
                    .map(|v| {
                        let sample = ((*v).clamp(0., 1.) * 65535. + 0.5) as u16;
                        *v = sample as f32 / 65535.;
                        sample
                    })
                    .collect();
                self.cached = Some(CachedFrame {
                    params: params.clone(),
                    sources: key,
                    width: base.width,
                    height: base.height,
                    pixels,
                    masks: None,
                });
            } else {
                quantize(&mut base);
            }
            base
        };
        if edits.active() {
            if let Some(cached) = self.cached.as_mut().filter(|_| edits.automatic()) {
                let masks = cached.masks.get_or_insert_with(|| selective::masks(&frame));
                edits.apply_masks(&mut frame, masks);
            } else {
                edits.apply(&mut frame);
            }
            quantize(&mut frame);
        }
        if crop == [0; 4] {
            Ok(frame)
        } else {
            let [x, y, w, h] = crop;
            crop_rgb(&frame, x, y, w, h)
        }
    }
}

/// Box integration in display space. Every source pixel contributes, even
/// when an isolated star would fall between bilinear sample centres.
pub fn overview(image: &RgbImage, limit: usize) -> RgbImage {
    use rayon::prelude::*;
    let (w, h) = (image.width, image.height);
    if w.max(h) <= limit {
        return image.clone();
    }
    let scale = limit.max(1) as f64 / w.max(h) as f64;
    let width = ((w as f64 * scale).round() as usize).max(1);
    let height = ((h as f64 * scale).round() as usize).max(1);
    let mut data = vec![0.; width * height * 3];
    let bounds = |i: usize, n: usize, m: usize| {
        (
            i as f64 * n as f64 / m as f64,
            (i + 1) as f64 * n as f64 / m as f64,
        )
    };
    let overlap =
        |index: usize, start: f64, end: f64| end.min((index + 1) as f64) - start.max(index as f64);
    data.par_chunks_mut(width * 3)
        .enumerate()
        .for_each(|(y, row)| {
            let (top, bottom) = bounds(y, h, height);
            for (x, pixel) in row.chunks_exact_mut(3).enumerate() {
                let (left, right) = bounds(x, w, width);
                let mut rgb = [0.; 3];
                for sy in top as usize..bottom.ceil() as usize {
                    let dy = overlap(sy, top, bottom);
                    for sx in left as usize..right.ceil() as usize {
                        let weight = dy * overlap(sx, left, right);
                        let i = (sy * w + sx) * 3;
                        for c in 0..3 {
                            rgb[c] += image.data[i + c] as f64 * weight
                        }
                    }
                }
                for c in 0..3 {
                    pixel[c] = (rgb[c] / ((right - left) * (bottom - top))) as f32
                }
            }
        });
    RgbImage::new(width, height, data)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn downsample_keeps_point_sources() {
        let mut base = RgbImage::new(7, 5, vec![0.; 7 * 5 * 3]);
        base.data[0] = 1.;
        let thumb = overview(&base, 3);
        assert_eq!((thumb.width, thumb.height), (3, 2));
        assert!((thumb.data.iter().sum::<f32>() - 6. / 35.).abs() < 1e-6);
    }
    #[test]
    fn same_as_mac_helper_before_crop_and_after_cache_release() {
        let mut image = RgbImage::new(32, 48, vec![0.11; 32 * 48 * 3]);
        image.data[3 * (32 * 18 + 13)] = 0.9;
        let mut session = Experiment::new(image.clone(), Controls::new(), [5, 6, 24, 24]).unwrap();
        let patch = Controls::from([("skyLight".into(), -0.25), ("starsColor".into(), 0.3)]);
        let before = session.render(&Controls::new(), None).unwrap();
        let first = session.render(&patch, None).unwrap();
        let mut app = Adjustments::default();
        for (k, &v) in &patch {
            app.set(k, v).unwrap();
        }
        app.apply(&mut image);
        let expected = crop_rgb(&image, 5, 6, 24, 24).unwrap();
        for (a, b) in first.data.iter().zip(expected.data) {
            assert_eq!((a * 65535.).round() as u16, (b * 65535. + 0.5) as u16)
        }
        session
            .render(&Controls::new(), Some(Mask::Subject))
            .unwrap();
        assert_eq!(
            before.data,
            session.render(&Controls::new(), None).unwrap().data
        );
        session.release_masks();
        assert_eq!(first.data, session.render(&patch, None).unwrap().data);
    }
}

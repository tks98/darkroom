//! Matched, native-scale inspection sheets. Choose the tile locations on
//! the reference only, so a brighter trial never silently moves the crops.
use crate::{error::Result, experiment::overview, finish::crop_rgb, image_io::RgbImage};

pub struct Inspection {
    pub regions: [[usize; 4]; 3],
}

impl Inspection {
    pub fn locate(reference: &RgbImage) -> Self {
        let (w, h) = (reference.width, reference.height);
        let side = 256.min(w).min(h);
        // Limit the search to an evenly spaced grid. Sample at fixed strides
        // within tiles. A mean favours extended highlights over single peaks.
        let cols = w.div_ceil(side).min(16);
        let rows = h.div_ceil(side).min(16);
        let mut tiles = Vec::new();
        for r in 0..rows {
            for c in 0..cols {
                let x = c * (w - side) / (cols - 1).max(1);
                let y = r * (h - side) / (rows - 1).max(1);
                let mut sum = 0.;
                let mut squares = 0.;
                let mut n = 0.;
                for j in (y..y + side).step_by(3) {
                    for i in (x..x + side).step_by(3) {
                        let p = &reference.data[(j * w + i) * 3..];
                        let v = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
                        sum += v;
                        squares += v * v;
                        n += 1.;
                    }
                }
                let mean = sum / n;
                let contrast = (squares / n - mean * mean).max(0.).sqrt();
                tiles.push(([x, y, side, side], mean, contrast));
            }
        }
        let bright = tiles.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0;
        let detail = tiles
            .iter()
            .filter(|t| t.0 != bright)
            .max_by(|a, b| a.2.total_cmp(&b.2))
            .map_or(bright, |t| t.0);
        let sky = tiles
            .iter()
            .filter(|t| t.0 != bright && t.0 != detail && t.1 > 0.005)
            .min_by(|a, b| (a.1 + a.2).total_cmp(&(b.1 + b.2)))
            .map_or(detail, |t| t.0);
        Self {
            regions: [bright, detail, sky],
        }
    }

    /// The upper panel is a fitted overview. The lower row retains 1:1 pixels.
    pub fn sheet(&self, image: &RgbImage) -> Result<RgbImage> {
        let side = self.regions[0][2];
        let width = 3 * side;
        let small = overview(image, side * 2);
        let height = small.height + side + 4;
        let mut data = vec![0.; width * height * 3];
        let mut place = |img: &RgbImage, x: usize, y: usize| {
            for (row, pixels) in img.data.chunks_exact(img.width * 3).enumerate() {
                let offset = ((y + row) * width + x) * 3;
                data[offset..offset + pixels.len()].copy_from_slice(pixels);
            }
        };
        place(&small, (width - small.width) / 2, 0);
        for (i, [x, y, w, h]) in self.regions.iter().copied().enumerate() {
            place(&crop_rgb(image, x, y, w, h)?, i * side, small.height + 4);
        }
        Ok(RgbImage::new(width, height, data))
    }
}

//! Optional diagnostics for the unnormalised, full stack canvas.
//! A single strip is enough even for a large mosaic or 2x drizzle.
use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::error::{Result, StageError};
use crate::fits::{build_header_bytes, BLOCK};
use crate::paths::temp_beside;

// Same layout as three consecutive vec4<f32> in stack.wgsl.
pub(crate) type PixelMaps = [[f32; 4]; 3];
const MAPS: [(&str, &str); 4] = [
    ("coverage.fit", "Accepted frames per channel after clipping"),
    ("rejected_low.fit", "Frames rejected below the lower threshold per channel"),
    ("rejected_high.fit", "Frames rejected above the upper threshold per channel"),
    ("effective.fit", "Effective frame count per channel, sum(w)^2 / sum(w^2)"),
];

pub(crate) struct MapWriter {
    tmp: PathBuf,
    files: Vec<(File, u64)>,
    pixels: usize,
    written: usize,
    plane: Vec<u32>,
    // Minimum pre-clipping frame count over RGB, zero for a missing output channel.
    coverage: Option<Vec<u32>>,
}

pub(crate) fn next_map_dir(stack: &Path) -> Result<PathBuf> {
    let mut dst = stack.with_extension("maps");
    let mut index = 1;
    while dst.try_exists()? {
        index += 1;
        dst = stack.with_extension(format!("maps-{index}"));
    }
    Ok(dst)
}

impl MapWriter {
    fn empty(pixels: usize) -> Self {
        Self {
            tmp: PathBuf::new(), files: Vec::new(), pixels, written: 0,
            plane: Vec::new(), coverage: None,
        }
    }

    pub fn for_stack(
        stack: &Path, width: usize, height: usize, frames: usize, save: bool, crop: bool,
    ) -> Result<Option<Self>> {
        if !save && !crop { return Ok(None); }
        let mut writer = if save {
            Self::new(stack, width, height, frames)?
        } else {
            Self::empty(width * height)
        };
        if crop {
            writer.coverage = Some(Vec::with_capacity(writer.pixels));
        }
        Ok(Some(writer))
    }

    pub fn new(stack: &Path, width: usize, height: usize, frames: usize) -> Result<Self> {
        let tmp = temp_beside(&stack.with_extension("maps"));
        fs::create_dir(&tmp)?;
        let mut writer = Self::empty(width * height);
        writer.tmp = tmp;
        for (name, description) in MAPS {
            let mut file = File::create_new(writer.tmp.join(name))?;
            let header = build_header_bytes(width, height, 3, None, &[description.into()], Some(frames));
            file.write_all(&header)?;
            let len = header.len() as u64 + writer.pixels as u64 * 12;
            file.set_len(len.next_multiple_of(BLOCK as u64))?;
            writer.files.push((file, header.len() as u64));
        }
        Ok(writer)
    }

    pub fn write_strip(&mut self, offset: usize, strip: &[PixelMaps]) -> Result<()> {
        // A failed shared upload can restart at zero with staged uploads.
        if (offset != 0 && offset != self.written) || offset + strip.len() > self.pixels {
            return Err(StageError::new("unexpected diagnostic strip offset"));
        }
        if let Some(depth) = &mut self.coverage {
            depth.truncate(offset);
            depth.extend(strip.iter().map(|pixel| {
                // Rejected trails and hot pixels should not carve holes in the footprint.
                // Drizzle can leave just one colour missing, even inside a panel.
                pixel.iter().map(|&[kept, low, high, _]| {
                    if kept > 0.0 { (kept + low + high) as u32 } else { 0 }
                }).min().unwrap_or(0)
            }));
        }
        for (i, (file, start)) in self.files.iter_mut().enumerate() {
            for c in 0..3 {
                self.plane.clear();
                self.plane.extend(strip.iter().map(|p| p[c][i].to_bits().to_be()));
                file.seek(SeekFrom::Start(*start + (c as u64 * self.pixels as u64 + offset as u64) * 4))?;
                file.write_all(bytemuck::cast_slice(&self.plane))?;
            }
        }
        self.written = offset + strip.len();
        Ok(())
    }

    pub fn take_depth(&mut self, width: usize, height: usize) -> Result<Vec<u32>> {
        let depth = self.coverage.take().ok_or_else(|| StageError::new("missing coverage data"))?;
        if depth.len() != width * height {
            return Err(StageError::new("incomplete coverage data"));
        }
        Ok(depth)
    }

    pub fn crop(&mut self, width: usize, height: usize, percent: u8) -> Result<CoverageCrop> {
        let depth = self.take_depth(width, height)?;
        let peak = depth.iter().copied().max().unwrap_or(0);
        if peak == 0 {
            return Err(StageError::new("no pixel has accepted samples in all three channels"));
        }
        let floor = (u64::from(peak) * u64::from(percent)).div_ceil(100) as u32;
        // Sparse drizzle peaks can be isolated pixels or a single line.
        let (y, x, h, w) = crate::mosaic::largest_rectangle_by(width, height, 2, |i| depth[i] >= floor);
        if w == 0 {
            return Err(StageError::new(format!(
                "no 2x2 RGB area meets {percent}% coverage ({floor} of {peak} samples). Lower --crop-coverage or use 0 to disable it"
            )));
        }
        Ok(CoverageCrop { x, y, w, h, peak, floor, percent })
    }

    pub fn full_path(&self) -> PathBuf {
        self.tmp.join("full.fit")
    }

    /// Publish one complete snapshot. Preserve earlier runs and any unrelated files.
    pub fn finish(mut self, stack: &Path) -> Result<PathBuf> {
        if self.written != self.pixels {
            return Err(StageError::new("incomplete diagnostic maps"));
        }
        for (file, _) in self.files.drain(..) {
            file.sync_all()?;
        }
        let full = self.full_path();
        let digest = crate::models::sha256_file(if full.try_exists()? { &full } else { stack })?;
        fs::write(self.tmp.join("stack.sha256"), format!("{digest}\n"))?;
        let dst = next_map_dir(stack)?;
        fs::rename(&self.tmp, &dst)?;
        self.tmp.clear();
        Ok(dst)
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct CoverageCrop {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub peak: u32,
    pub floor: u32,
    pub percent: u8,
}

impl CoverageCrop {
    /// Copy rows towards the front of the original allocation. No interpolation.
    pub fn apply(&self, planes: [&mut Vec<f32>; 3], width: usize, header: &mut crate::fits::FitsHeader) {
        for plane in planes {
            for row in 0..self.h {
                let src = (row + self.y) * width + self.x;
                plane.copy_within(src..src + self.w, row * self.w);
            }
            plane.truncate(self.w * self.h);
        }
        crate::mosaic::shift_wcs(header, self.x, self.y);
        header.add_history(format!("darkroom: coverage {}% floor {}/{} x={} y={}",
            self.percent, self.floor, self.peak, self.x, self.y));
    }
}

impl Drop for MapWriter {
    fn drop(&mut self) {
        if !self.tmp.as_os_str().is_empty() {
            self.files.clear();
            let _ = fs::remove_dir_all(&self.tmp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_counts_rejected_samples_but_never_invents_a_missing_colour() {
        let mut writer = MapWriter::empty(15);
        writer.coverage = Some(Vec::new());
        let mut row = [[[21., 0., 0., 21.]; 3]; 5];
        // Green receives 40 samples, red and blue 21. At 95% we require 20.
        row[1][1][0] = 40.;
        row[2][0] = [1., 7., 12., 1.];
        row[3][2][0] = 20.;
        row[0][0] = [0., 1., 20., 0.];
        row[4][2][0] = 19.;
        // A retry after a partial shared upload must discard the previous peak.
        writer.write_strip(0, &[[[500.; 4]; 3]; 5]).unwrap();
        for y in 0..3 { writer.write_strip(y * 5, &row).unwrap(); }
        let crop = writer.crop(5, 3, 95).unwrap();
        assert_eq!(crop, CoverageCrop { x: 1, y: 0, w: 3, h: 3, peak: 21, floor: 20, percent: 95 });

        let mut invalid = MapWriter::empty(1);
        invalid.coverage = Some(Vec::new());
        invalid.write_strip(0, &[row[0]]).unwrap();
        assert!(invalid.crop(1, 1, 95).is_err());
    }

    #[test]
    fn isolated_drizzle_peak_cannot_replace_a_stack_with_a_line() {
        let mut writer = MapWriter::empty(12);
        let depths = vec![8, 8, 8, 8, 8, 8, 6, 6, 0, 0, 0, 0];
        writer.coverage = Some(depths.clone());
        assert!(writer.crop(6, 2, 95).unwrap_err().to_string().contains("Lower --crop-coverage"));
        writer.coverage = Some(depths);
        let crop = writer.crop(6, 2, 75).unwrap();
        assert_eq!((crop.x, crop.y, crop.w, crop.h), (0, 0, 2, 2));
    }

    #[test]
    fn crop_retains_black_samples_and_shifts_the_reference_pixel() {
        let mut header = crate::fits::FitsHeader::default();
        header.set_f64("CRPIX1", 4.25);
        header.set_f64("CRPIX2", 2.5);
        let mut r: Vec<f32> = (0..20).map(|v| v as f32).collect();
        r[7] = 0.;
        let mut g = r.clone();
        let mut b = r.clone();
        let crop = CoverageCrop { x: 2, y: 1, w: 3, h: 3, peak: 10, floor: 9, percent: 90 };
        crop.apply([&mut r, &mut g, &mut b], 5, &mut header);
        for plane in [r, g, b] {
            assert_eq!(plane, [0., 8., 9., 12., 13., 14., 17., 18., 19.]);
        }
        assert_eq!(header.get_f64("CRPIX1"), Some(2.25));
        assert_eq!(header.get_f64("CRPIX2"), Some(1.5));
    }

    #[test]
    fn incomplete_sets_are_discarded_and_retries_replace_every_plane() {
        let root = temp_beside(&std::env::temp_dir().join("map-test"));
        fs::create_dir(&root).unwrap();
        let stack = root.join("stack.fit");
        fs::write(&stack, b"test").unwrap();
        let mut partial = MapWriter::new(&stack, 1, 2, 8).unwrap();
        partial.write_strip(0, &[[[1.; 4]; 3]]).unwrap();
        let tmp = partial.tmp.clone();
        assert!(partial.finish(&stack).is_err());
        assert!(!tmp.exists() && !root.join("stack.maps").exists());

        // Never replace a user's file or a previous snapshot.
        fs::create_dir(root.join("stack.maps")).unwrap();
        let original = root.join("stack.maps/coverage.fit");
        fs::write(&original, b"original").unwrap();
        let mut retry = MapWriter::new(&stack, 1, 2, 8).unwrap();
        retry.write_strip(0, &[[[99.; 4]; 3]]).unwrap();
        retry.write_strip(0, &[[[1.; 4], [2.; 4], [3.; 4]]]).unwrap();
        retry.write_strip(1, &[[[4.; 4], [5.; 4], [6.; 4]]]).unwrap();
        let dir = retry.finish(&stack).unwrap();
        assert_eq!(dir, root.join("stack.maps-2"));
        assert_eq!(fs::read(original).unwrap(), b"original");
        for (name, _) in MAPS {
            let file = dir.join(name);
            assert_eq!(fs::metadata(&file).unwrap().len() % BLOCK as u64, 0);
            let img = crate::fits::read_fits(&file).unwrap();
            assert_eq!(img.data, [1., 4., 2., 5., 3., 6.]);
        }
        fs::remove_dir_all(root).unwrap();
    }
}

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
}

impl MapWriter {
    pub fn new(stack: &Path, width: usize, height: usize, frames: usize) -> Result<Self> {
        let tmp = temp_beside(&stack.with_extension("maps"));
        fs::create_dir(&tmp)?;
        let mut writer = Self {
            tmp, files: Vec::new(), pixels: width * height, written: 0, plane: Vec::new(),
        };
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

    /// Publish one complete snapshot. Preserve earlier runs and any unrelated files.
    pub fn finish(mut self, stack: &Path) -> Result<PathBuf> {
        if self.written != self.pixels {
            return Err(StageError::new("incomplete diagnostic maps"));
        }
        for (file, _) in self.files.drain(..) {
            file.sync_all()?;
        }
        let digest = crate::models::sha256_file(stack)?;
        fs::write(self.tmp.join("stack.sha256"), format!("{digest}\n"))?;
        let mut dst = stack.with_extension("maps");
        let mut index = 1;
        while dst.try_exists()? {
            index += 1;
            dst = stack.with_extension(format!("maps-{index}"));
        }
        fs::rename(&self.tmp, &dst)?;
        self.tmp.clear();
        Ok(dst)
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

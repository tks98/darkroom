//! Calibrated f16 CFA frames, held in RAM when they fit the budget, otherwise in a scratch
//! file next to the output that is read back a row window at a time.
//!
//! Stacking walks the output in strips, and with many frames a strip is only a few rows tall,
//! while each frame's source window for it is tens of rows. Read straight from disk, that read
//! the whole file several times over in small pieces, which was slow on Windows and hopeless on
//! a hard disk. So the disk backing keeps, per frame, a block of rows read ahead in one piece
//! (about [`FrameStore::set_read_budget`] bytes across all kept frames), and serves the strips
//! from it: the file is then read about once, in large sequential pieces.
//!
//! The stacker only ever needs, for one output strip, the few hundred source rows each frame
//! maps onto it, so nothing has to hold every frame at once: not RAM, and not the GPU (which on
//! Apple silicon shares RAM; uploading 20 GB of frames there made allocations fail without an
//! error and produced a blank stack).

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::error::{Result, StageError};

enum Backing {
    Ram(Vec<Option<Vec<u16>>>),
    Disk { file: File, path: PathBuf, windows: Vec<Mutex<Window>> },
}

/// Rows `[y0, y0 + rows)` of one frame, read from the scratch file in one piece.
#[derive(Default)]
struct Window {
    y0: usize,
    rows: usize,
    data: Vec<u16>,
}

/// Bytes of read-ahead rows held across all kept frames unless set otherwise.
const DEFAULT_READ_BUDGET: u64 = 2_000_000_000;

pub struct FrameStore {
    backing: Backing,
    pub width: usize,
    pub height: usize,
    /// Store slot of each frame in use, in stacking order (set by [`FrameStore::keep`]).
    order: Vec<usize>,
    /// Bytes of read-ahead rows across all kept frames (disk backing only).
    read_budget: u64,
}

impl FrameStore {
    /// `n` frame slots of `width x height` f16 pixels. `dir` holds the scratch file when
    /// `in_ram` is false.
    pub fn new(n: usize, width: usize, height: usize, in_ram: bool, dir: &Path) -> Result<Self> {
        let backing = if in_ram {
            Backing::Ram((0..n).map(|_| None).collect())
        } else {
            let path = dir.join(format!(".darkroom-stack-cache-{}.f16", std::process::id()));
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|e| StageError::new(format!("cannot create stack cache {}: {e}", path.display())))?;
            let bytes = (n as u64) * (width as u64) * (height as u64) * 2;
            file.set_len(bytes).map_err(|e| {
                let _ = std::fs::remove_file(&path);
                StageError::new(format!(
                    "cannot size the stack cache {} to {:.1} GB (disk full?): {e}",
                    path.display(),
                    bytes as f64 / 1e9
                ))
            })?;
            Backing::Disk { file, path, windows: (0..n).map(|_| Mutex::new(Window::default())).collect() }
        };
        Ok(Self { backing, width, height, order: (0..n).collect(), read_budget: DEFAULT_READ_BUDGET })
    }

    /// Bytes of rows the disk backing may hold read ahead, across all kept frames.
    pub fn set_read_budget(&mut self, bytes: u64) {
        self.read_budget = bytes;
    }

    /// Rows read ahead per frame: the budget shared by the kept frames, at least `need`.
    fn read_ahead_rows(&self, need: usize) -> usize {
        let per_row = (self.order.len().max(1) as u64) * (self.width as u64) * 2;
        let rows = (self.read_budget / per_row.max(1)) as usize;
        rows.max(need).min(self.height)
    }

    pub fn in_ram(&self) -> bool {
        matches!(self.backing, Backing::Ram(_))
    }

    fn frame_px(&self) -> usize {
        self.width * self.height
    }

    /// Store slot `slot` (called once per frame, from any thread for the disk backing).
    pub fn put(&mut self, slot: usize, data: Vec<u16>) -> Result<()> {
        if data.len() != self.frame_px() {
            return Err(StageError::new("stack cache: frame of the wrong size"));
        }
        match &mut self.backing {
            Backing::Ram(v) => {
                v[slot] = Some(data);
                Ok(())
            }
            Backing::Disk { file, .. } => write_at(file, bytemuck::cast_slice(&data), slot_offset(slot, data.len())),
        }
    }

    /// Write slot `slot` through a shared reference (disk backing only; used from rayon).
    pub fn put_shared(&self, slot: usize, data: &[u16]) -> Result<()> {
        match &self.backing {
            Backing::Disk { file, .. } => write_at(file, bytemuck::cast_slice(data), slot_offset(slot, data.len())),
            Backing::Ram(_) => Err(StageError::new("stack cache: put_shared on the RAM backing")),
        }
    }

    /// Keep only these slots, in this order; frames are then addressed 0..len().
    pub fn keep(&mut self, slots: &[usize]) {
        if let Backing::Disk { windows, .. } = &mut self.backing {
            for w in windows.iter_mut() {
                *w.get_mut().unwrap_or_else(|e| e.into_inner()) = Window::default();
            }
        }
        if let Backing::Ram(v) = &mut self.backing {
            let mut keep = vec![false; v.len()];
            for &s in slots {
                keep[s] = true;
            }
            for (i, f) in v.iter_mut().enumerate() {
                if !keep[i] {
                    *f = None; // free RAM held by frames that were not kept
                }
            }
        }
        self.order = slots.to_vec();
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Rows `[y0 .. y0 + rows)` of frame `i` (an index into the kept frames).
    pub fn read_rows(&self, i: usize, y0: usize, rows: usize) -> Result<Vec<u16>> {
        let slot = self.order[i];
        let (a, b) = (y0 * self.width, (y0 + rows) * self.width);
        if b > self.frame_px() {
            return Err(StageError::new("stack cache: rows outside the frame"));
        }
        match &self.backing {
            Backing::Ram(v) => v[slot]
                .as_ref()
                .map(|f| f[a..b].to_vec())
                .ok_or_else(|| StageError::new("stack cache: frame was dropped")),
            Backing::Disk { file, windows, .. } => {
                let mut win = windows[slot].lock().unwrap_or_else(|e| e.into_inner());
                if y0 < win.y0 || y0 + rows > win.y0 + win.rows {
                    // Refill: read ahead in the direction the strips move. Strips go down the
                    // output; a frame turned upside down walks its rows upwards instead.
                    let n = self.read_ahead_rows(rows);
                    let start = if win.rows > 0 && y0 < win.y0 { (y0 + rows).saturating_sub(n) } else { y0.min(self.height - n) };
                    win.data.resize(n * self.width, 0);
                    read_at(
                        file,
                        bytemuck::cast_slice_mut(&mut win.data),
                        slot_offset(slot, self.frame_px()) + (start * self.width) as u64 * 2,
                    )?;
                    win.y0 = start;
                    win.rows = n;
                }
                let off = (y0 - win.y0) * self.width;
                Ok(win.data[off..off + rows * self.width].to_vec())
            }
        }
    }
}

impl Drop for FrameStore {
    fn drop(&mut self) {
        if let Backing::Disk { path, .. } = &self.backing {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn slot_offset(slot: usize, frame_px: usize) -> u64 {
    (slot as u64) * (frame_px as u64) * 2
}

#[cfg(unix)]
fn write_at(file: &File, buf: &[u8], off: u64) -> Result<()> {
    use std::os::unix::fs::FileExt;
    file.write_all_at(buf, off).map_err(|e| StageError::new(format!("stack cache write failed: {e}")))
}

#[cfg(unix)]
fn read_at(file: &File, buf: &mut [u8], off: u64) -> Result<()> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(buf, off).map_err(|e| StageError::new(format!("stack cache read failed: {e}")))
}

#[cfg(windows)]
fn write_at(file: &File, mut buf: &[u8], mut off: u64) -> Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = file.seek_write(buf, off).map_err(|e| StageError::new(format!("stack cache write failed: {e}")))?;
        if n == 0 {
            return Err(StageError::new("stack cache write failed: wrote 0 bytes"));
        }
        buf = &buf[n..];
        off += n as u64;
    }
    Ok(())
}

#[cfg(windows)]
fn read_at(file: &File, mut buf: &mut [u8], mut off: u64) -> Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = file.seek_read(buf, off).map_err(|e| StageError::new(format!("stack cache read failed: {e}")))?;
        if n == 0 {
            return Err(StageError::new("stack cache read failed: unexpected end of file"));
        }
        buf = &mut buf[n..];
        off += n as u64;
    }
    Ok(())
}

//! One disposable contact sheet for the desktop's summary → review transition.
//! The session still discovers the files, matches the dark and checks the
//! caller's digest before looking here. Never cache paths or processing inputs.
use super::*;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, BufWriter, Read, Write};

const MAX_BYTES: usize = 48 << 20;
const MAX_FRAMES: usize = 4096;

#[derive(Serialize, Deserialize)]
pub(super) struct Card {
    caption: String,
    jpeg: String,
    warning: bool,
}

pub(super) fn cards(report: &inspect::InspectSummary, previews: Vec<String>) -> Vec<Card> {
    report
        .frames
        .iter()
        .zip(previews)
        .map(|(f, jpeg)| {
            let note = if f.flags.is_empty() {
                "No warnings".to_owned()
            } else {
                f.flags.join(", ")
            };
            let caption = format!(
                "{}\n{} stars · FWHM {:.2} px · Roundness {:.2}\nBackground {:.4} · {}",
                f.date_obs.as_deref().unwrap_or("Time unavailable"),
                f.stars,
                f.fwhm,
                f.roundness,
                f.bkg,
                note
            );
            Card {
                caption,
                jpeg,
                warning: !f.flags.is_empty(),
            }
        })
        .collect()
}

pub(super) struct Sheet {
    path: PathBuf,
    key: [u8; 32],
    count: usize,
}

impl Sheet {
    pub(super) fn new(
        subs: &Path,
        library: Option<&Path>,
        files: &[PathBuf],
        group: &str,
        master: &serde_json::Value,
    ) -> Option<Self> {
        if files.len() > MAX_FRAMES {
            return None;
        }
        let cache = paths::cache_dir();
        if !cache.is_absolute() {
            return None;
        }
        let cache = paths::resolve_path(&cache);
        if cache.starts_with(subs) || library.is_some_and(|dir| cache.starts_with(dir)) {
            return None;
        }
        let path = cache.join("frame-review.bin");
        // The ordered group includes excluded lights. Exclusions can change
        // the matched master, but never which rows appear in the contact sheet.
        let mut hash = Sha256::new();
        hash.update(b"darkroom-review-v1");
        hash.update(group);
        hash.update(master.to_string());
        for file in files {
            stamp(&mut hash, file)?;
        }
        Some(Self {
            path,
            key: hash.finalize().into(),
            count: files.len(),
        })
    }

    pub(super) fn load(&self) -> Option<Vec<Card>> {
        let meta = self.path.symlink_metadata().ok()?;
        if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
            return None;
        }
        let file = fs::File::open(&self.path).ok()?;
        let mut file = BufReader::new(file.take(MAX_BYTES as u64 + 1));
        let mut key = [0; 32];
        file.read_exact(&mut key).ok()?;
        if key != self.key {
            return None;
        }
        let mut hash = Sha256::new();
        let mut line = Vec::new();
        let mut cards = Vec::with_capacity(self.count);
        for _ in 0..self.count {
            line.clear();
            file.read_until(b'\n', &mut line).ok()?;
            hash.update(&line);
            cards.push(serde_json::from_slice(&line).ok()?);
        }
        let mut checksum = [0; 32];
        file.read_exact(&mut checksum).ok()?;
        (file.fill_buf().ok()?.is_empty() && hash.finalize()[..] == checksum).then_some(cards)
    }

    pub(super) fn store(&self, cards: &[Card]) -> std::io::Result<()> {
        if cards.len() != self.count
            || cards.iter().map(|c| c.jpeg.len()).sum::<usize>() > MAX_BYTES
        {
            return Ok(());
        }
        fs::create_dir_all(self.path.parent().unwrap())?;
        let tmp = paths::temp_beside(&self.path);
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = BufWriter::new(options.open(&tmp)?);
        let result = (|| {
            file.write_all(&self.key)?;
            // Stream one row at a time so a large session never needs a
            // second, contiguous JSON copy just to populate the cache.
            let mut line = Vec::new();
            let mut hash = Sha256::new();
            let mut size = 64;
            for card in cards {
                line.clear();
                serde_json::to_writer(&mut line, card)?;
                line.push(b'\n');
                size += line.len();
                if size > MAX_BYTES {
                    return Err(std::io::Error::other("Review cache budget exceeded"));
                }
                hash.update(&line);
                file.write_all(&line)?;
            }
            file.write_all(&hash.finalize())?;
            file.flush()?;
            drop(file);
            fs::rename(&tmp, &self.path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
}

#[cfg(unix)]
fn stamp(hash: &mut Sha256, file: &Path) -> Option<()> {
    use std::os::unix::fs::MetadataExt;
    let m = file.metadata().ok()?;
    hash.update(m.dev().to_le_bytes());
    hash.update(m.ino().to_le_bytes());
    hash.update(m.ctime().to_le_bytes());
    hash.update(m.ctime_nsec().to_le_bytes());
    Some(())
}

// Creation and last-write times alone can survive a same-size replacement.
#[cfg(windows)]
fn stamp(hash: &mut Sha256, file: &Path) -> Option<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileBasicInfo, GetFileInformationByHandleEx, FILE_BASIC_INFO,
    };
    let f = fs::File::open(file).ok()?;
    let mut info = FILE_BASIC_INFO::default();
    // SAFETY: f owns a live handle and the writable buffer has the size
    // and layout required for FileBasicInfo.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            f.as_raw_handle(),
            FileBasicInfo,
            std::ptr::addr_of_mut!(info).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    };
    if ok == 0 || info.ChangeTime == 0 {
        return None;
    }
    hash.update(info.ChangeTime.to_le_bytes());
    Some(())
}

#[cfg(not(any(unix, windows)))]
fn stamp(_: &mut Sha256, _: &Path) -> Option<()> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_intact_matching_sheet_can_be_reused() {
        let path = std::env::temp_dir().join(format!("sheet-{:016x}", rand::random::<u64>()));
        let sheet = Sheet {
            path: path.clone(),
            key: [1; 32],
            count: 1,
        };
        let card = Card {
            caption: "Line one\nLine two".into(),
            jpeg: "abc".into(),
            warning: true,
        };
        sheet.store(&[card]).unwrap();
        assert_eq!(sheet.load().unwrap()[0].caption, "Line one\nLine two");
        let wrong = Sheet {
            path: path.clone(),
            key: [2; 32],
            count: 1,
        };
        assert!(wrong.load().is_none());
        let mut bytes = fs::read(&path).unwrap();
        bytes[0] ^= 1;
        fs::write(&path, &bytes).unwrap();
        assert!(sheet.load().is_none());
        bytes[0] ^= 1;
        bytes.pop();
        fs::write(&path, bytes).unwrap();
        assert!(sheet.load().is_none());
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_BYTES as u64 + 1)
            .unwrap();
        assert!(sheet.load().is_none());
        fs::remove_file(path).unwrap();
    }
}

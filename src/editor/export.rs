//! Project exports share the editor's filename and no-replace publication rules.
//! JPEG is the sharing path. A project TIFF is an exact, private editing copy.
use super::{publish, Result};
use crate::finals;
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::{Path, PathBuf};

// The staging folder is beside the destination, so publication is a move
// on one volume. Prefer a no-replace move for removable media such as exFAT,
// which cannot create hard links. Never fall back to an overwriting rename.
pub(super) fn install_new(tmp: &Path, dest: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let from = CString::new(tmp.as_os_str().as_bytes())?;
        let to = CString::new(dest.as_os_str().as_bytes())?;
        // SAFETY: Both paths remain live and NUL-terminated through the call.
        let status = unsafe {
            #[cfg(target_os = "linux")]
            {
                libc::renameat2(
                    libc::AT_FDCWD,
                    from.as_ptr(),
                    libc::AT_FDCWD,
                    to.as_ptr(),
                    libc::RENAME_NOREPLACE,
                )
            }
            #[cfg(target_os = "macos")]
            {
                libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL)
            }
        };
        if status == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if !error.raw_os_error().is_some_and(|code| {
            [libc::ENOSYS, libc::EINVAL, libc::EOPNOTSUPP, libc::ENOTSUP].contains(&code)
        }) {
            return Err(error);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::{
            Foundation::{ERROR_CALL_NOT_IMPLEMENTED, ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED},
            Storage::FileSystem::MoveFileW,
        };
        let wide = |path: &Path| -> io::Result<Vec<u16>> {
            let mut value: Vec<_> = path.as_os_str().encode_wide().collect();
            if value.contains(&0) {
                return Err(io::Error::from(io::ErrorKind::InvalidInput));
            }
            value.push(0);
            Ok(value)
        };
        let from = wide(tmp)?;
        let to = wide(dest)?;
        // SAFETY: Both buffers remain live and NUL-terminated through the call.
        if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } != 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if !matches!(
            error.raw_os_error().map(|code| code as u32),
            Some(ERROR_CALL_NOT_IMPLEMENTED | ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED)
        ) {
            return Err(error);
        }
    }
    fs::hard_link(tmp, dest)
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Format {
    #[serde(alias = "jpg")]
    Jpeg,
    #[serde(alias = "tif")]
    Tiff,
}

impl Format {
    pub(super) fn destination(self, mut path: PathBuf) -> Result<PathBuf> {
        let (short, long) = match self {
            Self::Jpeg => ("jpg", "jpeg"),
            Self::Tiff => ("tif", "tiff"),
        };
        if path.file_name().is_none() || path.is_dir() {
            return Err("Choose a new filename.".into());
        }
        if let Some(ext) = path.extension().filter(|ext| !ext.is_empty()) {
            if !ext.eq_ignore_ascii_case(short) && !ext.eq_ignore_ascii_case(long) {
                return Err(
                    format!("Choose a .{short} or .{long} filename for this export.").into(),
                );
            }
        } else {
            path.set_extension(short);
        }
        Ok(path)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinalExport {
    work: PathBuf,
    destination: PathBuf,
    format: Format,
}

pub fn export_final(q: FinalExport) -> Result<Value> {
    export_checked(q, finals::validate)
}

pub(super) fn export_checked(
    q: FinalExport,
    validate: impl FnOnce(&Path) -> crate::error::Result<()>,
) -> Result<Value> {
    let dest = q.format.destination(q.destination)?;
    let source = q.work.join(match q.format {
        Format::Jpeg => "final.jpg",
        Format::Tiff => "final.tif",
    });
    // Pin the selected file across verification and copying. Windows can
    // deny writes and renames. On Unix, also check for replacement by rename.
    let metadata = fs::symlink_metadata(&source)?;
    if !metadata.is_file() {
        return Err("Choose a finished photograph in the original project.".into());
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
    }
    let mut input = options.open(&source)?;
    #[cfg(unix)]
    let before = signature(metadata);
    validate(&q.work)?;
    publish(&dest, |tmp| {
        let mut output = File::create_new(tmp)?;
        match q.format {
            Format::Jpeg => {
                let mut jpeg = Vec::new();
                input.read_to_end(&mut jpeg)?;
                share_jpeg(&jpeg, &mut output)?;
            }
            Format::Tiff => {
                let mut decoder = tiff::decoder::Decoder::new(BufReader::new(&input))?;
                if decoder.colortype()? != tiff::ColorType::RGB(16) {
                    return Err("Choose a project with a 16-bit RGB TIFF.".into());
                }
                input.rewind()?;
                io::copy(&mut input, &mut output)?;
            }
        }
        output.sync_all()?;
        #[cfg(unix)]
        if signature(fs::symlink_metadata(&source)?) != before
            || signature(input.metadata()?) != before
        {
            return Err("The photograph changed. Reopen the project before exporting.".into());
        }
        Ok(())
    })?;
    Ok(json!({"saved":dest}))
}

#[cfg(unix)]
fn signature(m: fs::Metadata) -> (u64, u64, u64, i64, i64) {
    use std::os::unix::fs::MetadataExt;
    (m.dev(), m.ino(), m.len(), m.ctime(), m.ctime_nsec())
}

// Copy compressed scans losslessly, excluding APP and comment segments,
// including those between progressive scans. Keep only the fixed JFIF header
// without a thumbnail and the Adobe colour transform needed for decoding.
fn share_jpeg(bytes: &[u8], out: &mut impl Write) -> Result<()> {
    const INVALID: &str = "Cannot verify the JPEG for sharing.";
    if !bytes.starts_with(&[0xff, 0xd8]) {
        return Err(INVALID.into());
    }
    let mut keep = 0;
    let mut pos = 2;
    let mut scan = false;
    let mut saw_scan = false;
    loop {
        if scan {
            pos += bytes[pos..]
                .iter()
                .position(|&b| b == 0xff)
                .ok_or(INVALID)?;
        }
        let marker = pos;
        if bytes.get(pos) != Some(&0xff) {
            return Err(INVALID.into());
        }
        while bytes.get(pos) == Some(&0xff) {
            pos += 1;
        }
        let code = *bytes.get(pos).ok_or(INVALID)?;
        pos += 1;
        match code {
            0x00 | 0xd0..=0xd7 if scan => continue, // byte stuffing and restart markers
            0xd9 if saw_scan => {
                out.write_all(&bytes[keep..pos])?;
                return Ok(()); // never copy a trailer
            }
            0xc0..=0xcf | 0xda..=0xdf | 0xe0..=0xef | 0xfe => (),
            _ => return Err(INVALID.into()),
        }
        let size = bytes.get(pos..pos + 2).ok_or(INVALID)?;
        let end = pos + usize::from(u16::from_be_bytes([size[0], size[1]]));
        let data = bytes.get(pos + 2..end).ok_or(INVALID)?;
        let jfif = code == 0xe0
            && data.len() == 14
            && data.starts_with(b"JFIF\0")
            && data.ends_with(&[0, 0]);
        let adobe = code == 0xee && data.len() == 12 && data.starts_with(b"Adobe");
        if matches!(code, 0xe0..=0xef | 0xfe) && !jfif && !adobe {
            out.write_all(&bytes[keep..marker])?;
            keep = end;
        }
        scan = code == 0xda;
        saw_scan |= scan;
        pos = end;
    }
}

#[test]
fn progressive_scans_strip_interleaved_metadata_and_trailers() {
    let mut jpeg = vec![];
    let mut encoder = jpeg_encoder::Encoder::new(&mut jpeg, 90);
    encoder.set_progressive(true);
    encoder.set_restart_interval(2);
    let pixels: Vec<_> = (0..96 * 80 * 3).map(|i| (i % 239) as u8).collect();
    encoder
        .encode(&pixels, 96, 80, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    let second = jpeg
        .windows(2)
        .enumerate()
        .filter(|(_, w)| *w == [0xff, 0xda])
        .nth(1)
        .unwrap()
        .0;
    let mut tagged = jpeg.clone();
    tagged.splice(second..second, *b"\xff\xe1\x00\x0aExif\0\0\xff\xd9");
    tagged.extend(b"trailing data");
    let mut result = vec![];
    share_jpeg(&tagged, &mut result).unwrap();
    assert_eq!(result, jpeg);
    for truncated in [
        &jpeg[..jpeg.len() - 1],
        b"\xff\xd8\xff\xe1\0\x01",
        b"\xff\xd8\xff\xe2\xff\xff",
    ] {
        assert!(share_jpeg(truncated, &mut vec![]).is_err());
    }
}

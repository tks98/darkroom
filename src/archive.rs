//! Safe zip extraction for `darkroom get-starnet`: refuses path traversal, absolute paths,
//! drive letters, symlinks escaping the target root, duplicate entries, and archives > 4 GiB.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use zip::ZipArchive;

use crate::error::{Result, StageError};

pub const MAX_EXTRACT_BYTES: u64 = 4u64 << 30; // 4 GiB
const MACOS_JUNK: &str = "__MACOSX/";

pub fn split_parts(name: &str) -> Vec<&str> {
    name.split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != ".")
        .collect()
}

pub fn safe_name(name: &str) -> bool {
    if name.is_empty()
        || name.contains('\0')
        || name.starts_with('/')
        || name.starts_with('\\')
    {
        return false;
    }
    let parts = split_parts(name);
    !parts.is_empty() && !parts.contains(&"..") && !parts[0].contains(':')
}

pub fn is_symlink_mode(unix_mode: Option<u32>) -> bool {
    match unix_mode {
        Some(m) => (m & 0o170000) == 0o120000,
        None => false,
    }
}

fn real_dir(root: &Path, rel: &[&str], create: bool, what: &str, zname: &str) -> Result<PathBuf> {
    let mut cur = root.to_path_buf();
    for &part in rel {
        cur.push(part);
        match fs::symlink_metadata(&cur) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !create {
                    return Err(StageError::new(format!(
                        "{zname}: {what}: folder {part:?} is missing"
                    )));
                }
                fs::create_dir(&cur)?;
            }
            Err(e) => return Err(StageError::new(format!("{zname}: {what}: {e}"))),
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(StageError::new(format!(
                        "{zname} writes {what} through a symlink ({part:?}); refused"
                    )));
                }
                if !meta.is_dir() {
                    return Err(StageError::new(format!(
                        "{zname}: {what}: {part:?} is not a folder"
                    )));
                }
            }
        }
    }
    let real = fs::canonicalize(&cur)?;
    if !real.starts_with(root) {
        return Err(StageError::new(format!(
            "{zname}: {what} would be written outside the target folder; refused"
        )));
    }
    Ok(cur)
}

pub fn extract(zip_path: &Path, into: &Path) -> Result<()> {
    let zname = zip_path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let f = File::open(zip_path)
        .map_err(|e| StageError::new(format!("{zname} is not readable: {e}")))?;
    let mut z = ZipArchive::new(f)
        .map_err(|e| StageError::new(format!("{zname} is not a readable zip: {e}")))?;

    for i in 0..z.len() {
        let entry = z
            .by_index(i)
            .map_err(|e| StageError::new(format!("{zname}: corrupt zip entry: {e}")))?;
        if entry.name().starts_with(MACOS_JUNK) {
            continue;
        }
        if !safe_name(entry.name()) {
            return Err(StageError::new(format!(
                "{zname} contains an unsafe path: {:?}",
                entry.name()
            )));
        }
    }

    fs::create_dir_all(into)?;
    let root = fs::canonicalize(into)?;
    let mut symlinks: Vec<(String, Vec<String>, String)> = Vec::new();
    let mut total_written = 0u64;
    let mut buf = vec![0u8; 1 << 20];

    // Pass 1: directories and regular files
    for i in 0..z.len() {
        let mut entry = z
            .by_index(i)
            .map_err(|e| StageError::new(format!("{zname}: corrupt zip entry: {e}")))?;
        let name = entry.name().to_string();
        if name.starts_with(MACOS_JUNK) {
            continue;
        }
        let parts_owned: Vec<String> = split_parts(&name).into_iter().map(|s| s.to_string()).collect();
        let parts: Vec<&str> = parts_owned.iter().map(|s| s.as_str()).collect();
        let mode = entry.unix_mode();

        if is_symlink_mode(mode) {
            let mut raw = Vec::new();
            entry
                .by_ref()
                .take(4097)
                .read_to_end(&mut raw)
                .map_err(|e| StageError::new(format!("{zname}: corrupt symlink {name}: {e}")))?;
            if raw.len() > 4096 {
                return Err(StageError::new(format!(
                    "{zname} has an oversized symlink target: {name}"
                )));
            }
            let target = String::from_utf8(raw).map_err(|_| {
                StageError::new(format!("{zname} has a non-UTF-8 symlink target: {name}"))
            })?;
            symlinks.push((name, parts_owned, target));
            continue;
        }

        if entry.is_dir() || name.ends_with('\\') {
            real_dir(&root, &parts, true, &name, &zname)?;
            continue;
        }

        let parent = real_dir(&root, &parts[..parts.len() - 1], true, &name, &zname)?;
        let target = parent.join(parts[parts.len() - 1]);
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.custom_flags(libc_o_nofollow());
        }
        let mut dst = opts.open(&target).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                StageError::new(format!("{zname} has {name:?} twice; refused"))
            } else {
                StageError::new(format!("could not write {name} from {zname}: {e}"))
            }
        })?;

        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| StageError::new(format!("{zname} is corrupt while unpacking {name}: {e}")))?;
            if n == 0 {
                break;
            }
            total_written += n as u64;
            if total_written > MAX_EXTRACT_BYTES {
                return Err(StageError::new(format!(
                    "{zname} exceeds the {MAX_EXTRACT_BYTES}-byte extraction limit; refused"
                )));
            }
            dst.write_all(&buf[..n])?;
        }
        dst.flush()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perm = if mode.map(|m| (m & 0o111) != 0).unwrap_or(false) {
                0o755
            } else {
                0o644
            };
            let _ = dst.set_permissions(fs::Permissions::from_mode(perm));
        }
    }

    // Pass 2: symlinks (only relative targets staying inside root)
    #[cfg(unix)]
    {
        let mut made = Vec::new();
        for (name, parts_owned, link) in symlinks {
            if link.is_empty()
                || link.contains('\0')
                || link.starts_with('/')
                || link.starts_with('\\')
                || (link.len() >= 2 && link.as_bytes()[1] == b':')
            {
                return Err(StageError::new(format!(
                    "{zname} has a symlink with an absolute or invalid target: {name}"
                )));
            }
            let parts: Vec<&str> = parts_owned.iter().map(|s| s.as_str()).collect();
            let parent = real_dir(&root, &parts[..parts.len() - 1], true, &name, &zname)?;
            let target = parent.join(parts[parts.len() - 1]);
            std::os::unix::fs::symlink(&link, &target).map_err(|e| {
                StageError::new(format!("{zname}: cannot create symlink {name}: {e}"))
            })?;
            made.push((name, target));
        }
        for (name, target) in made {
            let real = fs::canonicalize(&target).map_err(|_| {
                StageError::new(format!("{zname} has a broken or escaping symlink: {name}"))
            })?;
            if !real.starts_with(&root) {
                return Err(StageError::new(format!(
                    "{zname} has a symlink pointing outside it: {name}"
                )));
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = symlinks;
    }

    Ok(())
}

#[cfg(unix)]
fn libc_o_nofollow() -> i32 {
    #[cfg(target_os = "macos")]
    { 0x0100 }
    #[cfg(target_os = "linux")]
    { 0x20000 }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    { 0 }
}

pub fn read_member(zip_path: &Path, member_name: &str, limit: usize) -> Result<Vec<u8>> {
    let f = File::open(zip_path)?;
    let mut z = ZipArchive::new(f)
        .map_err(|e| StageError::new(format!("{} is not a readable zip: {e}", zip_path.display())))?;
    let entry = z
        .by_name(member_name)
        .map_err(|_| StageError::new(format!("{member_name} not found in zip")))?;
    if entry.is_dir() || is_symlink_mode(entry.unix_mode()) {
        return Err(StageError::new(format!(
            "{member_name} in the zip is not a regular file"
        )));
    }
    if entry.size() > limit as u64 {
        return Err(StageError::new(format!(
            "{member_name} in the zip is {} bytes; more than the {limit} expected",
            entry.size()
        )));
    }
    let mut data = Vec::new();
    entry.take(limit as u64 + 1).read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(StageError::new(format!(
            "{member_name} in the zip exceeds {limit} bytes"
        )));
    }
    Ok(data)
}

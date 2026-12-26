//! Check the complete write set before building calibration masters or invalidating a stack.
//! In particular, a bias used only to build a flat disappears from the light calibration.
use std::fs;
use std::path::{Path, PathBuf};

use crate::calib;
use crate::error::{Result, StageError};
use crate::paths::resolve_path;
use crate::stack_maps::next_map_dir;

#[cfg(unix)]
fn multiple_links(_path: &Path, meta: &fs::Metadata) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    Ok(meta.nlink() > 1)
}

#[cfg(windows)]
fn multiple_links(path: &Path, _meta: &fs::Metadata) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };

    let file = fs::File::open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file owns the handle throughout the call, and info is writable.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(info.nNumberOfLinks > 1)
}

fn inspect(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(StageError::new(format!(
            "cannot inspect {}: {e}",
            path.display()
        ))),
    }
}

fn check_parent(path: &Path) -> Result<()> {
    if inspect(path)?.is_some_and(|meta| !meta.is_dir() || meta.is_symlink()) {
        return Err(StageError::new(format!(
            "refusing to write stack products through a link or non-directory: {}",
            path.display()
        )));
    }
    Ok(())
}

/// Sources in dark, bias, flats order, before resolving folders into masters.
/// Inputs include lights, the exposure list and any other candidate darks.
pub(crate) fn check<'a>(
    work: &Path,
    stem: &str,
    mosaic_full: bool,
    maps: bool,
    sources: [Option<&Path>; 3],
    inputs: impl IntoIterator<Item = &'a Path>,
) -> Result<()> {
    check_parent(&work.join("logs"))?;
    let stack = work.join(format!("{stem}.fit"));
    let mut outputs = vec![stack.clone(), work.join("logs/stack.log")];
    if stem == "stack" {
        outputs.push(work.join("logs/stack.params.json"));
    }
    if mosaic_full {
        outputs.push(work.join(format!("{stem}_full.fit")));
    }
    if maps {
        // The writer publishes the entire directory at once. Never reserve an
        // existing snapshot, even when it contains one of the supplied files.
        outputs.push(next_map_dir(&stack)?);
    }

    let mut raw = Vec::new();
    for (kind, source) in ["dark", "bias", "flats"].into_iter().zip(sources) {
        let Some(source) = source else { continue };
        if source.is_dir() {
            check_parent(&calib::masters_dir(work))?;
            raw.extend(calib::frame_files(source)?);
            outputs.push(calib::master_path(work, kind));
            outputs.push(calib::master_record_path(work, kind));
        } else if calib::was_folder(Some(work), kind, source) {
            // An offline master is an input even though its original folder is gone.
            raw.push(calib::master_path(work, kind));
            raw.push(calib::master_record_path(work, kind));
        }
    }

    let mut destinations = Vec::new();
    let mut existing = false;
    for output in &outputs {
        // The stage log is opened in place. Never truncate an alias, even
        // when its other name was filtered out during light selection.
        if let Some(meta) = inspect(output)? {
            if !meta.is_file() || multiple_links(output, &meta)? {
                return Err(StageError::new(format!(
                    "refusing to overwrite a linked or non-regular stack output: {}",
                    output.display()
                )));
            }
            existing = true;
        }
        let path = resolve_path(output);
        if destinations.contains(&path) {
            return Err(StageError::new(format!(
                "stack outputs overlap at {}",
                output.display()
            )));
        }
        destinations.push(path);
    }
    let protect = |input: &Path| -> Result<()> {
        // Existing lights cannot alias a missing output. Avoid canonicalizing
        // thousands of them for a new work folder.
        if !existing && input.try_exists()? {
            return Ok(());
        }
        let source = resolve_path(input);
        if let Some(dst) = destinations.iter().find(|dst| source.starts_with(dst)) {
            return Err(StageError::new(format!(
                "refusing to overwrite an input: {} (stack destination {})",
                input.display(),
                dst.display()
            )));
        }
        Ok(())
    };
    sources.into_iter().flatten().try_for_each(protect)?;
    raw.iter().map(PathBuf::as_path).try_for_each(protect)?;
    inputs.into_iter().try_for_each(protect)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(test: impl FnOnce(&Path)) {
        let root = crate::paths::temp_beside(&std::env::temp_dir().join("stack-guard"));
        fs::create_dir(&root).unwrap();
        test(&root);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn protects_raw_sources_masters_and_records_before_writing() {
        fixture(|work| {
            let flats = work.join("flats");
            fs::create_dir(&flats).unwrap();
            fs::write(flats.join("flat.fit"), b"raw").unwrap();
            for file in [
                "masters/master_flat.fit",
                "logs/master_flat.params.json",
                "logs/stack.log",
                "logs/stack.params.json",
                "stack_full.fit",
            ] {
                let bias = work.join(file);
                assert!(
                    check(
                        work,
                        "stack",
                        true,
                        false,
                        [None, Some(&bias), Some(&flats)],
                        []
                    )
                    .is_err(),
                    "{file}"
                );
            }
            assert!(!work.join("logs").exists());
            assert!(!work.join("masters").exists());
            assert!(check(
                work,
                "stack",
                false,
                false,
                [None; 3],
                [work.join("stack_full.fit").as_path()]
            )
            .is_ok());
        });
    }

    #[test]
    fn guards_only_the_next_map_snapshot() {
        fixture(|work| {
            let old = work.join("trial.maps/coverage.fit");
            fs::create_dir(old.parent().unwrap()).unwrap();
            fs::write(&old, b"existing").unwrap();
            let next = work.join("trial.maps-2/coverage.fit");
            check(work, "trial", false, true, [None; 3], [old.as_path()]).unwrap();
            assert!(check(work, "trial", false, true, [None; 3], [next.as_path()]).is_err());
            assert!(!next.parent().unwrap().exists());
        });
    }

    #[test]
    fn rejects_hard_linked_log_and_overlapping_outputs() {
        fixture(|work| {
            let stack = work.join("stack.fit");
            fs::write(&stack, b"last good result").unwrap();
            fs::create_dir(work.join("logs")).unwrap();
            fs::hard_link(&stack, work.join("logs/stack.log")).unwrap();
            assert!(check(work, "stack", false, false, [None; 3], []).is_err());
            assert_eq!(fs::read(stack).unwrap(), b"last good result");
        });
    }

    #[cfg(unix)]
    #[test]
    fn output_directories_must_not_redirect_into_raw_folders() {
        use std::os::unix::fs::symlink;
        fixture(|work| {
            let raw = work.join("raw");
            fs::create_dir(&raw).unwrap();
            for name in ["logs", "masters"] {
                let link = work.join(name);
                symlink(&raw, &link).unwrap();
                let err =
                    check(work, "stack", false, false, [None, None, Some(&raw)], []).unwrap_err();
                assert!(err.to_string().contains(name));
                fs::remove_file(link).unwrap();
            }
        });
    }

    #[cfg(unix)]
    #[test]
    fn protects_raw_frame_alias_and_rejects_dangling_log() {
        use std::os::unix::fs::symlink;
        fixture(|work| {
            let raw = work.join("raw");
            fs::create_dir(&raw).unwrap();
            let stack = work.join("stack.fit");
            fs::write(&stack, b"original").unwrap();
            symlink(&stack, raw.join("flat.fit")).unwrap();
            assert!(check(work, "stack", false, false, [None, None, Some(&raw)], []).is_err());
            fs::create_dir(work.join("logs")).unwrap();
            symlink(work.join("missing"), work.join("logs/stack.log")).unwrap();
            assert!(check(work, "trial", false, false, [None; 3], []).is_err());
        });
    }
}

//! Windows standard accounts can't reliably create symlinks. Bind the ordered
//! source list to its recipe by putting its SHA-256 in the configured subs path.
//! The stack's ordinary metadata digest still covers the original FITS files.
use crate::{
    darks,
    error::{Result, StageError},
    paths, pipeline,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

const SUFFIX: &str = ".darkroom-lights.json";

#[derive(Serialize, Deserialize)]
struct Selection {
    project: PathBuf,
    roots: Vec<PathBuf>,
    files: Vec<PathBuf>,
    digest: String,
}

fn filename(bytes: &[u8]) -> String {
    format!("{:x}{SUFFIX}", Sha256::digest(bytes))
}

pub(crate) fn is_list(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(SUFFIX))
        .is_some_and(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn changed() -> StageError {
    StageError::new("The project's exposure list or original lights changed. Reconnect the originals or import again.")
}

// Keep a missing or redirected project list recognizable as a list. Resolving a
// replacement symlink first could turn it into an ordinary raw directory scan.
pub(crate) fn resolve(path: &Path) -> PathBuf {
    if is_list(path) {
        path.to_owned()
    } else {
        paths::resolve_path(path)
    }
}

pub(crate) fn read(path: &Path, work: Option<&Path>) -> Result<Vec<PathBuf>> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(changed());
    }
    let bytes = fs::read(path)?;
    let list: Selection = serde_json::from_slice(&bytes).map_err(|_| changed())?;
    if path != list.project.join("Exposures").join(filename(&bytes))
        || path.canonicalize()? != path
        || list.files.is_empty()
        || list.roots.iter().any(|r| {
            !r.is_absolute()
                || list.project.starts_with(r)
                || work.is_some_and(|w| paths::resolve_path(w).starts_with(r))
        })
        || list.files.iter().any(|p| {
            !list.roots.iter().any(|root| p.starts_with(root))
                || !p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| darks::matches_glob(n, "Light_*.fit"))
                || !p.is_file()
                || p.canonicalize().as_ref().ok() != Some(p)
        })
        || pipeline::selection_digest(&list.files) != list.digest
    {
        return Err(changed());
    }
    Ok(list.files)
}

#[cfg(any(windows, test))]
pub(super) fn prepare(
    work: &Path,
    roots: &[PathBuf],
    files: &[PathBuf],
    resume: bool,
) -> Result<PathBuf> {
    use std::io::Write;
    let dir = work.join("Exposures");
    let bytes = serde_json::to_vec(&Selection {
        project: work.to_owned(),
        roots: roots.to_vec(),
        files: files.to_vec(),
        digest: pipeline::selection_digest(files),
    })
    .map_err(|_| changed())?;
    let path = dir.join(filename(&bytes));
    if resume {
        // A different selection produces a different filename. Explain why the
        // checkpoint cannot be reused instead of reporting an OS file error.
        if !path.try_exists()? || read(&path, Some(work))? != files {
            return Err(changed());
        }
    } else {
        fs::create_dir(&dir)?;
        let mut output = fs::File::create_new(&path)?;
        output.write_all(&bytes)?;
        output.sync_all()?;
    }
    Ok(path)
}

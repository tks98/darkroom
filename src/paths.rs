//! Platform paths, atomic temp files, logging, and subprocess helpers.

use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

use crate::error::{Result, StageError};

pub fn expand_tilde(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if s == "~" {
        return dirs::home_dir().unwrap_or_else(|| p.to_path_buf());
    }
    if let Some(rest) = s.strip_prefix("~/").or_else(|| s.strip_prefix("~\\")) {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    p.to_path_buf()
}

pub fn expand_str(s: &str) -> PathBuf {
    expand_tilde(Path::new(s))
}

/// Resolve a path like Python's `Path(p).expanduser().resolve()` even if the leaf doesn't exist yet.
pub fn resolve_path(p: &Path) -> PathBuf {
    let expanded = expand_tilde(p);
    if let Ok(canon) = fs::canonicalize(&expanded) {
        return canon;
    }
    let abs = if expanded.is_absolute() {
        expanded
    } else {
        env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(expanded)
    };
    // Canonicalize the deepest existing ancestor and re-append remaining components.
    let mut tail = Vec::new();
    let mut cur = abs.as_path();
    while !cur.exists() {
        if let Some(name) = cur.file_name() {
            tail.push(name.to_os_string());
        } else {
            break;
        }
        if let Some(parent) = cur.parent() {
            cur = parent;
        } else {
            break;
        }
    }
    let mut base = fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
    for part in tail.into_iter().rev() {
        base.push(part);
    }
    base
}

/// Replace the user's home directory prefix with `~` for privacy-safe diagnostic output.
pub fn home_tilde(p: &Path) -> String {
    if let Some(home) = dirs::home_dir() {
        if let Ok(rel) = p.strip_prefix(&home) {
            if rel.as_os_str().is_empty() {
                return "~".to_string();
            }
            return format!("~/{}", rel.display());
        }
    }
    p.display().to_string()
}

pub fn default_cache_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = dirs::home_dir() {
            return home.join("Library/Caches/darkroom");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = dirs::cache_dir() {
            return local.join("darkroom");
        }
    }
    if let Ok(xdg) = env::var("XDG_CACHE_HOME") {
        let p = expand_str(&xdg);
        if p.is_absolute() {
            return p.join("darkroom");
        }
    }
    dirs::cache_dir()
        .unwrap_or_else(|| PathBuf::from(".cache"))
        .join("darkroom")
}

pub fn cache_dir() -> PathBuf {
    if let Ok(v) = env::var("DARKROOM_CACHE") {
        if !v.trim().is_empty() {
            return expand_str(v.trim());
        }
    }
    default_cache_dir()
}

/// Platform GraXpert model folder (checked as fallback so existing GraXpert downloads are reused).
pub fn legacy_graxpert_data_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = dirs::home_dir() {
            return home.join("Library/Application Support/GraXpert");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(data) = dirs::data_local_dir() {
            return data.join("GraXpert");
        }
    }
    if let Ok(xdg) = env::var("XDG_DATA_HOME") {
        let p = expand_str(&xdg);
        if p.is_absolute() {
            return p.join("GraXpert");
        }
    }
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from(".local/share"))
        .join("GraXpert")
}

/// Darkroom's own model cache directory (`<cache>/models`).
pub fn models_dir() -> PathBuf {
    cache_dir().join("models")
}

/// Resolve a model path: env var > darkroom cache > existing legacy GraXpert App Support copy > darkroom cache destination.
fn resolve_model(env_var: &str, darkroom_rel: &str, legacy_rel: &str) -> PathBuf {
    if let Ok(v) = env::var(env_var) {
        if !v.trim().is_empty() {
            return expand_str(v.trim());
        }
    }
    let own = models_dir().join(darkroom_rel);
    if own.is_file() {
        return own;
    }
    let legacy = legacy_graxpert_data_dir().join(legacy_rel);
    if legacy.is_file() {
        return legacy;
    }
    own
}

pub fn bge_model_path() -> PathBuf {
    resolve_model(
        "DARKROOM_BGE_MODEL",
        "bge-ai-models/1.0.1/model.onnx",
        "bge-ai-models/1.0.1/model.onnx",
    )
}

pub fn denoise_model_path() -> PathBuf {
    resolve_model(
        "DARKROOM_GRAXPERT_MODEL",
        "denoise-ai-models/3.0.2/model.onnx",
        "denoise-ai-models/3.0.2/model.onnx",
    )
}

pub fn deconv_model_path() -> PathBuf {
    resolve_model(
        "DARKROOM_DECONV_MODEL",
        "deconvolution-object-ai-models/1.0.1/model.onnx",
        "deconvolution-object-ai-models/1.0.1/model.onnx",
    )
}

/// Default location for the Siril SPCC database JSON directory.
pub fn spcc_db_dir() -> PathBuf {
    if let Ok(v) = env::var("DARKROOM_SPCC_DB") {
        if !v.trim().is_empty() {
            return expand_str(v.trim());
        }
    }
    let own = cache_dir().join("siril-spcc-database");
    if own.join("osc_sensors").is_dir() && own.join("wb_refs").is_dir() {
        return own;
    }
    // Check existing Siril installs so users who already have it don't even need a download.
    let mut candidates = Vec::new();
    #[cfg(target_os = "macos")]
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join("Library/Application Support/org.siril.Siril/siril-spcc-database"));
    }
    #[cfg(target_os = "windows")]
    if let Some(data) = dirs::data_local_dir() {
        candidates.push(data.join("siril/siril-spcc-database"));
    }
    if let Some(data) = dirs::data_dir() {
        candidates.push(data.join("siril/siril-spcc-database"));
    }
    candidates.push(PathBuf::from("/usr/share/siril/siril-spcc-database"));
    for c in candidates {
        if c.join("osc_sensors").is_dir() && c.join("wb_refs").is_dir() {
            return c;
        }
    }
    own
}

pub fn logs_dir(work: &Path) -> Result<PathBuf> {
    let d = work.join("logs");
    fs::create_dir_all(&d)?;
    Ok(d)
}

pub fn require_file(p: &Path, what: &str) -> Result<PathBuf> {
    if !p.is_file() {
        return Err(StageError::new(format!("missing {what}: {}", p.display())));
    }
    Ok(p.to_path_buf())
}

pub fn temp_beside(dst: &Path) -> PathBuf {
    let parent = dst.parent().unwrap_or_else(|| Path::new("."));
    let name = dst
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "tmp".to_string());
    let pid = std::process::id();
    let rnd: u32 = rand::random();
    parent.join(format!(".{name}.{pid}.{rnd:08x}.tmp"))
}

/// Write bytes atomically via a unique temp file next to `dst`, preserving normal umask permissions.
pub fn write_bytes_atomic(dst: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = dst.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp = temp_beside(dst);
    let res = (|| -> Result<()> {
        let mut f = File::create(&tmp)?;
        f.write_all(data)?;
        f.flush()?;
        Ok(())
    })();
    if let Err(e) = res {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = fs::rename(&tmp, dst) {
        let _ = fs::remove_file(&tmp);
        return Err(StageError::new(format!(
            "cannot move {} into place at {}: {e}",
            tmp.display(),
            dst.display()
        )));
    }
    Ok(())
}

pub fn tail_file(path: &Path, n: usize) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(n);
    lines[start..].join("\n")
}

pub fn check_outputs(paths: &[PathBuf], log_path: &Path) -> Result<()> {
    let missing: Vec<String> = paths
        .iter()
        .filter(|p| !p.is_file())
        .map(|p| p.display().to_string())
        .collect();
    if !missing.is_empty() {
        return Err(StageError::new(format!(
            "expected output missing: {}\nlast lines of {}:\n{}",
            missing.join(", "),
            log_path.display(),
            tail_file(log_path, 25)
        )));
    }
    Ok(())
}

/// Writes log messages both to stdout and to `<work>/logs/<stage>.log`.
pub struct StageLog {
    pub path: PathBuf,
    file: Option<File>,
}

impl StageLog {
    pub fn create(work: &Path, stage: &str) -> Result<Self> {
        let path = logs_dir(work)?.join(format!("{stage}.log"));
        let file = File::create(&path)?;
        Ok(Self {
            path,
            file: Some(file),
        })
    }

    pub fn append(work: &Path, stage: &str) -> Result<Self> {
        let path = logs_dir(work)?.join(format!("{stage}.log"));
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Self {
            path,
            file: Some(file),
        })
    }

    pub fn stdout_only() -> Self {
        Self {
            path: PathBuf::new(),
            file: None,
        }
    }

    pub fn log(&mut self, msg: &str) {
        println!("{msg}");
        if let Some(f) = self.file.as_mut() {
            let _ = writeln!(f, "{msg}");
            let _ = f.flush();
        }
    }
}

/// Run an external executable (e.g. StarNet), streaming stdout+stderr into `log_path`.
pub fn run_tool(cmd: &[String], log_path: &Path, cwd: Option<&Path>) -> Result<()> {
    if cmd.is_empty() {
        return Err(StageError::new("empty command"));
    }
    let t0 = Instant::now();
    let mut f = OpenOptions::new().create(true).append(true).open(log_path)?;
    let line = cmd
        .iter()
        .map(|c| {
            if c.contains(' ') {
                format!("'{c}'")
            } else {
                c.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(d) = cwd {
        writeln!(f, "$ {line}   (cwd: {})", d.display())?;
    } else {
        writeln!(f, "$ {line}")?;
    }
    f.flush()?;

    let f_out = f.try_clone()?;
    let f_err = f.try_clone()?;
    let mut command = Command::new(&cmd[0]);
    command
        .args(&cmd[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::from(f_out))
        .stderr(Stdio::from(f_err));
    if let Some(d) = cwd {
        command.current_dir(d);
    }
    let status = command
        .status()
        .map_err(|e| StageError::new(format!("could not run {}: {e}", cmd[0])))?;
    let rc = status.code().unwrap_or(-1);
    writeln!(f, "[exit code {rc}, {:.1}s]", t0.elapsed().as_secs_f64())?;
    f.flush()?;
    if !status.success() {
        let name = Path::new(&cmd[0])
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| cmd[0].clone());
        return Err(StageError::new(format!(
            "{name} exited with code {rc}; last lines of {}:\n{}",
            log_path.display(),
            tail_file(log_path, 25)
        )));
    }
    Ok(())
}

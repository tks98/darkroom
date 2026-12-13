//! StarNet2 / StarNet++ runner (external optional tool installed by the user).
//! Strictly respects macOS Gatekeeper / quarantine flags (read-only check, never clears xattr).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;

use regex::Regex;

use crate::error::{Result, StageError};
use crate::image_io::read_tiff_rgb;
use crate::paths::{cache_dir, check_outputs, expand_str, logs_dir, resolve_path, run_tool};

pub const ACCEPTED_FILE: &str = "accepted.json";
pub const QUARANTINE_ATTR: &str = "com.apple.quarantine";

#[cfg(target_os = "windows")]
pub const STARNET2_EXE: &str = "starnet2.exe";
#[cfg(not(target_os = "windows"))]
pub const STARNET2_EXE: &str = "starnet2";

#[cfg(target_os = "windows")]
pub const LEGACY_EXE: &str = "starnet++.exe";
#[cfg(not(target_os = "windows"))]
pub const LEGACY_EXE: &str = "starnet++";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StarNetKind {
    StarNet2,
    Legacy,
}

#[derive(Debug, Clone)]
pub struct StarNetBackend {
    pub dir: PathBuf,
    pub kind: StarNetKind,
    pub version: Option<String>,
    pub build: Option<String>,
}

impl StarNetBackend {
    pub fn exe(&self) -> PathBuf {
        match self.kind {
            StarNetKind::StarNet2 => self.dir.join(STARNET2_EXE),
            StarNetKind::Legacy => self.dir.join(LEGACY_EXE),
        }
    }

    pub fn label(&self) -> String {
        match self.kind {
            StarNetKind::Legacy => "StarNet v2 (starnet++)".to_string(),
            StarNetKind::StarNet2 => {
                let v = self.version.as_deref().unwrap_or("version unknown");
                match &self.build {
                    Some(b) => format!("StarNet2 {v} (build {b})"),
                    None => format!("StarNet2 {v}"),
                }
            }
        }
    }

    pub fn command(&self, src: &Path, dst: &Path) -> Vec<String> {
        let exe = self.exe().to_string_lossy().into_owned();
        match self.kind {
            StarNetKind::StarNet2 => vec![
                exe,
                "--input".into(),
                src.to_string_lossy().into_owned(),
                "--output".into(),
                dst.to_string_lossy().into_owned(),
                "-q".into(),
            ],
            StarNetKind::Legacy => vec![
                exe,
                src.to_string_lossy().into_owned(),
                dst.to_string_lossy().into_owned(),
            ],
        }
    }

    pub fn version_key(&self) -> (Vec<i64>, Vec<i64>) {
        (version_tuple(self.version.as_deref()), version_tuple(self.build.as_deref()))
    }
}

pub fn version_tuple(v: Option<&str>) -> Vec<i64> {
    let Some(s) = v else { return vec![-1] };
    let parsed: std::result::Result<Vec<i64>, _> = s.split('.').map(|x| x.parse::<i64>()).collect();
    parsed.unwrap_or_else(|_| vec![-1])
}

pub fn installs_root() -> PathBuf {
    cache_dir().join("starnet")
}

pub fn read_accepted(folder: &Path) -> Option<serde_json::Value> {
    let text = fs::read_to_string(folder.join(ACCEPTED_FILE)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    if v.is_object() { Some(v) } else { None }
}

fn is_exec(p: &Path) -> bool {
    if !p.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(p).map(|m| (m.permissions().mode() & 0o111) != 0).unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn detect(folder: &Path) -> Option<StarNetBackend> {
    let s2 = folder.join(STARNET2_EXE);
    let leg = folder.join(LEGACY_EXE);
    if is_exec(&s2) || (s2.is_file() && !is_exec(&leg)) {
        let mut version = None;
        let mut build = None;
        if let Some(acc) = read_accepted(folder) {
            version = acc.get("version").and_then(|v| v.as_str()).map(|s| s.to_string());
            build = acc.get("build").and_then(|v| v.as_str()).map(|s| s.to_string());
        } else if let Some(name) = resolve_path(folder).file_name().and_then(|s| s.to_str()) {
            let re = Regex::new(
                r"starnet2_(?P<platform>[a-z0-9-]+?)_(?P<version>\d+(?:\.\d+)+)-(?P<build>\d+)_(?P<backend>[A-Za-z0-9_]+?)_cli",
            )
            .ok();
            if let Some(caps) = re.and_then(|r| r.captures(name)) {
                version = caps.name("version").map(|m| m.as_str().to_string());
                build = caps.name("build").map(|m| m.as_str().to_string());
            }
        }
        return Some(StarNetBackend {
            dir: folder.to_path_buf(),
            kind: StarNetKind::StarNet2,
            version,
            build,
        });
    }
    if leg.is_file() {
        return Some(StarNetBackend {
            dir: folder.to_path_buf(),
            kind: StarNetKind::Legacy,
            version: None,
            build: None,
        });
    }
    None
}

pub fn installed(root: Option<&Path>) -> Vec<StarNetBackend> {
    let root = root.map(|p| p.to_path_buf()).unwrap_or_else(installs_root);
    let Ok(rd) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.') || !p.is_dir() {
            continue;
        }
        if !p.join(ACCEPTED_FILE).is_file() {
            continue;
        }
        if let Some(b) = detect(&p) {
            if b.kind == StarNetKind::StarNet2 {
                out.push(b);
            }
        }
    }
    out.sort_by(|a, b| b.version_key().cmp(&a.version_key()).then(b.dir.cmp(&a.dir)));
    out
}

pub fn resolve_starnet_dir(flag: Option<&str>) -> Result<PathBuf> {
    let (dir, where_str) = if let Some(f) = flag.filter(|s| !s.trim().is_empty()) {
        (resolve_path(&expand_str(f)), "--starnet-dir / [starnet] dir")
    } else if let Ok(v) = env::var("DARKROOM_STARNET_DIR") {
        if !v.trim().is_empty() {
            (resolve_path(&expand_str(v.trim())), "$DARKROOM_STARNET_DIR")
        } else {
            let found = installed(None);
            if let Some(b) = found.into_iter().next() {
                return Ok(b.dir);
            }
            return Err(not_found_err());
        }
    } else {
        let found = installed(None);
        if let Some(b) = found.into_iter().next() {
            return Ok(b.dir);
        }
        return Err(not_found_err());
    };

    if detect(&dir).is_none() {
        return Err(StageError::new(format!(
            "neither {STARNET2_EXE} nor {LEGACY_EXE} found in {} (from {where_str})",
            dir.display()
        )));
    }
    Ok(dir)
}

fn not_found_err() -> StageError {
    StageError::new(format!(
        "StarNet not found (checked --starnet-dir, [starnet] dir, $DARKROOM_STARNET_DIR, and {}). Run `darkroom get-starnet` to install StarNet2, or use `[finish] stars = \"keep\"` / `darkroom star-reduce`",
        installs_root().display()
    ))
}

#[derive(Debug, Default)]
pub struct GatekeeperVerdict {
    pub problem: Option<String>,
    pub fix: Option<String>,
    pub note: Option<String>,
}

/// Read-only macOS quarantine/Gatekeeper check (never clears quarantine flags).
pub fn check_gatekeeper(backend: &StarNetBackend) -> GatekeeperVerdict {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = backend;
        GatekeeperVerdict::default()
    }
    #[cfg(target_os = "macos")]
    {
        // As in the Python version: run only when every quarantine flag could be read and
        // Gatekeeper accepts every quarantined file the user has not already allowed. Anything
        // that cannot be checked counts as blocked, never as fine.
        let mut files = vec![backend.exe()];
        for d in [backend.dir.clone(), backend.dir.join("lib")] {
            if let Ok(rd) = fs::read_dir(&d) {
                let mut libs: Vec<PathBuf> = rd
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("dylib") && p.is_file())
                    .collect();
                libs.sort();
                files.extend(libs);
            }
        }
        let name = |f: &Path| f.file_name().unwrap_or_default().to_string_lossy().to_string();
        let unknown = |f: &Path, why: String| GatekeeperVerdict {
            problem: Some(format!(
                "could not tell whether macOS has quarantined {} ({why}), so darkroom did not run it",
                name(f)
            )),
            fix: Some(format!("check that `xattr -p {QUARANTINE_ATTR} '{}'` works in Terminal, then try again", f.display())),
            note: None,
        };
        let mut notes = Vec::new();
        for f in &files {
            let o = match Command::new("xattr").args(["-p", QUARANTINE_ATTR]).arg(f).output() {
                Ok(o) => o,
                Err(e) => return unknown(f, format!("could not run xattr: {e}")),
            };
            if !o.status.success() {
                let err = String::from_utf8_lossy(&o.stderr).to_lowercase();
                if err.contains("no such xattr") {
                    continue; // not quarantined
                }
                let last = err.trim().lines().last().unwrap_or("no output").chars().take(160).collect::<String>();
                return unknown(f, format!("xattr -p exited {}: {last}", o.status.code().unwrap_or(-1)));
            }
            let val = String::from_utf8_lossy(&o.stdout);
            // Bit 0x0040 in the first field: the user already allowed it in Gatekeeper
            let approved = val
                .trim()
                .split(';')
                .next()
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .is_some_and(|flags| flags & 0x0040 != 0);
            if approved {
                notes.push("quarantined, allowed by you".to_string());
                continue;
            }
            // `-t exec` rejects every bare executable; assess its own signature instead, as
            // Gatekeeper does when a quarantined command-line program starts
            let sp = Command::new("spctl")
                .args(["-a", "-t", "open", "--context", "context:primary-signature", "-vv"])
                .arg(f)
                .output();
            let (ok, detail) = match sp {
                Ok(so) => (so.status.success(), {
                    let txt = format!("{}{}", String::from_utf8_lossy(&so.stdout), String::from_utf8_lossy(&so.stderr));
                    txt.lines()
                        .find_map(|l| l.trim().strip_prefix("source=").map(str::to_string))
                        .unwrap_or_else(|| txt.trim().lines().last().unwrap_or("rejected").to_string())
                }),
                Err(e) => (false, format!("spctl failed: {e}")),
            };
            if ok {
                notes.push(format!("quarantined, accepted by Gatekeeper: {detail}"));
                continue;
            }
            return GatekeeperVerdict {
                problem: Some(format!(
                    "{} is quarantined by macOS and not accepted by Gatekeeper ({detail}); darkroom did not execute it",
                    name(f)
                )),
                fix: Some(format!(
                    "allowing it is your decision; this clears the flag for the folder: xattr -dr {QUARANTINE_ATTR} '{}'",
                    backend.dir.display()
                )),
                note: None,
            };
        }
        notes.dedup();
        GatekeeperVerdict { problem: None, fix: None, note: (!notes.is_empty()).then(|| notes.join("; ")) }
    }
}

pub fn require_runnable(backend: &StarNetBackend) -> Result<()> {
    if !is_exec(&backend.exe()) {
        return Err(StageError::new("The selected StarNet command is not executable.".to_string()));
    }
    let v = check_gatekeeper(backend);
    if let Some(prob) = v.problem {
        let fix = v.fix.map(|f| format!(". {f}")).unwrap_or_default();
        return Err(StageError::new(format!(
            "StarNet in {}: {prob}{fix}",
            backend.dir.display()
        )));
    }
    Ok(())
}

pub fn run_starnet(work: &Path, starnet_dir_flag: Option<&str>) -> Result<()> {
    let work = resolve_path(work);
    let src = crate::paths::require_file(
        &work.join("stretched.tif"),
        "stretched TIFF (run `darkroom stretch` first)",
    )?;
    let d = resolve_starnet_dir(starnet_dir_flag)?;
    let backend = detect(&d).ok_or_else(|| {
        StageError::new(format!(
            "neither {STARNET2_EXE} nor {LEGACY_EXE} found in {}",
            d.display()
        ))
    })?;
    require_runnable(&backend)?;

    let log_path = logs_dir(&work)?.join("starnet.log");
    fs::write(&log_path, format!("[darkroom] {} in {}\n", backend.label(), d.display()))?;
    println!("starnet: {} in {}", backend.label(), d.display());

    let dst = work.join("starless.tif");
    if backend.kind == StarNetKind::Legacy {
        run_tool(&backend.command(&src, &dst), &log_path, Some(&d))?;
        check_outputs(&[dst], &log_path)?;
        return Ok(());
    }

    let tmp = work.join("starless.starnet2-tmp.tif");
    let _ = fs::remove_file(&tmp);
    let res = (|| -> Result<()> {
        run_tool(&backend.command(&src, &tmp), &log_path, Some(&d))?;
        check_outputs(std::slice::from_ref(&tmp), &log_path)?;
        // Verify StarNet2's output decodes cleanly (including LZW) and matches dimensions
        let sl = read_tiff_rgb(&tmp)?;
        let st = read_tiff_rgb(&src)?;
        if (sl.width, sl.height) != (st.width, st.height) {
            return Err(StageError::new(format!(
                "StarNet's output has size {}x{}, expected {}x{}",
                sl.width, sl.height, st.width, st.height
            )));
        }
        fs::rename(&tmp, &dst)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

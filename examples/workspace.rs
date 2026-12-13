#[path = "workspace/session.rs"]
mod session;
// Private, single-request helper for the macOS workspace prototype.
use darkroom::{config, finish, pipeline};
use std::{collections::HashMap, path::PathBuf};

const KEYS: &[&str] = &["mid", "black", "hdr", "sat", "chroma", "green", "sharpen", "gamma"];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let work = PathBuf::from(args.next().ok_or("missing work folder")?);
    if work == std::path::Path::new("--session") {
        // Isolate optional child processes (StarNet) for whole-job cancellation.
        #[cfg(target_os = "macos")]
        // SAFETY: only query and set this process's own group before spawning children.
        unsafe {
            if libc::getpgrp() != libc::getpid() && libc::setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error().into());
            }
        }
        return session::execute();
    }
    if work == std::path::Path::new("--jpeg") {
        let directory = PathBuf::from(args.next().ok_or("missing scratch folder")?);
        let image = darkroom::image_io::read_tiff_rgb(&directory.join("input.tif"))?;
        darkroom::image_io::write_jpeg_rgb(&directory.join("share.jpg"), &image, 95)?;
        return Ok(());
    }
    let output = args.next().map(PathBuf::from);
    let mut overrides = HashMap::new();
    if output.is_some() {
        let changes: HashMap<String, f64> = serde_json::from_reader(std::io::stdin())?;
        for (key, value) in changes {
            if !KEYS.contains(&key.as_str()) {
                return Err(format!("unsupported control {key}").into());
            }
            overrides.insert(("finish".into(), key), config::Val::Float(value));
        }
    }
    let settings = config::resolve(&work, None, &overrides, true)?;
    let params = pipeline::finish_params_from_settings(&settings)?;
    let starless = (params.stars != "keep").then(|| work.join("starless.tif"));
    if let Some(dir) = output {
        // Require a fresh destination. Never open project outputs or stage logs for writing.
        std::fs::create_dir(&dir)?;
        finish::run_finish(
            &work.join("stretched.tif"),
            starless.as_deref(),
            &dir.join("preview"),
            &params,
            |_| {},
        )?;
    } else {
        let values: HashMap<_, _> = KEYS.iter()
            .filter(|&&key| starless.is_some() || !matches!(key, "gamma" | "sharpen"))
            .map(|&key| (key, settings.get_f64("finish", key)))
            .collect();
        let header = darkroom::fits::read_header(&work.join("stack.fit")).ok();
        println!("{}", serde_json::json!({
            "values": values,
            "subs": settings.get_str("target", "subs"),
            "target": settings.get_str("target", "name"),
            "camera": settings.get_str("target", "camera").filter(|s| !config::is_preset_path(s)),
            "look": settings.get_str("target", "look").filter(|s| !config::is_preset_path(s)),
            "count": header.as_ref().and_then(|h| h.get_f64("STACKCNT")),
            "exposure": header.as_ref().and_then(|h| h.get_f64("EXPTIME")),
        }));
    }
    Ok(())
}

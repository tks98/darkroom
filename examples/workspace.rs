use darkroom::{analysis, selective};
use darkroom::import as session;
#[path = "workspace/setup.rs"]
mod setup;
#[path = "workspace/stage_preview.rs"]
mod stage_preview;
use darkroom::editor::{self, KEYS};
// Private request helper for the native desktop clients.
use darkroom::{config, experiment, pipeline};
use std::io::{BufRead, Write};
use std::{collections::HashMap, path::PathBuf};



fn main() -> std::process::ExitCode {
    match workspace() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            // The app reads the last diagnostic line. Rust's default Result
            // termination prints Debug syntax and quotes around user messages.
            eprintln!("{}", error.to_string().replace(['\r', '\n'], " "));
            std::process::ExitCode::FAILURE
        }
    }
}

fn workspace() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let work = PathBuf::from(args.next().ok_or("missing work folder")?);
    if work == std::path::Path::new("--stage-preview") {
        let folder = PathBuf::from(args.next().ok_or("missing project")?);
        let stage = args.next().ok_or("missing stage")?;
        let before_color = args.next().is_some_and(|flag| flag == "--before-color");
        std::io::stdout().write_all(&stage_preview::render(&folder, stage.to_str().unwrap_or(""), before_color)?)?;
        return Ok(());
    }
    if work == std::path::Path::new("--export-final") {
        let result = editor::export_final(serde_json::from_reader(std::io::stdin().lock())?)?;
        println!("@scan {result}");
        return Ok(());
    }
    if work == std::path::Path::new("--editor") {
        let result = editor::execute(serde_json::from_reader(std::io::stdin().lock())?)?;
        println!("@scan {result}");
        return Ok(());
    }
    if work == std::path::Path::new("--controls") {
        println!("{}", serde_json::json!({"version":1, "controls":experiment::controls()}));
        return Ok(());
    }
    if work == std::path::Path::new("--preview") {
        let mut cache=experiment::Preview::default();
        for line in std::io::stdin().lock().lines() {
            let request: Request=serde_json::from_str(&line?)?;
            let result=run(request.work,Some(request.output),request.edits,&mut cache);
            println!("{}", serde_json::json!({"error":result.err().map(|e|e.to_string())}));
            std::io::stdout().flush()?;
        }
        return Ok(());
    }
    if work == std::path::Path::new("--setup") {
        let action = args.next().and_then(|s| s.into_string().ok());
        let watch = args.next().is_some_and(|s| s == "--watch-stdin");
        return setup::execute(action.as_deref(), watch);
    }
    if work == std::path::Path::new("--recovery-preview") {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let jpeg = session::recovery_preview(serde_json::from_reader(std::io::stdin().lock())?)?;
        println!("@scan {}", serde_json::json!({"jpeg":STANDARD.encode(jpeg)}));
        return Ok(());
    }
    if work == std::path::Path::new("--validate-finals") {
        #[derive(serde::Deserialize)]
        struct Project { work: PathBuf }
        let request: Project = serde_json::from_reader(std::io::stdin().lock())?;
        darkroom::finals::validate(&request.work)?;
        let can_add = std::fs::read(request.work.join(".darkroom-import.json")).ok()
            .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok())
            .is_some_and(|v| v["import"].is_object() && v["import"]["image"] != true);
        println!("@scan {}", serde_json::json!({"valid":true,"canAdd":can_add}));
        return Ok(());
    }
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
    if work == std::path::Path::new("--jpeg") || work == std::path::Path::new("--analyze") {
        let directory = PathBuf::from(args.next().ok_or("missing scratch folder")?);
        let image = darkroom::image_io::read_tiff_rgb(&directory.join("input.tif"))?;
        if work == std::path::Path::new("--analyze") {
            let report = serde_json::to_vec(&analysis::guide(&image))?;
            std::fs::write(directory.join("analysis.json"), report)?;
            return Ok(());
        }
        darkroom::image_io::write_jpeg_rgb(&directory.join("share.jpg"), &image, 95)?;
        return Ok(());
    }
    let output = args.next().map(PathBuf::from);
    let edits = if output.is_some() { serde_json::from_reader(std::io::stdin())? } else {HashMap::new()};
    run(work,output,edits,&mut experiment::Preview::default())
}

#[derive(serde::Deserialize)]
struct Request {
    work: PathBuf,
    output: PathBuf,
    edits: HashMap<String,f64>,
}

fn run(work:PathBuf, output:Option<PathBuf>, changes:HashMap<String,f64>, cache:&mut experiment::Preview)
    -> Result<(),Box<dyn std::error::Error>> {
    let mut overrides = HashMap::new();
    let mut local = selective::Adjustments::default();
    let mut crop = [0usize; 4];
    if output.is_some() {
        for (key, value) in changes {
            if let Some(i) = ["cropX", "cropY", "cropW", "cropH"].iter().position(|&k| key == k) {
                if value.fract() != 0.0 || !(0.0..=u32::MAX as f64).contains(&value) {
                    return Err("Invalid crop coordinate".into());
                }
                crop[i] = value as usize;
                continue;
            }
            if local.set(&key, value)? { continue; }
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
        let frame = cache.render(&work.join("stretched.tif"),starless.as_deref(),&params,local,crop)?;
        darkroom::image_io::write_tiff_u16_rgb(&dir.join("preview.tif"),&frame)?;
    } else {
        let values = editor::initial(&settings, starless.is_some());
        let header = darkroom::fits::read_header(&work.join("stack.fit")).ok();
        let marker = std::fs::read(work.join(".darkroom-import.json")).ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
        let root = marker.as_ref().and_then(|m| m.pointer("/import/root")).and_then(|p| p.as_str());
        println!("{}", serde_json::json!({
            "tiffDigest": darkroom::finals::recorded_tiff_digest(&work)?,
            "nativeProject": marker.as_ref().is_some_and(|m| m.pointer("/import/image").is_none()),
            "ancestors": marker.as_ref().and_then(|m| m.pointer("/import/ancestors")),
            "roots": marker.as_ref().and_then(|m| m.pointer("/import/roots")),
            "added": marker.as_ref().and_then(|m| m.pointer("/import/added")),
            "values": values,
            "presets":editor::looks(&values,&settings),
            "subs": root.or_else(|| settings.get_str("target", "subs")),
            "target": settings.get_str("target", "name"),
            "camera": settings.get_str("target", "camera").filter(|s| !config::is_preset_path(s)),
            "look": settings.get_str("target", "look").filter(|s| !config::is_preset_path(s)),
            "count": header.as_ref().and_then(|h| h.get_f64("STACKCNT")),
            "exposure": header.as_ref().and_then(|h| h.get_f64("EXPTIME")),
        }));
    }
    Ok(())
}

#[cfg(test)]
mod desktop_tests {
    use super::*;
    use darkroom::image_io::{self, RgbImage};
    use serde_json::json;
    use std::fs;

    #[test]
    fn mac_and_manifest_editors_export_identical_pixels() {
        let root = std::env::temp_dir().join(format!("desktop-{:016x}",rand::random::<u64>()));
        let work = root.join("work");
        fs::create_dir_all(&work).unwrap();
        let data = (0..120*80*3).map(|i| ((i*17)%239) as f32 / 239.).collect();
        let frame = RgbImage::new(120,80,data);
        for name in ["final.tif","stretched.tif"] {
            image_io::write_tiff_u16_rgb(&work.join(name),&frame).unwrap();
        }
        image_io::write_jpeg_rgb(&work.join("final.jpg"),&frame,95).unwrap();
        fs::write(work.join("darkroom.toml"),"[finish]\nstars = \"keep\"\n").unwrap();
        let call = |q| editor::execute(serde_json::from_value(q).unwrap()).unwrap();
        let info = call(json!({"op":"open","work":work}));
        let mut edits = info["presets"]["Dramatic"].clone();
        edits["subjectLight"] = json!(0.22);
        edits["curveRed2"] = json!(-0.13);
        edits["maskMode"] = json!(1);
        let mut mac: HashMap<String,f64> = serde_json::from_value(edits.clone()).unwrap();
        for (key,x) in [("cropX",12.),("cropY",8.),("cropW",108.),("cropH",72.)] {
            mac.insert(key.into(),x);
        }
        let preview = root.join("mac");
        let mut cache = experiment::Preview::default();
        run(work.clone(), Some(preview.clone()), mac.clone(), &mut cache).unwrap();
        let mut alternate = mac.clone();
        alternate.insert("subjectLight".into(), -0.31);
        run(work.clone(), Some(root.join("alternate")), alternate, &mut cache).unwrap();
        run(work.clone(), Some(root.join("repeated")), mac, &mut cache).unwrap();
        assert_eq!(fs::read(preview.join("preview.tif")).unwrap(),
                   fs::read(root.join("repeated/preview.tif")).unwrap());
        edits["trimLeft"] = json!(10.);
        edits["trimTop"] = json!(10.);
        let dest = root.join("desktop.tif");
        call(json!({"op":"export","format":"tif","work":work,"revision":info["revision"],"edits":edits,"destination":dest}));
        assert_eq!(fs::read(preview.join("preview.tif")).unwrap(),fs::read(dest).unwrap());
        fs::remove_dir_all(root).unwrap();
    }
}

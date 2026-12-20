use darkroom::{color, gpu, models, paths, starnet};
use serde_json::json;
use std::{fs, path::Path};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn status(path: &Path, valid: bool) -> &'static str {
    if valid {
        "ready"
    } else if path.try_exists().is_ok_and(|exists| !exists) && !path.is_symlink() {
        "missing"
    } else {
        "invalid"
    }
}

fn check() -> Result<()> {
    let db = paths::spcc_db_dir();
    let model = |path: &Path, spec: &models::ModelSpec| {
        status(path, models::model_problem(path, spec, true).is_none())
    };
    let star = match starnet::resolve_starnet_dir(None).ok().and_then(|dir| starnet::detect(&dir)) {
        Some(backend) if starnet::require_runnable(&backend).is_ok() => "ready",
        Some(_) => "blocked",
        None => "missing",
    };
    let gpu = gpu::probe_gpu().map(|(name, backend)| format!("{name} · {backend}"));
    let provider = darkroom::onnx::registered_provider().ok();
    let bge = paths::bge_model_path();
    let denoise = paths::denoise_model_path();
    println!("@scan {}", json!({
        "gpu":gpu, "runtime":provider.is_some(), "provider":provider, "star":star,
        "files":[
            {"id":"bge", "state":model(&bge,&models::SPEC_BGE), "bytes":models::BGE_BYTES, "path":bge},
            {"id":"denoise", "state":model(&denoise,&models::SPEC_DENOISE), "bytes":models::DENOISE_BYTES, "path":denoise},
            {"id":"color", "state":status(&db,color::check_seestar_database(&db).is_ok()), "bytes":0, "path":db},
        ]
    }));
    Ok(())
}

fn download(path: &Path, spec: &models::ModelSpec) -> Result<()> {
    if path.is_symlink() || path.is_dir() {
        return Err("Choose a regular file for the model.".into());
    }
    models::ensure_model_with_progress(path, spec, |_| {}, |pct| println!("@stage {pct}"))?;
    Ok(())
}

pub fn execute(action: Option<&str>) -> Result<()> {
    match action {
        Some("check") => check(),
        Some("bge") => download(&paths::bge_model_path(), &models::SPEC_BGE),
        Some("denoise") => download(&paths::denoise_model_path(), &models::SPEC_DENOISE),
        Some("color") => {
            let db = paths::spcc_db_dir();
            if fs::symlink_metadata(&db).is_err() {
                models::ensure_spcc_db(|_| {})?;
            }
            color::check_seestar_database(&db)?;
            Ok(())
        }
        _ => Err("Unknown setup action.".into()),
    }
}

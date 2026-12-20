//! `darkroom doctor`: report GPU, ONNX Runtime, AI models, SPCC DB, Gaia XP store, and StarNet readiness.

use std::path::Path;

use crate::gaia_xp::Store;
use crate::gpu::probe_gpu;
use crate::models::{model_problem, SPEC_BGE, SPEC_DECONV, SPEC_DENOISE};
use crate::paths::{
    bge_model_path, cache_dir, deconv_model_path, denoise_model_path, home_tilde, spcc_db_dir,
};
use crate::starnet::{check_gatekeeper, detect, resolve_starnet_dir};

#[derive(Debug, Clone, serde::Serialize)]
pub struct CheckResult {
    pub name: String,
    pub status: String, // OK | WARN | FAIL
    pub detail: String,
    pub fix: Option<String>,
}

pub fn run_doctor(starnet_dir: Option<&str>, json_out: bool) -> i32 {
    let mut results = Vec::new();

    // 1. System
    results.push(CheckResult {
        name: "system".into(),
        status: "OK".into(),
        detail: format!(
            "darkroom {} ({} {}, pure Rust — no Python, Siril, or GraXpert CLI required)",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH
        ),
        fix: None,
    });

    // 2. GPU stacking (wgpu)
    match probe_gpu() {
        Some((name, backend)) => results.push(CheckResult {
            name: "gpu (stack)".into(),
            status: "OK".into(),
            detail: format!("wgpu {backend} ({name})"),
            fix: None,
        }),
        None => results.push(CheckResult {
            name: "gpu (stack)".into(),
            status: "WARN".into(),
            detail: "no hardware GPU adapter found via wgpu; stacking will use Rayon multi-core CPU".into(),
            fix: None,
        }),
    }

    // 3. ONNX Runtime EP
    let (status, detail, fix) = match crate::onnx::registered_provider() {
        Ok(ep) => {
            let fallback = (cfg!(feature = "cuda") && ep != "CUDA")
                || (cfg!(any(target_os = "macos", target_os = "windows")) && ep == "CPU");
            let fix = fallback.then(|| if cfg!(feature = "cuda") {
                "Check CUDA 12, cuDNN 9 and the ONNX provider libraries.".into()
            } else {
                "Check the GPU driver and runtime libraries.".into()
            });
            (if fallback { "WARN" } else { "OK" },
             format!("{ep} registered (ort; individual models may fall back)"), fix)
        }
        Err(e) => ("FAIL", e.to_string(), Some("Check ONNX Runtime installation.".into())),
    };
    results.push(CheckResult {
        name: "onnx runtime".into(), status: status.into(), detail, fix,
    });

    // 4. AI models
    for (label, path, spec, required, cmd) in [
        ("bge model", bge_model_path(), &SPEC_BGE, true, "darkroom fetch-models --bge"),
        ("denoise model", denoise_model_path(), &SPEC_DENOISE, true, "darkroom fetch-models"),
        ("deconv model", deconv_model_path(), &SPEC_DECONV, false, "darkroom fetch-models --deconv"),
    ] {
        match model_problem(&path, spec, false) {
            None => results.push(CheckResult {
                name: label.into(),
                status: "OK".into(),
                detail: format!("v{} ({})", spec.version, home_tilde(&path)),
                fix: None,
            }),
            Some(prob) => results.push(CheckResult {
                name: label.into(),
                status: if required { "WARN" } else { "OK" }.into(),
                detail: if required {
                    format!("{prob} (auto-downloads on first use)")
                } else {
                    "not downloaded (optional; only needed when [deconv] strength > 0)".into()
                },
                fix: Some(format!("run `{cmd}`")),
            }),
        }
    }

    // 5. SPCC database
    let db = spcc_db_dir();
    if db.join("osc_sensors").is_dir() && db.join("wb_refs").is_dir() {
        results.push(CheckResult {
            name: "spcc database".into(),
            status: "OK".into(),
            detail: home_tilde(&db),
            fix: None,
        });
    } else {
        results.push(CheckResult {
            name: "spcc database".into(),
            status: "WARN".into(),
            detail: "not cached yet (auto-downloads on first `darkroom color`)".into(),
            fix: Some("run `darkroom fetch-models`".into()),
        });
    }

    // 6. Gaia XP local catalogue
    let store = Store::new(None);
    let (cov, files, bytes) = store.status();
    results.push(CheckResult {
        name: "gaia xp store".into(),
        status: "OK".into(),
        detail: format!(
            "{cov} HEALPix level-8 pixels across {files} chunk(s) ({:.1} MB) in {}",
            bytes as f64 / 1e6,
            home_tilde(&store.root)
        ),
        fix: None,
    });

    // 7. StarNet (optional)
    match resolve_starnet_dir(starnet_dir) {
        Ok(dir) => {
            if let Some(b) = detect(&dir) {
                let gk = check_gatekeeper(&b);
                if let Some(prob) = gk.problem {
                    results.push(CheckResult {
                        name: "starnet".into(),
                        status: "FAIL".into(),
                        detail: format!("{}: {prob}", b.label()),
                        fix: gk.fix,
                    });
                } else {
                    results.push(CheckResult {
                        name: "starnet".into(),
                        status: "OK".into(),
                        detail: format!("{} in {}", b.label(), home_tilde(&dir)),
                        fix: None,
                    });
                }
            }
        }
        Err(_) => {
            results.push(CheckResult {
                name: "starnet".into(),
                status: "WARN".into(),
                detail: "not installed (optional; needed for [finish] stars = \"reduce\")".into(),
                fix: Some("run `darkroom get-starnet` or set DARKROOM_STARNET_DIR".into()),
            });
        }
    }

    // 8. Cache dir
    let cdir = cache_dir();
    results.push(CheckResult {
        name: "cache dir".into(),
        status: "OK".into(),
        detail: home_tilde(&cdir),
        fix: None,
    });

    if json_out {
        println!("{}", serde_json::to_string_pretty(&results).unwrap());
    } else {
        for r in &results {
            println!("[{:4}] {:<15} {}", r.status, r.name, r.detail);
            if let Some(ref f) = r.fix {
                if r.status != "OK" {
                    println!("       fix: {f}");
                }
            }
        }
    }
    let _ = Path::new("");
    if results.iter().any(|r| r.status == "FAIL") {
        1
    } else {
        0
    }
}

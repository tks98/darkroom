use darkroom::{color, gpu, models, paths, starnet};
use serde_json::json;
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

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
    let star = match starnet::resolve_starnet_dir(None)
        .ok()
        .and_then(|dir| starnet::detect(&dir))
    {
        Some(backend) if starnet::require_runnable(&backend).is_ok() => "ready",
        Some(_) => "blocked",
        None => "missing",
    };
    let gpu = gpu::probe_gpu().map(|(name, backend)| format!("{name} · {backend}"));
    let provider = darkroom::onnx::registered_provider().ok();
    let bge = paths::bge_model_path();
    let denoise = paths::denoise_model_path();
    println!(
        "@scan {}",
        json!({
            "gpu":gpu, "runtime":provider.is_some(), "provider":provider, "star":star,
            "files":[
                {"id":"bge", "state":model(&bge,&models::SPEC_BGE), "bytes":models::BGE_BYTES, "path":bge},
                {"id":"denoise", "state":model(&denoise,&models::SPEC_DENOISE), "bytes":models::DENOISE_BYTES, "path":denoise},
                {"id":"color", "state":status(&db,color::check_seestar_database(&db).is_ok()), "bytes":0, "path":db},
            ]
        })
    );
    Ok(())
}

fn download(path: &Path, spec: &models::ModelSpec, stop: Option<&AtomicBool>) -> Result<()> {
    if path.is_symlink() || path.is_dir() {
        return Err("Choose a regular file for the model.".into());
    }
    models::ensure_model_cancellable(
        path,
        spec,
        |_| {},
        |pct| {
            // Parent shutdown may also close stdout. Let the installer unwind.
            let _ = writeln!(std::io::stdout(), "@stage {pct}");
        },
        stop,
    )?;
    Ok(())
}

// Opt in only for clients that hold stdin open for the entire job. EOF also
// covers a client crash. Give active writes time to unwind, then bound a stuck
// DNS lookup, TLS handshake, hardware probe or best-effort licence request.
fn watch_stdin() -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let signal = stop.clone();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read(&mut [0]);
        signal.store(true, Ordering::Release);
        std::thread::sleep(std::time::Duration::from_secs(3));
        std::process::exit(1);
    });
    stop
}

pub fn execute(action: Option<&str>, watch: bool) -> Result<()> {
    let stop = watch.then(watch_stdin);
    let stop = stop.as_deref();
    match action {
        Some("check") => check(),
        Some("bge") => download(&paths::bge_model_path(), &models::SPEC_BGE, stop),
        Some("denoise") => download(&paths::denoise_model_path(), &models::SPEC_DENOISE, stop),
        Some("color") => {
            let db = paths::spcc_db_dir();
            if fs::symlink_metadata(&db).is_err() {
                models::ensure_spcc_db_cancellable(|_| {}, stop)?;
            }
            color::check_seestar_database(&db)?;
            Ok(())
        }
        _ => Err("Unknown setup action.".into()),
    }
}

#[test]
fn setup_eof_signals_cancellation_and_bounds_a_stalled_helper() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    const CHILD: &str = "DARKROOM_TEST_STALLED_SETUP";
    if std::env::var_os(CHILD).is_some() {
        let stop = watch_stdin();
        while !stop.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(10));
        }
        eprintln!("installer received cancellation");
        // Simulate a blocked handshake that cannot see the cancellation flag.
        std::thread::sleep(Duration::from_secs(30));
        return;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "setup::setup_eof_signals_cancellation_and_bounds_a_stalled_helper",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdin.take());
    let deadline = Instant::now() + Duration::from_secs(8);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("setup did not stop after EOF");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("installer received cancellation"));
}

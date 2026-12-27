// Public CLI and MCP contract on every desktop CI platform. Synthetic pixels only.
use darkroom::{
    experiment::KEYS,
    image_io::{write_tiff_u16_rgb, RgbImage},
    models::sha256_file,
};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("darkroom agent Ω {}", rand::random::<u64>()));
        fs::create_dir(&root).unwrap();
        let path = root.join("base.tif");
        write_tiff_u16_rgb(&path, &RgbImage::new(48, 48, vec![0.16; 48 * 48 * 3])).unwrap();
        let settings = KEYS
            .into_iter()
            .map(|k| (k.to_string(), json!(0)))
            .collect::<serde_json::Map<_, _>>();
        let manifest = json!({"version":1,"parent":"a".repeat(64),"settings":settings,"crop":[4,3,35,37],"sha256":sha256_file(&path).unwrap()});
        fs::write(root.join("session.json"), manifest.to_string()).unwrap();
        Self(root)
    }
    fn run(&self, mode: &str, args: &[&str], data: &str) -> std::process::Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_darkroom"))
            .current_dir(&self.0)
            .arg(mode)
            .args(["--session", "."])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(data.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }
    fn rpc(&self, args: &[&str], calls: &[Value]) -> Vec<Value> {
        let mut input=String::from("{\"jsonrpc\":\"2.0\",\"id\":0,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-11-25\"}}\n{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n");
        for (i, params) in calls.iter().enumerate() {
            let msg = json!({"jsonrpc":"2.0","id":i+1,"method":"tools/call","params":params});
            input.push_str(&format!("{msg}\n"));
        }
        let output = self.run("mcp", args, &input);
        assert!(output.status.success(), "{:?}", output.stderr);
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(!stdout.contains(self.0.to_str().unwrap()));
        let replies: Vec<Value> = stdout
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect();
        assert_eq!(replies.len(), calls.len() + 1);
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-11-25");
        replies
    }
}

#[test]
fn compare_recover_and_restrict_images() {
    let f = Fixture::new();
    let batch = json!({"name":"darkroom_experiment","arguments":{"variants":[{"skyLight":0.4},{"skyLight":-0.4}]}});
    let replies = f.rpc(
        &[],
        &[
            json!({"name":"darkroom_preview","arguments":{"crop":[34,0,2,2]}}),
            json!({"name":"darkroom_preview","arguments":{"settings":{"showMask":1}}}),
            json!({"name":"darkroom_preview","arguments":{"settings":{"subjectLight":1.1}}}),
            json!({"name":"darkroom_preview","arguments":{"path":"other.tif"}}),
            batch.clone(),
        ],
    );
    for reply in &replies[1..5] {
        assert_eq!(reply["result"]["isError"], true)
    }
    let result = &replies[5]["result"];
    assert_eq!(result["structuredContent"]["dimensions"], json!([35, 37]));
    assert_eq!(result["content"].as_array().unwrap().len(), 4);
    assert!(result["content"][1]["data"]
        .as_str()
        .unwrap()
        .starts_with("/9j/"));
    let medians: Vec<_> = result["structuredContent"]["renders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["metrics"]["median"].as_f64().unwrap())
        .collect();
    assert!(medians[1] > medians[0] && medians[0] > medians[2]);
    let analysis = f.rpc(&["--metrics-only"], &[json!({"name":"darkroom_analyze"})]);
    let guide = &analysis[1]["result"]["structuredContent"]["renders"][0];
    assert_eq!(guide["regions"]["Highlights"], json!([0, 2, 35, 35]));
    assert_eq!(guide["treatments"], json!({}));
    assert!(guide["metrics"]["median"].is_number());
    assert!(!analysis[1].to_string().contains("image/jpeg"));
    let restricted = f.rpc(
        &["--metrics-only"],
        &[
            batch,
            json!({"name":"darkroom_preview"}),
            json!({"name":"darkroom_propose"}),
        ],
    );
    assert!(!restricted[1].to_string().contains("image/jpeg"));
    for r in &restricted[2..] {
        assert_eq!(r["error"]["code"], -32602)
    }
}

#[test]
fn verify_snapshot_and_never_replace_a_proposal() {
    let f = Fixture::new();
    let dest = f.0.join("candidate.json");
    let revision = sha256_file(&f.0.join("session.json")).unwrap();
    let args = ["--proposal", "candidate.json"];
    let request = |rev: &str| {
        json!({"name":"darkroom_propose","arguments":{"revision":rev,"settings":{"skyColor":-0.2},"name":"Quiet sky"}}).to_string()
    };
    assert!(!f.run("agent", &args, &request("stale")).status.success());
    assert!(!dest.exists());
    assert!(f.run("agent", &args, &request(&revision)).status.success());
    let saved = fs::read(&dest).unwrap();
    assert!(!f.run("agent", &args, &request(&revision)).status.success());
    assert_eq!(fs::read(&dest).unwrap(), saved);
    fs::write(f.0.join("base.tif"), b"truncated").unwrap();
    assert!(!f
        .run("agent", &[], r#"{"name":"darkroom_project"}"#)
        .status
        .success());
}

#[test]
fn shared_projects_are_opt_in_and_revocable() {
    use std::io::{BufRead, BufReader};
    let f = Fixture::new();
    let id = "b".repeat(64);
    let dir = f.0.join(&id);
    fs::create_dir(&dir).unwrap();
    for file in ["base.tif", "session.json"] {
        fs::copy(f.0.join(file), dir.join(file)).unwrap();
    }
    let revision = sha256_file(&dir.join("session.json")).unwrap();
    let marker = dir.join("access.json");
    let mut child = Command::new(env!("CARGO_BIN_EXE_darkroom"))
        .args(["mcp", "--library"])
        .arg(&f.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    writeln!(input,"{}",json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}})).unwrap();
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    writeln!(
        input,
        "{}",
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .unwrap();
    let mut call = |name: &str, args: Value| {
        writeln!(input,"{}",json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":name,"arguments":args}})).unwrap();
        line.clear();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    };
    assert_eq!(
        call("darkroom_list_projects", json!({}))["result"]["structuredContent"]["projects"],
        json!([])
    );
    fs::write(
        &marker,
        json!({"title":"Test","revision":revision}).to_string(),
    )
    .unwrap();
    assert_eq!(
        call("darkroom_list_projects", json!({}))["result"]["structuredContent"]["projects"][0]
            ["project"],
        id
    );
    assert_eq!(
        call("darkroom_project", json!({"project":"../"}))["result"]["isError"],
        true
    );
    assert_eq!(
        call("darkroom_project", json!({"project":id}))["result"]["structuredContent"]
            ["canPropose"],
        false
    );
    let batch = json!({"project":id,"variants":[{"skyLight":0.2}],"inspect":true});
    let sheets = call("darkroom_experiment", batch.clone());
    assert_eq!(sheets["result"]["content"].as_array().unwrap().len(), 3);
    assert!(sheets["result"]["structuredContent"]["regions"]["quiet"].is_array());
    let start = call("darkroom_start_experiment", batch.clone());
    let job = &start["result"]["structuredContent"]["job"];
    assert!(job.is_string());
    let cancel = call("darkroom_job", json!({"job":job,"action":"cancel"}));
    assert_eq!(cancel["result"]["structuredContent"]["state"], "cancelled");
    let start = call("darkroom_start_experiment", batch.clone());
    let job = &start["result"]["structuredContent"]["job"];
    fs::remove_file(marker).unwrap();
    assert_eq!(
        call("darkroom_job", json!({"job":job,"action":"status"}))["result"]["isError"],
        true
    );
    assert_eq!(
        call("darkroom_project", json!({"project":id}))["result"]["isError"],
        true
    );
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[test]
fn process_one_source_and_export_without_changing_original() {
    use std::io::{BufRead, BufReader};
    let f = Fixture::new();
    let source = f.0.join("base.tif");
    let original = fs::read(&source).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_darkroom"))
        .current_dir(&f.0)
        .args(["mcp", "--source", "base.tif", "--output", "new project"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut writer = child.stdin.take().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap()).lines();
    writeln!(writer, "{}", json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25"}})).unwrap();
    assert!(reader.next().unwrap().unwrap().contains("protocolVersion"));
    writeln!(
        writer,
        "{}",
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .unwrap();
    let mut call = |name: &str, args: Value| -> Value {
        writeln!(writer,"{}",json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}})).unwrap();
        let line = reader.next().unwrap().unwrap();
        assert!(!line.contains("base.tif") && !line.contains("darkroom agent"));
        serde_json::from_str::<Value>(&line).unwrap()["result"].clone()
    };
    assert_eq!(
        call("darkroom_inspect_source", json!({"path":"other"}))["isError"],
        true
    );
    let scan = call("darkroom_inspect_source", json!({}))["structuredContent"].clone();
    assert_eq!(scan["imageFormat"], "TIFF");
    let digest = scan["digest"].as_str().unwrap();
    for invalid in [
        json!({"digest":digest}),
        json!({"digest":"stale","image_mode":"display"}),
    ] {
        assert_eq!(call("darkroom_process", invalid)["isError"], true);
    }
    let project = f.0.join("new project");
    assert!(!project.exists());
    assert_eq!(
        call(
            "darkroom_process",
            json!({"digest":digest,"image_mode":"display"})
        )["structuredContent"]["state"],
        "running"
    );
    let poll = json!({"action":"status"});
    for _ in 0..500 {
        let reply = call("darkroom_processing", poll.clone());
        if reply["structuredContent"]["state"] != "running" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(
        call("darkroom_processing", poll)["structuredContent"]["state"],
        "complete"
    );
    assert_eq!(
        call(
            "darkroom_export",
            json!({"format":"tiff","path":"base.tif"})
        )["isError"],
        true
    );
    assert_eq!(call("darkroom_sky", json!({}))["isError"], true);
    let export = call("darkroom_export", json!({"format":"tiff"}));
    assert_eq!(
        fs::read(project.join(export["structuredContent"]["file"].as_str().unwrap())).unwrap(),
        original
    );
    assert_eq!(fs::read(&source).unwrap(), original);
    assert!(!project.join("stack.fit").exists());
    drop(writer);
    assert!(child.wait().unwrap().success());
}

#[test]
fn integer_fits_display_keeps_brightness_and_orients_planes() {
    let f = Fixture::new();
    let src = f.0.join("rgb.fit");
    let mut data = Vec::new();
    for (key, value) in [
        ("SIMPLE", "T"),
        ("BITPIX", "16"),
        ("NAXIS", "3"),
        ("NAXIS1", "32"),
        ("NAXIS2", "32"),
        ("NAXIS3", "3"),
        ("BZERO", "32768"),
    ] {
        data.extend(format!("{:<80}", format!("{key:<8}= {value:>20}")).as_bytes());
    }
    data.extend(b"END");
    data.resize(2880, b' ');
    for channel in 0..3 {
        for i in 0..1024 {
            let value: i16 = if i < 512 && channel == 0 {
                32767
            } else {
                -32768
            };
            data.extend(value.to_be_bytes());
        }
    }
    data.resize(data.len().div_ceil(2880) * 2880, 0);
    fs::write(&src, data).unwrap();
    let output = f.0.join("display");
    let mut child = Command::new(env!("CARGO_BIN_EXE_darkroom"))
        .arg("import-worker")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    write!(
        child.stdin.take().unwrap(),
        "{}",
        json!({"subs":src,"work":output,"image_mode":"display","digest":sha256_file(&src).unwrap()})
    )
    .unwrap();
    assert!(child.wait().unwrap().success());
    let img = darkroom::image_io::read_tiff_rgb(&output.join("final.tif")).unwrap();
    assert_eq!(&img.data[..3], &[0., 0., 0.]);
    assert_eq!(&img.data[img.data.len() - 3..], &[1., 0., 0.]);
}

#[test]
fn detail_accepts_legacy_snapshots_and_rejects_invalid_strength() {
    let f = Fixture::new();
    let path = f.0.join("session.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    manifest["settings"]
        .as_object_mut()
        .unwrap()
        .remove("subjectDetail");
    fs::write(path, manifest.to_string()).unwrap();
    let calls = [0., 0.45, -0.35, 1.01].map(|amount|
        json!({"name":"darkroom_analyze","arguments":{"settings":{"subjectDetail":amount}}}));
    let replies = f.rpc(&[], &calls);
    for (reply, value) in replies[1..4].iter().zip([0., 0.45, -0.35]) {
        assert_eq!(
            reply["result"]["structuredContent"]["renders"][0]["settings"]["subjectDetail"],
            value
        );
    }
    assert_eq!(replies[4]["result"]["isError"], true);
}

#[test]
fn beta3_single_image_finish_is_verified_even_after_restart() {
    let f = Fixture::new();
    let src = f.0.join("base.tif");
    let digest = sha256_file(&src).unwrap();
    for mode in ["display", "stretch"] {
        let work = f.0.join(mode);
        let process = |resume| {
            let mut child = Command::new(env!("CARGO_BIN_EXE_darkroom")).arg("import-worker")
                .stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
            write!(child.stdin.take().unwrap(), "{}", json!({
                "subs":src,"work":work,"image_mode":mode,"digest":digest,
                "recovery_id":"fixture","resume":resume
            })).unwrap();
            assert!(child.wait().unwrap().success());
        };
        process(false);
        darkroom::finals::validate(&work).unwrap();
        let jpg = work.join("final.jpg");
        let original = fs::read(&jpg).unwrap();
        darkroom::image_io::write_jpeg_rgb(&jpg, &RgbImage::new(48,48,vec![0.8;48*48*3]),95).unwrap();
        assert!(darkroom::finals::validate(&work).is_err(), "unrelated JPEG accepted");
        darkroom::pipeline::forget_params(&work, "finish").unwrap();
        assert!(darkroom::finals::validate(&work).is_err());
        process(true);
        darkroom::finals::validate(&work).unwrap();
        assert_eq!(fs::read(&jpg).unwrap(), original);
        let tif = work.join("final.tif");
        let mut bytes = fs::read(&tif).unwrap();
        bytes[100] ^= 1;
        fs::write(tif, bytes).unwrap();
        assert!(darkroom::finals::validate(&work).is_err());
    }
    assert_eq!(sha256_file(&src).unwrap(), digest);
}

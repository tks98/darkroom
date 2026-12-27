use super::*;
struct Project(PathBuf);
impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Project {
    fn new() -> Self {
        let dir =
            std::env::temp_dir().join(format!("editor test α-{:016x}", rand::random::<u64>()));
        let work = dir.join("project");
        fs::create_dir_all(&work).unwrap();
        let image = RgbImage::new(
            96,
            80,
            (0..96 * 80 * 3).map(|i| (i % 239) as f32 / 239.).collect(),
        );
        fs::write(work.join("darkroom.toml"), "[finish]\nstars = \"keep\"\n").unwrap();
        for f in ["final.tif", "stretched.tif"] {
            image_io::write_tiff_u16_rgb(&work.join(f), &image).unwrap();
        }
        image_io::write_jpeg_rgb(&work.join("final.jpg"), &image, 95).unwrap();
        Self(dir)
    }
    fn run(&self, mut args: Value) -> Result<Value> {
        args["work"] = json!(self.0.join("project"));
        process(serde_json::from_value(args)?, &self.0.join("versions"))
    }
}
#[test]
fn all_looks_and_masks_render_and_comparisons_keep_framing() {
    let p = Project::new();
    let open = p.run(json!({"op":"open"})).unwrap();
    let rev = &open["revision"];
    assert_eq!(open["schema"], 1);
    assert_eq!(open["presets"].as_object().unwrap().len(), 5);
    let preview = |edits: Value, mask: u8, before: bool| {
        p.run(json!({"op":"preview","revision":rev,"edits":edits,"before":before,"mask":mask}))
            .unwrap()
    };
    let gallery = p.run(json!({"op":"looks","revision":rev})).unwrap();
    for key in LOOKS {
        assert!(gallery["thumbnails"][key].is_string());
        preview(open["presets"][key].clone(), 0, false);
    }
    let edits = json!({"trimLeft":25,"trimBottom":10,"curveRed1":0.4,"subjectLight":0.5});
    let before = preview(edits.clone(), 0, true);
    assert_eq!(before["width"], 72);
    assert_eq!(before["height"], 72);
    assert_eq!(
        before["jpeg"],
        preview(json!({"trimLeft":25,"trimBottom":10}), 0, false)["jpeg"]
    );
    assert!(p.run(json!({"op":"guide","revision":rev})).unwrap()["suggestions"].is_array());
    assert_ne!(before["jpeg"], preview(edits.clone(), 0, false)["jpeg"]);
    for mask in 1..=4 {
        preview(edits.clone(), mask, false);
    }
}
#[test]
fn history_only_tracks_edits_and_forks_after_undo() {
    let p = Project::new();
    let open = p.run(json!({"op":"open"})).unwrap();
    let preview = |edits: Value, step: i8, history: Value| {
        p.run(json!({"op":"preview","revision":open["revision"],"edits":edits,"step":step,"history":history})).unwrap()
    };
    let first = preview(json!({"mid":0.3}), 0, json!({"entries":[],"cursor":0}));
    let second = preview(json!({"mid":0.4}), 0, first["history"].clone());
    let undo = preview(json!({}), -1, second["history"].clone());
    assert_eq!(undo["jpeg"], first["jpeg"]);
    assert_eq!(undo["canRedo"], true);
    let redo = preview(json!({}), 1, undo["history"].clone());
    assert_eq!(redo["jpeg"], second["jpeg"]);
    let branch = preview(json!({"mid":0.6}), 0, undo["history"].clone());
    assert_eq!(branch["canRedo"], false);
}

#[test]
fn immutable_versions_and_no_clobber_exports() {
    let p = Project::new();
    let open = p.run(json!({"op":"open"})).unwrap();
    let rev = &open["revision"];
    let edit = json!({"trimRight":25.0,"skyColor":-0.5});
    for name in ["First", "Second"] {
        p.run(json!({"op":"save","revision":rev,"edits":edit,"name":name}))
            .unwrap();
    }
    let again = p.run(json!({"op":"open"})).unwrap();
    assert_eq!(again["versions"].as_array().unwrap().len(), 2);
    assert_eq!(again["versions"][0]["edits"], edit);
    for ext in ["jpg", "tif"] {
        let path = p.0.join(format!("edit.{ext}"));
        let args = json!({"op":"export","revision":rev,"edits":edit,"destination":path});
        p.run(args.clone()).unwrap();
        assert_eq!(image::image_dimensions(&path).unwrap(), (72, 80));
        let bytes = fs::read(&path).unwrap();
        assert!(p.run(args).is_err());
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
    assert_eq!(&again["revision"], rev);
    assert_eq!(p.run(json!({"op":"open"})).unwrap(), again);
    assert_eq!(fs::read_dir(p.0.join("project")).unwrap().count(), 4);
}
#[test]
fn invalid_recipes_and_stale_projects_fail_closed() {
    let p = Project::new();
    let rev = p.run(json!({"op":"open"})).unwrap()["revision"].clone();
    for edits in [
        json!({"unknown":0}),
        json!({"maskMode":0.5}),
        json!({"trimLeft":55,"trimRight":45}),
        json!({"sat":42}),
    ] {
        assert!(p
            .run(json!({"op":"preview","revision":rev,"edits":edits}))
            .is_err());
    }
    for flag in [json!({"before":true}), json!({"mask":2})] {
        let mut data = json!({"op":"save","revision":rev,"name":"bad"});
        data.as_object_mut()
            .unwrap()
            .extend(flag.as_object().unwrap().clone());
        assert!(p.run(data).is_err());
    }
    fs::remove_file(p.0.join("project/stretched.tif")).unwrap();
    assert!(p
        .run(json!({"op":"save","revision":rev,"name":"stale"}))
        .is_err());
    let limited = p.run(json!({"op":"open"})).unwrap();
    assert_eq!(limited["presets"], json!({}));
    assert!(!p.0.join("versions").exists());
}

#[test]
fn canvas_modes_never_change_the_recipe_or_export_overlays() {
    let p = Project::new();
    let id = p.run(json!({"op":"open"})).unwrap()["revision"].clone();
    let q = json!({"op":"preview","revision":id,"edits":{"trimLeft":25.0,"mid":0.36}});
    let mut c = q.clone();
    c["canvas"] = json!("crop");
    let full = p.run(c.clone()).unwrap();
    assert_eq!(full["width"], 96);
    assert_eq!(full["edits"], q["edits"]);
    c["canvas"] = json!("compare");
    let split = p.run(c.clone()).unwrap();
    assert_eq!(split["width"], 72);
    let mut before = q.clone();
    before["before"] = json!(true);
    assert_eq!(split["comparison"], p.run(before).unwrap()["jpeg"]);
    assert_eq!(split["jpeg"], p.run(q.clone()).unwrap()["jpeg"]);
    assert!(!split["histogram"].as_str().unwrap().is_empty());
    c["reference"] = json!({"mid":0.36,"trimLeft":75.0});
    assert_eq!(p.run(c.clone()).unwrap()["comparison"], split["jpeg"]);
    c["op"] = json!("save");
    c["name"] = json!("overlay");
    assert!(p.run(c).is_err());
}

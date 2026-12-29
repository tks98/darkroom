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
fn undo_discards_a_rejected_draft_before_moving_the_cursor() {
    let p = Project::new();
    let open = p.run(json!({"op":"open"})).unwrap();
    let request = |edits: Value, step: i8, history: &Value, restore: bool| {
        p.run(
            json!({"op":"preview","revision":open["revision"],"edits":edits,
                     "step":step,"history":history,"restore":restore}),
        )
    };
    let bad = json!({"trimLeft":60,"trimRight":50});
    let empty = json!({"entries":[],"cursor":0});
    assert!(request(bad.clone(), 0, &empty, false).is_err());
    let start = request(bad.clone(), -1, &empty, true).unwrap();
    assert_eq!(start["width"], 96);
    assert_eq!(start["canUndo"], false);
    let good = request(json!({"trimLeft":60}), 0, &start["history"], false).unwrap();
    assert!(request(bad.clone(), 0, &good["history"], false).is_err());
    let restored = request(bad, -1, &good["history"], false).unwrap();
    assert_eq!(restored["width"], 38);
    assert_eq!(restored["history"], good["history"]);
    assert_eq!(restored["canRedo"], false);
    // A failed decode can also leave individually valid sliders on screen.
    let retry = request(json!({"trimLeft":55}), -1, &good["history"], true).unwrap();
    assert_eq!(retry["jpeg"], good["jpeg"]);
    let undo = request(restored["edits"].clone(), -1, &restored["history"], false).unwrap();
    assert_eq!(undo["width"], 96);
    let redo = request(undo["edits"].clone(), 1, &undo["history"], false).unwrap();
    assert_eq!(redo["jpeg"], good["jpeg"]);
    let refined = request(
        json!({"trimLeft":60,"trimRight":10}),
        0,
        &good["history"],
        false,
    )
    .unwrap();
    assert_eq!(refined["width"], 28);
    assert_eq!(refined["history"]["entries"].as_array().unwrap().len(), 3);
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
        let args =
            json!({"op":"export","format":ext,"revision":rev,"edits":edit,"destination":path});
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
fn a_gallery_rejects_source_replacement_even_with_unchanged_timestamps() {
    let p = Project::new();
    let work = p.0.join("project");
    let path = work.join("stretched.tif");
    let original = path.metadata().unwrap().modified().unwrap();
    let (_, mut sources) = revision(&work, &Controls::new()).unwrap();
    let params = finish::FinishParams {
        stars: "keep".into(),
        ..Default::default()
    };
    sources.finish(&work, &params).unwrap();
    sources.verify(&work).unwrap();
    let mut bytes = fs::read(&path).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&path, bytes).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(original)
        .unwrap();
    assert!(sources.verify(&work).is_err());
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

#[test]
fn both_exports_honour_the_requested_format_and_never_overwrite() {
    let p = Project::new();
    let work = p.0.join("project");
    let revision = p.run(json!({"op":"open"})).unwrap()["revision"].clone();
    for edited in [false, true] {
        let export = |name: &str, format: Option<&str>| -> Result<Value> {
            let mut request = json!({"work":work,"destination":p.0.join(name)});
            if let Some(format) = format {
                request["format"] = json!(format);
            }
            if edited {
                request["op"] = json!("export");
                request["revision"] = revision.clone();
                request["edits"] = json!({"trimRight":25});
                p.run(request)
            } else {
                export_final(serde_json::from_value(request)?)
            }
        };
        assert!(export("missing.jpg", None).is_err());
        assert!(export("wrong.jpg", Some("tiff")).is_err());
        assert!(export("wrong.tif", Some("jpeg")).is_err());
        assert!(export("wrong.png", Some("jpeg")).is_err());
        for name in ["missing.jpg", "wrong.jpg", "wrong.tif", "wrong.png"] {
            assert!(!p.0.join(name).exists());
        }
        let stem = if edited { "edited" } else { "original" };
        for (format, ext, colour) in [
            ("jpeg", "jpg", image::ColorType::Rgb8),
            ("tiff", "tif", image::ColorType::Rgb16),
        ] {
            for name in [stem.to_owned(), format!("{stem}.{}", format.to_uppercase())] {
                let expected = p.0.join(if name == stem {
                    format!("{stem}.{ext}")
                } else {
                    name.clone()
                });
                assert_eq!(
                    export(&name, Some(format)).unwrap()["saved"],
                    json!(expected)
                );
                let data = fs::read(&expected).unwrap();
                let image = image::load_from_memory(&data).unwrap();
                assert_eq!(image.color(), colour);
                assert_eq!(image.width(), if edited { 72 } else { 96 });
                if !edited {
                    assert_eq!(data, fs::read(work.join(format!("final.{ext}"))).unwrap());
                }
                assert!(export(&name, Some(format)).is_err());
                assert_eq!(fs::read(expected).unwrap(), data);
            }
        }
    }
}

#[test]
fn sharing_a_tagged_legacy_pair_removes_metadata_without_recompressing() {
    let p = Project::new();
    let work = p.0.join("project");
    let source = work.join("final.jpg");
    let clean = fs::read(&source).unwrap();
    let mut tagged = clean[..2].to_vec();
    for (marker, payload) in [
        (0xe1, b"Exif\0\0private site".as_slice()),
        (0xe1, b"http://ns.adobe.com/xap/1.0/\0private location"),
        (0xe2, b"ICC_PROFILE\0\x01\x01private profile"),
        (0xed, b"Photoshop 3.0\0private data"),
        (0xfe, b"private comment"),
    ] {
        tagged.extend([0xff, marker]);
        tagged.extend(((payload.len() + 2) as u16).to_be_bytes());
        tagged.extend(payload);
    }
    tagged.extend(&clean[2..]);
    fs::write(&source, &tagged).unwrap();
    let tiff = work.join("final.tif");
    {
        use tiff::encoder::{colortype::RGB16, TiffEncoder};
        let mut writer = TiffEncoder::new(fs::File::create(&tiff).unwrap()).unwrap();
        let mut image = writer.new_image::<RGB16>(96, 80).unwrap();
        image
            .encoder()
            .write_tag(tiff::tags::Tag::Artist, "private owner")
            .unwrap();
        image.write_data(&vec![1111; 96 * 80 * 3]).unwrap();
    }
    let hashes = || finals::fingerprints(&work, &["final.jpg", "final.tif"]).unwrap();
    let before = hashes();
    let dest = p.0.join("share.jpg");
    let args = json!({"work":work,"destination":dest,"format":"jpg"});
    export_final(serde_json::from_value(args.clone()).unwrap()).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), clean);
    let private = p.0.join("editing.tif");
    let copy = json!({"work":work,"destination":private,"format":"tif"});
    export_final(serde_json::from_value(copy).unwrap()).unwrap();
    assert_eq!(fs::read(&private).unwrap(), fs::read(&tiff).unwrap());
    let revision = p.run(json!({"op":"open"})).unwrap()["revision"].clone();
    for ext in ["jpg", "tif"] {
        let dest = p.0.join(format!("edited.{ext}"));
        p.run(json!({"op":"export","revision":revision,"format":ext,"destination":dest}))
            .unwrap();
        assert!(!fs::read(dest).unwrap().windows(7).any(|w| w == b"private"));
    }
    assert_eq!(hashes(), before);
    fs::create_dir(work.join("logs")).unwrap();
    fs::write(
        work.join("logs/finish.params.json"),
        br#"{"incomplete":true}"#,
    )
    .unwrap();
    fs::remove_file(&dest).unwrap();
    assert!(export_final(serde_json::from_value(args).unwrap()).is_err());
    assert!(!dest.exists());
    assert_eq!(hashes(), before);
}

#[test]
fn a_concurrent_export_wins_the_name_collision() {
    let p = Project::new();
    let dest = p.0.join("concurrent.jpg");
    let result = publish(&dest, |tmp| {
        fs::write(tmp, b"new image")?;
        fs::write(&dest, b"other export")?;
        Ok(())
    });
    assert!(result.is_err());
    assert_eq!(fs::read(dest).unwrap(), b"other export");
}

#[cfg(unix)]
#[test]
fn project_export_rejects_replacement_during_verification() {
    let p = Project::new();
    let work = p.0.join("project");
    let dest = p.0.join("copy.tif");
    let args = json!({"work":work,"destination":dest,"format":"tif"});
    let result = export::export_checked(serde_json::from_value(args).unwrap(), |work| {
        finals::validate(work)?;
        fs::rename(work.join("stretched.tif"), work.join("final.tif"))?;
        Ok(())
    });
    assert!(result.unwrap_err().to_string().contains("changed"));
    assert!(!dest.exists());
}

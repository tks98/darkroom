//! Inspect an interrupted import without opening its originals or changing its library entry.
use super::*;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// A session may report success only after checking the committed pair while
/// it still owns the writer lock. The pipeline has already checked the inputs
/// and either run finish or validated its reuse for this recipe.
pub(super) fn verify_finish(work: &Path) -> Result<Value> {
    let record: Value = serde_json::from_slice(&fs::read(work.join("logs/finish.params.json"))?)?;
    if record["stage"] != "finish" || !record["finals"].is_object() {
        return Err("No verified finish is available for this import.".into());
    }
    crate::finals::check(work, &record)?;
    Ok(record)
}

/// A valid pair can belong to an earlier attempt. Never infer that this
/// attempt succeeded, clear Resume, or attach editable history to this image.
pub fn recovery_preview(request: Value) -> Result<Vec<u8>> {
    let q: Request = serde_json::from_value(request)?;
    let dir = q.work.ok_or("Missing project folder.")?;
    if !dir.is_absolute() || dir.is_symlink() {
        return Err("Choose the original project folder.".into());
    }
    let work = dir.canonicalize()?;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let _lock = lock_project(&work)?;
    #[cfg(windows)]
    let _lock = {
        // A Windows import creates the lock file before the checkpoint.
        // Open the existing file exclusively without creating or changing it.
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(work.join(".darkroom-lock"))
            .map_err(|_| {
                "Cannot lock this project. Close other processing sessions and try again."
            })?
    };
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    return Err("Recovery preview is unavailable on this platform.".into());

    let marker: Value = serde_json::from_slice(&fs::read(work.join(".darkroom-import.json"))?)?;
    let identity = &marker["import"];
    let recipe_matches = if identity["image"] == true {
        q.image_mode.is_some() && identity["mode"] == json!(q.image_mode)
    } else {
        q.image_mode.is_none()
            && q.look.is_some()
            && identity["look"] == json!(q.look)
            && identity["separate"]
                == (q.separate.unwrap_or(false) && q.look.as_deref() != Some("cluster"))
            && identity["mode"] == json!(q.mode)
            && identity["skip_dark"].as_bool().unwrap_or(false) == q.skip_dark.unwrap_or(false)
    };
    if q.recovery_id.as_deref().unwrap_or_default().is_empty()
        || q.digest.as_deref().unwrap_or_default().is_empty()
        || identity["id"] != json!(q.recovery_id)
        || identity["digest"] != json!(q.digest)
        || !recipe_matches
    {
        return Err("This checkpoint does not match the interrupted import.".into());
    }
    checkpoint(&work, identity, true)?;
    let record = verify_finish(&work)?;
    let jpeg = fs::read(work.join("final.jpg"))?;
    // Return the verified bytes, never a path for the UI to reopen after unlock.
    if record["finals"]["final.jpg"]["sha256"] != format!("{:x}", Sha256::digest(&jpeg)) {
        return Err("The photograph changed during verification.".into());
    }
    Ok(jpeg)
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos", windows)))]
#[test]
fn exposure_preview_checks_saved_recipe_and_respects_writer_lock() {
    use crate::image_io::{write_jpeg_rgb, write_tiff_u16_rgb, RgbImage};
    let dir = paths::temp_beside(&std::env::temp_dir().join("recovery"));
    fs::create_dir_all(dir.join("logs")).unwrap();
    let work = dir.canonicalize().unwrap();
    let writer = lock_project(&work).unwrap();
    let identity = json!({"id":"this job", "digest":"selection", "look":"nebula",
                         "mode":"detail", "separate":false, "skip_dark":true});
    fs::write(work.join("darkroom.toml"), "[finish]\nstars = \"keep\"\n").unwrap();
    checkpoint(&work, &identity, false).unwrap();
    let image = RgbImage::new(16, 16, vec![0.5; 16 * 16 * 3]);
    write_jpeg_rgb(&work.join("final.jpg"), &image, 95).unwrap();
    write_tiff_u16_rgb(&work.join("final.tif"), &image).unwrap();
    let pair = crate::finals::fingerprints(&work, &["final.jpg", "final.tif"]).unwrap();
    fs::write(
        work.join("logs/finish.params.json"),
        json!({"stage":"finish","finals":pair}).to_string(),
    )
    .unwrap();
    let request = json!({"subs":work.join("offline"), "work":work, "recovery_id":"this job",
                         "digest":"selection", "look":"nebula", "mode":"detail", "skip_dark":true});
    assert!(recovery_preview(request.clone())
        .unwrap_err()
        .to_string()
        .contains("Cannot lock"));
    drop(writer);
    let jpeg = fs::read(work.join("final.jpg")).unwrap();
    assert_eq!(recovery_preview(request.clone()).unwrap(), jpeg);
    for (key, value) in [
        ("mode", json!("integration")),
        ("look", json!("galaxy")),
        ("separate", json!(true)),
        ("skip_dark", json!(false)),
    ] {
        let mut changed = request.clone();
        changed[key] = value;
        assert!(recovery_preview(changed).is_err());
    }
    fs::remove_dir_all(work).unwrap();
}

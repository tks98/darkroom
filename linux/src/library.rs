//! Private index. Only the workspace helper validates and resumes checkpoints.
use super::{glib, json, Path, PathBuf, Result, Value};
use std::{
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    time::SystemTime,
};

pub fn root() -> PathBuf {
    glib::user_data_dir().join("darkroom/library")
}

#[derive(Clone)]
pub struct Entry {
    file: PathBuf,
    pub request: Value,
    pub label: String,
    pub work: PathBuf,
    pub complete: bool,
}

impl Entry {
    pub fn new(
        source: PathBuf,
        scan: &Value,
        skip_dark: bool,
        pictures: &Path,
        index: &Path,
    ) -> Result<Self> {
        let id = glib::uuid_string_random().to_string();
        let work = pictures.join("Darkroom").join(format!("Session-{id}"));
        let excluded = scan["excluded"].as_array().cloned().unwrap_or_default();
        let request = json!({"recovery_id":id,"subs":source,"digest":scan["digest"],"group":scan["group"],"excluded":excluded,
            "parent":scan["parent"],"skip_dark":skip_dark,"look":scan["look"],"image_mode":scan["imageMode"],"mode":scan["mode"].as_str().unwrap_or("recommended"),"separate":false,"work":work});
        let label = if scan["imageFormat"].is_string() {
            scan["target"].as_str().unwrap_or("Photograph").to_owned()
        } else {
            format!(
                "{} · {} frames",
                scan["target"].as_str().unwrap_or("Photograph"),
                scan["count"]
                    .as_u64()
                    .unwrap_or_default()
                    .saturating_sub(excluded.len() as u64)
                    + scan["priorCount"].as_u64().unwrap_or_default()
            )
        };
        let file = index.join(format!("{id}.json"));
        let entry = Self {
            file,
            request,
            label,
            work,
            complete: false,
        };
        entry.save(false)?;
        Ok(entry)
    }

    pub fn save(&self, complete: bool) -> Result<()> {
        if complete
            && !Self::read(self.file.clone())
                .is_some_and(|(_, saved)| !saved.complete && saved.request == self.request)
        {
            return Err(
                "The recovery record changed. Reopen this project from the library.".into(),
            );
        }
        let dir = self.file.parent().unwrap();
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("Cannot open the project library. {e}"))?;
        let tmp = dir.join(glib::uuid_string_random().as_str());
        let data =
            json!({"version":1,"request":self.request,"label":self.label,"complete":complete});
        let mut f = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        f.write_all(data.to_string().as_bytes())
            .and_then(|_| f.sync_all())
            .and_then(|_| fs::rename(&tmp, &self.file))
            .and_then(|_| fs::File::open(dir)?.sync_all())
            .map_err(|e| {
                let _ = fs::remove_file(tmp);
                format!("Could not save project record. {e}")
            })
    }

    fn read(file: PathBuf) -> Option<(SystemTime, Self)> {
        let id = file.file_stem()?.to_str()?;
        if !glib::uuid_string_is_valid(id) || file.extension()? != "json" {
            return None;
        }
        let m = file.symlink_metadata().ok()?;
        if !m.is_file() || m.len() > 1024 * 1024 {
            return None;
        }
        let data: Value = serde_json::from_slice(&fs::read(&file).ok()?).ok()?;
        let r = &data["request"];
        let work = PathBuf::from(r["work"].as_str()?);
        if data["version"] != 1
            || r["recovery_id"] != id
            || !work.is_absolute()
            || work.file_name()?.to_str()? != format!("Session-{id}")
            || !Path::new(r["subs"].as_str()?).is_absolute()
            || !r["digest"].is_string()
        {
            return None;
        }
        let entry = Self {
            file,
            request: r.clone(),
            label: data["label"].as_str()?.to_owned(),
            work,
            complete: data["complete"].as_bool()?,
        };
        Some((m.modified().ok()?, entry))
    }

    fn has_checkpoint(&self) -> bool {
        !self.work.is_symlink() && self.work.join(".darkroom-import.json").is_file()
    }

    pub fn can_preview(&self) -> bool {
        !self.complete
            && self.has_checkpoint()
            && self.work.join("final.jpg").is_file()
            && self.work.join("final.tif").is_file()
    }

    pub fn library_action(&self) -> (&'static str, &'static str) {
        if self.complete {
            ("Saved", "Open")
        } else if self.has_checkpoint() {
            ("Interrupted", "Resume")
        } else {
            ("Unavailable", "Check")
        }
    }

    // Only a newly issued request can be withdrawn here. A missing drive must
    // never cause us to retire a previously saved project.
    pub fn forget_unstarted(&self) {
        if !self.complete
            && matches!(self.work.try_exists(), Ok(false))
            && Self::read(self.file.clone())
                .is_some_and(|(_, saved)| !saved.complete && saved.request == self.request)
        {
            let _ = fs::remove_file(&self.file);
        }
    }

    pub fn resume_request(&self) -> Result<Value> {
        if self.complete {
            return Err("This project is already complete.".into());
        }
        if !self.has_checkpoint() {
            return Err("Reconnect the project drive. If processing stopped before setup finished, start a new photograph.".into());
        }
        let source = Path::new(self.request["subs"].as_str().ok_or("Missing source")?);
        if self.request["image_mode"].is_string() {
            if !source.is_file() {
                return Err("Reconnect the original image and try Resume again.".into());
            }
        } else if !source.is_dir() {
            return Err("Reconnect the original exposure drive and try Resume again.".into());
        }
        let mut r = self.request.clone();
        r["resume"] = json!(true);
        Ok(r)
    }

    pub fn finished_work(&self) -> Result<PathBuf> {
        if !self.complete || self.work.is_symlink() {
            return Err("Choose the original finished project.".into());
        }
        Ok(self.work.clone())
    }
}

pub fn list(dir: &Path) -> Result<Vec<(SystemTime, Entry)>> {
    let files = match fs::read_dir(dir) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.to_string()),
    };
    let mut entries: Vec<_> = files
        .flatten()
        .filter_map(|f| Entry::read(f.path()))
        .collect();
    entries.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_start_does_not_leave_a_resume_action() {
        let dir = std::env::temp_dir().join(glib::uuid_string_random().as_str());
        let index = dir.join("library");
        let entry = Entry::new(
            dir.join("Light"),
            &json!({"count":3,"digest":"fixed"}),
            false,
            &dir,
            &index,
        )
        .unwrap();
        assert_eq!(entry.library_action(), ("Unavailable", "Check"));
        entry.forget_unstarted();
        assert!(list(&index).unwrap().is_empty());
        entry.save(false).unwrap();
        fs::create_dir_all(&entry.work).unwrap();
        fs::write(entry.work.join(".darkroom-import.json"), "{}").unwrap();
        entry.forget_unstarted();
        assert_eq!(
            list(&index).unwrap()[0].1.library_action(),
            ("Interrupted", "Resume")
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn beta_one_records_keep_their_recipe_across_an_offline_upgrade() {
        let id = glib::uuid_string_random().to_string();
        let dir = std::env::temp_dir().join(&id);
        let index = dir.join("library");
        let source = dir.join("Light");
        let work = dir.join(format!("Session-{id}"));
        fs::create_dir_all(&index).unwrap();
        fs::create_dir(&work).unwrap();
        fs::write(work.join(".darkroom-import.json"), "{}").unwrap();
        // Build 15 predates skip_dark. Keep this independent of the current writer.
        let request = json!({
            "recovery_id":id, "subs":source, "digest":"fixed", "group":"group",
            "look":"nebula", "mode":"recommended", "separate":false, "work":work
        });
        let file = index.join(format!("{id}.json"));
        let record = json!({"version":1, "request":request, "label":"M 42", "complete":false});
        fs::write(&file, record.to_string()).unwrap();
        let (modified, interrupted) = list(&index).unwrap().remove(0);
        assert_eq!(modified, file.metadata().unwrap().modified().unwrap());
        assert!(interrupted
            .resume_request()
            .unwrap_err()
            .contains("Reconnect"));
        assert_eq!(fs::read_to_string(file).unwrap(), record.to_string());
        fs::create_dir(&source).unwrap();
        let mut expected = request.clone();
        expected["resume"] = json!(true);
        assert_eq!(interrupted.resume_request().unwrap(), expected);
        interrupted.save(true).unwrap();
        fs::remove_dir(&source).unwrap();
        let (_, saved) = list(&index).unwrap().remove(0);
        assert_eq!(saved.finished_work().unwrap(), work);
        assert_eq!(saved.request, request);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn single_image_recovery_requires_the_original_file() {
        let dir = std::env::temp_dir().join(glib::uuid_string_random().as_str());
        let index = dir.join("library");
        let source = dir.join("Summer sky.png");
        let entry = Entry::new(
            source.clone(),
            &json!({"imageFormat":"PNG","imageMode":"display","target":"Summer sky","digest":"fixed","look":"galaxy"}),
            false, &dir, &index,
        ).unwrap();
        fs::create_dir_all(&entry.work).unwrap();
        fs::write(entry.work.join(".darkroom-import.json"), "{}").unwrap();
        let (_, restored) = list(&index).unwrap().remove(0);
        assert!(restored
            .resume_request()
            .unwrap_err()
            .contains("original image"));
        fs::write(&source, "placeholder").unwrap();
        let request = restored.resume_request().unwrap();
        assert_eq!(request["image_mode"], "display");
        assert_eq!(request["subs"], json!(source));
        assert_eq!(request["resume"], true);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn recovery_survives_restart_and_disconnection() {
        let dir = std::env::temp_dir().join(glib::uuid_string_random().as_str());
        let index = dir.join("library");
        let source = dir.join("Light");
        let e = Entry::new(
            source.clone(),
            &json!({"target":"M 42","count":12,"digest":"fixed","look":"nebula","parent":dir.join("earlier"),"priorCount":7,"excluded":[0,4],"mode":"detail"}),
            true,
            &dir,
            &index,
        )
        .unwrap();
        fs::write(
            index.join(format!("{}.json", glib::uuid_string_random())),
            "{",
        )
        .unwrap();
        assert_eq!(list(&index).unwrap().len(), 1);
        let (_, restored) = list(&index).unwrap().remove(0);
        assert!(restored.resume_request().is_err());
        fs::create_dir_all(&e.work).unwrap();
        fs::write(e.work.join(".darkroom-import.json"), "{}").unwrap();
        assert!(restored
            .resume_request()
            .unwrap_err()
            .contains("exposure drive"));
        fs::create_dir(&source).unwrap();
        let r = restored.resume_request().unwrap();
        assert_eq!(restored.label, "M 42 · 17 frames");
        assert_eq!(r["excluded"], json!([0, 4]));
        assert_eq!(r["resume"], true);
        assert_eq!(r["skip_dark"], true);
        assert_eq!(r["recovery_id"], e.request["recovery_id"]);
        assert_eq!(r["digest"], "fixed");
        assert_eq!(r["parent"], json!(dir.join("earlier")));
        assert_eq!(r["mode"], "detail");
        assert!(restored.finished_work().is_err());
        assert!(!restored.can_preview());
        for name in ["final.jpg", "final.tif"] {
            fs::write(e.work.join(name), "pending verification").unwrap();
        }
        assert!(restored.can_preview());
        let mut changed = restored.clone();
        changed.request["digest"] = json!("another import");
        assert!(changed.save(true).is_err());
        assert_eq!(
            list(&index).unwrap()[0].1.library_action(),
            ("Interrupted", "Resume")
        );
        e.save(true).unwrap();
        let (_, done) = list(&index).unwrap().remove(0);
        assert_eq!(done.finished_work().unwrap(), e.work);
        assert!(done.resume_request().is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}

use super::*;
use serde_json::Value;

#[derive(Default)]
pub(super) struct Prior {
    pub files: Vec<PathBuf>,
    pub excluded: Vec<PathBuf>,
    pub roots: Vec<PathBuf>,
    pub ancestors: Vec<PathBuf>,
    pub group: Option<String>,
    pub dark: Option<PathBuf>,
    pub look: Option<String>,
    pub mode: Option<String>,
    pub separate: bool,
}

fn paths(value: &Value) -> Result<Vec<PathBuf>> {
    if value.is_null() {
        return Ok(vec![]);
    }
    let files: Vec<PathBuf> = serde_json::from_value(value.clone())?;
    if files.iter().any(|p| !p.is_absolute()) {
        return Err("Invalid project path.".into());
    }
    Ok(files)
}

impl Prior {
    pub fn load(parent: &Path, presets: &BTreeMap<String, config::CameraMeta>) -> Result<Self> {
        let parent = parent.canonicalize()?;
        let marker: Value =
            serde_json::from_slice(&fs::read(parent.join(".darkroom-import.json"))?)?;
        let m = &marker["import"];
        if marker["project"] != json!(parent)
            || !parent.join("final.tif").is_file()
            || marker["config"] != crate::models::sha256_file(&parent.join("darkroom.toml"))?
        {
            return Err("The previous project moved or its recipe changed. Open the original project or import all nights together.".into());
        }
        let settings = config::resolve(&parent, None, &HashMap::new(), true)?;
        let source = PathBuf::from(
            settings
                .get_str("target", "subs")
                .ok_or("No original exposure folder.")?,
        );
        let dark = settings
            .get_str("target", "dark")
            .filter(|d| *d != "none")
            .map(PathBuf::from);
        let mut roots = paths(&m["roots"])?;
        if roots.is_empty() {
            roots.push(
                m["root"]
                    .as_str()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| source.clone()),
            );
        }
        let mut files = paths(&m["files"])?;
        let mut excluded = paths(&m["excluded"])?;
        if exposures::is_list(&source) && exposures::read(&source, Some(&parent))? != files {
            return Err("The previous project's exposure selection changed. Import all nights together.".into());
        }
        // Alpha 6 stored links for subsets and only a digest for ordinary imports.
        // Never infer an earlier selection from a folder that has since changed.
        if files.is_empty() {
            files = pipeline::select_subs(&source, "Light_*.fit")?.0;
            if m["subset"] == true {
                files = files
                    .iter()
                    .map(fs::read_link)
                    .collect::<std::io::Result<_>>()?;
                catalog::links(&parent, &files, true)?;
            }
        }
        if files.is_empty() || files.iter().any(|p| !p.is_file()) {
            return Err("Reconnect the original exposures before adding a night.".into());
        }
        if let Some(saved) = m["selection"].as_str() {
            if saved != pipeline::selection_digest(&files) {
                return Err("The original selection changed. Reconnect the original files or import all nights together.".into());
            }
        } else {
            let mut selected = files.clone();
            selected.extend(dark.iter().cloned());
            if m["digest"] != pipeline::selection_digest(&selected) {
                return Err("Cannot verify the earlier import. Reconnect the original exposures and master dark.".into());
            }
        }
        let group = catalog::group_key(&fits::read_header(&files[0])?, presets)
            .ok_or("Unsupported original camera or filter.")?;
        if m["subset"] == true && m["files"].is_null() {
            // Recover manual exclusions on legacy projects when the original
            // survey can still be verified. Never silently add a rejected light.
            let mut original = catalog::Catalog::default();
            original.walk(&roots[0], presets)?;
            let mut all = original.groups.remove(&group).unwrap_or_default();
            all.sort();
            let mut all = darks::unique_lights(all);
            let n = all.len();
            all.extend(dark.iter().cloned());
            if m["digest"] != pipeline::selection_digest(&all) {
                return Err("The original Alpha 6 folder or dark changed. Restore it or import all nights together.".into());
            }
            let kept: std::collections::HashSet<_> = files.iter().collect();
            excluded.extend(all[..n].iter().filter(|p| !kept.contains(p)).cloned());
        }
        let mut ancestors = paths(&m["ancestors"])?;
        ancestors.push(parent);
        Ok(Self {
            files,
            excluded,
            roots,
            ancestors,
            group: Some(group),
            dark,
            look: m["look"].as_str().map(str::to_owned),
            mode: m["mode"].as_str().map(str::to_owned),
            separate: m["separate"] == true,
        })
    }

    pub fn additions(&self, candidates: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
        let mut all = self.files.clone();
        all.extend(self.excluded.iter().filter(|p| p.is_file()).cloned());
        let previous = darks::unique_lights(all);
        let n = previous.len();
        let mut merged = previous;
        merged.extend(candidates);
        let mut unique = darks::unique_lights(merged);
        if unique.len() <= n {
            return Err("No new exposures. These lights are already in the project or were previously excluded. Choose a folder from another night.".into());
        }
        Ok(unique.split_off(n))
    }

    pub fn protect(&self, dest: &Path) -> Result<()> {
        let dest = paths::resolve_path(dest);
        if self
            .roots
            .iter()
            .chain(&self.ancestors)
            .any(|root| dest.starts_with(paths::resolve_path(root)))
        {
            return Err(
                "Choose a destination outside previous projects and original exposures.".into(),
            );
        }
        Ok(())
    }
}

// Match an ordinary single-folder stack even when nights use target aliases.
// Use the full path to break ties between distinct exposures with the same name.
pub(super) fn order(files: &mut [PathBuf]) {
    files.sort_by(|a, b| a.file_name().cmp(&b.file_name()).then_with(|| a.cmp(b)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_order_across_night_and_object_names() {
        let mut files = ["first/NGC3031", "second/M81", "first/M81"].map(PathBuf::from);
        order(&mut files);
        assert_eq!(
            files,
            ["first/M81", "second/M81", "first/NGC3031"].map(PathBuf::from)
        );
    }

    #[test]
    fn update_ignores_prior_choices_and_protects_earlier_folders() {
        let dir = std::env::temp_dir().join(format!("darkroom-nights-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let kept = dir.join("kept.fit");
        let omitted = dir.join("omitted.fit");
        let new = dir.join("new.fit");
        let copy = dir.join("copy.fit");
        for (index, path) in [&kept, &omitted, &new].iter().enumerate() {
            let mut bytes = vec![index as u8; 2880];
            bytes[..16].copy_from_slice(b"CREATOR Seestar ");
            fs::write(path, bytes).unwrap();
        }
        fs::copy(&kept, &copy).unwrap();
        let old = Prior {
            files: vec![kept.clone()],
            excluded: vec![omitted.clone()],
            roots: vec![dir.clone()],
            ..Default::default()
        };
        assert!(old
            .additions(vec![kept.clone(), omitted.clone(), copy.clone()])
            .is_err());
        assert_eq!(
            old.additions(vec![kept, omitted, copy, new.clone()])
                .unwrap(),
            vec![new]
        );
        assert!(old.protect(&dir.join("project")).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}

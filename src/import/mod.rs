use crate::{config::{self, Val}, darks, fits, inspect, paths, pipeline, starnet};
use serde::Deserialize;
#[path = "catalog.rs"]
mod catalog;
pub(crate) mod exposures;
mod single;
#[path = "living.rs"]
mod living;
use serde_json::json;
use std::{collections::{BTreeMap, HashMap}, fs, path::{Path, PathBuf}};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// Private helper requests. Every mode still inspects every frame and computes
// the same flags and selection digest. Only the review payload varies.
#[derive(Clone, Copy, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum ScanDetail {
    #[default]
    Full,
    Review,
    Samples,
    Summary,
}

impl ScanDetail {
    fn needs_preview(self, i: usize, count: usize) -> bool {
        match self {
            Self::Full | Self::Review => true,
            Self::Samples => i == 0 || i == count / 2 || i + 1 == count,
            Self::Summary => false,
        }
    }
}

#[derive(Deserialize)]
struct Request {
    #[serde(default)]
    scan_detail: ScanDetail,
    subs: PathBuf,
    image_mode: Option<String>,
    #[serde(default)]
    agent: bool,
    parent: Option<PathBuf>,
    group: Option<String>,
    mode: Option<String>,
    #[serde(default)]
    excluded: Vec<usize>,
    library: Option<PathBuf>,
    remembered: Option<PathBuf>,
    skip_dark: Option<bool>,
    work: Option<PathBuf>,
    digest: Option<String>,
    look: Option<String>,
    separate: Option<bool>,
    recovery_id: Option<String>,
    resume: Option<bool>,
}

fn object_key(name: &str) -> String {
    let key = name.to_ascii_uppercase().replace(' ', "");
    match key.as_str() {
        "NGC3031" => "M81".into(),
        "NGC224" => "M31".into(),
        "NGC1976" => "M42".into(),
        "NGC6205" => "M13".into(),
        _ => key,
    }
}

fn known_galaxy(object: &str) -> bool {
    matches!(object_key(object).as_str(), "M31" | "M33" | "M51" | "M81" | "M82" | "M101" | "M110")
}

fn recommend(object: &str, filter: &str) -> (&'static str, &'static str) {
    match object_key(object).as_str() {
        "M13" | "M3" | "M5" | "M15" | "M45" | "M92" =>
            ("cluster", "Keep the stars intact for this cluster."),
        "M42" | "M43" | "M8" | "M16" | "M17" | "M20" | "M27" | "M57" | "NGC7000" | "NGC2244" =>
            ("nebula", "Bring out faint gas around this nebula."),
        _ if known_galaxy(object) =>
            ("galaxy", "Preserve the bright centre and bring out faint structure."),
        _ if filter == "LP" => ("nebula", "The dual-band filter suggests an emission nebula. Check the look."),
        _ => ("galaxy", "Target type unknown. Choose the look that fits your subject."),
    }
}

fn recipe(look: &str, object: &str, filter: &str, separate: bool) -> HashMap<(String, String), Val> {
    let mut values = HashMap::new();
    let mut set = |section: &str, key: &str, value| {
        values.insert((section.to_owned(), key.to_owned()), value);
    };
    if !separate || look == "cluster" {
        set("finish", "stars", Val::Str("keep".into()));
    }
    if look != "cluster" {
        set("stretch", "method", Val::Str("ghs".into()));
        set("finish", "chroma", Val::Float(0.6));
        set("finish", "hdr", Val::Float(if look == "nebula" { 0.5 } else { 0.3 }));
        if look == "galaxy" && !separate && filter == "IRCUT" && known_galaxy(object) {
            set("bge", "residual_chroma", Val::Bool(true));
            set("denoise", "sky_strength", Val::Float(0.9));
        }
        if look == "nebula" && object_key(object) == "M42" {
            set("stretch", "highlights", Val::Float(0.55));
            set("denoise", "sky_strength", Val::Float(0.9));
            set("finish", "green", Val::Float(0.8));
            if separate && filter == "IRCUT" {
                for (key, value) in [("mid", 0.38), ("black", 0.13), ("sat", 2.0),
                    ("sharpen", 0.8), ("sharpen_radius", 25.0), ("core", 0.5)] {
                    set("finish", key, Val::Float(value));
                }
            }
        }
    }
    values
}

fn star_ready() -> bool {
    starnet::resolve_starnet_dir(None).ok().and_then(|dir| starnet::detect(&dir))
        .is_some_and(|backend| starnet::require_runnable(&backend).is_ok())
}

fn fresh_work(work: &Path, subs: &Path, library: Option<&Path>) -> Result<PathBuf> {
    if !work.is_absolute() || work.components().any(|c| c == std::path::Component::ParentDir) {
        return Err("Choose an absolute destination outside your exposures.".into());
    }
    if fs::symlink_metadata(work).is_ok() {
        return Err("Choose a new project directory.".into());
    }
    let dest = paths::resolve_path(work);
    if dest.starts_with(subs) || library.is_some_and(|p| dest.starts_with(p)) {
        return Err("Choose a destination outside your exposures and calibration library.".into());
    }
    fs::create_dir_all(dest.parent().ok_or("Missing project parent")?)?;
    fs::create_dir(&dest)?;
    Ok(dest)
}

fn library_candidates(subs: &Path, q: &Request) -> Vec<PathBuf> {
    if q.skip_dark == Some(true) {
        return Vec::new();
    }
    if let Some(path) = &q.library {
        return vec![path.clone()];
    }
    subs.ancestors().take(3)
        .map(|p| p.join("darklibrary"))
        .chain(q.remembered.iter().cloned())
        .filter(|p| p.is_dir())
        .collect()
}

// Only resume a project initialized by this import. The pipeline itself decides
// which stage records are reusable, including validation of the stack checksum.
fn checkpoint(work: &Path, identity: &serde_json::Value, resume: bool) -> Result<()> {
    let marker = work.join(".darkroom-import.json");
    let config = work.join("darkroom.toml");
    let expected = json!({
        "project": work, "import": identity,
        "config": crate::models::sha256_file(&config)?,
    });
    if resume {
        let saved = fs::read(&marker).ok()
            .and_then(|data| serde_json::from_slice::<serde_json::Value>(&data).ok());
        if saved.as_ref() != Some(&expected) {
            return Err("The project has moved, changed or was not fully initialized. Start a new import.".into());
        }
    } else {
        let file = fs::File::create_new(marker)?;
        serde_json::to_writer(&file, &expected)?;
        file.sync_all()?;
    }
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn lock_project(work: &Path) -> Result<fs::File> {
    use std::os::fd::AsRawFd;
    let dir = fs::File::open(work)?;
    // SAFETY: the descriptor remains open until the returned file is dropped.
    if unsafe { libc::flock(dir.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("Cannot lock this project. Another process may still be working on it.".into());
    }
    Ok(dir)
}

#[cfg(windows)]
fn lock_project(work: &Path) -> Result<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    // The handle, not the presence of this file, owns the lock. Windows
    // releases it even when cancellation terminates the workspace process.
    Ok(fs::OpenOptions::new().write(true).create(true).truncate(false)
        .share_mode(0).open(work.join(".darkroom-lock"))
        .map_err(|e| format!("Cannot lock this project. Check permissions or close the other processing session. {e}"))?)
}

// A source grant covers the selected tree only. The native app may also
// open projects containing links to previously approved exposures.
fn reject_links(root: &Path) -> Result<()> {
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with('.') { continue; }
        let kind = entry.file_type()?;
        if kind.is_symlink() { return Err("Select original folders without symbolic links.".into()); }
        if kind.is_dir() { reject_links(&entry.path())?; }
    }
    Ok(())
}

pub fn execute() -> Result<()> {
    let q: Request = serde_json::from_reader(std::io::stdin())?;
    let subs = q.subs.canonicalize()?;
    if subs.is_file() {
        if q.parent.is_some() {return Err("Only original light folders can add a night.".into())}
        return single::import(q,&subs)
    }
    if q.agent {
        for root in std::iter::once(&subs).chain(q.library.iter()) {
            reject_links(root)?;
        }
    }
    let mut presets = BTreeMap::new();
    for name in config::seestar_preset_names() {
        presets.insert(name.to_string(), config::load_camera(name, None)?.1);
    }
    let prior = q.parent.as_deref().map(|p| living::Prior::load(p, &presets)).transpose()?.unwrap_or_default();
    let mut catalog = catalog::Catalog::default();
    catalog.walk(&subs, &presets)?;
    if catalog.groups.is_empty() {
        return Err(format!("No supported Seestar Light files. Found {} stacked images and {} unreadable or incompatible lights. Choose original S30, S30 Pro or S50 exposures.",catalog.stacks,catalog.skipped).into());
    }
    if q.parent.is_none() && q.group.is_none() && catalog.groups.len() > 1 && q.work.is_none() {
        let groups: Vec<_> = catalog.groups.iter().map(|(key, paths)| {
            json!({"id":key,"count":paths.len(),"info":serde_json::from_str::<serde_json::Value>(key).unwrap()})
        }).collect();
        println!("@scan {}", json!({"groups":groups,"skipped":catalog.skipped,"stacks":catalog.stacks}));
        return Ok(());
    }
    let group = prior.group.clone().or_else(|| q.group.clone()).or_else(|| (catalog.groups.len()==1).then(|| catalog.groups.keys().next().unwrap().clone()))
        .ok_or("Choose a compatible exposure group.")?;
    let mut candidates = catalog.groups.remove(&group).ok_or("No matching lights. Check the target, filter, camera, dimensions, exposure and gain.")?;
    let incompatible: usize = catalog.groups.values().map(Vec::len).sum();
    candidates.sort();
    let total = candidates.len();
    let files = prior.additions(candidates)?;
    let camera = darks::detect_camera(&files[0], &presets)?.ok_or("Choose original Seestar S30, S30 Pro or S50 FITS exposures.")?;
    let meta = &presets[&camera];
    let mut combined = prior.files.clone();
    combined.extend(files.iter().cloned());
    if q.parent.is_some() { living::order(&mut combined); }
    let sv = darks::survey(&combined)?;
    let object = sv.object.as_deref().unwrap_or("Unknown target");
    let filter = sv.filters.first().ok_or("Missing filter information in the exposures.")?;
    if !meta.filters.contains_key(filter) {
        return Err("Unrecognised filter. Use the CLI to configure colour calibration.".into());
    }
    let exposure = sv.exposure().filter(|v| v.is_finite() && *v > 0.0)
        .ok_or("Select exposures of one duration.")?;
    let target = sv.object.as_deref().map(object_key);
    for file in &combined {
        let h = fits::read_header(file)?;
        if h.get_str("OBJECT").map(str::trim).filter(|s| !s.is_empty()).map(object_key) != target
            || h.get_str("FILTER").map(str::trim) != Some(filter.as_str())
            || darks::exposure_of(&h) != Some(exposure) || h.get_f64("GAIN") != sv.gain()
            || h.get_str("CREATOR").map(str::trim) != meta.match_text.as_deref()
            || h.get_str("BAYERPAT").map(str::trim) != meta.bayer.as_deref()
        {
            return Err("Choose one target with matching filter, camera, Bayer pattern, exposure and gain.".into());
        }
    }
    let mut candidates = library_candidates(&subs, &q);
    if q.library.is_none() && q.skip_dark != Some(true) {
        if let Some(dir) = prior.dark.as_deref().and_then(Path::parent) { candidates.push(dir.to_owned()); }
    }
    if q.library.is_none() && q.skip_dark != Some(true) {
        for dir in files.iter().filter_map(|p| p.parent()).collect::<std::collections::BTreeSet<_>>() {
            candidates.extend(library_candidates(dir, &q));
        }
    }
    let mut issue = None;
    let mut best = None;
    let mut seen = std::collections::HashSet::new();
    for candidate in candidates {
        let Ok(dir) = candidate.canonicalize() else {
            issue = Some("The selected library is unavailable. Reconnect the drive or choose another folder.".to_string());
            continue;
        };
        if !seen.insert(dir.clone()) { continue; }
        match darks::select_dark(&dir, meta, Some(exposure), sv.gain(), sv.temp_median, Some(&sv), |_| {}) {
            Ok(path) => {
                let delta = darks::read_dark(&path, &meta.darks_filename)?.temp.zip(sv.temp_median)
                    .map(|(a,b)| (a-b).abs()).unwrap_or(f64::INFINITY);
                if best.as_ref().is_none_or(|&(old, _, _)| delta < old) {
                    best = Some((delta, dir, path));
                }
            }
            Err(e) => issue = Some(e.to_string()),
        }
    }
    let (library, dark) = if let Some((_, dir, path)) = best {
        issue = None;
        (Some(dir), Some(path))
    } else { (None, None) };
    let mut selected = combined;
    selected.extend(dark.iter().cloned());
    let digest = pipeline::selection_digest(&selected);
    if let Some(work) = q.work {
        if q.digest.as_deref() != Some(&digest) {
            return Err("The selection or calibration changed. Scan the folder again.".into());
        }
        let additions = catalog::selected(&files, &q.excluded)?;
        let mut chosen = prior.files.clone();
        chosen.extend(additions.iter().cloned());
        if q.parent.is_some() { living::order(&mut chosen); }
        prior.protect(&work)?;
        let mode = q.mode.as_deref().unwrap_or("recommended");
        let cuts = match mode {
            "recommended" => None,
            "detail" => Some((75.,85.)),
            "integration" => Some((100.,100.)),
            _ => return Err("Unknown stacking mode.".into()),
        };
        let look = q.look.filter(|s| matches!(s.as_str(), "galaxy" | "nebula" | "cluster"))
            .ok_or("Choose a supported look.")?;
        let separate = q.separate.unwrap_or(false) && look != "cluster";
        if separate && !star_ready() { return Err("StarNet is unavailable. Turn off star separation.".into()); }
        let resume = q.resume.unwrap_or(false);
        let work = if resume {
            if q.recovery_id.as_deref().unwrap_or_default().is_empty() {
                return Err("Missing recovery identifier.".into());
            }
            let dir = work.canonicalize()?;
            if dir.starts_with(&subs) || library.as_ref().is_some_and(|p| dir.starts_with(p)) {
                return Err("Cannot resume inside the original exposure or calibration folder.".into());
            }
            dir
        } else {
            fresh_work(&work, &subs, library.as_deref())?
        };
        #[cfg(any(target_os = "macos", target_os = "linux", windows))]
        let _lock = lock_project(&work)?;
        let mut identity = json!({"id":q.recovery_id,"digest":digest,"look":look,"separate":separate});
        let subset = if resume {
            work.join("Exposures").exists() || !q.excluded.is_empty()
        } else {
            q.parent.is_some() || !q.excluded.is_empty() || pipeline::select_subs(&subs, &meta.sub_glob)?.0 != chosen
        };
        if q.mode.is_some() {
            identity["mode"] = json!(mode);
            identity["selection"] = json!(pipeline::selection_digest(&chosen));
            identity["root"] = json!(subs);
            identity["subset"] = json!(subset);
        }
        // Keep legacy recovery markers byte-compatible. New imports remember
        // the exact paths even when the source directory grows later.
        let legacy = resume && fs::read(work.join(".darkroom-import.json")).ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .is_some_and(|saved| saved["import"]["files"].is_null());
        let mut roots = prior.roots;
        if !roots.contains(&subs) { roots.push(subs.clone()); }
        if !legacy {
            let mut excluded = prior.excluded;
            excluded.extend(q.excluded.iter().map(|&i| files[i].clone()));
            identity["files"] = json!(chosen);
            identity["excluded"] = json!(excluded);
            identity["roots"] = json!(roots);
            identity["ancestors"] = json!(prior.ancestors);
            identity["added"] = json!(additions.len());
        }
        if resume && !subset && pipeline::select_subs(&subs, &meta.sub_glob)?.0 != chosen {
            return Err("The source folder changed. Start a new import.".into());
        }
        let inputs = if subset {
            #[cfg(windows)]
            let use_list = !resume || !work.join("Exposures").join("Light_00000000.fit").is_symlink();
            #[cfg(windows)]
            let path = if use_list {
                exposures::prepare(&work, &roots, &chosen, resume)?
            } else {
                catalog::links(&work, &chosen, true)?
            };
            #[cfg(not(windows))]
            let path = catalog::links(&work, &chosen, resume)?;
            path
        } else { subs };
        if !resume {
            let mut settings = recipe(&look, object, filter, separate);
            if let Some((width,round)) = cuts {
                settings.insert(("stack".into(),"keep_fwhm".into()),Val::Float(width));
                settings.insert(("stack".into(),"keep_round".into()),Val::Float(round));
            }
            pipeline::run_init_with_recipe(&pipeline::InitArgs {
                work: work.clone(), subs:inputs.clone(), no_dark: dark.is_none(), dark, dark_library: None,
                bias: None, flats: None, camera: Some(camera), look, name: None, force: false,
            }, settings)?;
        }
        if q.recovery_id.is_some() {
            checkpoint(&work, &identity, resume)?;
        }
        let resolved = config::resolve(&work, None, &HashMap::new(), true)?;
        if resume && subset && resolved.get_str("target", "subs").map(Path::new) != Some(inputs.as_path()) {
            return Err("The project exposure source changed. Start a new import.".into());
        }
        pipeline::set_progress_observer(|unit, done, total| {
            println!("@progress {unit} {done} {total}");
        });
        pipeline::run_pipeline_observed(&work, &resolved, "stack", "finish", false, false,
            |stage| println!("@stage {stage}"))?;
    } else {
        let detail = q.scan_detail;
        let slots = if detail == ScanDetail::Summary { 0 } else { files.len() };
        let previews: Vec<_> = (0..slots).map(|_| std::sync::OnceLock::new()).collect();
        let report = inspect::inspect_binned(&subs, &files, dark.as_deref(), |i, data, w, h| {
            if !q.agent && detail.needs_preview(i, files.len()) {
                let _ = previews[i].set(catalog::thumbnail(data, w, h));
            }
        })?;
        let previews: Vec<_> = previews.into_iter().map(|p| p.into_inner().unwrap_or_default()).collect();
        if report.stars.max == 0.0 { return Err("No stars detected. Check focus and choose light exposures.".into()); }
        if detail == ScanDetail::Review {
            if q.digest.as_deref() != Some(&digest) {
                return Err("The exposure group or calibration changed. Scan the folder again.".into());
            }
            // Keep paths out of the review payload. Indices refer to this verified selection.
            let cards: Vec<_> = report.frames.iter().zip(previews).map(|(f,jpeg)| {
                let note=if f.flags.is_empty() {"No warnings".to_owned()} else { f.flags.join(", ") };
                let caption=format!("{}\n{} stars · FWHM {:.2} px · Roundness {:.2}\nBackground {:.4} · {}",
                    f.date_obs.as_deref().unwrap_or("Time unavailable"), f.stars, f.fwhm, f.roundness, f.bkg, note);
                json!({"caption":caption,"warning":!f.flags.is_empty(),"jpeg":jpeg})
            }).collect();
            println!("@scan {}", json!({"cards":cards}));
            return Ok(());
        }
        let (look, reason) = recommend(object, filter);
        let dark_delta = dark.as_deref().and_then(|p| darks::read_dark(p, &meta.darks_filename).ok())
            .and_then(|d| d.temp.zip(sv.temp_median)).map(|(a,b)| (a-b).abs());
        println!("@scan {}", json!({
            "target": object, "camera": meta.name, "filter": filter, "exposure": exposure,
            "duplicates": total - files.len(), "group":group, "skipped":catalog.skipped,"stacks":catalog.stacks,
            "frames": if detail == ScanDetail::Full { &report.frames[..] } else { &[] }, "previews":previews,
            "library": library, "issue": issue,
            "modes":[{"id":"recommended","label":"Recommended stacking"},
                {"id":"detail","label":"Prioritise detail"},{"id":"integration","label":"Use all usable exposures"}],
            "priorCount":prior.files.len(), "otherLights":incompatible, "priorMode":prior.mode,
            "priorLook":prior.look, "priorSeparate":prior.separate,
            "count": files.len(), "flagged": report.flagged_count, "digest": digest,
            "look": look, "reason": reason, "starNet": !q.agent && star_ready(),
            "darkDelta": dark_delta,
            "dark": dark.and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())),
        }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reduced_review_payloads_keep_source_indices() {
        let request = |extra: serde_json::Value| {
            let mut value = json!({"subs":"lights"});
            value.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            serde_json::from_value::<Request>(value).unwrap().scan_detail
        };
        let full = request(json!({}));
        let review = request(json!({"scan_detail":"review"}));
        let samples = request(json!({"scan_detail":"samples"}));
        let summary = request(json!({"scan_detail":"summary"}));
        for (count, expected) in [(1, vec![0]), (2, vec![0, 1]), (3, vec![0, 1, 2]),
                                  (8, vec![0, 4, 7]), (1501, vec![0, 750, 1500])] {
            assert!((0..count).all(|i| full.needs_preview(i, count)));
            assert!((0..count).all(|i| review.needs_preview(i, count)));
            assert!(!(0..count).any(|i| summary.needs_preview(i, count)));
            let selected: Vec<_> = (0..count).filter(|&i| samples.needs_preview(i, count)).collect();
            assert_eq!(selected, expected);
        }
    }

    #[test]
    fn work_must_be_new_and_outside_inputs() {
        let dir = std::env::temp_dir().join(format!("darkroom-import-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        assert!(fresh_work(&dir.join("inside"), &dir, None).is_err());
        assert!(!dir.join("inside").exists());
        assert!(fresh_work(&dir, Path::new("raw"), None).is_err());
        assert!(fresh_work(&dir.join("project"), Path::new("raw"), Some(&dir)).is_err());
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn discovery_respects_manual_selection_and_skip() {
        let root = std::env::temp_dir().join(format!("darkroom-library-{}", std::process::id()));
        let subs = root.join("target/night");
        let library = root.join("darklibrary");
        let other = root.join("external");
        fs::create_dir(&root).unwrap();
        fs::create_dir_all(&subs).unwrap();
        fs::create_dir(&library).unwrap();
        fs::create_dir(&other).unwrap();
        let mut q: Request = serde_json::from_value(json!({"subs":subs,"remembered":other})).unwrap();
        assert_eq!(library_candidates(&subs, &q), [library, other.clone()]);
        q.library = Some(other.clone());
        assert_eq!(library_candidates(&subs, &q), [other]);
        q.skip_dark = Some(true);
        assert!(library_candidates(&subs, &q).is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn galaxy_sky_recipe_is_scoped_to_known_broadband_fields() {
        let key = ("bge".to_string(), "residual_chroma".to_string());
        let galaxy = recipe("galaxy", "NGC 3031", "IRCUT", false);
        assert!(galaxy.keys().all(|(section, key)| pipeline::recipe_key_allowed(section, key)));
        assert!(!pipeline::recipe_key_allowed("bge", "cpu"));
        assert!(matches!(galaxy.get(&key), Some(Val::Bool(true))));
        for (look, object, filter) in [("nebula","M42","IRCUT"), ("galaxy","M31","LP"),
            ("galaxy","Unknown","IRCUT"), ("cluster","M13","IRCUT")] {
            assert!(!recipe(look,object,filter,false).contains_key(&key));
        }
    }

    #[test]
    fn recovery_requires_the_same_import_and_recipe() {
        let root = std::env::temp_dir().join(format!("darkroom-recover-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let config = root.join("darkroom.toml");
        fs::write(&config, "original").unwrap();
        let id = json!({"id":"one"});
        assert!(checkpoint(&root, &id, true).is_err());
        checkpoint(&root, &id, false).unwrap();
        assert!(checkpoint(&root, &id, true).is_ok());
        assert!(checkpoint(&root, &json!({"id":"two"}), true).is_err());
        fs::write(config, "modified").unwrap();
        assert!(checkpoint(&root, &id, true).is_err());
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        {
            let lock = lock_project(&root).unwrap();
            assert!(lock_project(&root).is_err());
            drop(lock);
            assert!(lock_project(&root).is_ok());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recommendations() {
        assert_eq!(object_key("NGC 3031"), object_key("M 81"));
        assert_ne!(object_key("M 81"), object_key("M 82"));
        assert_eq!(recommend("M 42", "IRCUT").0, "nebula");
        assert_eq!(recommend("NGC 3031", "IRCUT").0, "galaxy");
        assert_eq!(recommend("M13", "LP").0, "cluster");
        assert_eq!(recommend("Unknown", "LP").0, "nebula");
        let settings = recipe("nebula", "M 42", "IRCUT", false);
        assert!(matches!(settings.get(&("finish".into(),"stars".into())), Some(Val::Str(s)) if s=="keep"));
        assert!(settings.contains_key(&("stretch".into(), "highlights".into())));
    }
}

use crate::{config::{self, Val}, darks, fits, inspect, paths, pipeline, starnet};
use serde::Deserialize;
#[path = "catalog.rs"]
mod catalog;
pub(crate) mod exposures;
mod single;
mod recovery;
mod review;
pub use recovery::recovery_preview;
#[path = "living.rs"]
mod living;
use serde_json::json;
use std::{collections::{BTreeMap, HashMap}, fs, path::{Path, PathBuf}};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// Calibration refreshes a reviewed selection without decoding the frames again.
// The remaining modes inspect the entire group, preserving contact sheet indices.
#[derive(Clone, Copy, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum ScanDetail {
    #[default]
    Full,
    Review,
    Samples,
    Summary,
    Calibration,
}

impl ScanDetail {
    fn needs_preview(self, i: usize, count: usize) -> bool {
        match self {
            Self::Full | Self::Review => true,
            Self::Samples => i == 0 || i == count / 2 || i + 1 == count,
            Self::Summary | Self::Calibration => false,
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
    group_digest: Option<String>,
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

struct Calibration {
    chosen: Vec<PathBuf>,
    group_digest: String,
    selection: String,
    digest: String,
    master: serde_json::Value,
    delta: Option<f64>,
    sv: darks::Survey,
    library: Option<PathBuf>,
    dark: Option<PathBuf>,
    issue: Option<String>,
}

fn calibration(q: &Request, subs: &Path, prior: &living::Prior, files: &[PathBuf],
               meta: &config::CameraMeta) -> Result<Calibration> {
    use sha2::{Digest, Sha256};
    // Keep the two lists distinct. Only indices in the new group can be excluded.
    // The pipeline digest is intentionally order-independent, so also bind
    // the ordered paths used to number this particular review.
    let group = (&prior.files, files, pipeline::selection_digest(&prior.files),
                 pipeline::selection_digest(files));
    let group_digest = hex::encode(Sha256::digest(serde_json::to_vec(&group)?));
    if q.group_digest.as_ref().is_some_and(|d| d != &group_digest)
        || (q.scan_detail == ScanDetail::Calibration && q.group_digest.is_none()) {
        return Err("The exposure group changed. Scan the folder again.".into());
    }
    let additions = catalog::selected(files, &q.excluded)?;
    let mut chosen = prior.files.clone();
    chosen.extend(additions.iter().cloned());
    if q.parent.is_some() { living::order(&mut chosen); }
    let sv = darks::survey(&chosen)?;
    let filter = sv.filters.first().ok_or("Missing filter information in the exposures.")?;
    if !meta.filters.contains_key(filter) {
        return Err("Unrecognised filter. Use the CLI to configure colour calibration.".into());
    }
    let exposure = sv.exposure().filter(|v| v.is_finite() && *v > 0.0)
        .ok_or("Select exposures of one duration.")?;
    let target = sv.object.as_deref().map(object_key);
    for file in prior.files.iter().chain(files) {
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
    let mut candidates = library_candidates(subs, q);
    if q.library.is_none() && q.skip_dark != Some(true) {
        if let Some(dir) = prior.dark.as_deref().and_then(Path::parent) { candidates.push(dir.to_owned()); }
        for dir in additions.iter().filter_map(|p| p.parent()).collect::<std::collections::BTreeSet<_>>() {
            candidates.extend(library_candidates(dir, q));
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
    let (library, dark, delta) = if let Some((delta, dir, path)) = best {
        issue = None;
        (Some(dir), Some(path), delta.is_finite().then_some(delta))
    } else { (None, None, None) };
    let master = match &dark {
        Some(path) => json!({"path":path, "sha256":crate::models::sha256_file(path)?}),
        None => serde_json::Value::Null,
    };
    let selection = pipeline::selection_digest(&chosen);
    let binding = json!([group_digest, selection, master, delta, q.skip_dark.unwrap_or(false)]);
    let digest = format!("v2:{}", hex::encode(Sha256::digest(serde_json::to_vec(&binding)?)));
    Ok(Calibration { chosen, group_digest, selection, digest, master, delta, sv, library, dark, issue })
}

impl Calibration {
    fn verify(&self, q: &Request, prior: &living::Prior, files: &[PathBuf]) -> Result<bool> {
        if q.digest.as_ref() == Some(&self.digest) { return Ok(false); }
        // Beta 2 and earlier bound all candidates and the original dark. Only
        // accept that digest on resume, and only if the retained lights still
        // recommend that same master. The original marker and recipe must match too.
        if q.resume == Some(true) && q.work.is_some() {
            let mut legacy = prior.files.clone();
            legacy.extend_from_slice(files);
            legacy.extend(self.dark.iter().cloned());
            if q.digest.as_ref() == Some(&pipeline::selection_digest(&legacy)) {
                return Ok(true);
            }
        }
        Err("The selection or calibration changed. Scan the folder again.".into())
    }
}

pub fn execute() -> Result<()> {
    let q: Request = serde_json::from_reader(std::io::stdin())?;
    let subs = q.subs.canonicalize()?;
    if subs.is_file() {
        if q.parent.is_some() {return Err("Only original light folders can add a night.".into())}
        return single::import(q,&subs)
    }
    with_lights(q, subs, |work, resolved| {
        pipeline::set_progress_observer(|unit, done, total| {
            println!("@progress {unit} {done} {total}");
        });
        pipeline::run_pipeline_observed(work, resolved, "stack", "finish", false, false,
            |stage| println!("@stage {stage}"))?;
        recovery::verify_finish(work)?;
        Ok(())
    })
}

// Keep the project locked from initialization through the last processing stage.
fn with_lights(q: Request, subs: PathBuf, process: impl FnOnce(&Path, &config::Settings) -> Result<()>) -> Result<()> {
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
    let calibration = calibration(&q, &subs, &prior, &files, meta)?;
    let old_digest = if q.work.is_some() || q.scan_detail == ScanDetail::Review {
        calibration.verify(&q, &prior, &files)?
    } else { false };
    let Calibration { chosen, group_digest, selection, digest, master, delta, sv, library, dark, issue } = calibration;
    let object = sv.object.as_deref().unwrap_or("Unknown target");
    let filter = &sv.filters[0];
    let exposure = sv.exposure().unwrap();
    if let Some(work) = q.work {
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
        let mut identity = json!({"id":q.recovery_id,"digest":q.digest,"look":look,"separate":separate});
        if !old_digest {
            identity["master"] = master;
            identity["skip_dark"] = json!(q.skip_dark.unwrap_or(false));
        }
        let subset = if resume {
            work.join("Exposures").exists() || !q.excluded.is_empty()
        } else {
            q.parent.is_some() || !q.excluded.is_empty() || pipeline::select_subs(&subs, &meta.sub_glob)?.0 != chosen
        };
        if !old_digest || q.mode.is_some() {
            identity["selection"] = json!(selection);
        }
        if q.mode.is_some() {
            identity["mode"] = json!(mode);
            identity["root"] = json!(subs);
            identity["subset"] = json!(subset);
        }
        // Keep legacy recovery markers byte-compatible. New imports remember
        // the exact paths even when the source directory grows later.
        let legacy = old_digest && fs::read(work.join(".darkroom-import.json")).ok()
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
            identity["added"] = json!(files.len() - q.excluded.len());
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
        process(&work, &resolved)?;
        if q.recovery_id.is_some() {
            checkpoint(&work, &identity, true)?;
        }
    } else {
        let detail = q.scan_detail;
        let dark_name = dark.as_deref().and_then(Path::file_name).map(|n| n.to_string_lossy());
        if detail == ScanDetail::Calibration {
            println!("@scan {}", json!({"groupDigest":group_digest,"digest":digest,
                "library":library,"dark":dark_name,"darkDelta":delta,"issue":issue}));
            return Ok(());
        }
        let sheet = if !q.agent && detail != ScanDetail::Full {
            review::Sheet::new(&subs, library.as_deref(), &files, &group_digest, &master)
        } else { None };
        if detail == ScanDetail::Review {
            if let Some(cards) = sheet.as_ref().and_then(review::Sheet::load) {
                println!("@scan {{\"cards\":{}}}", serde_json::to_string(&cards)?);
                return Ok(());
            }
        }
        let slots = if detail == ScanDetail::Summary && sheet.is_none() { 0 } else { files.len() };
        let previews: Vec<_> = (0..slots).map(|_| std::sync::OnceLock::new()).collect();
        let report = inspect::inspect_binned(&subs, &files, dark.as_deref(), |i, data, w, h| {
            if !q.agent && (sheet.is_some() || detail.needs_preview(i, files.len())) {
                let _ = previews[i].set(catalog::thumbnail(data, w, h));
            }
        })?;
        if report.stars.max == 0.0 { return Err("No stars detected. Check focus and choose light exposures.".into()); }
        let mut previews: Vec<_> = previews.into_iter().map(|p| p.into_inner().unwrap_or_default()).collect();
        if detail == ScanDetail::Review {
            let cards = review::cards(&report, previews);
            if let Some(sheet) = sheet { let _ = sheet.store(&cards); }
            println!("@scan {{\"cards\":{}}}", serde_json::to_string(&cards)?);
            return Ok(());
        }
        if let Some(sheet) = sheet {
            let samples = if detail == ScanDetail::Samples {
                previews.iter().enumerate().map(|(i, jpeg)| {
                    if detail.needs_preview(i, files.len()) { jpeg.clone() } else { String::new() }
                }).collect()
            } else { Vec::new() };
            // Missing, unwritable or full caches only cost a fresh review.
            let _ = sheet.store(&review::cards(&report, previews));
            previews = samples;
        }
        let (look, reason) = recommend(object, filter);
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
            "groupDigest": group_digest, "darkDelta": delta, "dark": dark_name,
        }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mixed_lights() -> (PathBuf, Vec<PathBuf>, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("darkroom-rematch-{}", rand::random::<u64>())).join("lights");
        let library = root.join("darklibrary");
        fs::create_dir_all(&library).unwrap();
        let root = root.canonicalize().unwrap();
        let library = library.canonicalize().unwrap();
        let write = |path: PathBuf, temp: i32| {
            let mut header = String::new();
            for line in ["SIMPLE  = T", "BITPIX  = 16", "NAXIS   = 2", "NAXIS1  = 8",
                "NAXIS2  = 8", "CREATOR = 'ZWO Seestar S50'", "BAYERPAT= 'GRBG'",
                "OBJECT  = 'M31'", "FILTER  = 'IRCUT'", "EXPTIME = 10", "GAIN    = 80",
                &format!("CCD-TEMP= {temp}"), &format!("FRAME   = '{}'",path.file_name().unwrap().to_string_lossy()), "END"] {
                header.push_str(&format!("{line:<80}"));
            }
            let mut bytes = format!("{header:<2880}").into_bytes();
            bytes.resize(5760, 0);
            fs::write(&path, bytes).unwrap();
            path
        };
        let cold = write(library.join("MasterDark_cold.fit"), 5);
        let warm = write(library.join("MasterDark_warm.fit"), 25);
        let files: Vec<_> = [5, 5, 25, 25, 25].into_iter().enumerate()
            .map(|(i, temp)| write(root.join(format!("Light_{i}.fit")), temp)).collect();
        (root, files, cold, warm)
    }

    #[test]
    fn reviewed_dark_tracks_retained_lights() {
        let (root, files, cold, warm) = mixed_lights();
        let meta = config::load_camera("seestar-s50", None).unwrap().1;
        let mut q: Request = serde_json::from_value(json!({"subs":root})).unwrap();
        let prior = living::Prior::default();
        let full = calibration(&q, &root, &prior, &files, &meta).unwrap();
        q.excluded = vec![2, 3, 4];
        let kept = calibration(&q, &root, &prior, &files, &meta).unwrap();
        assert_eq!(full.dark.as_ref(), Some(&warm));
        assert_eq!(kept.dark.as_ref(), Some(&cold));
        assert_eq!(kept.delta, Some(0.));
        assert_eq!(kept.chosen, files[..2]);
        assert_eq!(kept.group_digest, full.group_digest);
        q.digest = Some(full.digest.clone());
        assert!(kept.verify(&q, &prior, &files).is_err());
        q.digest = Some(kept.digest.clone());
        assert!(!kept.verify(&q, &prior, &files).unwrap());
        q.group_digest = Some(full.group_digest.clone());
        q.scan_detail = ScanDetail::Calibration;
        let mut reordered = files.clone();
        reordered.swap(0, 2);
        assert!(calibration(&q, &root, &prior, &reordered, &meta).is_err());
        q.excluded.push(0);
        let same_dark = calibration(&q, &root, &prior, &files, &meta).unwrap();
        assert_eq!(same_dark.dark, kept.dark);
        assert!(same_dark.verify(&q, &prior, &files).is_err());

        // New indices exclude only additions. Two old cold exposures outweigh
        // the single retained warm one even when the earlier master was warm.
        let earlier = living::Prior { files: files[..2].to_vec(), dark: Some(warm.clone()),
                                     ..Default::default() };
        let add = serde_json::from_value(json!({"subs":root,"parent":"previous","excluded":[0,2]})).unwrap();
        let next = calibration(&add, &root, &earlier, &files[2..], &meta).unwrap();
        assert_eq!(next.dark, kept.dark);
        assert_eq!(next.chosen, [files[0].clone(), files[1].clone(), files[3].clone()]);

        // The old digest may only resume a recipe that still matches.
        let mut old = files.clone();
        old.push(warm.clone());
        q.digest = Some(pipeline::selection_digest(&old));
        q.excluded.clear();
        q.work = Some(root.join("project"));
        assert!(full.verify(&q, &prior, &files).is_err());
        q.resume = Some(true);
        assert!(full.verify(&q, &prior, &files).unwrap());
        q.excluded = vec![2, 3, 4];
        assert!(kept.verify(&q, &prior, &files).is_err());

        // A replacement at the same path must be reviewed even if its header
        // remains unchanged. A missing master must not silently fall back.
        q.digest = Some(kept.digest.clone());
        let mut bytes = fs::read(&cold).unwrap();
        bytes[2880] = 1;
        fs::write(&cold, bytes).unwrap();
        let changed = calibration(&q, &root, &prior, &files, &meta).unwrap();
        assert_eq!(changed.dark, kept.dark);
        assert_ne!(changed.master["sha256"], kept.master["sha256"]);
        assert!(changed.verify(&q, &prior, &files).is_err());
        fs::remove_file(&cold).unwrap();
        let fallback = calibration(&q, &root, &prior, &files, &meta).unwrap();
        assert_eq!(fallback.delta, Some(20.));
        assert!(fallback.verify(&q, &prior, &files).is_err());
        q.skip_dark = Some(true);
        let skipped = calibration(&q, &root, &prior, &files, &meta).unwrap();
        assert!(skipped.dark.is_none() && skipped.delta.is_none() && skipped.issue.is_none());
        fs::remove_file(&warm).unwrap();
        q.skip_dark = None;
        let missing = calibration(&q, &root, &prior, &files, &meta).unwrap();
        assert!(missing.dark.is_none() && missing.issue.is_some());
        assert_ne!(missing.digest, skipped.digest);
        fs::remove_dir_all(root.parent().unwrap()).unwrap();
    }

    #[test]
    fn checkpoint_and_recipe_keep_the_reviewed_dark() {
        let (subs, files, cold, warm) = mixed_lights();
        let work = subs.parent().unwrap().join("project");
        let marker = work.join(".darkroom-import.json");
        let meta = config::load_camera("seestar-s50", None).unwrap().1;
        let mut job = json!({"subs":subs, "work":work, "recovery_id":"test", "mode":"recommended",
                             "look":"galaxy", "excluded":[2,3,4]});
        let review = calibration(&serde_json::from_value(job.clone()).unwrap(), &subs,
                                 &living::Prior::default(), &files, &meta).unwrap();
        job["digest"] = json!(review.digest);
        let prepare = |job: &serde_json::Value| {
            with_lights(serde_json::from_value(job.clone()).unwrap(), subs.clone(), |_, resolved| {
                assert_eq!(resolved.get_str("target", "dark").map(Path::new), Some(cold.as_path()));
                Ok(())
            })
        };
        prepare(&job).unwrap();
        let mut saved: serde_json::Value = serde_json::from_slice(&fs::read(&marker).unwrap()).unwrap();
        assert_eq!(saved["import"]["files"], json!(files[..2]));
        assert_eq!(saved["import"]["excluded"], json!(files[2..]));
        assert_eq!(saved["import"]["master"], review.master);
        assert_eq!(saved["import"]["digest"], review.digest);
        job["resume"] = json!(true);
        prepare(&job).unwrap();
        let mut truncated = saved.clone();
        for key in ["files", "excluded", "roots", "ancestors", "added"] {
            truncated["import"].as_object_mut().unwrap().remove(key);
        }
        fs::write(&marker, truncated.to_string()).unwrap();
        assert!(prepare(&job).is_err());
        fs::write(&marker, saved.to_string()).unwrap();
        job["excluded"] = json!([1,3,4]);
        assert!(prepare(&job).is_err());
        job["excluded"] = json!([2,3,4]);
        saved["import"]["master"]["sha256"] = json!("stale");
        fs::write(&marker, saved.to_string()).unwrap();
        assert!(prepare(&job).is_err());

        // Simulate a Beta 2 checkpoint from when the cold master was the
        // only one available. Its recipe and selected files remain verifiable.
        fs::remove_file(&warm).unwrap();
        let mut old = files;
        old.push(cold.clone());
        job["digest"] = json!(pipeline::selection_digest(&old));
        let record = saved["import"].as_object_mut().unwrap();
        record.remove("master");
        record.remove("skip_dark");
        record.insert("digest".into(), job["digest"].clone());
        fs::write(&marker, saved.to_string()).unwrap();
        prepare(&job).unwrap();
        assert_eq!(fs::read_to_string(&marker).unwrap(), saved.to_string());
        fs::remove_dir_all(subs.parent().unwrap()).unwrap();
    }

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

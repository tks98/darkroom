//! Evidence for reusing a complete stack when only some inputs are connected.
//! The combined master digest alone cannot verify one remaining input.
use crate::calib::{self, Calibration};
use crate::config::Settings;
use crate::darks::{self, Survey};
use crate::error::{Result, StageError};
use crate::models::sha256_file;
use crate::paths::resolve_path;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(crate) fn pick_darks(
    library: &Path,
    settings: &Settings,
    survey: &Survey,
    log: impl FnMut(&str),
) -> Result<(PathBuf, Vec<(f64, PathBuf)>)> {
    if survey.exposures.len() > 1 {
        return Err(StageError::new(
            "the subs have more than one exposure time; stack them separately or give one master dark with --dark",
        ));
    }
    let meta = &settings.camera_meta;
    let picked = darks::select_dark(
        library,
        meta,
        survey.exposure(),
        survey.gain(),
        survey.temp_median,
        Some(survey),
        log,
    )?;
    let candidates = darks::select_dark_candidates(
        library,
        meta,
        survey.exposure(),
        survey.gain(),
        Some(survey),
    )?
    .into_iter()
    .filter_map(|d| d.temp.map(|t| (t, resolve_path(&d.path))))
    .collect();
    Ok((resolve_path(&picked), candidates))
}

// Enough to repeat automatic selection even with the lights disconnected.
// Never parse a path from a saved record to decide which file to read.
#[derive(Serialize, Deserialize)]
struct MatchInputs {
    exposures: Vec<f64>,
    gains: Vec<f64>,
    temp_median: Option<f64>,
    sizes: Vec<(usize, usize)>,
    bayer: Option<String>,
}

fn dark_files<'a>(
    picked: &'a Path,
    candidates: &'a [(f64, PathBuf)],
) -> impl Iterator<Item = &'a Path> {
    std::iter::once(picked).chain(
        candidates
            .iter()
            .filter(move |(_, p)| candidates.len() > 1 && p != picked)
            .map(|(_, p)| p.as_path()),
    )
}

pub(crate) fn capture(
    cal: &Calibration,
    supplied: [Option<&Path>; 3],
    hashes: &HashMap<&Path, String>,
    candidates: &[(f64, PathBuf)],
    auto: Option<&Survey>,
) -> Result<Value> {
    let mut evidence = Value::Null;
    for (key, path) in ["dark", "bias", "flats"].into_iter().zip(supplied) {
        let Some(path) = path else { continue };
        if key == "dark" {
            if let Some(survey) = auto {
                let files: Vec<_> = dark_files(path, candidates)
                    .map(|p| json!([p.display().to_string(), hashes[p]]))
                    .collect();
                evidence["dark_library"] = json!({
                    "match": MatchInputs {
                        exposures: survey.exposures.clone(), gains: survey.gains.clone(),
                        temp_median: survey.temp_median, sizes: survey.sizes.clone(),
                        bayer: survey.bayer.clone(),
                    },
                    "files": files,
                });
                continue;
            }
        }
        if key == "bias" && cal.bias.is_none() && !cal.frame_digests.contains_key("flats") {
            continue; // A dark already contains bias, and no raw flats needed it.
        }
        evidence[key] = if let Some(digest) = cal.frame_digests.get(key) {
            json!({"frames":digest})
        } else if let Some(digest) = hashes.get(path) {
            json!({"sha256":digest})
        } else {
            // A supplied bias can affect the flat alone.
            json!({"sha256":sha256_file(path)?})
        };
    }
    Ok(evidence)
}

pub(crate) fn verify(
    work: &Path,
    settings: &Settings,
    request: &Value,
    saved: &Value,
) -> Result<()> {
    for key in ["dark", "bias", "flats", "dark_library"] {
        let Some(name) = request[key]
            .as_str()
            .filter(|p| !matches!(*p, "none" | "auto"))
        else {
            continue;
        };
        let path = Path::new(name);
        let old = &saved[key];
        if key == "bias" && request["dark"] != "none"
            && (request["flats"].is_null() || request["flats"] == "none"
                || saved["flats"]["sha256"].is_string())
        {
            continue;
        }
        let changed = || StageError::new(format!(
            "Cannot verify {key} at {} against the saved stack. Reconnect the missing inputs and run again.",
            path.display()
        ));
        if !path.try_exists()? {
            if old["frames"].is_string() {
                let rec = calib::read_master_record(work, key).ok_or_else(changed)?;
                if rec["frames"] != name || rec["digest"] != old["frames"] {
                    return Err(changed());
                }
            }
            continue;
        }
        if key == "dark_library" {
            let m: MatchInputs =
                serde_json::from_value(old["match"].clone()).map_err(|_| changed())?;
            let survey = Survey {
                exposures: m.exposures,
                gains: m.gains,
                temp_median: m.temp_median,
                sizes: m.sizes,
                bayer: m.bayer,
                ..Survey::default()
            };
            let (picked, candidates) = pick_darks(path, settings, &survey, |_| {})?;
            let mut files = Vec::new();
            for p in dark_files(&picked, &candidates) {
                files.push(json!([p.display().to_string(), sha256_file(p)?]));
            }
            if old["files"] != Value::Array(files) {
                return Err(changed());
            }
        } else if path.is_dir() {
            let files = calib::frame_files(path)?;
            if files.is_empty() || old["frames"] != calib::frame_digest(path, &files)? {
                return Err(changed());
            }
        } else if old["sha256"] != sha256_file(path)? {
            return Err(changed());
        }
    }
    Ok(())
}

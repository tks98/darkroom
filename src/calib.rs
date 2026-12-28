//! Calibration (dark/bias/flat), pure-Rust master frame stacking from raw folders,
//! hot/cold pixel cosmetic correction, 2-pass RCD debayering, and IEEE 754 binary16 (f16) packing.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use rayon::prelude::*;
use sha1::{Digest, Sha1};

use crate::darks::{self, Survey, WARN_TEMP_DIFF};
use crate::error::{Result, StageError};
use crate::fits::{checked_pixel_bytes, read_fits, read_fits_rows, read_header, write_mono_f32_fits};
use crate::image_io::median_f32;
use crate::paths::{logs_dir, resolve_path};

pub const MASTERS_DIR: &str = "masters";
// Version 2 interprets D exponents and rejects invalid FITS scaling cards.
const MASTER_FITS_DECODER: u32 = 2;

#[derive(Debug, Clone, Default)]
pub struct Calibration {
    pub dark: Option<PathBuf>,
    pub bias: Option<PathBuf>,
    pub flats: Option<PathBuf>,
    pub rebuilt: bool,
    pub(crate) frame_digests: BTreeMap<&'static str, String>,
}

pub fn masters_dir(work: &Path) -> PathBuf {
    resolve_path(work).join(MASTERS_DIR)
}

pub fn master_path(work: &Path, kind: &str) -> PathBuf {
    let name = match kind {
        "bias" => "master_bias.fit",
        "dark" => "master_dark.fit",
        "flats" => "master_flat.fit",
        _ => "master.fit",
    };
    masters_dir(work).join(name)
}

pub fn what_kind(kind: &str) -> &'static str {
    match kind {
        "bias" => "bias frames",
        "dark" => "darks",
        "flats" => "flats",
        _ => "calibration frames",
    }
}

pub fn frame_files(folder: &Path) -> Result<Vec<PathBuf>> {
    darks::list_subs(folder, "*.fit")
}

pub fn survey_of(src: &Path) -> Result<Survey> {
    if src.is_dir() {
        survey_folder(src, &frame_files(src)?)
    } else {
        darks::survey(&[src.to_path_buf()])
    }
}

fn survey_folder(src: &Path, files: &[PathBuf]) -> Result<Survey> {
    if files.is_empty() {
        return Err(StageError::new(format!(
            "no FITS files (*.fit, *.fits, *.fts) in {}",
            src.display()
        )));
    }
    darks::survey(files)
}

fn parse_day(text: &str) -> Option<NaiveDate> {
    let t = text.trim();
    let fmts = ["%Y-%m-%d", "%Y/%m/%d", "%d/%m/%Y", "%d/%m/%y", "%Y.%m.%d", "%d.%m.%Y", "%Y%m%d"];
    let cand1 = if t.len() >= 10 { &t[..10] } else { t };
    for cand in [cand1, t] {
        for fmt in fmts {
            if let Ok(d) = NaiveDate::parse_from_str(cand, fmt) {
                return Some(d);
            }
        }
    }
    None
}

pub fn check_calib(kind: &str, lights: &Survey, frames: &Survey) -> (Vec<String>, Vec<String>) {
    let what = what_kind(kind);
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let fmt_sizes = |s: &Survey| {
        s.sizes
            .iter()
            .map(|(w, h)| format!("{w}x{h}"))
            .collect::<Vec<_>>()
            .join(" and ")
    };

    if frames.sizes.len() > 1 {
        errors.push(format!(
            "the {what} do not all have the same size ({} pixels)",
            fmt_sizes(frames)
        ));
    } else if let (Some(ls), Some(fs)) = (lights.size(), frames.size()) {
        if ls != fs {
            errors.push(format!(
                "the {what} are {} pixels and the lights {}: calibration frames must come from the same camera, with the same binning and region of interest",
                fmt_sizes(frames),
                fmt_sizes(lights)
            ));
        }
    }
    if let (Some(lb), Some(fb)) = (&lights.bayer, &frames.bayer) {
        if !lb.eq_ignore_ascii_case(fb) {
            errors.push(format!(
                "the {what} have Bayer pattern {fb} and the lights {lb}: they do not come from the same camera, or one of them was flipped or cropped"
            ));
        }
    }
    if let Some(lg) = lights.gain() {
        if !frames.gains.is_empty() && frames.gains.iter().any(|&g| (g - lg).abs() >= 0.01) {
            let gs = frames.gains.iter().map(|g| format!("{g}")).collect::<Vec<_>>().join(", ");
            warnings.push(format!(
                "the {what} were taken at gain {gs} and the lights at gain {lg}; the bias level and noise differ between gains"
            ));
        }
    }
    if let Some(lo) = lights.offset() {
        if !frames.offsets.is_empty() && frames.offsets.iter().any(|&o| (o - lo).abs() >= 0.01) {
            let os = frames.offsets.iter().map(|o| format!("{o}")).collect::<Vec<_>>().join(", ");
            warnings.push(format!(
                "the {what} were taken at offset {os} and the lights at offset {lo}; the bias level will not match"
            ));
        }
    }
    if kind == "dark" {
        if let Some(le) = lights.exposure() {
            if !frames.exposures.is_empty() && frames.exposures.iter().any(|&e| (e - le).abs() >= 0.01) {
                let es = frames.exposures.iter().map(|e| format!("{e} s")).collect::<Vec<_>>().join(", ");
                warnings.push(format!(
                    "the darks are {es} and the lights {le} s; dark current grows with exposure, so hot pixels and amp glow will be over- or under-subtracted"
                ));
            }
        }
        if let (Some(lt), Some(ft)) = (lights.temp_median, frames.temp_median) {
            let diff = (ft - lt).abs();
            if diff > WARN_TEMP_DIFF {
                warnings.push(format!(
                    "the darks are {diff:.1} C from the lights' median temperature (more than {WARN_TEMP_DIFF} C); dark current and hot pixels may not match"
                ));
            }
        }
    }
    if kind == "flats" && !lights.filters.is_empty() && !frames.filters.is_empty() && frames.filters != lights.filters {
        warnings.push(format!(
            "the flats were taken through filter {} and the lights through {}; flats must be taken through the same filter",
            frames.filters.join(", "),
            lights.filters.join(", ")
        ));
    }
    if kind == "flats" && !lights.dates.is_empty() && !frames.dates.is_empty() {
        let fdays: Vec<NaiveDate> = frames.dates.iter().filter_map(|d| parse_day(d)).collect();
        let ldays: Vec<NaiveDate> = lights.dates.iter().filter_map(|d| parse_day(d)).collect();
        if !fdays.is_empty() && !ldays.is_empty() {
            let gap = fdays
                .iter()
                .flat_map(|f| ldays.iter().map(move |l| (*f - *l).num_days().abs()))
                .min()
                .unwrap_or(0);
            if gap > 1 {
                warnings.push(format!(
                    "the flats were taken {gap} days from the lights; dust moves and the camera may have been turned in between"
                ));
            }
        }
    }
    (errors, warnings)
}

pub fn describe_calib(src: &Path, sv: &Survey, lights: Option<&Survey>) -> String {
    let head = if src.is_dir() {
        format!("{} frames in {}", sv.count, src.display())
    } else {
        format!("master {}", src.display())
    };
    let mut parts = Vec::new();
    if !sv.exposures.is_empty() {
        let s = sv
            .exposures
            .iter()
            .map(|&e| if e < 1.0 { format!("{} ms", e * 1000.0) } else { format!("{e} s") })
            .collect::<Vec<_>>()
            .join(", ");
        parts.push(s);
    }
    if !sv.gains.is_empty() {
        parts.push(format!(
            "gain {}",
            sv.gains.iter().map(|g| format!("{g}")).collect::<Vec<_>>().join(", ")
        ));
    }
    if !sv.offsets.is_empty() {
        parts.push(format!(
            "offset {}",
            sv.offsets.iter().map(|o| format!("{o}")).collect::<Vec<_>>().join(", ")
        ));
    }
    if !sv.filters.is_empty() {
        parts.push(format!("filter {}", sv.filters.join(", ")));
    }
    if let Some(tm) = sv.temp_median {
        let mut t = if sv.temp_min == sv.temp_max {
            format!("{tm:.1} C")
        } else {
            format!("{:.1} to {:.1} C", sv.temp_min.unwrap(), sv.temp_max.unwrap())
        };
        if let Some(lt) = lights.and_then(|l| l.temp_median) {
            t.push_str(&format!(" ({:+.1} C from the lights)", tm - lt));
        }
        parts.push(t);
    }
    if !sv.dates.is_empty() {
        if sv.dates.len() == 1 {
            parts.push(sv.dates[0].clone());
        } else {
            parts.push(format!("{} to {}", sv.dates[0], sv.dates.last().unwrap()));
        }
    }
    if parts.is_empty() {
        head
    } else {
        format!("{head}: {}", parts.join(", "))
    }
}

// Target for decoded calibration bands and their raw FITS bytes together.
// The output, optional bias and flat median samples are separate.
const MASTER_BAND_BYTES: usize = 128 << 20;

/// Pure-Rust Winsorized sigma-clipped master stacking for bias, dark, or flat frames.
/// For flats, subtracts `master_bias` (if given) and applies multiplicative normalization per frame.
pub fn stack_master_frames(
    kind: &str,
    files: &[PathBuf],
    out_path: &Path,
    master_bias: Option<&Path>,
) -> Result<()> {
    stack_master_banded(kind, files, out_path, master_bias, MASTER_BAND_BYTES)
}

fn stack_master_banded(
    kind: &str,
    files: &[PathBuf],
    out_path: &Path,
    master_bias: Option<&Path>,
    band_bytes: usize,
) -> Result<()> {
    if files.is_empty() {
        return Err(StageError::new(format!("no {kind} frames to stack")));
    }
    let bias_data: Option<Vec<f32>> = if kind == "flats" {
        if let Some(bp) = master_bias {
            Some(read_fits(bp)?.data)
        } else {
            None
        }
    } else {
        None
    };

    let headers = files.par_iter().map(|path| {
        let header = read_header(path)?;
        checked_pixel_bytes(path, &header)?;
        Ok(header)
    }).collect::<Result<Vec<_>>>()?;
    let ref_hdr = &headers[0];
    let (w, h) = (ref_hdr.width, ref_hdr.height);
    let npix = w * h;
    if ref_hdr.channels != 1 {
        return Err(StageError::new(format!(
            "{}: expected 2D monochrome/CFA calibration frame, got {} channels",
            files[0].display(), ref_hdr.channels
        )));
    }
    if let Some(bias) = &bias_data {
        if bias.len() != npix {
            return Err(StageError::new("master bias size does not match the calibration frames"));
        }
    }
    let pattern = ref_hdr.get_str("BAYERPAT").and_then(BayerPattern::parse);
    let mut raw_bytes = 0;
    for (path, hdr) in files.iter().zip(&headers) {
        if let Some(pattern) = pattern {
            pattern.check_header(hdr, path)?;
        }
        if hdr.width != w || hdr.height != h || hdr.channels != 1 {
            return Err(StageError::new(format!(
                "{}: calibration frame dimensions {}x{}x{} do not match {}x{}x1",
                path.display(), hdr.width, hdr.height, hdr.channels, w, h
            )));
        }
        raw_bytes = raw_bytes.max(hdr.bitpix.unsigned_abs() as usize / 8);
    }

    let n = files.len();
    let pixels = band_bytes / (size_of::<f32>() + raw_bytes);
    let band_rows = (pixels / n / w).clamp(1, h);
    let read_band = |start: usize, frames: &mut [Vec<f32>], y: usize, rows: usize| {
        frames.par_iter_mut().enumerate().try_for_each(|(i, frame)| -> Result<()> {
            let hdr = &headers[start + i];
            frame.resize(rows * w, 0.0);
            read_fits_rows(
                &files[start + i], hdr.data_offset, hdr.bitpix, hdr.bscale, hdr.bzero,
                w, y, rows, &mut Vec::new(), frame,
            )?;
            if let Some(bias) = &bias_data {
                for (v, &bv) in frame.iter_mut().zip(&bias[y * w..]) {
                    *v = (*v - bv).max(0.0);
                }
            }
            Ok(())
        })
    };

    // Flats use every eighth pixel of each bias-corrected *whole* frame,
    // starting at zero even for odd widths. When all frames fit, reuse the
    // single read below. Otherwise measure medians in bounded batches first.
    let mut medians = Vec::new();
    if kind == "flats" && band_rows < h {
        let batch = (pixels / npix).max(1);
        let mut frames = vec![Vec::new(); batch];
        for start in (0..n).step_by(batch) {
            let group = &mut frames[..batch.min(n - start)];
            read_band(start, group, 0, h)?;
            medians.par_extend(group.par_iter().map(|frame| flat_median(frame)));
        }
    }

    let mut frames = vec![Vec::new(); n];
    let mut out = vec![0.0f32; npix];
    for (band, dst) in out.chunks_mut(band_rows * w).enumerate() {
        read_band(0, &mut frames, band * band_rows, dst.len() / w)?;
        if kind == "flats" {
            if medians.is_empty() {
                medians.par_extend(frames.par_iter().map(|frame| flat_median(frame)));
            }
            let ref_med = if medians[0] <= 1e-6 { 1.0 } else { medians[0] };
            frames.par_iter_mut().zip(&medians).for_each(|(frame, &m)| {
                if m > 1e-6 {
                    let scale = ref_med / m;
                    for v in frame {
                        *v *= scale;
                    }
                }
            });
        }
        stack_master_band(&frames, dst);
    }

    write_mono_f32_fits(
        out_path,
        w,
        h,
        &out,
        Some(ref_hdr),
        Some(n),
        &[format!("darkroom master_{kind} Winsorized stack ({n} frames)")],
    )
}

fn flat_median(frame: &[f32]) -> f32 {
    let mut samples: Vec<f32> = frame.iter().step_by(8).copied().collect();
    median_f32(&mut samples)
}

fn stack_master_band(frames: &[Vec<f32>], out: &mut [f32]) {
    let n = frames.len();
    out.par_iter_mut().enumerate().for_each(|(i, dst)| {
        if n <= 2 {
            let sum: f32 = frames.iter().map(|f| f[i]).sum();
            *dst = sum / n as f32;
            return;
        }
        // Winsorized sigma clipping (sigma_low = 3, sigma_high = 3)
        let mut center = 0.0f32;
        let mut m2 = 0.0f32;
        for (k, f) in frames.iter().enumerate() {
            let v = f[i];
            let d = v - center;
            center += d / (k + 1) as f32;
            m2 += d * (v - center);
        }
        let inv_n = 1.0 / n as f32;
        let mut sigma = (m2 * inv_n).max(0.0).sqrt();
        for _ in 0..8 {
            if sigma < 1e-7 {
                break;
            }
            let lo = center - 1.5 * sigma;
            let hi = center + 1.5 * sigma;
            let mut nc = 0.0f32;
            let mut nm2 = 0.0f32;
            for (k, f) in frames.iter().enumerate() {
                let vc = f[i].clamp(lo, hi);
                let d = vc - nc;
                nc += d / (k + 1) as f32;
                nm2 += d * (vc - nc);
            }
            let ns = 1.134 * (nm2 * inv_n).max(0.0).sqrt();
            let conv = (ns - sigma).abs() <= 1e-5 * sigma.max(1e-6);
            center = nc;
            sigma = ns;
            if conv {
                break;
            }
        }
        if sigma < 1e-7 {
            *dst = center;
            return;
        }
        let lo = center - 3.0 * sigma;
        let hi = center + 3.0 * sigma;
        let mut sum = 0.0f32;
        let mut cnt = 0usize;
        for f in frames {
            let v = f[i];
            if v >= lo && v <= hi {
                sum += v;
                cnt += 1;
            }
        }
        *dst = if cnt > 0 { sum / cnt as f32 } else { center };
    });
}

pub(crate) fn hash_frame_identity(h: &mut Sha1, path: &Path, name: &Path) -> Result<String> {
    // Calibration inputs are few compared to lights. Content survives a remount,
    // and also detects a replacement whose timestamps were preserved.
    let name = name.as_os_str().as_encoded_bytes();
    h.update((name.len() as u64).to_le_bytes());
    h.update(name);
    let sha = crate::models::sha256_file(path)?;
    h.update(sha.as_bytes());
    Ok(sha)
}

pub(crate) fn frame_digest(folder: &Path, files: &[PathBuf]) -> Result<String> {
    let mut h = Sha1::new();
    for p in files {
        hash_frame_identity(&mut h, p, p.strip_prefix(folder).unwrap_or(p))?;
    }
    Ok(hex::encode(h.finalize()))
}

// Keep this separate from the frames digest so it can be checked with the flats offline.
fn bias_identity(bias: Option<&Path>) -> Result<serde_json::Value> {
    Ok(match bias {
        Some(path) => serde_json::json!({
            "path": path.display().to_string(),
            "sha256": crate::models::sha256_file(path)?,
        }),
        None => serde_json::Value::Null,
    })
}

fn master_params_json(
    kind: &str,
    folder: &Path,
    files: &[PathBuf],
    bias: Option<&Path>,
) -> Result<serde_json::Value> {
    let digest = frame_digest(folder, files)?;
    let mut map = serde_json::Map::new();
    map.insert("fits_decoder".into(), MASTER_FITS_DECODER.into());
    map.insert("frames".into(), serde_json::Value::String(folder.display().to_string()));
    map.insert("count".into(), serde_json::Value::Number((files.len() as u64).into()));
    map.insert("digest".into(), serde_json::Value::String(digest));
    if kind == "flats" {
        map.insert("bias".into(), bias_identity(bias)?);
    }
    Ok(serde_json::Value::Object(map))
}

pub(crate) fn master_record_path(work: &Path, kind: &str) -> PathBuf {
    let name = match kind {
        "bias" => "master_bias",
        "dark" => "master_dark",
        "flats" => "master_flat",
        _ => "master",
    };
    work.join("logs").join(format!("{name}.params.json"))
}

// A matching output hash proves ownership even when an older decoder built
// this master. Preserve that distinction so tracked files can be rebuilt.
fn read_master_record(work: &Path, kind: &str) -> Option<serde_json::Value> {
    let p = master_record_path(work, kind);
    let text = fs::read_to_string(p).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let out = master_path(work, kind);
    let expected = v.get("output_sha256")?.as_str()?;
    if v["stage"] != format!("master_{kind}") || crate::models::sha256_file(&out).ok()? != expected {
        return None;
    }
    let mut params = v.get("params")?.clone();
    // Older records with no bias already hashed the frames alone.
    if kind == "flats" && params["bias"] == "none" {
        params["bias"] = serde_json::Value::Null;
    }
    Some(params)
}

pub(crate) fn offline_master_record(work: &Path, kind: &str, src: &Path) -> Result<Option<serde_json::Value>> {
    let record = read_master_record(work, kind)
        .filter(|p| p["frames"].as_str() == Some(src.to_string_lossy().as_ref()));
    if record.as_ref().is_some_and(|p| p["fits_decoder"] != MASTER_FITS_DECODER) {
        return Err(StageError::new(format!(
            "Cannot verify the FITS scaling of the saved {kind} master. Reconnect {} to rebuild it.",
            src.display()
        )));
    }
    Ok(record)
}

fn write_master_record(work: &Path, kind: &str, params: &serde_json::Value) -> Result<()> {
    logs_dir(work)?;
    let p = master_record_path(work, kind);
    let rec = serde_json::json!({
        "stage": format!("master_{kind}"),
        "output_sha256": crate::models::sha256_file(&master_path(work, kind))?,
        "darkroom": env!("CARGO_PKG_VERSION"),
        "params": params,
    });
    crate::paths::write_bytes_atomic(
        &p,
        (serde_json::to_string_pretty(&rec).unwrap() + "\n").as_bytes(),
    )
}

pub fn was_folder(work: Option<&Path>, kind: &str, src: &Path) -> bool {
    if src.is_dir() {
        return true;
    }
    if src.exists() {
        return false;
    }
    let Some(w) = work else { return false };
    read_master_record(w, kind)
        .and_then(|v| v.get("frames").and_then(|s| s.as_str()).map(|s| s == src.to_string_lossy()))
        .unwrap_or(false)
}

pub fn prepare<F: FnMut(&str)>(
    work: Option<&Path>,
    lights: Option<&Survey>,
    dark: Option<&Path>,
    bias: Option<&Path>,
    flats: Option<&Path>,
    dark_matched: bool,
    force: bool,
    log: F,
) -> Result<Calibration> {
    prepare_for_stack(work, lights, dark, bias, flats, dark_matched, force, None, log)
}

pub(crate) fn prepare_for_stack(
    work: Option<&Path>,
    lights: Option<&Survey>,
    dark: Option<&Path>,
    bias: Option<&Path>,
    flats: Option<&Path>,
    dark_matched: bool,
    force: bool,
    preview_dir: Option<&Path>,
    mut log: impl FnMut(&str),
) -> Result<Calibration> {
    let mut sources: BTreeMap<&str, PathBuf> = BTreeMap::new();
    if let Some(p) = bias { sources.insert("bias", resolve_path(p)); }
    if let Some(p) = dark { sources.insert("dark", resolve_path(p)); }
    if let Some(p) = flats { sources.insert("flats", resolve_path(p)); }

    let flat_folder = sources
        .get("flats")
        .map(|p| was_folder(work, "flats", p))
        .unwrap_or(false);
    let bias_unused = sources.contains_key("bias") && sources.contains_key("dark") && !flat_folder;

    let mut errors = Vec::new();
    let mut frame_digests = BTreeMap::new();
    let mut masters: BTreeMap<&str, PathBuf> = BTreeMap::new();
    let mut todo = Vec::new();

    for kind in ["bias", "dark", "flats"] {
        let Some(src) = sources.get(kind) else { continue };
        if kind == "bias" && bias_unused {
            log("bias: not used; the lights get the dark subtracted, which contains the bias, and there are no raw flats to calibrate with it");
            continue;
        }
        let flat_bias = if kind == "flats" {
            masters.get("bias").map(PathBuf::as_path)
        } else {
            None
        };
        let pending_bias = kind == "flats" && todo.iter().any(|(k, _, _, _)| *k == "bias");
        if !src.try_exists()? {
            if let Some(w) = work {
                let out = master_path(w, kind);
                if let Some(old) = offline_master_record(w, kind, src)?.filter(|p| {
                    p["count"].as_u64().is_some_and(|n| n > 0)
                        && p["digest"].as_str().is_some_and(|d| {
                            d.len() == 40 && d.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                }) {
                    // A queued rebuild makes the existing bias file stale. Stop before
                    // writing any masters, even if that file still matches the flat.
                    if kind == "flats"
                        && (pending_bias || old.get("bias") != Some(&bias_identity(flat_bias)?))
                    {
                        return Err(StageError::new(format!(
                            "cannot verify the master flat with the current bias. Reconnect the flats folder {} to rebuild it",
                            src.display()
                        )));
                    }
                    log(&format!(
                        "{kind}: {} is not available; using {}, built from it earlier",
                        src.display(),
                        out.display()
                    ));
                    frame_digests.insert(kind, old["digest"].as_str().unwrap().to_owned());
                    masters.insert(kind, out);
                    continue;
                }
            }
            errors.push(format!(
                "{} not found: {} (is the drive connected?)",
                what_kind(kind),
                src.display()
            ));
            continue;
        }
        let files = src.is_dir().then(|| frame_files(src)).transpose()?;
        let survey = match &files {
            Some(files) => survey_folder(src, files),
            None => survey_of(src),
        };
        let sv = match survey {
            Ok(s) => Some(s),
            Err(e) => {
                if files.is_some() {
                    errors.push(e.to_string());
                    continue;
                }
                log(&format!("WARNING: cannot check the {} against the lights: {e}", what_kind(kind)));
                None
            }
        };
        if let (Some(ref s), Some(ls)) = (sv, lights) {
            let (err, mut warn) = check_calib(kind, ls, s);
            if kind == "dark" && dark_matched {
                warn.retain(|w| !w.starts_with("the darks are"));
            }
            errors.extend(err);
            for w in warn {
                log(&format!("WARNING: {w}"));
            }
        }
        let Some(files) = files else {
            masters.insert(kind, src.clone());
            continue;
        };
        let Some(w) = work else {
            return Err(StageError::new(format!(
                "cannot build a master from {} without a work directory",
                src.display()
            )));
        };
        let out = master_path(w, kind);
        let dest = resolve_path(&out);
        if dest.starts_with(src) || sources.values().any(|other| other == &dest)
            || out.is_symlink() || masters_dir(w).is_symlink()
        {
            return Err(StageError::new(format!("unsafe master destination: {}", out.display())));
        }
        let record = read_master_record(w, kind);
        if out.exists() && record.is_none() {
            return Err(StageError::new(format!(
                "{} is untracked or changed outside darkroom. Move it aside before rebuilding", out.display()
            )));
        }
        // Fingerprint the new bias when it is ready, before using it to build the flat.
        let params = if pending_bias {
            None
        } else {
            Some(master_params_json(kind, src, &files, flat_bias)?)
        };
        let up_to_date = !force
            && out.is_file()
            && params.as_ref().is_some_and(|p| record.as_ref() == Some(p));
        if up_to_date {
            frame_digests.insert(kind, params.as_ref().unwrap()["digest"].as_str().unwrap().to_owned());
            log(&format!(
                "{kind}: {} is up to date ({} frames from {})",
                out.display(),
                files.len(),
                src.display()
            ));
        } else {
            log(&format!(
                "{kind}: stacking {} frames from {} into {}",
                files.len(),
                src.display(),
                out.file_name().unwrap_or_default().to_string_lossy()
            ));
            todo.push((kind, src.clone(), files, params));
        }
        masters.insert(kind, out);
    }

    if !errors.is_empty() {
        return Err(StageError::new(format!(
            "calibration: {}",
            errors.join("\ncalibration: ")
        )));
    }
    if todo.iter().any(|(k, _, _, _)| *k == "flats") && !masters.contains_key("bias") {
        log("WARNING: the flats are stacked without a bias, so the master flat keeps the camera's bias level and corrects vignetting and dust too weakly");
    }

    let rebuilt = !todo.is_empty();
    if rebuilt {
        // Reuse current masters, but build any missing ones outside the work tree in a preview.
        let w = preview_dir.or(work).unwrap();
        fs::create_dir_all(masters_dir(w))?;
        for (kind, src, files, params) in todo {
            let out = master_path(w, kind);
            let bias_for_flat = if kind == "flats" {
                masters.get("bias").map(|p| p.as_path())
            } else {
                None
            };
            let params = match params {
                Some(p) => p,
                None => master_params_json(kind, &src, &files, bias_for_flat)?,
            };
            frame_digests.insert(kind, params["digest"].as_str().unwrap().to_owned());
            stack_master_frames(kind, &files, &out, bias_for_flat)?;
            if preview_dir.is_none() {
                write_master_record(w, kind, &params)?;
            }
            masters.insert(kind, out.clone());
            log(&format!("masters: built {}", out.display()));
        }
    }

    Ok(Calibration {
        frame_digests,
        rebuilt,
        dark: masters.get("dark").cloned(),
        flats: masters.get("flats").cloned(),
        bias: if masters.contains_key("dark") {
            None
        } else {
            masters.get("bias").cloned()
        },
    })
}

// ---------------------------------------------------------------- CFA f16, RCD debayer, CalibrationContext

#[inline]
pub fn f32_to_f16(v: f32) -> u16 {
    half::f16::from_f32(v.clamp(-65504.0, 65504.0)).to_bits()
}

#[inline]
pub fn f16_to_f32(h: u16) -> f32 {
    half::f16::from_bits(h).to_f32()
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "fp16")]
unsafe fn pack_cfa_f16_neon(src: &[f32], dst: &mut [u16]) {
    let n = src.len();
    let mut i = 0usize;
    let lo_v = [-65504.0f32; 4];
    let hi_v = [65504.0f32; 4];
    let sp = src.as_ptr();
    let dp = dst.as_mut_ptr();
    let chunks = n / 8;
    if chunks > 0 {
        let rem = chunks;
        core::arch::asm!(
            "ldr q2, [{lo}]",
            "ldr q3, [{hi}]",
            "2:",
            "ldp q0, q1, [{sp}], #32",
            "fmaxnm v0.4s, v0.4s, v2.4s",
            "fminnm v0.4s, v0.4s, v3.4s",
            "fmaxnm v1.4s, v1.4s, v2.4s",
            "fminnm v1.4s, v1.4s, v3.4s",
            "fcvtn  v0.4h, v0.4s",
            "fcvtn2 v0.8h, v1.4s",
            "str q0, [{dp}], #16",
            "subs {rem}, {rem}, #1",
            "b.ne 2b",
            lo = in(reg) lo_v.as_ptr(),
            hi = in(reg) hi_v.as_ptr(),
            sp = inout(reg) sp => _,
            dp = inout(reg) dp => _,
            rem = inout(reg) rem => _,
            out("v0") _,
            out("v1") _,
            out("v2") _,
            out("v3") _,
            options(nostack),
        );
        i = chunks * 8;
    }
    while i < n {
        dst[i] = f32_to_f16(src[i]);
        i += 1;
    }
}

/// x86 version of `f32_to_f16` for whole slices, with the F16C instruction (8 values at a time).
/// Clamps to the f16 range first, as `f32_to_f16` does, and rounds to nearest even.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx,f16c")]
unsafe fn pack_cfa_f16_f16c(src: &[f32], dst: &mut [u16]) {
    use std::arch::x86_64::*;
    let n = src.len().min(dst.len());
    let chunks = n / 8;
    let lo = _mm256_set1_ps(-65504.0);
    let hi = _mm256_set1_ps(65504.0);
    for i in 0..chunks {
        let v = _mm256_loadu_ps(src.as_ptr().add(i * 8));
        // max/min return their second operand when one is NaN, so a NaN stays NaN.
        let c = _mm256_min_ps(hi, _mm256_max_ps(lo, v));
        let h = _mm256_cvtps_ph::<{ _MM_FROUND_TO_NEAREST_INT }>(c);
        _mm_storeu_si128(dst.as_mut_ptr().add(i * 8) as *mut __m128i, h);
    }
    for i in chunks * 8..n {
        dst[i] = f32_to_f16(src[i]);
    }
}

/// `f32_to_f16` on every value of `src` into `dst` (same length), with the CPU's
/// conversion instruction when it has one.
pub fn pack_cfa_f16_into(src: &[f32], dst: &mut [u16]) {
    assert_eq!(src.len(), dst.len(), "CFA packing requires equal slice lengths");
    #[cfg(target_arch = "aarch64")]
    {
        if std::arch::is_aarch64_feature_detected!("fp16") {
            // SAFETY: fp16 checked above; the NEON loop writes src.len() values and
            // dst.len() == src.len().
            unsafe { pack_cfa_f16_neon(src, dst) };
            return;
        }
    }
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx") && std::arch::is_x86_feature_detected!("f16c") {
            // SAFETY: avx and f16c checked above.
            unsafe { pack_cfa_f16_f16c(src, dst) };
            return;
        }
    }
    for (d, &v) in dst.iter_mut().zip(src) {
        *d = f32_to_f16(v);
    }
}

pub fn pack_cfa_f16(cfa: &[f32]) -> Vec<u16> {
    let mut out = vec![0u16; cfa.len()];
    pack_cfa_f16_into(cfa, &mut out);
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BayerPattern {
    Rggb = 0,
    Grbg = 1,
    Gbrg = 2,
    Bggr = 3,
}

pub(crate) fn check_calibrated(data: &[f32], path: &Path) -> Result<()> {
    // A reduction allows vectorization in the fused block pass.
    if data.iter().fold(0u32, |bits, v| bits.max(v.to_bits() & 0x7fff_ffff)) >= f32::INFINITY.to_bits() {
        return Err(StageError::new(format!("{}: non-finite calibrated pixels", path.display())));
    }
    Ok(())
}

impl BayerPattern {
    pub fn check_header(self, header: &crate::fits::FitsHeader, path: &Path) -> Result<()> {
        if let Some(tag) = header.get_str("BAYERPAT").filter(|tag| !tag.trim().is_empty()) {
            if Self::parse(tag) != Some(self) {
                return Err(StageError::new(format!(
                    "{}: BAYERPAT {tag} does not match {self:?}", path.display()
                )));
            }
        }
        Ok(())
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "RGGB" => Some(Self::Rggb),
            "GRBG" => Some(Self::Grbg),
            "GBRG" => Some(Self::Gbrg),
            "BGGR" => Some(Self::Bggr),
            _ => None,
        }
    }

    #[inline]
    pub fn color(self, x: usize, y: usize) -> u8 {
        let px = x & 1;
        let py = y & 1;
        match self {
            Self::Rggb => match (py, px) { (0, 0) => 0, (1, 1) => 2, _ => 1 },
            Self::Grbg => match (py, px) { (0, 1) => 0, (1, 0) => 2, _ => 1 },
            Self::Gbrg => match (py, px) { (1, 0) => 0, (0, 1) => 2, _ => 1 },
            Self::Bggr => match (py, px) { (1, 1) => 0, (0, 0) => 2, _ => 1 },
        }
    }

    pub fn as_u32(self) -> u32 {
        self as u32
    }
}

/// 2-pass RCD (directional color-difference) demosaicing on a source row band `[band_y0 .. band_y0 + band_h)`.
pub fn debayer_rcd_band_f16(
    cfa: &[u16],
    w: usize,
    h: usize,
    band_y0: usize,
    band_h: usize,
    bayer: BayerPattern,
) -> Vec<[f32; 3]> {
    debayer_rcd_rows_f16(cfa, 0, w, h, band_y0, band_h, bayer)
}

/// The same as [`debayer_rcd_band_f16`], but `rows` holds only frame rows
/// `[rows_y0 .. rows_y0 + rows.len() / w)`. Reads are clamped to the frame first, as for a full
/// frame, then to the rows held; with a margin of a few rows around the band the result is
/// identical to debayering the full frame.
pub fn debayer_rcd_rows_f16(
    rows: &[u16],
    rows_y0: usize,
    w: usize,
    h: usize,
    band_y0: usize,
    band_h: usize,
    bayer: BayerPattern,
) -> Vec<[f32; 3]> {
    let rows_h = (rows.len() / w).max(1) as isize;
    let at = |ix: isize, iy: isize| -> f32 {
        let cx = ix.clamp(0, (w - 1) as isize) as usize;
        let cy = iy.clamp(0, (h - 1) as isize);
        let ly = (cy - rows_y0 as isize).clamp(0, rows_h - 1) as usize;
        f16_to_f32(rows[ly * w + cx])
    };
    let mut green = vec![0.0f32; band_h * w];
    let eps = 1e-6f32;

    for dy in 0..band_h {
        let y = band_y0 + dy;
        let iy = y as isize;
        for x in 0..w {
            let ix = x as isize;
            let c = at(ix, iy);
            if bayer.color(x, y) == 1 {
                green[dy * w + x] = c;
                continue;
            }
            let n1 = at(ix, iy - 1);
            let s1 = at(ix, iy + 1);
            let w1 = at(ix - 1, iy);
            let e1 = at(ix + 1, iy);
            let n2 = at(ix, iy - 2);
            let s2 = at(ix, iy + 2);
            let w2 = at(ix - 2, iy);
            let e2 = at(ix + 2, iy);
            let nw = at(ix - 1, iy - 1);
            let ne = at(ix + 1, iy - 1);
            let sw = at(ix - 1, iy + 1);
            let se = at(ix + 1, iy + 1);

            let dv = (n1 - s1) * (n1 - s1)
                + (2.0 * c - n2 - s2) * (2.0 * c - n2 - s2) * 0.5
                + 0.5 * ((nw - sw) * (nw - sw) + (ne - se) * (ne - se));
            let dh = (w1 - e1) * (w1 - e1)
                + (2.0 * c - w2 - e2) * (2.0 * c - w2 - e2) * 0.5
                + 0.5 * ((nw - ne) * (nw - ne) + (sw - se) * (sw - se));

            let g_v = 0.5 * (n1 + s1) + 0.25 * (2.0 * c - n2 - s2);
            let g_h = 0.5 * (w1 + e1) + 0.25 * (2.0 * c - w2 - e2);
            let wv = 1.0 / (dv + eps);
            let wh = 1.0 / (dh + eps);
            let g = (wv * g_v + wh * g_h) / (wv + wh);
            let g_min = n1.min(s1).min(w1.min(e1));
            let g_max = n1.max(s1).max(w1.max(e1));
            green[dy * w + x] = g.clamp(g_min.min(g_min * 0.5), (g_max * 1.5).max(g_max + 1e-5));
        }
    }

    let at_g = |ix: isize, iy: isize| -> f32 {
        let cx = ix.clamp(0, (w - 1) as isize) as usize;
        let cy = (iy - band_y0 as isize).clamp(0, (band_h - 1) as isize) as usize;
        green[cy * w + cx]
    };

    let mut rgb = vec![[0.0f32; 3]; band_h * w];
    for dy in 0..band_h {
        let y = band_y0 + dy;
        let iy = y as isize;
        for x in 0..w {
            let ix = x as isize;
            let g = green[dy * w + x];
            let c = at(ix, iy);
            let col = bayer.color(x, y);
            let (r, b) = if col == 0 || col == 2 {
                let d_nw = at(ix - 1, iy - 1) - at_g(ix - 1, iy - 1);
                let d_ne = at(ix + 1, iy - 1) - at_g(ix + 1, iy - 1);
                let d_sw = at(ix - 1, iy + 1) - at_g(ix - 1, iy + 1);
                let d_se = at(ix + 1, iy + 1) - at_g(ix + 1, iy + 1);
                let dp = (d_nw - d_se) * (d_nw - d_se);
                let dq = (d_ne - d_sw) * (d_ne - d_sw);
                let wp = 1.0 / (dp + eps);
                let wq = 1.0 / (dq + eps);
                let opp_diff = (wp * 0.5 * (d_nw + d_se) + wq * 0.5 * (d_ne + d_sw)) / (wp + wq);
                let opp = (g + opp_diff).max(0.0);
                if col == 0 { (c, opp) } else { (opp, c) }
            } else {
                let d_w = at(ix - 1, iy) - at_g(ix - 1, iy);
                let d_e = at(ix + 1, iy) - at_g(ix + 1, iy);
                let d_n = at(ix, iy - 1) - at_g(ix, iy - 1);
                let d_s = at(ix, iy + 1) - at_g(ix, iy + 1);
                let h_val = (g + 0.5 * (d_w + d_e)).max(0.0);
                let v_val = (g + 0.5 * (d_n + d_s)).max(0.0);
                if bayer.color(x + 1, y) == 0 {
                    (h_val, v_val)
                } else {
                    (v_val, h_val)
                }
            };
            rgb[dy * w + x] = [r, g, b];
        }
    }
    rgb
}

pub struct CalibrationContext {
    pub width: usize,
    pub height: usize,
    pub bayer: BayerPattern,
    pub dark: Option<Vec<f32>>,
    pub bias: Option<Vec<f32>>,
    pub flat_norm: Option<Vec<f32>>,
    pub bad_pixels: Vec<usize>,
}

#[inline(always)]
fn median_small(nb: &[f32; 4], n: usize) -> f32 {
    match n {
        4 => {
            let a0 = nb[0].min(nb[1]);
            let b0 = nb[0].max(nb[1]);
            let c0 = nb[2].min(nb[3]);
            let d0 = nb[2].max(nb[3]);
            0.5 * (a0.max(c0) + b0.min(d0))
        }
        3 => nb[0].max(nb[1]).min(nb[1].max(nb[2])).min(nb[0].max(nb[2])),
        2 => 0.5 * (nb[0] + nb[1]),
        1 => nb[0],
        _ => 0.0,
    }
}

impl CalibrationContext {
    pub fn new(
        width: usize,
        height: usize,
        bayer: BayerPattern,
        dark: Option<Vec<f32>>,
        bias: Option<Vec<f32>>,
        flat: Option<Vec<f32>>,
        cc_sigma: f32,
    ) -> Result<Self> {
        let npix = width * height;
        if let Some(ref d) = dark {
            if d.len() != npix {
                return Err(StageError::new(format!(
                    "master dark size {} does not match lights {width}x{height}",
                    d.len()
                )));
            }
        }
        if let Some(ref b) = bias {
            if b.len() != npix {
                return Err(StageError::new(format!(
                    "master bias size {} does not match lights {width}x{height}",
                    b.len()
                )));
            }
        }
        let flat_norm = if let Some(fl) = flat {
            if fl.len() != npix {
                return Err(StageError::new(format!(
                    "master flat size {} does not match lights {width}x{height}",
                    fl.len()
                )));
            }
            let mut plane_meds = [1.0f32; 4];
            for sub in 0..4 {
                let sy = sub / 2;
                let sx = sub % 2;
                let mut sample = Vec::with_capacity(npix / 16);
                for y in (sy..height).step_by(4) {
                    for x in (sx..width).step_by(4) {
                        let v = fl[y * width + x];
                        if v.is_finite() && v > 1e-6 {
                            sample.push(v);
                        }
                    }
                }
                let m = median_f32(&mut sample);
                plane_meds[sub] = if m > 1e-6 { m } else { 1.0 };
            }
            let mut norm = vec![1.0f32; npix];
            for y in 0..height {
                for x in 0..width {
                    let sub = (y & 1) * 2 + (x & 1);
                    let v = fl[y * width + x] / plane_meds[sub];
                    norm[y * width + x] = if v.is_finite() && v > 0.05 { v } else { 1.0 };
                }
            }
            Some(norm)
        } else {
            None
        };

        let mut bad_pixels = Vec::new();
        if let Some(ref d) = dark {
            if cc_sigma > 0.0 {
                for sub in 0..4 {
                    let sy = sub / 2;
                    let sx = sub % 2;
                    let mut sample = Vec::with_capacity(npix / 16);
                    for y in (sy..height).step_by(4) {
                        for x in (sx..width).step_by(4) {
                            let v = d[y * width + x];
                            if v.is_finite() {
                                sample.push(v);
                            }
                        }
                    }
                    let med = median_f32(&mut sample);
                    let mut devs: Vec<f32> = sample.iter().map(|&v| (v - med).abs()).collect();
                    let sigma = 1.4826 * median_f32(&mut devs);
                    if sigma > 1e-7 {
                        let hi = med + cc_sigma * sigma;
                        let lo = med - cc_sigma * sigma;
                        for y in (sy..height).step_by(2) {
                            for x in (sx..width).step_by(2) {
                                let idx = y * width + x;
                                let v = d[idx];
                                if v > hi || v < lo {
                                    bad_pixels.push(idx);
                                }
                            }
                        }
                    }
                }
            }
        }

        bad_pixels.sort_unstable();

        Ok(Self {
            width,
            height,
            bayer,
            dark,
            bias,
            flat_norm,
            bad_pixels,
        })
    }

    pub fn calibrate_cfa(&self, cfa: &mut [f32]) {
        if let Some(ref d) = self.dark {
            for (v, &dv) in cfa.iter_mut().zip(d.iter()) {
                *v = (*v - dv).max(0.0);
            }
        } else if let Some(ref b) = self.bias {
            for (v, &bv) in cfa.iter_mut().zip(b.iter()) {
                *v = (*v - bv).max(0.0);
            }
        }
        if let Some(ref fl) = self.flat_norm {
            for (v, &fv) in cfa.iter_mut().zip(fl.iter()) {
                *v /= fv;
            }
        }
        let w = self.width;
        let h = self.height;
        if !self.bad_pixels.is_empty() && w >= 4 && h >= 4 {
            let mut replacements = Vec::with_capacity(self.bad_pixels.len());
            for &idx in &self.bad_pixels {
                let y = idx / w;
                let x = idx % w;
                let rep = if x >= 2 && x + 2 < w && y >= 2 && y + 2 < h {
                    let nb = [cfa[idx - 2], cfa[idx + 2], cfa[idx - 2 * w], cfa[idx + 2 * w]];
                    median_small(&nb, 4)
                } else {
                    let mut nb = [0.0f32; 4];
                    let mut n = 0;
                    if x >= 2 { nb[n] = cfa[idx - 2]; n += 1; }
                    if x + 2 < w { nb[n] = cfa[idx + 2]; n += 1; }
                    if y >= 2 { nb[n] = cfa[idx - 2 * w]; n += 1; }
                    if y + 2 < h { nb[n] = cfa[idx + 2 * w]; n += 1; }
                    median_small(&nb, n)
                };
                replacements.push(rep);
            }
            for (&idx, rep) in self.bad_pixels.iter().zip(replacements) {
                cfa[idx] = rep;
            }
        }
    }

    /// Calibrate a row window `[src_y0 .. src_y0 + src_rows)` in place, fixing bad pixels
    /// inside `[valid_y0 .. valid_y0 + valid_rows)`. When `src_y0 = valid_y0.saturating_sub(2)`
    /// and `src_y0 + src_rows = (valid_y0 + valid_rows + 2).min(self.height)`, the calibrated
    /// pixels in `[valid_y0 .. valid_y0 + valid_rows)` are bit-for-bit identical to
    /// [`Self::calibrate_cfa`] on the full frame.
    pub fn calibrate_cfa_rows(
        &self,
        cfa: &mut [f32],
        src_y0: usize,
        src_rows: usize,
        valid_y0: usize,
        valid_rows: usize,
    ) {
        let w = self.width;
        let h = self.height;
        let off = src_y0 * w;
        let len = src_rows * w;
        debug_assert_eq!(cfa.len(), len);

        if let Some(ref d) = self.dark {
            for (v, &dv) in cfa.iter_mut().zip(&d[off..off + len]) {
                *v = (*v - dv).max(0.0);
            }
        } else if let Some(ref b) = self.bias {
            for (v, &bv) in cfa.iter_mut().zip(&b[off..off + len]) {
                *v = (*v - bv).max(0.0);
            }
        }
        if let Some(ref fl) = self.flat_norm {
            for (v, &fv) in cfa.iter_mut().zip(&fl[off..off + len]) {
                *v /= fv;
            }
        }
        if !self.bad_pixels.is_empty() && w >= 4 && h >= 4 && valid_rows > 0 {
            let lo_idx = valid_y0 * w;
            let hi_idx = (valid_y0 + valid_rows) * w;
            let start = self.bad_pixels.partition_point(|&idx| idx < lo_idx);
            let end = self.bad_pixels.partition_point(|&idx| idx < hi_idx);
            if start < end {
                let mut replacements = Vec::with_capacity(end - start);
                for &idx in &self.bad_pixels[start..end] {
                    let y = idx / w;
                    let x = idx % w;
                    let local = idx - off;
                    let mut nb = [0.0f32; 4];
                    let mut n = 0;
                    if x >= 2 { nb[n] = cfa[local - 2]; n += 1; }
                    if x + 2 < w { nb[n] = cfa[local + 2]; n += 1; }
                    if y >= 2 { nb[n] = cfa[local - 2 * w]; n += 1; }
                    if y + 2 < h { nb[n] = cfa[local + 2 * w]; n += 1; }
                    let rep = median_small(&nb, n);
                    replacements.push((local, rep));
                }
                for (local, rep) in replacements {
                    cfa[local] = rep;
                }
            }
        }
    }
}

pub fn cfa_channel_stats(cfa: &[f32], w: usize, h: usize, bayer: BayerPattern) -> ([f32; 3], [f32; 3]) {
    // Subsample large frames on a 16-pixel grid (~32k–65k samples per channel: standard
    // error of the median < 0.005 sigma) while keeping a 4-pixel grid on small test frames.
    let step = cfa_stats_step(w, h);
    let est = (w / step + 1) * (h / step + 1);
    let mut chans = [
        Vec::with_capacity(est),
        Vec::with_capacity(est * 2),
        Vec::with_capacity(est),
    ];
    let c00 = bayer.color(0, 0) as usize;
    let c10 = bayer.color(1, 0) as usize;
    let c01 = bayer.color(0, 1) as usize;
    let c11 = bayer.color(1, 1) as usize;
    for y in (0..h).step_by(step) {
        let row0 = &cfa[y * w..(y + 1) * w];
        let has_y1 = y + 1 < h;
        let row1 = if has_y1 { &cfa[(y + 1) * w..(y + 2) * w] } else { row0 };
        for x in (0..w).step_by(step) {
            let v00 = row0[x];
            if v00.is_finite() { chans[c00].push(v00); }
            if x + 1 < w {
                let v10 = row0[x + 1];
                if v10.is_finite() { chans[c10].push(v10); }
            }
            if has_y1 {
                let v01 = row1[x];
                if v01.is_finite() { chans[c01].push(v01); }
                if x + 1 < w {
                    let v11 = row1[x + 1];
                    if v11.is_finite() { chans[c11].push(v11); }
                }
            }
        }
    }
    channel_stats_from_samples(&mut chans)
}

/// The step between the pixels that `cfa_channel_stats` samples, in both directions.
pub fn cfa_stats_step(w: usize, h: usize) -> usize {
    if w * h >= 2_000_000 { 16 } else { 4 }
}

/// Median and MAD of each colour from the samples of `cfa_channel_stats`. The samples are
/// overwritten. The result does not depend on the order of the samples.
pub fn channel_stats_from_samples(chans: &mut [Vec<f32>; 3]) -> ([f32; 3], [f32; 3]) {
    let mut meds = [0.0f32; 3];
    let mut mads = [1e-5f32; 3];
    for c in 0..3 {
        let m = median_f32(&mut chans[c]);
        meds[c] = m;
        for v in &mut chans[c] {
            *v = (*v - m).abs();
        }
        let d = median_f32(&mut chans[c]);
        mads[c] = if d > 1e-6 { d } else { 1e-6 };
    }
    (meds, mads)
}

#[cfg(test)]
mod master_tests {
    use super::*;

    fn frame(path: &Path, level: f32) {
        write_mono_f32_fits(path, 16, 16, &[level; 256], None, None, &[]).unwrap();
    }

    fn with_flats(test: impl FnOnce(&Path, &Path, &Path)) {
        let root = crate::paths::temp_beside(&std::env::temp_dir().join("darkroom-flat"));
        fs::create_dir(&root).unwrap();
        let flats = root.join("flats");
        let bias = root.join("bias.fit");
        fs::create_dir(&flats).unwrap();
        frame(&flats.join("one.fit"), 0.25);
        frame(&bias, 0.015625);
        test(&root.join("work"), &flats, &bias);
        fs::remove_dir_all(root).unwrap();
    }

    fn build(work: &Path, flats: &Path, bias: Option<&Path>) -> Result<Calibration> {
        prepare(Some(work), None, None, bias, Some(flats), false, false, |_| {})
    }

    #[test]
    fn banded_masters_match_whole_frames_including_flat_normalization() {
        with_flats(|work, flats, bias| {
            let (w, h) = (13, 11);
            let offsets: Vec<_> = (0..w * h).map(|i| (i % 7) as f32 / 64.0).collect();
            write_mono_f32_fits(bias, w, h, &offsets, None, None, &[]).unwrap();
            let mut files = Vec::new();
            for k in 0..7 {
                let path = flats.join(format!("{k}.fit"));
                let mut data: Vec<_> = (0..w * h)
                    .map(|i| ((13 * k + 5 * i) % 127) as f32 / 128.0)
                    .collect();
                if k == 5 {
                    data[4 * w + 1] = 12.0;
                }
                write_mono_f32_fits(&path, w, h, &data, None, None, &[]).unwrap();
                if k == 1 {
                    let mut bytes = fs::read(&path).unwrap();
                    let card = bytes[..crate::fits::BLOCK].chunks_exact_mut(80)
                        .find(|c| c.starts_with(b"BSCALE  ")).unwrap();
                    card[10..30].copy_from_slice(format!("{:>20}", "5.0D-1").as_bytes());
                    fs::write(&path, bytes).unwrap();
                }
                files.push(path);
            }

            let whole = work.with_extension("whole.fit");
            let banded = work.with_extension("banded.fit");
            for (kind, master_bias) in [("dark", None), ("flats", None), ("flats", Some(bias))] {
                stack_master_frames(kind, &files, &whole, master_bias).unwrap();
                // Four rows per band, three rows at the end and two flats per median batch.
                stack_master_banded(kind, &files, &banded, master_bias, 4 * w * 8 * files.len()).unwrap();
                assert_eq!(fs::read(&whole).unwrap(), fs::read(&banded).unwrap());
            }

            // Check the two-frame result independently using the whole-image decoder.
            let mut pair = files[..2].iter().map(|path| {
                let img = read_fits(path).unwrap();
                img.data.iter().zip(&offsets).map(|(v, b)| (v - b).max(0.0)).collect::<Vec<_>>()
            });
            let a = pair.next().unwrap();
            let b = pair.next().unwrap();
            let median = |v: &[f32]| median_f32(&mut v.iter().step_by(8).copied().collect::<Vec<_>>());
            let factor = median(&a) / median(&b);
            let expected: Vec<_> = a.iter().zip(&b).map(|(x, y)| (x + y * factor) / 2.0).collect();
            stack_master_banded("flats", &files[..2], &banded, Some(bias), 1).unwrap();
            assert_eq!(read_fits(&banded).unwrap().data, expected);
        });
    }

    #[test]
    fn banded_master_rejects_bad_inputs_without_replacing_output() {
        with_flats(|work, flats, _| {
            let paths = [flats.join("one.fit"), flats.join("bad.fit")];
            let out = work.with_extension("fit");
            frame(&out, 0.125);
            let original = fs::read(&out).unwrap();
            let reject = |message: &str| {
                let error = stack_master_banded("dark", &paths, &out, None, 1).unwrap_err();
                assert!(error.to_string().contains(message), "{error}");
                assert_eq!(fs::read(&out).unwrap(), original);
            };
            write_mono_f32_fits(&paths[1], 8, 32, &[0.0; 256], None, None, &[]).unwrap();
            reject("dimensions");
            frame(&paths[1], 0.5);
            let mut bytes = fs::read(&paths[1]).unwrap();
            let end = crate::fits::BLOCK + 256 * 4;
            bytes[end - 4..end].copy_from_slice(&f32::NAN.to_be_bytes());
            fs::write(&paths[1], &bytes).unwrap();
            reject("non-finite FITS pixels");
            fs::write(&paths[1], &bytes[..end - 1]).unwrap();
            reject("truncated");
        });
    }

    #[test]
    fn legacy_master_needs_online_rebuild_with_current_fits_scaling() {
        with_flats(|work, flats, _| {
            let raw = flats.join("one.fit");
            let mut bytes = fs::read(&raw).unwrap();
            let card = bytes[..crate::fits::BLOCK].chunks_exact_mut(80)
                .find(|c| c.starts_with(b"BSCALE  ")).unwrap();
            card[10..30].copy_from_slice(format!("{:>20}", "1.0D-1").as_bytes());
            fs::write(&raw, bytes).unwrap();

            // The old decoder silently used scale 1. The input and output
            // hashes are both authentic, but the old pixels are wrong.
            let master = master_path(work, "flats");
            frame(&master, 0.25);
            let mut old = master_params_json("flats", &resolve_path(flats), &[resolve_path(&raw)], None).unwrap();
            old.as_object_mut().unwrap().remove("fits_decoder");
            write_master_record(work, "flats", &old).unwrap();
            let settings = crate::config::resolve(work, None, &Default::default(), false).unwrap();
            let request = serde_json::json!({"flats":old["frames"]});
            let saved = serde_json::json!({"flats":{"frames":old["digest"]}});
            let verify = || crate::stack_sources::verify(work, &settings, &request, &saved);
            let offline = flats.with_file_name("offline");
            fs::rename(flats, &offline).unwrap();
            assert!(build(work, flats, None).unwrap_err().to_string().contains("Reconnect"));
            assert!(verify().is_err());
            assert_eq!(read_fits(&master).unwrap().data[0], 0.25);
            fs::rename(&offline, flats).unwrap();
            assert!(build(work, flats, None).unwrap().rebuilt);
            assert_eq!(read_fits(&master).unwrap().data[0], 0.025);
            assert!(!build(work, flats, None).unwrap().rebuilt);
            fs::rename(flats, &offline).unwrap();
            assert!(!build(work, flats, None).unwrap().rebuilt);
            verify().unwrap();
        });
    }

    #[test]
    fn master_migration_never_overwrites_untracked_or_modified_files() {
        with_flats(|work, flats, _| {
            let master = master_path(work, "flats");
            frame(&master, 0.5);
            let before = fs::read(&master).unwrap();
            assert!(build(work, flats, None).is_err());
            assert_eq!(fs::read(&master).unwrap(), before);
            write_master_record(work, "flats", &serde_json::json!({"frames":flats})).unwrap();
            frame(&master, 0.75);
            assert!(build(work, flats, None).is_err());
            assert_eq!(read_fits(&master).unwrap().data[0], 0.75);
        });
    }

    #[test]
    fn offline_flat_requires_the_same_bias() {
        with_flats(|work, flats, bias| {
            let original = build(work, flats, Some(bias)).unwrap().flats.unwrap();
            let bytes = fs::read(&original).unwrap();
            let disconnected = flats.with_file_name("offline");
            fs::rename(flats, &disconnected).unwrap();
            assert!(!build(work, flats, Some(bias)).unwrap().rebuilt);
            assert!(build(work, flats, None).is_err());
            frame(bias, 0.03125);
            let error = build(work, flats, Some(bias)).unwrap_err();
            assert!(error.to_string().contains("Reconnect the flats folder"));
            assert_eq!(fs::read(&original).unwrap(), bytes);
            fs::rename(disconnected, flats).unwrap();
            assert!(build(work, flats, Some(bias)).unwrap().rebuilt);
            assert_eq!(read_fits(&original).unwrap().data[0], 0.21875);
        });
    }

    #[test]
    fn offline_flat_distinguishes_no_bias_from_missing_provenance() {
        with_flats(|work, flats, bias| {
            build(work, flats, None).unwrap();
            fs::rename(flats, flats.with_file_name("offline")).unwrap();
            assert!(!build(work, flats, None).unwrap().rebuilt);
            assert!(build(work, flats, Some(bias)).is_err());

            let path = master_record_path(work, "flats");
            let mut record: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            record["params"].as_object_mut().unwrap().remove("bias");
            fs::write(&path, record.to_string()).unwrap();
            assert!(build(work, flats, None).is_err());
            record["params"]["bias"] = "none".into();
            fs::write(&path, record.to_string()).unwrap();
            assert!(!build(work, flats, None).unwrap().rebuilt);
            record.as_object_mut().unwrap().remove("output_sha256");
            fs::write(&path, record.to_string()).unwrap();
            assert!(build(work, flats, None).is_err());
        });
    }

    #[test]
    fn legacy_flat_with_only_a_bias_path_requires_rebuilding_online() {
        with_flats(|work, flats, bias| {
            let dark = bias.with_file_name("dark.fit");
            frame(&dark, 0.0625);
            let run = || prepare(Some(work), None, Some(&dark), Some(bias), Some(flats), false, false, |_| {});
            assert!(run().unwrap().bias.is_none()); // The flat still depends on the bias.
            let path = master_record_path(work, "flats");
            let mut record: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            record["params"]["bias"] = resolve_path(bias).display().to_string().into();
            fs::write(&path, record.to_string()).unwrap();
            let offline = flats.with_file_name("offline");
            fs::rename(flats, &offline).unwrap();
            assert!(run().is_err());
            fs::rename(&offline, flats).unwrap();
            assert!(run().unwrap().rebuilt);
            fs::rename(flats, &offline).unwrap();
            assert!(!run().unwrap().rebuilt);
            frame(bias, 0.03125);
            assert!(run().is_err());
        });
    }

    #[test]
    fn offline_flat_rejects_pending_bias_before_any_rebuild() {
        with_flats(|work, flats, bias| {
            let folder = bias.with_file_name("biases");
            fs::create_dir(&folder).unwrap();
            let raw = folder.join("one.fit");
            fs::rename(bias, &raw).unwrap();
            build(work, flats, Some(&folder)).unwrap();
            let master = master_path(work, "bias");
            let before = fs::read(&master).unwrap();
            fs::rename(flats, flats.with_file_name("offline")).unwrap();
            assert!(!build(work, flats, Some(&folder)).unwrap().rebuilt);
            frame(&raw, 0.03125);
            assert!(build(work, flats, Some(&folder)).is_err());
            assert_eq!(fs::read(master).unwrap(), before);
        });
    }
}

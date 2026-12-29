//! Pipeline stage orchestration, parameter recording, up-to-date skip logic, `init`, and `run`.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use sha1::{Digest, Sha1};

use crate::calib::{self, Calibration};
use crate::color::{run_color, ColorParams};
use crate::config::{
    self, camera_preset_names, is_preset_path, load_camera, parse_balance, parse_center,
    parse_crop_spec, render_config, resolve, CropSpec, Settings, Val, CONFIG_NAME,
};
use crate::darks;
use crate::error::{Result, StageError};
use crate::finish::{run_finish, FinishParams};
use crate::import::exposures;
use crate::mosaic;
use crate::onnx::{run_bge, run_deconv, run_denoise};
use crate::paths::{
    check_outputs, expand_str, logs_dir, require_file, resolve_path, write_bytes_atomic, StageLog,
};
use crate::register::Framing;
use crate::stack::{run_stack_mode, Interp, StackConfig};
use crate::stack_report::Report;
use crate::starnet;
use crate::stretch::{run_stretch, StretchParams};

pub const STAGES: &[&str] = &[
    "stack", "bge", "color", "denoise", "deconv", "stretch", "starnet", "finish",
];

pub const STACK_FILE: &str = "stack.fit";
pub const BGE_FILE: &str = "bge.fits";
pub const BGE_BG_FILE: &str = "bge_background.fits";
pub const SPCC_FILE: &str = "spcc.fit";
pub const DENOISED_FILE: &str = "denoised.fits";
pub const DENOISED_SKY_FILE: &str = "denoised_sky.fits";
pub const DECONVOLVED_FILE: &str = "deconvolved.fits";
pub const DECONVOLVED_SKY_FILE: &str = "deconvolved_sky.fits";
pub const STRETCHED_FIT: &str = "stretched.fit";
pub const STRETCHED_TIF: &str = "stretched.tif";
pub const STARLESS_FILE: &str = "starless.tif";
pub const FINAL_BASE: &str = "final";

pub fn algorithm_version(stage: &str) -> u32 {
    match stage {
        // 8: FITS calibration and light samples use D-exponent scaling.
        "stack" => 8,
        // Retry weak Gaia solutions before SPCC.
        "color" => 3,
        // Windows and Linux CPU fallback now runs one tile at a time, changing rounding.
        #[cfg(any(windows, target_os = "linux"))]
        "denoise" => 4,
        // The single-tile Core ML session can round differently from batch 8.
        #[cfg(target_os = "macos")]
        "denoise" if crate::onnx::denoise_batches().0 == 1 => 5,
        // 3: odd-stride tiles can no longer overrun the padded image.
        #[cfg(not(any(windows, target_os = "linux")))]
        "denoise" => 3,
        // 5: fit the midtone in the same shadow-normalized coordinates used for pixels.
        "stretch" => 5,
        // The locally derived CoreML graph can change floating-point rounding.
        #[cfg(all(target_os = "macos", not(feature = "cuda")))]
        "deconv" => 3,
        _ => 2, // v2 pure-Rust native pipeline
    }
}

// Resolve the glob once. A failed scan must not trigger the all-FITS fallback.
fn discover(subs: &Path, glob: &str, work: Option<&Path>) -> Result<(Vec<PathBuf>, bool)> {
    if exposures::is_list(subs) {
        return Ok((exposures::read(subs, work)?, true));
    }
    let files = darks::list_subs(subs, glob)?;
    if files.is_empty() && glob != "*.fit" {
        return Ok((darks::list_subs(subs, "*.fit")?, false));
    }
    Ok((files, true))
}

pub fn select_subs(subs: &Path, glob: &str) -> Result<(Vec<PathBuf>, bool)> {
    let (files, matched) = discover(subs, glob, None)?;
    Ok((if exposures::is_list(subs) { files } else { darks::unique_lights(files) }, matched))
}

pub fn selection_digest(files: &[PathBuf]) -> String {
    // A multi-night set can have the same camera filenames under different folders.
    let mut paths: Vec<_> = files.iter().collect();
    paths.sort_unstable();
    let mut h = Sha1::new();
    for path in paths {
        let name = path.as_os_str().as_encoded_bytes();
        h.update((name.len() as u64).to_le_bytes());
        h.update(name);
        // Light sessions can span tens of GB. Do not reread their pixels to
        // skip a stack. Track changes even when an importer restores mtime.
        if let Ok(meta) = fs::metadata(path) {
            h.update(meta.len().to_le_bytes());
            if let Some(t) = meta.modified().ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            {
                h.update(t.as_nanos().to_le_bytes());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                h.update(meta.ctime().to_le_bytes());
                h.update(meta.ctime_nsec().to_le_bytes());
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                h.update(meta.creation_time().to_le_bytes());
            }
        }
    }
    hex::encode(h.finalize())[..16].to_string()
}

pub fn sky_on(s: &Settings) -> bool {
    s.get_f64("denoise", "sky_strength") > 0.0
}

pub fn deconv_on(s: &Settings) -> bool {
    s.get_f64("deconv", "strength") > 0.0
}

pub fn starnet_needed(s: &Settings) -> bool {
    s.get_str("finish", "stars") != Some("keep")
}

pub fn stretch_source(s: &Settings) -> &'static str {
    if deconv_on(s) { DECONVOLVED_FILE } else { DENOISED_FILE }
}

pub fn stretch_sky_source(s: &Settings) -> Option<&'static str> {
    if !sky_on(s) {
        None
    } else if deconv_on(s) {
        Some(DECONVOLVED_SKY_FILE)
    } else {
        Some(DENOISED_SKY_FILE)
    }
}

pub fn finish_params_from_settings(s: &Settings) -> Result<FinishParams> {
    let crop = parse_crop_spec(s.get_str("finish", "crop"))?;
    let crop_center = match s.get_str("finish", "crop_center") {
        Some(cc) => Some(parse_center(cc)?),
        None => None,
    };
    Ok(FinishParams {
        gamma: s.get_f64("finish", "gamma"),
        star_strength: s.get_f64("finish", "star_strength"),
        mid: s.get_f64("finish", "mid"),
        sat: s.get_f64("finish", "sat"),
        yb: s.get_f64("finish", "yb"),
        core: s.get_f64("finish", "core"),
        sharpen: s.get_f64("finish", "sharpen"),
        sharpen_radius: s.get_f64("finish", "sharpen_radius"),
        black: s.get_f64("finish", "black"),
        black_knee: s.get_f64("finish", "black_knee"),
        chroma: s.get_f64("finish", "chroma"),
        hdr: s.get_f64("finish", "hdr"),
        green: s.get_f64("finish", "green"),
        erode: s.get_i64("finish", "erode").max(0) as usize,
        neutral: s.get_bool("finish", "neutral"),
        crop: crop.clone(),
        crop_center: if matches!(crop, CropSpec::Aspect(_, _)) {
            crop_center
        } else {
            None
        },
        crop_scale: s.get_f64("finish", "crop_scale"),
        stars: s.get_str("finish", "stars").unwrap_or("reduce").to_string(),
        blue_shift: s.get_f64("finish", "blue_shift"),
        core_white: s.get_f64("finish", "core_white"),
        palette: s.get_str("finish", "palette").unwrap_or("rgb").to_string(),
    })
}

pub struct StackTable {
    // One checked selection for the skip key, input timestamps and actual stack.
    files: Vec<PathBuf>,
    matched: bool,
    protected: Vec<PathBuf>,
    sources: serde_json::Value,
    pub subs: PathBuf,
    pub cal: Calibration,
    pub calibration_digest: Option<String>,
    pub dark_candidates: Vec<(f64, PathBuf)>,
    pub sub_glob: String,
    pub framing: Framing,
    pub crop_coverage: u8,
    pub keep_fwhm: f64,
    pub keep_round: f64,
    pub keep_bkg: f64,
    pub keep_stars: f64,
    pub mosaic: bool,
    pub mosaic_crop: String,
    pub focal: f64,
    pub pixel: f64,
    pub drizzle: usize,
    pub pixfrac: f32,
    pub cpu: bool,
}

fn calibration_paths<'a>(
    cal: &'a Calibration,
    candidates: &'a [(f64, PathBuf)],
) -> impl Iterator<Item = &'a PathBuf> {
    let other_darks = candidates.iter()
        .map(|(_, path)| path)
        .filter(move |&path| candidates.len() > 1 && Some(path) != cal.dark.as_ref());
    cal.dark.iter().chain(other_darks).chain(&cal.bias).chain(&cal.flats)
}

fn scan_error(work: Option<&Path>, error: StageError) -> StageError {
    let count = work.and_then(|w| fs::read(w.join("logs/stack.params.json")).ok())
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|v| v["params"]["subs_count"].as_u64());
    match count {
        Some(n) => StageError::new(format!("{error}. The previous stack used a selection of {n} exposures. Check the source folders before retrying.")),
        None => error,
    }
}

pub fn build_stack_table(s: &Settings, work: Option<&Path>, force_masters: bool) -> Result<StackTable> {
    stack_table(s, work, force_masters, None, "stack", false)
}

pub(crate) fn stack_for_output(s: &Settings, work: &Path, stem: &str, maps: bool) -> Result<StackTable> {
    stack_table(s, Some(work), false, None, stem, maps)
}

fn stack_table(
    s: &Settings, work: Option<&Path>, force_masters: bool, preview_dir: Option<&Path>,
    stem: &str, maps: bool,
) -> Result<StackTable> {
    validate_stem(stem, "stack")?;
    let subs_s = s.get_str("target", "subs").ok_or_else(|| {
        StageError::new(
            "the stack stage needs --subs and --dark (or --dark-library / --no-dark), or [target] subs and dark in darkroom.toml",
        )
    })?;
    let dark_s = s.get_str("target", "dark").ok_or_else(|| {
        StageError::new(
            "the stack stage needs --subs and --dark (or --dark-library / --no-dark), or [target] subs and dark in darkroom.toml",
        )
    })?;
    let subs = exposures::resolve(&expand_str(subs_s));
    if work.is_some_and(|w| resolve_path(w).starts_with(&subs)) {
        return Err(StageError::new("choose a work directory outside the raw subs folder"));
    }
    let glob = s.camera_meta.sub_glob.clone();
    let (lights, matched) = discover(&subs, &glob, work).map_err(|e| scan_error(work, e))?;
    if lights.is_empty() {
        return Err(scan_error(work, StageError::new(format!(
            "no FITS files (*.fit, *.fits, *.fts) in {}", subs.display()
        ))));
    }
    let files = if exposures::is_list(&subs) {
        lights.clone()
    } else {
        darks::unique_lights(lights.clone())
    };
    let mut sv = None;
    let mut dark_candidates = Vec::new();
    let mut library = None;
    let dark = if dark_s == "none" {
        println!("dark: none (stacking without dark subtraction)");
        None
    } else if dark_s == "auto" {
        let lib_s = s.get_str("target", "dark_library").ok_or_else(|| StageError::new(
            "dark = \"auto\" needs a dark library: set [target] dark_library or pass --dark-library DIR",
        ))?;
        let lib = expand_str(lib_s);
        let survey = darks::survey(&files)?;
        let (picked, candidates) = crate::stack_sources::pick_darks(&lib, s, &survey, |m| println!("{m}"))?;
        dark_candidates = candidates;
        sv = Some(survey);
        library = Some(resolve_path(&lib));
        Some(picked)
    } else {
        Some(resolve_path(&expand_str(dark_s)))
    };

    let bias_opt = s
        .get_str("target", "bias")
        .filter(|&v| v != "none")
        .map(|v| resolve_path(&expand_str(v)));
    let flats_opt = s
        .get_str("target", "flats")
        .filter(|&v| v != "none")
        .map(|v| resolve_path(&expand_str(v)));

    let supplied = [dark.as_deref(), bias_opt.as_deref(), flats_opt.as_deref()];
    let mosaic_on = s.get_bool("stack", "mosaic");
    let crop_coverage = s.get_i64("stack", "crop_coverage") as u8;
    let mosaic_crop = s.get_str("stack", "mosaic_crop").unwrap_or("auto");
    let protected: Vec<_> = supplied.iter().flatten().map(|p| p.to_path_buf())
        .chain(s.config_path.iter().cloned()).chain(library.iter().cloned()).collect();
    if let Some(w) = work {
        let work_dir = resolve_path(w);
        if supplied.into_iter().flatten().chain(library.as_deref())
            .any(|source| source.is_dir() && work_dir.starts_with(source))
        {
            return Err(StageError::new("choose a work directory outside the calibration frames"));
        }
        if preview_dir.is_none() {
            let inputs = lights.iter().chain([&subs]).chain(&protected)
                .chain(dark_candidates.iter().map(|(_, p)| p));
            crate::stack_guard::check(&work_dir, stem,
                mosaic_on && crop_coverage == 0 && mosaic_crop != "none",
                maps, supplied, inputs.map(PathBuf::as_path))?;
        }
    }
    let cal = if dark.is_some() || bias_opt.is_some() || flats_opt.is_some() {
        if sv.is_none() {
            sv = Some(darks::survey(&files)?);
        }
        calib::prepare_for_stack(
            work,
            sv.as_ref(),
            dark.as_deref(),
            bias_opt.as_deref(),
            flats_opt.as_deref(),
            dark_s == "auto",
            force_masters,
            preview_dir,
            |m| println!("{m}"),
        )?
    } else {
        Calibration::default()
    };

    let framing_s = s.get_str("stack", "framing").unwrap_or("min");
    let framing = if mosaic_on || crop_coverage > 0 {
        Framing::Max
    } else {
        Framing::parse(framing_s).unwrap_or(Framing::Min)
    };

    // A replacement master can carry an older timestamp than the existing stack.
    let mut master_hash = Sha1::new();
    let mut hashes = HashMap::new();
    for path in calibration_paths(&cal, &dark_candidates) {
        hashes.insert(path.as_path(), calib::hash_frame_identity(&mut master_hash, path, path)?);
    }
    let calibration_digest = (!hashes.is_empty()).then(|| hex::encode(master_hash.finalize()));
    let sources = if preview_dir.is_none() {
        crate::stack_sources::capture(&cal, supplied, &hashes, &dark_candidates, library.as_ref().and(sv.as_ref()))?
    } else {
        serde_json::Value::Null
    };
    Ok(StackTable {
        files, matched, protected, sources,
        subs,
        cal,
        calibration_digest,
        dark_candidates,
        sub_glob: glob,
        framing,
        crop_coverage,
        keep_fwhm: s.get_f64("stack", "keep_fwhm"),
        keep_round: s.get_f64("stack", "keep_round"),
        keep_bkg: s.get_f64("stack", "keep_bkg"),
        keep_stars: s.get_f64("stack", "keep_stars"),
        mosaic: mosaic_on,
        mosaic_crop: mosaic_crop.to_owned(),
        focal: s.get_f64("color", "focal"),
        pixel: s.get_f64("color", "pixel"),
        drizzle: s.get_i64("stack", "drizzle").max(1) as usize,
        pixfrac: s.get_f64("stack", "pixfrac") as f32,
        cpu: s.get_bool("stack", "cpu"),
    })
}

// ---------------------------------------------------------------- stage runners

pub(crate) fn validate_stem(stem: &str, default: &str) -> Result<()> {
    if stem == default {
        return Ok(());
    }
    let reserved = ["stack", "spcc", "stretched", "stretched_target", "stretched_sky",
        "stretched_mask", "starless", "final", "master_dark", "master_bias", "master_flat"];
    if stem.trim().is_empty() || stem.contains(['/', '\\', ':']) || stem == "." || stem == ".."
        || reserved.iter().any(|s| stem.eq_ignore_ascii_case(s))
    {
        return Err(StageError::new("--out must be a simple name in the work folder, distinct from other pipeline outputs"));
    }
    Ok(())
}

pub(crate) fn preview_stack(work: &Path, s: &Settings, frames: bool) -> Result<()> {
    let scratch = crate::paths::temp_beside(&std::env::temp_dir().join("darkroom-preview"));
    let mut dir = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dir.mode(0o700);
    }
    dir.create(&scratch)?;
    let result = stack_table(s, Some(work), false, Some(&scratch), "stack", false).and_then(|table| {
        stack_with_report(work, &table, "stack", Some(Report { only: true, frames }), false)
    });
    let cleanup = fs::remove_dir_all(&scratch);
    result?;
    cleanup?;
    Ok(())
}

pub fn run_stage_stack(work: &Path, table: &StackTable, out_stem: &str) -> Result<()> {
    stack_with_report(work, table, out_stem, None, false)
}

pub(crate) fn stack_with_report(
    work: &Path, table: &StackTable, out_stem: &str, report: Option<Report>, maps: bool,
) -> Result<()> {
    let work = resolve_path(work);
    let preview = report.is_some_and(|r| r.only);
    let sub_files = table.files.clone();
    if !preview {
        validate_stem(out_stem, "stack")?;
        let inputs = sub_files.iter().chain(&table.protected)
            .chain(calibration_paths(&table.cal, &table.dark_candidates));
        crate::stack_guard::check(&work, out_stem,
            table.mosaic && table.crop_coverage == 0 && table.mosaic_crop != "none",
            maps, [None; 3], inputs.map(PathBuf::as_path))?;
        fs::create_dir_all(&work)?;
    }
    if !table.matched {
        println!(
            "stack: no file in {} matches {}; stacking every FITS file there ({})",
            table.subs.display(),
            table.sub_glob,
            sub_files.len()
        );
    }

    if !table.mosaic {
        if let Some(sp) = mosaic::detect(&sub_files, table.focal, table.pixel) {
            if sp.is_mosaic {
                println!(
                    "WARNING: these subs look like a mosaic ({}), but [stack] mosaic is off; consider --mosaic",
                    sp.describe()
                );
            }
        }
    }

    let stacked = work.join(format!("{out_stem}.fit"));
    let mut slog = if preview { StageLog::stdout_only() } else { StageLog::create(&work, "stack")? };
    let cfg = StackConfig {
        subs: sub_files,
        out: stacked.clone(),
        dark: table.cal.dark.clone(),
        dark_candidates: table.dark_candidates.clone(),
        bias: table.cal.bias.clone(),
        flat: table.cal.flats.clone(),
        bayer_override: None,
        framing: table.framing,
        interp: Interp::Bicubic,
        keep_fwhm: table.keep_fwhm,
        keep_round: table.keep_round,
        keep_bkg: table.keep_bkg,
        keep_stars: table.keep_stars,
        sigma_low: 3.0,
        sigma_high: 3.0,
        cc_sigma: 3.0,
        force_cpu: table.cpu,
        ram_budget_bytes: stack_ram_budget(),
        overflow: stack_overflow(),
        mosaic: table.mosaic,
        focal: table.focal,
        pixel: table.pixel,
        drizzle: table.drizzle,
        pixfrac: table.pixfrac,
    };
    let mut depth = (table.mosaic && table.crop_coverage == 0 && table.mosaic_crop == "auto")
        .then(Vec::new);
    let Some(summary) = run_stack_mode(&cfg, report, maps, table.crop_coverage, depth.as_mut(), |m| slog.log(m))? else {
        return Ok(());
    };
    slog.log(&format!(
        "stack: {} frames stacked of {} ({}x{}, {}, {:.1}s)",
        summary.stacked,
        summary.total_subs,
        summary.width,
        summary.height,
        summary.backend,
        summary.total_secs
    ));
    if table.mosaic && table.crop_coverage == 0 && table.mosaic_crop != "none" {
        let full = work.join(format!("{out_stem}_full.fit"));
        mosaic::crop_to_data_with_depth(&stacked, &full, &table.mosaic_crop, depth, |m| slog.log(m))?;
    }
    check_outputs(&[stacked], &slog.path)
}

pub fn run_stage_bge(work: &Path, s: &Settings) -> Result<()> {
    let work = resolve_path(work);
    let src = require_file(&work.join(STACK_FILE), "stack (run `darkroom stack` first)")?;
    let dst = work.join(BGE_FILE);
    let bg_dst = work.join(BGE_BG_FILE);
    let mut slog = StageLog::create(&work, "bge")?;
    run_bge(
        &src,
        &dst,
        &bg_dst,
        s.get_f64("bge", "smoothing"),
        s.get_bool("bge", "residual_chroma"),
        s.get_bool("bge", "cpu"),
        |m| slog.log(m),
    )?;
    check_outputs(&[dst, bg_dst], &slog.path)
}

pub fn run_stage_color(work: &Path, s: &Settings) -> Result<()> {
    let work = resolve_path(work);
    let src = require_file(
        &work.join(BGE_FILE),
        "background-extracted image (run `darkroom bge` first)",
    )?;
    let dst = work.join(SPCC_FILE);
    let mut slog = StageLog::create(&work, "color")?;
    // Honour DRIZZLE scale recorded by `stack --drizzle 2` so plate solving uses the
    // effective upsampled pixel size (pixel / drizzle) automatically.
    let drizzle_scale = crate::fits::read_header(&src)
        .ok()
        .and_then(|h| h.get_f64("DRIZZLE"))
        .filter(|&d| d.is_finite() && d >= 1.0)
        .unwrap_or(1.0);
    let eff_pixel = s.get_f64("color", "pixel") / drizzle_scale;
    let cp = ColorParams {
        sensor: s.get_str("color", "sensor").unwrap_or("Sony IMX585").to_string(),
        filter: s.get_str("color", "filter").unwrap_or("UV/IR Block").to_string(),
        focal: s.get_f64("color", "focal"),
        pixel: eff_pixel,
        whiteref: s
            .get_str("color", "whiteref")
            .unwrap_or("Average Spiral Galaxy")
            .to_string(),
        narrowband: s.get_str("color", "narrowband").unwrap_or("none").to_string(),
    };
    run_color(&src, &dst, &cp, |m| slog.log(m))?;
    check_outputs(&[dst], &slog.path)
}

pub fn run_stage_denoise(work: &Path, s: &Settings, reuse_prediction: bool) -> Result<()> {
    let work = resolve_path(work);
    let src = require_file(
        &work.join(SPCC_FILE),
        "colour-calibrated image (run `darkroom color` first)",
    )?;
    let dst = work.join(DENOISED_FILE);
    let sky_dst = work.join(DENOISED_SKY_FILE);
    let sky_str = s.get_f64("denoise", "sky_strength");
    let sky = if sky_str > 0.0 {
        Some((sky_dst.as_path(), sky_str))
    } else {
        None
    };
    let mut slog = StageLog::create(&work, "denoise")?;
    run_denoise(
        &src,
        &dst,
        s.get_f64("denoise", "strength"),
        s.get_i64("denoise", "stride") as usize,
        s.get_bool("denoise", "cpu"),
        sky,
        reuse_prediction,
        |m| slog.log(m),
    )?;
    let mut outs = vec![dst];
    if sky.is_some() {
        outs.push(sky_dst);
    }
    check_outputs(&outs, &slog.path)
}

pub fn run_stage_deconv(work: &Path, s: &Settings) -> Result<()> {
    let work = resolve_path(work);
    let strength = s.get_f64("deconv", "strength");
    if !(strength > 0.0) {
        return Err(StageError::new(
            "deconvolution is off ([deconv] strength = 0); set [deconv] strength or pass --strength",
        ));
    }
    let src = require_file(
        &work.join(DENOISED_FILE),
        "denoised image (run `darkroom denoise` first)",
    )?;
    let dst = work.join(DECONVOLVED_FILE);
    let sky_src = work.join(DENOISED_SKY_FILE);
    let sky_dst = work.join(DECONVOLVED_SKY_FILE);
    let sky = if sky_on(s) {
        require_file(&sky_src, "denoised sky version (run `darkroom denoise` first)")?;
        Some((sky_src.as_path(), sky_dst.as_path()))
    } else {
        None
    };
    let mut slog = StageLog::create(&work, "deconv")?;
    run_deconv(
        &src,
        &dst,
        strength,
        s.get_auto_num("deconv", "psf").as_num(),
        s.get_bool("deconv", "cpu"),
        sky,
        |m| slog.log(m),
    )?;
    let mut outs = vec![dst];
    if sky.is_some() {
        outs.push(sky_dst);
    }
    check_outputs(&outs, &slog.path)
}

pub fn run_stage_stretch(work: &Path, s: &Settings) -> Result<()> {
    let work = resolve_path(work);
    let src_name = stretch_source(s);
    let src = require_file(&work.join(src_name), "input FITS for stretch")?;
    let sky_path = match stretch_sky_source(s) {
        Some(sn) => Some(require_file(&work.join(sn), "sky input FITS for stretch")?),
        None => None,
    };
    let sp = StretchParams {
        asinh: s.get_f64("stretch", "asinh"),
        shadows: s.get_f64("stretch", "shadows"),
        target_bg: s.get_f64("stretch", "target_bg"),
        sat: s.get_f64("stretch", "sat"),
        method: s.get_str("stretch", "method").unwrap_or("asinh").to_string(),
        ghs_d: s.get_f64("stretch", "ghs_d"),
        ghs_b: s.get_f64("stretch", "ghs_b"),
        ghs_hp: s.get_f64("stretch", "ghs_hp"),
        highlights: s.get_f64("stretch", "highlights"),
        ghs_sp: s.get_auto_num("stretch", "ghs_sp"),
        balance: s.get_str("stretch", "balance").unwrap_or("1,1,1").to_string(),
    };
    let mut slog = StageLog::create(&work, "stretch")?;
    run_stretch(&src, &work, sky_path.as_deref(), &sp, |m| slog.log(m))?;
    check_outputs(&stage_outputs(&work, "stretch", s), &slog.path)
}

pub fn run_stage_starnet(work: &Path, s: &Settings) -> Result<()> {
    starnet::run_starnet(work, s.get_str("starnet", "dir"))
}

pub fn run_stage_finish(work: &Path, s: &Settings, out_base: &str) -> Result<()> {
    let work = resolve_path(work);
    validate_stem(out_base, FINAL_BASE)?;
    let fp = finish_params_from_settings(s)?;
    let orig = require_file(
        &work.join(STRETCHED_TIF),
        "stretched TIFF (run `darkroom stretch` first)",
    )?;
    let sl = if fp.stars != "keep" {
        Some(require_file(
            &work.join(STARLESS_FILE),
            "starless TIFF (run `darkroom starnet` first)",
        )?)
    } else {
        None
    };
    let mut slog = StageLog::create(&work, "finish")?;
    run_finish(&orig, sl.as_deref(), &work.join(out_base), &fp, |m| slog.log(m))?;
    check_outputs(
        &[
            work.join(format!("{out_base}.tif")),
            work.join(format!("{out_base}.jpg")),
        ],
        &slog.path,
    )
}

// ---------------------------------------------------------------- skip logic & params

fn params_file(work: &Path, stage: &str) -> Result<PathBuf> {
    Ok(logs_dir(work)?.join(format!("{stage}.params.json")))
}

pub fn forget_params(work: &Path, stage: &str) -> Result<()> {
    // The encoders replace two separate files. If interrupted between renames,
    // do not let a mixed pair fall back to legacy validation on the next open.
    if stage == "finish" {
        return write_bytes_atomic(
            &params_file(work, stage)?,
            br#"{"stage":"finish","incomplete":true}"#,
        );
    }
    if let Ok(p) = params_file(work, stage) {
        let _ = fs::remove_file(p);
    }
    Ok(())
}

// Only files consumed downstream need content verification. The auxiliary
// previews and background map still participate in existence/mtime checks.
fn intermediates(stage: &str, params: &serde_json::Value) -> &'static [&'static str] {
    let dual = params.get("sky_strength").is_some();
    match stage {
        "bge" => &[BGE_FILE],
        "color" => &[SPCC_FILE],
        "denoise" if dual => &[DENOISED_FILE, DENOISED_SKY_FILE],
        "denoise" => &[DENOISED_FILE],
        "deconv" if dual => &[DECONVOLVED_FILE, DECONVOLVED_SKY_FILE],
        "deconv" => &[DECONVOLVED_FILE],
        "stretch" => &[STRETCHED_TIF],
        "starnet" => &[STARLESS_FILE],
        _ => &[],
    }
}

pub fn record_params(work: &Path, stage: &str, params: &serde_json::Value) -> Result<()> {
    let p = params_file(work, stage)?;
    let mut rec = serde_json::json!({
        "stage": stage,
        "darkroom": env!("CARGO_PKG_VERSION"),
        "algorithm": algorithm_version(stage),
        "params": params,
    });
    if stage == "stack" {
        rec["output_sha256"] = crate::models::sha256_file(&work.join(STACK_FILE))?.into();
    } else if stage == "finish" {
        rec["finals"] = crate::finals::fingerprints(work, &["final.jpg", "final.tif"])?;
        // Editors may reopen a finished photo without running any earlier
        // stage. Bind their source pixels to this particular finish, too.
        let inputs: &[&str] = if params["stars"] == "keep" {
            &[STRETCHED_TIF]
        } else {
            &[STRETCHED_TIF, STARLESS_FILE]
        };
        rec["edit_sources"] = crate::finals::fingerprints(work, inputs)?;
    } else {
        rec["artifacts"] = crate::finals::fingerprints(work, intermediates(stage, params))?;
    }
    write_bytes_atomic(
        &p,
        (serde_json::to_string_pretty(&rec).unwrap() + "\n").as_bytes(),
    )
}

// Record the requested inputs before automatic dark selection resolves them.
// Offline reuse must never mask a typo, a setting change or a failed re-stack.
fn stack_request(s: &Settings) -> serde_json::Value {
    let mut request = serde_json::Map::new();
    let crop = s.get_i64("stack", "crop_coverage") > 0;
    for ((section, key), value) in &s.values {
        // Preserve old records when disabled. The active crop fixes framing and orientation.
        if section == "stack" && ((!crop && key == "crop_coverage")
            || (crop && matches!(key.as_str(), "framing" | "mosaic_crop"))) {
            continue;
        }
        if section == "stack" || (section == "target" && key == "camera")
            || (section == "color" && matches!(key.as_str(), "focal" | "pixel") && s.get_bool("stack", "mosaic"))
        {
            let v = match value {
                Val::Bool(b) => serde_json::json!(b),
                Val::Int(i) => serde_json::json!(i),
                Val::Float(f) => serde_json::json!(f),
                Val::Str(t) => serde_json::json!(t),
                _ => continue,
            };
            request.insert(key.clone(), v);
        }
    }
    // Before auto, even single fields recorded the unused mosaic default as rotate.
    if !s.get_bool("stack", "mosaic") && request.get("mosaic_crop").is_some_and(|v| v == "auto") {
        request.insert("mosaic_crop".into(), "rotate".into());
    }
    for key in ["subs", "dark", "dark_library", "bias", "flats"] {
        if key == "dark_library" && s.get_str("target", "dark") != Some("auto") { continue; }
        if let Some(path) = s.get_str("target", key) {
            let name = match path {
                "auto" | "none" => path.to_owned(),
                _ if key == "subs" => exposures::resolve(&expand_str(path)).display().to_string(),
                _ => resolve_path(&expand_str(path)).display().to_string(),
            };
            request.insert(key.into(), name.into());
        }
    }
    request.insert("glob".into(), s.camera_meta.sub_glob.clone().into());
    serde_json::Value::Object(request)
}

fn offline_stack(work: &Path, s: &Settings) -> Result<bool> {
    let request = stack_request(s);
    let Some(subs) = request["subs"].as_str().map(Path::new) else { return Ok(false) };
    let offline = |path: &Path| matches!(path.try_exists(), Ok(false));
    let library_missing = request["dark_library"].as_str().is_some_and(|p| offline(Path::new(p)));
    let missing_master = ["dark", "bias", "flats"].iter().any(|&k| {
        request[k].as_str().is_some_and(|p| !matches!(p, "none" | "auto")
            && offline(Path::new(p)) && !calib::was_folder(Some(work), k, Path::new(p)))
    });
    if !offline(subs) && !library_missing && !missing_master { return Ok(false); }
    if exposures::is_list(subs) && exposures::read(subs, Some(work)).is_err() { return Ok(false); }
    let Ok(bytes) = fs::read(work.join("logs/stack.params.json")) else { return Ok(false) };
    let Ok(record) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return Ok(false) };
    let params = &record["params"];
    if record["algorithm"].as_u64() != Some(u64::from(algorithm_version("stack")))
        || params["request"] != request {
        return Ok(false);
    }
    if !offline(subs) {
        let files = select_subs(subs, &s.camera_meta.sub_glob).map_err(|e| scan_error(Some(work), e))?.0;
        if params["subs_digest"] != selection_digest(&files) { return Ok(false); }
    }
    let Some(expected) = record["output_sha256"].as_str() else { return Ok(false) };
    crate::stack_sources::verify(work, s, &request, &params["calibration_sources"])?;
    Ok(crate::models::sha256_file(&work.join(STACK_FILE)).is_ok_and(|digest| digest == expected))
}

pub fn stage_params(stage: &str, s: &Settings, table: Option<&StackTable>) -> serde_json::Value {
    let mut params = match stage {
        "stack" => {
            let t = table.expect("stack table required");
            let mut m = serde_json::Map::new();
            m.insert("request".into(), stack_request(s));
            if t.cpu {
                m.insert("cpu".into(), serde_json::json!(true));
            }
            m.insert("subs".into(), serde_json::json!(t.subs.display().to_string()));
            m.insert("subs_count".into(), serde_json::json!(t.files.len()));
            m.insert("subs_digest".into(), serde_json::json!(selection_digest(&t.files)));
            if !t.sources.is_null() {
                m.insert("calibration_sources".into(), t.sources.clone());
            }
            m.insert(
                "dark".into(),
                serde_json::json!(t
                    .cal
                    .dark
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "none".into())),
            );
            if let Some(ref b) = t.cal.bias {
                m.insert("bias".into(), serde_json::json!(b.display().to_string()));
            }
            if let Some(ref f) = t.cal.flats {
                m.insert("flats".into(), serde_json::json!(f.display().to_string()));
            }
            if let Some(digest) = &t.calibration_digest {
                m.insert("calibration_digest".into(), serde_json::json!(digest));
            }
            m.insert("framing".into(), serde_json::json!(format!("{:?}", t.framing).to_lowercase()));
            m.insert("keep_fwhm".into(), serde_json::json!(t.keep_fwhm));
            m.insert("keep_round".into(), serde_json::json!(t.keep_round));
            if t.keep_bkg < 100.0 {
                m.insert("keep_bkg".into(), serde_json::json!(t.keep_bkg));
            }
            if t.keep_stars < 100.0 {
                m.insert("keep_stars".into(), serde_json::json!(t.keep_stars));
            }
            if t.mosaic {
                m.insert("mosaic".into(), serde_json::json!(true));
                if t.crop_coverage == 0 {
                    m.insert("mosaic_crop".into(), serde_json::json!(t.mosaic_crop));
                }
                m.insert("focal".into(), serde_json::json!(t.focal));
                m.insert("pixel".into(), serde_json::json!(t.pixel));
                // Mosaics now match panels by offset only and feather frame edges, so a
                // mosaic stacked before that change has to be stacked again.
                m.insert("mosaic_blend".into(), serde_json::json!("offset-feather64"));
            }
            if t.dark_candidates.len() > 1 {
                // Per-sub dark matching: the darks in use, by temperature.
                let darks: Vec<String> = t
                    .dark_candidates
                    .iter()
                    .map(|(tc, p)| format!("{tc:.1}C {}", p.display()))
                    .collect();
                m.insert("dark_per_temp".into(), serde_json::json!(darks));
            }
            if t.drizzle > 1 {
                m.insert("drizzle".into(), serde_json::json!(t.drizzle));
                m.insert("pixfrac".into(), serde_json::json!(t.pixfrac));
            }
            serde_json::Value::Object(m)
        }
        "bge" => {
            let mut params = serde_json::json!({"smoothing": s.get_f64("bge", "smoothing")});
            if s.get_bool("bge", "residual_chroma") {
                params["residual_chroma"] = serde_json::json!(true);
            }
            if s.get_bool("bge", "cpu") {
                params["cpu"] = serde_json::json!(true);
            }
            params
        }
        "color" => {
            let mut m = serde_json::Map::new();
            for k in ["sensor", "filter", "catalog", "whiteref"] {
                m.insert(k.into(), serde_json::json!(s.get_str("color", k).unwrap_or("")));
            }
            m.insert("focal".into(), serde_json::json!(s.get_f64("color", "focal")));
            m.insert("pixel".into(), serde_json::json!(s.get_f64("color", "pixel")));
            if let Some(nb) = s.get_str("color", "narrowband") {
                if nb != "none" {
                    m.insert("narrowband".into(), serde_json::json!(nb));
                }
            }
            serde_json::Value::Object(m)
        }
        "denoise" => {
            let mut m = serde_json::Map::new();
            m.insert("strength".into(), serde_json::json!(s.get_f64("denoise", "strength")));
            let dstride = s.get_i64("denoise", "stride");
            // Recorded unless it is 128, the only stride before 10 December 2026. Work folders
            // denoised then have no `stride` key, so they rerun denoise once at the new default.
            if dstride != 128 {
                m.insert("stride".into(), serde_json::json!(dstride));
            }
            m.insert("cpu".into(), serde_json::json!(s.get_bool("denoise", "cpu")));
            if sky_on(s) {
                m.insert("sky_strength".into(), serde_json::json!(s.get_f64("denoise", "sky_strength")));
            }
            serde_json::Value::Object(m)
        }
        "deconv" => {
            let mut m = serde_json::Map::new();
            m.insert("strength".into(), serde_json::json!(s.get_f64("deconv", "strength")));
            m.insert(
                "psf".into(),
                match s.get_auto_num("deconv", "psf") {
                    config::AutoNum::Auto => serde_json::json!("auto"),
                    config::AutoNum::Num(v) => serde_json::json!(v),
                },
            );
            m.insert("cpu".into(), serde_json::json!(s.get_bool("deconv", "cpu")));
            if sky_on(s) {
                m.insert("sky_strength".into(), serde_json::json!(s.get_f64("denoise", "sky_strength")));
            }
            serde_json::Value::Object(m)
        }
        "stretch" => {
            let method = s.get_str("stretch", "method").unwrap_or("asinh");
            let mut m = serde_json::Map::new();
            let highlights = s.get_f64("stretch", "highlights");
            if highlights != 0.0 {
                m.insert("highlights".into(), serde_json::json!(highlights));
            }
            m.insert("shadows".into(), serde_json::json!(s.get_f64("stretch", "shadows")));
            m.insert("target_bg".into(), serde_json::json!(s.get_f64("stretch", "target_bg")));
            m.insert("sat".into(), serde_json::json!(s.get_f64("stretch", "sat")));
            if method == "asinh" {
                m.insert("asinh".into(), serde_json::json!(s.get_f64("stretch", "asinh")));
            } else {
                m.insert("method".into(), serde_json::json!(method));
                m.insert("ghs_d".into(), serde_json::json!(s.get_f64("stretch", "ghs_d")));
                m.insert("ghs_b".into(), serde_json::json!(s.get_f64("stretch", "ghs_b")));
                m.insert("ghs_hp".into(), serde_json::json!(s.get_f64("stretch", "ghs_hp")));
                m.insert(
                    "ghs_sp".into(),
                    match s.get_auto_num("stretch", "ghs_sp") {
                        config::AutoNum::Auto => serde_json::json!("auto"),
                        config::AutoNum::Num(v) => serde_json::json!(v),
                    },
                );
            }
            if let Ok(bal) = parse_balance(s.get_str("stretch", "balance").unwrap_or("1,1,1")) {
                if bal != [1.0, 1.0, 1.0] {
                    m.insert("balance".into(), serde_json::json!(bal));
                }
            }
            if deconv_on(s) {
                m.insert("input".into(), serde_json::json!(DECONVOLVED_FILE));
            }
            if sky_on(s) {
                m.insert("sky_strength".into(), serde_json::json!(s.get_f64("denoise", "sky_strength")));
                m.insert("sky_input".into(), serde_json::json!(stretch_sky_source(s)));
            }
            serde_json::Value::Object(m)
        }
        "starnet" => starnet_params(s),
        "finish" => {
            let mut v = serde_json::json!({
            "gamma": s.get_f64("finish", "gamma"),
            "star_strength": s.get_f64("finish", "star_strength"),
            "mid": s.get_f64("finish", "mid"),
            "sat": s.get_f64("finish", "sat"),
            "yb": s.get_f64("finish", "yb"),
            "core": s.get_f64("finish", "core"),
            "sharpen": s.get_f64("finish", "sharpen"),
            "sharpen_radius": s.get_f64("finish", "sharpen_radius"),
            "black": s.get_f64("finish", "black"),
            "erode": s.get_i64("finish", "erode"),
            "neutral": s.get_bool("finish", "neutral"),
            "crop": s.get_str("finish", "crop").unwrap_or("none"),
            "crop_center": s.get_str("finish", "crop_center"),
            "crop_scale": s.get_f64("finish", "crop_scale"),
            "stars": s.get_str("finish", "stars").unwrap_or("reduce"),
            "blue_shift": s.get_f64("finish", "blue_shift"),
            "core_white": s.get_f64("finish", "core_white"),
            });
            // Recorded only when set, so work directories from before the setting stay up to date.
            let knee = s.get_f64("finish", "black_knee");
            if knee != 0.0 {
                v["black_knee"] = serde_json::json!(knee);
            }
            for key in ["hdr", "green", "chroma"] {
                let x = s.get_f64("finish", key);
                if x != 0.0 {
                    v[key] = serde_json::json!(x);
                }
            }
            if let Some(pal) = s.get_str("finish", "palette") {
                if pal != "rgb" {
                    v["palette"] = serde_json::json!(pal);
                }
            }
            v
        }
        _ => serde_json::json!({}),
    };
    let model = match stage {
        "bge" => crate::models::BGE_SHA256,
        "denoise" => crate::models::DENOISE_SHA256,
        "deconv" => crate::models::DECONV_SHA256,
        _ => return params,
    };
    params["model"] = model.into();
    params["provider"] = if s.get_bool(stage, "cpu") {
        "cpu"
    } else if cfg!(feature = "cuda") {
        "cuda"
    } else if cfg!(target_os = "macos") {
        "coreml"
    } else if cfg!(windows) {
        "directml"
    } else {
        "cpu"
    }.into();
    params
}

fn stage_outputs(work: &Path, stage: &str, s: &Settings) -> Vec<PathBuf> {
    let mut names: Vec<&str> = match stage {
        "stack" => vec![STACK_FILE],
        "bge" => vec![BGE_FILE, BGE_BG_FILE],
        "color" => vec![SPCC_FILE],
        "denoise" => vec![DENOISED_FILE],
        "deconv" => vec![DECONVOLVED_FILE],
        "stretch" => vec![STRETCHED_FIT, STRETCHED_TIF, "stretched.jpg"],
        "starnet" => vec![STARLESS_FILE],
        "finish" => vec!["final.tif", "final.jpg"],
        _ => vec![],
    };
    if sky_on(s) {
        if stage == "denoise" {
            names.push(DENOISED_SKY_FILE);
        } else if stage == "deconv" {
            names.push(DECONVOLVED_SKY_FILE);
        } else if stage == "stretch" {
            names.extend(["stretched_mask.jpg", "stretched_target.jpg", "stretched_sky.jpg"]);
        }
    }
    names.into_iter().map(|n| work.join(n)).collect()
}

fn stage_inputs(work: &Path, stage: &str, s: &Settings, table: Option<&StackTable>) -> Vec<PathBuf> {
    match stage {
        "stack" => {
            let Some(t) = table else { return vec![] };
            // Calibration paths and contents have already been checked. Touching a
            // byte-identical master should not force another stack.
            t.files.clone()
        }
        "bge" => vec![work.join(STACK_FILE)],
        "color" => vec![work.join(BGE_FILE)],
        "denoise" => vec![work.join(SPCC_FILE)],
        "deconv" => {
            let mut v = vec![work.join(DENOISED_FILE)];
            if sky_on(s) { v.push(work.join(DENOISED_SKY_FILE)); }
            v
        }
        "stretch" => {
            let mut v = vec![work.join(stretch_source(s))];
            if let Some(sn) = stretch_sky_source(s) { v.push(work.join(sn)); }
            v
        }
        "starnet" => vec![work.join(STRETCHED_TIF)],
        "finish" => {
            let mut v = vec![work.join(STRETCHED_TIF)];
            if starnet_needed(s) { v.push(work.join(STARLESS_FILE)); }
            v
        }
        _ => vec![],
    }
}

fn mtime(p: &Path) -> Option<SystemTime> {
    fs::metadata(p).ok()?.modified().ok()
}

pub fn up_to_date(
    work: &Path,
    stage: &str,
    s: &Settings,
    table: Option<&StackTable>,
    params: &serde_json::Value,
) -> (bool, String) {
    let outs = stage_outputs(work, stage, s);
    for o in &outs {
        if !o.is_file() {
            return (
                false,
                format!("{} does not exist", o.file_name().unwrap_or_default().to_string_lossy()),
            );
        }
    }
    let rec_path = match params_file(work, stage) {
        Ok(p) => p,
        Err(_) => return (false, "no record of previous run".into()),
    };
    let Ok(text) = fs::read_to_string(&rec_path) else {
        return (false, "no record of the parameters of its last run".into());
    };
    let Ok(mut rec) = serde_json::from_str::<serde_json::Value>(&text) else {
        return (false, "unreadable parameter record".into());
    };
    let was_alg = rec.get("algorithm").and_then(|v| v.as_u64()).unwrap_or(1);
    if was_alg != u64::from(algorithm_version(stage)) {
        let now_alg = algorithm_version(stage);
        return (
            false,
            format!("darkroom's {stage} algorithm changed (version {was_alg} -> {now_alg})"),
        );
    }
    // Older stacks have the combined master digest but no independent
    // evidence. Only enrich a record when every original check still passes.
    let upgrade = stage == "stack" && rec["params"].is_object()
        && rec["params"].get("calibration_sources").is_none()
        && rec["params"]["calibration_digest"].is_string()
        && rec["output_sha256"].is_string() && params["calibration_sources"].is_object();
    if upgrade {
        rec["params"]["calibration_sources"] = params["calibration_sources"].clone();
    }
    if rec.get("params") != Some(params) {
        return (false, "parameters changed".into());
    }
    if stage == "stack" && !rec["output_sha256"].as_str().is_some_and(|expected| {
        crate::models::sha256_file(&work.join(STACK_FILE)).is_ok_and(|actual| actual == expected)
    }) {
        return (false, "saved stack changed".into());
    }
    if stage == "finish" {
        if let Err(e) = crate::finals::check(work, &rec) {
            return (false, e.to_string());
        }
    }
    if stage == "stack" && table.is_some_and(|t| t.cal.rebuilt) {
        return (false, "calibration masters rebuilt".into());
    }
    let ins = stage_inputs(work, stage, s, table);
    let oldest_out = outs.iter().filter_map(|p| mtime(p)).min();
    for inp in &ins {
        if !inp.exists() {
            return (
                false,
                format!("input {} does not exist", inp.file_name().unwrap_or_default().to_string_lossy()),
            );
        }
        if let (Some(im), Some(om)) = (mtime(inp), oldest_out) {
            if im > om {
                return (
                    false,
                    format!("{} is newer than output", inp.file_name().unwrap_or_default().to_string_lossy()),
                );
            }
        }
    }
    // Never certify legacy intermediate bytes on first sight. Recompute the
    // first unverified stage once and let ran_any refresh its descendants.
    for &name in intermediates(stage, params) {
        if !crate::finals::matches_file(work, name, &rec["artifacts"][name]).unwrap_or(false) {
            return (false, format!("{name} changed or has no recorded fingerprint"));
        }
    }
    if upgrade {
        // Preserve the verified output hash. A read-only project can still
        // reuse the online result, even if it cannot save the new evidence.
        let bytes = serde_json::to_vec_pretty(&rec).expect("JSON record");
        if let Err(err) = write_bytes_atomic(&rec_path, &bytes) {
            return (true, format!("could not save checks for offline reuse: {err}"));
        }
    }
    (true, String::new())
}

// ---------------------------------------------------------------- run & init

pub fn run_pipeline(
    work: &Path,
    s: &Settings,
    from: &str,
    to: &str,
    force: bool,
    from_explicit: bool,
) -> Result<()> {
    run_pipeline_observed(work, s, from, to, force, from_explicit, |_| {})
}

// The workspace helper handles exactly one job per process. CLI runs leave this
// unset. The callback can run on a Rayon worker during frame preparation.
type Progress = fn(&str, usize, usize);
static PROGRESS: std::sync::OnceLock<Progress> = std::sync::OnceLock::new();

pub fn set_progress_observer(observer: Progress) {
    let _ = PROGRESS.set(observer);
}

pub(crate) fn progress(unit: &str, done: usize, total: usize) {
    if let Some(report) = PROGRESS.get() {
        report(unit, done, total);
    }
}

/// Notify front ends only for stages that actually run.
pub fn run_pipeline_observed(
    work: &Path, s: &Settings, from: &str, to: &str, force: bool,
    from_explicit: bool, mut started: impl FnMut(&str),
) -> Result<()> {
    let work = resolve_path(work);
    let i = STAGES
        .iter()
        .position(|&x| x == from)
        .ok_or_else(|| StageError::new(format!("unknown stage {from:?}")))?;
    let j = STAGES
        .iter()
        .position(|&x| x == to)
        .ok_or_else(|| StageError::new(format!("unknown stage {to:?}")))?;
    if i > j {
        return Err(StageError::new(format!("--from {from} comes after --to {to}")));
    }
    let todo = &STAGES[i..=j];
    let force_all = force || from_explicit;
    let offline = todo.contains(&"stack") && !force_all && offline_stack(&work, s)?;
    let table = if todo.contains(&"stack") && !offline {
        Some(build_stack_table(s, Some(&work), force)?)
    } else {
        None
    };

    fs::create_dir_all(&work)?;
    let mut timings: Vec<(&str, f64)> = Vec::new();
    let mut ran_any = false;
    let mut starnet_checked = false;
    let use_starnet = starnet_needed(s);

    for (idx, &stage) in todo.iter().enumerate() {
        if stage == "stack" && offline {
            println!("-- stack: up to date, skipped (inputs offline, verified saved stack)");
            continue;
        }
        if stage == "starnet" && !use_starnet {
            println!("-- starnet: not needed ([finish] stars = \"keep\")");
            continue;
        }
        if stage == "deconv" && !deconv_on(s) {
            println!("-- deconv: off ([deconv] strength = 0)");
            continue;
        }
        let params = stage_params(stage, s, table.as_ref());
        let forced = force_all || ran_any;
        if !forced {
            let (ok, why) = up_to_date(&work, stage, s, table.as_ref(), &params);
            if ok {
                println!(
                    "-- {stage}: up to date, skipped{}",
                    if why.is_empty() { String::new() } else { format!(" ({why})") }
                );
                continue;
            }
            println!("-- {stage}: has to run ({why})");
        }
        if use_starnet && todo[idx..].contains(&"starnet") && !starnet_checked {
            let d = starnet::resolve_starnet_dir(s.get_str("starnet", "dir"))?;
            if let Some(b) = starnet::detect(&d) {
                starnet::require_runnable(&b)?;
            }
            starnet_checked = true;
        }
        forget_params(&work, stage)?;
        started(stage);
        println!("== {stage}");
        let t0 = Instant::now();
        match stage {
            "stack" => run_stage_stack(&work, table.as_ref().unwrap(), "stack")?,
            "bge" => run_stage_bge(&work, s)?,
            "color" => run_stage_color(&work, s)?,
            "denoise" => run_stage_denoise(&work, s, !force)?,
            "deconv" => run_stage_deconv(&work, s)?,
            "stretch" => run_stage_stretch(&work, s)?,
            "starnet" => run_stage_starnet(&work, s)?,
            "finish" => run_stage_finish(&work, s, FINAL_BASE)?,
            _ => unreachable!(),
        }
        let dt = t0.elapsed().as_secs_f64();
        println!("== {stage} done in {dt:.1}s");
        record_params(&work, stage, &params)?;
        timings.push((stage, dt));
        ran_any = true;
    }

    if !timings.is_empty() {
        let total: f64 = timings.iter().map(|(_, t)| *t).sum();
        let parts: Vec<String> = timings
            .iter()
            .map(|(k, v)| format!("{k} {v:.1}s"))
            .collect();
        println!("timings: {}, total {total:.1}s", parts.join(", "));
    } else {
        println!("nothing to do: every stage is up to date");
    }
    Ok(())
}

pub struct InitArgs {
    pub work: PathBuf,
    pub subs: PathBuf,
    pub dark: Option<PathBuf>,
    pub dark_library: Option<PathBuf>,
    pub no_dark: bool,
    pub bias: Option<PathBuf>,
    pub flats: Option<PathBuf>,
    pub camera: Option<String>,
    pub look: String,
    pub name: Option<String>,
    pub force: bool,
}

pub(crate) fn recipe_key_allowed(section: &str, key: &str) -> bool {
    matches!(section, "stretch" | "finish" | "denoise")
        || (section == "bge" && key == "residual_chroma")
        || (section == "stack" && matches!(key, "keep_fwhm" | "keep_round"))
}

pub fn run_init(a: &InitArgs) -> Result<()> {
    run_init_with_recipe(a, HashMap::new())
}

/// Save front-end processing choices alongside the detected session settings.
pub fn run_init_with_recipe(a: &InitArgs, recipe: HashMap<(String, String), Val>) -> Result<()> {
    let work = resolve_path(&a.work);
    let dest = work.join(CONFIG_NAME);
    if dest.exists() && !a.force {
        return Err(StageError::new(format!(
            "{} already exists; pass --force to overwrite it",
            dest.display()
        )));
    }
    let subs = exposures::resolve(&a.subs);
    if work.starts_with(&subs) {
        return Err(StageError::new("choose a work directory outside the raw subs folder"));
    }
    let every = if exposures::is_list(&subs) {
        exposures::read(&subs, Some(&work))?
    } else if !subs.is_dir() {
        return Err(StageError::new(format!(
            "subs directory not found: {}",
            subs.display()
        )));
    } else {
        darks::list_subs(&subs, "*.fit")?
    };
    if every.is_empty() {
        return Err(StageError::new(format!(
            "no FITS files (*.fit, *.fits, *.fts) in {}",
            subs.display()
        )));
    }

    let mut notes = Vec::new();
    let (camera, how) = if let Some(ref c) = a.camera {
        (Some(c.clone()), "given")
    } else {
        let mut presets = BTreeMap::new();
        for name in camera_preset_names() {
            if let Ok((_, meta, _, _)) = load_camera(name, None) {
                presets.insert(name.to_string(), meta);
            }
        }
        let det = darks::detect_camera(&every[0], &presets)?;
        if det.is_none() {
            notes.push("no camera preset matches these subs; using built-in defaults".to_string());
        }
        (det, "detected from the FITS header")
    };

    let preset_arg = |name: &str| -> String {
        if is_preset_path(name) {
            resolve_path(&expand_str(name)).display().to_string()
        } else {
            name.to_string()
        }
    };

    let mut base_ov = HashMap::new();
    if let Some(ref c) = camera {
        base_ov.insert(("target".into(), "camera".into()), Val::Str(preset_arg(c)));
    }
    base_ov.insert(("target".into(), "look".into()), Val::Str(preset_arg(&a.look)));
    let base = resolve(&work, None, &base_ov, false)?;
    let meta = &base.camera_meta;

    let (files, matched) = select_subs(&subs, &meta.sub_glob)?;
    if !matched {
        notes.push(format!(
            "no file in subs matches {}; using every FITS file",
            meta.sub_glob
        ));
    }
    let sv = darks::survey(&files)?;

    let mut explicit: HashMap<(String, String), Val> = HashMap::new();
    let target_name = a.name.clone().or_else(|| sv.object.clone());
    if let Some(ref n) = target_name {
        explicit.insert(("target".into(), "name".into()), Val::Str(n.clone()));
    }
    explicit.insert(("target".into(), "subs".into()), Val::Str(subs.display().to_string()));
    if a.no_dark {
        explicit.insert(("target".into(), "dark".into()), Val::Str("none".into()));
    } else if let Some(ref d) = a.dark {
        explicit.insert(("target".into(), "dark".into()), Val::Str(resolve_path(d).display().to_string()));
    } else if let Some(ref lib) = a.dark_library {
        explicit.insert(("target".into(), "dark".into()), Val::Str("auto".into()));
        explicit.insert(
            ("target".into(), "dark_library".into()),
            Val::Str(resolve_path(lib).display().to_string()),
        );
    } else {
        explicit.insert(("target".into(), "dark".into()), Val::Str("auto".into()));
        notes.push("no dark given: set [target] dark_library or dark before stacking".into());
    }
    if let Some(ref b) = a.bias {
        explicit.insert(("target".into(), "bias".into()), Val::Str(resolve_path(b).display().to_string()));
    }
    if let Some(ref f) = a.flats {
        explicit.insert(("target".into(), "flats".into()), Val::Str(resolve_path(f).display().to_string()));
    }
    for (k, v) in base_ov {
        explicit.insert(k, v);
    }

    if sv.filters.len() == 1 {
        if let Some(spcc_filt) = meta.filters.get(&sv.filters[0]) {
            explicit.insert(("color".into(), "filter".into()), Val::Str(spcc_filt.clone()));
        }
    }
    if let Some(foc) = sv.focal {
        explicit.insert(("color".into(), "focal".into()), Val::Float((foc * 10.0).round() / 10.0));
    }
    if let Some(pix) = sv.pixel {
        explicit.insert(("color".into(), "pixel".into()), Val::Float((pix * 100.0).round() / 100.0));
    }
    if let Some(sp) = mosaic::detect(
        &files,
        sv.focal.unwrap_or_else(|| base.get_f64("color", "focal")),
        sv.pixel.unwrap_or_else(|| base.get_f64("color", "pixel")),
    ) {
        if sp.is_mosaic {
            explicit.insert(("stack".into(), "mosaic".into()), Val::Bool(true));
            notes.push(format!("mosaic detected ({})", sp.describe()));
        }
    }

    for ((section, key), value) in recipe {
        if !recipe_key_allowed(&section, &key) {
            return Err(StageError::new("unexpected recipe section"));
        }
        explicit.insert((section, key), value);
    }
    let effective = resolve(&work, None, &explicit, false)?;
    let exp_str = match (sv.exposure(), sv.total_seconds()) {
        (Some(e), Some(tot)) => format!("{e} s each, {} in total", darks::format_duration(tot)),
        _ => "mixed".to_string(),
    };
    let head = vec![
        format!(
            "darkroom.toml for {}, written by `darkroom init`.",
            target_name.as_deref().unwrap_or("a new target")
        ),
        format!(
            "Subs: {} x {exp_str}; filter {}; camera {}.",
            sv.count,
            if sv.filters.is_empty() { "?".to_string() } else { sv.filters.join(", ") },
            camera.as_deref().unwrap_or("default")
        ),
    ];

    fs::create_dir_all(&work)?;
    let content = render_config(&explicit, &effective, &head);
    write_bytes_atomic(&dest, content.as_bytes())?;
    println!("wrote {}", dest.display());
    println!("  target        {}", target_name.as_deref().unwrap_or("not in header"));
    println!("  subs          {} frames", sv.count);
    println!("  exposure      {exp_str}");
    println!("  camera        {} ({how})", camera.as_deref().unwrap_or("no preset"));
    println!("  look          {}", a.look);
    for n in &notes {
        println!("NOTE: {n}");
    }
    println!(
        "next: review {}, then `darkroom run --work {}`",
        dest.file_name().unwrap_or_default().to_string_lossy(),
        a.work.display()
    );
    Ok(())
}


/// On a standard cgroup v2 mount any visible ancestor can impose a tighter
/// memory ceiling, including the mount root inside a cgroup namespace.
#[cfg(any(target_os = "linux", test))]
fn cgroup_memory_limit(membership: &str, root: &Path) -> Option<u64> {
    let group = membership.lines().find_map(|line| line.strip_prefix("0::/"))?;
    let mut path = root.to_path_buf();
    for component in Path::new(group).components() {
        let std::path::Component::Normal(name) = component else { return None };
        path.push(name);
    }
    path.ancestors()
        .take_while(|dir| dir.starts_with(root))
        .filter_map(|dir| fs::read_to_string(dir.join("memory.max")).ok()?.trim().parse().ok())
        .min()
}

/// Physical memory available on the host. The frame budget is only one part of peak use.
pub(crate) fn physical_memory() -> Option<u64> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        // SAFETY: sysconf takes only a selector and returns -1 on failure.
        let (pages, bytes) = unsafe {
            (libc::sysconf(libc::_SC_PHYS_PAGES), libc::sysconf(libc::_SC_PAGESIZE))
        };
        let physical = u64::try_from(pages).ok()?.checked_mul(u64::try_from(bytes).ok()?)?;
        #[cfg(target_os = "linux")]
        if let Some(limit) = fs::read_to_string("/proc/self/cgroup").ok()
            .and_then(|s| cgroup_memory_limit(&s, Path::new("/sys/fs/cgroup")))
        {
            return Some(physical.min(limit));
        }
        Some(physical)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut status = MEMORYSTATUSEX::default();
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        // SAFETY: the struct has its documented length and remains live for this call.
        (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status.ullTotalPhys)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    None
}

fn automatic_budget(physical: Option<u64>) -> usize {
    (physical.unwrap_or(8 << 30) / 4).min(16_000_000_000) as usize
}

#[test]
fn automatic_cache_leaves_space_for_working_buffers() {
    for gb in [8, 16, 32] {
        assert_eq!(automatic_budget(Some(gb << 30)), (gb as usize / 4) << 30);
    }
    assert_eq!(automatic_budget(Some(128 << 30)), 16_000_000_000);
}

#[test]
fn cgroup_ceiling_includes_parents_and_ignores_unlimited_or_missing_files() {
    let root = crate::paths::temp_beside(&std::env::temp_dir().join("cgroup"));
    let leaf = root.join("session").join("worker");
    fs::create_dir_all(&leaf).unwrap();
    let membership = "3:cpu:/other\n0::/session/worker\n";
    assert_eq!(cgroup_memory_limit(membership, &root), None);
    fs::write(leaf.join("memory.max"), "max\n").unwrap();
    fs::write(root.join("session/memory.max"), "8589934592\n").unwrap();
    fs::write(root.join("memory.max"), "17179869184\n").unwrap();
    assert_eq!(cgroup_memory_limit(membership, &root), Some(8 << 30));
    assert_eq!(cgroup_memory_limit("0::/\n", &root), Some(16 << 30));
    fs::write(leaf.join("memory.max"), "4294967296\n").unwrap();
    assert_eq!(cgroup_memory_limit(membership, &root), Some(4 << 30));
    assert_eq!(cgroup_memory_limit("0::/../outside\n", &root), None);
    assert_eq!(cgroup_memory_limit("3:cpu:/session\n", &root), None);
    fs::remove_dir_all(root).unwrap();
}

fn stack_ram_budget() -> usize {
    std::env::var("DARKROOM_STACK_RAM_GB")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|g| g.is_finite() && *g >= 0.0)
        .map(|g| (g * 1e9) as usize)
        .unwrap_or_else(|| automatic_budget(physical_memory()))
}

/// How `stack` handles frames over the RAM budget: the platform's faster way, or
/// DARKROOM_STACK_OVERFLOW = `tempfile` or `subs`.
fn stack_overflow() -> crate::stack::Overflow {
    use crate::stack::Overflow;
    match std::env::var("DARKROOM_STACK_OVERFLOW").ok().as_deref().map(str::trim) {
        Some("tempfile") => Overflow::TempFile,
        Some("subs") => Overflow::ReadSubs,
        _ => Overflow::for_platform(),
    }
}

/// What decides the starless image: which StarNet program ran (kind and executable size and
/// modification time, so an upgrade reruns the stage). No paths, so the record stays portable.
fn starnet_params(s: &Settings) -> serde_json::Value {
    let Some(b) = starnet::resolve_starnet_dir(s.get_str("starnet", "dir"))
        .ok()
        .and_then(|d| starnet::detect(&d))
    else {
        return serde_json::json!({ "program": "not found" });
    };
    let (size, mtime) = std::fs::metadata(b.exe())
        .map(|m| {
            let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            (m.len(), t.map(|d| d.as_secs()).unwrap_or(0))
        })
        .unwrap_or((0, 0));
    serde_json::json!({ "program": b.label(), "exe_size": size, "exe_mtime": mtime })
}

//! Fast session quality inspector (`darkroom inspect --subs DIR`).
//!
//! Runs parallel CFA star detection and background analysis on light subs without
//! stacking or writing any files, reporting FWHM, roundness, star count, sky
//! background, sensor temperature, and flagging outlier/cloud/focus-drift subs.

use std::path::{Path, PathBuf};
use std::time::Instant;

use rayon::prelude::*;
use serde::Serialize;

use crate::calib::{BayerPattern, CalibrationContext};
use crate::darks;
use crate::error::{Result, StageError};
use crate::fits::{read_fits, read_fits_into, read_fits_raw, read_header};
use crate::stars::{analyze_cfa_with_count, analyze_lum_with_count, QUALITY_STAR_LIMIT, REGISTRATION_STAR_LIMIT};

#[derive(Debug, Clone, Serialize)]
pub struct FrameReport {
    pub file: String,
    pub fwhm: f64,
    pub roundness: f64,
    pub stars: usize,
    pub bkg: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date_obs: Option<String>,
    pub flags: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MetricSummary {
    pub min: f64,
    pub median: f64,
    pub p90: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct InspectSummary {
    pub subs_dir: String,
    pub total_subs: usize,
    pub width: usize,
    pub height: usize,
    pub bayer: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exposure_s: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_min_c: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_max_c: Option<f64>,
    pub fwhm: MetricSummary,
    pub roundness: MetricSummary,
    pub stars: MetricSummary,
    pub bkg: MetricSummary,
    pub flagged_count: usize,
    pub elapsed_s: f64,
    pub frames: Vec<FrameReport>,
}

fn percentile_sorted(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p.clamp(0.0, 1.0)).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn summarize(vals: &[f64]) -> MetricSummary {
    let mut s: Vec<f64> = vals.iter().copied().filter(|v| v.is_finite()).collect();
    s.sort_by(|a, b| a.total_cmp(b));
    if s.is_empty() {
        return MetricSummary {
            min: 0.0,
            median: 0.0,
            p90: 0.0,
            max: 0.0,
        };
    }
    MetricSummary {
        min: s[0],
        median: percentile_sorted(&s, 0.50),
        p90: percentile_sorted(&s, 0.90),
        max: *s.last().unwrap(),
    }
}

fn mad_f64(vals: &[f64], med: f64) -> f64 {
    let mut devs: Vec<f64> = vals
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .map(|v| (v - med).abs())
        .collect();
    devs.sort_by(|a, b| a.total_cmp(b));
    if devs.is_empty() {
        0.0
    } else {
        1.4826 * percentile_sorted(&devs, 0.50)
    }
}

pub fn inspect_subs(
    subs_dir: &Path,
    sub_glob: Option<&str>,
    dark_path: Option<&Path>,
) -> Result<InspectSummary> {
    let glob = sub_glob.unwrap_or("*.fit*");
    let files = darks::unique_lights(darks::list_subs(subs_dir, glob)?);
    if files.is_empty() {
        return Err(StageError::new(format!(
            "no FITS files matching '{glob}' in {}",
            subs_dir.display()
        )));
    }

    inspect_binned(subs_dir, &files, dark_path, |_, _, _, _| {})
}

/// Inspect an explicit ordered selection. The observer can sample calibrated
/// pixels while they are still in the worker's buffer, without rereading FITS.
pub fn inspect_files(
    subs_dir: &Path,
    files: &[PathBuf],
    dark_path: Option<&Path>,
    observe: impl Fn(usize, &[f32], usize, usize) + Sync,
) -> Result<InspectSummary> {
    inspect_selection(subs_dir, files, dark_path, Pixels::Cfa, observe)
}

/// The observer receives the same 2×2 means used for detection. Width and
/// height describe the original frame, including any unpaired last row/column.
pub(crate) fn inspect_binned(
    subs_dir: &Path,
    files: &[PathBuf],
    dark_path: Option<&Path>,
    observe: impl Fn(usize, &[f32], usize, usize) + Sync,
) -> Result<InspectSummary> {
    inspect_selection(subs_dir, files, dark_path, Pixels::Binned, observe)
}

enum Pixels { Cfa, Binned }

fn inspect_selection(
    subs_dir: &Path,
    files: &[PathBuf],
    dark_path: Option<&Path>,
    pixels: Pixels,
    observe: impl Fn(usize, &[f32], usize, usize) + Sync,
) -> Result<InspectSummary> {
    let t0 = Instant::now();
    let first = read_header(files.first().ok_or_else(|| StageError::new("No exposures"))?)?;
    let (w, h) = (first.width, first.height);
    if w == 0 || h == 0 || w.checked_mul(h).is_none() {
        return Err(StageError::new("Invalid exposure dimensions"));
    }
    let bayer_str = first.get_str("BAYERPAT").unwrap_or("GRBG").to_string();
    let bayer = BayerPattern::parse(&bayer_str)
        .unwrap_or(BayerPattern::Grbg);
    let exposure_s = first.get_f64("EXPTIME").or_else(|| first.get_f64("EXPOSURE"));
    let dark = dark_path.map(read_fits).transpose()?.map(|image| image.data);
    let calib = CalibrationContext::new(w, h, bayer, dark, None, None, 3.0)?;

    let rel_name = |p: &PathBuf| -> String {
        p.strip_prefix(subs_dir)
            .unwrap_or(p.as_path())
            .display()
            .to_string()
    };

    let raw_frames: Vec<Result<FrameReport>> = files
        .par_iter()
        .enumerate()
        .map_init(
            || (Vec::<u8>::new(), Vec::<f32>::new(), Vec::<f32>::new()),
            |(raw_buf, cfa_buf, lum_buf), (index, path)| {
                let hdr = match pixels {
                    Pixels::Binned => read_fits_raw(path, raw_buf)?,
                    Pixels::Cfa => read_fits_into(path, raw_buf, cfa_buf)?,
                };
                bayer.check_header(&hdr, path)?;
                if hdr.width != w || hdr.height != h || hdr.channels != 1 {
                    return Err(StageError::new(format!(
                        "{}: dimensions {}x{} do not match first sub {w}x{h}",
                        path.display(),
                        hdr.width,
                        hdr.height
                    )));
                }
                let m = match pixels {
                    Pixels::Binned => {
                        let (med, mad) = crate::stack::pass1_blocks(
                            raw_buf, &hdr, path, &calib, bayer, cfa_buf, lum_buf, None,
                        )?;
                        observe(index, lum_buf, w, h);
                        analyze_lum_with_count(
                            lum_buf, w / 2, h / 2, med, mad, REGISTRATION_STAR_LIMIT, QUALITY_STAR_LIMIT,
                        )
                    }
                    Pixels::Cfa => {
                        calib.calibrate_cfa(cfa_buf);
                        crate::calib::check_calibrated(cfa_buf, path)?;
                        observe(index, cfa_buf, w, h);
                        analyze_cfa_with_count(
                            cfa_buf, w, h, bayer, REGISTRATION_STAR_LIMIT, QUALITY_STAR_LIMIT, lum_buf,
                        )
                    }
                };
                let temp_c = hdr
                    .get_f64("CCD-TEMP")
                    .or_else(|| hdr.get_f64("SET-TEMP"));
                let date_obs = hdr.get_str("DATE-OBS").map(|s| s.to_string());
                Ok(FrameReport {
                    file: rel_name(path),
                    fwhm: m.fwhm,
                    roundness: m.roundness,
                    stars: m.quality_star_count,
                    bkg: m.bkg,
                    temp_c,
                    date_obs,
                    flags: Vec::new(),
                })
            },
        )
        .collect();

    let mut frames = Vec::with_capacity(raw_frames.len());
    for r in raw_frames {
        frames.push(r?);
    }

    let fwhms: Vec<f64> = frames.iter().map(|f| f.fwhm).collect();
    let rounds: Vec<f64> = frames.iter().map(|f| f.roundness).collect();
    let star_counts: Vec<f64> = frames.iter().map(|f| f.stars as f64).collect();
    let bkgs: Vec<f64> = frames.iter().map(|f| f.bkg).collect();
    let temps: Vec<f64> = frames.iter().filter_map(|f| f.temp_c).collect();

    let fwhm_sum = summarize(&fwhms);
    let round_sum = summarize(&rounds);
    let stars_sum = summarize(&star_counts);
    let bkg_sum = summarize(&bkgs);

    let fwhm_mad = mad_f64(&fwhms, fwhm_sum.median);
    let round_mad = mad_f64(&rounds, round_sum.median);
    let bkg_mad = mad_f64(&bkgs, bkg_sum.median);

    let fwhm_hi = (fwhm_sum.median + 3.5 * fwhm_mad).max(fwhm_sum.median * 1.35);
    let round_lo = (round_sum.median - 3.5 * round_mad).min(0.65);
    let bkg_hi = (bkg_sum.median + 4.0 * bkg_mad).max(bkg_sum.median * 1.45);
    let stars_lo = (stars_sum.median * 0.45).max(8.0);

    let mut flagged_count = 0usize;
    for f in &mut frames {
        if f.fwhm > fwhm_hi || f.fwhm >= 90.0 {
            f.flags.push("high-fwhm".into());
        }
        if f.roundness < round_lo {
            f.flags.push("trailed".into());
        }
        if f.bkg > bkg_hi {
            f.flags.push("bright-sky".into());
        }
        if (f.stars as f64) < stars_lo {
            f.flags.push("few-stars".into());
        }
        if !f.flags.is_empty() {
            flagged_count += 1;
        }
    }

    let (temp_min_c, temp_max_c) = if temps.is_empty() {
        (None, None)
    } else {
        let lo = temps.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = temps.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (Some(lo), Some(hi))
    };

    Ok(InspectSummary {
        subs_dir: subs_dir.display().to_string(),
        total_subs: frames.len(),
        width: w,
        height: h,
        bayer: bayer_str,
        exposure_s,
        temp_min_c,
        temp_max_c,
        fwhm: fwhm_sum,
        roundness: round_sum,
        stars: stars_sum,
        bkg: bkg_sum,
        flagged_count,
        elapsed_s: t0.elapsed().as_secs_f64(),
        frames,
    })
}

pub fn run_inspect(
    subs_dir: &Path,
    sub_glob: Option<&str>,
    dark_path: Option<&Path>,
    json: bool,
) -> Result<()> {
    let summary = inspect_subs(subs_dir, sub_glob, dark_path)?;
    if json {
        let out = serde_json::to_string_pretty(&summary)
            .map_err(|e| StageError::new(format!("json serialize: {e}")))?;
        println!("{out}");
        return Ok(());
    }

    let exp = summary
        .exposure_s
        .map(|e| format!("{e:.0}s"))
        .unwrap_or_else(|| "?".into());
    let temp = match (summary.temp_min_c, summary.temp_max_c) {
        (Some(lo), Some(hi)) if (hi - lo).abs() < 0.05 => format!("{lo:.1} C"),
        (Some(lo), Some(hi)) => format!("{lo:.1}..{hi:.1} C"),
        _ => "n/a".into(),
    };

    println!(
        "inspect: {} subs ({}x{}, {}, {}, temp {}) in {:.2}s",
        summary.total_subs, summary.width, summary.height, summary.bayer, exp, temp, summary.elapsed_s
    );
    println!();
    println!(
        "  {:<12} {:>9} {:>9} {:>9} {:>9}",
        "Metric", "Min", "Median", "P90", "Max"
    );
    println!("  {}", "-".repeat(52));
    println!(
        "  {:<12} {:>9.2} {:>9.2} {:>9.2} {:>9.2}",
        "FWHM (px)", summary.fwhm.min, summary.fwhm.median, summary.fwhm.p90, summary.fwhm.max
    );
    println!(
        "  {:<12} {:>9.3} {:>9.3} {:>9.3} {:>9.3}",
        "Roundness",
        summary.roundness.min,
        summary.roundness.median,
        summary.roundness.p90,
        summary.roundness.max
    );
    println!(
        "  {:<12} {:>9.0} {:>9.0} {:>9.0} {:>9.0}",
        "Stars", summary.stars.min, summary.stars.median, summary.stars.p90, summary.stars.max
    );
    println!(
        "  {:<12} {:>9.5} {:>9.5} {:>9.5} {:>9.5}",
        "Sky bkg", summary.bkg.min, summary.bkg.median, summary.bkg.p90, summary.bkg.max
    );

    if summary.flagged_count == 0 {
        println!("\n  No outlier subs detected — all {} subs look consistent.", summary.total_subs);
    } else {
        let pct_good = 100.0 * (summary.total_subs - summary.flagged_count) as f64 / summary.total_subs as f64;
        println!(
            "\n  Flagged {} / {} subs ({:.1}% clean):",
            summary.flagged_count, summary.total_subs, pct_good
        );
        let mut flagged: Vec<&FrameReport> = summary
            .frames
            .iter()
            .filter(|f| !f.flags.is_empty())
            .collect();
        flagged.sort_by(|a, b| {
            b.flags
                .len()
                .cmp(&a.flags.len())
                .then_with(|| b.fwhm.total_cmp(&a.fwhm))
        });
        for f in flagged.iter().take(15) {
            let t_str = f
                .temp_c
                .map(|t| format!("{t:.1}C"))
                .unwrap_or_else(|| "-".into());
            println!(
                "    {}  fwhm={:.2}  round={:.2}  stars={}  bkg={:.5}  temp={}  [{}]",
                f.file,
                f.fwhm,
                f.roundness,
                f.stars,
                f.bkg,
                t_str,
                f.flags.join(", ")
            );
        }
        if flagged.len() > 15 {
            println!("    ... and {} more (use --json for full list)", flagged.len() - 15);
        }
        // `keep_fwhm` drops frames by star size only, so base the tip on the high-FWHM flags.
        let n_fwhm = summary.frames.iter().filter(|f| f.flags.iter().any(|x| x == "high-fwhm")).count();
        if n_fwhm > 0 {
            let keep = 100.0 * (summary.total_subs - n_fwhm) as f64 / summary.total_subs as f64;
            let suggested = keep.floor().clamp(50.0, 95.0) as u32;
            println!("\n  Tip: {n_fwhm} subs have wide stars; consider --keep-fwhm {suggested} when stacking.");
        }
    }

    Ok(())
}

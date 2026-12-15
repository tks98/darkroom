//! Command-line interface for pure-Rust `darkroom`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use clap::{Parser, Subcommand};

use crate::config::{self, AutoNum, Settings, Val};
use crate::doctor;
use crate::error::{Result, StageError};
use crate::gaia_xp::Store;
use crate::get_starnet::{self, GetStarnetArgs};
use crate::inspect;
use crate::models::{ensure_spcc_db, fetch_bge_model, fetch_deconv_model, fetch_denoise_model};
use crate::pipeline::{
    self, build_stack_table, forget_params, record_params, run_init, run_pipeline,
    run_stage_bge, run_stage_color, run_stage_deconv, run_stage_denoise, run_stage_finish,
    run_stage_starnet, run_stage_stretch, stage_params, InitArgs, FINAL_BASE,
};
use crate::plan;
use crate::star_reduce;

#[derive(Parser)]
#[command(
    name = "darkroom",
    version,
    about = "Stack and edit deep-sky images with the Darkroom Rust engine. Use the CLI directly or start an MCP session."
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) cmd: Cmd,
}

#[derive(Subcommand)]
pub(crate) enum Cmd {
    /// Map catalogue objects to a solved project as JSON
    Sky {
        #[arg(long)] work: PathBuf,
        /// Install the optional verified all-sky catalogue
        #[arg(long)] download: bool,
        /// Visible rectangle in top-left pixels (x y width height)
        #[arg(long,num_args=4)] crop: Option<Vec<usize>>,
    },
    #[command(hide = true)]
    ImportWorker,
    /// Run a single JSON tool call from stdin against a private editing snapshot
    Agent(crate::agent::Options),
    /// Serve a single editing snapshot over MCP stdio
    Mcp(crate::agent::Options),
    /// Write a commented darkroom.toml for a new target from the subs' FITS headers
    Init {
        #[arg(long)]
        work: PathBuf,
        #[arg(long)]
        subs: PathBuf,
        #[arg(long, conflicts_with_all = ["dark_library", "no_dark"])]
        dark: Option<PathBuf>,
        #[arg(long, conflicts_with_all = ["dark", "no_dark"])]
        dark_library: Option<PathBuf>,
        #[arg(long, conflicts_with_all = ["dark", "dark_library"])]
        no_dark: bool,
        #[arg(long)]
        bias: Option<PathBuf>,
        #[arg(long)]
        flats: Option<PathBuf>,
        #[arg(long)]
        camera: Option<String>,
        #[arg(long, default_value = "galaxy")]
        look: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        force: bool,
    },
    /// Calibrate, register and stack subs on GPU (wgpu) or CPU -> stack.fit
    Stack {
        #[arg(long)]
        work: PathBuf,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        subs: Option<PathBuf>,
        #[arg(long, conflicts_with_all = ["dark_library", "no_dark"])]
        dark: Option<String>,
        #[arg(long, conflicts_with_all = ["dark", "no_dark"])]
        dark_library: Option<PathBuf>,
        #[arg(long, conflicts_with_all = ["dark", "dark_library"])]
        no_dark: bool,
        #[arg(long)]
        bias: Option<String>,
        #[arg(long)]
        flats: Option<String>,
        /// min (default), coverage (at least 95%, single field at 1x), cog, or max
        #[arg(long)]
        framing: Option<String>,
        /// Crop the full canvas to a minimum percentage of peak RGB coverage (1-100, 0 off)
        #[arg(long)]
        crop_coverage: Option<i64>,
        #[arg(long)]
        keep_fwhm: Option<f64>,
        #[arg(long)]
        keep_round: Option<f64>,
        #[arg(long)]
        keep_bkg: Option<f64>,
        #[arg(long)]
        keep_stars: Option<f64>,
        #[arg(long)]
        mosaic: bool,
        #[arg(long)]
        no_mosaic: bool,
        /// auto (default, trim shallow edges), rotate (wide), rect (upright), or none
        #[arg(long)]
        mosaic_crop: Option<String>,
        #[arg(long)]
        drizzle: Option<i64>,
        #[arg(long)]
        pixfrac: Option<f64>,
        #[arg(long)]
        cpu: bool,
        /// Show selection and framing alternatives while stacking (single field, 1x)
        #[arg(long, group = "stack_report")]
        report: bool,
        /// Preview selection and framing without writing the stack, logs or saved settings
        #[arg(long, group = "stack_report", conflicts_with = "out")]
        report_only: bool,
        /// Include one line per exposure in the report
        #[arg(long, requires = "stack_report")]
        report_frames: bool,
        /// Save RGB coverage, low/high rejection and effective frame counts on the full canvas
        #[arg(long, conflicts_with = "report_only")]
        maps: bool,
        #[arg(long, default_value = "stack")]
        out: String,
    },
    /// AI background extraction (ONNX): stack.fit -> bge.fits, bge_background.fits
    Bge {
        #[arg(long)]
        work: PathBuf,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        smoothing: Option<f64>,
        /// Suppress a broad single-channel cast in broadband galaxy fields
        #[arg(long)]
        residual_chroma: bool,
        #[arg(long)]
        cpu: bool,
    },
    /// Local Gaia XP plate solve + SPCC colour calibration: bge.fits -> spcc.fit
    Color {
        #[arg(long)]
        work: PathBuf,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        sensor: Option<String>,
        #[arg(long)]
        filter: Option<String>,
        #[arg(long)]
        focal: Option<f64>,
        #[arg(long)]
        pixel: Option<f64>,
        #[arg(long)]
        whiteref: Option<String>,
        #[arg(long)]
        narrowband: Option<String>,
    },
    /// AI denoise via ONNX Runtime: spcc.fit -> denoised.fits
    Denoise {
        #[arg(long)]
        work: PathBuf,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        strength: Option<f64>,
        #[arg(long)]
        sky_strength: Option<f64>,
        #[arg(long)]
        stride: Option<i64>,
        #[arg(long, value_parser = ["graxpert", "darkroom-v3"])]
        denoise_model: Option<String>,
        #[arg(long)]
        cpu: bool,
    },
    /// Optional AI object deconvolution via ONNX Runtime: denoised.fits -> deconvolved.fits
    Deconv {
        #[arg(long)]
        work: PathBuf,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        strength: Option<f64>,
        #[arg(long)]
        psf: Option<String>,
        #[arg(long)]
        sky_strength: Option<f64>,
        #[arg(long)]
        cpu: bool,
    },
    /// Native asinh/GHS + linked autostretch + HSL saturation -> stretched.fit/.tif/.jpg
    Stretch {
        #[arg(long)]
        work: PathBuf,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        asinh: Option<f64>,
        #[arg(long)]
        shadows: Option<f64>,
        #[arg(long)]
        target_bg: Option<f64>,
        #[arg(long)]
        sat: Option<f64>,
        #[arg(long)]
        method: Option<String>,
        #[arg(long)]
        ghs_d: Option<f64>,
        #[arg(long)]
        ghs_b: Option<f64>,
        #[arg(long)]
        ghs_hp: Option<f64>,
        /// Reserve highlight headroom using linear brightness (0 to 1)
        #[arg(long)]
        highlights: Option<f64>,
        #[arg(long)]
        ghs_sp: Option<String>,
        #[arg(long)]
        balance: Option<String>,
        #[arg(long)]
        sky_strength: Option<f64>,
    },
    /// StarNet star removal (StarNet2 or StarNet++): stretched.tif -> starless.tif
    Starnet {
        #[arg(long)]
        work: PathBuf,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        starnet_dir: Option<String>,
    },
    /// Recombine starless + reduced stars, polish, crop -> final.tif, final.jpg
    Finish {
        #[arg(long)]
        work: PathBuf,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        gamma: Option<f64>,
        #[arg(long)]
        star_strength: Option<f64>,
        #[arg(long)]
        mid: Option<f64>,
        #[arg(long)]
        sat: Option<f64>,
        #[arg(long)]
        yb: Option<f64>,
        #[arg(long)]
        core: Option<f64>,
        #[arg(long)]
        sharpen: Option<f64>,
        #[arg(long)]
        sharpen_radius: Option<f64>,
        #[arg(long)]
        black: Option<f64>,
        #[arg(long)]
        black_knee: Option<f64>,
        /// Smooth colour noise while retaining brightness detail (0 to 1)
        #[arg(long)]
        chroma: Option<f64>,
        #[arg(long)]
        hdr: Option<f64>,
        #[arg(long)]
        green: Option<f64>,
        #[arg(long)]
        erode: Option<i64>,
        #[arg(long)]
        blue_shift: Option<f64>,
        #[arg(long)]
        core_white: Option<f64>,
        #[arg(long)]
        palette: Option<String>,
        #[arg(long)]
        no_neutral: bool,
        #[arg(long)]
        crop: Option<String>,
        #[arg(long)]
        crop_center: Option<String>,
        #[arg(long)]
        crop_scale: Option<f64>,
        #[arg(long)]
        stars: Option<String>,
        #[arg(long, default_value = "final")]
        out: String,
    },
    /// Run pipeline stages in order, skipping up-to-date stages
    Run {
        #[arg(long)]
        work: PathBuf,
        #[arg(long)]
        config: Option<PathBuf>,
        #[arg(long)]
        subs: Option<PathBuf>,
        #[arg(long, conflicts_with_all = ["dark_library", "no_dark"])]
        dark: Option<String>,
        #[arg(long, conflicts_with_all = ["dark", "no_dark"])]
        dark_library: Option<PathBuf>,
        #[arg(long, conflicts_with_all = ["dark", "dark_library"])]
        no_dark: bool,
        #[arg(long)]
        bias: Option<String>,
        #[arg(long)]
        flats: Option<String>,
        #[arg(long)]
        from: Option<String>,
        #[arg(long, default_value = "finish")]
        to: String,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        starnet_dir: Option<String>,
        #[arg(long)]
        cpu: bool,
        #[arg(long)]
        drizzle: Option<i64>,
        #[arg(long)]
        pixfrac: Option<f64>,
        #[arg(long)]
        sky_strength: Option<f64>,
        #[arg(long)]
        denoise_stride: Option<i64>,
        #[arg(long, value_parser = ["graxpert", "darkroom-v3"])]
        denoise_model: Option<String>,
        #[arg(long)]
        crop: Option<String>,
        #[arg(long)]
        crop_center: Option<String>,
        #[arg(long)]
        crop_scale: Option<f64>,
        #[arg(long)]
        palette: Option<String>,
        #[arg(long)]
        stars: Option<String>,
    },
    /// Inspect raw subs (FWHM, roundness, stars, sky background, temp) and flag outliers
    Inspect {
        #[arg(long)]
        subs: PathBuf,
        #[arg(long)]
        sub_glob: Option<String>,
        #[arg(long)]
        dark: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Morphological star reduction on a stretched RGB FITS (non-StarNet fallback)
    StarReduce {
        input: PathBuf,
        output: PathBuf,
        #[arg(long, default_value_t = 0.85)]
        amount: f64,
        #[arg(long, default_value_t = 2)]
        iters: usize,
        #[arg(long, default_value_t = 6)]
        radius: isize,
        #[arg(long, default_value_t = 2.3)]
        k: f64,
        #[arg(long)]
        mask: Option<PathBuf>,
    },
    /// Download GraXpert AI ONNX models and SPCC database directly (no GraXpert/Siril CLI)
    FetchModels {
        /// Also download object deconvolution model 1.0.1 (279 MB)
        #[arg(long)]
        deconv: bool,
        /// Also download BGE model 1.0.1 (218 MB; included by default)
        #[arg(long)]
        bge: bool,
    },
    /// Manage the local Gaia DR3 XP spectral catalogue
    Catalog {
        #[command(subcommand)]
        action: CatalogAction,
    },
    /// Download and install StarNet2 from starnetastro.com after accepting its licence
    GetStarnet {
        #[arg(long)]
        accept_license: bool,
        #[arg(long)]
        allow_unpinned: bool,
        #[arg(long)]
        zip: Option<PathBuf>,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        list: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Seestar observing plans (TOML), altitude/Sun/Moon check, and QR code sharing
    Plan {
        #[command(subcommand)]
        action: PlanAction,
    },
    /// Check GPU, ONNX Runtime, AI models, SPCC database, Gaia XP store, and StarNet
    Doctor {
        #[arg(long)]
        starnet_dir: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
pub(crate) enum CatalogAction {
    /// Show how much of the sky is cached locally
    Status,
    /// Fetch Gaia XP star spectra covering a sky disc
    Fetch {
        #[arg(long)]
        ra: f64,
        #[arg(long)]
        dec: f64,
        #[arg(long, default_value_t = 2.0)]
        radius: f64,
    },
    /// Delete the local Gaia XP cache
    Clear,
}

#[derive(Subcommand)]
pub(crate) enum PlanAction {
    /// Print targets, times, and the JSON the Seestar app imports
    Show { file: PathBuf },
    /// Altitude of each target, the Sun, and the Moon over its slot (offline)
    Check {
        file: PathBuf,
        #[arg(long)]
        site: Option<String>,
        #[arg(long)]
        date: Option<String>,
        #[arg(long)]
        tz: Option<String>,
        #[arg(long, default_value_t = 25.0)]
        min_alt: f64,
    },
    /// Upload the plan to ZWO's share service and save its QR code PNG
    Qr {
        file: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        yes: bool,
    },
    /// Download a shared Seestar plan link/ID and print or save as TOML
    Import {
        link: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

fn parse_auto_num_flag(s: &str) -> Result<Val> {
    if s.trim().eq_ignore_ascii_case("auto") {
        Ok(Val::AutoNum(AutoNum::Auto))
    } else {
        let v: f64 = s
            .trim()
            .parse()
            .map_err(|_| StageError::new(format!("expected a number or \"auto\", got {s:?}")))?;
        Ok(Val::AutoNum(AutoNum::Num(v)))
    }
}

fn run_single_stage<F: FnOnce() -> Result<()>>(
    work: &Path,
    stage: &str,
    s: &Settings,
    table: Option<&pipeline::StackTable>,
    record: bool,
    f: F,
) -> Result<()> {
    let params = stage_params(stage, s, table);
    if record {
        forget_params(work, stage);
    }
    println!("== {stage}");
    let t0 = Instant::now();
    f()?;
    println!("== {stage} done in {:.1}s", t0.elapsed().as_secs_f64());
    if record {
        record_params(work, stage, &params)?;
    }
    Ok(())
}

pub fn run_cli() -> i32 {
    let cli = Cli::parse();
    if let Cmd::Doctor { starnet_dir, json } = &cli.cmd {
        return doctor::run_doctor(starnet_dir.as_deref(), *json);
    }
    match dispatch(cli.cmd) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("darkroom: error: {e}");
            1
        }
    }
}

fn dispatch(cmd: Cmd) -> Result<()> {
    match cmd {
        Cmd::Doctor { .. } => unreachable!(),
        Cmd::Agent(options) => crate::agent::run(options, false),
        Cmd::ImportWorker => crate::import::execute().map_err(|e| StageError::new(e.to_string())),
        Cmd::Sky {work,download,crop} => {
            let rect = crop.map(|v|v.try_into().unwrap()).unwrap_or([0;4]);
            println!("{}", crate::sky::map(&work,rect,download)?);
            Ok(())
        }
        Cmd::Mcp(options) => crate::agent::run(options, true),
        Cmd::Init {
            work, subs, dark, dark_library, no_dark, bias, flats, camera, look, name, force,
        } => run_init(&InitArgs {
            work, subs, dark, dark_library, no_dark, bias, flats, camera, look, name, force,
        }),
        Cmd::FetchModels { deconv, bge: _ } => {
            let mut log = |m: &str| println!("{m}");
            fetch_bge_model(&mut log)?;
            fetch_denoise_model(&mut log)?;
            if deconv {
                fetch_deconv_model(&mut log)?;
            }
            ensure_spcc_db(&mut log)?;
            Ok(())
        }
        Cmd::Catalog { action } => {
            let store = Store::new(None);
            match action {
                CatalogAction::Status => {
                    let (cov, files, bytes) = store.status();
                    println!(
                        "gaia-xpsampled ({}): {cov} level-8 pixels across {files} chunk(s), {:.1} MB",
                        store.root.display(),
                        bytes as f64 / 1e6
                    );
                    Ok(())
                }
                CatalogAction::Fetch { ra, dec, radius } => {
                    store.ensure(ra, dec, radius, |m| println!("{m}"))?;
                    Ok(())
                }
                CatalogAction::Clear => {
                    store.clear()?;
                    println!("cleared {}", store.root.display());
                    Ok(())
                }
            }
        }
        Cmd::GetStarnet {
            accept_license, allow_unpinned, zip, force, list, dry_run,
        } => get_starnet::run_get_starnet(&GetStarnetArgs {
            accept_license, allow_unpinned, zip, force, list, dry_run,
        }),
        Cmd::Plan { action } => match action {
            PlanAction::Show { file } => plan::run_plan_show(&file),
            PlanAction::Check { file, site, date, tz, min_alt } => {
                plan::run_plan_check(&file, site.as_deref(), date.as_deref(), tz.as_deref(), min_alt)
            }
            PlanAction::Qr { file, out, yes } => plan::run_plan_qr(&file, &out, yes),
            PlanAction::Import { link, out } => plan::run_plan_import(&link, out.as_deref()),
        },
        Cmd::Inspect { subs, sub_glob, dark, json } => {
            inspect::run_inspect(&subs, sub_glob.as_deref(), dark.as_deref(), json)
        }
        Cmd::StarReduce { input, output, amount, iters, radius, k, mask } => {
            star_reduce::run_star_reduce(&input, &output, amount, iters, radius, k, mask.as_deref())
        }
        Cmd::Stack {
            work, config, subs, dark, dark_library, no_dark, bias, flats, framing, crop_coverage,
            keep_fwhm, keep_round, keep_bkg, keep_stars, mosaic, no_mosaic, mosaic_crop,
            drizzle, pixfrac, cpu, out, report, report_only, report_frames, maps,
        } => {
            pipeline::validate_stem(&out, "stack")?;
            let mut ov = HashMap::new();
            if let Some(p) = subs { ov.insert(("target".into(), "subs".into()), Val::Str(p.display().to_string())); }
            if no_dark { ov.insert(("target".into(), "dark".into()), Val::Str("none".into())); }
            if let Some(d) = dark { ov.insert(("target".into(), "dark".into()), Val::Str(d)); }
            if let Some(lib) = dark_library {
                ov.insert(("target".into(), "dark_library".into()), Val::Str(lib.display().to_string()));
                ov.entry(("target".into(), "dark".into())).or_insert_with(|| Val::Str("auto".into()));
            }
            if let Some(b) = bias { ov.insert(("target".into(), "bias".into()), Val::Str(b)); }
            if let Some(f) = flats { ov.insert(("target".into(), "flats".into()), Val::Str(f)); }
            if let Some(v) = crop_coverage { ov.insert(("stack".into(), "crop_coverage".into()), Val::Int(v)); }
            if let Some(fr) = framing { ov.insert(("stack".into(), "framing".into()), Val::Str(fr)); }
            if let Some(v) = keep_fwhm { ov.insert(("stack".into(), "keep_fwhm".into()), Val::Float(v)); }
            if let Some(v) = keep_round { ov.insert(("stack".into(), "keep_round".into()), Val::Float(v)); }
            if let Some(v) = keep_bkg { ov.insert(("stack".into(), "keep_bkg".into()), Val::Float(v)); }
            if let Some(v) = keep_stars { ov.insert(("stack".into(), "keep_stars".into()), Val::Float(v)); }
            if mosaic { ov.insert(("stack".into(), "mosaic".into()), Val::Bool(true)); }
            if no_mosaic { ov.insert(("stack".into(), "mosaic".into()), Val::Bool(false)); }
            if let Some(mc) = mosaic_crop { ov.insert(("stack".into(), "mosaic_crop".into()), Val::Str(mc)); }
            if let Some(d) = drizzle { ov.insert(("stack".into(), "drizzle".into()), Val::Int(d)); }
            if let Some(pf) = pixfrac { ov.insert(("stack".into(), "pixfrac".into()), Val::Float(pf)); }
            if cpu { ov.insert(("stack".into(), "cpu".into()), Val::Bool(true)); }
            let s = config::resolve(&work, config.as_deref(), &ov, true)?;
            if (report || report_only) && (s.get_bool("stack", "mosaic") || s.get_i64("stack", "drizzle") != 1) {
                return Err(StageError::new("framing reports require a single field at 1x (no mosaic or drizzle)"));
            }
            if report_only {
                return pipeline::preview_stack(&work, &s, report_frames);
            }
            let table = build_stack_table(&s, Some(&work), false)?;
            let options = report.then_some(crate::stack_report::Report { only: false, frames: report_frames });
            run_single_stage(&work, "stack", &s, Some(&table), out == "stack", || {
                pipeline::stack_with_report(&work, &table, &out, options, maps)
            })
        }
        Cmd::Bge { work, config, smoothing, residual_chroma, cpu } => {
            let mut ov = HashMap::new();
            if residual_chroma { ov.insert(("bge".into(),"residual_chroma".into()),Val::Bool(true)); }
            if let Some(v) = smoothing { ov.insert(("bge".into(), "smoothing".into()), Val::Float(v)); }
            if cpu { ov.insert(("bge".into(), "cpu".into()), Val::Bool(true)); }
            let s = config::resolve(&work, config.as_deref(), &ov, true)?;
            run_single_stage(&work, "bge", &s, None, true, || run_stage_bge(&work, &s))
        }
        Cmd::Color { work, config, sensor, filter, focal, pixel, whiteref, narrowband } => {
            let mut ov = HashMap::new();
            if let Some(v) = sensor { ov.insert(("color".into(), "sensor".into()), Val::Str(v)); }
            if let Some(v) = filter { ov.insert(("color".into(), "filter".into()), Val::Str(v)); }
            if let Some(v) = focal { ov.insert(("color".into(), "focal".into()), Val::Float(v)); }
            if let Some(v) = pixel { ov.insert(("color".into(), "pixel".into()), Val::Float(v)); }
            if let Some(v) = whiteref { ov.insert(("color".into(), "whiteref".into()), Val::Str(v)); }
            if let Some(v) = narrowband { ov.insert(("color".into(), "narrowband".into()), Val::Str(v)); }
            let s = config::resolve(&work, config.as_deref(), &ov, true)?;
            run_single_stage(&work, "color", &s, None, true, || run_stage_color(&work, &s))
        }
        Cmd::Denoise { work, config, strength, sky_strength, stride, cpu, denoise_model } => {
            let mut ov = HashMap::new();
            if let Some(v) = strength { ov.insert(("denoise".into(), "strength".into()), Val::Float(v)); }
            if let Some(v) = sky_strength { ov.insert(("denoise".into(), "sky_strength".into()), Val::Float(v)); }
            if let Some(name) = denoise_model { ov.insert(("denoise".into(), "model".into()), Val::Str(name)); }
            if let Some(v) = stride { ov.insert(("denoise".into(), "stride".into()), Val::Int(v)); }
            if cpu { ov.insert(("denoise".into(), "cpu".into()), Val::Bool(true)); }
            let s = config::resolve(&work, config.as_deref(), &ov, true)?;
            run_single_stage(&work, "denoise", &s, None, true, || run_stage_denoise(&work, &s, true))
        }
        Cmd::Deconv { work, config, strength, psf, sky_strength, cpu } => {
            let mut ov = HashMap::new();
            if let Some(v) = strength { ov.insert(("deconv".into(), "strength".into()), Val::Float(v)); }
            if let Some(v) = psf { ov.insert(("deconv".into(), "psf".into()), parse_auto_num_flag(&v)?); }
            if let Some(v) = sky_strength { ov.insert(("denoise".into(), "sky_strength".into()), Val::Float(v)); }
            if cpu { ov.insert(("deconv".into(), "cpu".into()), Val::Bool(true)); }
            let s = config::resolve(&work, config.as_deref(), &ov, true)?;
            run_single_stage(&work, "deconv", &s, None, true, || run_stage_deconv(&work, &s))
        }
        Cmd::Stretch {
            work, config, asinh, shadows, target_bg, sat, method, ghs_d, ghs_b, ghs_hp, highlights, ghs_sp,
            balance, sky_strength,
        } => {
            let mut ov = HashMap::new();
            if let Some(v) = asinh { ov.insert(("stretch".into(), "asinh".into()), Val::Float(v)); }
            if let Some(v) = shadows { ov.insert(("stretch".into(), "shadows".into()), Val::Float(v)); }
            if let Some(v) = target_bg { ov.insert(("stretch".into(), "target_bg".into()), Val::Float(v)); }
            if let Some(v) = sat { ov.insert(("stretch".into(), "sat".into()), Val::Float(v)); }
            if let Some(v) = method { ov.insert(("stretch".into(), "method".into()), Val::Str(v)); }
            if let Some(v) = ghs_d { ov.insert(("stretch".into(), "ghs_d".into()), Val::Float(v)); }
            if let Some(v) = ghs_b { ov.insert(("stretch".into(), "ghs_b".into()), Val::Float(v)); }
            if let Some(v) = highlights { ov.insert(("stretch".into(), "highlights".into()), Val::Float(v)); }
            if let Some(v) = ghs_hp { ov.insert(("stretch".into(), "ghs_hp".into()), Val::Float(v)); }
            if let Some(v) = ghs_sp { ov.insert(("stretch".into(), "ghs_sp".into()), parse_auto_num_flag(&v)?); }
            if let Some(v) = balance { ov.insert(("stretch".into(), "balance".into()), Val::Str(v)); }
            if let Some(v) = sky_strength { ov.insert(("denoise".into(), "sky_strength".into()), Val::Float(v)); }
            let s = config::resolve(&work, config.as_deref(), &ov, true)?;
            run_single_stage(&work, "stretch", &s, None, true, || run_stage_stretch(&work, &s))
        }
        Cmd::Starnet { work, config, starnet_dir } => {
            let mut ov = HashMap::new();
            if let Some(v) = starnet_dir { ov.insert(("starnet".into(), "dir".into()), Val::Str(v)); }
            let s = config::resolve(&work, config.as_deref(), &ov, true)?;
            run_single_stage(&work, "starnet", &s, None, true, || run_stage_starnet(&work, &s))
        }
        Cmd::Finish {
            work, config, gamma, star_strength, mid, sat, yb, core, sharpen, sharpen_radius,
            black, black_knee, chroma, hdr, green, erode, blue_shift, core_white, palette, no_neutral, crop, crop_center, crop_scale,
            stars, out,
        } => {
            pipeline::validate_stem(&out, "final")?;
            let mut ov = HashMap::new();
            if let Some(v) = gamma { ov.insert(("finish".into(), "gamma".into()), Val::Float(v)); }
            if let Some(v) = star_strength { ov.insert(("finish".into(), "star_strength".into()), Val::Float(v)); }
            if let Some(v) = mid { ov.insert(("finish".into(), "mid".into()), Val::Float(v)); }
            if let Some(v) = sat { ov.insert(("finish".into(), "sat".into()), Val::Float(v)); }
            if let Some(v) = yb { ov.insert(("finish".into(), "yb".into()), Val::Float(v)); }
            if let Some(v) = core { ov.insert(("finish".into(), "core".into()), Val::Float(v)); }
            if let Some(v) = sharpen { ov.insert(("finish".into(), "sharpen".into()), Val::Float(v)); }
            if let Some(v) = sharpen_radius { ov.insert(("finish".into(), "sharpen_radius".into()), Val::Float(v)); }
            if let Some(v) = black { ov.insert(("finish".into(), "black".into()), Val::Float(v)); }
            if let Some(v) = chroma { ov.insert(("finish".into(), "chroma".into()), Val::Float(v)); }
            if let Some(v) = black_knee { ov.insert(("finish".into(), "black_knee".into()), Val::Float(v)); }
            if let Some(v) = hdr { ov.insert(("finish".into(), "hdr".into()), Val::Float(v)); }
            if let Some(v) = green { ov.insert(("finish".into(), "green".into()), Val::Float(v)); }
            if let Some(v) = erode { ov.insert(("finish".into(), "erode".into()), Val::Int(v)); }
            if let Some(v) = blue_shift { ov.insert(("finish".into(), "blue_shift".into()), Val::Float(v)); }
            if let Some(v) = core_white { ov.insert(("finish".into(), "core_white".into()), Val::Float(v)); }
            if let Some(v) = palette { ov.insert(("finish".into(), "palette".into()), Val::Str(v)); }
            if no_neutral { ov.insert(("finish".into(), "neutral".into()), Val::Bool(false)); }
            if let Some(v) = crop { ov.insert(("finish".into(), "crop".into()), Val::Str(v)); }
            if let Some(v) = crop_center { ov.insert(("finish".into(), "crop_center".into()), Val::Str(v)); }
            if let Some(v) = crop_scale { ov.insert(("finish".into(), "crop_scale".into()), Val::Float(v)); }
            if let Some(v) = stars { ov.insert(("finish".into(), "stars".into()), Val::Str(v)); }
            let s = config::resolve(&work, config.as_deref(), &ov, true)?;
            run_single_stage(&work, "finish", &s, None, out == FINAL_BASE, || {
                run_stage_finish(&work, &s, &out)
            })
        }
        Cmd::Run {
            work, config, subs, dark, dark_library, no_dark, bias, flats, from, to, force,
            starnet_dir, cpu, drizzle, pixfrac, sky_strength, denoise_stride, denoise_model, crop, crop_center, crop_scale, palette, stars,
        } => {
            let mut ov = HashMap::new();
            if let Some(d) = drizzle { ov.insert(("stack".into(), "drizzle".into()), Val::Int(d)); }
            if let Some(pf) = pixfrac { ov.insert(("stack".into(), "pixfrac".into()), Val::Float(pf)); }
            if let Some(name) = denoise_model { ov.insert(("denoise".into(), "model".into()), Val::Str(name)); }
            if let Some(ds) = denoise_stride { ov.insert(("denoise".into(), "stride".into()), Val::Int(ds)); }
            if let Some(p) = palette { ov.insert(("finish".into(), "palette".into()), Val::Str(p)); }
            if let Some(p) = subs { ov.insert(("target".into(), "subs".into()), Val::Str(p.display().to_string())); }
            if no_dark { ov.insert(("target".into(), "dark".into()), Val::Str("none".into())); }
            if let Some(d) = dark { ov.insert(("target".into(), "dark".into()), Val::Str(d)); }
            if let Some(lib) = dark_library {
                ov.insert(("target".into(), "dark_library".into()), Val::Str(lib.display().to_string()));
                ov.entry(("target".into(), "dark".into())).or_insert_with(|| Val::Str("auto".into()));
            }
            if let Some(b) = bias { ov.insert(("target".into(), "bias".into()), Val::Str(b)); }
            if let Some(f) = flats { ov.insert(("target".into(), "flats".into()), Val::Str(f)); }
            if let Some(v) = starnet_dir { ov.insert(("starnet".into(), "dir".into()), Val::Str(v)); }
            if cpu {
                ov.insert(("stack".into(), "cpu".into()), Val::Bool(true));
                ov.insert(("bge".into(), "cpu".into()), Val::Bool(true));
                ov.insert(("denoise".into(), "cpu".into()), Val::Bool(true));
                ov.insert(("deconv".into(), "cpu".into()), Val::Bool(true));
            }
            if let Some(v) = sky_strength { ov.insert(("denoise".into(), "sky_strength".into()), Val::Float(v)); }
            if let Some(v) = crop { ov.insert(("finish".into(), "crop".into()), Val::Str(v)); }
            if let Some(v) = crop_center { ov.insert(("finish".into(), "crop_center".into()), Val::Str(v)); }
            if let Some(v) = crop_scale { ov.insert(("finish".into(), "crop_scale".into()), Val::Float(v)); }
            if let Some(v) = stars { ov.insert(("finish".into(), "stars".into()), Val::Str(v)); }
            let s = config::resolve(&work, config.as_deref(), &ov, true)?;
            let from_explicit = from.is_some();
            let from_stage = from.as_deref().unwrap_or("stack");
            run_pipeline(&work, &s, from_stage, &to, force, from_explicit)
        }
    }
}

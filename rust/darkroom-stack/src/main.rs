//! `darkroom-stack`: streaming Rust + Apple Metal astrophotography stacker prototype.

mod calib;
mod fits;
mod metal_gpu;
mod register;
mod stack;
mod stars;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

use calib::BayerPattern;
use register::Framing;
use stack::{run_stack, Interp, StackConfig};

fn usage() {
    eprintln!(
        "usage: darkroom-stack --subs DIR --out FILE.fit [options]\n\
         \n\
         options:\n\
           --subs DIR          folder of raw CFA FITS light subs\n\
           --out FILE          output 32-bit float RGB FITS path\n\
           --dark FILE         master dark FITS (optional)\n\
           --bias FILE         master bias FITS (optional, used only without --dark)\n\
           --flat FILE         master flat FITS (optional)\n\
           --sub-glob PATTERN  filename pattern for subs (default: Light_*.fit, fallback: all FITS)\n\
           --bayer PATTERN     override Bayer pattern: RGGB | GRBG | GBRG | BGGR\n\
           --framing MODE      min | cog | max (default: min)\n\
           --interp MODE       bicubic | bilinear (default: bicubic)\n\
           --keep-fwhm PCT     percent kept by wFWHM (default: 90)\n\
           --keep-round PCT    percent kept by roundness (default: 90)\n\
           --keep-bkg PCT      percent kept by sky background (default: 100)\n\
           --keep-stars PCT    percent kept by star count (default: 100)\n\
           --sigma-low N       Winsorized low sigma cut (default: 3.0)\n\
           --sigma-high N      Winsorized high sigma cut (default: 3.0)\n\
           --cc-sigma N        dark hot/cold pixel correction sigma, 0 = off (default: 3.0)\n\
           --ram-gb N          RAM budget for caching f16 CFA frames (default: 12.0)\n\
           --json-stats FILE   write timing and stack summary as JSON (optional)\n\
           --cpu               force Rayon CPU path instead of Apple Metal GPU"
    );
}

fn is_fits_ext(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".fit") || lower.ends_with(".fits") || lower.ends_with(".fts")
}

/// Case-insensitive wildcard matcher supporting `*` and `?` (matching `darkroom.darks.matches`).
fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let t: Vec<char> = text.to_ascii_lowercase().chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let (mut star_p, mut star_t) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_p = Some(pi);
            pi += 1;
            star_t = ti;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn matches_sub_glob(name: &str, glob: &str) -> bool {
    if !is_fits_ext(name) {
        return false;
    }
    if is_fits_ext(glob) {
        let g_stem = glob.rsplit_once('.').map(|(s, _)| s).unwrap_or(glob);
        let n_stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
        wildcard_match(g_stem, n_stem)
    } else {
        wildcard_match(glob, name)
    }
}

fn collect_subs(dir: &Path, sub_glob: &str) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read {}: {e}", dir.display()))?;
    let mut all_fits = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry: {e}"))?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || !path.is_file() || !is_fits_ext(&name) {
            continue;
        }
        all_fits.push(path);
    }
    all_fits.sort();
    let matched: Vec<PathBuf> = all_fits
        .iter()
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map_or(false, |n| matches_sub_glob(n, sub_glob))
        })
        .cloned()
        .collect();
    if !matched.is_empty() {
        Ok(matched)
    } else {
        Ok(all_fits)
    }
}

fn parse_args() -> Result<StackConfig, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        usage();
        process::exit(0);
    }
    let mut subs_dir: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut dark: Option<PathBuf> = None;
    let mut bias: Option<PathBuf> = None;
    let mut flat: Option<PathBuf> = None;
    let mut sub_glob = "Light_*.fit".to_string();
    let mut bayer_override: Option<BayerPattern> = None;
    let mut framing = Framing::Min;
    let mut interp = Interp::Bicubic;
    let mut keep_fwhm = 90.0_f64;
    let mut keep_round = 90.0_f64;
    let mut keep_bkg = 100.0_f64;
    let mut keep_stars = 100.0_f64;
    let mut sigma_low = 3.0_f32;
    let mut sigma_high = 3.0_f32;
    let mut cc_sigma = 3.0_f32;
    let mut ram_gb = 12.0_f64;
    let mut json_stats: Option<PathBuf> = None;
    let mut force_cpu = false;

    let mut i = 0;
    let next = |args: &[String], i: &mut usize, flag: &str| -> Result<String, String> {
        *i += 1;
        args.get(*i)
            .cloned()
            .ok_or_else(|| format!("{flag} requires a value"))
    };

    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "--subs" => subs_dir = Some(PathBuf::from(next(&args, &mut i, a)?)),
            "--out" => out = Some(PathBuf::from(next(&args, &mut i, a)?)),
            "--dark" => dark = Some(PathBuf::from(next(&args, &mut i, a)?)),
            "--bias" => bias = Some(PathBuf::from(next(&args, &mut i, a)?)),
            "--flat" => flat = Some(PathBuf::from(next(&args, &mut i, a)?)),
            "--sub-glob" => sub_glob = next(&args, &mut i, a)?,
            "--bayer" => {
                let s = next(&args, &mut i, a)?;
                bayer_override = Some(
                    BayerPattern::parse(&s)
                        .ok_or_else(|| format!("unknown --bayer {s:?} (expected RGGB, GRBG, GBRG, BGGR)"))?,
                );
            }
            "--framing" => {
                let s = next(&args, &mut i, a)?;
                framing = Framing::parse(&s)
                    .ok_or_else(|| format!("unknown --framing {s:?} (expected min, cog, max)"))?;
            }
            "--interp" => {
                let s = next(&args, &mut i, a)?;
                interp = Interp::parse(&s)
                    .ok_or_else(|| format!("unknown --interp {s:?} (expected bicubic, bilinear)"))?;
            }
            "--keep-fwhm" => keep_fwhm = next(&args, &mut i, a)?.parse().map_err(|_| "bad --keep-fwhm")?,
            "--keep-round" => keep_round = next(&args, &mut i, a)?.parse().map_err(|_| "bad --keep-round")?,
            "--keep-bkg" => keep_bkg = next(&args, &mut i, a)?.parse().map_err(|_| "bad --keep-bkg")?,
            "--keep-stars" => keep_stars = next(&args, &mut i, a)?.parse().map_err(|_| "bad --keep-stars")?,
            "--sigma-low" => sigma_low = next(&args, &mut i, a)?.parse().map_err(|_| "bad --sigma-low")?,
            "--sigma-high" => sigma_high = next(&args, &mut i, a)?.parse().map_err(|_| "bad --sigma-high")?,
            "--cc-sigma" => cc_sigma = next(&args, &mut i, a)?.parse().map_err(|_| "bad --cc-sigma")?,
            "--ram-gb" => ram_gb = next(&args, &mut i, a)?.parse().map_err(|_| "bad --ram-gb")?,
            "--json-stats" => json_stats = Some(PathBuf::from(next(&args, &mut i, a)?)),
            "--cpu" => force_cpu = true,
            _ => return Err(format!("unknown option: {a}")),
        }
        i += 1;
    }

    let subs_dir = subs_dir.ok_or("--subs DIR is required")?;
    let out = out.ok_or("--out FILE is required")?;
    if dark.is_some() && bias.is_some() {
        return Err("pass --dark or --bias, not both".to_string());
    }
    let subs = collect_subs(&subs_dir, &sub_glob)?;
    if subs.is_empty() {
        return Err(format!("no FITS files found in {}", subs_dir.display()));
    }

    Ok(StackConfig {
        subs,
        out,
        dark,
        bias,
        flat,
        bayer_override,
        framing,
        interp,
        keep_fwhm,
        keep_round,
        keep_bkg,
        keep_stars,
        sigma_low,
        sigma_high,
        cc_sigma,
        force_cpu,
        ram_budget_bytes: (ram_gb.max(0.1) * 1e9) as usize,
        json_stats,
    })
}

fn main() {
    let cfg = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("darkroom-stack: error: {e}");
            process::exit(2);
        }
    };
    if let Err(e) = run_stack(&cfg) {
        eprintln!("darkroom-stack: error: {e}");
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn make_synthetic_starfield(
        w: usize,
        h: usize,
        bayer: BayerPattern,
        dx: f64,
        dy: f64,
        angle_deg: f64,
        hot_pixel: Option<(usize, usize)>,
    ) -> Vec<f32> {
        let mut cfa = vec![0.02f32; w * h];
        let cx = w as f64 / 2.0;
        let cy = h as f64 / 2.0;
        let th = angle_deg * PI / 180.0;
        let (ct, st) = (th.cos(), th.sin());

        // Deterministic grid of 30 non-regular stars
        let mut stars = Vec::new();
        let mut seed = 1234567u64;
        for _ in 0..32 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let rx = 20.0 + ((seed >> 33) as f64 / (u32::MAX as f64)) * ((w - 40) as f64);
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let ry = 20.0 + ((seed >> 33) as f64 / (u32::MAX as f64)) * ((h - 40) as f64);
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let amp = 0.25 + ((seed >> 33) as f64 / (u32::MAX as f64)) * 0.45;
            stars.push((rx, ry, amp));
        }

        let sigma = 2.0_f64;
        for (rx, ry, amp) in stars {
            // Map reference star into rotated/shifted frame
            let vx = rx - cx;
            let vy = ry - cy;
            let sx = cx + ct * vx - st * vy + dx;
            let sy = cy + st * vx + ct * vy + dy;
            let x0 = (sx - 8.0).max(0.0) as usize;
            let x1 = (sx + 8.0).min((w - 1) as f64) as usize;
            let y0 = (sy - 8.0).max(0.0) as usize;
            let y1 = (sy + 8.0).min((h - 1) as f64) as usize;
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let d2 = (x as f64 - sx).powi(2) + (y as f64 - sy).powi(2);
                    let g = (amp * (-0.5 * d2 / (sigma * sigma)).exp()) as f32;
                    let col_scale = match bayer.color(x, y) {
                        0 => 0.9,
                        1 => 1.0,
                        _ => 0.8,
                    };
                    cfa[y * w + x] += g * col_scale;
                }
            }
        }
        if let Some((hx, hy)) = hot_pixel {
            cfa[hy * w + hx] = 0.95;
        }
        cfa
    }

    fn write_test_cfa_fits(path: &Path, w: usize, h: usize, cfa: &[f32]) {
        // Write 16-bit unsigned FITS (BITPIX=16, BZERO=32768) matching Seestar lights
        let mut hdr = Vec::new();
        let push = |buf: &mut Vec<u8>, s: &str| {
            let mut b = [b' '; 80];
            let n = s.len().min(80);
            b[..n].copy_from_slice(&s.as_bytes()[..n]);
            buf.extend_from_slice(&b);
        };
        push(&mut hdr, "SIMPLE  =                    T");
        push(&mut hdr, "BITPIX  =                   16");
        push(&mut hdr, "NAXIS   =                    2");
        push(&mut hdr, &format!("NAXIS1  = {:>20}", w));
        push(&mut hdr, &format!("NAXIS2  = {:>20}", h));
        push(&mut hdr, "BZERO   =                32768");
        push(&mut hdr, "BSCALE  =                    1");
        push(&mut hdr, "BAYERPAT= 'GRBG    '");
        push(&mut hdr, "EXPTIME =                 30.0");
        push(&mut hdr, "END");
        while hdr.len() % 2880 != 0 {
            hdr.push(b' ');
        }
        let mut out = hdr;
        for &v in cfa {
            let u = (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
            let s = (u as i32 - 32768) as i16;
            out.extend_from_slice(&s.to_be_bytes());
        }
        while out.len() % 2880 != 0 {
            out.push(0);
        }
        fs::write(path, out).unwrap();
    }

    #[test]
    fn end_to_end_rotated_stack_rejects_outlier_cpu_and_metal() {
        let dir = env::temp_dir().join(format!("darkroom_stack_test_{}", process::id()));
        let _ = fs::remove_dir_all(&dir);
        let subs_dir = dir.join("subs");
        fs::create_dir_all(&subs_dir).unwrap();

        let (w, h) = (256, 256);
        let shifts = [
            (0.0, 0.0, 0.0, None),
            (2.4, -1.7, 1.8, None),
            (-1.9, 3.1, -2.2, Some((128, 128))), // cosmic ray / satellite spike in one frame
            (3.0, 2.2, 3.5, None),
            (-2.5, -2.8, -1.5, None),
            (1.1, -0.9, 0.7, None),
        ];
        for (i, &(dx, dy, ang, hot)) in shifts.iter().enumerate() {
            let cfa = make_synthetic_starfield(w, h, BayerPattern::Grbg, dx, dy, ang, hot);
            write_test_cfa_fits(&subs_dir.join(format!("Light_{i:03}.fit")), w, h, &cfa);
        }

        let subs = collect_subs(&subs_dir, "Light_*.fit").unwrap();
        let out_cpu = dir.join("stack_cpu.fit");
        let cfg_cpu = StackConfig {
            subs: subs.clone(),
            out: out_cpu.clone(),
            dark: None,
            bias: None,
            flat: None,
            bayer_override: None,
            framing: Framing::Min,
            interp: Interp::Bicubic,
            keep_fwhm: 100.0,
            keep_round: 100.0,
            keep_bkg: 100.0,
            keep_stars: 100.0,
            sigma_low: 2.5,
            sigma_high: 2.5,
            cc_sigma: 3.0,
            force_cpu: true,
            ram_budget_bytes: 1 << 30,
            json_stats: None,
        };
        let sum_cpu = run_stack(&cfg_cpu).unwrap();
        assert_eq!(sum_cpu.registered, 6);
        assert_eq!(sum_cpu.stacked, 6);
        assert!(!sum_cpu.streaming);
        let img_cpu = fits::read_fits(&out_cpu).unwrap();
        assert_eq!(img_cpu.header.channels, 3);
        // Single-frame hot pixel spike at (128, 128) should be rejected by Winsorized clipping
        let cx = (128 - (256 - img_cpu.header.width) / 2).min(img_cpu.header.width - 1);
        let cy = (128 - (256 - img_cpu.header.height) / 2).min(img_cpu.header.height - 1);
        let val_cpu = img_cpu.data[cy * img_cpu.header.width + cx];
        assert!(val_cpu < 0.25, "expected outlier rejected, got {val_cpu}");

        // Verify streaming CPU path matches cached CPU path
        let out_cpu_stream = dir.join("stack_cpu_stream.fit");
        let stats_path = dir.join("stats.json");
        let cfg_cpu_stream = StackConfig {
            subs: subs.clone(),
            out: out_cpu_stream.clone(),
            dark: None,
            bias: None,
            flat: None,
            bayer_override: None,
            framing: Framing::Min,
            interp: Interp::Bicubic,
            keep_fwhm: 100.0,
            keep_round: 100.0,
            keep_bkg: 100.0,
            keep_stars: 100.0,
            sigma_low: 2.5,
            sigma_high: 2.5,
            cc_sigma: 3.0,
            force_cpu: true,
            ram_budget_bytes: 1, // force streaming
            json_stats: Some(stats_path.clone()),
        };
        let sum_cpu_stream = run_stack(&cfg_cpu_stream).unwrap();
        assert!(sum_cpu_stream.streaming);
        let stats_txt = fs::read_to_string(&stats_path).unwrap();
        assert!(stats_txt.contains("\"temp_disk_bytes\": 0"));
        let img_cpu_stream = fits::read_fits(&out_cpu_stream).unwrap();
        let diff_stream = img_cpu
            .data
            .iter()
            .zip(img_cpu_stream.data.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(diff_stream < 1e-6, "CPU streaming vs cached diff: {diff_stream}");

        // On macOS, also run Metal GPU cached + streaming paths and verify agreement with CPU
        #[cfg(target_os = "macos")]
        {
            let out_gpu = dir.join("stack_gpu.fit");
            let mut cfg_gpu = cfg_cpu;
            cfg_gpu.out = out_gpu.clone();
            cfg_gpu.force_cpu = false;
            let sum_gpu = run_stack(&cfg_gpu).unwrap();
            assert!(sum_gpu.backend.starts_with("Metal"), "backend was {}", sum_gpu.backend);
            assert!(!sum_gpu.streaming);
            assert_eq!((sum_gpu.width, sum_gpu.height), (sum_cpu.width, sum_cpu.height));
            let img_gpu = fits::read_fits(&out_gpu).unwrap();
            let mut max_diff = 0.0f32;
            let mut sum_sq = 0.0f64;
            for (&a, &b) in img_cpu.data.iter().zip(img_gpu.data.iter()) {
                let d = (a - b).abs();
                if d > max_diff {
                    max_diff = d;
                }
                sum_sq += (d as f64) * (d as f64);
            }
            let rms_diff = (sum_sq / img_cpu.data.len() as f64).sqrt();
            assert!(rms_diff < 5e-5, "Metal vs CPU rms diff too large: {rms_diff}");
            assert!(max_diff < 5e-3, "Metal vs CPU max diff too large: {max_diff}");

            let out_gpu_stream = dir.join("stack_gpu_stream.fit");
            let mut cfg_gpu_stream = cfg_gpu;
            cfg_gpu_stream.out = out_gpu_stream.clone();
            cfg_gpu_stream.ram_budget_bytes = 1;
            let sum_gpu_stream = run_stack(&cfg_gpu_stream).unwrap();
            assert!(sum_gpu_stream.streaming);
            let img_gpu_stream = fits::read_fits(&out_gpu_stream).unwrap();
            let max_diff_s = img_gpu
                .data
                .iter()
                .zip(img_gpu_stream.data.iter())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(max_diff_s < 1e-6, "Metal streaming vs cached diff: {max_diff_s}");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn calibration_dark_cc_and_flat_cfa_equalization() {
        let (w, h) = (32, 32);
        let bayer = BayerPattern::Grbg;
        // Master dark with baseline 0.05 + slight per-pixel variation and one hot pixel at (10, 10)
        let mut dark = vec![0.05f32; w * h];
        for i in 0..w * h {
            dark[i] += ((i % 7) as f32 - 3.0) * 1e-4;
        }
        dark[10 * w + 10] = 0.90;

        // Master flat with different per-CFA-plane levels (simulating sensor QE) + vignetting gradient
        let mut flat = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let vig = 0.8 + 0.2 * (1.0 - ((x as f32 - 16.0).hypot(y as f32 - 16.0) / 24.0));
                let plane_gain = match bayer.color(x, y) {
                    0 => 0.6,
                    1 => 1.0,
                    _ => 0.4,
                };
                flat[y * w + x] = vig * plane_gain;
            }
        }

        let ctx = calib::CalibrationContext::new(w, h, bayer, Some(dark.clone()), None, Some(flat.clone()), 3.0)
            .unwrap();
        assert!(ctx.bad_pixels.contains(&(10 * w + 10)), "hot pixel should be detected in master dark");

        // Uniform sky 0.20 * vignetting * plane_gain + dark
        let mut light = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                let vig = 0.8 + 0.2 * (1.0 - ((x as f32 - 16.0).hypot(y as f32 - 16.0) / 24.0));
                let plane_gain = match bayer.color(x, y) {
                    0 => 0.6,
                    1 => 1.0,
                    _ => 0.4,
                };
                light[idx] = 0.20 * vig * plane_gain + dark[idx];
            }
        }
        light[10 * w + 10] = 0.99; // hot pixel in light too

        ctx.calibrate_cfa(&mut light);
        // After dark subtraction, CFA-equalized flat division, and CC, the hot pixel should match neighbors (~0.20 * plane_gain)
        let expected_at_10_10 = 0.20 * match bayer.color(10, 10) {
            0 => 0.6,
            1 => 1.0,
            _ => 0.4,
        };
        assert!(
            (light[10 * w + 10] - expected_at_10_10).abs() < 0.03,
            "calibrated hot pixel {} expected ~{}",
            light[10 * w + 10],
            expected_at_10_10
        );
    }

    #[test]
    fn framing_modes_and_quality_filters() {
        let m_good = stars::FrameMetrics {
            stars: vec![],
            nbstars: 50,
            fwhm: 2.0,
            wfwhm: 2.0,
            roundness: 0.92,
            bkg: 0.01,
            rgb_median: [0.01; 3],
            rgb_mad: [0.001; 3],
        };
        let mut m_blurry = m_good.clone();
        m_blurry.wfwhm = 5.5;
        let mut m_trailed = m_good.clone();
        m_trailed.roundness = 0.55;
        let mut m_bright = m_good.clone();
        m_bright.bkg = 0.15;
        let metrics = vec![m_good.clone(), m_good.clone(), m_blurry, m_trailed, m_bright];
        let all: Vec<usize> = (0..metrics.len()).collect();

        // Keep top 80% on fwhm (drops #2), round (drops #3), bkg (drops #4)
        let kept = register::filter_frames(&all, &metrics, 80.0, 80.0, 80.0, 100.0);
        assert_eq!(kept, vec![0, 1]);

        // Framing min <= cog <= max
        let id = register::Registration {
            ref_to_src: register::Homography::identity(),
            src_to_ref: register::Homography::identity(),
            inliers: 20,
            rms_px: 0.0,
        };
        let shift = register::Homography {
            m: [1.0, 0.0, 10.0, 0.0, 1.0, -6.0, 0.0, 0.0, 1.0],
        };
        let shifted = register::Registration {
            ref_to_src: shift.invert().unwrap(),
            src_to_ref: shift,
            inliers: 20,
            rms_px: 0.1,
        };
        let regs = vec![&id, &shifted];
        let c_min = register::compute_canvas(100, 100, &regs, Framing::Min);
        let c_cog = register::compute_canvas(100, 100, &regs, Framing::Cog);
        let c_max = register::compute_canvas(100, 100, &regs, Framing::Max);
        assert_eq!((c_min.width, c_min.height), (90, 94));
        assert_eq!((c_cog.width, c_cog.height), (100, 100));
        assert_eq!((c_max.width, c_max.height), (110, 106));
    }

    #[test]
    fn f16_roundtrip_preserves_astrophotography_range() {
        let samples = [
            0.0f32, 1e-6, 1e-5, 5e-5, 1e-4, 0.0025, 0.023, 0.1, 0.5, 0.999, 1.0, 1.5, 10.0, -0.01,
        ];
        for &v in &samples {
            let rt = calib::f16_to_f32(calib::f32_to_f16(v));
            let tol = (v.abs() * 1e-3).max(1e-6);
            assert!((rt - v).abs() <= tol, "f16 roundtrip failed for {v}: got {rt}");
        }
        // NaN -> 0, overflow -> finite max 65504
        assert_eq!(calib::f16_to_f32(calib::f32_to_f16(f32::NAN)), 0.0);
        assert_eq!(calib::f16_to_f32(calib::f32_to_f16(1e9)), 65504.0);
    }
}

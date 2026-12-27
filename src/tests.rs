use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::archive::{is_symlink_mode, safe_name};
use crate::calib::{
    debayer_rcd_band_f16, f16_to_f32, f32_to_f16, pack_cfa_f16, stack_master_frames, BayerPattern,
};
use crate::color::{detect_stars_lum, siegel_slopes, tan_project_deg, TanWcs};
use crate::config::{
    self, camera_preset_names, look_preset_names, parse_aspect, parse_balance, parse_center,
    parse_crop_box, parse_crop_spec, parse_narrowband, render_config, resolve, CropSpec, Val,
};
use crate::darks::{format_duration, is_fits_name, matches_glob};
use crate::finish::{aspect_box, recolour};
use crate::fits::{
    read_fits, read_header, write_hwc_f32_fits, write_mono_f32_fits, write_rgb_f32_fits, FitsHeader,
};
use crate::image_io::RgbImage;
use crate::mosaic::{largest_rectangle, mean_pointing, separation_deg, valid_mask_planes};
use crate::pipeline::{record_params, stage_params, up_to_date};
use crate::plan::{clock_to_min, load_plan, min_to_clock, to_toml};
use crate::stretch::{
    apply_asinh_human, apply_ght_human, apply_linked_autostretch, apply_saturation,
};

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "darkroom_test_{}_{}",
        name,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn test_all_presets_resolve_cleanly() {
    let dir = tmp_dir("presets");
    let cams = camera_preset_names();
    let looks = look_preset_names();
    assert!(cams.contains(&"seestar-s30-pro"));
    assert!(cams.contains(&"seestar-s30"));
    assert!(cams.contains(&"seestar-s50"));
    assert!(cams.contains(&"zwo-asi294mc-pro"));
    assert!(looks.contains(&"galaxy"));
    assert!(looks.contains(&"nebula"));
    assert!(looks.contains(&"cluster"));

    for cam in &cams {
        for look in &looks {
            let mut cli = HashMap::new();
            cli.insert(
                ("target".to_string(), "camera".to_string()),
                Val::Str((*cam).to_string()),
            );
            cli.insert(
                ("target".to_string(), "look".to_string()),
                Val::Str((*look).to_string()),
            );
            let s = resolve(&dir, None, &cli, false).unwrap_or_else(|e| {
                panic!("preset cam={cam} look={look} failed: {e}");
            });
            assert_eq!(s.get_str("target", "camera").unwrap(), *cam);
            assert_eq!(s.get_str("target", "look").unwrap(), *look);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_config_precedence_and_legacy_keys() {
    let dir = tmp_dir("cfg_prec");
    let cfg_path = dir.join("darkroom.toml");
    std::fs::write(
        &cfg_path,
        r#"
[target]
camera = "seestar-s30-pro"
look = "galaxy"

[stack]
backend = "native"
keep_fwhm = 80

[color]
spcc_mode = "native"

[bge]
backend = "direct"

[denoise]
batch = 8
threads = 4
strength = 0.75
"#,
    )
    .unwrap();

    // File overrides look/camera/default; CLI overrides file.
    let mut cli = HashMap::new();
    cli.insert(
        ("denoise".to_string(), "strength".to_string()),
        Val::Float(0.6),
    );
    let s = resolve(&dir, Some(&cfg_path), &cli, true).unwrap();
    assert_eq!(s.get_f64("stack", "keep_fwhm"), 80.0);
    assert!((s.get_f64("denoise", "strength") - 0.6).abs() < 1e-9);

    // render_config round-trips cleanly.
    let mut explicit = HashMap::new();
    explicit.insert(
        ("target".to_string(), "look".to_string()),
        Val::Str("nebula".to_string()),
    );
    let rendered = render_config(&explicit, &s, &["test header".to_string()]);
    let rt_path = dir.join("roundtrip.toml");
    std::fs::write(&rt_path, rendered).unwrap();
    let s2 = resolve(&dir, Some(&rt_path), &HashMap::new(), true).unwrap();
    assert_eq!(s2.get_str("target", "look").unwrap(), "nebula");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_config_parsers() {
    assert_eq!(parse_crop_box("10,20,300,400").unwrap(), (10, 20, 300, 400));
    assert!(parse_crop_box("10,20,0,400").is_err());
    assert_eq!(parse_aspect("2:3").unwrap(), (2, 3));
    assert!(parse_aspect("0:3").is_err());
    assert_eq!(parse_crop_spec(Some("none")).unwrap(), CropSpec::None);
    assert_eq!(parse_crop_spec(Some("4:5")).unwrap(), CropSpec::Aspect(4, 5));
    assert_eq!(
        parse_crop_spec(Some("1,2,3,4")).unwrap(),
        CropSpec::Box(1, 2, 3, 4)
    );
    assert_eq!(parse_center("120,340").unwrap(), (120, 340));
    assert_eq!(parse_balance("1.0,0.9,1.1").unwrap(), [1.0, 0.9, 1.1]);
    assert!(parse_balance("1.0,0.0,1.0").is_err());
    assert!(parse_narrowband("").unwrap().is_none());
    assert!(parse_narrowband("656.28/12,500.7/12,500.7/12").unwrap().is_some());
}

#[test]
fn test_fits_roundtrip_and_privacy_allowlist() {
    let dir = tmp_dir("fits_rt");
    let p_mono = dir.join("mono.fit");
    let mut hdr = FitsHeader::default();
    hdr.set_f64("EXPTIME", 30.0);
    hdr.set_f64("GAIN", 200.0);
    hdr.set_f64("CCD-TEMP", 12.5);
    hdr.set_str("BAYERPAT", "GRBG");
    // Privacy-sensitive keys must not survive write allowlist.
    hdr.set_f64("SITELAT", 37.7749);
    hdr.set_f64("SITELONG", -122.4194);
    hdr.set_str("DEVID", "SECRET-123");

    let w = 16;
    let h = 12;
    let data: Vec<f32> = (0..w * h).map(|i| i as f32 / (w * h) as f32).collect();
    write_mono_f32_fits(&p_mono, w, h, &data, Some(&hdr), None, &[]).unwrap();

    let h_only = read_header(&p_mono).unwrap();
    assert_eq!(h_only.get_f64("EXPTIME"), Some(30.0));
    assert_eq!(h_only.get_str("BAYERPAT"), Some("GRBG"));
    assert!(h_only.get_f64("SITELAT").is_none());
    assert!(h_only.get_f64("SITELONG").is_none());
    assert!(h_only.get_str("DEVID").is_none());

    let img = read_fits(&p_mono).unwrap();
    assert_eq!(
        (img.header.width, img.header.height, img.header.channels),
        (w, h, 1)
    );
    for (a, b) in img.data.iter().zip(data.iter()) {
        assert!((a - b).abs() < 1e-6);
    }

    // 3D RGB round-trip
    let p_rgb = dir.join("rgb.fit");
    let r = vec![0.25f32; w * h];
    let g = vec![0.50f32; w * h];
    let b = vec![0.75f32; w * h];
    write_rgb_f32_fits(&p_rgb, w, h, &r, &g, &b, Some(&hdr), None, &[]).unwrap();
    let img_rgb = read_fits(&p_rgb).unwrap();
    assert_eq!(img_rgb.header.channels, 3);
    assert!((img_rgb.data[0] - 0.25).abs() < 1e-6);
    assert!((img_rgb.data[w * h] - 0.50).abs() < 1e-6);
    assert!((img_rgb.data[2 * w * h] - 0.75).abs() < 1e-6);

    // HWC write round-trip
    let p_hwc = dir.join("hwc.fit");
    let mut hwc = vec![0.0f32; w * h * 3];
    for i in 0..w * h {
        hwc[i * 3] = 0.1;
        hwc[i * 3 + 1] = 0.2;
        hwc[i * 3 + 2] = 0.3;
    }
    write_hwc_f32_fits(&p_hwc, w, h, &hwc, Some(&hdr), &[]).unwrap();
    let img_hwc = read_fits(&p_hwc).unwrap();
    assert!((img_hwc.data[0] - 0.1).abs() < 1e-6);
    assert!((img_hwc.data[w * h] - 0.2).abs() < 1e-6);
    assert!((img_hwc.data[2 * w * h] - 0.3).abs() < 1e-6);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_f16_and_rcd_debayer_constant_field() {
    for &v in &[0.0f32, 0.001, 0.125, 0.5, 0.999, 1.0] {
        let rt = f16_to_f32(f32_to_f16(v));
        assert!((rt - v).abs() < 1e-3, "f16 roundtrip failed for {v}: got {rt}");
    }

    let w = 24;
    let h = 24;
    let target_rgb = [0.2f32, 0.5f32, 0.8f32];
    for pat in [
        BayerPattern::Rggb,
        BayerPattern::Grbg,
        BayerPattern::Gbrg,
        BayerPattern::Bggr,
    ] {
        let mut cfa = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let c = pat.color(x, y) as usize;
                cfa[y * w + x] = target_rgb[c];
            }
        }
        let packed = pack_cfa_f16(&cfa);
        let rgb = debayer_rcd_band_f16(&packed, w, h, 0, h, pat);
        // Check interior pixels away from 2px border
        for y in 4..h - 4 {
            for x in 4..w - 4 {
                let px = rgb[y * w + x];
                assert!((px[0] - target_rgb[0]).abs() < 2e-3, "pat={pat:?} R mismatch");
                assert!((px[1] - target_rgb[1]).abs() < 2e-3, "pat={pat:?} G mismatch");
                assert!((px[2] - target_rgb[2]).abs() < 2e-3, "pat={pat:?} B mismatch");
            }
        }
    }
}

#[test]
fn test_stack_master_frames_rejects_outlier() {
    let dir = tmp_dir("master_stack");
    let w = 8;
    let h = 8;
    let mut hdr = FitsHeader::default();
    hdr.set_f64("EXPTIME", 30.0);
    let mut files = Vec::new();
    for i in 0..7 {
        let p = dir.join(format!("dark_{i}.fit"));
        let mut data = vec![0.10f32; w * h];
        if i == 3 {
            // Cosmic ray outlier at pixel (4, 4)
            data[4 * w + 4] = 0.95;
        }
        write_mono_f32_fits(&p, w, h, &data, Some(&hdr), None, &[]).unwrap();
        files.push(p);
    }
    let out = dir.join("master_dark.fit");
    stack_master_frames("dark", &files, &out, None).unwrap();
    let master = read_fits(&out).unwrap();
    // Outlier should be rejected so pixel (4, 4) stays ~0.10
    assert!((master.data[4 * w + 4] - 0.10).abs() < 0.01);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_darks_helpers() {
    assert!(is_fits_name("Light_001.fit"));
    assert!(is_fits_name("Light_001.FITS"));
    assert!(!is_fits_name("readme.txt"));
    assert!(matches_glob("Light_M31_30s.fit", "Light_*.fit"));
    assert!(!matches_glob("Dark_30s.fit", "Light_*.fit"));
    assert_eq!(format_duration(60.0), "1 min");
    assert_eq!(format_duration(300.0), "5 min");
    assert_eq!(format_duration(3600.0 * 3.0 + 22.0 * 60.0), "3 h 22 min");
}

#[test]
fn test_wcs_siegel_and_star_detection() {
    // TAN WCS round-trip
    let wcs = TanWcs {
        crpix1: 500.0,
        crpix2: 400.0,
        crval1: 83.82,
        crval2: -5.39,
        cd: [[-0.001, 0.0001], [0.0001, 0.001]],
    };
    let (ra, dec) = wcs.pixel_to_sky(620.5, 310.25);
    let (px, py) = wcs.sky_to_pixel(ra, dec).unwrap();
    assert!((px - 620.5).abs() < 1e-5);
    assert!((py - 310.25).abs() < 1e-5);
    let (xi, eta) = tan_project_deg(84.0, -5.0, 83.82, -5.39).unwrap();
    assert!(xi.abs() > 0.0 && eta.abs() > 0.0);

    // Siegel repeated median with 30% gross outliers
    let mut x = Vec::new();
    let mut y = Vec::new();
    for i in 0..20 {
        let xv = i as f64 * 0.1;
        x.push(xv);
        if i % 4 == 0 {
            y.push(100.0); // gross outlier
        } else {
            y.push(2.5 * xv + 0.7);
        }
    }
    let (slope, intercept) = siegel_slopes(&y, &x);
    assert!((slope - 2.5).abs() < 0.05, "slope={slope}");
    assert!((intercept - 0.7).abs() < 0.05, "intercept={intercept}");

    // Star detection on synthetic Gaussian stars
    let w = 128;
    let h = 128;
    let mut lum = vec![0.01f32; w * h];
    let true_stars = [(32.3, 44.7, 0.8), (90.6, 80.2, 0.6), (64.0, 25.4, 0.7)];
    for &(sx, sy, amp) in &true_stars {
        for y in 0..h {
            for x in 0..w {
                let dx = x as f64 - sx;
                let dy = y as f64 - sy;
                lum[y * w + x] += (amp * (-0.5 * (dx * dx + dy * dy) / (1.8 * 1.8)).exp()) as f32;
            }
        }
    }
    let (found, _bg) = detect_stars_lum(&lum, w, h, 20);
    assert!(found.len() >= 3, "expected >=3 stars, found {}", found.len());
    for &(tx, ty, _) in &true_stars {
        let best = found
            .iter()
            .map(|&(fx, fy)| (fx - tx).hypot(fy - ty))
            .fold(f64::INFINITY, f64::min);
        assert!(best < 0.25, "star ({tx},{ty}) missed, nearest err={best}");
    }
}

#[test]
fn test_stretch_functions_monotonic_and_bounded() {
    let mut r: Vec<f32> = (0..100).map(|i| i as f32 / 99.0).collect();
    let mut g = r.clone();
    let mut b = r.clone();
    apply_asinh_human(&mut r, &mut g, &mut b, 50.0);
    for i in 1..100 {
        assert!(r[i] >= r[i - 1] - 1e-6);
        assert!(r[i] >= 0.0 && r[i] <= 1.0);
    }

    let mut r2: Vec<f32> = (0..100).map(|i| i as f32 / 99.0).collect();
    let mut g2 = r2.clone();
    let mut b2 = r2.clone();
    apply_ght_human(&mut r2, &mut g2, &mut b2, 2.5, 4.0, 0.01, 1.0);
    for i in 1..100 {
        assert!(r2[i] >= r2[i - 1] - 1e-6);
        assert!(r2[i] >= 0.0 && r2[i] <= 1.0);
    }

    let mut r3 = vec![0.02f32; 256];
    let mut g3 = vec![0.02f32; 256];
    let mut b3 = vec![0.02f32; 256];
    for i in 0..256 {
        let jitter = (i as f32 % 7.0) * 0.0005;
        r3[i] += jitter;
        g3[i] += jitter;
        b3[i] += jitter;
    }
    apply_linked_autostretch(&mut r3, &mut g3, &mut b3, -2.8, 0.25);
    assert!(r3[128] > 0.10 && r3[128] < 0.45);

    let mut sr = vec![0.5, 0.8];
    let mut sg = vec![0.5, 0.3];
    let mut sb = vec![0.5, 0.2];
    apply_saturation(&mut sr, &mut sg, &mut sb, 0.5, 0.0);
    // Neutral gray stays neutral
    assert!((sr[0] - 0.5).abs() < 1e-5 && (sg[0] - 0.5).abs() < 1e-5);
    // Chromatic pixel gets more saturated (R - B increases)
    assert!((sr[1] - sb[1]) > 0.6);
}

#[test]
fn test_finish_and_mosaic_geometry() {
    let (x, y, cw, ch) = aspect_box(1000, 2000, (2, 3), (500, 1000), 1.0);
    assert_eq!((cw, ch), (1000, 1500));
    assert_eq!(x, 0);
    assert_eq!(y, 250);

    let mut img = RgbImage {
        width: 4,
        height: 4,
        data: vec![0.5f32; 4 * 4 * 3],
    };
    recolour(&mut img, 0.3, 0.0);
    for &v in &img.data {
        assert!((0.0..=1.0).contains(&v));
    }

    // Largest rectangle in an 8x8 mask with a 2x2 cutout in top-left
    let mut mask = vec![true; 64];
    for y in 0..2 {
        for x in 0..2 {
            mask[y * 8 + x] = false;
        }
    }
    let (_, _, rw, rh) = largest_rectangle(&mask, 8, 8);
    assert_eq!(rw * rh, 48);

    // Valid mask planes
    let p0 = vec![0.5f32; 16];
    let vm = valid_mask_planes(&[&p0], 4, 4, 0);
    assert!(vm.iter().all(|&v| v));

    // Spherical separation & RA wrap-around mean
    assert!((separation_deg(0.0, 0.0, 0.0, 1.0) - 1.0).abs() < 1e-6);
    let (mra, mdec) = mean_pointing(&[(359.5, 10.0), (0.5, 10.0)]);
    assert!(!(0.01..=359.99).contains(&mra), "mra={mra}");
    assert!((mdec - 10.0).abs() < 0.01);
}

#[test]
fn test_archive_zip_safety() {
    assert!(safe_name("starnet++/starnet++"));
    assert!(!safe_name("../evil"));
    assert!(!safe_name("a/../../evil"));
    assert!(!safe_name("/etc/passwd"));
    assert!(!safe_name("C:\\Windows\\System32"));
    assert!(!safe_name("bad\0name"));
    assert!(is_symlink_mode(Some(0o120777)));
    assert!(!is_symlink_mode(Some(0o100644)));
}

#[test]
fn test_plan_clock_and_shipped_plans() {
    assert_eq!(clock_to_min("21:30").unwrap(), 21 * 60 + 30);
    assert_eq!(min_to_clock(21 * 60 + 30), "21:30");
    assert!(clock_to_min("25:00").is_err());

    // Load every committed plan file in plans/*.toml
    let plans_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("plans");
    if plans_dir.is_dir() {
        let mut count = 0;
        for entry in std::fs::read_dir(&plans_dir).unwrap() {
            let p = entry.unwrap().path();
            if p.extension().and_then(|e| e.to_str()) == Some("toml") {
                let plan = load_plan(&p)
                    .unwrap_or_else(|e| panic!("failed to load {}: {e}", p.display()));
                let rendered = to_toml(&plan);
                assert!(!rendered.is_empty());
                count += 1;
            }
        }
        assert!(count > 0, "expected at least one shipped plan in plans/");
    }
}

#[test]
fn test_pipeline_skip_logic() {
    let dir = tmp_dir("pipe_skip");
    let s = resolve(&dir, None, &HashMap::new(), false).unwrap();
    let inp = dir.join("stack.fit");
    let out = dir.join("bge.fits");
    let out_bg = dir.join("bge_background.fits");
    std::fs::write(&inp, b"in").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&out, b"out").unwrap();
    std::fs::write(&out_bg, b"bg").unwrap();

    let params = stage_params("bge", &s, None);
    record_params(&dir, "bge", &params).unwrap();

    let (ok, reason) = up_to_date(&dir, "bge", &s, None, &params);
    assert!(ok, "expected stage to be up to date, got: {reason}");

    let mut changed_cli = HashMap::new();
    changed_cli.insert(
        ("bge".to_string(), "smoothing".to_string()),
        Val::Float(0.25),
    );
    let s2 = resolve(&dir, None, &changed_cli, false).unwrap();
    let params2 = stage_params("bge", &s2, None);
    let (ok2, reason2) = up_to_date(&dir, "bge", &s2, None, &params2);
    assert!(!ok2, "expected stage to be stale after param change");
    assert!(reason2.contains("smoothing") || reason2.contains("changed"));

    let _ = config::schema(); // verify schema builds cleanly
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn selection_digest_distinguishes_nights_with_duplicate_filenames() {
    use crate::pipeline::selection_digest;
    let first = PathBuf::from("night1/Light_001.fit");
    let second = PathBuf::from("night2/Light_001.fit");
    assert_ne!(
        selection_digest(std::slice::from_ref(&first)),
        selection_digest(std::slice::from_ref(&second))
    );
    let mut files = [first, second];
    let digest = selection_digest(&files);
    files.reverse();
    assert_eq!(selection_digest(&files), digest);
}

#[test]
fn changing_cpu_request_invalidates_stack_and_bge_once() {
    let work = tmp_dir("cpu_skip");
    let subs = work.join("subs");
    std::fs::create_dir(&subs).unwrap();
    std::fs::write(subs.join("Light_0.fit"), b"input").unwrap();
    for name in ["stack.fit", "bge.fits", "bge_background.fits"] {
        std::fs::write(work.join(name), b"output").unwrap();
    }
    let mut overrides = HashMap::from([
        (("target".into(), "subs".into()), Val::Str(subs.display().to_string())),
        (("target".into(), "dark".into()), Val::Str("none".into())),
    ]);
    for (cpu, expected_skip) in [(false, false), (true, false), (true, true), (false, false)] {
        for stage in ["stack", "bge"] {
            overrides.insert((stage.into(), "cpu".into()), Val::Bool(cpu));
        }
        let s = resolve(&work, None, &overrides, false).unwrap();
        let table = crate::pipeline::build_stack_table(&s, Some(&work), false).unwrap();
        for stage in ["stack", "bge"] {
            let params = stage_params(stage, &s, Some(&table));
            assert_eq!(params.get("cpu").is_some(), cpu);
            let (skip, why) = up_to_date(&work, stage, &s, Some(&table), &params);
            assert_eq!(skip, expected_skip, "{stage} cpu={cpu}: {why}");
            record_params(&work, stage, &params).unwrap();
        }
    }
    std::fs::remove_dir_all(work).unwrap();
}

// ---------------------------------------------------------------- regressions (rust-v2 review)

fn fits_bytes(cards: &[String], data: &[u8]) -> Vec<u8> {
    let mut h = String::new();
    for c in cards {
        h.push_str(&format!("{c:<80}"));
    }
    h.push_str(&format!("{:<80}", "END"));
    let mut out = h.into_bytes();
    out.resize(out.len().div_ceil(2880) * 2880, b' ');
    out.extend_from_slice(data);
    out.resize(out.len().div_ceil(2880) * 2880, 0);
    out
}

fn small_fits_cards() -> Vec<String> {
    ["SIMPLE  =                    T", "BITPIX  =                   16", "NAXIS   =                    2",
     "NAXIS1  =                    4", "NAXIS2  =                    2"]
        .iter()
        .map(|s| s.to_string())
        .collect()
}

#[test]
fn test_fits_header_with_non_ascii_bytes_reads() {
    let dir = tmp_dir("fits_nonascii");
    let mut cards = small_fits_cards();
    cards.push("OBSERVER= 'x'".to_string());
    let mut bytes = fits_bytes(&cards, &[0u8; 16]);
    // a Latin-1 byte at column 0 of the OBSERVER card, and one inside the value
    bytes[5 * 80] = 0xE9;
    bytes[5 * 80 + 12] = 0xB0;
    let p = dir.join("a.fit");
    std::fs::write(&p, &bytes).unwrap();
    let img = crate::fits::read_fits(&p).expect("non-ASCII header bytes must not panic or fail");
    assert_eq!((img.header.width, img.header.height), (4, 2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_fits_header_larger_than_file_is_an_error() {
    let dir = tmp_dir("fits_trunc");
    let mut cards = small_fits_cards();
    cards[3] = "NAXIS1  =               400000".to_string();
    cards[4] = "NAXIS2  =               400000".to_string();
    let p = dir.join("a.fit");
    std::fs::write(&p, fits_bytes(&cards, &[0u8; 16])).unwrap();
    let e = crate::fits::read_fits(&p).expect_err("must refuse").to_string();
    assert!(e.contains("truncated or damaged"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_plan_local_time_in_dst_gap_and_overlap() {
    use chrono::{NaiveDate, TimeZone};
    let z: chrono_tz::Tz = "America/Chicago".parse().unwrap();
    // 02:30 does not exist on 8 March 2026 (clocks go 02:00 -> 03:00); read with CST (-6)
    let gap = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap().and_hms_opt(2, 30, 0).unwrap();
    let u = crate::plan::local_to_utc(&z, &gap).unwrap();
    assert_eq!(u, chrono::Utc.with_ymd_and_hms(2026, 3, 8, 8, 30, 0).unwrap());
    // 01:30 happens twice on 1 November 2026; the first is CDT (-5)
    let twice = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap().and_hms_opt(1, 30, 0).unwrap();
    let u = crate::plan::local_to_utc(&z, &twice).unwrap();
    assert_eq!(u, chrono::Utc.with_ymd_and_hms(2026, 11, 1, 6, 30, 0).unwrap());
}

#[test]
fn test_plan_share_id_accepts_only_seestar_links() {
    use crate::plan::share_id;
    assert_eq!(share_id("https://app.zwoastro.com/Seestar/plan?id=Ab_3-x").unwrap(), "Ab_3-x");
    assert_eq!(share_id(" https://zwo.biz/Seestar/plan?lang=en&id=q1#x ").unwrap(), "q1");
    assert_eq!(share_id("Ab12").unwrap(), "Ab12");
    for bad in [
        "https://evil.example/Seestar/plan?id=a",
        "https://app.zwoastro.com.evil.example/Seestar/plan?id=a",
        "https://app.zwoastro.com/other?id=a",
        "https://app.zwoastro.com/Seestar/plan?id=../x",
        "https://app.zwoastro.com/Seestar/plan",
        "ftp://app.zwoastro.com/Seestar/plan?id=a",
        "a/b",
        "",
    ] {
        assert!(share_id(bad).is_err(), "accepted {bad:?}");
    }
}

#[test]
fn test_spcc_digest_skips_case_collisions_and_is_order_free() {
    use crate::models::spcc_entries_digest;
    let e = |a: &str, h: &str| (a.to_string(), h.to_string());
    let base = vec![e("osc_sensors/a.json", "11"), e("wb_refs/b.json", "22")];
    let mut more = base.clone();
    more.push(e("wb_refs/Star_M9iii.json", "33"));
    more.push(e("wb_refs/Star_m9iii.json", "44"));
    more.reverse();
    assert_eq!(spcc_entries_digest(&base), spcc_entries_digest(&more));
    let mut changed = base.clone();
    changed[0].1 = "12".into();
    assert_ne!(spcc_entries_digest(&base), spcc_entries_digest(&changed));
}

#[test]
fn test_dark_flags_conflict() {
    use clap::Parser;
    let cases: [&[&str]; 3] = [
        &["darkroom", "stack", "--work", "w", "--dark", "d.fit", "--no-dark"],
        &["darkroom", "run", "--work", "w", "--dark", "d.fit", "--dark-library", "lib"],
        &["darkroom", "init", "--work", "w", "--dark-library", "lib", "--no-dark"],
    ];
    for args in cases {
        assert!(crate::cli::Cli::try_parse_from(args).is_err(), "{args:?} accepted");
    }
}

#[test]
fn test_fast_fits_u16_decode_is_bit_exact() {
    let mut raw = Vec::with_capacity(65536 * 2);
    for v in i16::MIN..=i16::MAX {
        raw.extend_from_slice(&v.to_be_bytes());
    }
    let mut fast = vec![0.0f32; 65536];
    crate::fits::decode_pixels(&raw, 16, 1.0, 32768.0, &mut fast, Path::new("mem.fit")).unwrap();
    let inv = 1.0_f64 / 65535.0;
    for (i, v) in (i16::MIN..=i16::MAX).enumerate() {
        let ref_val = ((v as f64 + 32768.0) * inv) as f32;
        assert_eq!(
            fast[i].to_bits(),
            ref_val.to_bits(),
            "mismatch at i16={v}: fast={} ref={ref_val}",
            fast[i]
        );
    }
}

#[test]
fn test_calibrate_cfa_rows_and_fits_direct_match_full_frame() {
    use std::sync::Arc;
    use crate::calib::{pack_cfa_f16, CalibrationContext};
    use crate::framestore::{FitsFrameSource, FrameStore};

    let dir = tmp_dir("fits_direct");
    let (w, h) = (32usize, 48usize);
    let npix = w * h;

    // Synthetic dark with hot/cold pixels scattered across rows including boundaries
    let mut dark = vec![0.02f32; npix];
    for y in 0..h {
        for x in 0..w {
            dark[y * w + x] += ((x * 7 + y * 13) % 11) as f32 * 0.0005;
        }
    }
    dark[2 * w + 5] = 0.90;
    dark[15 * w + 10] = 0.95;
    dark[16 * w + 11] = 0.0;
    dark[31 * w + 20] = 0.88;
    dark[46 * w + 14] = 0.92;

    let mut flat = vec![0.5f32; npix];
    for y in 0..h {
        for x in 0..w {
            flat[y * w + x] = 0.4 + 0.2 * (x as f32 / w as f32);
        }
    }

    let calib = Arc::new(
        CalibrationContext::new(w, h, BayerPattern::Grbg, Some(dark), None, Some(flat), 3.0)
            .unwrap(),
    );
    assert!(calib.bad_pixels.len() >= 4, "expected hot pixels flagged");

    let mut hdr = FitsHeader::default();
    hdr.set_str("BAYERPAT", "GRBG");

    let mut sources = Vec::new();
    let mut ram_store = FrameStore::new(2, w, h, true, &dir).unwrap();
    for f_idx in 0..2 {
        let p = dir.join(format!("sub_{f_idx}.fit"));
        let mut raw_data = vec![0.0f32; npix];
        for y in 0..h {
            for x in 0..w {
                raw_data[y * w + x] =
                    0.05 + (f_idx as f32) * 0.03 + ((x * 3 + y * 5) % 97) as f32 * 0.004;
            }
        }
        write_mono_f32_fits(&p, w, h, &raw_data, Some(&hdr), None, &[]).unwrap();
        let img = read_fits(&p).unwrap();
        sources.push(FitsFrameSource {
            path: p,
            data_offset: img.header.data_offset,
            bitpix: img.header.bitpix,
            bscale: img.header.bscale,
            bzero: img.header.bzero,
            calib_idx: 0,
        });
        let mut full = img.data;
        calib.calibrate_cfa(&mut full);
        ram_store.put(f_idx, pack_cfa_f16(&full)).unwrap();
    }

    let first_path = sources[0].path.clone();
    let mut direct = FrameStore::new_fits_direct(sources, w, h, Arc::clone(&calib));
    // Force small read-ahead budget (8 rows/frame) so refills happen in both directions
    direct.set_read_budget((2 * w * 2 * 8) as u64);

    for &(y0, rows) in &[(0, 5), (4, 6), (14, 5), (30, 6), (40, 8), (12, 7), (0, h)] {
        for fi in 0..2 {
            let expected = ram_store.read_rows(fi, y0, rows).unwrap();
            let got = direct.read_rows(fi, y0, rows).unwrap();
            assert_eq!(got, expected, "FitsDirect mismatch frame={fi} rows={y0}+{rows}");
        }
    }

    // Mix a cached slot with a streamed slot and change their stacking order.
    direct.put(0, ram_store.read_rows(0, 0, h).unwrap()).unwrap();
    direct.keep(&[1, 0]);
    std::fs::remove_file(first_path).unwrap();
    for (i, slot) in [1, 0].into_iter().enumerate() {
        assert_eq!(direct.read_rows(i, 11, 9).unwrap(), ram_store.read_rows(slot, 11, 9).unwrap());
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_black_point_knee() {
    use crate::finish::BlackPoint;
    // Without a knee it is the plain clip.
    let hard = BlackPoint::new(0.1, 0.0);
    assert_eq!(hard.apply(0.05), 0.0);
    assert!((hard.apply(0.55) - 0.5).abs() < 1e-6);
    // With a knee: ends fixed, monotonic, and nothing just below the black point is cut to 0.
    let soft = BlackPoint::new(0.1, 0.08);
    assert!(soft.apply(0.0).abs() < 1e-6);
    assert!((soft.apply(1.0) - 1.0).abs() < 1e-6);
    assert!(soft.apply(0.09) > 0.0);
    let mut prev = -1.0f32;
    for i in 0..=1000 {
        let y = soft.apply(i as f32 / 1000.0);
        assert!(y >= prev);
        prev = y;
    }
}

#[test]
fn test_box_mean_matches_brute_force() {
    use crate::finish::box_mean;
    let (w, h, r) = (9usize, 7usize, 2usize);
    let src: Vec<f32> = (0..w * h).map(|i| ((i * 37) % 11) as f32).collect();
    let refl = |i: isize, n: usize| -> usize {
        let p = 2 * n as isize;
        let mut k = i.rem_euclid(p);
        if k >= n as isize {
            k = p - 1 - k;
        }
        k as usize
    };
    let got = box_mean(&src, w, h, r);
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0f64;
            for dy in -(r as isize)..=(r as isize) {
                for dx in -(r as isize)..=(r as isize) {
                    s += src[refl(y as isize + dy, h) * w + refl(x as isize + dx, w)] as f64;
                }
            }
            let want = s / ((2 * r + 1) * (2 * r + 1)) as f64;
            assert!((got[y * w + x] as f64 - want).abs() < 1e-4, "({x},{y}) {} vs {want}", got[y * w + x]);
        }
    }
}

#[test]
fn test_hdr_compress_leaves_faint_parts_and_keeps_order() {
    use crate::finish::hdr_compress;
    let (w, h) = (80usize, 80usize);
    // faint sky with a bright disc in the middle that has some ripple on it
    let mut rgb = vec![0.0f32; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let d = ((x as f32 - 40.0).powi(2) + (y as f32 - 40.0).powi(2)).sqrt();
            let v = if d < 20.0 { 0.85 + 0.05 * ((x as f32) * 0.8).sin() } else { 0.08 };
            for c in 0..3 {
                rgb[(y * w + x) * 3 + c] = v * [1.0, 0.9, 0.8][c];
            }
        }
    }
    assert_eq!(hdr_compress(&rgb, w, h, 0.0), rgb);
    let out = hdr_compress(&rgb, w, h, 0.5);
    let px = |img: &[f32], x: usize, y: usize, c: usize| img[(y * w + x) * 3 + c];
    // the faint sky far from the disc does not change
    assert!((px(&out, 2, 2, 0) - px(&rgb, 2, 2, 0)).abs() < 1e-5);
    // the bright disc gets darker but stays brighter than the sky
    assert!(px(&out, 40, 40, 0) < px(&rgb, 40, 40, 0) - 0.05);
    assert!(px(&out, 40, 40, 0) > px(&out, 2, 2, 0) * 2.0);
    // colour ratios are kept
    let r0 = px(&rgb, 40, 40, 2) / px(&rgb, 40, 40, 0);
    let r1 = px(&out, 40, 40, 2) / px(&out, 40, 40, 0);
    assert!((r0 - r1).abs() < 1e-3);
}

#[test]
fn test_remove_green() {
    use crate::finish::remove_green;
    let mut a = vec![0.2f32, 0.6, 0.4, 0.5, 0.3, 0.5];
    remove_green(&mut a, 1.0);
    assert!((a[1] - 0.3).abs() < 1e-6); // green clipped to the mean of red and blue
    assert!((a[4] - 0.3).abs() < 1e-6); // not green: unchanged
    let mut b = vec![0.2f32, 0.6, 0.4];
    remove_green(&mut b, 0.5);
    assert!((b[1] - 0.45).abs() < 1e-6);
}

#[test]
fn test_list_subs_discovers_multi_night_subdirs() {
    let dir = tmp_dir("multi_night_subs");
    std::fs::create_dir_all(dir.join("2026-11-15")).unwrap();
    std::fs::create_dir_all(dir.join("2026-11-20")).unwrap();
    std::fs::create_dir_all(dir.join("darks")).unwrap();
    std::fs::create_dir_all(dir.join(".hidden")).unwrap();

    std::fs::write(dir.join("2026-11-15/Light_001.fit"), b"x").unwrap();
    std::fs::write(dir.join("2026-11-20/Light_002.fit"), b"x").unwrap();
    std::fs::write(dir.join("darks/Light_dark.fit"), b"x").unwrap();
    std::fs::write(dir.join(".hidden/Light_hid.fit"), b"x").unwrap();

    let found = crate::darks::list_subs(&dir, "Light_*.fit").unwrap();
    assert_eq!(found.len(), 2, "expected 2 night subs, got {found:?}");
    assert!(found.iter().all(|p| !p.to_string_lossy().contains("darks")));
    assert!(found.iter().all(|p| !p.to_string_lossy().contains(".hidden")));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_apply_palette() {
    use crate::finish::apply_palette;
    let orig = vec![0.8f32, 0.2, 0.4, 0.1, 0.7, 0.5];

    // rgb is a no-op
    let mut rgb = orig.clone();
    apply_palette(&mut rgb, "rgb");
    assert_eq!(rgb, orig);

    // hoo: R = Ha, G = B = 0.5 * (G + B)
    let mut hoo = orig.clone();
    apply_palette(&mut hoo, "hoo");
    assert!((hoo[0] - 0.8).abs() < 1e-6);
    assert!((hoo[1] - 0.3).abs() < 1e-6);
    assert!((hoo[2] - 0.3).abs() < 1e-6);
    assert!((hoo[3] - 0.1).abs() < 1e-6);
    assert!((hoo[4] - 0.6).abs() < 1e-6);
    assert!((hoo[5] - 0.6).abs() < 1e-6);

    // foraxx: R = Ha, B = OIII, G lies between Ha and OIII
    let mut fx = orig.clone();
    apply_palette(&mut fx, "foraxx");
    assert!((fx[0] - 0.8).abs() < 1e-6);
    assert!((fx[2] - 0.3).abs() < 1e-6);
    assert!(fx[1] > 0.3 && fx[1] < 0.8, "expected G between OIII and Ha, got {}", fx[1]);
    assert!(fx.iter().all(|v| (0.0..=1.0).contains(v)));
}

#[test]
fn test_stride_and_palette_validation() {
    let dir = tmp_dir("stride_palette_val");

    let mut ov = HashMap::new();
    ov.insert(("denoise".into(), "stride".into()), Val::Int(192));
    ov.insert(("finish".into(), "palette".into()), Val::Str("foraxx".into()));
    let s = config::resolve(&dir, None, &ov, false).unwrap();
    assert_eq!(s.get_i64("denoise", "stride"), 192);
    assert_eq!(s.get_str("finish", "palette"), Some("foraxx"));

    let mut bad_stride = HashMap::new();
    bad_stride.insert(("denoise".into(), "stride".into()), Val::Int(240));
    assert!(config::resolve(&dir, None, &bad_stride, false).is_err());

    let mut bad_pal = HashMap::new();
    bad_pal.insert(("finish".into(), "palette".into()), Val::Str("sho".into()));
    assert!(config::resolve(&dir, None, &bad_pal, false).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_select_dark_candidates_multi_temp() {
    use crate::darks::select_dark_candidates;
    let dir = tmp_dir("multi_temp_darks");
    let lib = dir.join("darklibrary");
    std::fs::create_dir_all(&lib).unwrap();

    // Create two 20C darks (different dates) and one 10C dark, plus one light sub.
    let img = vec![0.01f32; 16 * 16];
    let make_fits = |p: &std::path::Path, exp: f64, gain: f64, temp: f64, date: &str| {
        let mut h = FitsHeader::default();
        h.cards.insert("EXPTIME".into(), format!("{exp}"));
        h.cards.insert("GAIN".into(), format!("{gain}"));
        h.cards.insert("CCD-TEMP".into(), format!("{temp}"));
        h.cards.insert("DATE-OBS".into(), date.into());
        crate::fits::write_mono_f32_fits(p, 16, 16, &img, Some(&h), None, &[]).unwrap();
    };
    make_fits(&lib.join("dark_10s_g80_10C_2026-11-01.fit"), 10.0, 80.0, 10.0, "2026-11-01T00:00:00");
    make_fits(&lib.join("dark_10s_g80_20C_2026-10-01.fit"), 10.0, 80.0, 20.0, "2026-10-01T00:00:00");
    make_fits(&lib.join("dark_10s_g80_20C_2026-12-01.fit"), 10.0, 80.0, 20.0, "2026-12-01T00:00:00");
    let light = dir.join("light.fit");
    make_fits(&light, 10.0, 80.0, 15.0, "2026-12-05T00:00:00");
    let mut meta = crate::config::CameraMeta::default();
    meta.darks_glob = "*.fit".into();
    let surv = crate::darks::survey(&[light]).unwrap();

    let cands = select_dark_candidates(&lib, &meta, Some(10.0), Some(80.0), Some(&surv)).unwrap();
    assert_eq!(cands.len(), 2, "expected 1 candidate per distinct temperature");
    assert!((cands[0].temp.unwrap() - 10.0).abs() < 0.1);
    assert!((cands[1].temp.unwrap() - 20.0).abs() < 0.1);
    assert!(
        cands[1].path.to_string_lossy().contains("2026-12-01"),
        "expected newest 20C dark, got {:?}",
        cands[1].path
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_cli_parse_inspect() {
    use clap::Parser;
    let cli = crate::cli::Cli::try_parse_from([
        "darkroom",
        "inspect",
        "--subs",
        "/tmp/subs",
        "--json",
    ])
    .unwrap();
    match cli.cmd {
        crate::cli::Cmd::Inspect { subs, json, .. } => {
            assert_eq!(subs, std::path::PathBuf::from("/tmp/subs"));
            assert!(json);
        }
        _ => panic!("expected Cmd::Inspect"),
    }
}

#[test]
fn test_pack_cfa_f16_matches_scalar_bit_exact() {
    use crate::calib::{f32_to_f16, pack_cfa_f16};
    let mut vals = vec![
        0.0f32, -0.0, 1.0, -1.0, 0.0001, 0.123456, 65504.0, 1e9, -1e9, 1e-7, 0.5, 0.9999,
        123.45, -42.25, std::f32::consts::PI, std::f32::consts::E, 0.000061035, 0.00001, 0.75,
    ];
    for i in 0..100 {
        vals.push((i as f32 - 50.0) * 0.0137);
    }
    let packed = pack_cfa_f16(&vals);
    assert_eq!(packed.len(), vals.len());
    for (idx, (&v, &got)) in vals.iter().zip(packed.iter()).enumerate() {
        let want = f32_to_f16(v);
        assert_eq!(got, want, "mismatch at idx {idx} for val {v}: got {got:#06x} want {want:#06x}");
    }
}

#[test]
fn test_pass1_blocks_and_fits_direct_blocks_match_whole_frame() {
    use std::sync::Arc;
    use crate::calib::{cfa_channel_stats, pack_cfa_f16, CalibrationContext};
    use crate::fits::read_fits_raw;
    use crate::framestore::{FitsFrameSource, FrameStore};
    use crate::stars::analyze_cfa_with_buf;

    // Taller than several 32-row blocks, with an odd height so the last block is short.
    let dir = tmp_dir("pass1_blocks");
    let (w, h) = (40usize, 101usize);
    let npix = w * h;
    let mut dark = vec![0.02f32; npix];
    for (i, d) in dark.iter_mut().enumerate() {
        *d += (i % 13) as f32 * 0.0004;
    }
    // Hot pixels next to block edges (rows 31, 32, 33, 64) and at the frame edges.
    for &(y, x) in &[(1usize, 3usize), (31, 7), (32, 20), (33, 9), (64, 30), (99, 12)] {
        dark[y * w + x] = 0.9;
    }
    let calib = Arc::new(
        CalibrationContext::new(w, h, BayerPattern::Rggb, Some(dark), None, None, 3.0).unwrap(),
    );
    assert!(calib.bad_pixels.len() >= 6, "expected the hot pixels flagged");

    let mut raw_data = vec![0.0f32; npix];
    for y in 0..h {
        for x in 0..w {
            raw_data[y * w + x] = 0.05 + ((x * 3 + y * 7) % 89) as f32 * 0.003;
        }
    }
    raw_data[50 * w + 20] = 0.8; // a "star"
    let p = dir.join("sub.fit");
    write_mono_f32_fits(&p, w, h, &raw_data, None, None, &[]).unwrap();

    // Whole frame, step by step.
    let img = read_fits(&p).unwrap();
    let mut full = img.data.clone();
    calib.calibrate_cfa(&mut full);
    let (med_w, mad_w) = cfa_channel_stats(&full, w, h, BayerPattern::Rggb);
    let mut lum_w = Vec::new();
    let _ = analyze_cfa_with_buf(&full, w, h, BayerPattern::Rggb, 200, &mut lum_w);
    let packed_w = pack_cfa_f16(&full);

    // Block-wise.
    let mut raw = Vec::new();
    let hdr = read_fits_raw(&p, &mut raw).unwrap();
    let (mut block, mut lum_b) = (Vec::new(), Vec::new());
    let mut packed_b = vec![0u16; npix];
    let (med_b, mad_b) = crate::stack::pass1_blocks(
        &raw, &hdr, &p, &calib, BayerPattern::Rggb, &mut block, &mut lum_b, Some(&mut packed_b),
    )
    .unwrap();
    assert_eq!(packed_b, packed_w, "packed frames differ");
    assert_eq!(lum_b, lum_w, "luminance differs");
    assert_eq!((med_b, mad_b), (med_w, mad_w), "colour statistics differ");

    // Re-reading the sub during stacking, with windows of about 70 rows (several blocks).
    let src = FitsFrameSource {
        path: p.clone(),
        data_offset: img.header.data_offset,
        bitpix: img.header.bitpix,
        bscale: img.header.bscale,
        bzero: img.header.bzero,
        calib_idx: 0,
    };
    let mut direct = FrameStore::new_fits_direct(vec![src], w, h, Arc::clone(&calib));
    direct.set_read_budget((w * 2 * 70) as u64);
    for &(y0, rows) in &[(0usize, 10usize), (30, 40), (60, 41), (0, h)] {
        let got = direct.read_rows(0, y0, rows).unwrap();
        assert_eq!(got, packed_w[y0 * w..(y0 + rows) * w].to_vec(), "rows {y0}+{rows} differ");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[should_panic(expected = "CFA packing requires equal slice lengths")]
fn pack_checks_lengths_in_release() {
    crate::calib::pack_cfa_f16_into(&[0.0; 8], &mut [0; 7]);
}

#[test]
fn negative_cfa_and_nonfinite_decode() {
    let cfa = pack_cfa_f16(&[-0.04; 64]);
    let rgb = debayer_rcd_band_f16(&cfa, 8, 8, 0, 8, BayerPattern::Rggb);
    assert!(rgb.iter().flatten().all(|v| v.is_finite()));
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for i in [0, 8, 31] {
            let mut raw = [0; 128];
            raw[4*i..4*i+4].copy_from_slice(&v.to_be_bytes());
            assert!(crate::fits::decode_pixels(&raw, -32, 1., 0., &mut [0.; 32], Path::new("bad.fit")).is_err());
        }
    }
}

#[test]
fn optional_colour_controls_only_change_their_own_stage_records() {
    let dir = tmp_dir("colour_controls");
    let default = resolve(&dir, None, &HashMap::new(), false).unwrap();
    for (stage, key, other) in [("stretch", "highlights", "finish"), ("finish", "chroma", "stretch")] {
        assert!(stage_params(stage, &default, None).get(key).is_none());
        let set = |v| resolve(&dir, None, &HashMap::from([
            ((stage.to_string(), key.to_string()), Val::Float(v)),
        ]), false);
        assert!(set(-0.01).is_err());
        assert!(set(1.01).is_err());
        let enabled = set(0.5).unwrap();
        assert_eq!(stage_params(stage, &enabled, None)[key], 0.5);
        assert_eq!(stage_params(other, &enabled, None), stage_params(other, &default, None));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn unique_lights_check_content_before_dropping_copies() {
    let root = std::env::temp_dir().join(format!("darkroom-lights-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let mut data = vec![b' '; 5760];
    let camera = b"CREATOR = 'ZWO Seestar S30 Pro'";
    data[..camera.len()].copy_from_slice(camera);
    let first = root.join("Light_0.fit");
    let last = root.join("Light_3.fit");
    std::fs::write(&first, &data).unwrap();
    std::fs::hard_link(&first, root.join("Light_1.fit")).unwrap();
    std::fs::copy(&first, root.join("Light_2.fit")).unwrap();
    data[3000] = 1;
    std::fs::write(&last, &data).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&first, root.join("Light_4.fit")).unwrap();
    let (files, matched) = crate::pipeline::select_subs(&root, "Light_*.fit").unwrap();
    assert!(matched);
    assert_eq!(files, vec![first, last]);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn auto_mosaic_refreshes_legacy_crop_but_respects_explicit_coverage() {
    let work = tmp_dir("auto_mosaic_skip");
    let subs = work.join("subs");
    std::fs::create_dir(&subs).unwrap();
    std::fs::write(subs.join("Light_0.fit"), b"input").unwrap();
    std::fs::write(work.join("stack.fit"), b"output").unwrap();
    let mut overrides = HashMap::from([
        (("target".into(), "subs".into()), Val::Str(subs.display().to_string())),
        (("target".into(), "dark".into()), Val::Str("none".into())),
        (("stack".into(), "mosaic".into()), Val::Bool(true)),
    ]);
    let params = |ov: &HashMap<_, _>| {
        let settings = resolve(&work, None, ov, false).unwrap();
        let table = crate::pipeline::build_stack_table(&settings, Some(&work), false).unwrap();
        let params = stage_params("stack", &settings, Some(&table));
        (settings, table, params)
    };
    let (settings, table, auto) = params(&overrides);
    assert_eq!(auto["mosaic_crop"], "auto");
    overrides.insert(("stack".into(), "mosaic_crop".into()), Val::Str("rotate".into()));
    let (explicit, wide_table, wide) = params(&overrides);
    record_params(&work, "stack", &wide).unwrap();
    let path = work.join("logs/stack.params.json");
    let mut record: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(up_to_date(&work, "stack", &explicit, Some(&wide_table), &wide).0);
    let digest = record["output_sha256"].take();
    std::fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
    assert!(!up_to_date(&work, "stack", &explicit, Some(&wide_table), &wide).0);
    record["output_sha256"] = digest;
    for version in [4, 5, 7] {
        record["algorithm"] = version.into();
        std::fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
        assert!(!up_to_date(&work, "stack", &explicit, Some(&wide_table), &wide).0);
    }
    record_params(&work, "stack", &wide).unwrap();
    assert!(!up_to_date(&work, "stack", &settings, Some(&table), &auto).0);
    record_params(&work, "stack", &auto).unwrap();
    assert!(up_to_date(&work, "stack", &settings, Some(&table), &auto).0);

    overrides.insert(("stack".into(), "crop_coverage".into()), Val::Int(25));
    let (_, _, manual) = params(&overrides);
    overrides.remove(&("stack".into(), "mosaic_crop".into()));
    assert_eq!(manual, params(&overrides).2);
    assert!(manual.get("mosaic_crop").is_none());
    std::fs::remove_dir_all(work).unwrap();
}

#[test]
fn finish_requires_a_valid_pair_for_reuse_and_export() {
    use crate::image_io::{write_jpeg_rgb, write_tiff_u16_rgb};
    let work = tmp_dir("validated_pair");
    let jpg = work.join("final.jpg");
    let tif = work.join("final.tif");
    let image = RgbImage::new(64, 48, vec![0.5; 64 * 48 * 3]);
    let input = work.join("stretched.tif");
    write_tiff_u16_rgb(&input, &image).unwrap();
    write_tiff_u16_rgb(&tif, &image).unwrap();
    write_jpeg_rgb(&jpg, &image, 95).unwrap();
    let original = std::fs::read(&tif).unwrap();
    let preview = std::fs::read(&jpg).unwrap();
    // No metadata at all, as when copying only the two final files.
    crate::finals::validate(&work).unwrap();
    assert!(!work.join("logs").exists());
    std::fs::write(&tif, &original[..128]).unwrap();
    assert!(crate::finals::validate(&work).is_err());
    std::fs::write(&tif, &original).unwrap();
    std::fs::write(&jpg, &preview[..preview.len()-2]).unwrap();
    assert!(crate::finals::validate(&work).is_err());
    write_jpeg_rgb(&jpg, &RgbImage::new(16, 16, vec![0.25; 768]), 95).unwrap();
    assert!(crate::finals::validate(&work).is_err());
    std::fs::write(&jpg, &preview).unwrap();

    let overrides = HashMap::from([(("finish".into(), "stars".into()), Val::Str("keep".into()))]);
    let s = resolve(&work, None, &overrides, false).unwrap();
    let params = stage_params("finish", &s, None);
    record_params(&work, "finish", &params).unwrap();
    let reusable = || up_to_date(&work, "finish", &s, None, &params).0;
    assert!(reusable());
    crate::finals::validate(&work).unwrap();
    // A same-size change still invalidates a recorded final.
    let mut changed = original.clone();
    changed[100] ^= 1;
    std::fs::write(&tif, changed).unwrap();
    assert!(!reusable());
    assert!(crate::finals::validate(&work).is_err());
    std::fs::write(&tif, original).unwrap();
    std::fs::write(&jpg, []).unwrap();
    assert!(!reusable());
    std::fs::write(&jpg, &preview).unwrap();
    // Interruption after one atomic rename must not create a "legacy" project.
    crate::pipeline::forget_params(&work, "finish").unwrap();
    write_jpeg_rgb(&jpg, &RgbImage::new(64, 48, vec![0.1; 64 * 48 * 3]), 95).unwrap();
    assert!(crate::finals::validate(&work).is_err());
    assert!(!reusable());
    std::fs::write(&jpg, &preview).unwrap();
    record_params(&work, "finish", &params).unwrap();
    let log = work.join("logs/finish.params.json");
    let mut rec: serde_json::Value = serde_json::from_slice(&std::fs::read(&log).unwrap()).unwrap();
    rec.as_object_mut().unwrap().remove("finals");
    std::fs::write(&log, rec.to_string()).unwrap();
    assert!(reusable());
    std::fs::write(&tif, [0; 128]).unwrap();
    assert!(!reusable());
    std::fs::remove_dir_all(work).unwrap();
}

#[test]
fn dual_stretch_keeps_fits_and_display_aligned_and_preserves_unrelated_files() {
    use crate::image_io::read_tiff_rgb;
    use std::fs;
    let work = tmp_dir("dual_stretch");
    let settings = resolve(&work, None, &HashMap::from([
        (("denoise".into(), "sky_strength".into()), Val::Float(0.8)),
        (("deconv".into(), "strength".into()), Val::Float(0.)),
    ]), false).unwrap();
    let (w, h) = (96usize, 75usize);
    let (mut target, mut sky) = (Vec::new(), Vec::new());
    for i in 0..w * h {
        let base = 0.012 + (i % 37) as f32 * 0.0001;
        let star = if (i % w).abs_diff(30usize) < 8 && i / w < 16 { 0.17 } else { 0. };
        target.extend([base + star, base + star * 0.8, base]);
        sky.extend([base, base + star, base + star * 0.5]);
    }
    let protected = ["stretched_target.fit", "stretched_target.tif", "stretched_sky.fit", "stretched_sky.tif"];
    for name in protected {
        fs::write(work.join(name), b"preserve").unwrap();
    }
    for order in ["TOP-DOWN", "BOTTOM-UP"] {
        let mut hdr = FitsHeader::default();
        hdr.set_str("ROWORDER", order);
        for (file, pixels) in [("denoised.fits", &target), ("denoised_sky.fits", &sky)] {
            write_hwc_f32_fits(&work.join(file), w, h, pixels, Some(&hdr), &[]).unwrap();
        }
        crate::pipeline::run_stage_stretch(&work, &settings).unwrap();
        let fits = read_fits(&work.join("stretched.fit")).unwrap();
        assert_eq!(fits.header.get_str("ROWORDER"), Some(order));
        let disp = read_tiff_rgb(&work.join("stretched.tif")).unwrap();
        let pixels = fits.to_hwc().unwrap();
        for y in 0..h {
            let row = if order == "TOP-DOWN" { y } else { h - 1 - y };
            for x in 0..w * 3 {
                let v = pixels[row * w * 3 + x].clamp(0., 1.);
                assert!((v - disp.data[y * w * 3 + x]).abs() <= 1. / 65535.);
            }
        }
        for name in protected {
            assert_eq!(fs::read(work.join(name)).unwrap(), b"preserve");
        }
        for preview in ["target", "sky", "mask"] {
            assert!(work.join(format!("stretched_{preview}.jpg")).is_file());
        }
    }
    fs::remove_dir_all(work).unwrap();
}

#[test]
fn box_mean_preserves_separable_rounding() {
    let negative_zero = crate::finish::box_mean(&[-0.0], 1, 1, 0);
    assert_eq!(negative_zero[0].to_bits(), (-0.0f32).to_bits());
    // Independent scalar reference, sliding along one complete line at a time.
    for (w, h, r) in [(1, 1, 5), (2, 11, 8), (17, 3, 0), (55, 67, 10)] {
        let src: Vec<_> = (0..w*h).map(|i| {
            (i as f32 * 1.234).sin() * if i % 11 == 0 { 1e-12 } else { 1.0 }
        }).collect();
        let pass = |data: &[f32], width: usize, height: usize| {
            let mut out = vec![0.0f32; data.len()];
            for (y, row) in data.chunks_exact(width).enumerate() {
                let at = |k: isize| {
                    let n = width as isize;
                    let i = k.rem_euclid(n * 2);
                    row[if i < n { i } else { 2 * n - i - 1 } as usize] as f64
                };
                let half = r as isize;
                let mut sum: f64 = (-half..=half).map(at).sum();
                for x in 0..width {
                    out[x * height + y] = (sum / (2 * r + 1) as f64) as f32;
                    sum += at(x as isize + half + 1) - at(x as isize - half);
                }
            }
            out
        };
        let expected = pass(&pass(&src, w, h), h, w);
        let got = crate::finish::box_mean(&src, w, h, r);
        assert!(got.iter().zip(&expected).all(|(a, b)| a.to_bits() == b.to_bits()));
    }
}

#[test]
fn inspection_blocks_preserve_metrics_and_thumbnail_samples() {
    use crate::inspect::{inspect_binned, inspect_files};
    use std::sync::OnceLock;
    let dir = tmp_dir("inspect-blocks");
    let (w, h) = (73, 99);
    let files = [dir.join("light.fit")];
    let dark = dir.join("dark.fit");
    for (path, scale) in [(&files[0], 0.3), (&dark, 0.01)] {
        let mut pixels: Vec<_> = (0..w*h).map(|i| ((i * 13) % 17) as f32 * scale / 17.).collect();
        for y in [31, 32, 64] {
            pixels[y * w + 7] = 0.9;
        }
        write_mono_f32_fits(path, w, h, &pixels, None, None, &[]).unwrap();
    }
    for calibration in [None, Some(dark.as_path())] {
        let means = OnceLock::new();
        let a = inspect_files(&dir, &files, calibration, |_, cfa, _, _| {
            let mut samples = Vec::new();
            for y in (0..h-1).step_by(2) {
                for x in (0..w-1).step_by(2) {
                    let p = y*w + x;
                    samples.push((cfa[p] + cfa[p+1] + cfa[p+w] + cfa[p+w+1]) * 0.25);
                }
            }
            means.set(samples).unwrap();
        }).unwrap();
        let b = inspect_binned(&dir, &files, calibration, |_, lum, width, height| {
            assert_eq!((width, height), (w, h));
            assert_eq!(lum, means.get().unwrap());
        }).unwrap();
        assert_eq!(serde_json::to_value(a.frames).unwrap(), serde_json::to_value(b.frames).unwrap());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn beta3_cached_stretch_repairs_damage_before_finishing() {
    use std::fs;
    let work = tmp_dir("repair_stretch");
    let settings = resolve(&work, None, &HashMap::from([
        (("finish".into(), "stars".into()), Val::Str("keep".into())),
    ]), false).unwrap();
    let pixels: Vec<f32> = (0..128*128*3).map(|i| 0.01 + (i % 37) as f32 / 4096.).collect();
    write_hwc_f32_fits(&work.join("denoised.fits"), 128, 128, &pixels, None, &[]).unwrap();
    let run = || {
        let mut ran = Vec::new();
        crate::pipeline::run_pipeline_observed(&work, &settings, "stretch", "finish",
            false, false, |s| ran.push(s.to_owned())).unwrap();
        ran
    };
    assert_eq!(run(), ["stretch", "finish"]);
    assert!(run().is_empty());
    let input = work.join("stretched.tif");
    let output = work.join("final.tif");
    let expected = fs::read(&output).unwrap();
    let modified = input.metadata().unwrap().modified().unwrap();
    crate::image_io::write_tiff_u16_rgb(&input, &RgbImage::new(128,128,vec![0.75;128*128*3])).unwrap();
    fs::File::options().write(true).open(&input).unwrap().set_modified(modified).unwrap();
    for truncate in [false, true] {
        if truncate { fs::write(&input, [0; 128]).unwrap(); }
        assert_eq!(run(), ["stretch", "finish"]);
        assert_eq!(fs::read(&output).unwrap(), expected);
        assert!(run().is_empty());
    }
    fs::remove_dir_all(work).unwrap();
}

#[test]
fn beta3_intermediate_fingerprints_cover_linear_and_dual_outputs() {
    use std::fs;
    let dir = tmp_dir("stage_artifacts");
    let settings = resolve(&dir, None, &HashMap::from([
        (("denoise".into(), "sky_strength".into()), Val::Float(0.9)),
    ]), false).unwrap();
    fs::write(dir.join("stack.fit"), b"stack").unwrap();
    for (stage, files) in [
        ("bge", &["bge.fits"][..]), ("color", &["spcc.fit"][..]),
        ("denoise", &["denoised.fits", "denoised_sky.fits"][..]),
        ("deconv", &["deconvolved.fits", "deconvolved_sky.fits"][..]),
    ] {
        if stage == "bge" { fs::write(dir.join("bge_background.fits"), b"sky").unwrap(); }
        for name in files { fs::write(dir.join(name), b"data").unwrap(); }
        let params = stage_params(stage, &settings, None);
        let skip = || up_to_date(&dir, stage, &settings, None, &params).0;
        record_params(&dir, stage, &params).unwrap();
        assert!(skip(), "{stage}");
        for name in files {
            fs::write(dir.join(name), b"oops").unwrap();
            assert!(!skip(), "{name} was modified");
            fs::write(dir.join(name), b"data").unwrap();
            assert!(skip());
        }
        let log = dir.join(format!("logs/{stage}.params.json"));
        let mut rec: serde_json::Value = serde_json::from_slice(&fs::read(&log).unwrap()).unwrap();
        rec.as_object_mut().unwrap().remove("artifacts");
        fs::write(&log, rec.to_string()).unwrap();
        assert!(!skip(), "legacy records cannot certify existing pixels");
        record_params(&dir, stage, &params).unwrap();
        assert!(skip());
    }
    fs::remove_dir_all(dir).unwrap();
}

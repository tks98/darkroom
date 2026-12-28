//! End-to-end stack and calibration checks with synthetic subs and CPU stacking.

use std::fs::{self, File, FileTimes};
use std::path::{Path, PathBuf};
use std::process::Command;

use darkroom::fits::{read_fits, write_mono_f32_fits, FitsHeader};

const W: usize = 320;
const H: usize = 240;
const N_SUBS: usize = 8;

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("darkroom_e2e_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Small deterministic generator (LCG), so the test does not need a random-number crate.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / ((1u64 << 24) as f32)
    }
}

/// Writes one Bayer (RGGB) sub: a flat sky, noise, and Gaussian stars shifted by (dx, dy).
fn write_sub(path: &Path, stars: &[(f32, f32, f32)], dx: f32, dy: f32, seed: u64, temp: f64) {
    let mut rng = Lcg(seed);
    let mut data = vec![0.0f32; W * H];
    for (i, v) in data.iter_mut().enumerate() {
        let (x, y) = (i % W, i / W);
        // A slightly different sky level per colour, as a real sensor gives.
        let sky = match (y % 2, x % 2) {
            (0, 0) => 0.060,
            (1, 1) => 0.050,
            _ => 0.080,
        };
        *v = sky + (rng.next() - 0.5) * 0.006;
    }
    let sigma = 1.6f32;
    for &(sx, sy, amp) in stars {
        let (cx, cy) = (sx + dx, sy + dy);
        let (x0, x1) = (
            (cx - 8.0).max(0.0) as usize,
            ((cx + 8.0) as usize).min(W - 1),
        );
        let (y0, y1) = (
            (cy - 8.0).max(0.0) as usize,
            ((cy + 8.0) as usize).min(H - 1),
        );
        for y in y0..=y1 {
            for x in x0..=x1 {
                let r2 = (x as f32 - cx).powi(2) + (y as f32 - cy).powi(2);
                data[y * W + x] += amp * (-r2 / (2.0 * sigma * sigma)).exp();
            }
        }
    }
    let mut hdr = FitsHeader::default();
    hdr.set_str("BAYERPAT", "RGGB");
    hdr.set_f64("EXPTIME", 30.0);
    hdr.set_f64("GAIN", 80.0);
    hdr.set_f64("CCD-TEMP", temp);
    hdr.set_str("OBJECT", "SYNTHETIC");
    write_mono_f32_fits(path, W, H, &data, Some(&hdr), None, &[]).unwrap();
}

fn write_lights(subs: &Path, temps: [f64; N_SUBS]) {
    fs::create_dir_all(subs).unwrap();
    let mut rng = Lcg(42);
    let stars: Vec<(f32, f32, f32)> = (0..60)
        .map(|_| {
            (
                20.0 + rng.next() * (W as f32 - 40.0),
                20.0 + rng.next() * (H as f32 - 40.0),
                0.15 + rng.next() * 0.6,
            )
        })
        .collect();
    for (i, temp) in temps.into_iter().enumerate() {
        let (dx, dy) = ((i as f32) * 1.3 - 4.0, (i as f32) * -0.9 + 3.0);
        write_sub(
            &subs.join(format!("Light_{i:03}.fit")),
            &stars,
            dx,
            dy,
            1000 + i as u64,
            temp,
        );
    }
}

fn write_calibration(path: &Path, level: f32, temp: f64) {
    let mut hdr = FitsHeader::default();
    hdr.set_str("BAYERPAT", "RGGB");
    hdr.set_f64("EXPTIME", 30.0);
    hdr.set_f64("GAIN", 80.0);
    hdr.set_f64("CCD-TEMP", temp);
    write_mono_f32_fits(path, W, H, &vec![level; W * H], Some(&hdr), None, &[]).unwrap();
}

fn darkroom(args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_darkroom"))
        .args(args)
        .output()
        .expect("failed to start darkroom");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

fn run_stack(work: &Path, options: &[&str]) -> String {
    let mut args = vec![
        "run",
        "--work",
        work.to_str().unwrap(),
        "--to",
        "stack",
        "--cpu",
    ];
    args.extend_from_slice(options);
    let (ok, log) = darkroom(&args);
    assert!(ok, "run --to stack failed:\n{log}");
    log
}

#[test]
fn stacked_wcs_and_exposures_follow_the_registration_grid_and_kept_subs() {
    use darkroom::color::TanWcs;
    let root = tmp_dir("stack_wcs");
    let subs = root.join("subs");
    let work = root.join("work");
    write_lights(&subs, [5.; N_SUBS]);
    for i in 0..N_SUBS {
        let path = subs.join(format!("Light_{i:03}.fit"));
        let mut sub = read_fits(&path).unwrap();
        if i == 0 {
            sub.data.fill(0.05); // Fails registration. Its 90 seconds must not count.
        }
        let hdr = &mut sub.header;
        hdr.set_str("DATE-OBS", format!("2026-12-01T21:00:{i:02}.125"));
        hdr.set_f64("EXPTIME", if i == 0 { 90. } else if i < 4 { 10. } else { 30. });
        hdr.set_str("CTYPE1", "RA---TAN");
        hdr.set_str("CTYPE2", "DEC--TAN");
        hdr.set_f64("CRVAL1", 80. + i as f64);
        hdr.set_f64("CRVAL2", 12.);
        hdr.set_f64("CRPIX1", 160.25);
        hdr.set_f64("CRPIX2", 120.75);
        hdr.set_f64("CD1_1", -0.001);
        hdr.set_f64("CD1_2", 0.0002);
        hdr.set_f64("CD2_1", 0.0002);
        hdr.set_f64("CD2_2", 0.001);
        write_mono_f32_fits(&path, W, H, &sub.data, Some(hdr), None, &[]).unwrap();
    }
    let solution = |h: &FitsHeader| {
        let get = |k| h.get_f64(k).unwrap();
        TanWcs {
            crval1: get("CRVAL1"), crval2: get("CRVAL2"),
            crpix1: get("CRPIX1"), crpix2: get("CRPIX2"),
            cd: [[get("CD1_1"), get("CD1_2")], [get("CD2_1"), get("CD2_2")]],
        }
    };
    for (scale, flags) in [(1., &[][..]), (1., &["--report", "--framing", "max"][..]),
        (2., &["--drizzle", "2"][..])] {
        let mut args = vec!["stack", "--cpu", "--work", work.to_str().unwrap(),
            "--subs", subs.to_str().unwrap(), "--no-dark", "--keep-round", "100", "--keep-fwhm", "100"];
        args.extend_from_slice(flags);
        let (ok, log) = darkroom(&args);
        assert!(ok, "{log}");
        let log = fs::read_to_string(work.join("logs/stack.log")).unwrap();
        let reference = log.split_once("(ref #").unwrap().1.split(',').next().unwrap();
        assert_ne!(reference, "0");
        let path = subs.join(format!("Light_{reference:0>3}.fit"));
        let input = solution(&read_fits(&path).unwrap().header);
        let offsets = log.split_once("(offset ").unwrap().1.split(')').next().unwrap();
        let (ox, oy) = offsets.split_once(", ").unwrap();
        let (ox, oy) = (ox.parse::<f64>().unwrap(), oy.parse::<f64>().unwrap());
        assert!(ox != 0. || oy != 0.);
        let hdr = read_fits(&work.join("stack.fit")).unwrap().header;
        assert_eq!(hdr.get_f64("STACKCNT"), Some(7.), "{log}");
        assert_eq!(hdr.get_f64("LIVETIME"), Some(150.));
        assert_eq!(hdr.get_str("DATE-OBS"), Some("2026-12-01T21:00:01.125"));
        assert_eq!(hdr.get_f64("EXPTIME"), None);
        let output = solution(&hdr);
        assert_eq!(output.cd[0][0], -0.001 / scale);
        for (x, y) in [(14., 17.), (210., 183.)] {
            let (ra, dec) = input.pixel_to_sky(x, y);
            let (u, v) = output.sky_to_pixel(ra, dec).unwrap();
            assert!((u - ((x - ox + 0.5) * scale - 0.5)).abs() < 1e-6);
            assert!((v - ((y - oy + 0.5) * scale - 0.5)).abs() < 1e-6);
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn init_and_stack_synthetic_subs_then_skip() {
    let root = tmp_dir("stack");
    let subs = root.join("subs");
    let work = root.join("work");
    write_lights(&subs, [20.0; N_SUBS]);

    let (w, s) = (work.to_str().unwrap(), subs.to_str().unwrap());
    let (ok, log) = darkroom(&["init", "--work", w, "--subs", s, "--no-dark"]);
    assert!(ok, "init failed:\n{log}");
    assert!(
        work.join("darkroom.toml").is_file(),
        "init wrote no darkroom.toml:\n{log}"
    );

    let log = run_stack(&work, &[]);
    let stacked = log
        .lines()
        .find_map(|l| {
            let i = l.find(" frames stacked of ")?;
            l[..i].rsplit(' ').next()?.parse::<usize>().ok()
        })
        .unwrap_or_else(|| panic!("no 'frames stacked' line:\n{log}"));
    assert!(
        stacked >= N_SUBS - 2,
        "only {stacked} of {N_SUBS} subs stacked:\n{log}"
    );

    let img = read_fits(&work.join("stack.fit")).unwrap();
    let (sw, sh) = (img.header.width, img.header.height);
    assert_eq!(img.header.channels, 3, "stack.fit is not RGB");
    // The common area of the shifted frames is a little smaller than one sub.
    assert!(
        sw > W - 30 && sw <= W && sh > H - 30 && sh <= H,
        "stack is {sw}x{sh}"
    );
    let finite = img.data.iter().filter(|v| v.is_finite()).count();
    assert_eq!(finite, img.data.len(), "stack.fit has non-finite pixels");
    let mean = img.data.iter().map(|&v| v as f64).sum::<f64>() / img.data.len() as f64;
    assert!(
        mean > 0.01 && mean < 0.5,
        "stack mean {mean} is not a sky level"
    );

    // Nothing changed, so a second run must skip the stack.
    let log = run_stack(&work, &[]);
    assert!(
        log.contains("stack: up to date, skipped"),
        "second run did not skip:\n{log}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn raw_dark_replacement_and_force_rebuild_master() {
    let root = tmp_dir("raw_dark");
    let subs = root.join("subs");
    let work = root.join("work");
    let raws = root.join("darks");
    let raw = raws.join("dark.fit");
    let master = work.join("masters/master_dark.fit");
    write_lights(&subs, [20.0; N_SUBS]);
    fs::create_dir_all(&raws).unwrap();
    write_calibration(&raw, 0.01, 20.0);
    let options = [
        "--subs",
        subs.to_str().unwrap(),
        "--dark",
        raws.to_str().unwrap(),
    ];
    run_stack(&work, &options);
    assert_eq!(read_fits(&master).unwrap().data[0], 0.01);

    let old = fs::metadata(&raw).unwrap();
    write_calibration(&raw, 0.02, 20.0);
    assert_eq!(fs::metadata(&raw).unwrap().len(), old.len());
    #[cfg(unix)]
    File::options()
        .write(true)
        .open(&raw)
        .unwrap()
        .set_times(FileTimes::new().set_modified(old.modified().unwrap()))
        .unwrap();
    let log = run_stack(&work, &options);
    assert!(
        log.contains("dark: stacking"),
        "replacement did not rebuild master:\n{log}"
    );
    assert!(
        log.contains("== stack done"),
        "replacement did not rerun stack:\n{log}"
    );
    assert_eq!(read_fits(&master).unwrap().data[0], 0.02);

    let log = run_stack(&work, &options);
    assert!(
        log.contains("dark: ") && !log.contains("dark: stacking"),
        "master rebuilt on unchanged run:\n{log}"
    );
    assert!(
        log.contains("stack: up to date, skipped"),
        "unchanged run did not skip:\n{log}"
    );

    // Rewriting identical raw pixels changes file metadata only.
    write_calibration(&raw, 0.02, 20.0);
    assert!(run_stack(&work, &options).contains("stack: up to date, skipped"));
    let forced_options = [&options[..], &["--force"]].concat();
    let log = run_stack(&work, &forced_options);
    assert!(
        log.contains("dark: stacking"),
        "forced run did not rebuild unchanged master:\n{log}"
    );
    assert_eq!(read_fits(&master).unwrap().data[0], 0.02);

    fs::rename(&raws, root.join("disconnected")).unwrap();
    let log = run_stack(&work, &options);
    assert!(
        log.contains("built from it earlier"),
        "unavailable raw folder did not reuse its master:\n{log}"
    );
    assert!(
        log.contains("stack: up to date, skipped"),
        "unchanged offline run did not skip:\n{log}"
    );
    fs::rename(root.join("disconnected"), &raws).unwrap();
    write_calibration(&master, 0.03, 20.0);
    let (ok, log) = darkroom(&["run", "--work", work.to_str().unwrap(), "--to", "stack", "--cpu",
        "--subs", subs.to_str().unwrap(), "--dark", raws.to_str().unwrap()]);
    assert!(!ok && log.contains("changed outside"), "{log}");
    assert_eq!(read_fits(&master).unwrap().data[0], 0.03);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn raw_flat_tracks_master_bias() {
    let root = tmp_dir("flat_bias");
    let subs = root.join("subs");
    let work = root.join("work");
    let bias = root.join("bias.fit");
    let flats = root.join("flats");
    let master = work.join("masters/master_flat.fit");
    write_lights(&subs, [20.0; N_SUBS]);
    fs::create_dir_all(&flats).unwrap();
    write_calibration(&flats.join("flat.fit"), 0.25, 20.0);
    write_calibration(&bias, 0.015625, 20.0);
    let base = [
        "--subs",
        subs.to_str().unwrap(),
        "--no-dark",
        "--flats",
        flats.to_str().unwrap(),
    ];
    let options = [&base[..], &["--bias", bias.to_str().unwrap()]].concat();
    run_stack(&work, &options);
    assert_eq!(read_fits(&master).unwrap().data[0], 0.234375);

    write_calibration(&bias, 0.03125, 20.0);
    let log = run_stack(&work, &options);
    assert!(
        log.contains("flats: stacking"),
        "changed bias did not rebuild master flat:\n{log}"
    );
    assert!(
        log.contains("== stack done"),
        "changed bias did not rerun stack:\n{log}"
    );
    assert_eq!(read_fits(&master).unwrap().data[0], 0.21875);

    let biases = root.join("biases");
    fs::create_dir_all(&biases).unwrap();
    write_calibration(&biases.join("bias.fit"), 0.046875, 20.0);
    let options = [&base[..], &["--bias", biases.to_str().unwrap()]].concat();
    let log = run_stack(&work, &options);
    assert!(
        log.contains("bias: stacking") && log.contains("flats: stacking"),
        "generated bias did not rebuild flat:\n{log}"
    );
    assert_eq!(read_fits(&master).unwrap().data[0], 0.203125);

    let log = run_stack(&work, &options);
    assert!(
        !log.contains(": stacking"),
        "masters rebuilt on unchanged run:\n{log}"
    );
    assert!(
        log.contains("stack: up to date, skipped"),
        "unchanged run did not skip:\n{log}"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn secondary_temperature_master_is_a_stack_dependency() {
    let root = tmp_dir("secondary_dark");
    let subs = root.join("subs");
    let work = root.join("work");
    let library = root.join("library");
    let cold = library.join("MasterDark_cool.fit");
    let warm = library.join("MasterDark_warm.fit");
    write_lights(&subs, [10.0, 10.0, 10.0, 20.0, 20.0, 20.0, 20.0, 20.0]);
    fs::create_dir_all(&library).unwrap();
    write_calibration(&cold, 0.01, 10.0);
    write_calibration(&warm, 0.01, 20.0);

    let options = [
        "--subs",
        subs.to_str().unwrap(),
        "--dark-library",
        library.to_str().unwrap(),
    ];
    let log = run_stack(&work, &options);
    assert!(
        log.contains("per-sub dark matching across 2 master darks"),
        "two masters were not active:\n{log}"
    );
    assert!(
        log.contains(&format!("dark: {}", warm.display())),
        "warm master was not the session default:\n{log}"
    );
    let stack = work.join("stack.fit");
    let before = fs::read(&stack).unwrap();
    write_calibration(&cold, 0.02, 10.0);
    let older =
        fs::metadata(&stack).unwrap().modified().unwrap() - std::time::Duration::from_secs(2);
    File::options()
        .write(true)
        .open(&cold)
        .unwrap()
        .set_times(FileTimes::new().set_modified(older))
        .unwrap();
    let log = run_stack(&work, &options);
    assert!(
        log.contains("== stack done"),
        "changed secondary dark did not rerun stack:\n{log}"
    );
    assert_ne!(fs::read(&stack).unwrap(), before);
    let log = run_stack(&work, &options);
    assert!(
        log.contains("stack: up to date, skipped"),
        "unchanged masters did not skip:\n{log}"
    );
    // When the lights are offline we must still check the secondary dark.
    fs::rename(&subs, root.join("offline_lights")).unwrap();
    assert!(run_stack(&work, &options).contains("verified saved stack"));
    let saved = fs::read(&stack).unwrap();
    write_calibration(&cold, 0.03, 10.0);
    let base = ["run", "--work", work.to_str().unwrap(), "--to", "stack", "--cpu"];
    let (ok, log) = darkroom(&[&base[..], &options[..]].concat());
    assert!(!ok && log.contains("dark_library"), "{log}");
    assert_eq!(fs::read(&stack).unwrap(), saved);
    write_calibration(&cold, 0.02, 10.0);
    fs::rename(root.join("offline_lights"), &subs).unwrap();
    fs::rename(&library, root.join("disconnected")).unwrap();
    assert!(run_stack(&work, &options).contains("verified saved stack"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn output_aliases_cannot_replace_inputs_or_default_results() {
    let root = tmp_dir("outputs");
    let work = root.join("work");
    let subs = work.join("subs");
    write_lights(&subs, [20.0; N_SUBS]);
    let raw = subs.join("Light_000.fit");
    let master = work.join("user.fit");
    write_calibration(&master, 0.01, 20.0);
    let saved = fs::read(&raw).unwrap();
    let saved_master = fs::read(&master).unwrap();
    let (w, s) = (work.to_str().unwrap(), subs.to_str().unwrap());
    for out in ["subs/Light_000", "user", "./stack", "STACK", "spcc", "../other"] {
        let (ok, log) = darkroom(&["stack", "--work", w, "--subs", s, "--dark",
            master.to_str().unwrap(), "--cpu", "--out", out]);
        assert!(!ok && (log.contains("--out") || log.contains("overwrite")), "{out}: {log}");
    }
    assert_eq!(fs::read(&raw).unwrap(), saved);
    assert_eq!(fs::read(&master).unwrap(), saved_master);
    let (ok, log) = darkroom(&["stack", "--work", s, "--subs", s, "--no-dark"]);
    assert!(!ok && log.contains("outside"), "{log}");
    let (ok, log) = darkroom(&["finish", "--work", w, "--out", "stretched"]);
    assert!(!ok && log.contains("--out"), "{log}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn offline_stack_requires_same_request_and_verified_output() {
    let root = tmp_dir("offline");
    let work = root.join("work");
    let subs = root.join("subs");
    write_lights(&subs, [20.0; N_SUBS]);
    let (w, s) = (work.to_str().unwrap(), subs.to_str().unwrap());
    let args = ["--subs", s, "--no-dark"];
    run_stack(&work, &args);
    fs::rename(&subs, root.join("offline")).unwrap();
    assert!(run_stack(&work, &args).contains("verified saved stack"));
    let base = ["run", "--to", "stack", "--cpu", "--work", w, "--subs", s, "--no-dark"];
    let saved = fs::read(work.join("stack.fit")).unwrap();
    for extra in [&["--drizzle", "2"][..], &["--force"][..]] {
        // Restore the record after a forced attempt invalidates it.
        let path = work.join("logs/stack.params.json");
        let rec = fs::read(&path).unwrap();
        let (ok, log) = darkroom(&[base.as_slice(), extra].concat());
        assert!(!ok && log.contains("cannot scan") && log.contains("subs"), "{log}");
        assert!(fs::read(work.join("stack.fit")).unwrap() == saved);
        fs::write(path, rec).unwrap();
    }
    fs::write(work.join("stack.fit"), b"truncated").unwrap();
    assert!(!darkroom(&base).0);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn mixed_bayer_and_nonfinite_light_are_errors() {
    let root = tmp_dir("bad_pixels");
    let work = root.join("work");
    let subs = root.join("subs");
    write_lights(&subs, [20.0; N_SUBS]);
    let f = subs.join("Light_007.fit");
    let img = read_fits(&f).unwrap();
    let mut header = img.header;
    header.set_str("BAYERPAT", "BGGR");
    write_mono_f32_fits(&f, W, H, &img.data, Some(&header), None, &[]).unwrap();
    let args = ["stack", "--work", work.to_str().unwrap(), "--subs", subs.to_str().unwrap(),
        "--cpu", "--no-dark"];
    let (ok, log) = darkroom(&args);
    assert!(!ok && log.contains("BAYERPAT"), "{log}");
    header.set_str("BAYERPAT", "RGGB");
    write_mono_f32_fits(&f, W, H, &img.data, Some(&header), None, &[]).unwrap();
    let mut bytes = fs::read(&f).unwrap();
    let i = header.data_offset as usize + (W * 60 + 60) * 4;
    bytes[i..i + 4].copy_from_slice(&f32::NAN.to_be_bytes());
    fs::write(&f, bytes).unwrap();
    let (ok, log) = darkroom(&args);
    assert!(!ok && log.contains("non-finite") && log.contains("Light_007"), "{log}");
    assert!(!work.join("stack.fit").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
#[cfg(unix)]
fn light_replacement_with_restored_mtime_invalidates_stack() {
    let root = tmp_dir("light_mtime");
    let work = root.join("work");
    let subs = root.join("subs");
    write_lights(&subs, [20.0; N_SUBS]);
    let args = ["--subs", subs.to_str().unwrap(), "--no-dark"];
    run_stack(&work, &args);
    let raw = subs.join("Light_007.fit");
    let modified = fs::metadata(&raw).unwrap().modified().unwrap();
    fs::copy(subs.join("Light_006.fit"), &raw).unwrap();
    File::options().write(true).open(&raw).unwrap()
        .set_times(FileTimes::new().set_modified(modified)).unwrap();
    assert!(run_stack(&work, &args).contains("== stack done"));
    assert!(run_stack(&work, &args).contains("up to date, skipped"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn framing_preview_is_read_only_and_report_preserves_the_stack() {
    let root = tmp_dir("stack_report");
    let subs = root.join("subs");
    let darks = root.join("darks");
    let work = root.join("work");
    write_lights(&subs, [5.; N_SUBS]);
    fs::create_dir_all(&darks).unwrap();
    for i in 0..3 {
        write_calibration(&darks.join(format!("dark_{i}.fit")), 0.01, 5.);
    }
    let invoke = |flags: &[&str]| {
        let mut args = vec!["stack", "--cpu", "--work", work.to_str().unwrap(),
            "--subs", subs.to_str().unwrap(), "--dark", darks.to_str().unwrap(),
            "--keep-round", "75", "--keep-fwhm", "75"];
        args.extend_from_slice(flags);
        darkroom(&args)
    };
    let (ok, preview) = invoke(&["--report-only", "--report-frames"]);
    assert!(ok, "{preview}");
    assert!(!work.exists(), "preview created a work directory");
    assert!(preview.contains("Full coverage") && preview.contains("preview, no frame cache"), "{preview}");
    assert_eq!(preview.lines().filter(|l| l.starts_with('#')).count(), N_SUBS);
    assert!(preview.lines().any(|l| l.starts_with('#') && l.contains("roundness")));
    for flags in [&["--report-only", "--out", "trial"][..], &["--report-only", "--drizzle", "2"],
                  &["--report", "--mosaic"], &["--report-only", "--maps"], &["--report-frames"], &["--report", "--report-only"]] {
        assert!(!invoke(flags).0, "{flags:?}");
        assert!(!work.exists());
    }
    let (ok, normal) = invoke(&[]);
    assert!(ok && !normal.contains("Framing preview"), "{normal}");
    let files = ["stack.fit", "logs/stack.params.json", "logs/stack.log",
        "masters/master_dark.fit", "logs/master_dark.params.json"];
    let snapshot = || files.map(|p| fs::read(work.join(p)).unwrap());
    let baseline = snapshot();
    assert!(!work.join("stack.maps").exists());
    let (ok, report) = invoke(&["--report", "--maps"]);
    assert!(ok && report.contains("Framing preview"), "{report}");
    let after = snapshot();
    let digest = darkroom::models::sha256_file(&work.join("stack.fit")).unwrap();
    assert_eq!(fs::read_to_string(work.join("stack.maps/stack.sha256")).unwrap().trim(), digest);
    assert!(baseline[0] == after[0] && baseline[1] == after[1]);
    assert!(String::from_utf8_lossy(&after[2]).contains("Full coverage"));
    let summary = |text: &str| text.lines().find(|l| l.starts_with("Selection:")).unwrap().to_owned();
    assert_eq!(summary(&preview), summary(&report));
    write_calibration(&darks.join("extra.fit"), 0.015, 5.);
    let (ok, preview) = invoke(&["--report-only"]);
    assert!(ok && preview.contains("stacking 4 frames"), "{preview}");
    assert!(after == snapshot(), "preview modified the stack, log, records or master");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn coverage_matches_preview_keeps_frames_and_invalidates_only_changed_framing() {
    let root = tmp_dir("coverage");
    let subs = root.join("subs");
    let work = root.join("work");
    write_lights(&subs, [5.; N_SUBS]);
    // Nineteen aligned frames and one offset by about nine columns.
    // Frame 7 has sharper stars, so the common pointing supplies the reference.
    for i in 1..20 {
        if i != 7 {
            fs::copy(subs.join("Light_007.fit"), subs.join(format!("Light_{i:03}.fit"))).unwrap();
        }
    }
    fs::create_dir(&work).unwrap();
    let config = work.join("darkroom.toml");
    let set_framing = |framing: &str| {
        fs::write(&config, format!("[stack]\nkeep_fwhm = 100\nkeep_round = 100\nframing = \"{framing}\"\n")).unwrap();
    };
    let (w, s) = (work.to_str().unwrap(), subs.to_str().unwrap());
    let args = ["--subs", s, "--no-dark"];
    set_framing("min");
    run_stack(&work, &args);
    let min = fs::read(work.join("stack.fit")).unwrap();
    let min_width = read_fits(&work.join("stack.fit")).unwrap().header.width;
    let preview = darkroom(&["stack", "--work", w, "--subs", s, "--no-dark", "--report-only"]);
    assert!(preview.0 && preview.1.contains("19 of 20 frames"), "{}", preview.1);

    let (ok, log) = darkroom(&["stack", "--work", w, "--subs", s, "--no-dark",
        "--framing", "coverage", "--out", "wide", "--cpu", "--maps"]);
    assert!(ok && log.contains("coverage: 19/20") && log.contains("20 frames stacked of 20"), "{log}");
    let wide = read_fits(&work.join("wide.fit")).unwrap();
    assert!(wide.header.width > min_width);
    assert!(preview.1.contains(&format!("95.00% coverage): {}x{}", wide.header.width, wide.header.height)));
    assert_eq!(wide.header.get_f64("STACKCNT"), Some(20.0));
    assert!(wide.data.iter().all(|x| x.is_finite()));
    let [coverage, low, high, effective] = ["coverage", "rejected_low", "rejected_high", "effective"].map(|name| {
        let img = read_fits(&work.join(format!("wide.maps/{name}.fit"))).unwrap();
        assert_eq!(img.header.get_f64("STACKCNT"), Some(20.0));
        assert_eq!(img.data.len(), wide.data.len());
        img.data
    });
    let mut partial = 0;
    for i in 0..wide.data.len() {
        let total = coverage[i] + low[i] + high[i];
        assert!(total == 19. || total == 20.);
        partial += usize::from(total == 19.);
        assert!(effective[i] > 0. && effective[i] <= coverage[i]);
    }
    assert!(partial > 0 && partial < wide.data.len());
    assert!(!work.join("stack.maps").exists());
    assert!(fs::read(work.join("stack.fit")).unwrap() == min);
    assert!(run_stack(&work, &args).contains("up to date, skipped"));

    set_framing("coverage");
    assert!(run_stack(&work, &args).contains("coverage: 19/20"));
    assert!(fs::read(work.join("stack.fit")).unwrap() == fs::read(work.join("wide.fit")).unwrap());
    assert!(run_stack(&work, &args).contains("up to date, skipped"));
    for flags in [&["--mosaic"][..], &["--drizzle", "2"]] {
        let mut cmd = vec!["stack", "--work", w, "--subs", s, "--no-dark"];
        cmd.extend_from_slice(flags);
        let (ok, log) = darkroom(&cmd);
        assert!(!ok && log.contains("coverage framing requires"), "{log}");
    }
    set_framing("min");
    assert!(run_stack(&work, &args).contains("== stack done"));
    assert!(fs::read(work.join("stack.fit")).unwrap() == min);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn coverage_crop_uses_the_full_canvas_and_preserves_default_records() {
    let root = tmp_dir("crop_coverage");
    let subs = root.join("subs");
    let work = root.join("work");
    write_lights(&subs, [5.; N_SUBS]);
    let (w, s) = (work.to_str().unwrap(), subs.to_str().unwrap());
    let args = ["--subs", s, "--no-dark"];
    let config = work.join("darkroom.toml");
    run_stack(&work, &args);
    let original = fs::read(work.join("stack.fit")).unwrap();
    let record = work.join("logs/stack.params.json");
    let params = || serde_json::from_slice::<serde_json::Value>(&fs::read(&record).unwrap()).unwrap();
    assert!(params()["params"]["request"].get("crop_coverage").is_none());
    // Rebuild a pre-v6 stack once even when no crop was requested.
    let mut old = params();
    old["algorithm"] = 4.into();
    old["params"]["request"]["mosaic_crop"] = "rotate".into();
    fs::write(&record, serde_json::to_vec(&old).unwrap()).unwrap();
    let set = |p| fs::write(&config, format!("[stack]\ncrop_coverage = {p}\n")).unwrap();
    set(0);
    assert!(run_stack(&work, &args).contains("== stack done"));
    assert!(run_stack(&work, &args).contains("up to date, skipped"));
    set(80);
    let log = run_stack(&work, &args);
    assert!(log.contains("coverage crop:") && log.contains("framing Max"), "{log}");
    assert_eq!(params()["params"]["request"]["crop_coverage"], 80);
    assert!(!work.join("stack.maps").exists());
    let cropped = fs::read(work.join("stack.fit")).unwrap();
    assert!(cropped != original);
    assert!(run_stack(&work, &args).contains("up to date, skipped"));
    fs::write(&config, "[stack]\ncrop_coverage = 80\nframing = \"cog\"\nmosaic_crop = \"none\"\n").unwrap();
    assert!(run_stack(&work, &args).contains("up to date, skipped"));
    let (ok, log) = darkroom(&["stack", "--work", w, "--subs", s, "--no-dark", "--cpu",
        "--crop-coverage", "80", "--maps", "--out", "trial"]);
    assert!(ok, "{log}");
    assert!(fs::read(work.join("trial.fit")).unwrap() == cropped);
    let maps = work.join("trial.maps");
    let full = maps.join("full.fit");
    assert_eq!(darkroom::models::sha256_file(&full).unwrap(),
        fs::read_to_string(maps.join("stack.sha256")).unwrap().trim());
    let a = read_fits(&full).unwrap();
    let b = read_fits(&work.join("trial.fit")).unwrap();
    assert!(a.header.width * a.header.height > b.header.width * b.header.height);
    assert_eq!(a.data.len(), read_fits(&maps.join("coverage.fit")).unwrap().data.len());
    set(95);
    assert!(run_stack(&work, &args).contains("coverage crop:"));
    set(0);
    run_stack(&work, &args);
    assert!(fs::read(work.join("stack.fit")).unwrap() == original);
    for bad in ["101", "-1", "0.5"] {
        let (ok, _) = darkroom(&["stack", "--work", w, "--subs", s, "--no-dark", "--cpu",
            "--crop-coverage", bad]);
        assert!(!ok);
        assert!(fs::read(work.join("stack.fit")).unwrap() == original);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn s50_header_selects_camera_sensor_scale_and_filter() {
    let root = tmp_dir("s50");
    let subs = root.join("subs");
    fs::create_dir(&subs).unwrap();
    for (filter, expected) in [("LP", "ZWO Seestar LP"), ("IRCUT", "UV/IR Block")] {
        let mut header = FitsHeader::default();
        // The output writer deliberately drops CREATOR. Reserve an input card for it.
        header.set_str("OBJECT", "ZWO Seestar S50");
        header.set_str("BAYERPAT", "GRBG");
        header.set_str("FILTER", filter);
        header.set_f64("EXPTIME", 10.0);
        let path = subs.join("Light_0.fit");
        write_mono_f32_fits(&path, 16, 16, &[0.1; 256], Some(&header), None, &[]).unwrap();
        let mut input = fs::read(&path).unwrap();
        let card = input[..2880].chunks_exact_mut(80).find(|c| c.starts_with(b"OBJECT  ")).unwrap();
        card[..8].copy_from_slice(b"CREATOR ");
        fs::write(path, input).unwrap();
        let work = root.join(filter);
        let (ok, log) = darkroom(&["init", "--work", work.to_str().unwrap(),
            "--subs", subs.to_str().unwrap(), "--no-dark", "--look", "nebula"]);
        assert!(ok, "{log}");
        let settings = darkroom::config::resolve(&work, None, &Default::default(), true).unwrap();
        assert_eq!(settings.get_str("target", "camera"), Some("seestar-s50"));
        assert_eq!(settings.get_str("color", "sensor"), Some("ZWO Seestar S50"));
        assert_eq!(settings.get_str("color", "filter"), Some(expected));
        assert_eq!(settings.get_f64("color", "focal"), 250.0);
        assert_eq!(settings.get_f64("color", "pixel"), 2.9);
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn preflight_protects_bias_even_when_only_the_flat_needs_it() {
    let root = tmp_dir("guard_bias");
    let work = root.join("work");
    let subs = root.join("lights");
    let flats = root.join("flats");
    let bias = work.join("bias.fit");
    let dark = root.join("dark.fit");
    write_lights(&subs, [20.; N_SUBS]);
    fs::create_dir_all(&flats).unwrap();
    fs::create_dir_all(&work).unwrap();
    write_calibration(&dark, 0.01, 20.);
    write_calibration(&bias, 0.015625, 20.);
    write_calibration(&flats.join("flat.fit"), 0.25, 20.);
    let original = fs::read(&bias).unwrap();
    for (stem, flags) in [("bias", &[][..]), ("trial", &["--mosaic"][..])] {
        let supplied = if stem == "bias" { bias.clone() } else { work.join("trial_full.fit") };
        fs::write(&supplied, &original).unwrap();
        let args = ["stack", "--work", work.to_str().unwrap(), "--subs", subs.to_str().unwrap(),
                    "--dark", dark.to_str().unwrap(), "--bias", supplied.to_str().unwrap(),
                    "--flats", flats.to_str().unwrap(), "--cpu", "--out", stem];
        let (ok, log) = darkroom(&[&args[..], flags].concat());
        assert!(!ok && log.contains("overwrite"), "{log}");
        assert_eq!(fs::read(supplied).unwrap(), original);
        assert!(!work.join("logs").exists() && !work.join("masters").exists());
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn preflight_offline_flat_needs_the_same_bias() {
    let root = tmp_dir("offline_flat");
    let work = root.join("work");
    let subs = root.join("subs");
    let flats = root.join("flats");
    let bias = root.join("bias.fit");
    write_lights(&subs, [20.; N_SUBS]);
    fs::create_dir_all(&flats).unwrap();
    write_calibration(&flats.join("flat.fit"), 0.25, 20.);
    write_calibration(&bias, 0.015625, 20.);
    let args = ["--subs", subs.to_str().unwrap(), "--no-dark", "--flats",
                flats.to_str().unwrap(), "--bias", bias.to_str().unwrap()];
    run_stack(&work, &args);
    let master = work.join("masters/master_flat.fit");
    let stack = work.join("stack.fit");
    let record = work.join("logs/stack.params.json");
    let before = (fs::read(&stack).unwrap(), fs::read(&record).unwrap());
    fs::rename(&flats, root.join("unplugged")).unwrap();
    assert!(run_stack(&work, &args).contains("up to date, skipped"));
    write_calibration(&bias, 0.03125, 20.);
    let base = ["run", "--to", "stack", "--cpu", "--work", work.to_str().unwrap()];
    for options in [&args[..], &args[..5]] {
        let (ok, log) = darkroom(&[&base[..], options].concat());
        assert!(!ok && log.contains("flat") && log.contains("bias"), "{log}");
        assert_eq!(read_fits(&master).unwrap().data[0], 0.234375);
        assert_eq!(fs::read(&stack).unwrap(), before.0);
        assert_eq!(fs::read(&record).unwrap(), before.1);
    }
    fs::rename(root.join("unplugged"), &flats).unwrap();
    assert!(run_stack(&work, &args).contains("== stack done"));
    assert_eq!(read_fits(&master).unwrap().data[0], 0.21875);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn preflight_offline_stack_checks_remaining_calibration() {
    let root = tmp_dir("offline_other");
    let work = root.join("work");
    let subs = root.join("subs");
    let dark = root.join("dark.fit");
    let flat = root.join("flat.fit");
    write_lights(&subs, [20.; N_SUBS]);
    write_calibration(&dark, 0.01, 20.);
    write_calibration(&flat, 0.25, 20.);
    let args = ["--subs", subs.to_str().unwrap(), "--dark", dark.to_str().unwrap(),
                "--flats", flat.to_str().unwrap()];
    run_stack(&work, &args);
    let record = work.join("logs/stack.params.json");
    let before = fs::read(&record).unwrap();
    // A legacy combined digest alone cannot establish which master changed.
    let mut old: serde_json::Value = serde_json::from_slice(&before).unwrap();
    old["params"].as_object_mut().unwrap().remove("calibration_sources");
    fs::write(&record, old.to_string()).unwrap();
    fs::rename(&dark, root.join("offline.fit")).unwrap();
    let base = ["run", "--to", "stack", "--cpu", "--work", work.to_str().unwrap()];
    assert!(!darkroom(&[&base[..], &args[..]].concat()).0);
    fs::rename(root.join("offline.fit"), &dark).unwrap();
    assert!(run_stack(&work, &args).contains("up to date, skipped"));
    let upgrade: serde_json::Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    assert_eq!(upgrade, serde_json::from_slice::<serde_json::Value>(&before).unwrap());
    let before = fs::read(&record).unwrap();
    fs::rename(&dark, root.join("offline.fit")).unwrap();
    assert!(run_stack(&work, &args).contains("verified saved stack"));
    write_calibration(&flat, 0.375, 20.);
    let (ok, log) = darkroom(&[&base[..], &args[..]].concat());
    assert!(!ok && log.contains("flat"), "{log}");
    assert_eq!(fs::read(&record).unwrap(), before);
    fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn preflight_incomplete_scan_preserves_last_stack() {
    use std::os::unix::fs::symlink;
    let root = tmp_dir("missing_night");
    let work = root.join("work");
    let subs = root.join("subs");
    let night = subs.join("night1");
    let other = root.join("external");
    write_lights(&night, [20.; N_SUBS]);
    fs::create_dir(&other).unwrap();
    for i in 4..N_SUBS {
        let name = format!("Light_{i:03}.fit");
        fs::rename(night.join(&name), other.join(name)).unwrap();
    }
    let link = subs.join("night2");
    symlink(&other, &link).unwrap();
    let args = ["--subs", subs.to_str().unwrap(), "--no-dark"];
    run_stack(&work, &args);
    let record = work.join("logs/stack.params.json");
    let before = fs::read(&record).unwrap();
    let stack = work.join("stack.fit");
    let original = fs::read(&stack).unwrap();
    fs::rename(other, root.join("offline")).unwrap();
    let base = ["run", "--to", "stack", "--cpu", "--work", work.to_str().unwrap()];
    let (ok, log) = darkroom(&[&base[..], &args[..]].concat());
    assert!(!ok && log.contains("night2") && log.contains("8 exposures"), "{log}");
    assert_eq!(fs::read(&stack).unwrap(), original);
    assert_eq!(fs::read(&record).unwrap(), before);
    fs::remove_file(link).unwrap();
    assert!(run_stack(&work, &args).contains("stacked of 4"));
    fs::remove_dir_all(root).unwrap();
}

/// Independent CCD sequence, separate from the synthetic Seestar fixtures.
/// Use the extracted Example 2 directory from doi:10.5281/zenodo.3245296.
/// Digests are from the whole-frame builder at a297729, in filename order.
#[test]
#[ignore = "requires DARKROOM_CCD_EXAMPLE and the public raw CCD frames"]
fn independent_calibration_masters_match_whole_frame_reference() {
    let input = PathBuf::from(std::env::var_os("DARKROOM_CCD_EXAMPLE").expect("CCD directory"));
    let out = tmp_dir("independent_masters");
    let bias = out.join("bias.fit");
    for (kind, prefix, expected) in [
        ("bias", "Bias-", "dc67876ddd0c66e7e3e84ad436cc7cfcc959f7d3c937985bfc8d12efbd0d49f5"),
        ("dark", "Dark-", "25dda95d4ad8cf694fa2b6ac8c45645ace664891b90d75786b37756c8799e816"),
        ("flats", "AutoFlat-", "f27481d16a11306458fae9445a9e5518eee0575fad6fd0c0895ec42c5f20db33"),
    ] {
        let mut files: Vec<_> = fs::read_dir(&input).unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                let name = path.file_name().unwrap().to_string_lossy();
                name.starts_with(prefix) && name.ends_with(".fit")
            })
            .collect();
        files.sort();
        assert_eq!(files.len(), 10, "unexpected {kind} sequence");
        let output = out.join(format!("{kind}.fit"));
        let subtract = (kind == "flats").then_some(bias.as_path());
        darkroom::calib::stack_master_frames(kind, &files, &output, subtract).unwrap();
        assert_eq!(darkroom::models::sha256_file(&output).unwrap(), expected, "{kind}");
    }
    fs::remove_dir_all(out).unwrap();
}

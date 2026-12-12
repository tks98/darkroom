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
    let _ = fs::remove_dir_all(&root);
}

//! End-to-end check of the `darkroom` program: `init` and `run --to stack` on a few synthetic
//! subs, then a second `run` that must skip the stack. Runs on the CPU, so it needs no GPU.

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
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 40) as f32) / ((1u64 << 24) as f32)
    }
}

/// Writes one Bayer (RGGB) sub: a flat sky, noise, and Gaussian stars shifted by (dx, dy).
fn write_sub(path: &Path, stars: &[(f32, f32, f32)], dx: f32, dy: f32, seed: u64) {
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
        let (x0, x1) = ((cx - 8.0).max(0.0) as usize, ((cx + 8.0) as usize).min(W - 1));
        let (y0, y1) = ((cy - 8.0).max(0.0) as usize, ((cy + 8.0) as usize).min(H - 1));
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
    hdr.set_f64("CCD-TEMP", 20.0);
    hdr.set_str("OBJECT", "SYNTHETIC");
    write_mono_f32_fits(path, W, H, &data, Some(&hdr), None, &[]).unwrap();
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

#[test]
fn init_and_stack_synthetic_subs_then_skip() {
    let root = tmp_dir("stack");
    let subs = root.join("subs");
    let work = root.join("work");
    std::fs::create_dir_all(&subs).unwrap();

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
    for i in 0..N_SUBS {
        let (dx, dy) = ((i as f32) * 1.3 - 4.0, (i as f32) * -0.9 + 3.0);
        write_sub(&subs.join(format!("Light_{i:03}.fit")), &stars, dx, dy, 1000 + i as u64);
    }

    let (w, s) = (work.to_str().unwrap(), subs.to_str().unwrap());
    let (ok, log) = darkroom(&["init", "--work", w, "--subs", s, "--no-dark"]);
    assert!(ok, "init failed:\n{log}");
    assert!(work.join("darkroom.toml").is_file(), "init wrote no darkroom.toml:\n{log}");

    let (ok, log) = darkroom(&["run", "--work", w, "--to", "stack", "--cpu"]);
    assert!(ok, "run --to stack failed:\n{log}");
    let stacked = log
        .lines()
        .find_map(|l| {
            let i = l.find(" frames stacked of ")?;
            l[..i].rsplit(' ').next()?.parse::<usize>().ok()
        })
        .unwrap_or_else(|| panic!("no 'frames stacked' line:\n{log}"));
    assert!(stacked >= N_SUBS - 2, "only {stacked} of {N_SUBS} subs stacked:\n{log}");

    let img = read_fits(&work.join("stack.fit")).unwrap();
    let (sw, sh) = (img.header.width, img.header.height);
    assert_eq!(img.header.channels, 3, "stack.fit is not RGB");
    // The common area of the shifted frames is a little smaller than one sub.
    assert!(sw > W - 30 && sw <= W && sh > H - 30 && sh <= H, "stack is {sw}x{sh}");
    let finite = img.data.iter().filter(|v| v.is_finite()).count();
    assert_eq!(finite, img.data.len(), "stack.fit has non-finite pixels");
    let mean = img.data.iter().map(|&v| v as f64).sum::<f64>() / img.data.len() as f64;
    assert!(mean > 0.01 && mean < 0.5, "stack mean {mean} is not a sky level");

    // Nothing changed, so a second run must skip the stack.
    let (ok, log) = darkroom(&["run", "--work", w, "--to", "stack", "--cpu"]);
    assert!(ok, "second run failed:\n{log}");
    assert!(log.contains("stack: up to date, skipped"), "second run did not skip:\n{log}");

    let _ = std::fs::remove_dir_all(&root);
}

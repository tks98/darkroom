//! Morphological star reduction on a stretched RGB FITS (non-StarNet fallback).

use std::path::Path;

use crate::error::{Result, StageError};
use crate::fits::{read_fits, write_mono_f32_fits, write_rgb_f32_fits};
use crate::image_io::{
    check_finite, disk_offsets, gaussian_blur_2d, grey_dilation_offsets, grey_erosion_offsets,
    median_f32, BorderMode,
};

fn binary_opening_2x2(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut eroded = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let x1 = (x + 1).min(w - 1);
            let y1 = (y + 1).min(h - 1);
            eroded[y * w + x] = mask[y * w + x]
                && mask[y * w + x1]
                && mask[y1 * w + x]
                && mask[y1 * w + x1];
        }
    }
    let mut out = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let x0 = x.saturating_sub(1);
            let y0 = y.saturating_sub(1);
            out[y * w + x] = eroded[y * w + x]
                || eroded[y * w + x0]
                || eroded[y0 * w + x]
                || eroded[y0 * w + x0];
        }
    }
    out
}

fn binary_dilation_offsets(mask: &[bool], w: usize, h: usize, offsets: &[(isize, isize)]) -> Vec<bool> {
    let mut out = vec![false; w * h];
    let wi = w as isize;
    let hi = h as isize;
    for y in 0..h {
        let yi = y as isize;
        for x in 0..w {
            let xi = x as isize;
            let mut hit = false;
            for &(dx, dy) in offsets {
                let sx = xi + dx;
                let sy = yi + dy;
                if sx >= 0 && sx < wi && sy >= 0 && sy < hi && mask[sy as usize * w + sx as usize] {
                    hit = true;
                    break;
                }
            }
            out[y * w + x] = hit;
        }
    }
    out
}

pub fn run_star_reduce(
    src: &Path,
    dst: &Path,
    amount: f64,
    iters: usize,
    radius: isize,
    k: f64,
    mask_path: Option<&Path>,
) -> Result<()> {
    if !(0.0..=1.0).contains(&amount) {
        return Err(StageError::new(format!("amount should be in 0..1, got {amount}")));
    }
    if radius < 1 {
        return Err(StageError::new(format!("radius should be >= 1, got {radius}")));
    }
    if k <= 0.0 {
        return Err(StageError::new(format!("k should be > 0, got {k}")));
    }

    let img = read_fits(src)?;
    if img.header.channels != 3 {
        return Err(StageError::new(format!(
            "{}: expected a 3-channel RGB FITS, got {} channels",
            src.display(),
            img.header.channels
        )));
    }
    let w = img.header.width;
    let h = img.header.height;
    let npix = w * h;
    let r = &img.data[0..npix];
    let g = &img.data[npix..2 * npix];
    let b = &img.data[2 * npix..3 * npix];

    let mut lum = vec![0.0f32; npix];
    for i in 0..npix {
        lum[i] = (r[i] + g[i] + b[i]) * (1.0 / 3.0);
    }

    // White top-hat = L - opening(L) = L - dilation(erosion(L))
    let r_disk = disk_offsets(radius);
    let opened = grey_dilation_offsets(&grey_erosion_offsets(&lum, w, h, &r_disk), w, h, &r_disk);
    let th: Vec<f32> = lum.iter().zip(&opened).map(|(&l, &o)| l - o).collect();
    let mut th_copy = th.clone();
    let med = median_f32(&mut th_copy);
    let mut devs: Vec<f32> = th.iter().map(|&v| (v - med).abs()).collect();
    let sig = 1.4826 * median_f32(&mut devs);

    let mask = if sig > 0.0 {
        let thr = med + (k as f32) * sig;
        let m0: Vec<bool> = th.iter().map(|&v| v > thr).collect();
        let m1 = binary_opening_2x2(&m0, w, h);
        let m2 = binary_dilation_offsets(&m1, w, h, &disk_offsets(2));
        let mf: Vec<f32> = m2.into_iter().map(|v| if v { 1.0 } else { 0.0 }).collect();
        let blurred = gaussian_blur_2d(&mf, w, h, 1.5, BorderMode::Reflect, None);
        blurred
            .into_iter()
            .map(|v| (v * 1.5).clamp(0.0, 1.0) * amount as f32)
            .collect()
    } else {
        vec![0.0f32; npix]
    };

    let d1 = disk_offsets(1);
    let erode_plane = |p: &[f32]| -> Vec<f32> {
        let mut cur = p.to_vec();
        for _ in 0..iters {
            cur = grey_erosion_offsets(&cur, w, h, &d1);
        }
        cur
    };

    let (or, og, ob) = if iters == 0 || amount == 0.0 {
        (r.to_vec(), g.to_vec(), b.to_vec())
    } else {
        let er = erode_plane(r);
        let eg = erode_plane(g);
        let eb = erode_plane(b);
        let blend = |orig: &[f32], ero: &[f32]| -> Vec<f32> {
            orig.iter()
                .zip(ero.iter())
                .zip(mask.iter())
                .map(|((&o, &e), &m)| o * (1.0 - m) + e * m)
                .collect()
        };
        (blend(r, &er), blend(g, &eg), blend(b, &eb))
    };

    check_finite(&or, "star-reduce")?;
    check_finite(&og, "star-reduce")?;
    check_finite(&ob, "star-reduce")?;

    let frac = mask.iter().filter(|&&v| v > 0.05).count() as f64 / npix.max(1) as f64;
    println!("noise sigma {sig:.5}, masked fraction {frac:.3}");

    let mut hdr = img.header.clone();
    hdr.add_history(format!(
        "star_reduce amount={amount} iters={iters} radius={radius} k={k}"
    ));
    write_rgb_f32_fits(dst, w, h, &or, &og, &ob, Some(&hdr), None, &[])?;
    if let Some(mp) = mask_path {
        write_mono_f32_fits(mp, w, h, &mask, None, None, &[])?;
    }
    Ok(())
}

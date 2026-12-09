//! Fast star detection and per-frame quality metrics (wFWHM, roundness, sky background, star count)
//! directly on a calibrated CFA image (using 2x2 binned luminance for speed & SNR, then full-res centroids).

use crate::calib::{cfa_channel_stats, median_f32, BayerPattern};

#[derive(Debug, Clone, Copy)]
pub struct Star {
    pub x: f64,
    pub y: f64,
    #[allow(dead_code)]
    pub flux: f64,
    pub fwhm: f64,
    pub roundness: f64,
}

#[derive(Debug, Clone)]
pub struct FrameMetrics {
    pub stars: Vec<Star>,
    pub nbstars: usize,
    pub fwhm: f64,
    pub wfwhm: f64,
    pub roundness: f64,
    pub bkg: f64,
    pub rgb_median: [f32; 3],
    pub rgb_mad: [f32; 3],
}

/// Detect stars directly on a calibrated CFA frame and compute quality metrics.
pub fn analyze_cfa(cfa: &[f32], w: usize, h: usize, bayer: BayerPattern, max_stars: usize) -> FrameMetrics {
    let (rgb_median, rgb_mad) = cfa_channel_stats(cfa, w, h, bayer);
    let bkg = ((rgb_median[0] + rgb_median[1] + rgb_median[2]) / 3.0) as f64;

    // Build a fast half-resolution (2x2 superpixel) luminance map: removes Bayer checkerboard completely!
    let hw = w / 2;
    let hh = h / 2;
    let mut lum = vec![0.0f32; hw * hh];
    for by in 0..hh {
        let y = by * 2;
        let row0 = &cfa[y * w..(y + 1) * w];
        let row1 = &cfa[(y + 1) * w..(y + 2) * w];
        let out = &mut lum[by * hw..(by + 1) * hw];
        for bx in 0..hw {
            let x = bx * 2;
            out[bx] = 0.25 * (row0[x] + row0[x + 1] + row1[x] + row1[x + 1]);
        }
    }

    // Background & noise on half-res luminance
    let mut sample = Vec::with_capacity((hw * hh) / 16);
    for by in (0..hh).step_by(4) {
        for bx in (0..hw).step_by(4) {
            let v = lum[by * hw + bx];
            if v.is_finite() {
                sample.push(v);
            }
        }
    }
    let lmed = median_f32(&mut sample);
    let mut devs: Vec<f32> = sample.iter().map(|&v| (v - lmed).abs()).collect();
    let lsig = (1.4826 * median_f32(&mut devs)).max(1e-6);

    let thr = lmed + 8.0 * lsig;
    let margin = 4usize;
    let mut candidates: Vec<(f32, usize, usize)> = Vec::new();
    if hw > 2 * margin && hh > 2 * margin {
        for by in margin..(hh - margin) {
            for bx in margin..(hw - margin) {
                let v = lum[by * hw + bx];
                if v <= thr || v >= 0.98 {
                    continue;
                }
                // 5x5 local maximum on 2x2-binned luminance (= 10x10 full-res isolation)
                let mut is_max = true;
                'check: for dy in -2isize..=2 {
                    let row = ((by as isize + dy) as usize) * hw;
                    for dx in -2isize..=2 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        if lum[row + (bx as isize + dx) as usize] > v {
                            is_max = false;
                            break 'check;
                        }
                    }
                }
                if is_max {
                    candidates.push((v, bx, by));
                }
            }
        }
    }
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    candidates.truncate(max_stars * 2);

    // Refine centroid, FWHM, and roundness in 9x9 half-res window (18x18 full-res pixels)
    let r = 4isize;
    let mut stars = Vec::with_capacity(candidates.len().min(max_stars));
    for &(_peak, bx, by) in &candidates {
        // Local sky from ring perimeter
        let mut ring = Vec::with_capacity(32);
        for d in -r..=r {
            ring.push(lum[((by as isize - r) as usize) * hw + (bx as isize + d) as usize]);
            ring.push(lum[((by as isize + r) as usize) * hw + (bx as isize + d) as usize]);
            ring.push(lum[((by as isize + d) as usize) * hw + (bx as isize - r) as usize]);
            ring.push(lum[((by as isize + d) as usize) * hw + (bx as isize + r) as usize]);
        }
        let local_bg = median_f32(&mut ring) as f64;

        let mut sum_w = 0.0;
        let mut sum_x = 0.0;
        let mut sum_y = 0.0;
        for dy in -3isize..=3 {
            let y = (by as isize + dy) as usize;
            for dx in -3isize..=3 {
                let x = (bx as isize + dx) as usize;
                let w_val = (lum[y * hw + x] as f64 - local_bg).max(0.0);
                sum_w += w_val;
                sum_x += w_val * (x as f64);
                sum_y += w_val * (y as f64);
            }
        }
        if sum_w <= 1e-6 {
            continue;
        }
        let cx = sum_x / sum_w;
        let cy = sum_y / sum_w;

        let mut mxx = 0.0;
        let mut myy = 0.0;
        let mut mxy = 0.0;
        for dy in -3isize..=3 {
            let y = (by as isize + dy) as usize;
            for dx in -3isize..=3 {
                let x = (bx as isize + dx) as usize;
                let w_val = (lum[y * hw + x] as f64 - local_bg).max(0.0);
                let rx = (x as f64) - cx;
                let ry = (y as f64) - cy;
                mxx += w_val * rx * rx;
                myy += w_val * ry * ry;
                mxy += w_val * rx * ry;
            }
        }
        mxx /= sum_w;
        myy /= sum_w;
        mxy /= sum_w;

        let tr = mxx + myy;
        let disc = ((mxx - myy) * (mxx - myy) + 4.0 * mxy * mxy).sqrt();
        let lam1 = (0.5 * (tr + disc)).max(1e-6);
        let lam2 = (0.5 * (tr - disc)).max(1e-6);
        let sigma_a = lam1.sqrt() * 2.0; // convert half-res pixels to full-res pixels
        let sigma_b = lam2.sqrt() * 2.0;
        let fwhm = 2.35482 * (sigma_a * sigma_b).sqrt();
        let roundness = (sigma_b / sigma_a).clamp(0.0, 1.0);
        if !(1.0..=25.0).contains(&fwhm) || roundness < 0.25 {
            continue;
        }
        // Convert superpixel centre (bx, by) -> full-res centre (2*bx + 0.5, 2*by + 0.5)
        stars.push(Star {
            x: cx * 2.0 + 0.5,
            y: cy * 2.0 + 0.5,
            flux: sum_w,
            fwhm,
            roundness,
        });
        if stars.len() >= max_stars {
            break;
        }
    }

    let nbstars = stars.len();
    let mut fwhms: Vec<f32> = stars.iter().map(|s| s.fwhm as f32).collect();
    let mut rounds: Vec<f32> = stars.iter().map(|s| s.roundness as f32).collect();
    let fwhm = if fwhms.is_empty() { 99.0 } else { median_f32(&mut fwhms) as f64 };
    let roundness = if rounds.is_empty() { 0.0 } else { median_f32(&mut rounds) as f64 };

    FrameMetrics {
        stars,
        nbstars,
        fwhm,
        wfwhm: fwhm, // updated once all frames are surveyed (weighted by star count ratio like Siril)
        roundness,
        bkg,
        rgb_median,
        rgb_mad,
    }
}

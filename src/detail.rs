//! Reversible, display-space local contrast for extended subjects.
//! All spatial measurements precede cropping and use the same unedited masks.
use crate::{
    finish::box_mean,
    image_io::{maximum_filter_box, RgbImage},
    selective::{luma, smooth},
};
use rayon::prelude::*;

// Renormalize each window after excluding point sources. Substituting black
// for excluded stars without correcting the denominator creates bright rings.
fn mean(signal: &[f32], weights: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut sum = box_mean(signal, w, h, r);
    let support = box_mean(weights, w, h, r);
    sum.par_iter_mut().zip(support).for_each(|(v, n)| {
        *v = if n > 0.2 { *v / n } else { f32::NAN };
    });
    sum
}

pub(crate) fn apply(image: &mut RgbImage, stars: &[f32], subject: &[f32], amount: f32) {
    let (w, h) = (image.width, image.height);
    if amount == 0. || w.min(h) < 25 {
        return;
    }
    let mut weights = maximum_filter_box(stars, w, h, 3);
    weights
        .par_iter_mut()
        .for_each(|s| *s = 1. - smooth(*s * 2.));
    let signal: Vec<_> = image
        .data
        .par_chunks_exact(3)
        .zip(&weights)
        .map(|(p, &a)| luma(p) * a)
        .collect();
    let fine = mean(&signal, &weights, w, h, 1);
    let medium = mean(&signal, &weights, w, h, 4);
    let broad = (amount > 0.).then(|| mean(&signal, &weights, w, h, 12));
    drop(signal);
    image
        .data
        .par_chunks_exact_mut(3)
        .enumerate()
        .for_each(|(i, p)| {
            let y = luma(p);
            let peak = p[0].max(p[1]).max(p[2]);
            let mask =
                weights[i] * subject[i] * smooth((y - 0.025) / 0.08) * smooth((0.96 - peak) / 0.22);
            if mask <= 0. || !(fine[i] + medium[i]).is_finite() {
                return;
            }
            let correction = if let Some(broad) = &broad {
                if !broad[i].is_finite() {
                    return;
                }
                // Lift only bands that agree in sign. Suppress tiny fluctuations,
                // abrupt transitions and isolated extrema rather than boosting
                // the single-pixel residual.
                let a = fine[i] - medium[i];
                let b = medium[i] - broad[i];
                if a * b <= 0. {
                    return;
                }
                let coherent = a.abs().min(b.abs());
                let gain =
                    smooth((coherent - 0.0015) / 0.006) * smooth((0.14 - (a + b).abs()) / 0.08);
                gain * (a + 0.55 * b).clamp(-0.04, 0.04)
            } else {
                let residual = y - fine[i];
                residual
                    * smooth((0.045 - residual.abs()) / 0.035)
                    * smooth((0.07 - (fine[i] - medium[i]).abs()) / 0.05)
            };
            // Scale RGB together to keep chromaticity. Limit relative changes
            // and retain highlight headroom even on saturated, colourful cores.
            let gain = (amount * mask * correction / y)
                .clamp(-0.15, 0.15)
                .min(0.9 * (1. - peak) / peak);
            for c in p {
                *c *= 1. + gain;
            }
        });
}

#[test]
fn multiscale_contrast_preserves_stars_and_sky() {
    let n = 128;
    let mut image = RgbImage::new(n, n, vec![0.; 3 * n * n]);
    for (i, p) in image.data.chunks_exact_mut(3).enumerate() {
        let v = 0.35 + 0.06 * ((i % n) as f32 * 0.32).sin();
        p.copy_from_slice(&[v, v * 0.8, v * 0.6]);
    }
    let mut stars = vec![0.; n * n];
    let mut subject = vec![1.; n * n];
    subject[..n * 8].fill(0.);
    let center = 64 * n + 64;
    stars[center] = 1.;
    image.data[3 * center..3 * center + 3].fill(0.7);
    let before = image.clone();
    apply(&mut image, &stars, &subject, 0.65);
    assert_eq!(&image.data[..24 * n], &before.data[..24 * n]);
    assert_eq!(
        &image.data[3 * (center - 3)..3 * (center + 4)],
        &before.data[3 * (center - 3)..3 * (center + 4)]
    );
    assert!(image.data[3 * (n * 50 + 44)] > before.data[3 * (n * 50 + 44)]);
    for p in image.data.chunks_exact(3) {
        assert!(p.iter().all(|c| (0.0..=1.).contains(c)));
        assert!(p[0] == 0.7 || (p[1] / p[0] - 0.8).abs() < 1e-6);
    }
    stars.fill(1.);
    let copy = image.data.clone();
    apply(&mut image, &stars, &subject, 1.);
    assert_eq!(copy, image.data);
}

#[test]
fn smooth_fine_noise_without_boosting_flat_sky() {
    let mut image = RgbImage::new(64, 64, vec![0.3; 64 * 64 * 3]);
    image.data[6000..6003].fill(0.31);
    let mut copy = image.clone();
    let stars = vec![0.; 4096];
    let subject = vec![1.; 4096];
    apply(&mut copy, &stars, &subject, 1.);
    assert_eq!(copy.data, image.data);
    apply(&mut copy, &stars, &subject, -0.5);
    assert!((0.30..0.31).contains(&copy.data[6000]));
}

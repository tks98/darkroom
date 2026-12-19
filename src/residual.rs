//! Conservative second pass for a broad, single-channel cast in broadband
//! galaxy fields. Estimate additive light on the linear data before SPCC.
use crate::image_io::{bilinear_resize_hwc, median_f32, percentile_f32};
use rayon::prelude::*;

pub(crate) fn correct(
    image: &mut [f32],
    background: &mut [f32],
    w: usize,
    h: usize,
) -> Option<usize> {
    if w.min(h) < 512 {
        return None;
    }
    let (nx, ny): (usize, usize) = if w > h { (18, 10) } else { (10, 18) };
    let mut tiles = Vec::with_capacity(nx * ny);
    for j in 0..ny {
        for i in 0..nx {
            let mut samples: [Vec<f32>; 3] = Default::default();
            for y in (j * h / ny..(j + 1) * h / ny).step_by(4) {
                for x in (i * w / nx..(i + 1) * w / nx).step_by(4) {
                    let k = (y * w + x) * 3;
                    for c in 0..3 {
                        samples[c].push(image[k + c])
                    }
                }
            }
            tiles.push(samples.map(|mut v| median_f32(&mut v)));
        }
    }
    let span = |mut v: Vec<f32>| percentile_f32(&mut v, 90.) - percentile_f32(&mut v, 10.);
    let widths: [f32; 3] = std::array::from_fn(|c| span(tiles.iter().map(|p| p[c]).collect()));
    // Diffuse astronomical structure shared by channels is not a colour cast.
    let c = (0..3)
        .find(|&k| widths[k] > 3. * widths[(k + 1) % 3].max(widths[(k + 2) % 3]).max(1e-6))?;
    let diff: Vec<_> = tiles
        .iter()
        .map(|p| p[c] - 0.5 * (p[(c + 1) % 3] + p[(c + 2) % 3]))
        .collect();
    let center = median_f32(&mut diff.clone());
    let range = span(diff.clone());
    let mut grid = Vec::with_capacity(diff.len());
    for j in 0..ny {
        for i in 0..nx {
            // Reject isolated peaks and cap extrapolation near the edges.
            let mut neighbors = [0.; 9];
            for k in 0..9 {
                let x = (i + k % 3).saturating_sub(1).min(nx - 1);
                let y = (j + k / 3).saturating_sub(1).min(ny - 1);
                neighbors[k] = diff[y * nx + x];
            }
            grid.push((median_f32(&mut neighbors) - center).clamp(-range, range));
        }
    }
    // Require coherent variation on both sides of the sky median.
    if range <= 0.
        || span(grid.clone()) < 0.75 * range
        || percentile_f32(&mut grid.clone(), 10.) > -0.15 * range
        || percentile_f32(&mut grid.clone(), 90.) < 0.15 * range
    {
        return None;
    }
    let correction = bilinear_resize_hwc(&grid, nx, ny, 1, w, h);
    image
        .par_chunks_exact_mut(3)
        .zip(background.par_chunks_exact_mut(3))
        .zip(correction)
        .for_each(|((p, b), delta)| {
            let before = p[c];
            p[c] = (before - 0.9 * delta).clamp(0., 1.);
            b[c] += before - p[c];
        });
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protects_common_signal_and_rejects_local_outliers() {
        let n = 540;
        let mut image = vec![0.1; n * n * 3];
        let mut bg = vec![0.; n * n * 3];
        for (i, p) in image.chunks_exact_mut(3).enumerate() {
            p.fill(0.1 + 0.01 * (i % n) as f32 / n as f32);
        }
        let original = image.clone();
        assert_eq!(correct(&mut image, &mut bg, n, n), None);
        assert_eq!(image, original);
        for (i, p) in image.chunks_exact_mut(3).enumerate() {
            p[0] += 0.06 * (i / n) as f32 / n as f32;
        }
        let star = 3 * (n * n / 2 + n / 2);
        image[star] += 0.3;
        let before = image.clone();
        assert_eq!(correct(&mut image, &mut bg, n, n), Some(0));
        assert!((image[star] - image[star - 3] - 0.3).abs() < 0.0001);
        assert!((image[n * n * 3 - 3] - image[3 * (n - 1)]).abs() < 0.02);
        for i in 0..image.len() {
            assert!((image[i] + bg[i] - before[i]).abs() < 1e-6);
            if i % 3 != 0 {
                assert_eq!(image[i], before[i]);
            }
        }
    }
}

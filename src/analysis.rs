use crate::image_io::RgbImage;
use serde::Serialize;

#[derive(Serialize)]
pub struct Analysis {
    median: f32,
    upper: f32,
    bright: f32,
    clipped: f32,
    scatter: Option<f32>,
}

// Sample at native resolution. A thumbnail suppresses precisely the colour
// fluctuations we want to measure. Keep scratch space independent of mosaic size.
pub fn measure(image: &RgbImage) -> Analysis {
    let (w, h) = (image.width, image.height);
    let step = ((w * h) as f64 / 250_000.).sqrt().ceil().max(1.) as usize;
    let pixel = |x, y| {
        let i: usize = 3 * (y * w + x);
        let p = &image.data[i..i + 3];
        (
            0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2],
            p[0] - p[1],
            p[2] - p[1],
        )
    };
    let mut levels = Vec::new();
    let mut noise = Vec::new();
    let mut bright = 0;
    let mut clipped = 0;
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            let (l, r, b) = pixel(x, y);
            levels.push(l);
            let i = 3 * (y * w + x);
            if image.data[i..i + 3].iter().any(|&v| v >= 1.) {
                clipped += 1;
            }
            if x < 4 || y < 4 || x + 4 >= w || y + 4 >= h {
                continue;
            }
            let near = [
                pixel(x - 4, y),
                pixel(x + 4, y),
                pixel(x, y - 4),
                pixel(x, y + 4),
            ];
            // Require extended highlights so isolated stars don't trigger HDR.
            if l > 0.8 && near.iter().all(|p| p.0 > 0.75) {
                bright += 1;
            }
            if (0.015..0.25).contains(&l) && near.iter().all(|p| (p.0 - l).abs() < 0.02) {
                let mean_r = near.iter().map(|p| p.1).sum::<f32>() * 0.25;
                let mean_b = near.iter().map(|p| p.2).sum::<f32>() * 0.25;
                noise.push(((r - mean_r).abs() + (b - mean_b).abs()) * 0.5);
            }
        }
    }
    let n = levels.len();
    let percentile = |v: &mut Vec<f32>, index| *v.select_nth_unstable_by(index, f32::total_cmp).1;
    let count = noise.len();
    Analysis {
        median: percentile(&mut levels, n / 2),
        upper: percentile(&mut levels, n * 99 / 100),
        bright: bright as f32 / n as f32,
        clipped: clipped as f32 / n as f32,
        scatter: (count >= 128.max(n / 100)).then(|| percentile(&mut noise, count / 2)),
    }
}

#[test]
fn separates_large_highlights_from_stars() {
    let mut image = RgbImage::new(64, 64, vec![0.1; 64 * 64 * 3]);
    image.data[3 * 2000..3 * 2001].fill(1.);
    let star = measure(&image);
    assert_eq!(star.bright, 0.);
    assert_eq!(star.clipped, 1. / 4096.);
    assert_eq!(star.scatter, Some(0.));
    image.data[..3 * 2048].fill(0.9);
    assert!(measure(&image).bright > 0.2);
    assert!(measure(&RgbImage::new(1, 1, vec![0.; 3])).scatter.is_none());
}

/// Locations are in the visible reference, after any user crop. Keep them
/// fixed when measuring or viewing another treatment.
#[derive(Serialize)]
pub struct Guide {
    #[serde(flatten)]
    pub(crate) metrics: Analysis,
    pub(crate) regions: std::collections::BTreeMap<&'static str, [usize; 4]>,
    // Absolute selective settings, offered only on untouched controls.
    pub(crate) treatments: std::collections::BTreeMap<&'static str, f64>,
}

pub fn guide(image: &RgbImage) -> Guide {
    use std::collections::BTreeMap;
    let metrics = measure(image);
    let [bright, detail, sky] = crate::inspection::Inspection::locate(image).regions;
    let (w, h, side) = (image.width, image.height, bright[2]);
    let mut regions = BTreeMap::from([
        ("Highlights", bright),
        ("Detail", detail),
        ("Sky", sky),
        ("Top left", [0, 0, side, side]),
        ("Top right", [w - side, 0, side, side]),
        ("Bottom left", [0, h - side, side, side]),
        ("Bottom right", [w - side, h - side, side, side]),
    ]);
    let mut treatments = BTreeMap::new();
    let luma = |x: usize, y: usize| {
        let p = &image.data[3 * (y * w + x)..];
        0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
    };
    // Look for a compact peak with a lit neighbour, rejecting isolated hot
    // pixels and broad cores. Count occupied samples, not individual stars.
    let mut best = 0.;
    let mut peaks = 0;
    let step = ((w * h) as f64 / 1_000_000.).sqrt().ceil().max(1.) as usize;
    for y in (5..h.saturating_sub(5)).step_by(step) {
        for x in (5..w.saturating_sub(5)).step_by(step) {
            let center = luma(x, y);
            if center < 0.55 {
                continue;
            }
            let surround = luma(x - 5, y)
                .max(luma(x + 5, y))
                .max(luma(x, y - 5))
                .max(luma(x, y + 5));
            let contrast = center - surround;
            if contrast < 0.3
                || luma(x - 1, y)
                    .max(luma(x + 1, y))
                    .max(luma(x, y - 1))
                    .max(luma(x, y + 1))
                    < surround + 0.12
            {
                continue;
            }
            peaks += 1;
            if contrast > best {
                best = contrast;
                regions.insert(
                    "Stars",
                    [
                        x.saturating_sub(side / 2).min(w - side),
                        y.saturating_sub(side / 2).min(h - side),
                        side,
                        side,
                    ],
                );
            }
        }
    }
    if metrics.upper > metrics.median + 0.05 {
        if metrics.scatter.is_some_and(|s| s < 0.015)
            && metrics.median < 0.18
            && metrics.upper < 0.7
            && metrics.clipped < 0.0005
            && metrics.bright < 0.001
        {
            treatments.insert("subjectLight", 0.18);
            if metrics.upper - metrics.median > 0.18 {
                treatments.insert("subjectDetail", 0.45);
            }
        }
        if metrics.scatter.is_some_and(|s| s >= 0.004) {
            treatments.insert("skyColor", -0.22);
        }
        if peaks >= 16.max(w * h / (step * step * 2000)) {
            treatments.insert("starsLight", -0.18);
        }
    }
    Guide {
        metrics,
        regions,
        treatments,
    }
}

#[test]
fn guidance_is_bounded_and_ignores_flat_fields_and_hot_pixels() {
    for (w, h) in [(1, 1), (8, 64), (400, 300)] {
        let mut frame = RgbImage::new(w, h, vec![0.1; w * h * 3]);
        assert!(guide(&frame).treatments.is_empty());
        frame.data[..3].fill(1.);
        let g = guide(&frame);
        assert!(!g.regions.contains_key("Stars"));
        for [x, y, a, b] in g.regions.values() {
            assert!(x + a <= w && y + b <= h);
        }
    }
    let mut frame = RgbImage::new(300, 300, vec![0.1; 300 * 300 * 3]);
    for y in (10..290).step_by(12) {
        for x in (10..290).step_by(12) {
            let i = 3 * (y * 300 + x);
            frame.data[i..i + 6].fill(0.8);
        }
    }
    let g = guide(&frame);
    assert!(g.regions.contains_key("Stars"));
    assert!(g.treatments.contains_key("starsLight"));
}

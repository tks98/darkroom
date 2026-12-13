use darkroom::image_io::RgbImage;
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

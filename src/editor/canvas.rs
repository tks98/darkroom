//! Image-space measurements shared by the native canvases.
use super::*;

/// RGB counts on a logarithmic scale. Compute from the rendered pixels before JPEG compression.
pub(super) fn histogram(frame: &RgbImage, edits: &Controls) -> Result<String> {
    const W: usize = 256;
    const H: usize = 72;
    let mut bins = [[0u32; 3]; W];
    for p in frame.data.chunks_exact(3) {
        for channel in 0..3 {
            bins[(p[channel].clamp(0., 1.) * 255.).round() as usize][channel] += 1;
        }
    }
    let top = (*bins.iter().flatten().max().unwrap() as f32)
        .ln_1p()
        .max(1.);
    let mut pixels = vec![0.035; W * H * 3];
    for (x, bin) in bins.iter().enumerate() {
        for (c, &n) in bin.iter().enumerate() {
            let height = ((n as f32).ln_1p() / top * (H - 5) as f32).ceil() as usize;
            for y in H - height..H {
                pixels[(y * W + x) * 3 + c] = 0.88;
            }
        }
    }
    for v in [
        0.49 * edits.get("levelBlack").copied().unwrap_or_default(),
        1. - 0.49 * edits.get("levelWhite").copied().unwrap_or_default(),
    ] {
        let x = (v * 255.).round() as usize;
        for y in 0..H {
            let idx = (y * W + x) * 3;
            pixels[idx..idx + 3].fill(1.);
        }
    }
    preview(&RgbImage::new(W, H, pixels), W)
}

pub(super) fn compare(
    work: &Path,
    base: &Controls,
    edits: &Controls,
    reference: Option<Controls>,
    controls: &[Slider],
    size: (usize, usize),
    sources: &mut Sources,
) -> Result<String> {
    let mut other = reference.unwrap_or_default();
    for k in CROP {
        other.insert(k.to_owned(), edits.get(k).copied().unwrap_or_default());
    }
    check(controls, &other)?;
    let original = render(work, base, &other, 0, sources)?;
    if (original.width, original.height) != size {
        return Err("These images have different framing.".into());
    }
    preview(&original, 1440)
}

pub(super) fn sky(work: &Path, edits: &Controls, download: bool) -> Result<Value> {
    let h = crate::fits::read_header(&work.join("stretched.fit"))
        .map_err(|_| "A solved RGB project is needed for sky labels.")?;
    let rect = crop(edits, h.width, h.height)?;
    let map = crate::sky::map(work, rect, download)?;
    // Do not crowd out the named deep sky objects with catalogue stars.
    let mut labels = Vec::new();
    let mut positions = Vec::<(f64, f64)>::new();
    for o in map["objects"].as_array().into_iter().flatten() {
        let (Some(x), Some(y), Some(name)) = (o["x"].as_f64(), o["y"].as_f64(), o["name"].as_str())
        else {
            continue;
        };
        let (x, y) = (x / rect[2] as f64, y / rect[3] as f64);
        if name.is_empty()
            || positions
                .iter()
                .any(|(a, b)| (a - x).abs() < 0.27 && (b - y).abs() < 0.06)
        {
            continue;
        }
        positions.push((x, y));
        labels.push(json!({"x":x,"y":y,"name":name}));
        if labels.len() == 13 {
            break;
        }
    }
    Ok(json!({"labels":labels,"constellation":map["constellation"],"matched":map["matched"]}))
}

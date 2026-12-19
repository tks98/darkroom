// Read a bounded sample of a completed engine product, never a growing file.
use darkroom::{fits, pipeline, stretch};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub fn render(work: &Path, stage: &str, before_color: bool) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let file = match stage {
        "stack" => pipeline::STACK_FILE,
        "bge" => pipeline::BGE_FILE,
        "color" => pipeline::SPCC_FILE,
        "denoise" => pipeline::DENOISED_FILE,
        "stretch" => pipeline::STRETCHED_FIT,
        _ => return Err("unknown preview stage".into()),
    };
    let path = work.join(file);
    let header = fits::read_header(&path)?;
    let (w, h) = (header.width, header.height);
    if header.channels != 3 || header.bitpix != -32 || w.min(h) == 0 || w.max(h) > 32768 {
        return Err("unsupported preview dimensions or format".into());
    }
    let mut input = std::fs::File::open(&path)?;
    if input.metadata()?.len().saturating_sub(header.data_offset) < (12 * w * h) as u64 {
        return Err("incomplete preview source".into());
    }
    let step = w.max(h).div_ceil(512);
    // SPCC marks unlabelled rows TOP-DOWN without moving pixels. Anticipate
    // that convention only for previews on a path that will actually run it.
    let top_down = header.is_top_down()
        || (before_color && matches!(stage, "stack" | "bge") && header.get_str("ROWORDER").is_none());
    let (nx, ny) = (w.div_ceil(step), h.div_ceil(step));
    let mut planes: [Vec<f32>; 3] = std::array::from_fn(|_| Vec::with_capacity(nx * ny));
    let mut raw = vec![0; w * 4];
    let mut row = vec![0.; w];
    for (c, plane) in planes.iter_mut().enumerate() {
        for j in 0..ny {
            let y = (j * step + step / 2).min(h - 1);
            let y = if top_down { y } else { h - 1 - y };
            input.seek(SeekFrom::Start(header.data_offset + (4 * w * (c * h + y)) as u64))?;
            input.read_exact(&mut raw)?;
            fits::decode_pixels(&raw, -32, header.bscale, header.bzero, &mut row, &path)?;
            for bin in row.chunks(step) {
                let v = bin.iter().sum::<f32>() / bin.len() as f32;
                plane.push(if v.is_finite() { v } else { 0. });
            }
        }
    }
    let [r, g, b] = &mut planes;
    if stage != "stretch" {
        stretch::apply_linked_autostretch(r, g, b, -2.8, 0.18);
    }
    let mut rgb = Vec::with_capacity(nx * ny * 3);
    for i in 0..nx * ny {
        rgb.extend([r[i], g[i], b[i]].map(|v| (255. * v).round() as u8));
    }
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, 88)
        .encode(&rgb, nx as u16, ny as u16, jpeg_encoder::ColorType::Rgb)?;
    Ok(jpeg)
}

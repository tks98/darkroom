//! Frozen Darkroom v3. The network predicts normalized RGB, not a GraXpert tile.
use crate::error::{Result, StageError};
use crate::image_io::{check_finite, gaussian_blur_2d, median_f32, BorderMode};
use ort::{session::Session, value::TensorRef};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use std::io::Read;

pub const SHA: &str = "7c60657766e1eff15ef8942261e55283b565cd08b1de1258c62bc0c3a7c3d5d6";
pub const NAME: &str = "darkroom-v3";
const FILE: &str = "darkroom-v3.onnx";
const SIZE: u64 = 848523;
const N: usize = 256;
const HALO: usize = 16;
pub const STEP: usize = N - 2 * HALO;

pub fn weights() -> Result<Vec<u8>> {
    let path = std::env::var_os("DARKROOM_ML_MODEL")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            let exe = std::env::current_exe().ok()?;
            let bundled = exe.parent()?.parent()?.join("Resources").join(FILE);
            bundled.is_file().then_some(bundled)
        })
        .unwrap_or_else(|| crate::paths::models_dir().join(FILE));
    let mut bytes = Vec::new();
    let mut file = std::fs::File::open(&path).map_err(|e| StageError::new(format!(
        "Cannot open Darkroom ML v3 at {} ({e}). Install the verified model or select GraXpert.",path.display())))?;
    if !file.metadata()?.is_file() {
        return Err(StageError::new("Expected a regular Darkroom ML model file"));
    }
    (&mut file).take(SIZE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != SIZE || format!("{:x}", Sha256::digest(&bytes)) != SHA {
        return Err(StageError::new(
            "Darkroom ML v3 checksum mismatch. Replace the model or select GraXpert.",
        ));
    }
    Ok(bytes)
}

fn session(data: &[u8], cpu: bool) -> ort::Result<(Session, &'static str)> {
    let builder = Session::builder()?.with_intra_threads(4)?;
    if !cpu {
        #[cfg(feature = "cuda")]
        {
            use ort::execution_providers::CUDAExecutionProvider;
            let ep = CUDAExecutionProvider::default()
                .with_tf32(false)
                .build()
                .error_on_failure();
            return Ok((
                builder
                    .with_execution_providers([ep])?
                    .commit_from_memory(data)?,
                "CUDA",
            ));
        }
        #[cfg(all(target_os = "macos", not(feature = "cuda")))]
        {
            use ort::execution_providers::coreml::{
                CoreMLComputeUnits, CoreMLExecutionProvider, CoreMLModelFormat,
            };
            let ep = CoreMLExecutionProvider::default()
                .with_model_format(CoreMLModelFormat::MLProgram)
                .with_compute_units(CoreMLComputeUnits::All)
                .with_static_input_shapes(true)
                .with_low_precision_accumulation_on_gpu(false)
                .build()
                .error_on_failure();
            return Ok((
                builder
                    .with_execution_providers([ep])?
                    .commit_from_memory(data)?,
                "CoreML",
            ));
        }
        #[cfg(all(target_os = "windows", not(feature = "cuda")))]
        {
            use ort::execution_providers::DirectMLExecutionProvider;
            let ep = DirectMLExecutionProvider::default()
                .build()
                .error_on_failure();
            return Ok((
                builder
                    .with_memory_pattern(false)?
                    .with_parallel_execution(false)?
                    .with_execution_providers([ep])?
                    .commit_from_memory(data)?,
                "DirectML",
            ));
        }
    }
    Ok((builder.commit_from_memory(data)?, "CPU"))
}

fn stats(img: &[f32], w: usize) -> Result<([f32; 3], f32)> {
    check_finite(img, "Darkroom ML input")?;
    let mut buf = Vec::with_capacity(img.len() / 3 + w * 3);
    let mut med = [0.; 3];
    for c in 0..3 {
        buf.clear();
        buf.extend(img[c..].iter().step_by(3).copied());
        med[c] = median_f32(&mut buf);
    }
    buf.clear();
    for row in img.chunks_exact(3 * w).step_by(3) {
        for i in 0..row.len() - 6 {
            buf.push((row[i + 6] - row[i + 3]) - (row[i + 3] - row[i]));
        }
    }
    let center = median_f32(&mut buf);
    for d in &mut buf {
        *d = (*d - center).abs();
    }
    let sigma = median_f32(&mut buf) * 1.4826022 / 1.3633991;
    if !sigma.is_finite() || sigma <= 0. {
        return Err(StageError::new(
            "Darkroom ML could not measure sky noise. Check the linear input or select GraXpert.",
        ));
    }
    Ok((med, sigma))
}

// Shift final windows inward, preserving true image edges without artificial padding.
fn tiles(
    w: usize,
    h: usize,
    src: &[f32],
    mut run: impl FnMut(&[f32], &mut [f32]) -> Result<()>,
) -> Result<Vec<f32>> {
    if w < N || h < N || w.checked_mul(h).and_then(|n| n.checked_mul(3)) != Some(src.len()) {
        return Err(StageError::new(
            "Darkroom ML needs an RGB image at least 256 pixels per side",
        ));
    }
    let mut out = vec![0.; src.len()];
    let mut tile = vec![0.; N * N * 3];
    let mut pred = tile.clone();
    for y in (0..h).step_by(STEP) {
        let top = y.saturating_sub(HALO).min(h - N);
        for x in (0..w).step_by(STEP) {
            let left = x.saturating_sub(HALO).min(w - N);
            for c in 0..3 {
                for j in 0..N {
                    let offset = (c * N + j) * N;
                    for i in 0..N {
                        tile[offset + i] = src[((top + j) * w + left + i) * 3 + c];
                    }
                }
            }
            run(&tile, &mut pred)?;
            for j in y..(y + STEP).min(h) {
                for i in x..(x + STEP).min(w) {
                    for c in 0..3 {
                        out[(j * w + i) * 3 + c] = pred[(c * N + j - top) * N + i - left];
                    }
                }
            }
        }
    }
    Ok(out)
}

fn guard(img: &[f32], p: &mut [f32], sigma: f32, w: usize, h: usize) {
    let blur = |v: &[f32], s| gaussian_blur_2d(v, w, h, s, BorderMode::Mirror, None);
    let mean = |px: &[f32]| (px[0] + px[1] + px[2]) / 3.;
    let lum: Vec<_> = img.chunks_exact(3).map(mean).collect();
    let mut mask = blur(&lum, 4.);
    for (m, v) in mask.iter_mut().zip(lum) {
        *m = (((v - *m) / sigma - 4.) / 10.).clamp(0., 1.);
    }
    // OpenCV 13x13 elliptical footprint, with truncation at image boundaries.
    let mut expanded = vec![0f32; w * h];
    expanded.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for j in y.saturating_sub(6)..=(y + 6).min(h - 1) {
            let r = ((36 - y.abs_diff(j).pow(2)) as f32).sqrt().round() as usize;
            for (x, v) in mask[j * w..(j + 1) * w].iter().enumerate() {
                if *v > 0. {
                    for m in &mut row[x.saturating_sub(r)..=(x + r).min(w - 1)] {
                        *m = m.max(*v);
                    }
                }
            }
        }
    });
    drop(mask);
    let cover = blur(&expanded, 2.);
    for ((d, a), b) in expanded
        .iter_mut()
        .zip(img.chunks_exact(3))
        .zip(p.chunks_exact(3))
    {
        *d = ((a[0] - b[0]) + (a[1] - b[1]) + (a[2] - b[2])) / 3.;
    }
    for ((px, m), d) in p.chunks_exact_mut(3).zip(cover).zip(blur(&expanded, 1.5)) {
        for v in px {
            *v = (*v + m * d).clamp(0., 1.);
        }
    }
}

pub fn predict(
    data: &[u8],
    img: &[f32],
    w: usize,
    h: usize,
    cpu: bool,
    log: &mut impl FnMut(&str),
) -> Result<(Vec<f32>, &'static str)> {
    if w < N || h < N {
        return Err(StageError::new(
            "Darkroom ML requires at least 256 pixels per side",
        ));
    }
    let (med, sigma) = stats(img, w)?;
    let scale = 5. * sigma;
    let mut src = img.to_vec();
    src.par_chunks_exact_mut(3).for_each(|px| {
        for c in 0..3 {
            px[c] = ((px[c] - med[c]) / scale).asinh();
        }
    });
    check_finite(&src, "Darkroom ML normalized input")?;
    let mut infer = |cpu| -> Result<_> {
        let (mut session, backend) =
            session(data, cpu).map_err(|e| StageError::new(e.to_string()))?;
        log(&format!("Darkroom ML v3 denoise backend: {backend}"));
        let total = w.div_ceil(STEP) * h.div_ceil(STEP);
        let mut count = 0;
        let result = tiles(w, h, &src, |tile, pred| {
            let tensor = TensorRef::from_array_view(([1usize, 3, N, N], tile))
                .map_err(|e| StageError::new(e.to_string()))?;
            let output = session
                .run(ort::inputs!["rgb"=>tensor])
                .map_err(|e| StageError::new(e.to_string()))?;
            let (_, v) = output[0]
                .try_extract_tensor::<f32>()
                .map_err(|e| StageError::new(e.to_string()))?;
            if v.len() != pred.len() {
                return Err(StageError::new("Unexpected Darkroom ML output length"));
            }
            check_finite(v, "Darkroom ML tile")?;
            pred.copy_from_slice(v);
            count += 1;
            if count % 8 == 0 || count == total {
                log(&format!("  {count}/{total} tiles"));
            }
            Ok(())
        })?;
        Ok((result, backend))
    };
    let (mut p, backend) = match infer(cpu) {
        Err(e) if !cpu => {
            drop(infer);
            log(&format!(
                "Darkroom ML accelerator failed ({e}), retrying on CPU"
            ));
            drop(src);
            return predict(data, img, w, h, true, log);
        }
        other => other?,
    };
    drop(src);
    p.par_chunks_exact_mut(3).for_each(|px| {
        for c in 0..3 {
            px[c] = med[c] + scale * px[c].sinh();
        }
    });
    check_finite(&p, "Darkroom ML linear prediction")?;
    for v in &mut p {
        *v = v.clamp(0., 1.);
    }
    guard(img, &mut p, sigma, w, h);
    check_finite(&p, "Darkroom ML protected prediction")?;
    Ok((p, backend))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_is_exact_across_edges_and_odd_sizes() {
        for (w, h) in [(256, 256), (257, 451), (503, 307)] {
            let img = (0..w * h * 3).map(|i| i as f32).collect::<Vec<_>>();
            let out = tiles(w, h, &img, |a, b| {
                b.copy_from_slice(a);
                Ok(())
            })
            .unwrap();
            assert_eq!(out, img);
        }
        assert!(tiles(255, 257, &[], |_, _| Ok(())).is_err());
    }

    #[test]
    fn flat_and_nonfinite_are_rejected() {
        let mut img = vec![0.2; 256 * 256 * 3];
        assert!(stats(&img, 256).is_err());
        img[3] = f32::INFINITY;
        assert!(stats(&img, 256).is_err());
    }

    #[test]
    fn guard_changes_only_luminance_before_clamping() {
        let mut img = vec![0.1; 33 * 33 * 3];
        let i = 3 * (16 * 33 + 16);
        img[i..i + 3].fill(0.6);
        let mut predicted = [0.15, 0.11, 0.04].repeat(33 * 33);
        guard(&img, &mut predicted, 0.003, 33, 33);
        assert!(predicted[i] > 0.15);
        assert!((predicted[i] - predicted[i + 1] - 0.04).abs() < 1e-6);
    }
}

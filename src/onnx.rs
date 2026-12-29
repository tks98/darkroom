//! Native ONNX Runtime (`ort`) AI stages:
//!   - `bge`: GraXpert AI background extraction (model 1.0.1)
//!   - `denoise`: GraXpert AI denoise (model 3.0.2, optional sky_strength dual output)
//!   - `deconv`: GraXpert AI object deconvolution (model 1.0.1, auto-PSF FWHM measurement)
//!
//! Uses CoreML on macOS, DirectML on Windows, optional CUDA via `--features cuda`, and CPU fallback.

use std::path::Path;
use std::time::Instant;

use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::TensorRef;
use rayon::prelude::*;

use crate::error::{Result, StageError};
use crate::fits::{read_fits, read_header, write_computed_rgb_fits, write_hwc_f32_fits, FitsHeader};
use crate::image_io::{
    bilinear_resize_hwc, check_finite, gaussian_blur_2d, gaussian_blur_hwc3, maximum_filter_box,
    median_f32, median_filter_3x3, BorderMode,
};
use crate::models::{
    fetch_bge_model, fetch_deconv_model, fetch_denoise_model, BGE_VERSION, DECONV_VERSION,
    DENOISE_VERSION,
};

const MIN_MAD: f32 = 1e-6;

// ---------------------------------------------------------------- session builder

/// Check provider registration without loading weights. Individual models can
/// still fall back when the graph is compiled, so report the stage separately.
pub fn registered_provider() -> ort::Result<&'static str> {
    #[cfg(feature = "cuda")]
    if Session::builder()?.with_execution_providers([
        ort::execution_providers::CUDAExecutionProvider::default().build().error_on_failure()
    ]).is_ok() {
        return Ok("CUDA");
    }
    #[cfg(target_os = "windows")]
    if Session::builder()?.with_execution_providers([
        ort::execution_providers::DirectMLExecutionProvider::default().build().error_on_failure()
    ]).is_ok() {
        return Ok("DirectML");
    }
    #[cfg(target_os = "macos")]
    if Session::builder()?.with_execution_providers([
        ort::execution_providers::coreml::CoreMLExecutionProvider::default().build().error_on_failure()
    ]).is_ok() {
        return Ok("CoreML");
    }
    Session::builder()?;
    Ok("CPU")
}

#[allow(unused_variables)]
fn build_session(
    model_path: &Path,
    cpu_only: bool,
    skip_coreml: bool,
    dim_override: Option<(&str, i64)>,
    cpu_batch: Option<usize>,
) -> Result<(Session, &'static str)> {
    let cpu_dim = cpu_batch.map(|n| ("batch_size", n as i64)).or(dim_override);
    let dim_override = if cpu_only { cpu_dim } else { dim_override };
    let mut builder = Session::builder()
        .map_err(|e| StageError::new(format!("ort session builder: {e}")))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| StageError::new(format!("ort opt level: {e}")))?;

    if let Some((name, val)) = dim_override {
        builder = builder
            .with_dimension_override(name, val)
            .map_err(|e| StageError::new(format!("ort dim override {name}={val}: {e}")))?;
    }

    if cpu_only {
        let sess = builder
            .commit_from_file(model_path)
            .map_err(|e| StageError::new(format!("ort load {}: {e}", model_path.display())))?;
        return Ok((sess, "CPU"));
    }

    #[cfg(feature = "cuda")]
    {
        use ort::execution_providers::CUDAExecutionProvider;
        let b2 = builder.with_execution_providers([CUDAExecutionProvider::default().build().error_on_failure()]);
        if let Ok(b) = b2 {
            if let Ok(sess) = b.commit_from_file(model_path) {
                return Ok((sess, "CUDA"));
            }
        }
        // Rebuild fresh builder for CPU fallback
        builder = Session::builder()
            .map_err(|e| StageError::new(format!("ort session builder: {e}")))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| StageError::new(format!("ort opt level: {e}")))?;
        // Windows can still try DirectML. Linux goes straight to CPU.
        let fallback_dim = if cfg!(target_os = "linux") { cpu_dim } else { dim_override };
        if let Some((name, val)) = fallback_dim {
            builder = builder
                .with_dimension_override(name, val)
                .map_err(|e| StageError::new(format!("ort dim override: {e}")))?;
        }
    }

    #[cfg(target_os = "macos")]
    if !skip_coreml {
        let ep = coreml_provider(model_path, dim_override);
        if let Ok(b) = builder.with_execution_providers([ep.error_on_failure()]) {
            if let Ok(sess) = b.commit_from_file(model_path) {
                return Ok((sess, "CoreML"));
            }
        }
        builder = Session::builder()
            .map_err(|e| StageError::new(format!("ort session builder: {e}")))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| StageError::new(format!("ort opt level: {e}")))?;
        if let Some((name, val)) = dim_override {
            builder = builder
                .with_dimension_override(name, val)
                .map_err(|e| StageError::new(format!("ort dim override: {e}")))?;
        }
    }

    #[cfg(target_os = "windows")]
    {
        use ort::execution_providers::DirectMLExecutionProvider;
        let ep = DirectMLExecutionProvider::default().build();
        if let Ok(b) = builder.with_execution_providers([ep.error_on_failure()]) {
            if let Ok(sess) = b.commit_from_file(model_path) {
                return Ok((sess, "DirectML"));
            }
        }
        builder = Session::builder()
            .map_err(|e| StageError::new(format!("ort session builder: {e}")))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| StageError::new(format!("ort opt level: {e}")))?;
        if let Some((name, val)) = cpu_dim {
            builder = builder
                .with_dimension_override(name, val)
                .map_err(|e| StageError::new(format!("ort dim override: {e}")))?;
        }
    }

    let sess = builder
        .commit_from_file(model_path)
        .map_err(|e| StageError::new(format!("ort load {}: {e}", model_path.display())))?;
    Ok((sess, "CPU"))
}

#[cfg(target_os = "macos")]
fn coreml_provider(
    model_path: &Path,
    dim_override: Option<(&str, i64)>,
) -> ort::execution_providers::ExecutionProviderDispatch {
    use ort::execution_providers::coreml::{
        CoreMLComputeUnits, CoreMLExecutionProvider, CoreMLModelFormat,
        CoreMLSpecializationStrategy,
    };
    // Use CPUAndGPU on macOS: keeps the entire FP16/FP32 U-Net on the Metal GPU
    // without ANE<->CPU graph-partition thrashing on 1920-channel layers.
    let mut ep = CoreMLExecutionProvider::default()
        .with_model_format(CoreMLModelFormat::MLProgram)
        .with_compute_units(CoreMLComputeUnits::CPUAndGPU)
        .with_static_input_shapes(true)
        .with_specialization_strategy(CoreMLSpecializationStrategy::FastPrediction)
        .with_low_precision_accumulation_on_gpu(true);
    if let Some(dir) = coreml_cache_dir(model_path, dim_override, "mlprog-gpu-fast-lp1") {
        ep = ep.with_model_cache_dir(dir.to_string_lossy());
    }
    ep.build()
}

#[cfg(all(target_os = "macos", not(feature = "cuda")))]
fn build_fast_deconv_session(model: &Path) -> ort::Result<Session> {
    // Require a complete CoreML partition for the faster graph. The caller can
    // fall back to the existing upstream-model provider selection if this fails.
    let dims = ("batch_size", 3);
    Session::builder()?
        .with_optimization_level(GraphOptimizationLevel::Level3)?
        .with_dimension_override(dims.0, dims.1)?
        .with_config_entry("session.disable_cpu_ep_fallback", "1")?
        .with_execution_providers([coreml_provider(model, Some(dims)).error_on_failure()])?
        .commit_from_file(model)
}

/// Folder for CoreML's compiled copy of `model_path`, so later runs skip the 2-3 s compile.
/// ONNX Runtime reuses a compiled model when the graph's structure matches, even if the weights
/// differ, so the folder name carries the model's path, size and modification time (and the
/// batch override): a changed model file gets a folder of its own. `None` if it cannot be made.
#[cfg(target_os = "macos")]
fn coreml_cache_dir(
    model_path: &Path,
    dim_override: Option<(&str, i64)>,
    opt_tag: &str,
) -> Option<std::path::PathBuf> {
    use sha2::{Digest, Sha256};
    let meta = std::fs::metadata(model_path).ok()?;
    let mtime = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let key = format!("{}|{}|{mtime}|{dim_override:?}|{opt_tag}", model_path.display(), meta.len());
    let name = hex::encode(&Sha256::digest(key.as_bytes())[..8]);
    let dir = crate::paths::cache_dir().join("coreml").join(name);
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

// ---------------------------------------------------------------- shared tile padding

struct PaddedTiles {
    data: Vec<f32>,
    pad_w: usize,
    ith: usize,
    itw: usize,
    off: usize,
}

struct TileAxis {
    tiles: usize,
    extended: usize,
    padded: usize,
}

fn tile_axis(size: usize, win: usize, stride: usize) -> Option<TileAxis> {
    let overlap = win.checked_sub(stride)?;
    let extension = stride.checked_sub(size.checked_rem(stride)?)?;
    let extended = size.checked_add(extension)?;
    let trailing = overlap - overlap / 2;
    if extension > size || trailing > extended {
        return None;
    }
    Some(TileAxis {
        tiles: extended / stride,
        extended,
        padded: extended.checked_add(overlap)?,
    })
}

fn pad_for_tiles(img: &[f32], w: usize, h: usize, win: usize, stride: usize) -> Result<PaddedTiles> {
    let (Some(x_axis), Some(y_axis)) = (tile_axis(w, win, stride), tile_axis(h, win, stride)) else {
        return Err(StageError::new(format!(
            "image {w}x{h} is too small for {win}-pixel tiles"
        )));
    };
    let overlap = win - stride;
    let off = overlap / 2;
    let trailing = overlap - off;
    let (w1, h1) = (x_axis.extended, y_axis.extended);
    let (pad_w, pad_h) = (x_axis.padded, y_axis.padded);
    let (dw, dh) = (w1 - w, h1 - h);
    let rgb_len = |width: usize, height: usize| {
        width.checked_mul(height).and_then(|len| len.checked_mul(3))
    };
    if rgb_len(w, h) != Some(img.len()) {
        return Err(StageError::new("tile input does not match image dimensions"));
    }
    let pad_len = rgb_len(pad_w, pad_h)
        .ok_or_else(|| StageError::new("padded image dimensions overflow"))?;

    // Step 1: extend bottom by repeating last dh rows, right by repeating last dw cols
    let mut mid = vec![0.0f32; h1 * w1 * 3];
    mid.par_chunks_mut(w1 * 3).enumerate().for_each(|(y, dst_row)| {
        let sy = if y < h { y } else { h - dh + (y - h) };
        let src_base = sy * w * 3;
        dst_row[..w * 3].copy_from_slice(&img[src_base..src_base + w * 3]);
        for x in w..w1 {
            let sx = w - dw + (x - w);
            dst_row[x * 3..x * 3 + 3].copy_from_slice(&img[src_base + sx * 3..src_base + sx * 3 + 3]);
        }
    });
    // Step 2: repeat edge rows and columns. For odd overlap, the extra pixel
    // belongs at the trailing edge so the final tile fits in the padded image.
    let mut out = vec![0.0f32; pad_len];
    out.par_chunks_mut(pad_w * 3).enumerate().for_each(|(y, dst_row)| {
        let sy = if y < off {
            y
        } else if y < off + h1 {
            y - off
        } else {
            h1 - trailing + (y - off - h1)
        };
        let src_base = sy * w1 * 3;
        for x in 0..pad_w {
            let sx = if x < off {
                x
            } else if x < off + w1 {
                x - off
            } else {
                w1 - trailing + (x - off - w1)
            };
            dst_row[x * 3..x * 3 + 3].copy_from_slice(&mid[src_base + sx * 3..src_base + sx * 3 + 3]);
        }
    });
    Ok(PaddedTiles {
        data: out,
        pad_w,
        ith: y_axis.tiles,
        itw: x_axis.tiles,
        off,
    })
}

fn channel_median_mad<F: FnMut(&str)>(
    hwc: &[f32],
    w: usize,
    h: usize,
    step: usize,
    stage: &str,
    mut log: F,
) -> ([f32; 3], [f32; 3]) {
    let mut med = [0.0f32; 3];
    let mut mad = [MIN_MAD; 3];
    for c in 0..3 {
        let mut vals = Vec::with_capacity((w / step + 1) * (h / step + 1));
        for y in (0..h).step_by(step) {
            for x in (0..w).step_by(step) {
                vals.push(hwc[(y * w + x) * 3 + c]);
            }
        }
        let m = median_f32(&mut vals);
        med[c] = m;
        let mut devs: Vec<f32> = vals.iter().map(|&v| (v - m).abs()).collect();
        let d = median_f32(&mut devs);
        if d.is_finite() && d > 0.0 {
            mad[c] = d;
        } else {
            mad[c] = MIN_MAD;
            log(&format!(
                "{stage}: WARNING: more than half of channel {c} is at one level ({m:.6}); using minimum spread"
            ));
        }
    }
    (med, mad)
}

// ---------------------------------------------------------------- BGE

const BGE_MODEL_SIZE: usize = 256;
const BGE_PAD: usize = 8;
const BGE_INNER: usize = BGE_MODEL_SIZE - 2 * BGE_PAD; // 240

fn bge_gaussian_blur(hwc: &[f32], w: usize, h: usize, sigma: f64) -> Vec<f32> {
    if sigma <= 0.0 {
        return hwc.to_vec();
    }
    let mut k = (sigma * 4.0).round() as isize;
    if k % 2 == 0 {
        k -= 1;
    }
    if k <= 1 {
        return hwc.to_vec();
    }
    gaussian_blur_hwc3(hwc, w, h, sigma, BorderMode::Mirror, Some((k / 2) as usize))
}

pub fn run_bge<F: FnMut(&str)>(
    src: &Path,
    dst: &Path,
    bg_dst: &Path,
    smoothing: f64,
    residual_chroma: bool,
    cpu: bool,
    mut log: F,
) -> Result<()> {
    let model = fetch_bge_model(&mut log)?;
    let img_fits = read_fits(src)?;
    let w = img_fits.header.width;
    let h = img_fits.header.height;
    let img = img_fits.to_hwc()?;
    drop(img_fits.data);

    // Single-pass 256x256: skip CoreML on macOS (avoids ~1.8s compile for 0.1s inference)
    let t_load = Instant::now();
    let (mut sess, backend) = build_session(&model, cpu, true, None, None)?;
    log(&format!(
        "bge backend: {backend}{}  (load {:.2}s)",
        if cpu { " (--cpu)" } else { "" },
        t_load.elapsed().as_secs_f64()
    ));

    let t0 = Instant::now();
    let shrunk = bilinear_resize_hwc(&img, w, h, 3, BGE_INNER, BGE_INNER);
    // Edge-pad by 8 px on each side -> 256x256
    let mut padded = vec![0.0f32; BGE_MODEL_SIZE * BGE_MODEL_SIZE * 3];
    for y in 0..BGE_MODEL_SIZE {
        let sy = (y as isize - BGE_PAD as isize).clamp(0, (BGE_INNER - 1) as isize) as usize;
        for x in 0..BGE_MODEL_SIZE {
            let sx = (x as isize - BGE_PAD as isize).clamp(0, (BGE_INNER - 1) as isize) as usize;
            let si = (sy * BGE_INNER + sx) * 3;
            let di = (y * BGE_MODEL_SIZE + x) * 3;
            padded[di..di + 3].copy_from_slice(&shrunk[si..si + 3]);
        }
    }

    let (med, mad) = channel_median_mad(&padded, BGE_MODEL_SIZE, BGE_MODEL_SIZE, 1, "bge", &mut log);
    let mut normed = vec![0.0f32; padded.len()];
    for i in 0..(BGE_MODEL_SIZE * BGE_MODEL_SIZE) {
        for c in 0..3 {
            normed[i * 3 + c] = ((padded[i * 3 + c] - med[c]) / mad[c] * 0.04).clamp(-1.0, 1.0);
        }
    }

    let input_tensor = TensorRef::from_array_view((
        [1usize, BGE_MODEL_SIZE, BGE_MODEL_SIZE, 3],
        normed.as_slice(),
    ))
    .map_err(|e| StageError::new(format!("bge tensor: {e}")))?;

    let outputs = sess
        .run(ort::inputs!["gen_input_image" => input_tensor])
        .map_err(|e| StageError::new(format!("bge inference: {e}")))?;
    let (_, out_slice) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|e| StageError::new(format!("bge output extract: {e}")))?;

    let mut bg_small: Vec<f32> = vec![0.0f32; BGE_MODEL_SIZE * BGE_MODEL_SIZE * 3];
    for i in 0..(BGE_MODEL_SIZE * BGE_MODEL_SIZE) {
        for c in 0..3 {
            bg_small[i * 3 + c] = out_slice[i * 3 + c] / 0.04 * mad[c] + med[c];
        }
    }

    if smoothing > 0.0 {
        bg_small = bge_gaussian_blur(&bg_small, BGE_MODEL_SIZE, BGE_MODEL_SIZE, smoothing * 20.0);
    }

    // Unpad 256 -> 240
    let mut unpadded = vec![0.0f32; BGE_INNER * BGE_INNER * 3];
    for y in 0..BGE_INNER {
        let src_off = ((y + BGE_PAD) * BGE_MODEL_SIZE + BGE_PAD) * 3;
        let dst_off = y * BGE_INNER * 3;
        unpadded[dst_off..dst_off + BGE_INNER * 3]
            .copy_from_slice(&bg_small[src_off..src_off + BGE_INNER * 3]);
    }
    let unpadded = bge_gaussian_blur(&unpadded, BGE_INNER, BGE_INNER, 3.0);
    let mut bg = bilinear_resize_hwc(&unpadded, BGE_INNER, BGE_INNER, 3, w, h);

    let mean: f64 = bg.par_iter().map(|&v| v as f64).sum::<f64>() / bg.len().max(1) as f64;
    let mean_f32 = mean as f32;
    let mut corrected = img;
    corrected
        .par_iter_mut()
        .zip(bg.par_iter())
        .for_each(|(c, &bv)| {
            let v = *c - bv + mean_f32;
            *c = if v.is_finite() { v.clamp(0.0, 1.0) } else { v };
        });

    if residual_chroma {
        match crate::residual::correct(&mut corrected, &mut bg, w, h) {
            Some(c) => log(&format!("bge: reduced coherent {} background cast", ["red","green","blue"][c])),
            None => log("bge: no dominant colour gradient, leaving the model unchanged"),
        }
    }
    log(&format!(
        "bge done in {:.2}s (model {BGE_VERSION}, smoothing {smoothing})",
        t0.elapsed().as_secs_f64()
    ));
    check_finite(&corrected, "bge")?;
    check_finite(&bg, "bge")?;

    let (r1, r2) = rayon::join(
        || {
            write_hwc_f32_fits(
                dst,
                w,
                h,
                &corrected,
                Some(&img_fits.header),
                &[format!(
                    "GraXpert BGE {BGE_VERSION} smoothing {smoothing} via ort {backend}"
                )],
            )
        },
        || {
            write_hwc_f32_fits(
                bg_dst,
                w,
                h,
                &bg,
                Some(&img_fits.header),
                &[format!(
                    "GraXpert BGE {BGE_VERSION} background model smoothing {smoothing}"
                )],
            )
        },
    );
    r1?;
    r2?;
    Ok(())
}

// ---------------------------------------------------------------- DENOISE

const DN_BATCH: usize = 8;
// An eight-tile CPU session can commit 10 GB. Keep the session override,
// tensor shape and cached prediction key in sync, including CPU fallback.
#[cfg(not(target_os = "macos"))]
const DN_CPU_BATCH: usize = if cfg!(any(windows, target_os = "linux")) { 1 } else { DN_BATCH };
// A standard Linux build has no GPU provider for ONNX inference.
#[cfg(not(target_os = "macos"))]
const DN_DEFAULT_BATCH: usize = if cfg!(all(target_os = "linux", not(feature = "cuda"))) {
    DN_CPU_BATCH
} else {
    DN_BATCH
};

// Core ML and the desktop share physical RAM. The frame-cache override
// controls stacking only and must not change denoise results.
#[cfg(any(target_os = "macos", test))]
fn mac_denoise_batch(memory: Option<u64>) -> usize {
    if memory.is_some_and(|bytes| bytes > 0 && bytes <= 8 << 30) { 1 } else { DN_BATCH }
}

pub(crate) fn denoise_batches() -> (usize, usize) {
    #[cfg(target_os = "macos")]
    {
        // The Mac CPU fallback reuses the same dimension override.
        let batch = mac_denoise_batch(crate::pipeline::physical_memory());
        (batch, batch)
    }
    #[cfg(not(target_os = "macos"))]
    (DN_DEFAULT_BATCH, DN_CPU_BATCH)
}

const DN_WIN: usize = 256;
const DN_STRIDE: usize = 128;
const DN_THR: f32 = 10.0;
const DN_PREDICTION_MAGIC: &[u8; 8] = b"DRDNPC\0\x02";
const DN_PREDICTION_HEADER_LEN: usize = DN_PREDICTION_MAGIC.len() + 32 + 1;
const DN_PREDICTION_DIGEST_LEN: usize = 32;

// One disposable cache entry per work directory. The key hashes the actual input pixels
// so concurrent replacements of the source cannot associate a prediction with another image.
fn denoise_prediction_key(img: &[f32], w: usize, h: usize, stride: usize, cpu: bool) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(DN_PREDICTION_MAGIC);
    hash.update(crate::models::DENOISE_SHA256);
    hash.update(crate::pipeline::algorithm_version("denoise").to_le_bytes());
    hash.update(std::env::consts::OS);
    hash.update(std::env::consts::ARCH);
    hash.update([cpu as u8, cfg!(feature = "cuda") as u8, cfg!(target_endian = "little") as u8]);
    let (default_batch, cpu_batch) = denoise_batches();
    for value in [w, h, stride, if cpu { cpu_batch } else { default_batch }] {
        hash.update((value as u64).to_le_bytes());
    }
    hash.update(bytemuck::cast_slice::<f32, u8>(img));
    hash.finalize().into()
}

fn denoise_prediction_digest(header: &[u8], payload: &[u8]) -> [u8; DN_PREDICTION_DIGEST_LEN] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(header);
    hash.update(payload);
    hash.finalize().into()
}

fn read_denoise_prediction(
    path: &Path,
    key: &[u8; 32],
    pixels: usize,
) -> Option<(Vec<f32>, &'static str)> {
    use std::io::Read;
    let expected_len = pixels
        .checked_mul(std::mem::size_of::<f32>())?
        .checked_add(DN_PREDICTION_HEADER_LEN + DN_PREDICTION_DIGEST_LEN)?;
    let mut file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() != expected_len as u64 {
        return None;
    }
    let mut header = [0; DN_PREDICTION_HEADER_LEN];
    file.read_exact(&mut header).ok()?;
    if &header[..DN_PREDICTION_MAGIC.len()] != DN_PREDICTION_MAGIC
        || &header[DN_PREDICTION_MAGIC.len()..DN_PREDICTION_HEADER_LEN - 1] != key
    {
        return None;
    }
    let backend = match header[DN_PREDICTION_HEADER_LEN - 1] {
        0 => "CPU",
        1 => "CoreML",
        2 => "DirectML",
        3 => "CUDA",
        _ => return None,
    };
    let mut prediction = vec![0.0; pixels];
    let payload = bytemuck::cast_slice_mut(&mut prediction);
    file.read_exact(payload).ok()?;
    let mut digest = [0; DN_PREDICTION_DIGEST_LEN];
    file.read_exact(&mut digest).ok()?;
    if digest != denoise_prediction_digest(&header, payload) {
        return None;
    }
    check_finite(&prediction, "denoise prediction").ok()?;
    Some((prediction, backend))
}

fn write_denoise_prediction(
    path: &Path,
    key: &[u8; 32],
    prediction: &[f32],
    backend: &str,
) -> Result<()> {
    use std::io::Write;
    let id = match backend {
        "CPU" => 0,
        "CoreML" => 1,
        "DirectML" => 2,
        "CUDA" => 3,
        _ => return Ok(()),
    };
    check_finite(prediction, "denoise prediction")?;
    let mut header = [0; DN_PREDICTION_HEADER_LEN];
    header[..DN_PREDICTION_MAGIC.len()].copy_from_slice(DN_PREDICTION_MAGIC);
    header[DN_PREDICTION_MAGIC.len()..DN_PREDICTION_HEADER_LEN - 1].copy_from_slice(key);
    header[DN_PREDICTION_HEADER_LEN - 1] = id;
    let payload = bytemuck::cast_slice(prediction);
    let digest = denoise_prediction_digest(&header, payload);
    let tmp = crate::paths::temp_beside(path);
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(&header)?;
        file.write_all(payload)?;
        file.write_all(&digest)?;
        file.flush()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.map_err(Into::into)
}

pub fn run_denoise<F: FnMut(&str)>(
    src: &Path,
    dst: &Path,
    strength: f64,
    stride: usize,
    cpu: bool,
    sky: Option<(&Path, f64)>,
    reuse_prediction: bool,
    mut log: F,
) -> Result<()> {
    let dn_stride = stride.clamp(64, 224);
    let img_fits = read_fits(src)?;
    let w = img_fits.header.width;
    let h = img_fits.header.height;
    if img_fits.header.channels != 3 {
        return Err(StageError::new("denoise requires a 3-channel RGB FITS"));
    }
    if tile_axis(w, DN_WIN, dn_stride).is_none() || tile_axis(h, DN_WIN, dn_stride).is_none() {
        return Err(StageError::new(format!(
            "{}: the image is {w}x{h}; too small for denoise at stride {dn_stride}",
            src.display()
        )));
    }
    if strength == 0.0 && sky.is_none_or(|(_, k)| k == 0.0) {
        check_finite(&img_fits.data, "denoise")?;
        let write_input = |path: &Path| {
            write_computed_rgb_fits(path, &img_fits.header, &["darkroom denoise strength 0 (no inference)".into()],
                |c, i| img_fits.data[c * w * h + i].clamp(0.0, 1.0))
        };
        write_input(dst)?;
        if let Some((path, _)) = sky {
            write_input(path)?;
        }
        log("denoise: zero strength, skipped inference");
        return Ok(());
    }
    let img = img_fits.to_hwc()?;
    drop(img_fits.data);
    let cache_path = dst.with_file_name(".denoise-prediction.bin");
    let key = denoise_prediction_key(&img, w, h, dn_stride, cpu);
    let cache_cpu = cpu || !cfg!(any(target_os = "macos", target_os = "windows", feature = "cuda"));
    let cached = if reuse_prediction {
        read_denoise_prediction(&cache_path, &key, img.len())
            .filter(|(_, backend)| cache_cpu || *backend != "CPU")
    } else {
        None
    };
    let (blend, backend, save_prediction) = match cached {
        Some((blend, backend)) => {
            log(&format!("denoise: reused {backend} prediction (stride {dn_stride})"));
            (blend, backend, false)
        }
        None => {
            let model = fetch_denoise_model(&mut log)?;
            let (blend, backend) = predict_denoise(&img, w, h, &model, dn_stride, cpu, &mut log)?;
            (blend, backend, cache_cpu || backend != "CPU")
        }
    };
    let write_one = |out_path: &Path, k: f64| -> Result<()> {
        let kf = k as f32;
        let inv_k = 1.0 - kf;
        write_computed_rgb_fits(
            out_path,
            &img_fits.header,
            &[format!("GraXpert denoise {DENOISE_VERSION} strength {k} via ort {backend}")],
            |c, i| {
                let j = i * 3 + c;
                let v = blend[j] * kf + img[j] * inv_k;
                if v.is_finite() { v.clamp(0.0, 1.0) } else { v }
            },
        )
    };
    if let Some((sp, sk)) = sky {
        let (r1, r2) = rayon::join(|| write_one(dst, strength), || write_one(sp, sk));
        r1?;
        r2?;
        log(&format!(
            "wrote {} (strength {strength}) and {} (strength {sk})",
            dst.file_name().unwrap_or_default().to_string_lossy(),
            sp.file_name().unwrap_or_default().to_string_lossy()
        ));
    } else {
        write_one(dst, strength)?;
    }
    if save_prediction {
        if let Err(error) = write_denoise_prediction(&cache_path, &key, &blend, backend) {
            log(&format!("denoise: could not save prediction cache: {error}"));
        }
    }
    Ok(())
}

fn with_denoise_tile_worker<T>(
    work: Option<impl FnOnce() + Send>,
    infer: impl FnOnce() -> Result<T>,
) -> Result<T> {
    std::thread::scope(|scope| {
        let worker = work.map(|work| scope.spawn(work));
        let result = infer();
        if let Some(worker) = worker {
            worker.join().map_err(|_| StageError::new("denoise tile worker panicked"))?;
        }
        result
    })
}

fn predict_denoise(
    img: &[f32],
    w: usize,
    h: usize,
    model: &Path,
    dn_stride: usize,
    cpu: bool,
    mut log: impl FnMut(&str),
) -> Result<(Vec<f32>, &'static str)> {
    let t_load = Instant::now();
    let (default_batch, cpu_batch) = denoise_batches();
    let (mut sess, backend) = build_session(
        model, cpu, false, Some(("batch_size", default_batch as i64)), Some(cpu_batch),
    )?;
    let dn_batch = if backend == "CPU" { cpu_batch } else { default_batch };
    log(&format!(
        "denoise backend: {backend}{}  (load {:.1}s, stride {dn_stride}, batch {dn_batch})",
        if cpu { " (--cpu)" } else { "" },
        t_load.elapsed().as_secs_f64()
    ));

    let t0 = Instant::now();
    let (med, mad) = channel_median_mad(img, w, h, 4, "denoise", &mut log);
    let inv_scale = [0.04 / mad[0], 0.04 / mad[1], 0.04 / mad[2]];
    let out_scale = [mad[0] / 0.04, mad[1] / 0.04, mad[2] / 0.04];
    let pt = pad_for_tiles(img, w, h, DN_WIN, dn_stride)?;
    let mut output_pad = vec![0.0f32; pt.data.len()];
    let use_cosine_blend = dn_stride != DN_STRIDE;
    let mut weight_pad = if use_cosine_blend {
        vec![0.0f32; pt.data.len() / 3]
    } else {
        Vec::new()
    };
    // 1D raised-cosine window for smooth overlap blending when stride != 128.
    // Discards the outer 16-px U-Net edge margin and tapers smoothly across the overlap.
    let blend_margin: usize = 16;
    let blend_inner: usize = DN_WIN - 2 * blend_margin;
    let ramp: usize = (blend_inner.saturating_sub(dn_stride)).max(1);
    let mut w1d = vec![1.0f32; blend_inner];
    if use_cosine_blend {
        for idx in 0..blend_inner {
            let d = idx.min(blend_inner - 1 - idx);
            if d < ramp {
                let t = (d as f32 + 0.5) / (ramp as f32);
                w1d[idx] = 0.5 - 0.5 * (std::f32::consts::PI * t).cos();
            }
        }
    }

    let n = pt.ith * pt.itw;
    let tile_len = DN_WIN * DN_WIN * 3;
    let mut batch_in = vec![0.0f32; dn_batch * tile_len];
    let mut next_batch_in = vec![0.0f32; dn_batch * tile_len];
    let mut raw_tiles = vec![0.0f32; dn_batch * tile_len];
    let mut next_raw_tiles = vec![0.0f32; dn_batch * tile_len];

    let pack_batch = |b_start: usize, count: usize, b_in: &mut [f32], r_tiles: &mut [f32]| {
        if count < dn_batch {
            b_in[count * tile_len..].fill(0.0);
        }
        b_in[..count * tile_len]
            .par_chunks_mut(tile_len)
            .zip(r_tiles[..count * tile_len].par_chunks_mut(tile_len))
            .enumerate()
            .for_each(|(m, (b_tile, r_tile))| {
                let k = b_start + m;
                let i = k % pt.ith;
                let j = k / pt.ith;
                let y_start = dn_stride * i;
                let x_start = dn_stride * j;
                for ty in 0..DN_WIN {
                    let src_row = ((y_start + ty) * pt.pad_w + x_start) * 3;
                    let dst_row = ty * DN_WIN * 3;
                    let src_slice = &pt.data[src_row..src_row + DN_WIN * 3];
                    let b_row = &mut b_tile[dst_row..dst_row + DN_WIN * 3];
                    let r_row = &mut r_tile[dst_row..dst_row + DN_WIN * 3];
                    for tx in 0..DN_WIN {
                        let o = tx * 3;
                        let v0 = (src_slice[o] - med[0]) * inv_scale[0];
                        let v1 = (src_slice[o + 1] - med[1]) * inv_scale[1];
                        let v2 = (src_slice[o + 2] - med[2]) * inv_scale[2];
                        r_row[o] = v0;
                        r_row[o + 1] = v1;
                        r_row[o + 2] = v2;
                        b_row[o] = v0.clamp(-DN_THR, DN_THR);
                        b_row[o + 1] = v1.clamp(-DN_THR, DN_THR);
                        b_row[o + 2] = v2.clamp(-DN_THR, DN_THR);
                    }
                }
            });
    };

    let blend_batch = |b_idx: usize,
                       cnt: usize,
                       res_vec: &[f32],
                       r_tiles: &[f32],
                       out_pad: &mut [f32],
                       w_pad: &mut [f32]| {
        if use_cosine_blend {
            for m in 0..cnt {
                let k = b_idx + m;
                let i = k % pt.ith;
                let j = k / pt.ith;
                let oy_start = dn_stride * i + blend_margin;
                let ox_start = dn_stride * j + blend_margin;
                let tile_off = m * tile_len;
                for sy in 0..blend_inner {
                    let wy = w1d[sy];
                    let ty = blend_margin + sy;
                    let out_row_px = (oy_start + sy) * pt.pad_w + ox_start;
                    let t_row = tile_off + (ty * DN_WIN + blend_margin) * 3;
                    for sx in 0..blend_inner {
                        let wxy = wy * w1d[sx];
                        let o = sx * 3;
                        let rv0 = r_tiles[t_row + o];
                        let rv1 = r_tiles[t_row + o + 1];
                        let rv2 = r_tiles[t_row + o + 2];
                        let mv0 = if rv0 < DN_THR { res_vec[t_row + o] } else { rv0 };
                        let mv1 = if rv1 < DN_THR { res_vec[t_row + o + 1] } else { rv1 };
                        let mv2 = if rv2 < DN_THR { res_vec[t_row + o + 2] } else { rv2 };
                        let p_idx = out_row_px + sx;
                        out_pad[p_idx * 3] += (mv0 * out_scale[0] + med[0]) * wxy;
                        out_pad[p_idx * 3 + 1] += (mv1 * out_scale[1] + med[1]) * wxy;
                        out_pad[p_idx * 3 + 2] += (mv2 * out_scale[2] + med[2]) * wxy;
                        w_pad[p_idx] += wxy;
                    }
                }
            }
        } else {
            for m in 0..cnt {
                let k = b_idx + m;
                let i = k % pt.ith;
                let j = k / pt.ith;
                let oy_start = dn_stride * i + pt.off;
                let ox_start = dn_stride * j + pt.off;
                let tile_off = m * tile_len;
                for sy in 0..dn_stride {
                    let ty = pt.off + sy;
                    let out_row = ((oy_start + sy) * pt.pad_w + ox_start) * 3;
                    let t_row = tile_off + (ty * DN_WIN + pt.off) * 3;
                    for sx in 0..dn_stride {
                        let o = sx * 3;
                        let rv0 = r_tiles[t_row + o];
                        let rv1 = r_tiles[t_row + o + 1];
                        let rv2 = r_tiles[t_row + o + 2];
                        let mv0 = if rv0 < DN_THR { res_vec[t_row + o] } else { rv0 };
                        let mv1 = if rv1 < DN_THR { res_vec[t_row + o + 1] } else { rv1 };
                        let mv2 = if rv2 < DN_THR { res_vec[t_row + o + 2] } else { rv2 };
                        out_pad[out_row + o] = mv0 * out_scale[0] + med[0];
                        out_pad[out_row + o + 1] = mv1 * out_scale[1] + med[1];
                        out_pad[out_row + o + 2] = mv2 * out_scale[2] + med[2];
                    }
                }
            }
        }
    };

    if n > 0 {
        pack_batch(0, n.min(dn_batch), &mut batch_in, &mut raw_tiles);
    }

    let mut prev_out: Option<(usize, usize, Vec<f32>, Vec<f32>)> = None;
    let mut b = 0usize;
    crate::pipeline::progress("tiles", 0, n);
    while b < n {
        let count = (n - b).min(dn_batch);
        let next_b = b + dn_batch;
        let next_count = if next_b < n { (n - next_b).min(dn_batch) } else { 0 };
        let prev_job = prev_out.take();

        // Overlap BOTH previous batch's cosine-blend writeback AND next batch's CPU packing
        // with GPU/CoreML inference of batch b, keeping CoreML 100% fed with zero CPU gaps.
        let work = (prev_job.is_some() || next_count > 0).then(|| {
            let nb = &mut next_batch_in;
            let nr = &mut next_raw_tiles;
            let op = &mut output_pad;
            let wp = &mut weight_pad;
            move || {
                if let Some((pb, pcnt, pres, praw)) = prev_job {
                    blend_batch(pb, pcnt, &pres, &praw, op, wp);
                }
                if next_count > 0 {
                    pack_batch(next_b, next_count, nb, nr);
                }
            }
        });
        let res_vec = with_denoise_tile_worker(work, || {
            let input_tensor = TensorRef::from_array_view((
                [dn_batch, DN_WIN, DN_WIN, 3],
                batch_in.as_slice(),
            ))
            .map_err(|e| StageError::new(format!("denoise tensor: {e}")))?;
            let outputs = sess
                .run(ort::inputs!["gen_input_image" => input_tensor])
                .map_err(|e| StageError::new(format!("denoise inference: {e}")))?;
            let (_, res) = outputs[0]
                .try_extract_tensor::<f32>()
                .map_err(|e| StageError::new(format!("denoise output extract: {e}")))?;
            let valid_tiles = res.get(..count * tile_len)
                .ok_or_else(|| StageError::new("denoise output is shorter than the input batch"))?;
            Ok(valid_tiles.to_vec())
        })?;

        crate::pipeline::progress("tiles", b + count, n);
        if (b / dn_batch) % 50 == 0 {
            log(&format!(
                "  {}/{n} tiles  {:.1}s",
                (b + count).min(n),
                t0.elapsed().as_secs_f64()
            ));
        }
        prev_out = Some((b, count, res_vec, raw_tiles[..count * tile_len].to_vec()));
        std::mem::swap(&mut batch_in, &mut next_batch_in);
        std::mem::swap(&mut raw_tiles, &mut next_raw_tiles);
        b += dn_batch;
    }
    if let Some((pb, pcnt, pres, praw)) = prev_out.take() {
        blend_batch(pb, pcnt, &pres, &praw, &mut output_pad, &mut weight_pad);
    }

    if use_cosine_blend {
        output_pad
            .par_chunks_mut(3)
            .zip(weight_pad.par_iter())
            .for_each(|(px, &wsum)| {
                if wsum > 1e-6 {
                    let inv = 1.0 / wsum;
                    px[0] *= inv;
                    px[1] *= inv;
                    px[2] *= inv;
                }
            });
    }

    // Release tile scratch before allocating the full-size prediction.
    drop((pt.data, weight_pad, batch_in, next_batch_in, raw_tiles, next_raw_tiles));
    // Crop back to H x W and apply upper-threshold blend (parallelized over rows)
    let thr = [
        DN_THR * out_scale[0] + med[0],
        DN_THR * out_scale[1] + med[1],
        DN_THR * out_scale[2] + med[2],
    ];
    let mut blend = vec![0.0f32; w * h * 3];
    blend
        .par_chunks_mut(w * 3)
        .enumerate()
        .for_each(|(y, b_row)| {
            let src_row = ((y + pt.off) * pt.pad_w + pt.off) * 3;
            let dst_row = y * w * 3;
            for x in 0..w {
                let o = x * 3;
                for c in 0..3 {
                    let orig = img[dst_row + o + c];
                    b_row[o + c] = if orig < thr[c] {
                        output_pad[src_row + o + c]
                    } else {
                        orig
                    };
                }
            }
        });
    log(&format!("denoise done in {:.1}s", t0.elapsed().as_secs_f64()));

    Ok((blend, backend))
}

// ---------------------------------------------------------------- DECONV + AUTO PSF

const DC_WIN: usize = 512;
const DC_STRIDE: usize = 448;
const DC_MIN_STD: f32 = 1e-6;
const DC_STRENGTH_SCALE: f32 = 0.95;
const FWHM_PER_SIGMA: f64 = 2.3548200450309493;

pub fn psf_param(fwhm_px: f64) -> f32 {
    ((fwhm_px / 2.355 - 0.5) / 5.5).clamp(0.05, 0.95) as f32
}

fn block_background(lum: &[f32], w: usize, h: usize, block: usize) -> Vec<f32> {
    let nh = h.div_ceil(block).max(1);
    let nw = w.div_ceil(block).max(1);
    let med: Vec<f32> = (0..nh * nw)
        .into_par_iter()
        .map(|idx| {
            let by = idx / nw;
            let bx = idx % nw;
            let mut vals = Vec::with_capacity(block * block);
            for dy in 0..block {
                let sy = (by * block + dy).min(h - 1);
                for dx in 0..block {
                    let sx = (bx * block + dx).min(w - 1);
                    vals.push(lum[sy * w + sx]);
                }
            }
            median_f32(&mut vals)
        })
        .collect();
    let med = median_filter_3x3(&med, nw, nh);
    // Bilinear upsample back to (h, w) in parallel
    let mut out = vec![0.0f32; w * h];
    out.par_chunks_mut(w).enumerate().for_each(|(y, out_row)| {
        let fy = ((y as f64 + 0.5) / block as f64 - 0.5).clamp(0.0, (nh - 1) as f64);
        let y0 = fy.floor() as usize;
        let y1 = (y0 + 1).min(nh - 1);
        let wy = (fy - y0 as f64) as f32;
        for x in 0..w {
            let fx = ((x as f64 + 0.5) / block as f64 - 0.5).clamp(0.0, (nw - 1) as f64);
            let x0 = fx.floor() as usize;
            let x1 = (x0 + 1).min(nw - 1);
            let wx = (fx - x0 as f64) as f32;
            let v00 = med[y0 * nw + x0];
            let v10 = med[y0 * nw + x1];
            let v01 = med[y1 * nw + x0];
            let v11 = med[y1 * nw + x1];
            let top = v00 * (1.0 - wx) + v10 * wx;
            let bot = v01 * (1.0 - wx) + v11 * wx;
            out_row[x] = top * (1.0 - wy) + bot * wy;
        }
    });
    out
}

/// Fit an axis-aligned 2D Gaussian on a tilted plane using damped Gauss-Newton (LM).
fn fit_star_gaussian(box_data: &[f32], n: usize, guess_sigma: f64) -> Option<(f64, f64, f64, f64, f64)> {
    let c = (n as f64 - 1.0) * 0.5;
    let mut edge = Vec::with_capacity(4 * n);
    for i in 0..n {
        edge.push(box_data[i]);
        edge.push(box_data[(n - 1) * n + i]);
        edge.push(box_data[i * n]);
        edge.push(box_data[i * n + (n - 1)]);
    }
    let b0 = median_f32(&mut edge) as f64;
    let center_v = box_data[(n / 2) * n + (n / 2)] as f64;
    let mut p = [
        (center_v - b0).max(1e-6),
        0.0,
        0.0,
        guess_sigma,
        guess_sigma,
        b0,
        0.0,
        0.0,
    ];
    let mut lambda = 1e-3f64;

    let eval_cost = |p: &[f64; 8]| -> f64 {
        let mut s = 0.0;
        for y in 0..n {
            let dy = y as f64 - c - p[2];
            let ey = (dy / p[4]).powi(2);
            for x in 0..n {
                let dx = x as f64 - c - p[1];
                let ex = (dx / p[3]).powi(2);
                let g = p[0] * (-0.5 * (ex + ey)).exp() + p[5] + p[6] * (x as f64 - c) + p[7] * (y as f64 - c);
                let r = g - box_data[y * n + x] as f64;
                s += r * r;
            }
        }
        s
    };

    let mut cost = eval_cost(&p);
    for _ in 0..35 {
        let mut jtj = [[0.0f64; 8]; 8];
        let mut jtr = [0.0f64; 8];
        for y in 0..n {
            let yy = y as f64 - c;
            let dy = yy - p[2];
            let inv_sy = 1.0 / p[4];
            let ey = (dy * inv_sy).powi(2);
            for x in 0..n {
                let xx = x as f64 - c;
                let dx = xx - p[1];
                let inv_sx = 1.0 / p[3];
                let ex = (dx * inv_sx).powi(2);
                let e = (-0.5 * (ex + ey)).exp();
                let ae = p[0] * e;
                let g = ae + p[5] + p[6] * xx + p[7] * yy;
                let r = g - box_data[y * n + x] as f64;
                let jac = [
                    e,
                    ae * dx * inv_sx * inv_sx,
                    ae * dy * inv_sy * inv_sy,
                    ae * ex * inv_sx,
                    ae * ey * inv_sy,
                    1.0,
                    xx,
                    yy,
                ];
                for i in 0..8 {
                    jtr[i] -= jac[i] * r;
                    for j in i..8 {
                        jtj[i][j] += jac[i] * jac[j];
                    }
                }
            }
        }
        for i in 0..8 {
            for j in 0..i {
                jtj[i][j] = jtj[j][i];
            }
            jtj[i][i] *= 1.0 + lambda;
            jtj[i][i] += 1e-12;
        }
        let Some(step) = crate::register::solve_linear::<8>(jtj, jtr) else {
            lambda *= 10.0;
            continue;
        };
        let mut cand = p;
        for i in 0..8 {
            cand[i] += step[i];
        }
        cand[0] = cand[0].max(0.0);
        cand[1] = cand[1].clamp(-c, c);
        cand[2] = cand[2].clamp(-c, c);
        cand[3] = cand[3].clamp(0.2, n as f64);
        cand[4] = cand[4].clamp(0.2, n as f64);
        let new_cost = eval_cost(&cand);
        if new_cost < cost {
            let rel = (cost - new_cost) / cost.max(1e-15);
            p = cand;
            cost = new_cost;
            lambda = (lambda * 0.3).max(1e-7);
            if rel < 1e-7 {
                break;
            }
        } else {
            lambda *= 5.0;
            if lambda > 1e8 {
                break;
            }
        }
    }
    if p[0].is_finite() && p[3].is_finite() && p[4].is_finite() {
        Some((p[1], p[2], p[3], p[4], p[0]))
    } else {
        None
    }
}

pub fn measure_fwhm<F: FnMut(&str)>(hwc: &[f32], w: usize, h: usize, mut log: F) -> Result<(f64, usize)> {
    let npix = w * h;
    let mut lum = vec![0.0f32; npix];
    let mut top = vec![0.0f32; npix];
    let mut max_top = 0.0f32;
    for i in 0..npix {
        let r = hwc[i * 3];
        let g = hwc[i * 3 + 1];
        let b = hwc[i * 3 + 2];
        lum[i] = (r + g + b) * (1.0 / 3.0);
        let t = r.max(g).max(b);
        top[i] = t;
        if t > max_top {
            max_top = t;
        }
    }
    let bg = block_background(&lum, w, h, 64);
    let resid: Vec<f32> = lum.iter().zip(bg.iter()).map(|(&l, &b)| l - b).collect();

    let mut diffs = Vec::with_capacity(npix / 4);
    for y in (0..h).step_by(2) {
        for x in (0..w.saturating_sub(2)).step_by(2) {
            diffs.push((resid[y * w + x + 2] - resid[y * w + x]).abs());
        }
    }
    let mut noise = 1.4826 * median_f32(&mut diffs) as f64 / std::f64::consts::SQRT_2;
    if noise <= 0.0 || !noise.is_finite() {
        noise = 1e-6;
    }

    let sm = gaussian_blur_2d(&resid, w, h, 1.0, BorderMode::Reflect, None);
    let sm_max = maximum_filter_box(&sm, w, h, 2);

    let mut faint: Vec<(usize, usize)> = Vec::new();
    let mut strong: Vec<(f32, usize, usize)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            if sm[idx] == sm_max[idx] {
                if sm[idx] as f64 > 5.0 * noise {
                    faint.push((x, y));
                }
                if resid[idx] as f64 > 20.0 * noise {
                    strong.push((resid[idx], x, y));
                }
            }
        }
    }
    strong.sort_by(|a, b| b.0.total_cmp(&a.0));
    let sat_level = 0.95 * max_top;

    let measure_half = |half: usize| -> Vec<f64> {
        let iso2 = (1.5 * half as f64).powi(2);
        let mut fwhms = Vec::new();
        let n = 2 * half + 1;
        let mut box_buf = vec![0.0f32; n * n];
        for &(_pk, x, y) in &strong {
            if fwhms.len() >= 300 {
                break;
            }
            if x < half || x + half >= w || y < half || y + half >= h {
                continue;
            }
            // Isolation check against all faint sources
            let mut isolated = true;
            for &(fx, fy) in &faint {
                if fx == x && fy == y {
                    continue;
                }
                let dx = fx as f64 - x as f64;
                let dy = fy as f64 - y as f64;
                if dx * dx + dy * dy <= iso2 {
                    isolated = false;
                    break;
                }
            }
            if !isolated {
                continue;
            }
            // Saturation & flat-top check
            let mut local_max_top = 0.0f32;
            let mut flat_cnt = 0usize;
            let center_lum = lum[y * w + x];
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    let idx = (y as isize + dy) as usize * w + (x as isize + dx) as usize;
                    if top[idx] > local_max_top {
                        local_max_top = top[idx];
                    }
                    if lum[idx] >= 0.99 * center_lum {
                        flat_cnt += 1;
                    }
                }
            }
            if local_max_top >= sat_level || flat_cnt > 2 {
                continue;
            }
            for dy in 0..n {
                let sy = y - half + dy;
                let src_off = sy * w + (x - half);
                box_buf[dy * n..(dy + 1) * n].copy_from_slice(&lum[src_off..src_off + n]);
            }
            let guess = (half as f64 / 6.0).max(1.0);
            let Some((dx, dy, sx, sy, a)) = fit_star_gaussian(&box_buf, n, guess) else {
                continue;
            };
            if dx.abs() > 1.5 || dy.abs() > 1.5 || a < 10.0 * noise {
                continue;
            }
            if !(sx > 0.3 && sx < half as f64 * 0.5 && sy > 0.3 && sy < half as f64 * 0.5) {
                continue;
            }
            let ratio = sx / sy;
            if !(0.5..=2.0).contains(&ratio) {
                continue;
            }
            fwhms.push(FWHM_PER_SIGMA * (sx * sy).sqrt());
        }
        fwhms
    };

    let clipped_median = |v: &[f64]| -> (f64, usize) {
        let mut keep = vec![true; v.len()];
        for _ in 0..5 {
            let mut sub: Vec<f64> = v.iter().zip(&keep).filter(|(_, &k)| k).map(|(&x, _)| x).collect();
            let med = crate::image_io::median_f64(&mut sub);
            let mut devs: Vec<f64> = sub.iter().map(|&x| (x - med).abs()).collect();
            let s = 1.4826 * crate::image_io::median_f64(&mut devs);
            if s == 0.0 {
                break;
            }
            let new_keep: Vec<bool> = v.iter().map(|&x| (x - med).abs() <= 3.0 * s).collect();
            let cnt = new_keep.iter().filter(|&&k| k).count();
            if cnt < 3 || new_keep == keep {
                break;
            }
            keep = new_keep;
        }
        let mut sub: Vec<f64> = v.iter().zip(&keep).filter(|(_, &k)| k).map(|(&x, _)| x).collect();
        let cnt = sub.len();
        (crate::image_io::median_f64(&mut sub), cnt)
    };

    let mut half = 8usize;
    let mut best: Option<(f64, usize, usize, usize)> = None;
    for _ in 0..3 {
        let v = measure_half(half);
        if v.len() < 10 {
            if let Some(b) = best {
                let (fwhm, kept, total, hbox) = b;
                log(&format!(
                    "psf auto: median star FWHM {fwhm:.2} px from {kept} of {total} stars (fit box {} px)",
                    2 * hbox + 1
                ));
                return Ok((fwhm, kept));
            }
            if half < 30 {
                half = (half * 2).min(30);
                continue;
            }
            return Err(StageError::new(format!(
                "psf auto: only {} isolated, unsaturated stars could be measured (need 10); set [deconv] psf to the star FWHM in pixels",
                v.len()
            )));
        }
        let (fwhm, kept) = clipped_median(&v);
        best = Some((fwhm, kept, v.len(), half));
        let want = (2.5 * fwhm).ceil() as usize;
        if want <= half || half >= 30 {
            break;
        }
        half = want.min(30);
    }
    let (fwhm, kept, total, hbox) = best.unwrap();
    log(&format!(
        "psf auto: median star FWHM {fwhm:.2} px from {kept} of {total} stars (fit box {} px)",
        2 * hbox + 1
    ));
    Ok((fwhm, kept))
}

enum DeconvError {
    Stage(StageError),
    Model(StageError),
}

type DeconvResult<T> = std::result::Result<T, DeconvError>;

impl From<StageError> for DeconvError {
    fn from(error: StageError) -> Self {
        Self::Stage(error)
    }
}

impl From<DeconvError> for StageError {
    fn from(error: DeconvError) -> Self {
        match error {
            DeconvError::Stage(error) | DeconvError::Model(error) => error,
        }
    }
}

fn deconvolve_hwc<F: FnMut(&str)>(
    img: &[f32],
    w: usize,
    h: usize,
    sess: &mut Session,
    strength: f64,
    fwhm_px: f64,
    mut log: F,
) -> DeconvResult<Vec<f32>> {
    let cond_p = psf_param(fwhm_px);
    let cond_s = strength as f32 * DC_STRENGTH_SCALE;
    let conds = [cond_p, cond_s, cond_p, cond_s, cond_p, cond_s];
    let pt = pad_for_tiles(img, w, h, DC_WIN, DC_STRIDE)?;
    let mut output_pad = pt.data.clone();
    let n = pt.ith * pt.itw;
    let t0 = Instant::now();
    let mut flat = 0usize;
    struct PrepTile {
        idx: usize,
        mn: [f32; 3],
        mean: f32,
        std: f32,
    }

    let prep_tile = |idx: usize, tile_log: &mut [f32], inp: &mut [f32]| -> ([f32; 3], f32, f32) {
        let i = idx % pt.ith;
        let j = idx / pt.ith;
        let y_start = DC_STRIDE * i;
        let x_start = DC_STRIDE * j;

        let mut mn = [f32::INFINITY; 3];
        for ty in 0..DC_WIN {
            let row = ((y_start + ty) * pt.pad_w + x_start) * 3;
            let slice = &pt.data[row..row + DC_WIN * 3];
            for tx in 0..DC_WIN {
                let o = tx * 3;
                if slice[o] < mn[0] { mn[0] = slice[o]; }
                if slice[o + 1] < mn[1] { mn[1] = slice[o + 1]; }
                if slice[o + 2] < mn[2] { mn[2] = slice[o + 2]; }
            }
        }
        let sum: f64 = tile_log
            .par_chunks_mut(DC_WIN * 3)
            .enumerate()
            .map(|(ty, trow)| {
                let row = ((y_start + ty) * pt.pad_w + x_start) * 3;
                let slice = &pt.data[row..row + DC_WIN * 3];
                let mut s = 0.0f64;
                for tx in 0..DC_WIN {
                    let o = tx * 3;
                    let lv0 = (slice[o] - mn[0] + 1e-5).ln();
                    let lv1 = (slice[o + 1] - mn[1] + 1e-5).ln();
                    let lv2 = (slice[o + 2] - mn[2] + 1e-5).ln();
                    trow[o] = lv0;
                    trow[o + 1] = lv1;
                    trow[o + 2] = lv2;
                    s += lv0 as f64 + lv1 as f64 + lv2 as f64;
                }
                s
            })
            .sum();
        let mean = (sum / tile_log.len() as f64) as f32;
        let var: f64 = tile_log
            .par_iter()
            .map(|&v| {
                let d = (v - mean) as f64;
                d * d
            })
            .sum::<f64>()
            / tile_log.len() as f64;
        let std = var.sqrt() as f32;
        if std > DC_MIN_STD {
            let inv_s = 0.1 / std;
            let plane = DC_WIN * DC_WIN;
            let (ch0, rest) = inp.split_at_mut(plane);
            let (ch1, ch2) = rest.split_at_mut(plane);
            ch0.par_chunks_mut(DC_WIN)
                .zip(ch1.par_chunks_mut(DC_WIN))
                .zip(ch2.par_chunks_mut(DC_WIN))
                .enumerate()
                .for_each(|(ty, ((r0, r1), r2))| {
                    let trow = &tile_log[ty * DC_WIN * 3..(ty + 1) * DC_WIN * 3];
                    for tx in 0..DC_WIN {
                        let o = tx * 3;
                        r0[tx] = (trow[o] - mean) * inv_s;
                        r1[tx] = (trow[o + 1] - mean) * inv_s;
                        r2[tx] = (trow[o + 2] - mean) * inv_s;
                    }
                });
        }
        (mn, mean, std)
    };

    let write_back_tile = |p: &PrepTile, inp: &[f32], pred: &[f32], out_pad: &mut [f32]| {
        let i = p.idx % pt.ith;
        let j = p.idx / pt.ith;
        let oy_start = DC_STRIDE * i + pt.off;
        let ox_start = DC_STRIDE * j + pt.off;
        let scale = p.std / 0.1;
        let plane = DC_WIN * DC_WIN;
        for sy in 0..DC_STRIDE {
            let ty = pt.off + sy;
            let out_row = ((oy_start + sy) * pt.pad_w + ox_start) * 3;
            let base = ty * DC_WIN + pt.off;
            for sx in 0..DC_STRIDE {
                let px0 = base + sx;
                let px1 = plane + px0;
                let px2 = 2 * plane + px0;
                let r0 = inp[px0] - pred[px0];
                let r1 = inp[px1] - pred[px1];
                let r2 = inp[px2] - pred[px2];
                out_pad[out_row + sx * 3] = (r0 * scale + p.mean).exp() + p.mn[0] - 1e-5;
                out_pad[out_row + sx * 3 + 1] = (r1 * scale + p.mean).exp() + p.mn[1] - 1e-5;
                out_pad[out_row + sx * 3 + 2] = (r2 * scale + p.mean).exp() + p.mn[2] - 1e-5;
            }
        }
    };

    let mut tile_log = vec![0.0f32; DC_WIN * DC_WIN * 3];
    let mut curr_inp = vec![0.0f32; 3 * DC_WIN * DC_WIN];
    let mut next_inp = vec![0.0f32; 3 * DC_WIN * DC_WIN];
    let mut prev_inp = vec![0.0f32; 3 * DC_WIN * DC_WIN];

    let mut curr_meta = if n > 0 {
        Some(prep_tile(0, &mut tile_log, &mut curr_inp))
    } else {
        None
    };
    let mut prev_done: Option<(PrepTile, Vec<f32>)> = None;
    let mut model_time = std::time::Duration::ZERO;
    let mut calls = 0;

    for idx in 0..n {
        let (mn, mean, std) = curr_meta.take().unwrap();
        let next_idx = if idx + 1 < n { Some(idx + 1) } else { None };
        let prev_job = prev_done.take();

        if std > DC_MIN_STD {
            let (pred_vec, next_m) = std::thread::scope(|scope| {
                let cpu_handle = if prev_job.is_some() || next_idx.is_some() {
                    let tl = &mut tile_log;
                    let ni = &mut next_inp;
                    let op = &mut output_pad;
                    let pi = &prev_inp;
                    Some(scope.spawn(move || {
                        if let Some((ptile, ppred)) = prev_job {
                            write_back_tile(&ptile, pi, &ppred, op);
                        }
                        next_idx.map(|ni_idx| prep_tile(ni_idx, tl, ni))
                    }))
                } else {
                    None
                };

                let prediction = (|| -> DeconvResult<Vec<f32>> {
                    let img_t = TensorRef::from_array_view((
                        [3usize, 1, DC_WIN, DC_WIN],
                        curr_inp.as_slice(),
                    ))
                    .map_err(|e| StageError::new(format!("deconv tensor: {e}")))?;
                    let cond_t = TensorRef::from_array_view(([3usize, 2], conds.as_slice()))
                        .map_err(|e| StageError::new(format!("deconv cond tensor: {e}")))?;
                    let inference_start = Instant::now();
                    let outputs = sess
                        .run(ort::inputs!["gen_input_image" => img_t, "params" => cond_t])
                        .map_err(|e| DeconvError::Model(StageError::new(format!("deconv inference: {e}"))))?;
                    model_time += inference_start.elapsed();
                    calls += 1;
                    let (_, pred) = outputs[0]
                        .try_extract_tensor::<f32>()
                        .map_err(|e| DeconvError::Model(StageError::new(format!("deconv output extract: {e}"))))?;
                    if pred.len() != curr_inp.len() {
                        return Err(DeconvError::Model(StageError::new(
                            "deconv output size does not match the input tensor",
                        )));
                    }
                    Ok(pred.to_vec())
                })();

                let nm = if let Some(h) = cpu_handle {
                    h.join().map_err(|_| StageError::new("deconv tile worker panicked"))?
                } else {
                    None
                };
                prediction.map(|pred| (pred, nm))
            })?;

            prev_done = Some((
                PrepTile {
                    idx,
                    mn,
                    mean,
                    std,
                },
                pred_vec,
            ));
            curr_meta = next_m;
            // Keep the previous input intact for writeback while preparing the next tile.
            std::mem::swap(&mut prev_inp, &mut curr_inp);
            std::mem::swap(&mut curr_inp, &mut next_inp);
        } else {
            flat += 1;
            if let Some((ptile, ppred)) = prev_job {
                write_back_tile(&ptile, &prev_inp, &ppred, &mut output_pad);
            }
            if let Some(ni_idx) = next_idx {
                curr_meta = Some(prep_tile(ni_idx, &mut tile_log, &mut curr_inp));
            }
        }
        if idx % 10 == 0 || idx + 1 == n {
            log(&format!(
                "  {}/{n} tiles  {:.1}s",
                idx + 1,
                t0.elapsed().as_secs_f64()
            ));
        }
    }
    if let Some((ptile, ppred)) = prev_done.take() {
        write_back_tile(&ptile, &prev_inp, &ppred, &mut output_pad);
    }
    log(&format!("  {calls} model calls in {:.2}s", model_time.as_secs_f64()));
    if flat > 0 {
        log(&format!(
            "  {flat} of {n} tiles are of one level and were left as they are"
        ));
    }

    let mut out = vec![0.0f32; w * h * 3];
    out.par_chunks_mut(w * 3).enumerate().for_each(|(y, dst_row)| {
        let src_row = ((y + pt.off) * pt.pad_w + pt.off) * 3;
        let src_slice = &output_pad[src_row..src_row + w * 3];
        for i in 0..w * 3 {
            let v = src_slice[i];
            dst_row[i] = if v.is_finite() { v.clamp(0.0, 1.0) } else { v };
        }
    });
    Ok(out)
}

fn preflight_deconv_sky(path: &Path) -> Result<()> {
    let header = read_header(path)?;
    if header.naxis != 3 || header.channels != 3 {
        return Err(StageError::new(format!("{}: expected a 3-channel RGB FITS", path.display())));
    }
    let (w, h) = (header.width, header.height);
    if tile_axis(w, DC_WIN, DC_STRIDE).is_none() || tile_axis(h, DC_WIN, DC_STRIDE).is_none() {
        return Err(StageError::new(format!(
            "{}: image {w}x{h} is too small for {DC_WIN}-pixel tiles",
            path.display()
        )));
    }
    let bytes_per_sample = match header.bitpix {
        8 => 1,
        16 => 2,
        -32 => 4,
        -64 => 8,
        bp => return Err(StageError::new(format!("{}: unsupported BITPIX {bp}", path.display()))),
    };
    let data_end = (w as u64)
        .checked_mul(h as u64)
        .and_then(|pixels| pixels.checked_mul(3 * bytes_per_sample))
        .and_then(|bytes| header.data_offset.checked_add(bytes))
        .ok_or_else(|| StageError::new(format!("{}: byte count overflow", path.display())))?;
    let file_len = std::fs::metadata(path)
        .map_err(|e| StageError::new(format!("cannot read metadata for {}: {e}", path.display())))?
        .len();
    if file_len < data_end {
        return Err(StageError::new(format!(
            "{}: truncated FITS data (need {data_end} bytes including the header, found {file_len})",
            path.display()
        )));
    }
    Ok(())
}

fn read_deconv_input(path: &Path) -> Result<(FitsHeader, Vec<f32>)> {
    let fits = read_fits(path)?;
    let img = fits.to_hwc()?;
    if img.iter().any(|value| !value.is_finite()) {
        return Err(StageError::new(format!("{}: input contains NaN or infinite pixels", path.display())));
    }
    Ok((fits.header, img))
}

pub fn run_deconv<F: FnMut(&str)>(
    src: &Path,
    dst: &Path,
    strength: f64,
    psf: Option<f64>,
    cpu: bool,
    sky: Option<(&Path, &Path)>,
    mut log: F,
) -> Result<()> {
    // Catch invalid sky files before loading the model or doing any target inference.
    // Decode the sky later so its input pixels do not occupy memory during the target pass.
    if let Some((sky_src, _)) = sky {
        preflight_deconv_sky(sky_src)?;
    }
    let (header, img) = read_deconv_input(src)?;
    let (w, h) = (header.width, header.height);
    if w.min(h) < DC_WIN / 2 {
        return Err(StageError::new(format!(
            "{}: the image is {w}x{h}; deconvolution needs at least {} pixels on each side",
            src.display(),
            DC_WIN / 2
        )));
    }

    let fwhm = match psf {
        Some(v) => {
            log(&format!("psf: star FWHM {v} px (given)"));
            v
        }
        None => {
            let t = Instant::now();
            let (f, _) = measure_fwhm(&img, w, h, &mut log)?;
            log(&format!("  (measured in {:.1}s)", t.elapsed().as_secs_f64()));
            f
        }
    };
    log(&format!(
        "strength {strength}; model inputs: psf {:.4}, strength {:.4}",
        psf_param(fwhm),
        strength as f32 * DC_STRENGTH_SCALE
    ));

    let model = fetch_deconv_model(&mut log)?;
    let predict_one =
        |input: &[f32], header: &FitsHeader, sess: &mut Session, log: &mut F| -> DeconvResult<Vec<f32>> {
            let t0 = Instant::now();
            let out = deconvolve_hwc(input, header.width, header.height, sess, strength, fwhm, &mut *log)?;
            log(&format!("deconvolution done in {:.1}s", t0.elapsed().as_secs_f64()));
            check_finite(&out, "deconv").map_err(DeconvError::Model)?;
            Ok(out)
        };

    type Prediction = (Vec<f32>, Option<(FitsHeader, Vec<f32>)>);
    let predict = |sess: &mut Session, log: &mut F| -> DeconvResult<Prediction> {
        let out = predict_one(&img, &header, sess, log)?;
        let sky_out = if let Some((sky_src, _)) = sky {
            let (sky_header, sky_img) = read_deconv_input(sky_src)?;
            log(&format!(
                "deconvolving {} (the sky version) with the same strength and PSF",
                sky_src.file_name().unwrap_or_default().to_string_lossy()
            ));
            let out = predict_one(&sky_img, &sky_header, sess, log)?;
            Some((sky_header, out))
        } else {
            None
        };
        Ok((out, sky_out))
    };

    #[cfg(all(target_os = "macos", not(feature = "cuda")))]
    let fast_prediction = if cpu {
        None
    } else {
        let attempt = (|| -> DeconvResult<Prediction> {
            let t0 = Instant::now();
            let (derived, created) =
                crate::models::cache_deconv_upsampling(&model).map_err(DeconvError::Model)?;
            if created {
                log(&format!("deconvolution: cached verified upsampling model ({:.1}s)", t0.elapsed().as_secs_f64()));
            }
            let t_load = Instant::now();
            let mut sess = build_fast_deconv_session(&derived)
                .map_err(|e| DeconvError::Model(StageError::new(format!("load upsampling model: {e}"))))?;
            log(&format!("deconvolution backend: CoreML (upsampling rewrite, load {:.1}s)", t_load.elapsed().as_secs_f64()));
            predict(&mut sess, &mut log)
        })();
        match attempt {
            Ok(prediction) => Some(prediction),
            Err(DeconvError::Stage(error)) => return Err(error),
            Err(DeconvError::Model(error)) => {
                log(&format!("deconvolution: using upstream model after upsampling rewrite failed: {error}"));
                None
            }
        }
    };
    #[cfg(not(all(target_os = "macos", not(feature = "cuda"))))]
    let fast_prediction = None;

    let ((out, sky_out), backend) = if let Some(prediction) = fast_prediction {
        (prediction, "CoreML")
    } else {
        let t_load = Instant::now();
        // Each 512×512 tile is a batch of three channels. The fixed dimension
        // keeps the full graph eligible for CoreML acceleration.
        let (mut sess, backend) = build_session(&model, cpu, false, Some(("batch_size", 3)), None)?;
        log(&format!(
            "deconvolution backend: {backend}{}  (load {:.1}s)",
            if cpu { " (--cpu)" } else { "" },
            t_load.elapsed().as_secs_f64()
        ));
        (predict(&mut sess, &mut log)?, backend)
    };

    let history = format!(
        "GraXpert object deconvolution {DECONV_VERSION} strength {strength} psf {fwhm:.2}px via ort {backend}"
    );
    write_hwc_f32_fits(dst, w, h, &out, Some(&header), &[history.clone()])?;
    if let (Some((_, sky_dst)), Some((header, pixels))) = (sky, sky_out) {
        write_hwc_f32_fits(sky_dst, header.width, header.height, &pixels, Some(&header), &[history])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_denoise_uses_a_single_tile_only_on_known_low_memory_hosts() {
        for gib in [4, 8] {
            assert_eq!(mac_denoise_batch(Some(gib << 30)), 1);
        }
        for memory in [None, Some(0), Some((8 << 30) + 1), Some(16 << 30)] {
            assert_eq!(mac_denoise_batch(memory), 8);
        }
    }

    #[test]
    fn denoise_final_tiles_fit_for_every_supported_stride() {
        for stride in 64..=224 {
            for size in [stride + 1, stride * 2, stride * 2 - 1, 1920] {
                let axis = tile_axis(size, DN_WIN, stride).unwrap();
                let last_start = (axis.tiles - 1) * stride;
                let off = (DN_WIN - stride) / 2;
                assert_eq!(last_start + DN_WIN, axis.padded, "size {size}, stride {stride}");
                assert!(off + size <= axis.padded);
            }
        }
        assert!(tile_axis(32, DN_WIN, 64).is_none());
        assert!(tile_axis(0, DN_WIN, 193).is_none());
    }

    #[test]
    fn odd_tile_overlap_repeats_the_trailing_edge() {
        let img: Vec<_> = (0..5 * 4 * 3).map(|i| i as f32).collect();
        let pt = pad_for_tiles(&img, 5, 4, 8, 5).unwrap();
        let pixel = |x, y| {
            let start = (y * pt.pad_w + x) * 3;
            &pt.data[start..start + 3]
        };
        assert_eq!(pt.off, 1);
        assert_eq!((pt.itw, pt.ith, pt.pad_w), (2, 1, 13));
        assert_eq!(pt.data.len(), 13 * 8 * 3);
        assert_eq!(pixel(0, 0), &img[..3]);
        assert_eq!(pixel(11, 6), &img[54..57]);
        assert_eq!(pixel(12, 7), &img[57..60]);
    }

    #[test]
    fn denoise_rejects_a_failed_tile_worker() {
        let err = with_denoise_tile_worker(
            Some(|| panic!("simulated tile worker panic")),
            || Ok(vec![0.5]),
        )
        .unwrap_err();
        assert_eq!(err.0, "denoise tile worker panicked");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_denoise_cpu_batch_matches_automatic_session() {
        assert_eq!(DN_CPU_BATCH, 1);
        assert_eq!(DN_DEFAULT_BATCH, if cfg!(feature = "cuda") { 8 } else { 1 });
    }

    #[test]
    fn zero_strength_bypasses_model_but_nonzero_sky_uses_prediction() {
        let dir = crate::paths::temp_beside(&std::env::temp_dir().join("denoise-zero"));
        std::fs::create_dir(&dir).unwrap();
        let (src, dst, sky) = (dir.join("input.fit"), dir.join("target.fit"), dir.join("sky.fit"));
        let path = dir.join(".denoise-prediction.bin");
        let (w, h) = (128, 129);
        let input = [-0.5, 0.5, 1.5].repeat(w * h);
        let mut header = FitsHeader::default();
        header.set_str("ROWORDER", "TOP-DOWN");
        write_hwc_f32_fits(&src, w, h, &input, Some(&header), &[]).unwrap();
        let key = denoise_prediction_key(&input, w, h, 192, true);
        write_denoise_prediction(&path, &key, &vec![0.25; input.len()], "CPU").unwrap();
        let original = std::fs::read(&path).unwrap();
        let mut messages = Vec::new();
        run_denoise(&src, &dst, 0., 192, true, None, false, |m| messages.push(m.to_owned())).unwrap();
        assert!(messages.iter().any(|s| s.contains("skipped inference")));
        let output = read_fits(&dst).unwrap();
        assert!(output.header.is_top_down());
        assert!(output.to_hwc().unwrap() == [0., 0.5, 1.].repeat(w * h));
        assert!(std::fs::read(&path).unwrap() == original);
        messages.clear();
        run_denoise(&src, &dst, 0., 192, true, Some((&sky, 0.5)), true, |m| messages.push(m.into())).unwrap();
        assert!(messages.iter().any(|s| s.contains("reused CPU")));
        assert!(read_fits(&dst).unwrap().data == output.data);
        assert!(read_fits(&sky).unwrap().to_hwc().unwrap() == [0., 0.375, 0.875].repeat(w * h));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn denoise_prediction_cache_checks_input_and_settings() {
        let path = crate::paths::temp_beside(&std::env::temp_dir().join("denoise-prediction"));
        let input = [0.0, 0.1, 0.2];
        let prediction = [0.01, 0.1, 0.19];
        let key = denoise_prediction_key(&input, 1, 1, 192, false);
        write_denoise_prediction(&path, &key, &prediction, "CoreML").unwrap();
        assert_eq!(
            read_denoise_prediction(&path, &key, 3).unwrap(),
            (prediction.to_vec(), "CoreML")
        );
        let other_stride = denoise_prediction_key(&input, 1, 1, 208, false);
        assert!(read_denoise_prediction(&path, &other_stride, 3).is_none());
        let other_input = denoise_prediction_key(&prediction, 1, 1, 192, false);
        assert!(read_denoise_prediction(&path, &other_input, 3).is_none());
        assert!(read_denoise_prediction(&path, &key, 2).is_none());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn denoise_prediction_cache_rejects_corruption_and_legacy_files() {
        let path = crate::paths::temp_beside(&std::env::temp_dir().join("denoise-prediction"));
        let prediction = [0.01, 0.1, 0.19];
        let key = denoise_prediction_key(&prediction, 1, 1, 193, true);
        write_denoise_prediction(&path, &key, &prediction, "CPU").unwrap();
        let saved = std::fs::read(&path).unwrap();

        let mut corrupt = saved.clone();
        corrupt[DN_PREDICTION_HEADER_LEN..DN_PREDICTION_HEADER_LEN + 4]
            .copy_from_slice(&0.75_f32.to_ne_bytes());
        std::fs::write(&path, &corrupt).unwrap();
        assert!(read_denoise_prediction(&path, &key, 3).is_none());

        let mut corrupt = saved.clone();
        corrupt[DN_PREDICTION_HEADER_LEN - 1] = 1;
        std::fs::write(&path, &corrupt).unwrap();
        assert!(read_denoise_prediction(&path, &key, 3).is_none());

        std::fs::write(&path, &saved[..saved.len() - 1]).unwrap();
        assert!(read_denoise_prediction(&path, &key, 3).is_none());

        let mut old = key.to_vec();
        old.push(0);
        old.extend_from_slice(bytemuck::cast_slice(&prediction));
        std::fs::write(&path, &old).unwrap();
        assert!(read_denoise_prediction(&path, &key, 3).is_none());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn deconv_rejects_a_truncated_sky_before_inference() {
        let dir = crate::paths::temp_beside(&std::env::temp_dir().join("deconv-truncated-sky"));
        std::fs::create_dir(&dir).unwrap();
        let src = dir.join("target.fits");
        let sky_src = dir.join("sky.fits");
        let dst = dir.join("target-out.fits");
        let sky_dst = dir.join("sky-out.fits");
        let size = DC_WIN / 2;
        let img = vec![0.125_f32; size * size * 3];
        for path in [&src, &sky_src] {
            write_hwc_f32_fits(path, size, size, &img, None, &[]).unwrap();
        }
        preflight_deconv_sky(&sky_src).unwrap();
        let header = read_header(&sky_src).unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&sky_src)
            .unwrap()
            .set_len(header.data_offset + (img.len() * 4) as u64 - 1)
            .unwrap();

        let mut logs = Vec::new();
        let error = run_deconv(&src, &dst, 0.5, Some(3.2), false, Some((&sky_src, &sky_dst)), |msg| {
            logs.push(msg.to_owned());
        })
        .unwrap_err();
        assert!(error.0.contains("sky.fits: truncated FITS data"), "{error}");
        assert!(logs.is_empty(), "{logs:?}");
        assert!(!dst.exists());
        assert!(!sky_dst.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}

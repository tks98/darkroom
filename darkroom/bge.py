"""Direct GraXpert AI background extraction (BGE) via onnxruntime (no GraXpert CLI at runtime).

Reimplements GraXpert 3.1's AI background extraction (GPL-3, graxpert/background_extraction.py):

1. Downscale the linear H x W x 3 image to 240 x 240 (bilinear) and edge-pad 8 px on each
   side to 256 x 256.
2. Normalise each channel by its median and MAD (``(x - median) / mad * 0.04``, clipped to
   ``[-1, 1]``).
3. Run GraXpert's BGE AI model (1.0.1, ``model.onnx``) once on ``1 x 256 x 256 x 3`` via
   onnxruntime (CoreML on macOS, CUDA where available, or CPU).
4. Un-normalise, blur with ``sigma = smoothing * 20`` (when ``smoothing > 0``), unpad to
   240 x 240, blur with ``sigma = 3.0`` and upscale back to ``H x W`` (bilinear).
5. Subtract the background while keeping its overall mean (``clip(img - bg + mean(bg), 0, 1)``).

Unlike shelling out to the GraXpert binary (which pays PyInstaller + Tkinter startup on every
run and needs X11 libraries on Linux), this runs the single 256 x 256 inference in-process in
a fraction of a second. The model itself (CC BY-NC-SA 4.0) is never shipped with darkroom.
"""
from __future__ import annotations

import time
from pathlib import Path

import numpy as np

from . import tools
from .denoise import MIN_MAD, check_finite, providers, write_fits_atomic

MODEL_SIZE = 256
PADDING = 8
INNER_SIZE = MODEL_SIZE - 2 * PADDING       # 240
POST_SIGMA = 3.0


def bilinear_resize(image: np.ndarray, out_h: int, out_w: int) -> np.ndarray:
    """Separable bilinear resize of an H x W x C float32 array, matching OpenCV's
    ``cv2.resize(..., INTER_LINEAR)`` pixel-centre coordinate mapping."""
    in_h, in_w, c = image.shape
    if (in_h, in_w) == (out_h, out_w):
        return image.astype(np.float32, copy=True)

    def _interp_1d(arr: np.ndarray, in_len: int, out_len: int, axis: int) -> np.ndarray:
        coords = (np.arange(out_len, dtype=np.float64) + 0.5) * (in_len / out_len) - 0.5
        coords = np.clip(coords, 0.0, in_len - 1.0)
        lo = np.floor(coords).astype(np.intp)
        hi = np.minimum(lo + 1, in_len - 1)
        w = (coords - lo).astype(np.float32)
        if axis == 0:
            w = w[:, None, None]
            return arr[lo] * (1.0 - w) + arr[hi] * w
        w = w[None, :, None]
        return arr[:, lo] * (1.0 - w) + arr[:, hi] * w

    tmp = _interp_1d(image.astype(np.float32, copy=False), in_h, out_h, axis=0)
    return _interp_1d(tmp, in_w, out_w, axis=1).astype(np.float32, copy=False)


def gaussian_blur(image: np.ndarray, sigma: float) -> np.ndarray:
    """Gaussian blur matching OpenCV's ``cv2.GaussianBlur`` with GraXpert's kernel size
    (``truncate = 4.0``, odd kernel, ``BORDER_REFLECT_101`` == SciPy ``mode='mirror'``)."""
    if sigma <= 0:
        return image
    from scipy.ndimage import gaussian_filter
    k = round(sigma * 4.0)
    if k % 2 == 0:
        k -= 1
    if k <= 1:
        return image
    return gaussian_filter(image.astype(np.float32, copy=False), sigma=(sigma, sigma, 0.0),
                           mode="mirror", radius=k // 2).astype(np.float32, copy=False)


def extract_background(image: np.ndarray, session, smoothing: float = 0.1,
                       log=print) -> tuple[np.ndarray, np.ndarray]:
    """Run GraXpert's AI BGE on an H x W x 3 float32 image in [0, 1].
    Returns ``(corrected, background)`` as H x W x 3 float32 arrays."""
    image = np.asarray(image, dtype=np.float32)
    if image.ndim != 3 or image.shape[2] != 3:
        raise ValueError(f"bge: expected an H x W x 3 RGB image, got shape {image.shape}")
    H, W, _ = image.shape

    shrunk = bilinear_resize(image, INNER_SIZE, INNER_SIZE)
    padded = np.pad(shrunk, ((PADDING, PADDING), (PADDING, PADDING), (0, 0)), mode="edge")

    median = np.median(padded, axis=(0, 1)).astype(np.float32)
    mad = np.median(np.abs(padded - median), axis=(0, 1)).astype(np.float32)
    for c in np.flatnonzero(np.isfinite(mad) & ~(mad > 0)):
        mad[c] = MIN_MAD
        log(f"bge: WARNING: more than half of channel {c} is at one level ({median[c]:.6g}); "
            "using minimum spread")

    normed = np.clip((padded - median) / mad * 0.04, -1.0, 1.0).astype(np.float32)
    bg_small = session.run(None, {"gen_input_image": normed[None]})[0][0].astype(np.float32)
    bg_small = bg_small / 0.04 * mad + median

    if smoothing > 0:
        bg_small = gaussian_blur(bg_small, smoothing * 20.0)
    bg_small = bg_small[PADDING:-PADDING, PADDING:-PADDING, :]
    bg_small = gaussian_blur(bg_small, POST_SIGMA)
    bg = bilinear_resize(bg_small, H, W)

    mean = float(np.mean(bg))
    corrected = image - bg + mean
    corrected = np.where(np.isfinite(corrected), np.clip(corrected, 0.0, 1.0), corrected).astype(np.float32)
    return corrected, bg.astype(np.float32)


def bge_providers(cpu: bool, available: list[str]) -> tuple[list, str]:
    """Select ONNX Runtime execution providers for single-pass 256x256 BGE.

    CoreML spends ~1.8s compiling an MLProgram for one 256x256 inference, whereas
    CPU loads in ~0.06s and finishes faster with 1-ULP identical output, so macOS
    defaults to CPU while CUDA/DirectML still accelerate when available.
    """
    if cpu:
        return ["CPUExecutionProvider"], "CPU"
    filtered = [p for p in available if p != "CoreMLExecutionProvider"]
    return providers(False, filtered)


def run(src: Path, dst: Path, bg_dst: Path, smoothing: float = 0.1, cpu: bool = False,
        log_path: Path | None = None, log=print) -> None:
    """Direct AI BGE on ``src``, writing ``dst`` (``bge.fits``) and ``bg_dst``
    (``bge_background.fits``)."""
    import onnxruntime as ort
    from astropy.io import fits

    from . import models
    model = tools.bge_model()
    if not model.is_file():
        log(f"BGE model not found at {model}; fetching it with GraXpert "
            "(the same as `darkroom fetch-models --bge`)")
        models.fetch_bge_model(log_path, log)
    tools.require_file(model, "GraXpert BGE model (set DARKROOM_BGE_MODEL)")

    with fits.open(src) as hdul:
        hdr, data = hdul[0].header.copy(), hdul[0].data
    if data is None:
        raise tools.StageError(f"{src}: no image data")
    if data.dtype.kind in "ui":
        data = data.astype(np.float32) / 65535.0
    else:
        data = data.astype(np.float32)
    if not (data.ndim == 3 and data.shape[0] == 3):
        raise tools.StageError(f"{src}: expected a 3-channel Siril/GraXpert FITS, got shape {data.shape}")
    img = np.ascontiguousarray(np.moveaxis(data, 0, -1))
    del data

    prov, backend = bge_providers(cpu, ort.get_available_providers())
    log(f"bge backend: {backend}" + (" (--cpu)" if cpu else ""))
    t = time.time()
    sess = ort.InferenceSession(str(model), providers=prov)
    log(f"providers: {sess.get_providers()}  (load {time.time() - t:.2f}s)")

    t = time.time()
    corrected, bg = extract_background(img, sess, smoothing=smoothing, log=log)
    log(f"bge done in {time.time() - t:.2f}s (model {models.BGE_VERSION}, smoothing {smoothing:g})")
    check_finite(corrected, "bge")
    check_finite(bg, "bge")

    h_out = hdr.copy()
    h_out["HISTORY"] = (f"GraXpert BGE {models.BGE_VERSION} smoothing {smoothing:g} "
                        f"via onnxruntime {ort.__version__} {backend}")
    write_fits_atomic(fits.PrimaryHDU(np.moveaxis(corrected, -1, 0), header=h_out), dst)

    h_bg = hdr.copy()
    h_bg["HISTORY"] = f"GraXpert BGE {models.BGE_VERSION} background model smoothing {smoothing:g}"
    write_fits_atomic(fits.PrimaryHDU(np.moveaxis(bg, -1, 0), header=h_bg), bg_dst)

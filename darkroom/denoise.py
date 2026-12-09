"""GraXpert AI denoise on the GPU (CoreML on macOS, CUDA where onnxruntime has it) or the CPU.

GraXpert 3.1.0rc2's bundled onnxruntime can't compile the denoise model for
CoreML on macOS 27, so this reimplements GraXpert's denoise() (GPL-3,
graxpert/denoising.py) with a fixed-batch copy of the same model (3.0.2).

The fixed-batch copy is built once with
``onnxruntime.tools.make_dynamic_shape_fixed --dim_param batch_size --dim_value 8``
into $DARKROOM_CACHE and reused afterwards.
"""
from __future__ import annotations

import os
import sys
import tempfile
import time
from pathlib import Path

import numpy as np

from . import tools

BATCH, WIN, STRIDE, THR = 8, 256, 128, 10.0        # THR = model_threshold for 2.x/3.x models


def pad_for_tiles(image, win: int, stride: int):
    """GraXpert's tile layout (denoising.py and deconvolution.py use the same one): extend the
    H x W x C image at the bottom and right to a whole number of strides, one stride past
    the edge, by repeating its last rows and columns, then by (win - stride) / 2 on every side.
    Returns (padded image, tiles down, tiles across, offset). Tile (i, j) is
    ``padded[stride*i : stride*i + win, stride*j : stride*j + win]``; its centre
    ``[off : off + stride]`` belongs at ``padded[stride*i + off : stride*(i + 1) + off]``, and
    ``padded[off : H + off, off : W + off]`` is the image."""
    H, W = image.shape[:2]
    off = (win - stride) // 2
    ith, itw = H // stride + 1, W // stride + 1
    dh, dw = ith * stride - H, itw * stride - W
    if dh > H or dw > W or off > H + dh or off > W + dw:
        raise ValueError(f"image {W}x{H} is too small for {win}-pixel tiles")
    image = np.concatenate((image, image[H - dh:]), axis=0)
    image = np.concatenate((image, image[:, W - dw:]), axis=1)
    h, w = image.shape[:2]
    image = np.concatenate((image[:off], image, image[h - off:]), axis=0)
    image = np.concatenate((image[:, :off], image, image[:, w - off:]), axis=1)
    return image, ith, itw, off


MIN_MAD = 1e-6       # spread used for a channel whose MAD is 0 (more than half its pixels at one level)


def robust_spread(sample, log=print):
    """Per-channel median and MAD of an H x W x C sample, as GraXpert normalises the tiles.
    A MAD of 0 (more than half the pixels at one level, such as the empty corners of a mosaic
    canvas) would divide by zero; such a channel gets MIN_MAD. Its pixels at that level then
    stay as they are and the others are far above the model's threshold, so denoise leaves
    that channel practically unchanged instead of writing NaN."""
    median = np.median(sample, axis=(0, 1))
    mad = np.median(np.abs(sample - median), axis=(0, 1))
    for c in np.flatnonzero(np.isfinite(mad) & ~(mad > 0)):
        mad[c] = MIN_MAD
        log(f"denoise: WARNING: more than half of channel {c} is at one level ({median[c]:.6g}); "
            "it is left practically as it is")
    return median, mad


def denoise(image, session, strength, log=print):
    """image: H x W x 3 float32 in [0,1]. Mirrors GraXpert's tiling/normalization."""
    return denoise_strengths(image, session, (strength,), log)[0]


def denoise_strengths(image, session, strengths, log=print) -> list:
    """denoise() at each of ``strengths``, running the model once: the strength only sets how
    much of the model's output is mixed back with the original."""
    original = image
    median, mad = robust_spread(image[::4, ::4, :], log)

    H, W, _ = image.shape
    padded, ith, itw, off = pad_for_tiles(image, WIN, STRIDE)
    output = np.empty_like(padded)

    n = ith * itw
    t0 = time.time()
    for b in range(0, n, BATCH):
        idx = list(range(b, min(b + BATCH, n)))
        tiles, raw = [], []
        for k in idx:
            i, j = k % ith, k // ith
            t = (padded[STRIDE * i:STRIDE * i + WIN, STRIDE * j:STRIDE * j + WIN] - median) / mad * 0.04
            raw.append(t)
            tiles.append(np.clip(t, -THR, THR))
        batch = np.zeros((BATCH, WIN, WIN, 3), np.float32)
        batch[:len(tiles)] = tiles
        res = session.run(None, {"gen_input_image": batch})[0]
        for m, k in enumerate(idx):
            i, j = k % ith, k // ith
            inside = (raw[m] > -THR) & (raw[m] < THR)
            t = np.where(inside, res[m], raw[m]) / 0.04 * mad + median
            output[STRIDE * i + off:STRIDE * (i + 1) + off, STRIDE * j + off:STRIDE * (j + 1) + off] = \
                t[off:off + STRIDE, off:off + STRIDE]
        if (b // BATCH) % 50 == 0:
            log(f"  {min(b + BATCH, n)}/{n} tiles  {time.time() - t0:.1f}s")
    output = output[off:H + off, off:W + off]

    hi_thr = THR / 0.04 * mad + median
    lo_thr = -THR / 0.04 * mad + median
    blend = np.where((original > lo_thr) & (original < hi_thr), output, original)
    results = []
    for strength in strengths:
        val = (blend * strength + original * (1 - strength)).astype(np.float32)
        results.append(np.where(np.isfinite(val), np.clip(val, 0, 1), val).astype(np.float32))
    return results


def check_finite(out, stage: str) -> None:
    """Fail clearly instead of writing NaN or infinite pixels for the next stage."""
    bad = int(np.count_nonzero(~np.isfinite(out)))
    if bad:
        raise tools.StageError(f"{stage}: the result has {bad} NaN or infinite value(s) "
                               f"({bad / out.size:.1%}); nothing was written")


def write_fits_atomic(hdu, path: Path) -> None:
    """Write a FITS HDU through a unique temporary file in the same directory, then rename."""
    path = Path(path)
    fd, tmp_name = tempfile.mkstemp(dir=path.parent, prefix=path.name + ".", suffix=".tmp")
    os.close(fd)
    tmp = Path(tmp_name)
    try:
        hdu.writeto(tmp, overwrite=True)
        os.replace(tmp, path)
    finally:
        tmp.unlink(missing_ok=True)


def fixed_batch_model(log_path: Path, log=print) -> Path:
    """Return the batch-8 copy of the GraXpert model, building it in the cache on first use."""
    from . import models
    src = tools.require_file(tools.graxpert_model(), "GraXpert denoise model (set DARKROOM_GRAXPERT_MODEL)")
    dst = models.fixed_batch_path()
    if dst.is_file():
        return dst
    dst.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(dir=dst.parent, prefix=dst.name + ".", suffix=".tmp")
    os.close(fd)
    tmp = Path(tmp_name)
    tmp.unlink(missing_ok=True)             # onnxruntime writes to this path itself
    log(f"building fixed-batch model {dst} from {src} (one-off)")
    try:
        tools.run_tool([sys.executable, "-m", "onnxruntime.tools.make_dynamic_shape_fixed",
                        "--dim_param", "batch_size", "--dim_value", str(BATCH), str(src), str(tmp)], log_path)
        if not tmp.is_file():
            raise tools.StageError(f"make_dynamic_shape_fixed produced no output; see {log_path}")
        os.replace(tmp, dst)
        stamp = models._fixed_batch_stamp(dst)
        sfd, stmp_name = tempfile.mkstemp(dir=dst.parent, prefix=stamp.name + ".", suffix=".tmp")
        try:
            with os.fdopen(sfd, "w", encoding="utf-8") as sf:
                sf.write(models.sha256(src) + "\n")
            os.replace(stmp_name, stamp)
        finally:
            Path(stmp_name).unlink(missing_ok=True)
    finally:
        tmp.unlink(missing_ok=True)
    return dst


COREML = ("CoreMLExecutionProvider", {"ModelFormat": "MLProgram", "MLComputeUnits": "ALL"})


def providers(cpu: bool, available, system: str | None = None) -> tuple[list, str]:
    """(onnxruntime provider list, backend label). CoreML on macOS when onnxruntime has it,
    else CUDA when it has that, else the CPU; ``cpu`` forces the CPU."""
    system = sys.platform if system is None else system
    available = set(available)
    if cpu:
        return ["CPUExecutionProvider"], "CPU"
    if system == "darwin" and "CoreMLExecutionProvider" in available:
        return [COREML, "CPUExecutionProvider"], "CoreML"
    if "CUDAExecutionProvider" in available:
        return ["CUDAExecutionProvider", "CPUExecutionProvider"], "CUDA"
    return ["CPUExecutionProvider"], "CPU"


def run(src: Path, dst: Path, strength: float, cpu: bool, log_path: Path, log=print,
        sky: tuple[Path, float] | None = None) -> None:
    """Denoise ``src`` into ``dst``. ``sky`` = (path, strength): also write a second version at
    that strength, from the same model run ([denoise] sky_strength)."""
    import onnxruntime as ort
    from astropy.io import fits

    if not tools.graxpert_model().is_file():
        from . import models
        log(f"denoise model not found at {tools.graxpert_model()}; fetching it with GraXpert "
            "(the same as `darkroom fetch-models`)")
        models.fetch_denoise_model(log_path, log)
    from . import models
    models.verify_denoise_model(log=log)
    model = fixed_batch_model(log_path, log)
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
    if min(img.shape[:2]) < STRIDE // 2:
        raise tools.StageError(f"{src}: the image is {img.shape[1]}x{img.shape[0]}; denoise needs at "
                               f"least {STRIDE // 2} pixels on each side")

    prov, backend = providers(cpu, ort.get_available_providers())
    log(f"denoise backend: {backend}" + (" (--cpu)" if cpu else "")
        + ("" if cpu or backend != "CPU" else " (onnxruntime has no CoreML or CUDA provider here; this is slow)"))
    t = time.time()
    sess = ort.InferenceSession(str(model), providers=prov)
    log(f"providers: {sess.get_providers()}  (load {time.time() - t:.1f}s)")

    t = time.time()
    jobs = [(dst, strength)] + ([sky] if sky else [])
    outs = denoise_strengths(img, sess, [k for _, k in jobs], log)
    log(f"denoise done in {time.time() - t:.1f}s")
    for out in outs:
        check_finite(out, "denoise")
    for (path, k), out in zip(jobs, outs):
        h = hdr.copy()
        h["HISTORY"] = f"GraXpert denoise {models.MODEL_VERSION} strength {k} via onnxruntime {ort.__version__} {backend}"
        write_fits_atomic(fits.PrimaryHDU(np.moveaxis(out, -1, 0), header=h), path)
        if sky:
            log(f"wrote {Path(path).name} (strength {k:g})")

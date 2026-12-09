#!/usr/bin/env python3
"""Benchmark & quality comparison harness for Direct ONNX BGE and Rust/Metal stacking.

Designed to answer two questions on a real dataset (e.g. M31):
  1. ``bge``:   How much faster is direct ONNX BGE vs GraXpert CLI, and how close
                are the pixels and sky flatness?
  2. ``stack``: How much faster is ``rust/darkroom-stack`` (Apple Metal GPU & Rayon
                CPU, 0 B temp disk) vs Siril ``stack``, and how do sky noise, star
                FWHM/roundness, target SNR, and visual quality compare?

Examples
--------
Compare Direct ONNX BGE against GraXpert CLI on an existing ``stack.fit``::

    python benchmarks/bench_m31.py bge \\
        --input /path/to/m31-work/stack.fit \\
        --out-dir /tmp/bench-m31-bge \\
        --png /tmp/bench-m31-bge/bge_compare.png

Benchmark Rust/Metal stacker against an existing Siril ``stack.fit`` (or add
``--run-siril`` to also time Siril from scratch)::

    python benchmarks/bench_m31.py stack \\
        --subs /path/to/m31-subs \\
        --dark /path/to/master_dark.fit \\
        --siril-stack /path/to/m31-work/stack.fit \\
        --out-dir /tmp/bench-m31-stack \\
        --png /tmp/bench-m31-stack/stack_compare.png
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time
from pathlib import Path
from typing import Any

import numpy as np
from astropy.io import fits
from PIL import Image
from scipy.ndimage import maximum_filter, shift as nd_shift

# Allow running directly as `python benchmarks/bench_m31.py` from repo root
_REPO_ROOT = Path(__file__).resolve().parent.parent
if str(_REPO_ROOT) not in sys.path:
    sys.path.insert(0, str(_REPO_ROOT))

from darkroom import bge as direct_bge, tools  # noqa: E402

DEFAULT_RUST_BIN = (
    _REPO_ROOT / "rust" / "darkroom-stack" / "target" / "release" / "darkroom-stack"
)


# ---------------------------------------------------------------------------
# FITS I/O and image quality metrics
# ---------------------------------------------------------------------------

def load_rgb_fits(path: Path) -> np.ndarray:
    """Load a 2D or 3D FITS image as float32 HxWx3 in roughly [0, 1]."""
    with fits.open(path) as hdul:
        data = np.asarray(hdul[0].data, dtype=np.float32)
    if data.ndim == 2:
        data = np.stack([data, data, data], axis=-1)
    elif data.ndim == 3 and data.shape[0] in (1, 3, 4):
        data = np.moveaxis(data[:3], 0, -1)
    elif data.ndim == 3 and data.shape[-1] in (1, 3, 4):
        data = data[..., :3]
    else:
        raise ValueError(f"{path}: unsupported FITS shape {data.shape}")
    if data.shape[-1] == 1:
        data = np.repeat(data, 3, axis=-1)
    # Normalize integer-range FITS (e.g. 16-bit) if max > 2.0
    mx = float(np.nanmax(data)) if data.size else 0.0
    if mx > 2.0:
        data = data / 65535.0
    return np.nan_to_num(data, nan=0.0, posinf=1.0, neginf=0.0).astype(np.float32, copy=False)


def sky_flatness(rgb: np.ndarray, grid: int = 8) -> float:
    """Standard deviation of sky medians across a grid x grid tiling (lower = flatter)."""
    h, w, _ = rgb.shape
    lum = 0.2126 * rgb[..., 0] + 0.7152 * rgb[..., 1] + 0.0722 * rgb[..., 2]
    meds = []
    for gy in range(grid):
        y0 = gy * h // grid
        y1 = (gy + 1) * h // grid
        for gx in range(grid):
            x0 = gx * w // grid
            x1 = (gx + 1) * w // grid
            tile = lum[y0:y1, x0:x1]
            # Use 30th percentile of each tile to stay off bright target cores/stars
            meds.append(float(np.percentile(tile, 30)))
    return float(np.std(meds))


def measure_stack_quality(rgb: np.ndarray, max_stars: int = 150) -> dict[str, Any]:
    """Compute scale-invariant sky noise, target SNR, and star FWHM/roundness metrics."""
    h, w, _ = rgb.shape
    lum = (0.2126 * rgb[..., 0] + 0.7152 * rgb[..., 1] + 0.0722 * rgb[..., 2]).astype(
        np.float64
    )
    # Ignore any exact-zero border pixels (e.g. rotated max/cog framing edges)
    valid = lum > 0.0
    sample = lum[valid] if np.any(valid) else lum.ravel()
    p70 = float(np.percentile(sample, 70))
    sky_vals = sample[sample <= p70]
    sky_med = float(np.median(sky_vals)) if sky_vals.size else 0.0
    sky_mad = float(1.4826 * np.median(np.abs(sky_vals - sky_med))) if sky_vals.size else 0.0
    p995 = float(np.percentile(sample, 99.5))
    dyn = max(p995 - sky_med, 1e-12)
    norm_noise = sky_mad / dyn
    target_snr = dyn / max(sky_mad, 1e-12)

    ch_meds = []
    ch_mads = []
    for c in range(3):
        plane = rgb[..., c]
        s = plane[valid] if np.any(valid) else plane.ravel()
        c_p70 = float(np.percentile(s, 70))
        cs = s[s <= c_p70]
        cm = float(np.median(cs)) if cs.size else 0.0
        cd = float(1.4826 * np.median(np.abs(cs - cm))) if cs.size else 0.0
        ch_meds.append(cm)
        ch_mads.append(cd)

    # Detect isolated unsaturated stars for FWHM & roundness measurement
    thresh = sky_med + max(12.0 * sky_mad, 1e-5)
    local_max = maximum_filter(lum, size=9)
    border = 10
    mask = (lum == local_max) & (lum > thresh) & (lum < 0.92)
    mask[:border, :] = False
    mask[-border:, :] = False
    mask[:, :border] = False
    mask[:, -border:] = False
    ys, xs = np.nonzero(mask)
    if ys.size > 0:
        order = np.argsort(lum[ys, xs])[::-1]
        ys, xs = ys[order], xs[order]

    fwhms: list[float] = []
    rounds: list[float] = []
    r_win = 6
    yy_grid, xx_grid = np.mgrid[-r_win : r_win + 1, -r_win : r_win + 1]
    for y, x in zip(ys, xs):
        if len(fwhms) >= max_stars:
            break
        patch = lum[y - r_win : y + r_win + 1, x - r_win : x + r_win + 1]
        # Local annulus sky estimate from perimeter of patch
        ring = np.concatenate([patch[0, :], patch[-1, :], patch[1:-1, 0], patch[1:-1, -1]])
        bg = float(np.median(ring))
        w_img = np.clip(patch - bg, 0.0, None)
        peak = float(w_img[r_win, r_win])
        if peak <= 5.0 * max(sky_mad, 1e-6):
            continue
        # Only integrate above 15% of peak so nearby background doesn't bias 2nd moments
        core = np.where(w_img >= 0.15 * peak, w_img, 0.0)
        flux = float(core.sum())
        if flux <= 0.0:
            continue
        cx = float((core * xx_grid).sum() / flux)
        cy = float((core * yy_grid).sum() / flux)
        if abs(cx) > 2.0 or abs(cy) > 2.0:
            continue
        dx = xx_grid - cx
        dy = yy_grid - cy
        mxx = float((core * dx * dx).sum() / flux)
        myy = float((core * dy * dy).sum() / flux)
        mxy = float((core * dx * dy).sum() / flux)
        tr = mxx + myy
        disc = max(0.0, (mxx - myy) ** 2 + 4.0 * mxy * mxy)
        lam1 = 0.5 * (tr + np.sqrt(disc))
        lam2 = 0.5 * (tr - np.sqrt(disc))
        if lam1 <= 0.05 or lam2 <= 0.05:
            continue
        # Empirical correction for 15%-thresholded Gaussian second moment -> FWHM
        fwhm = float(2.3548 * np.sqrt(0.5 * (lam1 + lam2)) / 0.87)
        rnd = float(np.sqrt(lam2 / lam1))
        if 1.0 <= fwhm <= 15.0 and 0.2 <= rnd <= 1.0:
            fwhms.append(fwhm)
            rounds.append(rnd)

    return {
        "width": w,
        "height": h,
        "sky_median": sky_med,
        "sky_mad_sigma": sky_mad,
        "p995": p995,
        "norm_noise": norm_noise,
        "target_snr": target_snr,
        "sky_flatness": sky_flatness(rgb),
        "rgb_median": ch_meds,
        "rgb_mad_sigma": ch_mads,
        "stars_measured": len(fwhms),
        "median_fwhm_px": float(np.median(fwhms)) if fwhms else float("nan"),
        "median_roundness": float(np.median(rounds)) if rounds else float("nan"),
    }


def _phase_correlate_shift(ref: np.ndarray, mov: np.ndarray) -> tuple[float, float]:
    """Sub-pixel translation (dy, dx) to shift ``mov`` onto ``ref`` via FFT phase correlation."""
    h = min(ref.shape[0], mov.shape[0])
    w = min(ref.shape[1], mov.shape[1])
    # Center crop up to 1024x1024 for speed and edge cleanliness
    ch = min(h, 1024)
    cw = min(w, 1024)
    r = ref[(ref.shape[0] - ch) // 2 : (ref.shape[0] + ch) // 2,
            (ref.shape[1] - cw) // 2 : (ref.shape[1] + cw) // 2].astype(np.float64)
    m = mov[(mov.shape[0] - ch) // 2 : (mov.shape[0] + ch) // 2,
            (mov.shape[1] - cw) // 2 : (mov.shape[1] + cw) // 2].astype(np.float64)
    r = r - np.median(r)
    m = m - np.median(m)
    win = np.outer(np.hanning(ch), np.hanning(cw))
    fr = np.fft.rfft2(r * win)
    fm = np.fft.rfft2(m * win)
    cps = fr * np.conj(fm)
    cps /= np.maximum(np.abs(cps), 1e-12)
    corr = np.fft.irfft2(cps, s=(ch, cw))
    py, px = np.unravel_index(np.argmax(corr), corr.shape)

    # Quadratic sub-pixel refinement around peak
    def _subpix(arr_1d: np.ndarray) -> float:
        denom = arr_1d[0] - 2.0 * arr_1d[1] + arr_1d[2]
        if abs(denom) < 1e-12:
            return 0.0
        return float(np.clip(0.5 * (arr_1d[0] - arr_1d[2]) / denom, -0.5, 0.5))

    dy_sub = _subpix(np.array([corr[(py - 1) % ch, px], corr[py, px], corr[(py + 1) % ch, px]]))
    dx_sub = _subpix(np.array([corr[py, (px - 1) % cw], corr[py, px], corr[py, (px + 1) % cw]]))
    dy = float(py - ch if py > ch // 2 else py) + dy_sub
    dx = float(px - cw if px > cw // 2 else px) + dx_sub
    return dy, dx


def compare_images(ref: np.ndarray, test: np.ndarray, align: bool = False) -> dict[str, float]:
    """Compare two RGB images (optionally aligning slight canvas offsets first)."""
    h = min(ref.shape[0], test.shape[0])
    w = min(ref.shape[1], test.shape[1])
    # Center-crop both to shared overlap if dimensions differ (e.g. slightly different min framing)
    r = ref[(ref.shape[0] - h) // 2 : (ref.shape[0] + h) // 2,
            (ref.shape[1] - w) // 2 : (ref.shape[1] + w) // 2]
    t = test[(test.shape[0] - h) // 2 : (test.shape[0] + h) // 2,
             (test.shape[1] - w) // 2 : (test.shape[1] + w) // 2]

    dy, dx = 0.0, 0.0
    if align:
        rl = 0.2126 * r[..., 0] + 0.7152 * r[..., 1] + 0.0722 * r[..., 2]
        tl = 0.2126 * t[..., 0] + 0.7152 * t[..., 1] + 0.0722 * t[..., 2]
        dy, dx = _phase_correlate_shift(rl, tl)
        if abs(dy) < h * 0.25 and abs(dx) < w * 0.25 and (abs(dy) > 0.01 or abs(dx) > 0.01):
            t = np.stack(
                [nd_shift(t[..., c], shift=(dy, dx), order=3, mode="nearest") for c in range(3)],
                axis=-1,
            )
            pad_y = int(np.ceil(abs(dy))) + 4
            pad_x = int(np.ceil(abs(dx))) + 4
            if h > 2 * pad_y + 16 and w > 2 * pad_x + 16:
                r = r[pad_y : h - pad_y, pad_x : w - pad_x]
                t = t[pad_y : h - pad_y, pad_x : w - pad_x]

    diff = np.abs(r.astype(np.float64) - t.astype(np.float64))
    max_diff = float(diff.max())
    rms_diff = float(np.sqrt(np.mean(diff * diff)))
    p999_diff = float(np.percentile(diff, 99.9))

    # Linear-matched (median + MAD scale) RMS and Pearson correlation
    rf = r.astype(np.float64).ravel()
    tf = t.astype(np.float64).ravel()
    rm, tm = float(np.median(rf)), float(np.median(tf))
    rs = float(1.4826 * np.median(np.abs(rf - rm)))
    ts = float(1.4826 * np.median(np.abs(tf - tm)))
    scale = rs / max(ts, 1e-12)
    t_matched = (tf - tm) * scale + rm
    matched_rms = float(np.sqrt(np.mean((rf - t_matched) ** 2)))
    r_z = rf - rf.mean()
    t_z = tf - tf.mean()
    denom = float(np.sqrt(np.sum(r_z * r_z) * np.sum(t_z * t_z)))
    corr = float(np.sum(r_z * t_z) / denom) if denom > 0 else 0.0

    return {
        "shift_dx_px": dx,
        "shift_dy_px": dy,
        "max_abs_diff": max_diff,
        "rms_diff": rms_diff,
        "p999_abs_diff": p999_diff,
        "matched_rms_diff": matched_rms,
        "pearson_r": corr,
    }


def _auto_stretch_u8(rgb: np.ndarray, target_bg: float = 0.22, shadow_k: float = 2.8) -> np.ndarray:
    """Midtone-transfer-function (MTF) auto-stretch for visual side-by-side PNGs."""
    out = np.empty_like(rgb, dtype=np.float32)
    for c in range(3):
        ch = rgb[..., c].astype(np.float64)
        valid = ch[ch > 0]
        if valid.size == 0:
            out[..., c] = 0.0
            continue
        med = float(np.median(valid))
        mad = float(1.4826 * np.median(np.abs(valid - med)))
        lo = max(0.0, med - shadow_k * mad)
        x = np.clip((ch - lo) / max(1.0 - lo, 1e-6), 0.0, 1.0)
        med_s = max((med - lo) / max(1.0 - lo, 1e-6), 1e-5)
        # Solve MTF(med_s, m) = target_bg -> m = med_s*(target_bg - 1) / (2*target_bg*med_s - target_bg - med_s)
        m = med_s * (target_bg - 1.0) / max(2.0 * target_bg * med_s - target_bg - med_s, -1.0 + 1e-6)
        m = float(np.clip(m, 1e-5, 0.9999))
        stretched = ((m - 1.0) * x) / np.maximum((2.0 * m - 1.0) * x - m, -1e12)
        out[..., c] = np.clip(stretched, 0.0, 1.0).astype(np.float32)
    return np.round(out * 255.0).astype(np.uint8)


def save_side_by_side_png(left: np.ndarray, right: np.ndarray, out_png: Path, max_w: int = 1200) -> None:
    """Save a metadata-free side-by-side auto-stretched PNG (full frame + 2x center crop)."""
    a = _auto_stretch_u8(left)
    b = _auto_stretch_u8(right)
    h = min(a.shape[0], b.shape[0])
    w = min(a.shape[1], b.shape[1])
    a = a[(a.shape[0] - h) // 2 : (a.shape[0] + h) // 2,
          (a.shape[1] - w) // 2 : (a.shape[1] + w) // 2]
    b = b[(b.shape[0] - h) // 2 : (b.shape[0] + h) // 2,
          (b.shape[1] - w) // 2 : (b.shape[1] + w) // 2]

    # Top row: full frames side-by-side; bottom row: 512x512 center crops
    gap = 4
    scale = min(1.0, max_w / float(w))
    tw, th = max(1, int(round(w * scale))), max(1, int(round(h * scale)))
    ia = Image.fromarray(a).resize((tw, th), Image.Resampling.LANCZOS)
    ib = Image.fromarray(b).resize((tw, th), Image.Resampling.LANCZOS)

    crop = min(512, h, w)
    ca = a[(h - crop) // 2 : (h + crop) // 2, (w - crop) // 2 : (w + crop) // 2]
    cb = b[(h - crop) // 2 : (h + crop) // 2, (w - crop) // 2 : (w + crop) // 2]
    ch_out = int(round(tw * (crop / float(crop))))
    ch_out = min(ch_out, 512)
    ica = Image.fromarray(ca).resize((tw, ch_out), Image.Resampling.NEAREST)
    icb = Image.fromarray(cb).resize((tw, ch_out), Image.Resampling.NEAREST)

    canvas = Image.new("RGB", (2 * tw + gap, th + gap + ch_out), (20, 20, 20))
    canvas.paste(ia, (0, 0))
    canvas.paste(ib, (tw + gap, 0))
    canvas.paste(ica, (0, th + gap))
    canvas.paste(icb, (tw + gap, th + gap))
    out_png.parent.mkdir(parents=True, exist_ok=True)
    # Write with empty pnginfo so zero metadata leaks
    canvas.save(out_png, format="PNG")


def dir_size_bytes(path: Path) -> int:
    if not path.exists():
        return 0
    total = 0
    for p in path.rglob("*"):
        if p.is_file():
            try:
                total += p.stat().st_size
            except OSError:
                pass
    return total


# ---------------------------------------------------------------------------
# Subcommands
# ---------------------------------------------------------------------------

def cmd_bge(args: argparse.Namespace) -> int:
    src = Path(args.input).expanduser().resolve()
    out_dir = Path(args.out_dir).expanduser().resolve()
    out_dir.mkdir(parents=True, exist_ok=True)

    print(f"=== BGE Benchmark on {src.name} (smoothing={args.smoothing}) ===")
    src_rgb = load_rgb_fits(src)
    src_flat = sky_flatness(src_rgb)
    print(f"Input shape: {src_rgb.shape[1]}x{src_rgb.shape[0]}x3, sky flatness σ={src_flat:.6f}")

    # 1. Direct ONNX (CoreML/auto)
    onnx_out = out_dir / "bge_direct_onnx.fit"
    onnx_bg = out_dir / "bge_direct_onnx_background.fit"
    logs: list[str] = []
    t0 = time.perf_counter()
    direct_bge.run(
        src,
        onnx_out,
        onnx_bg,
        smoothing=args.smoothing,
        cpu=args.cpu,
        log_path=out_dir / "bge_direct_onnx.log",
        log=logs.append,
    )
    t_onnx = time.perf_counter() - t0
    onnx_rgb = load_rgb_fits(onnx_out)
    onnx_flat = sky_flatness(onnx_rgb)
    backend_line = next((l for l in logs if l.startswith("bge backend:")), "bge backend: unknown")
    print(
        f"[Direct ONNX] {t_onnx:.3f}s  ({backend_line})  "
        f"sky flatness σ={onnx_flat:.6f} ({src_flat / max(onnx_flat, 1e-12):.1f}x flatter)"
    )

    # 2. GraXpert CLI (optional)
    cli_rgb = None
    t_cli = None
    if not args.skip_graxpert_cli:
        try:
            gx_bin = tools.graxpert()
        except FileNotFoundError as exc:
            print(f"[GraXpert CLI] skipped ({exc})")
            gx_bin = None
        if gx_bin is not None:
            cli_stem = out_dir / "bge_graxpert_cli"
            cli_out = out_dir / "bge_graxpert_cli.fits"
            cmd = [
                str(gx_bin),
                "-cli",
                "-cmd",
                "background-extraction",
                "-smoothing",
                str(args.smoothing),
                "-output",
                str(cli_stem),
                str(src),
            ]
            t0 = time.perf_counter()
            proc = subprocess.run(cmd, capture_output=True, text=True)
            t_cli = time.perf_counter() - t0
            if proc.returncode != 0 or not cli_out.exists():
                print(f"[GraXpert CLI] FAILED (rc={proc.returncode}): {proc.stderr.strip()[:200]}")
            else:
                cli_rgb = load_rgb_fits(cli_out)
                cli_flat = sky_flatness(cli_rgb)
                speedup = t_cli / max(t_onnx, 1e-6)
                cmp = compare_images(cli_rgb, onnx_rgb, align=False)
                print(
                    f"[GraXpert CLI] {t_cli:.3f}s  sky flatness σ={cli_flat:.6f}"
                )
                print(
                    f"\nSummary: Direct ONNX is {speedup:.1f}x faster "
                    f"({t_onnx:.2f}s vs {t_cli:.2f}s) | "
                    f"RMS diff={cmp['rms_diff']:.6f}, p99.9 diff={cmp['p999_abs_diff']:.6f}, "
                    f"max diff={cmp['max_abs_diff']:.6f}, r={cmp['pearson_r']:.6f}"
                )

    if args.png:
        left = cli_rgb if cli_rgb is not None else src_rgb
        save_side_by_side_png(left, onnx_rgb, Path(args.png).expanduser())
        label = "GraXpert CLI (left) vs Direct ONNX (right)" if cli_rgb is not None else "Input (left) vs Direct ONNX (right)"
        print(f"Wrote comparison PNG: {args.png}  [{label}]")

    return 0


def _run_rust_stack(
    rust_bin: Path,
    args: argparse.Namespace,
    out_fit: Path,
    stats_json: Path,
    force_cpu: bool,
) -> tuple[float, dict[str, Any]]:
    cmd = [
        str(rust_bin),
        "--subs",
        str(Path(args.subs).expanduser().resolve()),
        "--out",
        str(out_fit),
        "--framing",
        args.framing,
        "--interp",
        args.interp,
        "--keep-fwhm",
        str(args.keep_fwhm),
        "--keep-round",
        str(args.keep_round),
        "--keep-bkg",
        str(args.keep_bkg),
        "--keep-stars",
        str(args.keep_stars),
        "--ram-gb",
        str(args.ram_gb),
        "--json-stats",
        str(stats_json),
    ]
    if args.dark:
        cmd += ["--dark", str(Path(args.dark).expanduser().resolve())]
    if args.bias:
        cmd += ["--bias", str(Path(args.bias).expanduser().resolve())]
    if args.flat:
        cmd += ["--flat", str(Path(args.flat).expanduser().resolve())]
    if args.bayer:
        cmd += ["--bayer", args.bayer]
    if force_cpu:
        cmd.append("--cpu")
    t0 = time.perf_counter()
    proc = subprocess.run(cmd, text=True)
    elapsed = time.perf_counter() - t0
    if proc.returncode != 0:
        raise RuntimeError(f"darkroom-stack exited with {proc.returncode}")
    stats = json.loads(stats_json.read_text()) if stats_json.exists() else {}
    return elapsed, stats


def cmd_stack(args: argparse.Namespace) -> int:
    rust_bin = Path(args.rust_bin).expanduser().resolve()
    if not rust_bin.exists():
        print(
            f"error: {rust_bin} not found. Build it first:\n"
            f"  cargo build --release --manifest-path {_REPO_ROOT}/rust/darkroom-stack/Cargo.toml",
            file=sys.stderr,
        )
        return 2

    out_dir = Path(args.out_dir).expanduser().resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    results: dict[str, dict[str, Any]] = {}

    # 1. Rust + Metal GPU
    print("=== Running darkroom-stack (Apple Metal GPU) ===")
    metal_fit = out_dir / "stack_rust_metal.fit"
    metal_stats_path = out_dir / "stack_rust_metal.json"
    t_metal, metal_stats = _run_rust_stack(rust_bin, args, metal_fit, metal_stats_path, force_cpu=False)
    metal_rgb = load_rgb_fits(metal_fit)
    metal_q = measure_stack_quality(metal_rgb)
    results["rust_metal"] = {"wall_secs": t_metal, "stats": metal_stats, "quality": metal_q}

    # 2. Rust + CPU (optional)
    cpu_rgb = None
    if not args.skip_cpu:
        print("\n=== Running darkroom-stack (Rayon CPU) ===")
        cpu_fit = out_dir / "stack_rust_cpu.fit"
        cpu_stats_path = out_dir / "stack_rust_cpu.json"
        t_cpu, cpu_stats = _run_rust_stack(rust_bin, args, cpu_fit, cpu_stats_path, force_cpu=True)
        cpu_rgb = load_rgb_fits(cpu_fit)
        cpu_q = measure_stack_quality(cpu_rgb)
        results["rust_cpu"] = {"wall_secs": t_cpu, "stats": cpu_stats, "quality": cpu_q}

    # 3. Siril reference (existing stack.fit or fresh Siril run)
    siril_rgb = None
    siril_wall = None
    siril_temp_bytes = None
    if args.run_siril:
        from darkroom import stages  # noqa: E402

        print("\n=== Running Siril stack (darkroom.stages.stack) ===")
        siril_work = out_dir / "siril_work"
        siril_work.mkdir(parents=True, exist_ok=True)
        t0 = time.perf_counter()
        stages.stack(
            work=siril_work,
            subs=Path(args.subs).expanduser().resolve(),
            dark=Path(args.dark).expanduser().resolve() if args.dark else None,
            bias=Path(args.bias).expanduser().resolve() if args.bias else None,
            flat=Path(args.flat).expanduser().resolve() if args.flat else None,
            keep_fwhm=args.keep_fwhm,
            keep_round=args.keep_round,
            keep_bkg=args.keep_bkg,
            keep_stars=args.keep_stars,
            framing=args.framing,
            keep_process=True,  # measure peak temp disk, then report it
        )
        siril_wall = time.perf_counter() - t0
        siril_temp_bytes = dir_size_bytes(siril_work / "process")
        siril_fit = siril_work / "stack.fit"
        siril_rgb = load_rgb_fits(siril_fit)
        siril_q = measure_stack_quality(siril_rgb)
        results["siril"] = {
            "wall_secs": siril_wall,
            "temp_disk_bytes": siril_temp_bytes,
            "quality": siril_q,
        }
    elif args.siril_stack:
        siril_fit = Path(args.siril_stack).expanduser().resolve()
        siril_rgb = load_rgb_fits(siril_fit)
        siril_q = measure_stack_quality(siril_rgb)
        results["siril"] = {"wall_secs": None, "temp_disk_bytes": None, "quality": siril_q}

    # Print formatted summary table
    print("\n" + "=" * 86)
    print(f"{'Stacker':<20} {'Time':>8} {'TempDisk':>10} {'FWHM(px)':>9} {'Round':>7} {'NormNoise':>10} {'SNR':>8} {'Flatness':>10}")
    print("-" * 86)
    for name, entry in results.items():
        q = entry["quality"]
        t_str = f"{entry['wall_secs']:.2f}s" if entry.get("wall_secs") is not None else "n/a"
        td = entry.get("temp_disk_bytes", entry.get("stats", {}).get("temp_disk_bytes"))
        td_str = "n/a" if td is None else (f"{td / 1e9:.2f} GB" if td >= 1e7 else f"{td} B")
        print(
            f"{name:<20} {t_str:>8} {td_str:>10} "
            f"{q['median_fwhm_px']:>9.2f} {q['median_roundness']:>7.3f} "
            f"{q['norm_noise']:>10.5f} {q['target_snr']:>8.1f} {q['sky_flatness']:>10.6f}"
        )
    print("=" * 86)

    if cpu_rgb is not None:
        c = compare_images(cpu_rgb, metal_rgb, align=False)
        print(
            f"Metal vs CPU agreement: max_diff={c['max_abs_diff']:.6f}, "
            f"rms_diff={c['rms_diff']:.6f}, r={c['pearson_r']:.6f} "
            f"(Metal speedup vs CPU: {results['rust_cpu']['wall_secs'] / max(t_metal, 1e-6):.2f}x)"
        )

    if siril_rgb is not None:
        c = compare_images(siril_rgb, metal_rgb, align=True)
        print(
            f"Metal vs Siril (aligned dx={c['shift_dx_px']:+.2f}px, dy={c['shift_dy_px']:+.2f}px): "
            f"pearson_r={c['pearson_r']:.5f}, matched_rms={c['matched_rms_diff']:.6f}"
        )
        if siril_wall is not None:
            print(
                f"Speedup vs Siril: {siril_wall / max(t_metal, 1e-6):.1f}x "
                f"({t_metal:.2f}s vs {siril_wall:.2f}s), "
                f"temp disk saved: {(siril_temp_bytes or 0) / 1e9:.2f} GB -> 0 B"
            )

    summary_path = out_dir / "benchmark_summary.json"
    summary_path.write_text(json.dumps(results, indent=2) + "\n")
    print(f"Wrote JSON report: {summary_path}")

    if args.png:
        left = siril_rgb if siril_rgb is not None else (cpu_rgb if cpu_rgb is not None else metal_rgb)
        save_side_by_side_png(left, metal_rgb, Path(args.png).expanduser())
        label = (
            "Siril (left) vs Rust/Metal (right)"
            if siril_rgb is not None
            else "Rust/CPU (left) vs Rust/Metal (right)"
        )
        print(f"Wrote comparison PNG: {args.png}  [{label}]")

    return 0


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description="Benchmark Direct ONNX BGE and Rust/Metal stacker")
    sub = p.add_subparsers(dest="cmd", required=True)

    pb = sub.add_parser("bge", help="Benchmark Direct ONNX BGE vs GraXpert CLI")
    pb.add_argument("--input", required=True, help="Input linear stack FITS (e.g. stack.fit)")
    pb.add_argument("--out-dir", required=True, help="Output directory for benchmark outputs")
    pb.add_argument("--smoothing", type=float, default=0.1, help="BGE smoothing (default: 0.1)")
    pb.add_argument("--cpu", action="store_true", help="Force ONNX CPU provider")
    pb.add_argument("--skip-graxpert-cli", action="store_true", help="Skip GraXpert CLI timing")
    pb.add_argument("--png", default=None, help="Optional side-by-side stretched comparison PNG")

    ps = sub.add_parser("stack", help="Benchmark Rust/Metal stacker vs Siril stack")
    ps.add_argument("--subs", required=True, help="Folder of raw CFA FITS light subs")
    ps.add_argument("--out-dir", required=True, help="Output directory for benchmark outputs")
    ps.add_argument("--dark", default=None, help="Master dark FITS")
    ps.add_argument("--bias", default=None, help="Master bias FITS")
    ps.add_argument("--flat", default=None, help="Master flat FITS")
    ps.add_argument("--bayer", default=None, help="Bayer pattern override (RGGB/GRBG/GBRG/BGGR)")
    ps.add_argument("--framing", default="min", choices=["min", "cog", "max"])
    ps.add_argument("--interp", default="bicubic", choices=["bicubic", "bilinear"])
    ps.add_argument("--keep-fwhm", type=float, default=90.0)
    ps.add_argument("--keep-round", type=float, default=90.0)
    ps.add_argument("--keep-bkg", type=float, default=100.0)
    ps.add_argument("--keep-stars", type=float, default=100.0)
    ps.add_argument("--ram-gb", type=float, default=12.0)
    ps.add_argument("--rust-bin", default=str(DEFAULT_RUST_BIN))
    ps.add_argument("--siril-stack", default=None, help="Existing Siril stack.fit to compare against")
    ps.add_argument("--run-siril", action="store_true", help="Also run & time Siril from scratch")
    ps.add_argument("--skip-cpu", action="store_true", help="Skip Rust --cpu run (Metal only)")
    ps.add_argument("--png", default=None, help="Optional side-by-side stretched comparison PNG")

    return p


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    if args.cmd == "bge":
        return cmd_bge(args)
    return cmd_stack(args)


if __name__ == "__main__":
    raise SystemExit(main())

"""Tests for benchmarks/bench_m31.py quality & comparison helpers."""
from __future__ import annotations

import importlib.util
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import shift as nd_shift

_BENCH_PATH = Path(__file__).resolve().parent.parent / "benchmarks" / "bench_m31.py"
_SPEC = importlib.util.spec_from_file_location("bench_m31", _BENCH_PATH)
assert _SPEC and _SPEC.loader
bench = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(bench)


def _synthetic_rgb(h: int = 160, w: int = 160, gradient: float = 0.0) -> np.ndarray:
    rng = np.random.default_rng(7)
    yy, xx = np.mgrid[0:h, 0:w]
    base = 0.04 + gradient * (xx / float(w)) + rng.normal(0.0, 0.001, (h, w))
    img = np.stack([base, base * 1.02, base * 0.98], axis=-1).astype(np.float32)
    # Stamp 18 round Gaussian stars with FWHM = 2.3548 * 1.5 ~= 3.53 px
    sigma = 1.5
    for _ in range(18):
        sx = rng.uniform(20, w - 20)
        sy = rng.uniform(20, h - 20)
        amp = rng.uniform(0.25, 0.65)
        g = amp * np.exp(-0.5 * ((xx - sx) ** 2 + (yy - sy) ** 2) / (sigma * sigma))
        img += g[..., None].astype(np.float32)
    return np.clip(img, 0.0, 1.0)


def test_measure_stack_quality_finds_stars_and_noise():
    img = _synthetic_rgb()
    q = bench.measure_stack_quality(img)
    assert q["stars_measured"] >= 10
    assert 2.5 < q["median_fwhm_px"] < 5.0
    assert q["median_roundness"] > 0.85
    assert q["sky_mad_sigma"] > 0.0
    assert q["target_snr"] > 20.0


def test_sky_flatness_detects_gradient():
    flat = _synthetic_rgb(gradient=0.0)
    sloped = _synthetic_rgb(gradient=0.12)
    assert bench.sky_flatness(sloped) > 10.0 * bench.sky_flatness(flat)


def test_compare_images_aligns_subpixel_shift():
    ref = _synthetic_rgb()
    # Shift by (dy=-1.4, dx=+2.3) -> phase correlation should recover (+1.4, -2.3)
    shifted = np.stack(
        [nd_shift(ref[..., c], shift=(-1.4, 2.3), order=3, mode="nearest") for c in range(3)],
        axis=-1,
    )
    cmp = bench.compare_images(ref, shifted, align=True)
    assert abs(cmp["shift_dy_px"] - 1.4) < 0.25
    assert abs(cmp["shift_dx_px"] - (-2.3)) < 0.25
    assert cmp["pearson_r"] > 0.99


def test_side_by_side_png_writes_clean_image(tmp_path: Path):
    a = _synthetic_rgb()
    b = _synthetic_rgb(gradient=0.05)
    out = tmp_path / "compare.png"
    bench.save_side_by_side_png(a, b, out)
    assert out.exists()
    with Image.open(out) as im:
        assert im.mode == "RGB"
        assert im.size[0] > 0 and im.size[1] > 0
        assert im.info == {}

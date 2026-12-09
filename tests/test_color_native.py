"""Tests for native local color calibration (platesolve + SPCC) and native stretch (asinh + GHS)."""
from __future__ import annotations

import math
from pathlib import Path

import numpy as np
import pytest
import tifffile
from astropy.io import fits

from darkroom import cli, color, stages, stretch


def test_tan_wcs_roundtrip():
    wcs = color.TanWCS(
        crval1=83.807,
        crval2=-5.408,
        crpix1=500.5,
        crpix2=400.5,
        cd=np.array([[-0.00102, 0.00015], [0.00015, 0.00102]], dtype=np.float64),
    )
    ra, dec = wcs.pixel_to_sky(620.3, 275.8)
    px, py = wcs.sky_to_pixel(np.array([ra]), np.array([dec]))
    assert float(px[0]) == pytest.approx(620.3, abs=1e-4)
    assert float(py[0]) == pytest.approx(275.8, abs=1e-4)


def test_local_plate_solve_recovers_rotated_wcs():
    rng = np.random.default_rng(42)
    w, h = 1000, 1000
    focal, pixel = 160.0, 2.9
    scale = math.degrees((pixel * 1e-3) / focal)
    theta = math.radians(27.0)
    cd = scale * np.array([[-math.cos(theta), math.sin(theta)], [math.sin(theta), math.cos(theta)]])
    true_wcs = color.TanWCS(crval1=150.0, crval2=45.0, crpix1=500.5, crpix2=500.5, cd=cd)

    # Generate 60 stars inside the image plus 20 distractors outside
    xs = rng.uniform(50, w - 50, size=60)
    ys = rng.uniform(50, h - 50, size=60)
    ras, decs = [], []
    for x, y in zip(xs, ys):
        r, d = true_wcs.pixel_to_sky(float(x), float(y))
        ras.append(r)
        decs.append(d)
    for _ in range(20):
        r, d = true_wcs.pixel_to_sky(float(rng.uniform(-300, w + 300)), float(rng.uniform(-300, h + 300)))
        ras.append(r)
        decs.append(d)
    cat_ra = np.asarray(ras)
    cat_dec = np.asarray(decs)
    cat_mag = np.concatenate([np.linspace(7.0, 12.0, 60), np.linspace(11.0, 13.0, 20)])
    # Image stars with small centroid jitter + 3 spurious detections
    img_xy = np.vstack([
        np.column_stack([xs + rng.normal(0, 0.15, 60), ys + rng.normal(0, 0.15, 60)]),
        rng.uniform(50, 950, size=(3, 2)),
    ])
    # Slightly offset initial pointing by 0.25 deg
    solved, n_inliers, rms = color.plate_solve(
        img_xy, cat_ra, cat_dec, cat_mag,
        ra0=150.25, dec0=44.85, width=w, height=h, focal_mm=focal, pixel_um=pixel,
    )
    assert n_inliers >= 50
    assert rms < 0.5
    assert abs(solved.crval1 - 150.0) < 0.01
    assert abs(solved.crval2 - 45.0) < 0.01


def test_native_stretch_asinh_and_ghs_write_all_outputs(tmp_path):
    rng = np.random.default_rng(11)
    h, w = 64, 80
    img = np.clip(0.004 + rng.normal(0, 0.0005, (3, h, w)), 0.0, 1.0).astype(np.float32)
    img[:, 28:36, 36:44] += np.array([0.4, 0.25, 0.15], dtype=np.float32)[:, None, None]
    src = tmp_path / "denoised.fits"
    fits.PrimaryHDU(img).writeto(src)

    for method in ("asinh", "ghs"):
        work = tmp_path / f"work_{method}"
        work.mkdir()
        (work / "denoised.fits").write_bytes(src.read_bytes())
        stages.stretch(work, method=method, backend="native")
        assert (work / "stretched.fit").is_file()
        assert (work / "stretched.tif").is_file()
        assert (work / "stretched.jpg").is_file()
        out_fit = fits.getdata(work / "stretched.fit")
        assert out_fit.shape == (3, h, w) and np.isfinite(out_fit).all()
        assert out_fit.min() >= 0.0 and out_fit.max() <= 1.0
        out_tif = tifffile.imread(work / "stretched.tif")
        assert out_tif.shape == (h, w, 3) and out_tif.dtype == np.uint16
        assert stages.tool_versions(work, "stretch") == {"darkroom_stretch": "native"}


def test_native_stretch_honors_roworder_for_tiff_orientation(tmp_path):
    # Bright band near row 0 of the FITS array
    img = np.full((3, 40, 40), 0.01, dtype=np.float32)
    img[:, 2:8, 10:30] = 0.8
    for roworder, expect_top in (("TOP-DOWN", True), ("BOTTOM-UP", False), (None, False)):
        work = tmp_path / f"w_{roworder}"
        work.mkdir()
        hdu = fits.PrimaryHDU(img)
        if roworder is not None:
            hdu.header["ROWORDER"] = roworder
        hdu.writeto(work / "denoised.fits")
        stages.stretch(work, backend="native")
        tif = tifffile.imread(work / "stretched.tif").mean(axis=-1)
        top_mean = float(tif[:12].mean())
        bot_mean = float(tif[-12:].mean())
        if expect_top:
            assert top_mean > bot_mean
        else:
            assert bot_mean > top_mean


def test_run_native_flag_enables_all_native_backends(tmp_path):
    a = cli.build_parser().parse_args(["run", "--work", str(tmp_path), "--native"])
    assert cli._overrides(a) == {
        ("stack", "backend"): "rust",
        ("color", "backend"): "native",
        ("stretch", "backend"): "native",
    }
    # Explicit --backend overrides --native for stack
    b = cli.build_parser().parse_args(["run", "--work", str(tmp_path), "--native", "--backend", "siril"])
    assert cli._overrides(b)[("stack", "backend")] == "siril"
    assert cli._overrides(b)[("color", "backend")] == "native"
    assert cli._overrides(b)[("stretch", "backend")] == "native"

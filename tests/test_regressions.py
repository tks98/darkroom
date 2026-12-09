"""Regression tests for bugs fixed in the codebase audit."""
from __future__ import annotations

import datetime as dt
import hashlib
import os
import stat
import zipfile
from pathlib import Path

import numpy as np
import pytest
import tifffile
from astropy.io import fits

REPO_ROOT = Path(__file__).resolve().parents[1]

from darkroom import (
    archive,
    calib,
    catalog,
    cli,
    config,
    darks,
    deconv,
    denoise,
    doctor,
    finish as fin,
    gaia_xp,
    get_starnet,
    installer,
    models,
    mosaic,
    plan,
    siril,
    stages,
    star_reduce,
    starnet,
    tools,
    toolset,
)
from darkroom.finish import FinishParams


def _write_fits(path: Path, data: np.ndarray, **hdr) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    h = fits.Header()
    for k, v in hdr.items():
        if v is not None:
            h[k] = v
    fits.PrimaryHDU(data, header=h).writeto(path, overwrite=True)
    return path


# ---------------------------------------------------------------- pipeline / CLI / config

def test_stack_inputs_respect_sub_glob(tmp_path):
    subs = tmp_path / "subs"
    subs.mkdir()
    work = tmp_path / "work"
    work.mkdir()
    light = subs / "Light_1.fit"
    extra = subs / "Stacked_extra.fit"
    light.write_bytes(b"a")
    extra.write_bytes(b"b")
    os.utime(light, (1000, 1000))
    os.utime(extra, (5000, 5000))
    stack_out = work / stages.STACK
    stack_out.write_bytes(b"s")
    os.utime(stack_out, (2000, 2000))
    params = stages.result_params("stack", {
        "subs": subs, "dark": None, "bias": None, "flats": None, "sub_glob": "Light_*.fit",
        "framing": "min", "keep_fwhm": 90, "keep_round": 90, "keep_bkg": 100, "keep_stars": 100,
        "mosaic": False, "mosaic_crop": "rotate",
    })
    stages.record_params(work, "stack", params)
    # Touching Stacked_extra.fit (excluded by Light_*.fit) must not invalidate the stack
    assert stages.up_to_date(work, "stack", params, sub_glob="Light_*.fit") == (True, "")
    # Touching Light_1.fit must invalidate it
    os.utime(light, (6000, 6000))
    ok, why = stages.up_to_date(work, "stack", params, sub_glob="Light_*.fit")
    assert not ok and "Light_1.fit" in why


def test_reuse_registration_rejects_mosaic_and_subs_changes(tmp_path, monkeypatch):
    work = tmp_path / "work"
    subs = tmp_path / "subs"
    (work / "process").mkdir(parents=True)
    (work / "process" / "pp_light_.seq").write_text("S pp_light_ 1 1\n")
    subs.mkdir()
    _write_fits(subs / "Light_1.fit", np.zeros((8, 8), np.uint16), EXPTIME=30.0)
    (work / "darkroom.toml").write_text(f'[target]\nsubs = "{subs}"\ndark = "none"\n')

    s = config.resolve(work)
    table = cli._stack_table(s, work)
    stages.record_params(work, "stack", cli._params("stack", s, table))

    # Switching mosaic mode on must be refused by --reuse-registration
    assert cli.main(["stack", "--work", str(work), "--reuse-registration", "--mosaic"]) == 1

    # Adding a new sub to subs/ must also be refused by --reuse-registration
    _write_fits(subs / "Light_2.fit", np.zeros((8, 8), np.uint16), EXPTIME=30.0)
    assert cli.main(["stack", "--work", str(work), "--reuse-registration"]) == 1


def test_color_ssf_sets_32bits():
    text = (siril.template_dir() / "color.ssf").read_text()
    assert "\nset32bits\n" in text


def test_config_rejects_newlines_in_color_names_and_trims_calib_keywords(tmp_path):
    (tmp_path / "darkroom.toml").write_text('[target]\ndark = " none "\nbias = " NONE "\n')
    s = config.resolve(tmp_path)
    assert s["target"]["dark"] == "none" and s["target"]["bias"] == "none"

    (tmp_path / "darkroom.toml").write_text('[color]\nsensor = "Sony\\nload evil"\n')
    with pytest.raises(config.ConfigError, match="newlines"):
        config.resolve(tmp_path)


# ---------------------------------------------------------------- finish / denoise / deconv / star_reduce / models

def test_finish_load_scales_by_dtype_and_validates_shape(tmp_path):
    # Very dark uint16 (max == 1) must scale to 1/65535, not 1.0
    p16 = tmp_path / "dark16.tif"
    arr16 = np.zeros((4, 5, 3), dtype=np.uint16)
    arr16[0, 0, 0] = 1
    tifffile.imwrite(p16, arr16, photometric="rgb")
    loaded16 = fin.load(p16)
    assert loaded16.shape == (4, 5, 3) and loaded16[0, 0, 0] == pytest.approx(1.0 / 65535.0)

    # uint8 must scale by 255.0, not 65535.0
    p8 = tmp_path / "u8.tif"
    arr8 = np.full((4, 5, 3), 255, dtype=np.uint8)
    tifffile.imwrite(p8, arr8, photometric="rgb")
    assert fin.load(p8).max() == pytest.approx(1.0)

    # (3, W, 3) HWC image must not be transposed into (W, 3, 3)
    p3 = tmp_path / "h3.tif"
    tifffile.imwrite(p3, np.zeros((3, 10, 3), dtype=np.uint16), photometric="rgb")
    assert fin.load(p3).shape == (3, 10, 3)

    # 2D mono image is rejected clearly
    pmono = tmp_path / "mono.tif"
    tifffile.imwrite(pmono, np.zeros((4, 5), dtype=np.uint16))
    with pytest.raises(ValueError, match="RGB"):
        fin.load(pmono)


def test_finish_crop_recombine_and_save_validation(tmp_path):
    img = np.full((20, 30, 3), 0.2, np.float32)
    with pytest.raises(ValueError, match="same shape"):
        fin.recombine(img, np.full((10, 10, 3), 0.2, np.float32), FinishParams(neutral=False))
    with pytest.raises(ValueError, match="does not fit"):
        fin.recombine(img, img, FinishParams(crop=(-1, 0, 5, 5), neutral=False))
    assert fin.aspect_box(100, 100, (1000, 1), (50, 50))[3] == 1
    with pytest.raises(ValueError, match="crop_scale"):
        fin.aspect_box(100, 100, (1, 1), (50, 50), scale=1.5)

    # save() clips out-of-range finite values rather than wrapping uint16/uint8
    oob = np.array([[[-0.5, 0.5, 1.5]]], np.float32)
    fin.save(oob, tmp_path / "clip", log=lambda m: None)
    saved = tifffile.imread(tmp_path / "clip.tif")
    assert tuple(saved[0, 0]) == (0, 32768, 65535)


def test_denoise_threshold_is_upper_only_as_in_graxpert():
    class Flat:             # stands in for the model: a perfectly smooth sky at the median
        def run(self, _, feed):
            return [np.zeros_like(feed["gen_input_image"])]

    rng = np.random.default_rng(3)
    img = (0.3 + rng.normal(0, 0.001, (300, 260, 3))).astype(np.float32)   # threshold about 0.47
    img[50, 50] = 1.0       # far above the threshold: kept as it was
    img[110, 110] = 0.0     # far below: takes the model's output, as GraXpert does
    out = denoise.denoise(img, Flat(), 1.0, log=lambda m: None)
    assert out[50, 50] == pytest.approx(1.0)
    assert out[110, 110] == pytest.approx(0.3, abs=0.01)


def test_denoise_and_deconv_read_16bit_fits(tmp_path):
    p = _write_fits(tmp_path / "i16.fit", np.full((3, 10, 10), 32768, dtype=np.uint16))
    _, img = deconv._read_rgb(p)
    assert img.max() == pytest.approx(32768 / 65535.0, abs=1e-5)


def test_deconv_block_background_and_wide_fwhm():
    small = np.full((30, 40), 0.1, np.float32)
    bg = deconv._block_background(small)
    assert bg.shape == (30, 40) and np.allclose(bg, 0.1)

    # Synthetic stars with FWHM = 10 px (previously failed on pass 0 half=8)
    rng = np.random.default_rng(7)
    H, W = 512, 512
    img = (0.05 + rng.normal(0, 1e-4, (H, W, 3))).astype(np.float32)
    img[10, 10] = 1.0                                       # saturated pixel so test stars are below sat_level
    sigma = 10.0 / deconv.FWHM_PER_SIGMA
    yy, xx = np.mgrid[:H, :W]
    for sy in range(60, H - 60, 90):
        for sx in range(60, W - 60, 90):
            img += (0.4 * np.exp(-0.5 * (((xx - sx) / sigma) ** 2 + ((yy - sy) / sigma) ** 2)))[..., None]
    fwhm, n = deconv.measure_fwhm(img, min_stars=5)
    assert n >= 5 and fwhm == pytest.approx(10.0, abs=0.4)


def test_star_reduce_flat_sky_and_validation():
    flat = np.full((3, 32, 32), 0.1, np.float32)
    out, mask, sig = star_reduce.reduce_stars(flat)
    assert sig == 0.0 and mask.max() == 0.0
    np.testing.assert_array_equal(out, flat)
    with pytest.raises(ValueError, match="amount"):
        star_reduce.reduce_stars(flat, amount=1.5)
    with pytest.raises(ValueError, match="RGB"):
        star_reduce.reduce_stars(np.zeros((32, 32), np.float32))


def test_fetch_denoise_model_verifies_hash(tmp_path, monkeypatch):
    exe = tmp_path / "GraXpert"
    exe.write_text("#!/bin/sh\n")
    exe.chmod(0o755)
    model = tmp_path / "model.onnx"
    monkeypatch.setattr(models, "DENOISE_BYTES", 10)
    monkeypatch.setattr(models, "DENOISE_SHA256", hashlib.sha256(b"0123456789").hexdigest())

    def bad_download(cmd, log_path):
        model.write_bytes(b"short")

    with pytest.raises(tools.StageError, match="denoise model"):
        models.fetch_denoise_model(tmp_path / "log", lambda m: None, run=bad_download, exe=exe, model=model)


# ---------------------------------------------------------------- mosaic / gaia_xp / catalog / calib / darks

def test_mosaic_nan_does_not_destroy_rotated_crop_and_ra_wraps(tmp_path):
    data = np.full((3, 60, 60), 0.2, np.float32)
    data[0, 30, 30] = np.nan
    valid = mosaic.valid_mask(data)
    assert valid[30, 30]        # one small hole is filled, so it does not cut the crop in half
    M, off, shape = mosaic.rotation((60, 60), 15.0)
    res = mosaic.resample(data, valid, M, off, shape)
    assert np.isfinite(res).all()

    ra, dec = mosaic.mean_pointing([359.9, 0.1], [0.0, 0.0])
    assert 0.0 <= ra < 360.0 and dec == pytest.approx(0.0, abs=1e-9)

    reqs = mosaic.requests([mosaic.Frame(-1e-6, 0.0, 100, 100), mosaic.Frame(359.99999, 0.0, 100, 100)],
                           150.0, 2.9, 13.0)
    # names keep the printf form Siril itself uses for the file it will look for, so they are not normalised
    assert sorted(n.split("_")[2] for n in reqs) == ["-00.0000", "360.0000"]

    # limit=1 must not raise ZeroDivisionError
    f1 = _write_fits(tmp_path / "a.fit", np.zeros((8, 8), np.uint16), RA=10.0, DEC=20.0)
    f2 = _write_fits(tmp_path / "b.fit", np.zeros((8, 8), np.uint16), RA=11.0, DEC=20.0)
    assert len(mosaic.read_frames([f1, f2], limit=1)) == 1

    # Elongated strip does not collapse _blocks()
    assert mosaic._blocks(np.ones((10, 2000), bool), 150).shape[0] > 0


def test_gaia_xp_ra_zero_and_polar_check_records(tmp_path):
    # CRVAL1 = -1e-16 -> (-1e-16) % 360 == 360.0 must normalize to 0.0
    p = _write_fits(tmp_path / "ra0.fits", np.zeros((10, 10), np.float32),
                    CTYPE1="RA---TAN", CTYPE2="DEC--TAN", CRPIX1=5.0, CRPIX2=5.0,
                    CRVAL1=-1e-16, CRVAL2=10.0, CDELT1=-0.001, CDELT2=0.001)
    f = gaia_xp.field_of(p, 160.0, 2.9)
    assert f is not None and 0.0 <= f.ra < 360.0 and f.solved

    # CD matrix must override placeholder CDELT=1.0
    p_cd = _write_fits(tmp_path / "cd.fits", np.zeros((10, 10), np.float32),
                       CTYPE1="RA---TAN", CTYPE2="DEC--TAN", CRPIX1=5.0, CRPIX2=5.0,
                       CRVAL1=10.0, CRVAL2=20.0, CDELT1=1.0, CDELT2=1.0,
                       CD1_1=-0.001, CD1_2=0.0, CD2_1=0.0, CD2_2=0.001)
    f_cd = gaia_xp.field_of(p_cd, 160.0, 2.9)
    assert f_cd is not None and f_cd.solved

    # Star 0.01 deg across the North pole within EDGE_TOLERANCE_DEG (0.02 deg)
    target_pix = int(gaia_xp.ang2pix(225.0, 89.995)[0])
    rec = np.zeros(1, dtype=gaia_xp.RECORD)
    rec["ra"] = int(round(45.0 / gaia_xp.COORD_SCALE))
    rec["dec"] = int(round(89.995 / gaia_xp.COORD_SCALE))
    gaia_xp.check_records(rec.tobytes(), target_pix)

    # Uppercase sexagesimal
    assert gaia_xp._sexagesimal("12H 30M 00S", True) == pytest.approx(187.5)


def test_calib_uppercase_fits_float_tolerance_and_compact_dates(tmp_path):
    d = tmp_path / "darks"
    _write_fits(d / "Dark_01.FIT", np.zeros((8, 8), np.uint16), EXPTIME=30.00001, GAIN=200.0001,
                BAYERPAT="grbg", **{"DATE-OBS": "20251214T130958"})
    files = calib.frame_files(d)
    assert [f.name for f in files] == ["Dark_01.FIT"]
    sv = calib.survey_of(d)
    assert sv.dates == ["20251214"] and calib._day(sv.dates[0]) == dt.date(2025, 12, 14)

    lights = darks.Survey(count=1, sampled=1, exposures=[30.0], gains=[200.0], bayer="GRBG", sizes=[(8, 8)])
    errors, warnings = calib.check("dark", lights, sv)
    assert errors == [] and warnings == []


def test_darks_nan_corrupt_and_hidden_dirs(tmp_path):
    assert darks._num(float("nan")) is None and darks._num(float("inf")) is None
    lib = tmp_path / "lib"
    good = _write_fits(lib / "30s" / "MasterDark_5_30.0s_15.0C_20261115-200000.fit",
                       np.zeros((8, 8), np.uint16), EXPTIME=30.0, **{"CCD-TEMP": 15.0})
    # Corrupt 0-byte dark with closer temperature must be skipped
    bad = lib / "30s" / "MasterDark_5_30.0s_12.0C_20261116-200000.fit"
    bad.write_bytes(b"")
    # Deleted dark inside .Trashes/ must be ignored
    _write_fits(lib / ".Trashes" / "MasterDark_5_30.0s_12.0C_20261117-200000.fit",
                np.zeros((8, 8), np.uint16), EXPTIME=30.0, **{"CCD-TEMP": 12.0})
    meta = config.DEFAULT_CAMERA_META["darks"]
    msgs = []
    chosen = darks.select_dark(lib, meta, 30.0, None, 12.0, log=msgs.append)
    assert chosen == good
    assert any("unreadable" in m for m in msgs)

    # Tie-breaking between hyphenated filename stamp and DATE-OBS stamp
    d1 = _write_fits(tmp_path / "tie" / "MasterDark_5_30.0s_12.0C_20261115-235959.fit",
                     np.zeros((8, 8), np.uint16), EXPTIME=30.0, **{"CCD-TEMP": 12.0})
    _write_fits(tmp_path / "tie" / "MasterDark_other.fit",
                np.zeros((8, 8), np.uint16), EXPTIME=30.0, **{"CCD-TEMP": 12.0, "DATE-OBS": "2026-11-15T00:00:01"})
    assert darks.select_dark(tmp_path / "tie", {"glob": "*.fit", "filename": meta["filename"]},
                             30.0, None, 12.0, log=lambda m: None) == d1


# ---------------------------------------------------------------- plan / starnet / archive / installer / doctor

def test_plan_ra_wrap_traversal_validation_and_out_check(tmp_path, monkeypatch):
    p = plan.Plan("Wrap", [plan.Target("Edge", 23.99999, 10.0, 1260, 60, 30.0, False)])
    text = plan.to_toml(p)
    assert 'ra = "00:00:00.0"' in text
    loaded = plan.parse(plan.tomllib.loads(text))
    assert loaded.targets[0].ra_hours == 0.0

    with pytest.raises(ValueError):
        plan.share_id("https://app.zwoastro.com/Seestar/plan?id=../../other")
    with pytest.raises(ValueError):
        plan.share_id("..")
    with pytest.raises(ValueError):
        plan._sexagesimal("05:90:00", "ra")
    with pytest.raises(ValueError):
        plan.parse({"name": "x", "exposure": True, "target": [
            {"name": "M42", "ra": 5.5, "dec": -5.0, "start": "21:00", "end": "22:00"}]})
    with pytest.raises(ValueError):
        plan._site("999,0")

    # plan qr validates --out before calling _request
    called = []
    monkeypatch.setattr(plan, "_request", lambda *a, **k: called.append(a))
    pf = tmp_path / "p.toml"
    pf.write_text('name = "x"\n[[target]]\nname = "M42"\nra = 5.5\ndec = -5\nstart = "21:00"\nend = "22:00"\n')
    assert cli.main(["plan", "qr", str(pf), "--out", str(tmp_path / "missing" / "qr.png"), "--yes"]) == 1
    assert not called


def test_starnet_version_ordering_and_unpack_escape(tmp_path):
    b_short = starnet.Backend(tmp_path / "a", starnet.STARNET2, "2.6", "0242")
    b_patch = starnet.Backend(tmp_path / "b", starnet.STARNET2, "2.6.2", "0242")
    assert b_patch.sort_key() > b_short.sort_key()

    # Symlink pkg/escape -> .. escapes after prefix stripping
    zpath = tmp_path / "evil.zip"
    with zipfile.ZipFile(zpath, "w") as z:
        for name, data, mode in [
            ("pkg/starnet2", b"#!/bin/sh\n", stat.S_IFREG | 0o755),
            ("pkg/LICENSE.txt", b"terms", stat.S_IFREG | 0o644),
            ("pkg/escape", b"..", stat.S_IFLNK | 0o777),
        ]:
            info = zipfile.ZipInfo(name)
            info.external_attr = mode << 16
            z.writestr(info, data)
    with zipfile.ZipFile(zpath) as z:
        with pytest.raises(tools.StageError, match="pointing outside"):
            get_starnet.unpack(zpath, z, "pkg/", tmp_path / "out", "LICENSE.txt", b"terms")


def test_archive_read_member_limit_and_bad_symlink_utf8(tmp_path):
    zpath = tmp_path / "badlink.zip"
    with zipfile.ZipFile(zpath, "w") as z:
        info = zipfile.ZipInfo("link")
        info.external_attr = (stat.S_IFLNK | 0o777) << 16
        z.writestr(info, b"\xff\xfe")
    with pytest.raises(tools.StageError, match="non-UTF-8"):
        archive.extract(zpath, tmp_path / "out")

    # Spoofed file_size smaller than actual stream triggers StageError (no silent truncation)
    class FakeZip:
        def getinfo(self, name):
            i = zipfile.ZipInfo(name)
            i.file_size = 5
            return i

        def open(self, i):
            import io
            return io.BytesIO(b"A" * 50)

    with pytest.raises(tools.StageError, match="larger than"):
        archive.read_member(FakeZip(), "lic.txt", 10)

    # Corrupt CRC during read_member is wrapped in StageError, not raw BadZipFile
    z2 = tmp_path / "corrupt.zip"
    with zipfile.ZipFile(z2, "w") as z:
        z.writestr("lic.txt", b"A" * 50)
    with zipfile.ZipFile(z2) as z:
        z.getinfo("lic.txt").CRC ^= 1
        with pytest.raises(tools.StageError, match="cannot read lic.txt"):
            archive.read_member(z, "lic.txt", 100)


def test_installer_replace_into_cleans_symlink_dest(tmp_path):
    stage = tmp_path / "stage"
    stage.mkdir()
    (stage / "ok").write_text("new")
    dest = tmp_path / "dest"
    os.symlink(tmp_path / "nowhere", dest)
    installer.replace_into(stage, dest)
    assert dest.is_dir() and (dest / "ok").read_text() == "new"
    assert not list(tmp_path.glob(".old-*"))


def test_doctor_graxpert_crash_is_fail_and_version_check_exact(tmp_path):
    exe = tmp_path / "GraXpert"
    exe.write_text("#!/bin/sh\n")
    exe.chmod(0o755)
    r_crash = doctor.check_graxpert(exe, run=lambda cmd, timeout=15: (127, "error loading libX11.so.6"),
                                    system="linux")
    assert r_crash.status == doctor.FAIL and "libX11.so.6" in r_crash.detail

    r_310 = doctor.check_graxpert(exe, run=lambda cmd, timeout=15: (0, "GraXpert version: 3.10.0"),
                                  system="linux")
    assert r_310.status == doctor.WARN


# ---------------------------------------------------------------- review of the audit fixes

def test_atomic_outputs_keep_normal_permissions(tmp_path):
    finish = fin
    old = os.umask(0o022)
    try:
        finish.save(np.full((8, 8, 3), 0.5, np.float32), tmp_path / "final", log=lambda m: None)
        denoise.write_fits_atomic(fits.PrimaryHDU(np.zeros((3, 4, 4), np.float32)), tmp_path / "d.fits")
    finally:
        os.umask(old)
    for name in ("final.tif", "final.jpg", "d.fits"):
        assert (tmp_path / name).stat().st_mode & 0o777 == 0o644, name


def test_empty_catalogue_is_not_retried(monkeypatch):
    calls = []

    def post(req, timeout):
        calls.append(1)
        return catalog.HEADER + "\n"

    monkeypatch.setattr(catalog, "_post", post)
    with pytest.raises(tools.StageError, match="no usable stars"):
        catalog.fetch(10.0, 20.0, 0.5, 12.0, sleep=lambda s: pytest.fail("slept"), log=lambda m: None)
    assert calls == [1]
    with pytest.raises(tools.StageError):
        catalog.fetch(float("nan"), 20.0, 0.5, 12.0, log=lambda m: None)


@pytest.mark.parametrize("script, func", [("setup.sh", "expand_dir"), ("docker/darkroom-docker", "expand_tilde")])
def test_shell_tilde_expansion(script, func, tmp_path):
    import subprocess
    body = (REPO_ROOT / script).read_text()
    start = body.index(f"{func}() {{")
    fn = body[start:body.index("\n}\n", start) + 3]
    out = subprocess.run(["bash", "-c", fn + f'\norig_pwd=/w; {func} "~/x/y"'],
                         env={"HOME": "/h", "PATH": os.environ["PATH"]}, capture_output=True, text=True)
    assert out.stdout == "/h/x/y"

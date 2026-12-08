"""[denoise] sky_strength: a second denoise strength for the sky, blended in after the stretch
(no model, Siril or StarNet is run)."""
import re

import numpy as np
import pytest
import tifffile
from astropy.io import fits

from darkroom import cli, config, denoise as dn, siril, stages
from test_run import fake, names, run  # noqa: F401  (fixture and helpers)


# --- the mask and the blend

def scene(h=120, w=100, sky=0.1, peak=0.8, noise=0.0, seed=0):
    """A stretched-looking H x W x 3 image: flat sky and one bright round target."""
    y, x = np.mgrid[:h, :w]
    g = sky + (peak - sky) * np.exp(-((x - 60) ** 2 + (y - 50) ** 2) / (2 * 12.0 ** 2))
    img = np.repeat(g[..., None], 3, -1)
    if noise:
        img = img + np.random.default_rng(seed).normal(0, noise, img.shape)
    return np.clip(img, 0, 1).astype(np.float32)


def test_mask_is_0_on_the_sky_1_on_the_target_and_smooth_between():
    m = stages.sky_blend_mask(scene())
    assert m.shape == (120, 100) and m.dtype == np.float32
    assert 0 <= m.min() and m.max() <= 1
    assert m[50, 60] == pytest.approx(1.0)              # the target's centre
    assert m[5, 5] == pytest.approx(0.0) and m[115, 5] == pytest.approx(0.0)
    profile = m[50, 60:]                                 # centre outwards: falls steadily
    assert np.all(np.diff(profile) <= 1e-6)
    between = profile[(profile > 0.02) & (profile < 0.98)]
    assert len(between) >= 3                             # a soft edge, not a step
    assert np.abs(np.diff(profile)).max() < 0.5


def test_mask_ignores_noise_on_the_sky():
    m = stages.sky_blend_mask(scene(noise=0.03))
    assert m[:15].max() < 0.05 and m[50, 60] > 0.95


def test_blend_takes_the_sky_from_strong_and_the_target_from_light():
    strong = scene(sky=0.1)
    light = scene(sky=0.1) + 0.05                         # a different version everywhere
    m = stages.sky_blend_mask(strong)
    out = stages.blend_target_sky(light, strong, m)
    np.testing.assert_allclose(out[5, 5], strong[5, 5], atol=1e-6)
    np.testing.assert_allclose(out[50, 60], light[50, 60], atol=1e-6)
    mid = (m > 0.3) & (m < 0.7)
    assert mid.any()
    d = out[mid] - strong[mid]
    assert np.all(d > 0.01) and np.all(d < 0.04)          # part of the 0.05 offset, not all of it


def test_flat_image_does_not_divide_by_zero():
    m = stages.sky_blend_mask(np.full((40, 40, 3), 0.2, np.float32))
    assert np.isfinite(m).all() and m.max() == 0


# --- one model run for both strengths

class Session:
    def __init__(self):
        self.calls = 0

    def run(self, _names, feeds):
        self.calls += 1
        return [feeds["gen_input_image"] * 0.5]


def test_denoise_strengths_runs_the_model_once():
    img = np.random.default_rng(1).uniform(0.01, 0.05, (300, 280, 3)).astype(np.float32)
    one, two = Session(), Session()
    a = dn.denoise(img, one, 0.6, log=lambda m: None)
    b, c = dn.denoise_strengths(img, two, (0.6, 0.9), log=lambda m: None)
    assert one.calls == two.calls
    np.testing.assert_array_equal(a, b)
    np.testing.assert_array_equal(c, dn.denoise(img, Session(), 0.9, log=lambda m: None))
    assert not np.array_equal(b, c)


# --- settings and flags

def test_default_is_off(tmp_path):
    s = config.resolve(tmp_path)
    assert s["denoise"]["sky_strength"] == 0 and not stages.sky_on(s["denoise"])
    assert stages.stretch_sky_source(s["deconv"], s["denoise"]) is None
    assert "# sky_strength = 0" in config.render_config({}, s, ["test"])


def test_config_value_and_range(tmp_path):
    (tmp_path / "darkroom.toml").write_text("[denoise]\nstrength = 0.6\nsky_strength = 0.9\n")
    assert config.resolve(tmp_path)["denoise"]["sky_strength"] == 0.9
    for bad in ("1.2", "-0.1"):
        (tmp_path / "darkroom.toml").write_text(f"[denoise]\nsky_strength = {bad}\n")
        with pytest.raises(config.ConfigError, match=r"\[denoise\] sky_strength"):
            config.resolve(tmp_path)


@pytest.mark.parametrize("cmd", ["denoise", "deconv", "stretch", "run"])
def test_flag(tmp_path, cmd):
    a = cli.build_parser().parse_args([cmd, "--work", str(tmp_path)])
    assert a.sky_strength == 0.0 and ("denoise", "sky_strength") not in cli._overrides(a)
    a = cli.build_parser().parse_args([cmd, "--work", str(tmp_path), "--sky-strength", "0.9"])
    assert cli._overrides(a)[("denoise", "sky_strength")] == 0.9
    assert cli._settings(a)["denoise"]["sky_strength"] == 0.9


def test_records_are_unchanged_when_off(tmp_path):
    s = config.resolve(tmp_path)
    assert stages.result_params("denoise", s["denoise"]) == {"strength": 0.6, "cpu": False}
    assert stages.stretch_params(s["stretch"], s["deconv"], s["denoise"]) == stages.result_params("stretch", s["stretch"])
    on = s["deconv"] | {"strength": 0.5}
    assert stages.deconv_params(on, s["denoise"]) == stages.result_params("deconv", on)
    sky = s["denoise"] | {"sky_strength": 0.9}
    assert stages.result_params("denoise", sky) == {"strength": 0.6, "cpu": False, "sky_strength": 0.9}
    assert stages.deconv_params(on, sky) == stages.result_params("deconv", on) | {"sky_strength": 0.9}
    st = stages.stretch_params(s["stretch"], on, sky)
    assert st["sky_strength"] == 0.9 and st["sky_input"] == stages.DECONVOLVED_SKY
    assert [p.name for p in stages.inputs(tmp_path, "stretch", st)] == ["deconvolved.fits", "deconvolved_sky.fits"]
    assert [p.name for p in stages.outputs(tmp_path, "denoise", {"sky_strength": 0.9})] == [
        "denoised.fits", "denoised_sky.fits"]
    assert [p.name for p in stages.outputs(tmp_path, "denoise")] == ["denoised.fits"]


# --- `darkroom run` with the stages faked

def test_off_runs_and_records_nothing_new(fake):
    work, ran, _ = fake
    assert run(work) == 0
    calls = {r[0]: r[2] for r in ran}
    assert calls["denoise"]["sky_strength"] == 0
    assert calls["stretch"]["sky_src"] is None
    assert "sky_strength" not in stages.recorded_params(work, "denoise")
    assert not any("sky" in k for k in stages.recorded_params(work, "stretch"))
    assert not (work / stages.DENOISED_SKY).exists()


def test_switching_sky_strength_on_and_off(fake, capsys):
    work, ran, _ = fake
    run(work); names(ran)
    plain = {st: stages.recorded_params(work, st) for st in ("denoise", "stretch")}
    cfg = work / "darkroom.toml"
    text = cfg.read_text()
    cfg.write_text(text + "[denoise]\nsky_strength = 0.9\n")
    capsys.readouterr()
    assert run(work) == 0
    calls = {r[0]: r[2] for r in ran}
    assert names(ran) == ["denoise", "stretch", "starnet", "finish"]
    assert "-- denoise: has to run (denoised_sky.fits does not exist)" in capsys.readouterr().out
    assert calls["denoise"]["sky_strength"] == 0.9
    assert calls["stretch"]["sky_src"] == stages.DENOISED_SKY
    assert (work / stages.DENOISED_SKY).is_file()
    assert stages.recorded_params(work, "denoise") == plain["denoise"] | {"sky_strength": 0.9}
    assert run(work) == 0 and names(ran) == []
    (work / stages.DENOISED_SKY).unlink()
    assert run(work) == 0 and names(ran) == ["denoise", "stretch", "starnet", "finish"]
    cfg.write_text(text + "[denoise]\nsky_strength = 0.9\n[deconv]\nstrength = 0.5\n")
    assert run(work) == 0
    calls = {r[0]: r[2] for r in ran}
    assert names(ran) == ["deconv", "stretch", "starnet", "finish"]
    assert calls["deconv"]["sky"] is True and calls["stretch"]["sky_src"] == stages.DECONVOLVED_SKY
    assert (work / stages.DECONVOLVED_SKY).is_file()
    assert run(work) == 0 and names(ran) == []
    cfg.write_text(text)
    assert run(work) == 0 and names(ran) == ["denoise", "stretch", "starnet", "finish"]
    assert {st: stages.recorded_params(work, st) for st in ("denoise", "stretch")} == plain


# --- the stretch stage with Siril faked

@pytest.fixture
def siril_identity(tmp_path, monkeypatch):
    """run_script that 'stretches' by copying its input: writes <out>.fit (bottom-up, as Siril
    stores FITS), <out>.tif (top-down, 16-bit) and <out>.jpg."""
    ran = []

    def run_script(script, log):
        text = script.read_text()
        ran.append((script.name, text))
        log.write_text("siril\n")
        src = re.search(r"^load (\S+\.fits)$", text, re.M).group(1)
        out = re.search(r"^save (\S+)$", text, re.M).group(1)
        data = fits.getdata(tmp_path / src)                  # (3, H, W), stored bottom-up
        fits.PrimaryHDU(data).writeto(tmp_path / f"{out}.fit", overwrite=True)
        top_down = np.moveaxis(data, 0, -1)[::-1]
        tifffile.imwrite(tmp_path / f"{out}.tif", (top_down * 65535 + 0.5).astype(np.uint16), photometric="rgb")
        (tmp_path / f"{out}.jpg").write_bytes(b"jpg")
    monkeypatch.setattr(siril, "run_script", run_script)
    target = scene(sky=0.1) + 0.05          # the light-denoise version: differs everywhere
    sky = scene(sky=0.1)
    for name, img in ((stages.DENOISED, target), (stages.DENOISED_SKY, sky)):
        fits.PrimaryHDU(np.moveaxis(img[::-1], -1, 0).astype(np.float32)).writeto(tmp_path / name)
    return tmp_path, ran, target, sky


def test_stretch_without_sky_runs_once_as_before(siril_identity):
    work, ran, _, _ = siril_identity
    stages.stretch(work)
    assert [r[0] for r in ran] == ["stretch.ssf"]
    assert "save stretched" in ran[0][1] and "savetif stretched" in ran[0][1]
    assert not (work / stages.STRETCH_MASK_JPG).exists()


def test_stretch_with_sky_blends_both_versions(siril_identity, capsys):
    work, ran, target, sky = siril_identity
    stages.stretch(work, sky_src=stages.DENOISED_SKY)
    assert [r[0] for r in ran] == ["stretch.ssf", "stretch_sky.ssf"]
    assert "load denoised.fits" in ran[0][1] and "save stretched_target" in ran[0][1]
    assert "load denoised_sky.fits" in ran[1][1] and "savetif stretched_sky" in ran[1][1]
    tif = tifffile.imread(work / stages.STRETCHED_TIF).astype(np.float32) / 65535
    assert tif.shape == target.shape
    assert np.abs(tif[5, 5] - sky[5, 5]).max() < 1e-4
    assert np.abs(tif[50, 60] - target[50, 60]).max() < 1e-4
    fit = np.moveaxis(fits.getdata(work / stages.STRETCHED_FIT), 0, -1)[::-1]     # back to top-down
    np.testing.assert_allclose(fit, tif, atol=2e-5)
    for p in ("stretched_target.tif", "stretched_target.fit", "stretched_sky.tif", "stretched_sky.fit"):
        assert not (work / p).exists()
    for p in (stages.STRETCHED_JPG, "stretched_target.jpg", "stretched_sky.jpg", stages.STRETCH_MASK_JPG):
        assert (work / p).is_file()
    log = (work / "logs" / "stretch.log").read_text()
    assert "blended after the stretch" in log and "sky from denoised_sky.fits" in log
    assert (work / "logs" / "stretch_sky.log").is_file()


def test_stretch_with_sky_measures_ghs_sp_on_each_version(siril_identity, capsys):
    work, ran, _, _ = siril_identity
    stages.stretch(work, method="ghs", sky_src=stages.DENOISED_SKY)
    sps = [re.search(r"-SP=(\S+)", t).group(1) for _, t in ran]
    assert len(sps) == 2 and sps[0] != sps[1]
    out = capsys.readouterr().out
    assert "sky median of denoised.fits" in out and "sky median of denoised_sky.fits" in out


def test_stretch_names_the_missing_sky_version(siril_identity):
    work, _, _, _ = siril_identity
    (work / stages.DENOISED_SKY).unlink()
    with pytest.raises(stages.tools.StageError, match="sky_strength"):
        stages.stretch(work, sky_src=stages.DENOISED_SKY)

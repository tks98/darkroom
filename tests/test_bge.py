"""Direct ONNX AI background extraction (no GraXpert CLI subprocess)."""
from __future__ import annotations

from pathlib import Path

import numpy as np
import pytest
from astropy.io import fits

from darkroom import bge, cli, models, stages, tools


class GradientSession:
    """Fake BGE model that returns the smoothed input as the background (echoes a linear ramp)."""

    def __init__(self):
        self.calls = []

    def run(self, _, feed):
        x = feed["gen_input_image"]
        assert x.shape == (1, bge.MODEL_SIZE, bge.MODEL_SIZE, 3)
        assert x.dtype == np.float32
        self.calls.append(x.shape)
        return [x.copy()]


def test_bilinear_resize_preserves_constant_and_linear_ramp():
    y, x = np.mgrid[:64, :96].astype(np.float32)
    img = np.stack([x / 95.0, y / 63.0, np.full_like(x, 0.25)], axis=-1)
    small = bge.bilinear_resize(img, 32, 48)
    assert small.shape == (32, 48, 3)
    np.testing.assert_allclose(small[..., 2], 0.25, atol=1e-6)
    back = bge.bilinear_resize(small, 64, 96)
    assert back.shape == (64, 96, 3)
    # Interior of a linear ramp is reconstructed closely by bilinear resize
    np.testing.assert_allclose(back[4:-4, 4:-4, :2], img[4:-4, 4:-4, :2], atol=0.02)


def test_extract_background_removes_gradient_and_preserves_mean():
    H, W = 128, 192
    y, x = np.mgrid[:H, :W].astype(np.float32)
    grad = (0.05 + 0.04 * (x / W) + 0.02 * (y / H))[..., None]
    img = np.repeat(grad, 3, axis=-1).astype(np.float32)
    sess = GradientSession()
    corrected, bg = bge.extract_background(img, sess, smoothing=0.1, log=lambda m: None)
    assert len(sess.calls) == 1
    assert corrected.shape == img.shape and bg.shape == img.shape
    assert np.isfinite(corrected).all() and np.isfinite(bg).all()
    # Flatness improved substantially in the interior
    assert np.std(corrected[16:-16, 16:-16]) < 0.2 * np.std(img[16:-16, 16:-16])
    # Overall mean preserved by subtraction + mean(bg)
    assert float(corrected.mean()) == pytest.approx(float(img.mean()), abs=0.01)


def test_extract_background_handles_constant_channel():
    img = np.full((64, 64, 3), 0.1, np.float32)
    msgs = []
    corrected, bg = bge.extract_background(img, GradientSession(), smoothing=0.0, log=msgs.append)
    assert np.isfinite(corrected).all() and np.isfinite(bg).all()
    assert len(msgs) == 3


def test_stages_bge_runs_direct_onnx_without_graxpert_cli(tmp_path, monkeypatch):
    work = tmp_path / "work"
    work.mkdir()
    data = np.full((3, 64, 80), 0.2, np.float32)
    fits.PrimaryHDU(data).writeto(work / stages.STACK)

    model = tmp_path / "bge_model.onnx"
    model.write_bytes(b"fake-onnx")
    monkeypatch.setenv("DARKROOM_BGE_MODEL", str(model))
    # GraXpert CLI must never be needed when the BGE model file is present
    monkeypatch.setattr(tools, "graxpert", lambda: tmp_path / "no-graxpert")

    class FakeOrt:
        __version__ = "1.32.0"

        @staticmethod
        def get_available_providers():
            return ["CPUExecutionProvider"]

        class InferenceSession:
            def __init__(self, path, providers):
                assert Path(path) == model
                self._prov = providers

            def get_providers(self):
                return list(self._prov)

            def run(self, _, feed):
                return [feed["gen_input_image"].copy()]

    import sys
    monkeypatch.setitem(sys.modules, "onnxruntime", FakeOrt)
    stages.bge(work, smoothing=0.2, cpu=True)
    assert (work / stages.BGE).is_file()
    assert (work / stages.BGE_BACKGROUND).is_file()
    assert stages.tool_versions(work, "bge")["graxpert_bge_model"] == models.BGE_VERSION
    assert cli.build_parser().parse_args(["bge", "--work", str(work), "--cpu"]).cpu is True


def test_bge_providers_skips_coreml_but_keeps_cuda():
    prov, backend = bge.bge_providers(False, ["CoreMLExecutionProvider", "CPUExecutionProvider"])
    assert prov == ["CPUExecutionProvider"] and backend == "CPU"
    prov, backend = bge.bge_providers(False, ["CUDAExecutionProvider", "CPUExecutionProvider"])
    assert backend == "CUDA" and prov[0] == "CUDAExecutionProvider"
    prov, backend = bge.bge_providers(True, ["CUDAExecutionProvider", "CPUExecutionProvider"])
    assert prov == ["CPUExecutionProvider"] and backend == "CPU"

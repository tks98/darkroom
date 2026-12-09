"""Native image stretch stage (ccm balance, asinh -human, GHS/ght -human, linked MTF
autostretch, HSL saturation, and FITS/TIFF/JPEG export) — zero Siril subprocess.

Reimplements Siril 1.4's exact stretch math (GPL-3, ``filters/asinh.c``, ``filters/ght.c``,
``filters/mtf.c``, ``filters/saturation.c``, and ``core/arithm.h`` ``rgbblend``).
"""
from __future__ import annotations

import math
import time
from pathlib import Path
from typing import Callable

import numpy as np
import tifffile
from astropy.io import fits
from PIL import Image

from . import config, tools
from .denoise import check_finite, write_fits_atomic

MAD_NORM = 1.4826
# Rec. 709 human luminance weights (Siril asinh.c / ght.c -human)
LUM_R, LUM_G, LUM_B = 0.2126, 0.7152, 0.0722


def _rgbblend(sf: np.ndarray, tf: np.ndarray, m_cb: float = 1.0) -> np.ndarray:
    """Vectorized Siril ``rgbblend`` (``core/arithm.h``) on `(3, H, W)` float32 arrays.

    Blends luminance-preserving stretched RGB ``sf`` toward per-channel stretched ``tf``
    whenever any channel of ``sf`` exceeds 1.0, preventing highlight hue shifts.
    """
    sfmax = np.maximum(np.maximum(sf[0], sf[1]), sf[2])
    tfmax = np.maximum(np.maximum(tf[0], tf[1]), tf[2])
    d = sfmax - tfmax
    cond = (tfmax + m_cb * d > 1.0) & (d != 0.0)
    safe_d = np.where(d != 0.0, d, 1.0)
    cand = (1.0 - tfmax) / safe_d
    k = np.where(cond, np.minimum(m_cb, cand), m_cb).astype(np.float32)
    out = (1.0 - k)[None] * tf + k[None] * sf
    return np.clip(out, 0.0, 1.0).astype(np.float32, copy=False)


def apply_asinh_human(img: np.ndarray, beta: float, offset: float = 0.0) -> np.ndarray:
    """Siril ``asinh -human <beta>`` with ``clip_mode = RGBBLEND`` on `(3, H, W)` float32."""
    beta = float(beta)
    if beta <= 0.0:
        return np.clip(img, 0.0, 1.0).astype(np.float32, copy=True)
    inv_1mo = 1.0 / max(1.0 - offset, 1e-12)
    prime = np.maximum(0.0, (img.astype(np.float32, copy=False) - offset) * inv_1mo)
    asinh_beta = math.asinh(beta)

    x = LUM_R * prime[0] + LUM_G * prime[1] + LUM_B * prime[2]
    safe_x = np.where(x > 0.0, x, 1.0)
    k = np.where(x > 0.0, np.arcsinh(beta * safe_x) / (safe_x * asinh_beta), 0.0).astype(np.float32)
    sf = np.maximum(0.0, prime * k[None])
    tf = np.where(prime > 0.0, np.arcsinh(beta * prime) / asinh_beta, 0.0).astype(np.float32)
    return _rgbblend(sf, tf)


def _ght_eval_scalar_curve(x: np.ndarray, D: float, B: float, LP: float, SP: float, HP: float) -> np.ndarray:
    """Vectorized Siril ``STRETCH_PAYNE_NORMAL`` (``filters/ght.c`` ``GHTsetup`` + ``GHT``)."""
    x = np.clip(x, 0.0, 1.0).astype(np.float64, copy=False)
    if D == 0.0:
        return x.astype(np.float32)

    if B == -1.0:
        qlp = -math.log1p(D * (SP - LP))
        q0 = qlp - D * LP / (1.0 + D * (SP - LP))
        qwp = math.log1p(D * (HP - SP))
        q1 = qwp + D * (1.0 - HP) / (1.0 + D * (HP - SP))
        q = 1.0 / (q1 - q0)
        b1 = D * q / (1.0 + D * (SP - LP))
        a2, b2, c2, d2 = (-q0) * q, -q, 1.0 + D * SP, -D
        a3, b3, c3, d3 = (-q0) * q, q, 1.0 - D * SP, D
        a4 = (qwp - q0 - D * HP / (1.0 + D * (HP - SP))) * q
        b4 = q * D / (1.0 + D * (HP - SP))
        res1 = a2 + b2 * np.log(np.maximum(c2 + d2 * x, 1e-30))
        res2 = a3 + b3 * np.log(np.maximum(c3 + d3 * x, 1e-30))
    elif B < 0.0:
        b = -B
        qlp = (1.0 - (1.0 + D * b * (SP - LP)) ** ((b - 1.0) / b)) / (b - 1.0)
        q0 = qlp - D * LP * ((1.0 + D * b * (SP - LP)) ** (-1.0 / b))
        qwp = ((1.0 + D * b * (HP - SP)) ** ((b - 1.0) / b) - 1.0) / (b - 1.0)
        q1 = qwp + D * (1.0 - HP) * ((1.0 + D * b * (HP - SP)) ** (-1.0 / b))
        q = 1.0 / (q1 - q0)
        b1 = D * ((1.0 + D * b * (SP - LP)) ** (-1.0 / b)) * q
        a2, b2, c2, d2, e2 = (1.0 / (b - 1.0) - q0) * q, -q / (b - 1.0), 1.0 + D * b * SP, -D * b, (b - 1.0) / b
        a3, b3, c3, d3, e3 = (-1.0 / (b - 1.0) - q0) * q, q / (b - 1.0), 1.0 - D * b * SP, D * b, (b - 1.0) / b
        a4 = (qwp - q0 - D * HP * ((1.0 + D * b * (HP - SP)) ** (-1.0 / b))) * q
        b4 = D * ((1.0 + D * b * (HP - SP)) ** (-1.0 / b)) * q
        res1 = a2 + b2 * np.power(np.maximum(c2 + d2 * x, 1e-30), e2)
        res2 = a3 + b3 * np.power(np.maximum(c3 + d3 * x, 1e-30), e3)
    elif B == 0.0:
        qlp = math.exp(-D * (SP - LP))
        q0 = qlp - D * LP * math.exp(-D * (SP - LP))
        qwp = 2.0 - math.exp(-D * (HP - SP))
        q1 = qwp + D * (1.0 - HP) * math.exp(-D * (HP - SP))
        q = 1.0 / (q1 - q0)
        b1 = D * math.exp(-D * (SP - LP)) * q
        a2, b2, c2, d2 = -q0 * q, q, -D * SP, D
        a3, b3, c3, d3 = (2.0 - q0) * q, -q, D * SP, -D
        a4 = (qwp - q0 - D * HP * math.exp(-D * (HP - SP))) * q
        b4 = D * math.exp(-D * (HP - SP)) * q
        res1 = a2 + b2 * np.exp(c2 + d2 * x)
        res2 = a3 + b3 * np.exp(c3 + d3 * x)
    else:
        qlp = (1.0 + D * B * (SP - LP)) ** (-1.0 / B)
        q0 = qlp - D * LP * ((1.0 + D * B * (SP - LP)) ** (-(1.0 + B) / B))
        qwp = 2.0 - (1.0 + D * B * (HP - SP)) ** (-1.0 / B)
        q1 = qwp + D * (1.0 - HP) * ((1.0 + D * B * (HP - SP)) ** (-(1.0 + B) / B))
        q = 1.0 / (q1 - q0)
        b1 = D * ((1.0 + D * B * (SP - LP)) ** (-(1.0 + B) / B)) * q
        a2, b2, c2, d2, e2 = -q0 * q, q, 1.0 + D * B * SP, -D * B, -1.0 / B
        a3, b3, c3, d3, e3 = (2.0 - q0) * q, -q, 1.0 - D * B * SP, D * B, -1.0 / B
        a4 = (qwp - q0 - D * HP * ((1.0 + D * B * (HP - SP)) ** (-(B + 1.0) / B))) * q
        b4 = D * ((1.0 + D * B * (HP - SP)) ** (-(B + 1.0) / B)) * q
        res1 = a2 + b2 * np.power(np.maximum(c2 + d2 * x, 1e-30), e2)
        res2 = a3 + b3 * np.power(np.maximum(c3 + d3 * x, 1e-30), e3)

    out = np.where(x < LP, b1 * x, np.where(x < SP, res1, np.where(x < HP, res2, a4 + b4 * x)))
    return np.clip(out, 0.0, 1.0).astype(np.float32)


def apply_ght_human(img: np.ndarray, D: float, B: float, SP: float, HP: float, LP: float = 0.0) -> np.ndarray:
    """Siril ``ght -D=D -B=B -SP=SP -HP=HP -human`` with ``clip_mode = RGBBLEND``.

    Siril's CLI ``ght -D=<d>`` internally maps ``D_eff = exp(D) - 1`` (matching Siril
    ``process_ght_args`` in ``core/command.c``).
    """
    if D <= 0.0:
        return np.clip(img, 0.0, 1.0).astype(np.float32, copy=True)
    # Siril's GHT parameter D in CLI is passed as ln(1 + D_internal) -> D_internal = exp(D) - 1
    d_eff = math.expm1(float(D))
    clamped = np.clip(img, 0.0, 1.0).astype(np.float32, copy=False)
    fbar = LUM_R * clamped[0] + LUM_G * clamped[1] + LUM_B * clamped[2]
    sfbar = _ght_eval_scalar_curve(fbar, d_eff, float(B), float(LP), float(SP), float(HP))
    stretch_factor = sfbar / np.maximum(fbar, np.float32(1e-30))
    sf = clamped * stretch_factor[None]
    tf = np.stack(
        [_ght_eval_scalar_curve(clamped[c], d_eff, float(B), float(LP), float(SP), float(HP)) for c in range(3)],
        axis=0,
    )
    return _rgbblend(sf, tf)


def _mtf_scalar(x: float, m: float) -> float:
    if x <= 0.0:
        return 0.0
    if x >= 1.0:
        return 1.0
    return ((m - 1.0) * x) / ((2.0 * m - 1.0) * x - m)


def apply_linked_autostretch(img: np.ndarray, shadows_clip: float = -2.5, target_bg: float = 0.10) -> np.ndarray:
    """Siril ``autostretch -linked <shadows_clip> <target_bg>`` (``filters/mtf.c``)."""
    meds = []
    mads = []
    for c in range(3):
        ch = img[c]
        m = float(np.median(ch))
        d = float(MAD_NORM * np.median(np.abs(ch - m)))
        if d == 0.0:
            d = 0.001
        meds.append(m)
        mads.append(d)

    c0 = sum(m + shadows_clip * d for m, d in zip(meds, mads)) / 3.0
    if c0 < 0.0:
        c0 = 0.0
    m2 = sum(meds) / 3.0 - c0
    mid = _mtf_scalar(m2, float(target_bg))

    inv_range = 1.0 / max(1.0 - c0, 1e-12)
    xp = np.clip((img.astype(np.float32, copy=False) - np.float32(c0)) * np.float32(inv_range), 0.0, 1.0)
    m_f = np.float32(mid)
    out = ((m_f - np.float32(1.0)) * xp) / ((np.float32(2.0) * m_f - np.float32(1.0)) * xp - m_f)
    return np.clip(out, 0.0, 1.0).astype(np.float32, copy=False)


def apply_saturation(img: np.ndarray, amount: float, bg_factor: float = 1.5) -> np.ndarray:
    """Siril ``satu <amount> <bg_factor>`` (``filters/saturation.c`` HSL saturation above bg)."""
    if amount == 0.0:
        return img
    g = img[1]
    bg = float((np.median(g) + np.std(g)) * bg_factor) if bg_factor > 0.0 else 0.0
    r, g_ch, b = img[0], img[1], img[2]
    cmax = np.maximum(np.maximum(r, g_ch), b)
    cmin = np.minimum(np.minimum(r, g_ch), b)
    delta = cmax - cmin
    lum = 0.5 * (cmax + cmin)

    active = (lum > bg) & (delta > 1e-7) & (lum > 1e-7) & (lum < 1.0 - 1e-7)
    if not np.any(active):
        return img

    # Exact HSL saturation scaling: S' = clip(S * (1 + amount), 0, 1), preserving H and L.
    # For any RGB pixel with fixed (H, L), scaling S by factor `f = S' / S` is simply:
    #   rgb' = L + f * (rgb - L)
    # (mathematically identical to RGB -> HSL -> S*mult -> RGB, 10x faster and branch-free!).
    denom = 1.0 - np.abs(2.0 * lum - 1.0)
    s_old = np.where(active, delta / np.maximum(denom, 1e-7), 0.0)
    s_new = np.clip(s_old * (1.0 + float(amount)), 0.0, 1.0)
    scale = np.where(active & (s_old > 1e-7), s_new / np.maximum(s_old, 1e-7), 1.0).astype(np.float32)

    out = np.empty_like(img, dtype=np.float32)
    out[0] = np.clip(lum + scale * (r - lum), 0.0, 1.0)
    out[1] = np.clip(lum + scale * (g_ch - lum), 0.0, 1.0)
    out[2] = np.clip(lum + scale * (b - lum), 0.0, 1.0)
    return out


def run(
    src: Path,
    work: Path,
    *,
    output: str = "stretched",
    asinh: float = 25.0,
    shadows: float = -2.5,
    target_bg: float = 0.10,
    sat: float = 0.35,
    method: str = "asinh",
    ghs_d: float = 4.0,
    ghs_b: float = 12.0,
    ghs_hp: float = 0.9,
    ghs_sp: float | str = "auto",
    balance: str | tuple[float, float, float] = "1,1,1",
    log: Callable = print,
) -> None:
    """Native stretch stage writing ``<output>.fit``, ``<output>.tif``, and ``<output>.jpg``."""
    t0 = time.perf_counter()
    bal = config.parse_balance(balance) if isinstance(balance, str) else tuple(float(v) for v in balance)

    with fits.open(src) as hdul:
        hdr = hdul[0].header.copy()
        data = hdul[0].data
    if data is None:
        raise tools.StageError(f"{src}: no image data")
    if data.dtype.kind in "ui":
        img = data.astype(np.float32) / 65535.0
    else:
        img = np.asarray(data, dtype=np.float32)
    if img.ndim != 3 or img.shape[0] != 3:
        raise tools.StageError(f"{src}: expected 3-channel RGB FITS, got shape {img.shape}")

    # 1. Optional cosmetic white balance (ccm)
    if bal != (1.0, 1.0, 1.0):
        img = np.clip(img * np.asarray(bal, dtype=np.float32)[:, None, None], 0.0, 1.0)

    # 2. First stretch: asinh -human or ght -human
    if method == "ghs":
        if ghs_sp == "auto":
            from .stages import sky_level
            sp = sky_level(src, bal)
            if not 0.0 <= sp <= ghs_hp:
                raise tools.StageError(
                    f"the sky level of {src.name} is {sp:.4g}, outside 0 to [stretch] ghs_hp ({ghs_hp:g})"
                )
            log(f"[darkroom] ghs SP = {sp:g} (auto: sky median of {src.name})")
        else:
            sp = float(ghs_sp)
            log(f"[darkroom] ghs SP = {sp:g} (set)")
        img = apply_ght_human(img, D=float(ghs_d), B=float(ghs_b), SP=sp, HP=float(ghs_hp))
    elif method == "asinh":
        img = apply_asinh_human(img, beta=float(asinh))
    else:
        raise tools.StageError(f'[stretch] method should be "asinh" or "ghs", got {method!r}')

    # 3. Linked MTF autostretch
    img = apply_linked_autostretch(img, shadows_clip=float(shadows), target_bg=float(target_bg))

    # 4. Saturation above background
    if sat != 0.0:
        img = apply_saturation(img, amount=float(sat), bg_factor=1.5)

    check_finite(img, "stretch")

    # 5. Atomic FITS, 16-bit TIFF (StarNet input), and quality-95 JPEG preview
    work = Path(work)
    hdr["HISTORY"] = f"darkroom native stretch ({method})"
    write_fits_atomic(fits.PrimaryHDU(img.astype(np.float32, copy=False), header=hdr), work / f"{output}.fit")

    rgb_hwc = np.moveaxis(np.clip(img, 0.0, 1.0), 0, -1)
    # Match Siril's FITS -> TIFF/JPEG row orientation: flip BOTTOM-UP (or unmarked Siril SPCC)
    # FITS arrays to top-down display order, but keep TOP-DOWN FITS arrays as-is.
    roworder = str(hdr.get("ROWORDER", "")).strip().upper()
    rgb_disp = np.ascontiguousarray(rgb_hwc if roworder == "TOP-DOWN" else rgb_hwc[::-1])

    tif_dst = work / f"{output}.tif"
    tmp_tif = tools.temp_beside(tif_dst)
    try:
        tifffile.imwrite(tmp_tif, np.round(rgb_disp * 65535.0).astype(np.uint16), photometric="rgb")
        tmp_tif.replace(tif_dst)
    except BaseException:
        tmp_tif.unlink(missing_ok=True)
        raise

    jpg_dst = work / f"{output}.jpg"
    tmp_jpg = tools.temp_beside(jpg_dst)
    try:
        Image.fromarray(np.round(rgb_disp * 255.0).astype(np.uint8)).save(tmp_jpg, format="JPEG", quality=95)
        tmp_jpg.replace(jpg_dst)
    except BaseException:
        tmp_jpg.unlink(missing_ok=True)
        raise

    log(f"stretch: native ({method}) done in {time.perf_counter() - t0:.2f}s")

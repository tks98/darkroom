"""Morphological star reduction for a stretched RGB FITS (values 0..1).

The non-StarNet fallback, ported unchanged from the hand-run star_reduce.py.

1. Star mask: white top-hat of luminance (keeps features smaller than
   radius px, so the galaxy core/arms/M32/M110 are not masked), thresholded
   against the background noise, grown and feathered.
2. Inside the mask, blend toward a grey-eroded (minimum-filtered) image, which
   shrinks star discs while the soft mask edges keep it seamless.
"""
from __future__ import annotations

import numpy as np
from scipy import ndimage as ndi


def disk(r):
    y, x = np.ogrid[-r:r + 1, -r:r + 1]
    return x * x + y * y <= r * r


def reduce_stars(img, amount=0.85, iters=2, radius=6, k=4.0):
    """img: 3 x H x W float32. Returns (out, mask, sig)."""
    if not (0 <= amount <= 1):
        raise ValueError(f"amount should be in 0..1, got {amount!r}")
    if iters < 0:
        raise ValueError(f"iters should be >= 0, got {iters!r}")
    if radius < 1:
        raise ValueError(f"radius should be >= 1, got {radius!r}")
    if k <= 0:
        raise ValueError(f"k should be > 0, got {k!r}")
    img = np.asarray(img, dtype=np.float32)
    if img.ndim != 3 or img.shape[0] != 3:
        raise ValueError(f"expected a 3 x H x W RGB image, got shape {img.shape}")
    L = img.mean(axis=0)

    # 1. star mask
    th = ndi.white_tophat(L, footprint=disk(radius))
    med = float(np.median(th))
    sig = float(1.4826 * np.median(np.abs(th - med)))
    if sig > 0:
        mask = th > med + k * sig
        mask = ndi.binary_opening(mask, structure=np.ones((2, 2)))          # drop single noisy pixels
        mask = ndi.binary_dilation(mask, structure=disk(2), iterations=1)   # cover the star halo
        mask = ndi.gaussian_filter(mask.astype(np.float32), 1.5)
        mask = np.clip(mask * 1.5, 0, 1) * amount
    else:
        mask = np.zeros(L.shape, dtype=np.float32)

    # 2. erode each channel and blend through the mask
    if iters == 0 or amount == 0:
        return img.copy(), mask, sig
    er = img.copy()
    for c in range(3):
        for _ in range(iters):
            er[c] = ndi.grey_erosion(er[c], footprint=disk(1))
    out = img * (1 - mask) + er * mask
    return out, mask, sig


def run(src, dst, amount=0.85, iters=2, radius=6, k=4.0, mask_path=None, log=print):
    from astropy.io import fits
    from .denoise import check_finite, write_fits_atomic

    with fits.open(src) as h:
        hdr, data = h[0].header.copy(), h[0].data
    if data is None:
        raise ValueError(f"{src}: no image data")
    img = data.astype(np.float32) / 65535.0 if data.dtype.kind in "ui" else data.astype(np.float32)
    out, mask, sig = reduce_stars(img, amount, iters, radius, k)
    check_finite(out, "star-reduce")

    log(f"noise sigma {sig:.5f}, masked fraction {(mask > 0.05).mean():.3f}")
    hdr["HISTORY"] = f"star_reduce amount={amount} iters={iters} radius={radius} k={k}"
    write_fits_atomic(fits.PrimaryHDU(out.astype(np.float32), header=hdr), dst)
    if mask_path:
        write_fits_atomic(fits.PrimaryHDU(mask.astype(np.float32)), mask_path)

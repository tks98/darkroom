"""Native local plate solver + Spectrophotometric Color Calibration (SPCC).

Eliminates Siril's subprocess and VizieR network dependency from ``darkroom color``:

1. Reads star positions, Gaia G magnitudes, and 343-bin XP sampled spectra (336–1020 nm)
   from darkroom's local Gaia DR3 XP catalogue (``gaia_xp.py``).
2. Plate-solves ``bge.fits`` locally via scale-constrained triangle geometric matching +
   RANSAC + nonlinear TAN-WCS refinement (handling arbitrary field rotation and parity).
3. Loads the sensor QE, filter transmission (or narrowband top-hat), and white-reference
   curves from ``siril-spcc-database`` (local Siril install or cached in ``<cache>/siril-spcc-database``).
4. Runs circular aperture photometry on matched Gaia XP stars, integrates each star's
   expected R/G/B photon flux through the instrument response (Akima interpolation, matching
   Siril ``algos/spcc.c`` and ``algos/photometric_cc.c``), fits the Image-vs-Catalog R/G and
   B/G ratios via Siegel's repeated median, and applies white-balance + robust background
   neutralization atomically to ``spcc.fit``.
"""
from __future__ import annotations

import json
import math
import os
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

import numpy as np
from astropy.io import fits
from scipy.integrate import trapezoid
from scipy.interpolate import Akima1DInterpolator
from scipy.ndimage import maximum_filter
from scipy.spatial import cKDTree
from scipy.stats import siegelslopes

from . import config, gaia_xp, siril, tools
from .denoise import check_finite, write_fits_atomic

XPSAMPLED_WL = np.arange(336.0, 1022.0, 2.0, dtype=np.float64)  # 343 points: 336..1020 nm
SPCC_DB_URL = "https://gitlab.com/free-astro/siril-spcc-database.git"
MAD_NORM = 1.4826


# ---------------------------------------------------------------------------
# SPCC database lookup & curve loading
# ---------------------------------------------------------------------------

def spcc_db_dir(log: Callable = print) -> Path:
    """Locate ``siril-spcc-database`` (env var, darkroom cache, Siril install, or shallow clone)."""
    env = os.environ.get("DARKROOM_SPCC_DB")
    if env:
        p = Path(env).expanduser()
        if p.is_dir():
            return p
        raise tools.StageError(f"DARKROOM_SPCC_DB directory not found: {p}")

    candidates = [tools.cache_dir() / "siril-spcc-database"]
    if tools.is_macos():
        candidates.append(
            Path("~/Library/Application Support/org.siril.Siril/siril-spcc-database").expanduser()
        )
    else:
        candidates.append(
            Path(tools._xdg("XDG_DATA_HOME", "~/.local/share")).expanduser() / "siril" / "siril-spcc-database"
        )
        candidates.append(siril.config_dir().parent / "siril-spcc-database")

    for c in candidates:
        if (c / "osc_sensors").is_dir() and (c / "wb_refs").is_dir():
            return c

    dst = candidates[0]
    log(f"color: cloning siril-spcc-database into {dst}...")
    dst.parent.mkdir(parents=True, exist_ok=True)
    tmp = dst.with_name(dst.name + f".{os.getpid()}.tmp")
    try:
        subprocess.run(
            ["git", "clone", "--depth", "1", SPCC_DB_URL, str(tmp)],
            check=True,
            capture_output=True,
            text=True,
        )
        tmp.replace(dst)
    except Exception as e:
        import shutil
        shutil.rmtree(tmp, ignore_errors=True)
        raise tools.StageError(
            f"could not obtain siril-spcc-database ({e}); install Siril or set DARKROOM_SPCC_DB"
        ) from None
    return dst


def _parse_curve(obj: dict) -> np.ndarray:
    """Interpolate one SPCC JSON object's (wavelength, values) onto ``XPSAMPLED_WL`` (nm)."""
    wl_obj = obj["wavelength"]
    val_obj = obj["values"]
    unit = str(wl_obj["units"]).strip().lower()
    scale = {"nm": 1.0, "micrometer": 1000.0, "um": 1000.0, "angstrom": 0.1, "m": 1.0e9}.get(unit)
    if scale is None:
        raise tools.StageError(f"SPCC curve {obj.get('name')!r}: unsupported wavelength unit {unit!r}")
    x = np.asarray(wl_obj["value"], dtype=np.float64) * scale
    y = np.asarray(val_obj["value"], dtype=np.float64) / float(val_obj["range"])
    order = np.argsort(x)
    x, y = x[order], y[order]
    # Remove duplicate x entries (Akima1DInterpolator requires strictly increasing x)
    uniq = np.concatenate([[True], np.diff(x) > 1e-9])
    x, y = x[uniq], y[uniq]
    interp = Akima1DInterpolator(x, y)
    out = np.zeros_like(XPSAMPLED_WL)
    inside = (XPSAMPLED_WL >= x[0]) & (XPSAMPLED_WL <= x[-1])
    out[inside] = np.maximum(0.0, interp(XPSAMPLED_WL[inside]))
    return out


def _iter_spcc_objects(folder: Path):
    for p in sorted(folder.glob("*.json")):
        if "schema" in p.name.lower():
            continue
        try:
            data = json.loads(p.read_text())
        except (OSError, ValueError):
            continue
        items = data if isinstance(data, list) else [data]
        yield p, items


def load_osc_sensor(db: Path, name: str) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Return (R, G, B) QE curves on ``XPSAMPLED_WL`` for ``name``."""
    target = name.strip().lower()
    for _, items in _iter_spcc_objects(db / "osc_sensors"):
        if not items:
            continue
        models = {str(o.get("model", "")).strip().lower() for o in items}
        names = {str(o.get("name", "")).strip().lower() for o in items}
        if target in models or target in names:
            chans: dict[str, np.ndarray] = {}
            for o in items:
                ch = str(o.get("channel", "")).strip().upper()
                if ch in ("RED", "GREEN", "BLUE"):
                    chans[ch] = _parse_curve(o)
            if len(chans) == 3:
                return chans["RED"], chans["GREEN"], chans["BLUE"]
    raise tools.StageError(f"SPCC OSC sensor {name!r} not found in {db / 'osc_sensors'}")


def load_osc_filter(db: Path, name: str) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """Return (R, G, B) filter transmission curves on ``XPSAMPLED_WL`` for ``name``."""
    target = name.strip().lower()
    if target in ("none", "no filter", "no filter (ideal)", ""):
        ones = np.ones_like(XPSAMPLED_WL)
        return ones, ones.copy(), ones.copy()
    for sub in ("osc_filters", "osc_lpf"):
        folder = db / sub
        if not folder.is_dir():
            continue
        for _, items in _iter_spcc_objects(folder):
            for o in items:
                if target in (
                    str(o.get("name", "")).strip().lower(),
                    str(o.get("model", "")).strip().lower(),
                ):
                    curve = _parse_curve(o)
                    return curve, curve.copy(), curve.copy()
    raise tools.StageError(f"SPCC OSC filter {name!r} not found in {db / 'osc_filters'}")


def load_white_ref(db: Path, name: str) -> np.ndarray:
    """Return white-reference relative photon spectrum on ``XPSAMPLED_WL`` for ``name``
    (converting energy flux F_λ to relative photon count via ``* λ``, matching Siril spcc_json.c)."""
    target = name.strip().lower()
    for _, items in _iter_spcc_objects(db / "wb_refs"):
        for o in items:
            if target in (
                str(o.get("name", "")).strip().lower(),
                str(o.get("model", "")).strip().lower(),
            ):
                curve = _parse_curve(o)
                return curve * XPSAMPLED_WL
    raise tools.StageError(f"SPCC white reference {name!r} not found in {db / 'wb_refs'}")


def _integrate_band(y: np.ndarray, min_wl: float = 336.0, max_wl: float = 1020.0) -> float:
    """Integrate ``y`` defined on ``XPSAMPLED_WL`` over ``[min_wl, max_wl]``."""
    if min_wl <= XPSAMPLED_WL[0] and max_wl >= XPSAMPLED_WL[-1]:
        return float(trapezoid(y, XPSAMPLED_WL))
    interp = Akima1DInterpolator(XPSAMPLED_WL, y)
    lo = max(float(min_wl), float(XPSAMPLED_WL[0]))
    hi = min(float(max_wl), float(XPSAMPLED_WL[-1]))
    if hi <= lo:
        return 0.0
    xs = np.linspace(lo, hi, max(16, int(math.ceil((hi - lo) * 2)) + 1))
    return float(trapezoid(np.maximum(0.0, interp(xs)), xs))


# ---------------------------------------------------------------------------
# Gnomonic (TAN) projection & local plate solver
# ---------------------------------------------------------------------------

@dataclass
class TanWCS:
    crval1: float  # RA deg at reference pixel
    crval2: float  # Dec deg at reference pixel
    crpix1: float  # 1-based FITS X reference pixel
    crpix2: float  # 1-based FITS Y reference pixel
    cd: np.ndarray  # 2x2 CD matrix in deg/pixel

    def sky_to_pixel(self, ra_deg: np.ndarray, dec_deg: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
        """Project (ra, dec) in degrees to 0-based (x, y) pixel coordinates."""
        ra = np.radians(ra_deg)
        dec = np.radians(dec_deg)
        ra0 = math.radians(self.crval1)
        dec0 = math.radians(self.crval2)
        sin_d0, cos_d0 = math.sin(dec0), math.cos(dec0)
        sin_d, cos_d = np.sin(dec), np.cos(dec)
        dra = ra - ra0
        cos_dra = np.cos(dra)
        denom = sin_d0 * sin_d + cos_d0 * cos_d * cos_dra
        denom = np.where(np.abs(denom) < 1e-12, np.nan, denom)
        xi_deg = np.degrees(cos_d * np.sin(dra) / denom)
        eta_deg = np.degrees((cos_d0 * sin_d - sin_d0 * cos_d * cos_dra) / denom)
        inv_cd = np.linalg.inv(self.cd)
        dx = inv_cd[0, 0] * xi_deg + inv_cd[0, 1] * eta_deg
        dy = inv_cd[1, 0] * xi_deg + inv_cd[1, 1] * eta_deg
        return dx + (self.crpix1 - 1.0), dy + (self.crpix2 - 1.0)

    def pixel_to_sky(self, x: float, y: float) -> tuple[float, float]:
        """Unproject 0-based (x, y) pixel to (ra_deg, dec_deg)."""
        dx = x - (self.crpix1 - 1.0)
        dy = y - (self.crpix2 - 1.0)
        xi = math.radians(float(self.cd[0, 0] * dx + self.cd[0, 1] * dy))
        eta = math.radians(float(self.cd[1, 0] * dx + self.cd[1, 1] * dy))
        ra0 = math.radians(self.crval1)
        dec0 = math.radians(self.crval2)
        rho = math.hypot(xi, eta)
        if rho < 1e-15:
            return self.crval1 % 360.0, self.crval2
        c = math.atan(rho)
        sin_c, cos_c = math.sin(c), math.cos(c)
        sin_d0, cos_d0 = math.sin(dec0), math.cos(dec0)
        dec = math.asin(max(-1.0, min(1.0, cos_c * sin_d0 + (eta * sin_c * cos_d0) / rho)))
        ra = ra0 + math.atan2(xi * sin_c, rho * cos_d0 * cos_c - eta * sin_d0 * sin_c)
        return math.degrees(ra) % 360.0, math.degrees(dec)

    @property
    def pixel_scale_arcsec(self) -> float:
        return float(math.sqrt(abs(np.linalg.det(self.cd))) * 3600.0)


def _tan_project_deg(ra_deg: np.ndarray, dec_deg: np.ndarray, ra0: float, dec0: float) -> tuple[np.ndarray, np.ndarray]:
    ra = np.radians(ra_deg)
    dec = np.radians(dec_deg)
    r0, d0 = math.radians(ra0), math.radians(dec0)
    sin_d0, cos_d0 = math.sin(d0), math.cos(d0)
    sin_d, cos_d = np.sin(dec), np.cos(dec)
    dra = ra - r0
    denom = sin_d0 * sin_d + cos_d0 * cos_d * np.cos(dra)
    xi = np.degrees(cos_d * np.sin(dra) / denom)
    eta = np.degrees((cos_d0 * sin_d - sin_d0 * cos_d * np.cos(dra)) / denom)
    return xi, eta


def detect_stars(lum: np.ndarray, max_stars: int = 160) -> tuple[np.ndarray, np.ndarray, float]:
    """Detect isolated stars in 2D float luminance ``lum`` -> (xy [N,2], flux [N], median_fwhm)."""
    h, w = lum.shape
    sample = lum[::2, ::2]
    sample = sample[sample > 0]
    med = float(np.median(sample)) if sample.size else 0.0
    mad = float(MAD_NORM * np.median(np.abs(sample - med))) if sample.size else 0.0
    thresh = med + max(10.0 * mad, 1e-5)

    lmax = maximum_filter(lum, size=9)
    border = 12
    # Keep bright/saturated stars for plate solving (SPCC photometry rejects saturated stars separately)
    mask = (lum == lmax) & (lum > thresh)
    mask[:border, :] = False
    mask[-border:, :] = False
    mask[:, :border] = False
    mask[:, -border:] = False
    ys, xs = np.nonzero(mask)
    if ys.size == 0:
        return np.empty((0, 2)), np.empty(0), 3.0
    order = np.argsort(lum[ys, xs])[::-1]
    ys, xs = ys[order], xs[order]

    r = 6
    yy, xx = np.mgrid[-r : r + 1, -r : r + 1]
    pts, fluxes, fwhms, rounds = [], [], [], []
    for y, x in zip(ys, xs):
        if len(pts) >= max_stars * 2:
            break
        patch = lum[y - r : y + r + 1, x - r : x + r + 1].astype(np.float64)
        ring = np.concatenate([patch[0, :], patch[-1, :], patch[1:-1, 0], patch[1:-1, -1]])
        bg = float(np.median(ring))
        w_img = np.clip(patch - bg, 0.0, None)
        peak = float(w_img[r, r])
        if peak <= 5.0 * max(mad, 1e-6):
            continue
        core = np.where(w_img >= 0.15 * peak, w_img, 0.0)
        fl = float(core.sum())
        if fl <= 0.0:
            continue
        cx = float((core * xx).sum() / fl)
        cy = float((core * yy).sum() / fl)
        if abs(cx) > 2.5 or abs(cy) > 2.5:
            continue
        dx, dy = xx - cx, yy - cy
        mxx = float((core * dx * dx).sum() / fl)
        myy = float((core * dy * dy).sum() / fl)
        mxy = float((core * dx * dy).sum() / fl)
        tr = mxx + myy
        disc = max(0.0, (mxx - myy) ** 2 + 4.0 * mxy * mxy)
        lam1 = 0.5 * (tr + math.sqrt(disc))
        lam2 = 0.5 * (tr - math.sqrt(disc))
        if lam1 <= 0.05 or lam2 <= 0.05:
            continue
        fwhm = 2.3548 * math.sqrt(0.5 * (lam1 + lam2)) / 0.87
        rnd = math.sqrt(lam2 / lam1)
        if 1.0 <= fwhm <= 16.0 and rnd >= 0.55:
            pts.append((float(x) + cx, float(y) + cy))
            fluxes.append(fl)
            fwhms.append(fwhm)
            rounds.append(rnd)
    if not pts:
        return np.empty((0, 2)), np.empty(0), 3.0
    med_fwhm = float(np.median(fwhms))
    # Reject extended galaxy cores (much wider than field stars) before plate-solving
    keep = [i for i, fw in enumerate(fwhms) if fw <= max(med_fwhm * 2.2, 6.0)][:max_stars]
    if not keep:
        keep = list(range(min(len(pts), max_stars)))
    return (
        np.asarray([pts[i] for i in keep], dtype=np.float64),
        np.asarray([fluxes[i] for i in keep], dtype=np.float64),
        med_fwhm,
    )


def _build_triangles(pts: np.ndarray, max_n: int = 40, min_side: float = 25.0):
    """Build scale- and rotation-invariant triangles (b/a, c/a, a, ordered vertex indices),
    ordered by max vertex index so brightest compact subsets are tested first."""
    n = min(len(pts), max_n)
    feats = []
    sides = []
    verts = []
    for k in range(2, n):
        for j in range(1, k):
            djk = math.hypot(pts[j, 0] - pts[k, 0], pts[j, 1] - pts[k, 1])
            if djk < min_side:
                continue
            for i in range(j):
                dij = math.hypot(pts[i, 0] - pts[j, 0], pts[i, 1] - pts[j, 1])
                dik = math.hypot(pts[i, 0] - pts[k, 0], pts[i, 1] - pts[k, 1])
                if dij < min_side or dik < min_side:
                    continue
                pairs = sorted([(djk, i), (dik, j), (dij, k)], key=lambda t: t[0], reverse=True)
                a, b, c = pairs[0][0], pairs[1][0], pairs[2][0]
                if b / a > 0.99 or c / a < 0.15:
                    continue
                feats.append((b / a, c / a))
                sides.append(a)
                verts.append((pairs[0][1], pairs[1][1], pairs[2][1]))
    if not feats:
        return np.empty((0, 2)), np.empty(0), []
    return np.asarray(feats, dtype=np.float64), np.asarray(sides, dtype=np.float64), verts


def _fit_affine_2d(src: np.ndarray, dst: np.ndarray) -> np.ndarray:
    """Solve 2x3 affine matrix M mapping [sx, sy, 1] -> [dx, dy]."""
    A = np.column_stack([src, np.ones(len(src), dtype=np.float64)])
    mx, *_ = np.linalg.lstsq(A, dst[:, 0], rcond=None)
    my, *_ = np.linalg.lstsq(A, dst[:, 1], rcond=None)
    return np.vstack([mx, my])


def plate_solve(
    img_xy: np.ndarray,
    cat_ra: np.ndarray,
    cat_dec: np.ndarray,
    cat_mag: np.ndarray,
    ra0: float,
    dec0: float,
    width: int,
    height: int,
    focal_mm: float,
    pixel_um: float,
) -> tuple[TanWCS, int, float]:
    """Locally plate-solve ``img_xy`` against Gaia catalogue stars around ``(ra0, dec0)``.

    Returns ``(TanWCS, n_inliers, rms_px)``.
    """
    if len(img_xy) < 6 or len(cat_ra) < 6:
        raise tools.StageError(f"plate solve: too few stars ({len(img_xy)} image, {len(cat_ra)} catalogue)")

    scale_deg_per_px = math.degrees((pixel_um * 1e-3) / focal_mm)
    # Sort catalogue stars brightest first and project onto tangent plane in approximate pixels
    order = np.argsort(cat_mag)
    cat_ra = cat_ra[order]
    cat_dec = cat_dec[order]
    xi_deg, eta_deg = _tan_project_deg(cat_ra, cat_dec, ra0, dec0)
    cat_px = np.column_stack([xi_deg / scale_deg_per_px, eta_deg / scale_deg_per_px])

    # Keep catalogue stars within a tight margin around the image diagonal so the brightest N
    # catalogue stars actually overlap the field of view (rather than sitting 3 degrees away).
    diag = math.hypot(width, height)
    keep = np.hypot(cat_px[:, 0], cat_px[:, 1]) <= diag * 0.65
    cat_ra, cat_dec, cat_px = cat_ra[keep], cat_dec[keep], cat_px[keep]
    if len(cat_px) < 6:
        raise tools.StageError("plate solve: too few catalogue stars inside search radius")

    # Build triangles on the brightest ~40 image stars and ~75 catalogue stars
    img_feats, img_sides, img_verts = _build_triangles(img_xy, max_n=40, min_side=30.0)
    cat_feats, cat_sides, cat_verts = _build_triangles(cat_px, max_n=75, min_side=30.0)
    if len(img_feats) == 0 or len(cat_feats) == 0:
        raise tools.StageError("plate solve: could not build star triangles")

    cat_tree = cKDTree(cat_feats)
    img_tree_all = cKDTree(img_xy)
    cat_xy_eval = cat_px[: min(len(cat_px), 350)]

    best_M = None
    best_inliers = 0
    best_pairs: tuple[np.ndarray, np.ndarray] | None = None

    # Query top matching triangles, filtering by known pixel scale (±6%) to crush false positives
    neighbors_list = cat_tree.query_ball_point(img_feats, r=0.008)
    checked = 0
    for idx_i, cand_list in enumerate(neighbors_list):
        if not cand_list:
            continue
        ai = img_sides[idx_i]
        vi = img_verts[idx_i]
        p_img = img_xy[list(vi)]
        for idx_c in cand_list:
            ratio = ai / cat_sides[idx_c]
            if not (0.94 <= ratio <= 1.06):
                continue
            vc = cat_verts[idx_c]
            p_cat = cat_px[list(vc)]
            M = _fit_affine_2d(p_cat, p_img)
            # Reject non-conformal (sheared) affines; allow either parity (det > 0 or det < 0)
            a00, a01 = M[0, 0], M[0, 1]
            a10, a11 = M[1, 0], M[1, 1]
            s1 = math.hypot(a00, a10)
            s2 = math.hypot(a01, a11)
            if not (0.94 <= s1 <= 1.06 and 0.94 <= s2 <= 1.06):
                continue
            ortho = abs(a00 * a01 + a10 * a11) / max(s1 * s2, 1e-9)
            if ortho > 0.04:
                continue

            # Verify hypothesis across brightest catalogue stars
            pred = cat_xy_eval @ M[:, :2].T + M[:, 2]
            in_bounds = (
                (pred[:, 0] >= 0) & (pred[:, 0] < width) &
                (pred[:, 1] >= 0) & (pred[:, 1] < height)
            )
            if int(in_bounds.sum()) < max(8, best_inliers):
                continue
            sub_idx = np.nonzero(in_bounds)[0]
            dists, nn = img_tree_all.query(pred[sub_idx], distance_upper_bound=4.0)
            ok = np.isfinite(dists)
            n_ok = int(ok.sum())
            checked += 1
            if n_ok > best_inliers:
                best_inliers = n_ok
                best_M = M
                best_pairs = (sub_idx[ok], nn[ok])
                if best_inliers >= min(45, len(img_xy) // 2):
                    break
        if best_inliers >= min(45, len(img_xy) // 2) or checked >= 25000:
            break

    if best_M is None or best_pairs is None or best_inliers < 6:
        raise tools.StageError(
            f"local plate solve failed (best {best_inliers} matched stars around RA {ra0:.3f}, Dec {dec0:+.3f})"
        )

    # Iteratively refine exact TAN WCS centered at image center (width/2, height/2)
    crpix1 = width * 0.5 + 0.5
    crpix2 = height * 0.5 + 0.5
    # Initial WCS from affine M at (ra0, dec0)
    cd = np.linalg.inv(best_M[:, :2]) * scale_deg_per_px
    # Shift CRPIX/CRVAL to exact image center
    inv_m = np.linalg.inv(best_M[:, :2])
    c_tan = inv_m @ (np.array([crpix1 - 1.0, crpix2 - 1.0]) - best_M[:, 2]) * scale_deg_per_px
    tmp_wcs = TanWCS(ra0, dec0, 1.0, 1.0, np.eye(2) * scale_deg_per_px)
    crval1, crval2 = tmp_wcs.pixel_to_sky(c_tan[0] / scale_deg_per_px, c_tan[1] / scale_deg_per_px)
    wcs = TanWCS(crval1, crval2, crpix1, crpix2, cd)

    rms = 0.0
    n_final = best_inliers
    for tol in (5.0, 2.5, 1.5):
        px, py = wcs.sky_to_pixel(cat_ra, cat_dec)
        in_b = (px >= 4) & (px < width - 4) & (py >= 4) & (py < height - 4) & np.isfinite(px)
        c_idx = np.nonzero(in_b)[0]
        if c_idx.size < 6:
            break
        pred = np.column_stack([px[c_idx], py[c_idx]])
        dists, nn = img_tree_all.query(pred, distance_upper_bound=tol)
        ok = np.isfinite(dists)
        if int(ok.sum()) < 6:
            break
        matched_cat = c_idx[ok]
        matched_img = nn[ok]
        xi, eta = _tan_project_deg(cat_ra[matched_cat], cat_dec[matched_cat], wcs.crval1, wcs.crval2)
        dx = img_xy[matched_img, 0] - (crpix1 - 1.0)
        dy = img_xy[matched_img, 1] - (crpix2 - 1.0)
        A = np.column_stack([dx, dy, np.ones_like(dx)])
        cx, *_ = np.linalg.lstsq(A, xi, rcond=None)
        cy, *_ = np.linalg.lstsq(A, eta, rcond=None)
        # Update CRVAL to eliminate residual tangent-plane offset at (crpix1, crpix2)
        new_cd = np.array([[cx[0], cx[1]], [cy[0], cy[1]]], dtype=np.float64)
        # Apply small (cx[2], cy[2]) shift at center to CRVAL
        shift_wcs = TanWCS(wcs.crval1, wcs.crval2, 1.0, 1.0, np.eye(2))
        new_ra, new_dec = shift_wcs.pixel_to_sky(cx[2], cy[2])
        wcs = TanWCS(new_ra, new_dec, crpix1, crpix2, new_cd)
        px2, py2 = wcs.sky_to_pixel(cat_ra[matched_cat], cat_dec[matched_cat])
        errs = np.hypot(px2 - img_xy[matched_img, 0], py2 - img_xy[matched_img, 1])
        rms = float(np.sqrt(np.mean(errs * errs)))
        n_final = int(matched_cat.size)

    return wcs, n_final, rms


# ---------------------------------------------------------------------------
# Aperture photometry + SPCC white-balance & background neutralization
# ---------------------------------------------------------------------------

def _aperture_flux(img: np.ndarray, x: float, y: float, r_ap: float, r_in: float, r_out: float) -> np.ndarray | None:
    """Measure background-subtracted circular aperture flux in R, G, B at (x, y).
    Returns None if star is near edge, saturated, or low SNR."""
    _, h, w = img.shape
    ix, iy = int(round(x)), int(round(y))
    pad = int(math.ceil(r_out)) + 2
    if ix < pad or ix >= w - pad or iy < pad or iy >= h - pad:
        return None
    sub = img[:, iy - pad : iy + pad + 1, ix - pad : ix + pad + 1].astype(np.float64)
    # Re-center slightly on local luminance peak within ±2 px to tolerate sub-pixel WCS error
    lum = 0.2126 * sub[0] + 0.7152 * sub[1] + 0.0722 * sub[2]
    yy, xx = np.mgrid[-pad : pad + 1, -pad : pad + 1]
    inner_box = (np.abs(xx) <= 3) & (np.abs(yy) <= 3)
    annulus = (xx * xx + yy * yy >= r_in * r_in) & (xx * xx + yy * yy <= r_out * r_out)
    bg_lum = float(np.median(lum[annulus]))
    w_box = np.where(inner_box, np.clip(lum - bg_lum, 0.0, None), 0.0)
    w_sum = float(w_box.sum())
    if w_sum <= 0.0:
        return None
    dx_c = float((w_box * xx).sum() / w_sum)
    dy_c = float((w_box * yy).sum() / w_sum)
    if abs(dx_c) > 2.5 or abs(dy_c) > 2.5:
        return None

    r2 = (xx - dx_c) ** 2 + (yy - dy_c) ** 2
    ap_mask = r2 <= r_ap * r_ap
    ann_mask = (r2 >= r_in * r_in) & (r2 <= r_out * r_out)

    # Reject saturated stars (> 0.85 in any channel inside aperture)
    if float(sub[:, ap_mask].max()) > 0.85:
        return None

    fluxes = np.empty(3, dtype=np.float64)
    for c in range(3):
        ann_vals = sub[c, ann_mask]
        bg = float(np.median(ann_vals))
        bg_sig = float(MAD_NORM * np.median(np.abs(ann_vals - bg)))
        fl = float((sub[c, ap_mask] - bg).sum())
        if fl <= max(10.0 * bg_sig * math.sqrt(int(ap_mask.sum())), 1e-6):
            return None
        fluxes[c] = fl
    return fluxes


def _robust_channel_bg(plane: np.ndarray, t0: float = -2.8, t1: float = 2.0) -> float:
    """Siril's ``get_stats_coefficients`` robust median within ``[med + t0*σ, med + t1*σ]``."""
    s = plane[::2, ::2].ravel()
    s = s[np.isfinite(s) & (s > 0.0)]
    if s.size == 0:
        return 0.0
    med = float(np.median(s))
    sig = float(MAD_NORM * np.median(np.abs(s - med)))
    lo = med + t0 * sig
    hi = med + t1 * sig
    sel = s[(s >= lo) & (s <= hi)]
    return float(np.median(sel)) if sel.size else med


def run(
    src: Path,
    dst: Path,
    *,
    sensor: str = "Sony IMX585",
    filt: str = "UV/IR Block",
    focal: float = 160.0,
    pixel: float = 2.9,
    whiteref: str = "Average Spiral Galaxy",
    narrowband: str = "none",
    log: Callable = print,
) -> dict:
    """Native local platesolve + SPCC on ``src`` (``bge.fits``), writing ``dst`` (``spcc.fit``)."""
    t0 = time.perf_counter()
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
    _, height, width = img.shape

    field = gaia_xp.field_of(src, focal, pixel)
    if field is None:
        raise tools.StageError(
            f"{src.name} has no RA/DEC sky position in its FITS header; cannot plate-solve locally"
        )
    radius = max(gaia_xp.search_radius(field), 1.0)
    gaia_xp.ensure(field.ra, field.dec, radius, log=log)
    store = gaia_xp.Store()
    cat = store.query_disc(field.ra, field.dec, radius)
    if len(cat["ra"]) < 6:
        raise tools.StageError(
            f"local Gaia XP catalogue returned only {len(cat['ra'])} stars around "
            f"RA {field.ra:.3f}, Dec {field.dec:+.3f}"
        )

    # 1. Local TAN-WCS plate solve
    t_ps = time.perf_counter()
    lum = (0.2126 * img[0] + 0.7152 * img[1] + 0.0722 * img[2]).astype(np.float32)
    img_xy, _, med_fwhm = detect_stars(lum, max_stars=160)
    wcs, n_match, rms_px = plate_solve(
        img_xy,
        cat["ra"],
        cat["dec"],
        cat["mag"],
        field.ra,
        field.dec,
        width,
        height,
        focal,
        pixel,
    )
    log(
        f"color: local plate solve matched {n_match} Gaia stars (RMS {rms_px:.2f} px, "
        f"scale {wcs.pixel_scale_arcsec:.2f}\"/px, center RA {wcs.crval1:.4f}, Dec {wcs.crval2:+.4f}) "
        f"in {time.perf_counter() - t_ps:.2f}s"
    )

    # Ensure local Gaia XP covers the solved center too (if pointing shifted slightly)
    if not store.covers(wcs.crval1, wcs.crval2, radius * 0.65):
        gaia_xp.ensure(wcs.crval1, wcs.crval2, radius, log=log)
        cat = store.query_disc(wcs.crval1, wcs.crval2, radius)

    # 2. Load SPCC sensor, filter (or narrowband), and white-reference response curves
    db = spcc_db_dir(log=log)
    sens_r, sens_g, sens_b = load_osc_sensor(db, sensor)
    nb_bands = config.parse_narrowband(narrowband)
    if nb_bands is not None:
        resp = [sens_r, sens_g, sens_b]
        wl_ranges = [(wl - bw * 0.5, wl + bw * 0.5) for (wl, bw) in nb_bands]
    else:
        filt_r, filt_g, filt_b = load_osc_filter(db, filt)
        resp = [sens_r * filt_r, sens_g * filt_g, sens_b * filt_b]
        wl_ranges = [(336.0, 1020.0)] * 3

    white_spec = load_white_ref(db, whiteref)
    white_flux = [_integrate_band(resp[c] * white_spec, *wl_ranges[c]) for c in range(3)]
    if any(f <= 0.0 for f in white_flux):
        raise tools.StageError("SPCC white-reference integration returned zero flux; check sensor/filter")
    wrg = white_flux[0] / white_flux[1]
    wbg = white_flux[2] / white_flux[1]

    # 3. Aperture photometry on matched Gaia XP stars & expected spectrophotometric ratios
    px, py = wcs.sky_to_pixel(cat["ra"], cat["dec"])
    margin = 20
    in_img = (
        np.isfinite(px) & np.isfinite(py) &
        (px >= margin) & (px < width - margin) &
        (py >= margin) & (py < height - margin)
    )
    idxs = np.nonzero(in_img)[0]
    # Brightest 1500 stars inside the image (matching Siril's photometry depth)
    if idxs.size > 1500:
        idxs = idxs[np.argsort(cat["mag"][idxs])[:1500]]

    r_ap = max(4.0, 2.0 * med_fwhm)
    r_in = max(7.0, 3.0 * med_fwhm)
    r_out = r_in + 10.0

    # Precompute discrete trapezoid integration weights per channel on XPSAMPLED_WL
    ch_weights = []
    for c in range(3):
        lo, hi = wl_ranges[c]
        if nb_bands is not None:
            # Fine integration handled via _integrate_band per star for narrowband
            ch_weights.append(None)
        else:
            # Trapezoid weights on uniform 2 nm grid * response[c] * wavelength (photon count)
            w_trap = np.full_like(XPSAMPLED_WL, 2.0)
            w_trap[0] = 1.0
            w_trap[-1] = 1.0
            ch_weights.append(resp[c] * XPSAMPLED_WL * w_trap)

    irg_list, ibg_list, crg_list, cbg_list = [], [], [], []
    for i in idxs:
        fl_img = _aperture_flux(img, float(px[i]), float(py[i]), r_ap, r_in, r_out)
        if fl_img is None:
            continue
        spec = cat["flux"][i]
        if not np.isfinite(spec).all() or float(spec.max()) <= 0.0:
            continue
        if nb_bands is not None:
            rel_phot = spec * XPSAMPLED_WL
            ref_fl = [_integrate_band(resp[c] * rel_phot, *wl_ranges[c]) for c in range(3)]
        else:
            ref_fl = [float(np.dot(ch_weights[c], spec)) for c in range(3)]
        if ref_fl[0] <= 0.0 or ref_fl[1] <= 0.0 or ref_fl[2] <= 0.0:
            continue
        irg_list.append(fl_img[0] / fl_img[1])
        ibg_list.append(fl_img[2] / fl_img[1])
        crg_list.append(ref_fl[0] / ref_fl[1])
        cbg_list.append(ref_fl[2] / ref_fl[1])

    n_good = len(irg_list)
    if n_good < 5:
        raise tools.StageError(
            f"SPCC: only {n_good} photometrically valid Gaia XP stars found (need >= 5)"
        )

    irg = np.asarray(irg_list, dtype=np.float64)
    ibg = np.asarray(ibg_list, dtype=np.float64)
    crg = np.asarray(crg_list, dtype=np.float64)
    cbg = np.asarray(cbg_list, dtype=np.float64)

    # Siegel's repeated median linear fit (matching Siril photometric_cc.c lines 556-587)
    res_rg = siegelslopes(irg, crg)
    res_bg = siegelslopes(ibg, cbg)
    brg, arg = float(res_rg.slope), float(res_rg.intercept)
    bbg, abg = float(res_bg.slope), float(res_bg.intercept)
    denom_r = arg + brg * wrg
    denom_b = abg + bbg * wbg
    if not (math.isfinite(denom_r) and math.isfinite(denom_b) and denom_r > 0 and denom_b > 0):
        raise tools.StageError("SPCC linear fit produced invalid white-balance slope")

    kr = 1.0 / denom_r
    kg = 1.0
    kb = 1.0 / denom_b
    maxk = max(kr, kg, kb)
    kw = np.array([kr / maxk, kg / maxk, kb / maxk], dtype=np.float64)

    # 4. Robust background neutralization & WB application (matching Siril apply_photometric_color_correction)
    bg = np.array([_robust_channel_bg(img[c]) for c in range(3)], dtype=np.float64)
    bg_mean = float(bg.mean())
    offset = -bg * kw + bg_mean

    out = np.empty_like(img, dtype=np.float32)
    for c in range(3):
        out[c] = (img[c] * float(kw[c]) + float(offset[c])).astype(np.float32, copy=False)
    check_finite(out, "color")

    # Write WCS & SPCC provenance into FITS header. Preserve existing ROWORDER if set,
    # otherwise mark TOP-DOWN so both native stretch and Siril know pixels are not flipped.
    if "ROWORDER" not in hdr:
        hdr["ROWORDER"] = "TOP-DOWN"
    hdr["CTYPE1"] = "RA---TAN"
    hdr["CTYPE2"] = "DEC--TAN"
    hdr["EQUINOX"] = 2000.0
    hdr["CRVAL1"] = float(wcs.crval1)
    hdr["CRVAL2"] = float(wcs.crval2)
    hdr["CRPIX1"] = float(wcs.crpix1)
    hdr["CRPIX2"] = float(wcs.crpix2)
    hdr["CD1_1"] = float(wcs.cd[0, 0])
    hdr["CD1_2"] = float(wcs.cd[0, 1])
    hdr["CD2_1"] = float(wcs.cd[1, 0])
    hdr["CD2_2"] = float(wcs.cd[1, 1])
    hdr["RA"] = float(wcs.crval1)
    hdr["DEC"] = float(wcs.crval2)
    hdr["FOCALLEN"] = float((pixel * 1e-3) / math.radians(wcs.pixel_scale_arcsec / 3600.0))
    hdr["XPIXSZ"] = float(pixel)
    hdr["YPIXSZ"] = float(pixel)
    hdr["HISTORY"] = (
        f"darkroom native SPCC ({n_good} Gaia XP stars, sensor={sensor}, "
        f"filter={filt if nb_bands is None else narrowband}, whiteref={whiteref})"
    )
    write_fits_atomic(fits.PrimaryHDU(out, header=hdr), dst)

    elapsed = time.perf_counter() - t0
    log(
        f"color: native SPCC ({n_good} stars) K=[{kw[0]:.3f}, {kw[1]:.3f}, {kw[2]:.3f}] "
        f"B=[{offset[0]:+.4e}, {offset[1]:+.4e}, {offset[2]:+.4e}] in {elapsed:.2f}s"
    )
    return {
        "n_matched": n_match,
        "rms_px": rms_px,
        "n_spcc_stars": n_good,
        "kw": kw.tolist(),
        "offset": offset.tolist(),
        "elapsed": elapsed,
    }

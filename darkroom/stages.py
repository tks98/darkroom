"""Pipeline stages. Each reads/writes fixed filenames inside the work directory."""
from __future__ import annotations

import hashlib
import json
import re
import shutil
from pathlib import Path

from . import __version__, siril, tools
from .finish import FinishParams, parse_center, parse_crop_spec

STAGES = ["stack", "bge", "color", "denoise", "deconv", "stretch", "starnet", "finish"]

# Fixed filenames inside the work directory.
STACK = "stack.fit"
BGE = "bge.fits"
BGE_BACKGROUND = "bge_background.fits"
SPCC = "spcc.fit"
DENOISED = "denoised.fits"
DECONVOLVED = "deconvolved.fits"
STRETCHED_FIT = "stretched.fit"
STRETCHED_TIF = "stretched.tif"
STRETCHED_JPG = "stretched.jpg"
# [denoise] sky_strength > 0: a second, more strongly denoised version for the sky
DENOISED_SKY = "denoised_sky.fits"
DECONVOLVED_SKY = "deconvolved_sky.fits"
STRETCH_TARGET = "stretched_target"     # the two versions stretched separately (only the .jpg is kept)
STRETCH_SKY = "stretched_sky"
STRETCH_MASK_JPG = "stretched_mask.jpg"  # preview of the blend mask (white = target version)
STARLESS = "starless.tif"
FINAL = "final"
PROCESS = "process"

# Version of each stage's own maths and scripts. Bump a stage's number in any change that
# changes its output, so work dirs made by an older darkroom rerun that stage (and the stages
# after it). A record without one (made before these numbers existed) counts as version 1.
ALGORITHM = {"stack": 1, "bge": 1, "color": 1, "denoise": 1, "deconv": 1, "stretch": 1,
             "starnet": 1, "finish": 1}

FITS_SUFFIXES = (".fit", ".fits", ".fts")       # compared in lower case


def is_fits(p: Path) -> bool:
    return Path(p).suffix.lower() in FITS_SUFFIXES


def fits_files(folder: Path) -> list[Path]:
    """The FITS files (.fit, .fits, .fts in any case) directly inside ``folder``; no hidden files."""
    folder = Path(folder)
    return sorted(p for p in folder.iterdir()
                  if is_fits(p) and not p.name.startswith(".") and p.is_file())


def select_subs(subs: Path, sub_glob: str = "*.fit") -> tuple[list[Path], bool]:
    """The subs to stack: the FITS files in ``subs`` that match ``sub_glob`` or, when none does,
    every FITS file there (as `darkroom init` does). Returns (files, whether sub_glob matched)."""
    from . import darks
    every = fits_files(subs)
    chosen = [p for p in every if darks.matches(p.name, sub_glob)]      # as init surveys them
    return (chosen, True) if chosen else (every, False)


def selection_digest(files: list[Path]) -> str:
    """A short digest of the names of the selected subs (sorted), for the stack record."""
    return hashlib.sha1("\n".join(sorted(p.name for p in files)).encode()).hexdigest()[:16]


def _abs(p) -> Path:
    return Path(p).expanduser().resolve()


# ------------------------------------------------------------------- stack

def process_dir(work: Path) -> Path:
    return _abs(work) / PROCESS


def _has_sequence(process: Path) -> bool:
    return process.is_dir() and (any(process.glob("*.seq")) or any(process.glob("*.fit")))


def remove_process(work: Path, log=print) -> None:
    """Delete <work>/process (darkroom's own intermediate frames)."""
    process = process_dir(work)
    if process.is_symlink():
        process.unlink()
    elif process.is_dir():
        shutil.rmtree(process)
    else:
        return
    log(f"removed {process}")


def stack(work: Path, subs: Path, dark: Path | None, framing: str = "min", keep_fwhm: float = 90,
          keep_round: float = 90, clean: bool = False, force: bool = False, reuse: bool = False,
          out: str = "stack", sub_glob: str = "*.fit", keep_bkg: float = 100,
          keep_stars: float = 100, mosaic: bool = False, focal: float = 160.0, pixel: float = 2.9,
          mosaic_crop: str = "rotate", bias: Path | None = None, flat: Path | None = None,
          backend: str = "siril") -> None:
    """dark=None stacks without dark subtraction. ``bias`` (used only without a dark: the dark
    contains the bias) and ``flat`` are master files too. ``reuse`` re-frames and re-stacks the
    registered sequence already in <work>/process instead of starting from the subs.
    ``mosaic`` plate-solves every frame (with ``focal`` and ``pixel``) instead of registering
    them against one reference, stacks them onto one canvas (framing is always max) and crops
    it to the area with data everywhere (``mosaic_crop``: "rotate", "rect" or "none", see mosaic.py)."""
    work = _abs(work)
    if Path(out).name != out:
        raise tools.StageError("--out is a basename inside the work directory, not a path")
    use_rust, rust_bin = _resolve_stack_backend(backend, mosaic=mosaic, reuse=reuse)
    if use_rust:
        _stack_rust(work, subs, dark, bias=bias, flat=flat, framing=framing, keep_fwhm=keep_fwhm,
                    keep_round=keep_round, keep_bkg=keep_bkg, keep_stars=keep_stars, out=out,
                    sub_glob=sub_glob, focal=focal, pixel=pixel, rust_bin=rust_bin)
        return
    process = work / PROCESS
    if mosaic:
        framing = "max"
    values = {"PROCESS": str(process), "STACK": str(work / out),
              "FRAMING": framing, "KEEP_FWHM": siril.fmt_num(keep_fwhm), "KEEP_ROUND": siril.fmt_num(keep_round),
              "MAXIMIZE": "1" if framing == "max" else ""}
    more = ""                                   # extra seqapplyreg filters; none at the default 100%
    if keep_bkg < 100:
        more += f"-filter-bkg={siril.fmt_num(keep_bkg)}% "
    if keep_stars < 100:
        more += f"-filter-nbstars={siril.fmt_num(keep_stars)}% "
    if more:
        values["MORE_FILTERS"] = more
    if mosaic:
        del values["FRAMING"], values["MAXIMIZE"]
    if reuse:
        if force:
            raise tools.StageError("--force and --reuse-registration contradict each other")
        if not (process / "pp_light_.seq").is_file():
            raise tools.StageError(f"nothing to reuse: no registered sequence (pp_light_.seq) in {process}")
        name = "mosaic_stack.ssf" if mosaic else "restack.ssf"
    else:
        subs = _abs(subs)
        if not subs.is_dir():
            raise tools.StageError(f"subs directory not found: {subs}")
        sub_files, matched = select_subs(subs, sub_glob)
        if not sub_files:
            raise tools.StageError(f"no FITS files (*.fit, *.fits, *.fts) in {subs}")
        every = fits_files(subs)
        if not matched:
            print(f"stack: no file in {subs} matches {sub_glob}; stacking every FITS file there "
                  f"({len(sub_files)})", flush=True)
        elif len(every) > len(sub_files):
            extra = sorted({p.name for p in every} - {p.name for p in sub_files})
            print(f"stack: {len(extra)} FITS file(s) in {subs} do not match {sub_glob} and are not "
                  f"stacked (e.g. {extra[0]})", flush=True)
        if dark is not None and bias is not None:
            raise tools.StageError("the lights are calibrated with a master dark or a master bias, not both")
        masters = {}
        for kind, path in (("dark", dark), ("bias", bias), ("flat", flat)):
            if path is not None:
                masters[kind] = tools.require_file(_abs(path), f"master {kind}")
        dark, bias, flat = masters.get("dark"), masters.get("bias"), masters.get("flat")
        calib = {"DARK": str(dark) if dark else "", "BIAS": str(bias) if bias else "",
                 "FLAT": str(flat) if flat else ""}
        if _has_sequence(process):
            if not force:
                raise tools.StageError(
                    f"{process} already holds frames from an earlier stack run, and stacking into it would "
                    "mix the two. Pass --force to delete that folder and stack from scratch, or "
                    "--reuse-registration to re-frame and re-stack the frames already there.")
            remove_process(work)
        process.mkdir(parents=True, exist_ok=True)
        siril_subs = stage_subs(subs, process, sub_files)
        if mosaic:
            _mosaic_solve(work, sub_files, siril_subs, calib, focal, pixel)
            name = "mosaic_stack.ssf"
        else:
            warn_if_mosaic(sub_files, focal, pixel)
            values |= {"SUBS": str(siril_subs), **calib}
            name = "stack.ssf"
    script = siril.render_file(name, work, values)
    log = tools.logs_dir(work) / "stack.log"
    stacked = work / f"{out}.fit"
    if mosaic:
        stacked.unlink(missing_ok=True)       # so a failed run cannot leave the old crop looking current
        (work / f"{out}_full.fit").unlink(missing_ok=True)
    siril.run_script(script, log)
    tools.check_outputs([stacked], log)
    kept = frames_kept(log)
    if kept:
        print(f"stack: {kept[0]} frames stacked" + (f" of {kept[1]}" if kept[1] else ""), flush=True)
    if mosaic:
        from . import mosaic as mo
        with open(log, "a") as f:
            def say(m):
                print(m, flush=True)
                f.write(f"[darkroom] {m}\n")
            if mosaic_crop == "none":
                say(f"mosaic: not cropped ([stack] mosaic_crop = \"none\"); the parts of {stacked.name} "
                    "without data are 0, which the later stages do not expect")
            else:
                mo.crop_to_data(stacked, work / f"{out}_full.fit", mode=mosaic_crop, log=say)
    if clean:
        remove_process(work)


MOSAIC_SOLVE_LOG = "stack_solve.log"


def solved_count(log_text: str) -> tuple[int, int] | None:
    """(frames solved, frames included) from Siril's last seqplatesolve summary. Siril's
    "successfully platesolved" count already includes frames that were solved before and skipped."""
    m = re.findall(r"(\d+) images successfully platesolved out of (\d+) included", log_text)
    if not m:
        return None
    done, total = map(int, m[-1])
    return done, total


def sequence_length(seq: Path) -> int:
    """Number of images in a Siril .seq file (its 'S' line: name, start, number of images, ...)."""
    for line in Path(seq).read_text(errors="replace").splitlines():
        parts = line.split()
        if len(parts) >= 4 and parts[0] == "S":
            return int(parts[3])
    raise tools.StageError(f"cannot read the number of images from {seq}")


def _mosaic_solve(work: Path, sub_files: list[Path], siril_subs: Path, calib: dict[str, str],
                  focal: float, pixel: float) -> None:
    """Calibrate and plate-solve every frame of a mosaic: prefill Siril's catalogue cache from
    the subs' headers, solve, and if Siril still could not get some catalogues, fetch those
    and solve the remaining frames again."""
    from . import catalog as cat, mosaic as mo
    say = lambda m: print(m, flush=True)
    try:
        mo.prefill(sub_files, focal, pixel, mo.LIMIT_MAG, log=say)
    except (tools.StageError, ValueError, OSError) as e:
        say(f"mosaic: could not prefill the star catalogues ({e}); Siril will download them itself")
    process = work / PROCESS
    base = {"PROCESS": str(process), "MAG": siril.fmt_num(mo.LIMIT_MAG), "FOCAL": siril.fmt_num(focal),
            "PIXEL": siril.fmt_num(pixel)}
    first = siril.render_file("mosaic_solve.ssf", work, base | {
        "SUBS": str(siril_subs), **calib, "FORCE": "-force ", "FRAMES": ""})
    log = tools.logs_dir(work) / MOSAIC_SOLVE_LOG
    error = None
    try:
        siril.run_script(first, log)
    except tools.StageError as e:
        error = e
    text = log.read_text(errors="replace") if log.is_file() else ""
    missing = cat.failed_requests(text)
    if missing:
        if not (process / "pp_light_.seq").is_file():
            raise error or tools.StageError(f"calibration failed; see {log}")
        kept = log.with_name("stack_solve.attempt1.log")
        kept.write_text(text)
        say(f"mosaic: Siril could not get the star catalogue for {len(missing)} pointing(s); "
            "fetching them and solving the remaining frames again")
        try:
            cat.recover(text, log=say)
        except tools.StageError as e:
            say(f"mosaic: catalogue fallback failed ({e}); those frames stay unsolved")
        else:
            again = siril.render_file("mosaic_solve.ssf", work, base | {
                "SUBS": "", "DARK": "", "FRAMES": str(sequence_length(process / "pp_light_.seq"))})
            error = None
            try:
                siril.run_script(again, log)
            except tools.StageError as e:
                error = e
            text = log.read_text(errors="replace")
            with open(log, "a") as f:
                f.write(f"[darkroom] second solve after the catalogue fallback; first log is {kept.name}\n")
    n = solved_count(text)
    if n is None or n[0] == 0:
        detail = f"\n{error}" if error else ("\nlast lines of the log:\n" + tools.tail(log))
        raise tools.StageError(f"mosaic: no frame was plate-solved (see {log}){detail}")
    say(f"mosaic: {n[0]} of {n[1]} frames plate-solved")


def warn_if_mosaic(sub_files: list[Path], focal: float, pixel: float) -> None:
    """Warn when the subs' pointings say mosaic but [stack] mosaic is off."""
    from . import mosaic as mo
    try:
        sp = mo.detect(sub_files, focal, pixel)
    except Exception:           # a warning only: never fail a stack over it
        return
    if sp and sp.is_mosaic:
        print(f"WARNING: these subs look like a mosaic ({sp.describe()}), but [stack] mosaic is off; "
              "frames that do not overlap the reference frame will be dropped. Consider --mosaic.",
              flush=True)


STAGED_SUBS = "subs"


def stage_subs(subs: Path, process: Path, files: list[Path] | None = None, log=print) -> Path:
    """<process>/subs: one symlink per selected sub (``files``, by default every FITS file in
    ``subs``), with the same names. Siril runs `link` there, so it stacks exactly those files,
    never works inside the user's folder, and copes with a read-only one (Siril 1.4.5 on Linux
    refuses to `cd` into a read-only folder, such as subs mounted read-only into a container).
    It is deleted with the rest of <work>/process."""
    staged = process / STAGED_SUBS
    if staged.is_symlink() or staged.is_file():
        staged.unlink()
    elif staged.is_dir():
        shutil.rmtree(staged)
    staged.mkdir(parents=True)
    if files is None:
        files = fits_files(subs)
    for f in files:
        (staged / f.name).symlink_to(Path(subs) / f.name)
    log(f"stack: linked {len(files)} sub(s) from {subs} into {staged}")
    return staged


def _resolve_stack_backend(backend: str, *, mosaic: bool, reuse: bool) -> tuple[bool, Path | None]:
    """Return (use_rust, rust_bin) for [stack] backend = 'siril' | 'rust' | 'auto'."""
    if backend == "siril":
        return False, None
    rust_bin = tools.rust_stack()
    if backend == "auto":
        if mosaic or reuse or rust_bin is None:
            if (mosaic or reuse) and rust_bin is not None:
                why = "--mosaic" if mosaic else "--reuse-registration"
                print(f"stack: {why} requires Siril; using Siril backend", flush=True)
            return False, None
        return True, rust_bin
    if backend != "rust":
        raise tools.StageError(f"unknown stack backend {backend!r} (expected siril, rust, or auto)")
    if mosaic:
        raise tools.StageError('[stack] backend = "rust" does not support --mosaic yet; use --backend siril')
    if reuse:
        raise tools.StageError('[stack] backend = "rust" writes no <work>/process sequence, so '
                               "--reuse-registration requires --backend siril")
    if rust_bin is None:
        raise tools.StageError(
            "darkroom-stack binary not found; build it with "
            "`cargo build --release --manifest-path rust/darkroom-stack/Cargo.toml` "
            "or set DARKROOM_STACK_BIN")
    return True, rust_bin


def _stack_rust(work: Path, subs: Path, dark: Path | None, *, bias: Path | None, flat: Path | None,
                framing: str, keep_fwhm: float, keep_round: float, keep_bkg: float,
                keep_stars: float, out: str, sub_glob: str, focal: float, pixel: float,
                rust_bin: Path) -> None:
    """Run the native Rust/Metal ``darkroom-stack`` backend with zero intermediate disk writes."""
    subs = _abs(subs)
    if not subs.is_dir():
        raise tools.StageError(f"subs directory not found: {subs}")
    sub_files, matched = select_subs(subs, sub_glob)
    if not sub_files:
        raise tools.StageError(f"no FITS files (*.fit, *.fits, *.fts) in {subs}")
    every = fits_files(subs)
    if not matched:
        print(f"stack: no file in {subs} matches {sub_glob}; stacking every FITS file there "
              f"({len(sub_files)})", flush=True)
    elif len(every) > len(sub_files):
        extra = sorted({p.name for p in every} - {p.name for p in sub_files})
        print(f"stack: {len(extra)} FITS file(s) in {subs} do not match {sub_glob} and are not "
              f"stacked (e.g. {extra[0]})", flush=True)
    if dark is not None and bias is not None:
        raise tools.StageError("the lights are calibrated with a master dark or a master bias, not both")
    masters = {}
    for kind, path in (("dark", dark), ("bias", bias), ("flat", flat)):
        if path is not None:
            masters[kind] = tools.require_file(_abs(path), f"master {kind}")
    warn_if_mosaic(sub_files, focal, pixel)

    work.mkdir(parents=True, exist_ok=True)
    stacked = work / f"{out}.fit"
    log = tools.logs_dir(work) / "stack.log"
    log.write_text("")
    cmd = [
        str(rust_bin),
        "--subs", str(subs),
        "--out", str(stacked),
        "--sub-glob", sub_glob,
        "--framing", framing,
        "--keep-fwhm", siril.fmt_num(keep_fwhm),
        "--keep-round", siril.fmt_num(keep_round),
        "--keep-bkg", siril.fmt_num(keep_bkg),
        "--keep-stars", siril.fmt_num(keep_stars),
    ]
    if masters.get("dark"):
        cmd += ["--dark", str(masters["dark"])]
    if masters.get("bias"):
        cmd += ["--bias", str(masters["bias"])]
    if masters.get("flat"):
        cmd += ["--flat", str(masters["flat"])]
    tools.run_tool(cmd, log)
    tools.check_outputs([stacked], log)
    kept = frames_kept(log)
    if kept:
        print(f"stack: {kept[0]} frames stacked" + (f" of {kept[1]}" if kept[1] else ""), flush=True)


def frames_kept(log_path: Path) -> tuple[int, int | None] | None:
    """(stacked, frames in the sequence or None) from a Siril or darkroom-stack log, if it says."""
    try:
        text = Path(log_path).read_text(errors="replace")
    except OSError:
        return None
    done = re.findall(r"(\d+) images have been stacked", text)
    if done:
        total = re.findall(r"\(\d+/(\d+) of the sequence\)|\(\d+ images on (\d+)\)", text)
        n = next((int(x) for t in reversed(total) for x in t if x), None)
        return int(done[-1]), n
    rust = re.findall(r"register:\s*\d+/(\d+)\s+registered,\s*(\d+)\s+kept", text)
    if rust:
        total_n, kept_n = map(int, rust[-1])
        return kept_n, total_n
    return None


# ------------------------------------------------------------ other stages

def bge(work: Path, smoothing: float = 0.1, cpu: bool = False) -> None:
    """Direct AI background extraction via onnxruntime (no GraXpert CLI subprocess)."""
    from . import bge as bg
    work = _abs(work)
    src = tools.require_file(work / STACK, "stack (run `darkroom stack` first)")
    with tools.StageLog(work, "bge") as log:
        bg.run(src, work / BGE, work / BGE_BACKGROUND, smoothing=smoothing, cpu=cpu,
               log_path=log.path, log=log)
    tools.check_outputs([work / BGE, work / BGE_BACKGROUND], log.path)


def narrowband_args(spec) -> str:
    """SPCC's narrowband arguments for a [color] narrowband value ("" for "none")."""
    from .config import parse_narrowband
    bands = parse_narrowband(spec)
    if bands is None:
        return ""
    return " ".join(f"-{c}wl={siril.fmt_num(wl)} -{c}bw={siril.fmt_num(bw)}" for c, (wl, bw) in zip("rgb", bands))


LOCAL_QUERY = "Getting stars from local catalogue"


def _spcc_catalogue(image: Path, focal: float, pixel: float, say=print) -> Path | None:
    """Make darkroom's local copy of SPCC's star spectra cover the field of ``image``
    (fetched once per sky region); its folder, or None to let Siril download them itself."""
    from . import gaia_xp
    field = gaia_xp.field_of(image, focal, pixel)
    if field is None:
        say(f"color: {image.name} has no sky position in its header; Siril will download the SPCC star "
            "spectra itself")
        return None
    try:
        return gaia_xp.ensure(field.ra, field.dec, gaia_xp.search_radius(field), log=say)
    except tools.StageError as e:
        say(f"color: {e}. Siril will try to download them itself")
        return None


def _local_spcc_needs_more(text: str, say=print) -> bool:
    """After a run on the local copy: when the plate-solved field reaches sky the local copy
    does not hold, fetch it and return True (run again). Raises StageError if that fetch fails."""
    from . import gaia_xp
    f = gaia_xp.field_from_log(text)
    if f is None or gaia_xp.Store().covers(*f):
        return False
    say("color: the plate-solved field reaches beyond the local SPCC catalogue; fetching the rest")
    gaia_xp.ensure(*f, log=say)
    return True


def color(work: Path, sensor="Sony IMX585", filt="UV/IR Block", focal=160.0, pixel=2.9,
          catalog="gaia", whiteref="Average Spiral Galaxy", catalog_fallback=True,
          narrowband: str = "none", spcc_local: bool = True, backend: str = "siril") -> None:
    """``narrowband`` ("R/bw,G/bw,B/bw" in nm, or "none") uses SPCC's narrowband mode instead of
    the ``filt`` filter curve, for a dual- or tri-band filter that Siril's database does not list.

    ``spcc_local``: SPCC reads its Gaia star spectra from darkroom's local copy (see gaia_xp),
    which is fetched for the field first, instead of downloading them inside Siril. If that
    fetch fails, Siril downloads them itself as before.

    ``backend``: "siril" (default) or "native" (local Gaia XP plate solve + SPCC without Siril)."""
    from . import catalog as cat
    work = _abs(work)
    tools.require_file(work / BGE, "background-extracted image (run `darkroom bge` first)")
    if backend == "native":
        from . import color as native_color
        with tools.StageLog(work, "color") as log:
            native_color.run(work / BGE, work / SPCC, sensor=sensor, filt=filt, focal=focal,
                             pixel=pixel, whiteref=whiteref, narrowband=narrowband, log=log)
        tools.check_outputs([work / SPCC], log.path)
        return
    if backend != "siril":
        raise tools.StageError(f"unknown color backend {backend!r} (expected siril or native)")
    values = {
        "WORK": str(work), "FOCAL": siril.fmt_num(focal), "PIXEL": siril.fmt_num(pixel),
        "CATALOG": catalog, "SENSOR": sensor, "FILTER": filt, "WHITEREF": whiteref,
        "NARROWBAND": narrowband_args(narrowband),
    }
    log = tools.logs_dir(work) / "color.log"
    spcc = work / SPCC
    local = _spcc_catalogue(work / BGE, focal, pixel) if spcc_local else None

    def attempt() -> None:
        before = spcc.stat().st_mtime_ns if spcc.is_file() else None
        script = siril.render_file("color.ssf", work, values | {
            "SPCC_CATALOGUE": str(local) if local else "",
            "SPCC_SOURCE": " -catalog=localgaia" if local else ""})
        if local:
            with siril.scratch_config() as cfg:
                siril.run_script(script, log, initfile=cfg)
        else:
            siril.run_script(script, log)
        if spcc.is_file() and spcc.stat().st_mtime_ns == before:
            raise tools.StageError(f"Siril did not write {spcc}; last lines of {log}:\n" + tools.tail(log))

    def log_text() -> str:
        return log.read_text(errors="replace") if log.is_file() else ""

    notes = []
    try:
        attempt()
    except tools.StageError as first:
        text = log_text()
        requests = cat.failed_requests(text)
        if not requests and local and LOCAL_QUERY in text:
            # SPCC could not use the local copy: cover the solved field, else go online
            first_log = log.with_name("color.attempt1.log")
            first_log.write_text(text)
            try:
                if not _local_spcc_needs_more(text):
                    raise tools.StageError("the local copy already covers the solved field")
            except tools.StageError as e:
                print(f"color: SPCC failed on the local star spectra ({e}); running it again with "
                      "Siril downloading them itself", flush=True)
                local = None
            try:
                attempt()
            except tools.StageError:
                server = cat.spcc_server_failure(log_text())
                if server:
                    raise tools.StageError(f"color: {server}\n(log: {log})") from None
                raise
            notes.append(f"second attempt; first attempt's log is {first_log.name}")
        elif not requests:
            server = cat.spcc_server_failure(text)
            if server:
                raise tools.StageError(f"color: {server}\n(log: {log})") from None
            raise
        else:
            if not catalog_fallback:
                raise tools.StageError(f"{first}\n(Siril could not download its star catalogue; the fallback "
                                       "that fetches it from the ESA Gaia archive is switched off)") from None
            first_log = log.with_name("color.attempt1.log")
            first_log.write_text(text)
            try:
                written = cat.recover(text)
            except tools.StageError as e:
                raise tools.StageError(f"{first}\ncatalogue fallback also failed: {e}") from None
            if not written:
                raise
            try:
                attempt()
            except tools.StageError as second:
                server = cat.spcc_server_failure(log_text())
                if server:
                    raise tools.StageError(f"color: {server}\n(log: {log})") from None
                raise tools.StageError(
                    f"plate solve failed twice.\nFirst attempt (log kept as {first_log}):\n{first}\n"
                    f"Second attempt, after fetching the catalogue from the ESA Gaia archive:\n{second}") from None
            notes.append("catalogue fallback used: " + ", ".join(str(p) for p in written)
                         + f"; first attempt's log is {first_log.name}")
            print("color: catalogue fallback was used (Siril's catalogue server could not be reached)", flush=True)
    if local:
        text = log_text()
        if LOCAL_QUERY not in text:
            notes.append("Siril did not read the local SPCC catalogue")
        else:
            try:
                again = _local_spcc_needs_more(text)
            except tools.StageError as e:
                again = False
                print(f"color: WARNING: the solved field reaches beyond the local SPCC catalogue and "
                      f"fetching the rest failed ({e}); SPCC used the stars it had", flush=True)
            if again:
                log.with_name("color.attempt1.log").write_text(text)
                attempt()
                notes.append("SPCC ran again after the local catalogue was extended to the solved "
                             "field; first attempt's log is color.attempt1.log")
            notes.append(f"SPCC read its star spectra from the local catalogue in {local}")
    if notes:
        with open(log, "a") as f:
            for n in notes:
                f.write(f"[darkroom] {n}\n")
    tools.check_outputs([spcc], log)


def denoise(work: Path, strength: float = 0.6, cpu: bool = False, sky_strength: float = 0.0) -> None:
    """``sky_strength`` > 0 also writes denoised_sky.fits at that strength, for the sky."""
    from . import denoise as dn
    work = _abs(work)
    src = tools.require_file(work / SPCC, "colour-calibrated image (run `darkroom color` first)")
    sky = (work / DENOISED_SKY, sky_strength) if sky_strength > 0 else None
    with tools.StageLog(work, "denoise") as log:
        dn.run(src, work / DENOISED, strength, cpu, log.path, log, sky=sky)
    tools.check_outputs([work / DENOISED] + ([work / DENOISED_SKY] if sky else []), log.path)


def sky_on(denoise_table: dict) -> bool:
    """[denoise] sky_strength > 0: the sky is denoised at its own strength and blended in after
    the stretch (see blend_target_sky)."""
    return float(denoise_table.get("sky_strength", 0) or 0) > 0


def deconv_on(deconv_table: dict) -> bool:
    """The deconv stage runs only with a strength above 0; otherwise stretch reads denoised.fits."""
    return float(deconv_table.get("strength", 0)) > 0


def stretch_source(deconv_table: dict) -> str:
    """The file the stretch stage reads: deconvolved.fits when deconvolution is on."""
    return DECONVOLVED if deconv_on(deconv_table) else DENOISED


def stretch_sky_source(deconv_table: dict, denoise_table: dict) -> str | None:
    """The sky version the stretch stage also reads when [denoise] sky_strength is on, else None."""
    if not sky_on(denoise_table):
        return None
    return DECONVOLVED_SKY if deconv_on(deconv_table) else DENOISED_SKY


def deconv(work: Path, strength: float = 0.0, psf="auto", cpu: bool = False, sky: bool = False) -> None:
    """``sky``: also deconvolve denoised_sky.fits into deconvolved_sky.fits ([denoise] sky_strength)."""
    from . import deconv as dc
    work = _abs(work)
    if not strength > 0:
        raise tools.StageError("deconvolution is off ([deconv] strength = 0); set [deconv] strength or pass "
                               "--strength (0 < value <= 1)")
    src = tools.require_file(work / DENOISED, "denoised image (run `darkroom denoise` first)")
    pair = None
    if sky:
        pair = (tools.require_file(work / DENOISED_SKY, "denoised sky version ([denoise] sky_strength is on; "
                                   "run `darkroom denoise` first)"), work / DECONVOLVED_SKY)
    with tools.StageLog(work, "deconv") as log:
        dc.run(src, work / DECONVOLVED, strength, psf, cpu, log.path, log, sky=pair)
    tools.check_outputs([work / DECONVOLVED] + ([work / DECONVOLVED_SKY] if sky else []), log.path)


def sky_level(path: Path, balance=(1.0, 1.0, 1.0)) -> float:
    """The sky level of a linear image, for [stretch] ghs_sp = "auto": the median, over the
    pixels with data (not 0 in every channel), of the per-pixel mean of R, G and B after
    multiplying them by ``balance`` (as the stretch script's ccm line does)."""
    import numpy as np
    from astropy.io import fits

    from .mosaic import valid_mask
    with fits.open(path) as hdul:
        data = hdul[0].data
    if data is None:
        raise tools.StageError(f"{path}: no image data")
    if data.dtype.kind in "ui":
        data = data.astype(np.float32) / 65535.0     # Siril's 16-bit scale
    data = np.asarray(data, dtype=np.float32)
    if data.ndim == 2:
        data = data[None]
    if data.ndim != 3 or data.shape[0] not in (1, 3):
        raise tools.StageError(f"{path}: expected a 1- or 3-channel image, got shape {data.shape}")
    valid = valid_mask(data, max_hole=0)
    if not valid.any():
        raise tools.StageError(f"{path}: every pixel is 0; cannot measure the sky level for ghs_sp = \"auto\"")
    b = np.asarray(balance if data.shape[0] == 3 else balance[:1], dtype=np.float32)[:, None]
    mean = (data[:, valid] * b).mean(axis=0)
    return float(np.median(mean[np.isfinite(mean)]))


# The blend of [denoise] sky_strength: a soft mask from the blurred brightness of the sky
# version's stretched image, 0 on the sky and 1 on the target, between these levels (as a
# fraction of the way from the sky median to the 99.9th percentile) with a smoothstep.
SKY_MASK_LO = 0.08
SKY_MASK_HI = 0.35
SKY_MASK_BLUR = 6.0           # Gaussian sigma in pixels


def sky_blend_mask(sky_img, lo: float = SKY_MASK_LO, hi: float = SKY_MASK_HI, blur: float = SKY_MASK_BLUR):
    """The blend mask (H x W, 0..1) from a stretched H x W x 3 image in 0..1: 0 where it is
    sky, 1 where it is target (and bright stars), smooth in between."""
    import numpy as np
    from scipy.ndimage import gaussian_filter
    lum = gaussian_filter(np.asarray(sky_img, dtype=np.float32).mean(-1), blur)
    sky = float(np.median(lum))
    top = float(np.percentile(lum, 99.9))
    z = (lum - sky) / max(top - sky, 1e-6)
    m = np.clip((z - lo) / (hi - lo), 0, 1)
    return (m * m * (3 - 2 * m)).astype(np.float32)


def blend_target_sky(target_img, sky_img, mask):
    """mask * target + (1 - mask) * sky, for H x W x 3 images and an H x W mask."""
    import numpy as np
    m = np.asarray(mask, dtype=np.float32)[..., None]
    return m * np.asarray(target_img, dtype=np.float32) + (1 - m) * np.asarray(sky_img, dtype=np.float32)


def _siril_stretch(work: Path, src: str, values: dict, bal, method: str, ghs_hp, ghs_sp,
                   log_name: str, script_name: str = "stretch.ssf", output: str | None = None) -> None:
    """Run stretch.ssf on ``src``; with ``output``, it writes <output>.fit/.tif/.jpg instead of stretched.*"""
    values = values | {"INPUT": src}
    if output:
        values["OUTPUT"] = output
    note = None
    if method == "ghs":
        if ghs_sp == "auto":
            sp = sky_level(work / src, bal)
            if not 0 <= sp <= ghs_hp:
                raise tools.StageError(f"the sky level of {src} is {sp:.4g}, outside 0 to [stretch] ghs_hp "
                                       f"({ghs_hp:g}); set [stretch] ghs_sp to a number")
            note = f"[darkroom] ghs SP = {siril.fmt_num(sp)} (auto: sky median of {src})"
        else:
            sp = float(ghs_sp)
            note = f"[darkroom] ghs SP = {siril.fmt_num(sp)} (set)"
        print(note, flush=True)
        values["GHS_SP"] = siril.fmt_num(sp)
    if script_name == "stretch.ssf":
        script = siril.render_file("stretch.ssf", work, values)
    else:                                       # keep the target version's script beside it
        script = (tools.logs_dir(work) / script_name).resolve()
        script.write_text(siril.render((siril.template_dir() / "stretch.ssf").read_text(), values))
    log = tools.logs_dir(work) / log_name
    siril.run_script(script, log)
    if note:
        with open(log, "a") as f:            # run_script starts the log afresh
            f.write(note + "\n")
    name = output or Path(STRETCHED_FIT).stem
    tools.check_outputs([work / f"{name}.fit", work / f"{name}.tif"], log)


def stretch(work: Path, asinh=25.0, shadows=-2.5, target_bg=0.10, sat=0.35, src: str = DENOISED,
            method: str = "asinh", ghs_d=4.0, ghs_b=12.0, ghs_hp=0.9, ghs_sp="auto",
            balance="1,1,1", sky_src: str | None = None, backend: str = "siril") -> None:
    """``sky_src`` ([denoise] sky_strength on): stretch ``src`` and ``sky_src`` separately with the
    same settings (ghs_sp = "auto" measured on each), then blend them, target from ``src`` and
    sky from ``sky_src`` (see sky_blend_mask), into stretched.fit/.tif/.jpg."""
    from .config import parse_balance
    work = _abs(work)
    what = ("deconvolved image (run `darkroom deconv` first)" if src == DECONVOLVED
            else "denoised image (run `darkroom denoise` first)")
    tools.require_file(work / src, what)
    if sky_src:
        tools.require_file(work / sky_src, f"sky version ([denoise] sky_strength is on; run "
                           f"`darkroom {'deconv' if sky_src == DECONVOLVED_SKY else 'denoise'}` first)")
    if method not in ("asinh", "ghs"):
        raise tools.StageError(f'[stretch] method should be "asinh" or "ghs", got {method!r}')
    try:
        bal = parse_balance(balance)
    except ValueError as e:
        raise tools.StageError(f"[stretch] {e}") from None
    if backend == "native":
        from . import stretch as native_stretch
        kw = dict(asinh=asinh, shadows=shadows, target_bg=target_bg, sat=sat, method=method,
                  ghs_d=ghs_d, ghs_b=ghs_b, ghs_hp=ghs_hp, ghs_sp=ghs_sp, balance=bal)
        if not sky_src:
            with tools.StageLog(work, "stretch") as log:
                native_stretch.run(work / src, work, output=Path(STRETCHED_FIT).stem, log=log, **kw)
            tools.check_outputs([work / STRETCHED_FIT, work / STRETCHED_TIF], log.path)
            return
        with tools.StageLog(work, "stretch") as log:
            native_stretch.run(work / src, work, output=STRETCH_TARGET, log=log, **kw)
        with tools.StageLog(work, "stretch_sky") as log_sky:
            native_stretch.run(work / sky_src, work, output=STRETCH_SKY, log=log_sky, **kw)
        _write_sky_blend(work, src, sky_src)
        return
    if backend != "siril":
        raise tools.StageError(f"unknown stretch backend {backend!r} (expected siril or native)")
    values = {"WORK": str(work), "ASINH": siril.fmt_num(asinh), "SHADOWS": siril.fmt_num(shadows),
              "TARGET_BG": siril.fmt_num(target_bg), "SAT": siril.fmt_num(sat)}
    if bal != (1.0, 1.0, 1.0):
        r, g, b = (siril.fmt_num(v) for v in bal)
        values["BALANCE"] = f"{r} 0 0 0 {g} 0 0 0 {b}"
    if method == "ghs":
        values |= {"GHS": "1", "GHS_D": siril.fmt_num(ghs_d), "GHS_B": siril.fmt_num(ghs_b),
                   "GHS_HP": siril.fmt_num(ghs_hp)}
    if not sky_src:
        _siril_stretch(work, src, values, bal, method, ghs_hp, ghs_sp, "stretch.log")
        return
    _siril_stretch(work, src, values, bal, method, ghs_hp, ghs_sp, "stretch.log", output=STRETCH_TARGET)
    _siril_stretch(work, sky_src, values, bal, method, ghs_hp, ghs_sp, "stretch_sky.log",
                   script_name="stretch_sky.ssf", output=STRETCH_SKY)
    _write_sky_blend(work, src, sky_src)


def _write_sky_blend(work: Path, src: str, sky_src: str) -> None:
    """Blend stretched_target.* and stretched_sky.* into stretched.tif, .fit and .jpg, write
    the mask preview, and delete the per-version FITS and TIFF files (their .jpg stay)."""
    import numpy as np
    import tifffile
    from astropy.io import fits
    from PIL import Image
    log = tools.logs_dir(work) / "stretch.log"
    tif = {k: work / f"{k}.tif" for k in (STRETCH_TARGET, STRETCH_SKY)}
    fit = {k: work / f"{k}.fit" for k in (STRETCH_TARGET, STRETCH_SKY)}
    with tifffile.TiffFile(tif[STRETCH_TARGET]) as t:
        page = t.pages[0]
        icc = page.tags["InterColorProfile"].value if "InterColorProfile" in page.tags else None
        target = page.asarray()
    sky = tifffile.imread(tif[STRETCH_SKY])
    if target.shape != sky.shape or target.ndim != 3 or target.shape[-1] != 3:
        raise tools.StageError(f"stretch: {tif[STRETCH_TARGET].name} and {tif[STRETCH_SKY].name} should be "
                               f"RGB images of one size, got {target.shape} and {sky.shape}")
    scale = 65535.0 if target.dtype == np.uint16 else 1.0
    target = target.astype(np.float32) / scale
    sky = sky.astype(np.float32) / scale
    mask = sky_blend_mask(sky)
    out = np.clip(blend_target_sky(target, sky, mask), 0, 1)
    del target, sky
    out16 = (out * 65535 + 0.5).astype(np.uint16)
    tifffile.imwrite(work / STRETCHED_TIF, out16, photometric="rgb", iccprofile=icc)
    Image.fromarray((out16 >> 8).astype(np.uint8)).save(work / STRETCHED_JPG, quality=95)
    del out, out16
    # The FITS files are stored bottom-up, the TIFFs top-down: the mask is flipped for them.
    with fits.open(fit[STRETCH_TARGET]) as h:
        hdr, ft = h[0].header.copy(), h[0].data.astype(np.float32)
    fs = fits.getdata(fit[STRETCH_SKY]).astype(np.float32)
    if ft.shape != fs.shape or ft.shape != (3, *mask.shape):
        raise tools.StageError(f"stretch: {fit[STRETCH_TARGET].name} and {fit[STRETCH_SKY].name} do not match "
                               f"the TIFFs (shapes {ft.shape}, {fs.shape}, mask {mask.shape})")
    mf = mask[::-1][None]
    hdr["HISTORY"] = f"darkroom: target from {src}, sky from {sky_src}, blended after the stretch"
    fits.PrimaryHDU((mf * ft + (1 - mf) * fs).astype(np.float32), header=hdr).writeto(
        work / STRETCHED_FIT, overwrite=True)
    small = Image.fromarray((mask * 255 + 0.5).astype(np.uint8))
    small.resize((max(1, mask.shape[1] // 3), max(1, mask.shape[0] // 3))).save(work / STRETCH_MASK_JPG,
                                                                                    quality=90)
    for p in (*tif.values(), *fit.values()):
        p.unlink(missing_ok=True)
    msg = (f"[darkroom] blended after the stretch: target from {src}, sky from {sky_src}; mask mean "
           f"{float(mask.mean()):.3f}, {100 * float((mask > 0.5).mean()):.1f}% above 0.5 "
           f"(preview {STRETCH_MASK_JPG}; the sky version's Siril log is stretch_sky.log)")
    print(msg, flush=True)
    with open(log, "a") as f:
        f.write(msg + "\n")
    tools.check_outputs([work / STRETCHED_FIT, work / STRETCHED_TIF], log)


def starnet(work: Path, starnet_dir: str | None = None) -> None:
    from . import starnet as sn
    work = _abs(work)
    src = tools.require_file(work / STRETCHED_TIF, "stretched TIFF (run `darkroom stretch` first)")
    d = tools.starnet_dir(starnet_dir)
    backend = sn.detect(d)
    if backend is None:
        raise tools.StageError(f"neither starnet2 nor starnet++ found in {d}")
    sn.require_runnable(backend)            # macOS: never start a StarNet that Gatekeeper would block
    log = tools.logs_dir(work) / "starnet.log"
    log.write_text(f"[darkroom] {backend.label} in {d}\n")
    print(f"starnet: {backend.label} in {d}", flush=True)
    # Both StarNet versions find their weights relative to their own folder, so they run from it.
    if backend.kind == sn.LEGACY:
        tools.run_tool(backend.command(src, work / STARLESS), log, cwd=d)
        tools.check_outputs([work / STARLESS], log)
        return
    # StarNet2 writes to a temporary name first, so a failed run cannot leave an old starless.tif
    # looking current. Its output is kept as written (LZW-compressed 16-bit TIFF, read with imagecodecs).
    tmp = work / "starless.starnet2-tmp.tif"
    tmp.unlink(missing_ok=True)
    try:
        tools.run_tool(backend.command(src, tmp), log, cwd=d)
        tools.check_outputs([tmp], log)
        check_starless(tmp, src)
        tmp.replace(work / STARLESS)
    finally:
        tmp.unlink(missing_ok=True)


def check_starless(starless: Path, stretched: Path) -> None:
    """Fail clearly if StarNet2's output cannot be read or does not match the input's size."""
    import tifffile
    try:
        with tifffile.TiffFile(starless) as t:
            page = t.pages[0]
            shape = page.shape
            page.asarray()          # decodes; LZW needs the imagecodecs package
        with tifffile.TiffFile(stretched) as t:
            want = t.pages[0].shape
    except Exception as e:
        hint = (" (StarNet2 writes LZW-compressed TIFF; install imagecodecs: pip install imagecodecs)"
                if "imagecodecs" in str(e).lower() else "")
        raise tools.StageError(f"cannot read StarNet's output {starless.name}: {e}{hint}") from None
    def hwc(sh):        # (3, H, W) planar -> (H, W, 3), as finish.load reads it
        sh = tuple(sh)
        return sh[1:] + sh[:1] if len(sh) == 3 and sh[0] == 3 else sh
    if hwc(shape) != hwc(want):
        raise tools.StageError(f"StarNet's output has shape {tuple(shape)}, the input {tuple(want)}")


def starnet_params(starnet_dir: str | None) -> dict:
    """Recorded settings of the starnet stage: the StarNet2 product and version, or nothing for
    StarNet v2.0.2 (and nothing when no StarNet can be found; the stage then fails before running)."""
    from . import starnet as sn
    try:
        backend = sn.detect(tools.starnet_dir(starnet_dir))
    except tools.StageError:
        return {}
    return backend.params() if backend else {}


def finish(work: Path, params: FinishParams, out: str = FINAL) -> None:
    from . import finish as fin
    work = _abs(work)
    orig = tools.require_file(work / STRETCHED_TIF, "stretched TIFF (run `darkroom stretch` first)")
    sl = None
    if params.stars != "keep":
        sl = tools.require_file(work / STARLESS, "starless TIFF (run `darkroom starnet` first)")
    if Path(out).name != out:
        raise tools.StageError("--out is a basename inside the work directory, not a path")
    with tools.StageLog(work, "finish") as log:
        log(f"params: {params}")
        try:
            fin.run(orig, sl, work / out, params, log)
        except ValueError as e:
            raise tools.StageError(str(e)) from None
    tools.check_outputs([work / f"{out}.tif", work / f"{out}.jpg"], log.path)


def finish_params(f: dict) -> FinishParams:
    """FinishParams from a resolved [finish] table (crop as written in the config)."""
    kind, value = parse_crop_spec(f.get("crop"))
    center = parse_center(f["crop_center"]) if f.get("crop_center") else None
    return FinishParams(gamma=f["gamma"], star_strength=f["star_strength"], mid=f["mid"], sat=f["sat"],
                        yb=f["yb"], core=f["core"], sharpen=f["sharpen"], sharpen_radius=f["sharpen_radius"],
                        black=f["black"], erode=f["erode"], neutral=f["neutral"],
                        crop=value if kind == "box" else None,
                        crop_aspect=value if kind == "aspect" else None,
                        crop_center=center if kind == "aspect" else None,
                        crop_scale=float(f.get("crop_scale", 1.0)), stars=f.get("stars", "reduce"),
                        blue_shift=float(f.get("blue_shift", 0.0)), core_white=float(f.get("core_white", 0.0)))


def starnet_needed(finish_table: dict) -> bool:
    """StarNet is skipped when the finish stage keeps the stars as they are."""
    return finish_table.get("stars", "reduce") != "keep"


# ------------------------------------------- recorded parameters, skipping

_RESULT_KEYS = {
    "bge": ("smoothing",),
    "color": ("sensor", "filter", "focal", "pixel", "catalog", "whiteref"),   # + narrowband when on
    "denoise": ("strength", "cpu"),
    "deconv": ("strength", "psf", "cpu"),
    "stretch": ("asinh", "shadows", "target_bg", "sat"),
    "starnet": (),
    "finish": ("gamma", "star_strength", "mid", "sat", "yb", "sharpen", "sharpen_radius", "black", "erode",
               "neutral", "crop", "crop_center"),
}


def result_params(stage: str, table: dict) -> dict:
    """The settings of a stage that change its output (what the skip logic compares).
    For ``stack`` pass a table that already has ``subs`` and the resolved ``dark`` (and ``bias``
    and ``flats``: the master files the lights are calibrated with, or None)."""
    if stage == "stack":
        return {**_subs_selection(table), **_mosaic_optics(table),
                "subs": str(table["subs"]), "dark": str(table["dark"]) if table["dark"] else "none",
                # recorded only when used, so work dirs made before these keys existed stay up to date
                **{k: str(table[k]) for k in ("bias", "flats") if table.get(k)},
                "framing": table["framing"], "keep_fwhm": float(table["keep_fwhm"]),
                "keep_round": float(table["keep_round"]),
                # only recorded when in use, so work dirs made before these keys existed stay up to date
                **{k: float(table[k]) for k in ("keep_bkg", "keep_stars") if float(table.get(k, 100)) < 100},
                **({"mosaic": True} if table.get("mosaic") else {}),
                **({"mosaic_crop": table["mosaic_crop"]}
                   if table.get("mosaic") and table.get("mosaic_crop", "rotate") != "rotate" else {}),
                **({"backend": table["backend"]}
                   if table.get("backend", "siril") != "siril" else {})}
    out = {}
    for k in _RESULT_KEYS[stage]:
        v = table[k]
        out[k] = float(v) if isinstance(v, (int, float)) and not isinstance(v, bool) and k != "erode" else v
    if stage == "bge" and table.get("cpu"):
        out["cpu"] = True                       # recorded only when on, so older work dirs stay up to date
    if stage == "denoise" and sky_on(table):
        out["sky_strength"] = float(table["sky_strength"])     # recorded only when on
    if stage == "color" and str(table.get("narrowband", "none")) != "none":
        out["narrowband"] = table["narrowband"]
    if stage == "color" and table.get("backend", "siril") != "siril":
        out["backend"] = table["backend"]
    if stage == "stretch":
        if table.get("backend", "siril") != "siril":
            out["backend"] = table["backend"]
        # recorded only when in use, so work dirs made before these keys existed stay up to date
        if table.get("method", "asinh") != "asinh":
            out["method"] = table["method"]
            out.pop("asinh")                     # not used by a ghs stretch
            out |= {k: float(table[k]) for k in ("ghs_d", "ghs_b", "ghs_hp")}
            sp = table.get("ghs_sp", "auto")
            out["ghs_sp"] = sp if sp == "auto" else float(sp)
        from .config import parse_balance
        bal = parse_balance(table.get("balance", "1,1,1"))
        if bal != (1.0, 1.0, 1.0):
            out["balance"] = list(bal)
    if stage == "finish":
        aspect = parse_crop_spec(out["crop"])[0] == "aspect"
        if not aspect:
            out["crop_center"] = None           # only used by an aspect-ratio crop
        # recorded only when in use, so work dirs made before these keys existed stay up to date
        if table.get("stars", "reduce") != "reduce":
            out["stars"] = table["stars"]
        if float(table.get("core", 0.0)) != 0.0:
            out["core"] = float(table["core"])   # finals made before core existed had none: rerun them
        for k in ("blue_shift", "core_white"):
            if float(table.get(k, 0.0)) != 0.0:
                out[k] = float(table[k])
        if aspect and float(table.get("crop_scale", 1.0)) != 1.0:
            out["crop_scale"] = float(table["crop_scale"])
    return out


def _subs_selection(table: dict) -> dict:
    """subs_count and subs_digest: which subs a stack is made of, so adding or removing one
    reruns it. Left out when the stack table has no sub_glob or the subs folder is not there
    (an unplugged drive); see _OPTIONAL_KEYS."""
    subs = Path(table["subs"])
    if not table.get("sub_glob") or not subs.is_dir():
        return {}
    files, _ = select_subs(subs, table["sub_glob"])
    return {"subs_count": len(files), "subs_digest": selection_digest(files)}


def _mosaic_optics(table: dict) -> dict:
    """focal and pixel drive a mosaic's plate solve, so they are part of its stack record."""
    if not table.get("mosaic"):
        return {}
    return {k: float(table[k]) for k in ("focal", "pixel") if table.get(k) is not None}


# Keys added to a stage's record after work dirs already existed. Each is compared only when
# both the old record and the new parameters have it, so an older record stays up to date (a
# restack takes hours) and gets the key on the next real run.
_OPTIONAL_KEYS = {"stack": ("subs_count", "subs_digest", "focal", "pixel")}


def stretch_params(stretch_table: dict, deconv_table: dict, denoise_table: dict | None = None) -> dict:
    """Recorded settings of the stretch stage. Its input is recorded only when it is
    deconvolved.fits, so work dirs made before the deconv stage existed (or with it off) stay
    up to date, and switching deconvolution on or off reruns stretch and what follows. The
    same goes for [denoise] sky_strength, recorded (with the sky input) only when on."""
    out = result_params("stretch", stretch_table)
    if deconv_on(deconv_table):
        out["input"] = DECONVOLVED
    if denoise_table is not None and sky_on(denoise_table):
        out["sky_strength"] = float(denoise_table["sky_strength"])
        out["sky_input"] = stretch_sky_source(deconv_table, denoise_table)
    return out


def deconv_params(deconv_table: dict, denoise_table: dict | None = None) -> dict:
    """Recorded settings of the deconv stage; [denoise] sky_strength only when on."""
    out = result_params("deconv", deconv_table)
    if denoise_table is not None and sky_on(denoise_table):
        out["sky_strength"] = float(denoise_table["sky_strength"])
    return out


def outputs(work: Path, stage: str, params: dict | None = None) -> list[Path]:
    """The files ``stage`` writes; with ``params`` (its recorded settings) the sky versions of
    [denoise] sky_strength are included when it is on."""
    work = _abs(work)
    names = {"stack": [STACK], "bge": [BGE, BGE_BACKGROUND], "color": [SPCC], "denoise": [DENOISED],
             "deconv": [DECONVOLVED], "stretch": [STRETCHED_FIT, STRETCHED_TIF], "starnet": [STARLESS],
             "finish": [f"{FINAL}.tif", f"{FINAL}.jpg"]}[stage]
    if params and params.get("sky_strength"):
        names = names + {"denoise": [DENOISED_SKY], "deconv": [DECONVOLVED_SKY]}.get(stage, [])
    return [work / n for n in names]


def inputs(work: Path, stage: str, params: dict, sub_glob: str = "*.fit") -> list[Path]:
    work = _abs(work)
    if stage == "stack":
        subs = Path(params["subs"])
        files = select_subs(subs, sub_glob)[0] if subs.is_dir() else []
        if params["dark"] != "none":
            files.append(Path(params["dark"]))
        files += [Path(params[k]) for k in ("bias", "flats") if params.get(k)]
        return files
    names = {"bge": [STACK], "color": [BGE], "denoise": [SPCC],
             "deconv": [DENOISED] + ([DENOISED_SKY] if params.get("sky_strength") else []),
             "stretch": [params.get("input", DENOISED)] + ([params["sky_input"]] if params.get("sky_input") else []),
             "starnet": [STRETCHED_TIF], "finish": [STRETCHED_TIF, STARLESS]}[stage]
    if stage == "finish" and params.get("stars") == "keep":
        names = [STRETCHED_TIF]                 # the starless image is not read
    return [work / n for n in names]


def params_file(work: Path, stage: str) -> Path:
    return _abs(work) / "logs" / f"{stage}.params.json"


def _plain(params: dict) -> dict:
    return json.loads(json.dumps(params, sort_keys=True))


def tool_versions(work: Path, stage: str) -> dict:
    """The versions of the external tools a stage used, where they are cheap to get (mostly
    from the stage's log). Written to the record for information only; never compared."""
    work = _abs(work)

    def grep(name: str, pattern: str) -> str | None:
        try:
            text = (tools.logs_dir(work) / name).read_text(errors="replace")[:200_000]
        except OSError:
            return None
        m = re.search(pattern, text)
        return m.group(1) if m else None

    def package(name: str) -> str | None:
        from importlib import metadata
        try:
            return metadata.version(name)
        except metadata.PackageNotFoundError:
            return None

    out = {}
    try:
        if stage == "stack":
            rust_be = grep("stack.log", r"stack:\s+(.+?)\s+backend\b")
            if rust_be:
                out["darkroom_stack"] = rust_be
            else:
                out["siril"] = grep("stack.log", r"Welcome to siril (\S+)")
        elif stage == "color":
            if grep("color.log", r"(native SPCC)"):
                out["darkroom_color"] = "native SPCC"
            else:
                out["siril"] = grep("color.log", r"Welcome to siril (\S+)")
        elif stage == "stretch":
            if grep("stretch.log", r"(stretch: native)"):
                out["darkroom_stretch"] = "native"
            else:
                out["siril"] = grep("stretch.log", r"Welcome to siril (\S+)")
        elif stage == "bge":
            gx = grep("bge.log", r"GraXpert CLI.*?version: (\S+)")
            if gx:
                out["graxpert"] = gx
                out["graxpert_bge_model"] = grep("bge.log", r"Using AI version (\S+?)\.?\s")
            else:
                from . import models
                out["graxpert_bge_model"] = models.BGE_VERSION
                out["onnxruntime"] = package("onnxruntime") or package("onnxruntime-gpu")
        elif stage in ("denoise", "deconv"):
            from . import models
            key = "graxpert_denoise_model" if stage == "denoise" else "graxpert_deconv_model"
            out[key] = models.MODEL_VERSION if stage == "denoise" else models.DECONV_VERSION
            out["onnxruntime"] = package("onnxruntime") or package("onnxruntime-gpu")
        elif stage == "starnet":
            out["starnet"] = grep("starnet.log", r"\[darkroom\] (.+?) in ")
    except Exception:           # information only: never fail a run over it
        return {}
    return {k: v for k, v in out.items() if v}


def record_params(work: Path, stage: str, params: dict) -> None:
    """Remember the parameters of a successful run of ``stage`` (and, for the pipeline stages,
    their algorithm version and, for information, the tool versions)."""
    p = params_file(work, stage)
    p.parent.mkdir(parents=True, exist_ok=True)
    tmp = p.with_name(p.name + ".tmp")
    record = {"stage": stage, "darkroom": __version__, "params": _plain(params)}
    if stage in ALGORITHM:
        record["algorithm"] = ALGORITHM[stage]
        record["tools"] = tool_versions(work, stage)
    tmp.write_text(json.dumps(record, indent=2, sort_keys=True) + "\n")
    tmp.replace(p)


def recorded(work: Path, stage: str) -> dict | None:
    """The whole record of the last successful run of ``stage``, or None."""
    try:
        rec = json.loads(params_file(work, stage).read_text())
    except (OSError, ValueError):
        return None
    return rec if isinstance(rec, dict) and isinstance(rec.get("params"), dict) else None


def recorded_params(work: Path, stage: str) -> dict | None:
    rec = recorded(work, stage)
    return rec["params"] if rec else None


def forget_params(work: Path, stage: str) -> None:
    params_file(work, stage).unlink(missing_ok=True)


def changed_keys(stage: str, old: dict, new: dict) -> list[str]:
    """The recorded settings that differ between ``old`` and ``new``. A key of _OPTIONAL_KEYS
    counts only when both have it."""
    old, new = _plain(old), _plain(new)
    skip = {k for k in _OPTIONAL_KEYS.get(stage, ()) if k not in old or k not in new}
    return sorted(k for k in (set(old) | set(new)) - skip if old.get(k) != new.get(k))


def same_params(stage: str, old: dict | None, new: dict) -> bool:
    return old is not None and not changed_keys(stage, old, new)


def up_to_date(work: Path, stage: str, params: dict, sub_glob: str = "*.fit") -> tuple[bool, str]:
    """(True, "") if ``stage`` can be skipped, else (False, reason it has to run)."""
    outs = outputs(work, stage, params)
    missing = [p.name for p in outs if not p.is_file()]
    if missing:
        return False, f"{missing[0]} does not exist"
    rec = recorded(work, stage)
    if rec is None:
        return False, "no record of the parameters of its last run"
    was, now = rec.get("algorithm", 1), ALGORITHM.get(stage, 1)
    if was != now:
        return False, f"darkroom's {stage} algorithm changed (version {was} -> {now})"
    changed = changed_keys(stage, rec["params"], params)
    if changed:
        return False, "changed: " + ", ".join(changed)
    ins = inputs(work, stage, params, sub_glob=sub_glob)
    gone = [p for p in ins if not p.exists()]
    if gone:
        if stage == "stack":
            return True, f"inputs not available ({gone[0]})"    # e.g. the subs drive is unplugged
        return False, f"input {gone[0].name} does not exist"
    oldest_out = min(p.stat().st_mtime_ns for p in outs)
    for p in ins:
        if p.stat().st_mtime_ns > oldest_out:
            return False, f"{p.name} is newer than {min(outs, key=lambda q: q.stat().st_mtime_ns).name}"
    return True, ""

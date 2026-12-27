"""Offline checks of the actual desktop helper protocol, including paths with spaces."""

import base64
import json
import math
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import time


HELPER = Path(sys.argv[1]).resolve()


def call(command, request, *, reject=None, timeout=60):
    p = subprocess.run([HELPER, command], input=json.dumps(request).encode(),
                       capture_output=True, timeout=timeout)
    message = p.stderr.decode(errors="replace")
    if reject:
        assert p.returncode != 0 and reject in message, (command, message)
        return None
    assert p.returncode == 0, (command, message)
    return next((json.loads(line[6:]) for line in p.stdout.splitlines()
                 if line.startswith(b"@scan ")), None)


def fits(path, cards, pixels):
    header = "".join(f"{key:<8}= {value:>20}".ljust(80) for key, value in cards.items())
    data = (header + "END").ljust(2880).encode("ascii") + pixels
    path.write_bytes(data + bytes(-len(data) % 2880))


def recovery_preview(job):
    # The app died after helper success, before updating its private record.
    # Read-only inspection must also be safe for a previous attempt's pair.
    work, image = Path(job["work"]), Path(job["subs"])
    snapshot = {p: p.read_bytes() for p in work.rglob("*") if p.is_file()}
    offline = image.with_suffix(".offline")
    image.rename(offline)
    preview = call("--recovery-preview", job)
    assert set(preview) == {"jpeg"}  # Never a completion signal
    assert base64.b64decode(preview["jpeg"]) == snapshot[work / "final.jpg"]
    assert snapshot == {p: p.read_bytes() for p in work.rglob("*") if p.is_file()}
    for change in [dict(recovery_id="different"), dict(image_mode="display"), dict(digest="stale")]:
        call("--recovery-preview", dict(job, **change), reject="does not match")
    if os.name == "posix":
        import fcntl
        fd = os.open(work, os.O_RDONLY)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
            call("--recovery-preview", job, reject="Cannot lock")
        finally:
            os.close(fd)
    for name, error in [("darkroom.toml", "changed"), ("final.jpg", "final.jpg"),
                        ("final.tif", "final.tif")]:
        path = work / name
        path.write_bytes(snapshot[path] + b"!")
        call("--recovery-preview", job, reject=error)
        path.write_bytes(snapshot[path])
    # The old final files still exist when a replacement finish is interrupted.
    record = work / "logs" / "finish.params.json"
    record.write_text('{"stage":"finish","incomplete":true}', encoding="utf-8")
    call("--recovery-preview", job, reject="No verified finish")
    record.write_bytes(snapshot[record])
    offline.rename(image)
    print("Read-only offline recovery, wrong checkpoint, active writer and stale finals passed")


def standalone(root):
    image = root / "linear.fit"
    row = struct.pack(">256f", *range(100, 356))
    fits(image, dict(SIMPLE="T", BITPIX=-32, NAXIS=3, NAXIS1=256, NAXIS2=256,
                     NAXIS3=3, BSCALE="1.0D-4"), row * 256 * 3)
    work = root / "photo"
    scan = call("--session", dict(subs=str(image)))
    job = dict(subs=str(image), work=str(work), image_mode="stretch",
               recovery_id="fixture", digest=scan["digest"])
    call("--session", job)
    recovery_preview(job)
    project = dict(work=str(work))
    assert call("--validate-finals", project)["valid"]
    editor = call("--editor", dict(project, op="open"))
    preview = dict(project, op="preview", revision=editor["revision"])
    good = call("--editor", dict(preview, edits=dict(trimLeft=60)))
    rejected = dict(preview, edits=dict(trimLeft=60, trimRight=50), history=good["history"])
    call("--editor", rejected, reject="crop must leave")
    restored = call("--editor", dict(rejected, step=-1, restore=True))
    assert restored["jpeg"] == good["jpeg"] and restored["history"] == good["history"]
    assert restored["canUndo"] and not restored["canRedo"]
    for ext in ("jpg", "tif"):
        output = dict(project, format=ext, destination=str(root / "export"))
        saved = call("--editor", dict(output, op="export", revision=editor["revision"], edits={}))
        dest = root / f"export.{ext}"
        assert Path(saved["saved"]) == dest and dest.stat().st_size > 0
        original = (work / f"final.{ext}").read_bytes()
        copy = call("--export-final", dict(output, destination=str(root / "project copy")))
        assert Path(copy["saved"]).read_bytes() == original
        call("--export-final", output, reject="Choose a new file")
    original = (work / "final.tif").read_bytes()
    record = work / "logs" / "finish.params.json"
    record.write_text('{"stage":"finish","incomplete":true}', encoding="utf-8")
    for cmd, req in [("--validate-finals", project), ("--editor", dict(project, op="open"))]:
        call(cmd, req, reject="did not complete")
    call("--session", dict(job, resume=True))
    assert call("--validate-finals", project)["valid"]
    assert (work / "final.tif").read_bytes() == original
    # A replacement before the editor opens would otherwise receive a fresh revision.
    (work / "stretched.tif").write_bytes(original)
    changed = call("--editor", dict(project, op="open"))
    call("--editor", dict(project, op="preview", revision=changed["revision"],
                         edits={"mid": 0.33}), reject="stretched.tif")
    print("Standalone stretch, project and editor exports, interrupted finish, restart and stale edit passed")


def review(root):
    lights = root / "lights"
    darks = lights / "darklibrary"
    darks.mkdir(parents=True)
    w, h = 320, 240
    cards = dict(SIMPLE="T", BITPIX=16, NAXIS=2, NAXIS1=w, NAXIS2=h,
                 OBJECT="'M31'", CREATOR="'ZWO Seestar S50'", BAYERPAT="'GRBG'",
                 FILTER="'IRCUT'", GAIN=80, EXPTIME=10)
    for temp in (5, 25):
        fits(darks / f"MasterDark_{temp}.fit", {**cards, "CCD-TEMP": temp}, bytes(w*h*2))
    for i, temp in enumerate((5, 5, 25, 25, 25)):
        # Resolved stars plus a small deterministic sensor background.
        pixels = [1500 + (k * 17 + i) % 101 for k in range(w*h)]
        for y in range(24, h-16, 32):
            for x in range(24+i, w-16, 36):
                for dy in range(-8, 9):
                    for dx in range(-8, 9):
                        pixels[(y+dy)*w+x+dx] += int(14000*math.exp(-(dx*dx+dy*dy)/6))
        fits(lights / f"Light_{i}.fit", {**cards, "CCD-TEMP": temp},
             struct.pack(f">{w*h}h", *pixels))
    request = dict(subs=str(lights), library=str(darks))
    scan = call("--session", dict(request, scan_detail="summary"))
    assert scan["dark"] == "MasterDark_25.fit" and scan["count"] == 5
    sheet = Path(os.environ["DARKROOM_CACHE"]) / "frame-review.bin"
    cards = dict(request, group=scan["group"], digest=scan["digest"], scan_detail="review")
    assert scan["previews"] == [] and scan["frames"] == []
    # Compare the reduced response, a corrupt-cache fallback and a cold scan
    # through separate processes, including exact JPEGs and warning order.
    cached = call("--session", cards)
    assert len(cached["cards"]) == 5
    if sheet.exists():
        data = sheet.read_bytes()
        assert str(lights).encode() not in data
        if os.name == "posix":
            assert sheet.stat().st_mode & 0o077 == 0
        sheet.write_bytes(data[:-1] + bytes([data[-1] ^ 1]))
        assert call("--session", cards) == cached
        assert sheet.read_bytes() == data
        sheet.unlink()
    assert call("--session", cards) == cached
    samples = call("--session", dict(request, scan_detail="samples"))
    assert samples["previews"] == [
        c["jpeg"] if i in (0, 2, 4) else "" for i, c in enumerate(cached["cards"])
    ]
    assert call("--session", cards) == cached
    keep = dict(request, group=scan["group"], group_digest=scan["groupDigest"],
                excluded=[2, 3, 4])
    review = call("--session", dict(keep, scan_detail="calibration"))
    assert review["dark"] == "MasterDark_5.fit" and review["darkDelta"] == 0
    assert review["digest"] != scan["digest"]
    work = root / "stale"
    job = dict(keep, look=scan["look"], work=str(work))
    call("--session", dict(job, digest=scan["digest"]), reject="changed")
    reviewed = dict(keep, scan_detail="review", digest=review["digest"])
    assert len(call("--session", reviewed)["cards"]) == 5
    master = darks / review["dark"]
    master.write_bytes(master.read_bytes()[:-1] + b"\1")
    call("--session", dict(job, digest=review["digest"]), reject="changed")
    call("--session", reviewed, reject="changed")
    light = lights / "Light_0.fit"
    moved = root / "disconnected.fit"
    light.rename(moved)
    call("--session", cards, reject="changed")
    moved.rename(light)
    replaced = call("--session", dict(request, scan_detail="summary"))
    light.write_bytes(light.read_bytes()[:-1] + b"\1")
    call("--session", dict(cards, digest=replaced["digest"]), reject="changed")
    assert not work.exists()
    print("Post-exclusion rematch, stale selection and changed master checks passed")


def large_review(root):
    """Opt-in stress check. Each exposure has a distinct ID and the same synthetic sky."""
    count, w, h = 1500, 1920, 1080
    lights = root / "large night"
    lights.mkdir()
    row = struct.pack(f">{w}h", *(1500 + x * 7 % 89 for x in range(w)))
    pixels = bytearray(row * h)
    for y in range(50, h - 20, 89):
        for x in range(50, w - 20, 103):
            for dy in range(-8, 9):
                for dx in range(-8, 9):
                    value = 1550 + int(14000 * math.exp(-(dx * dx + dy * dy) / 6))
                    struct.pack_into(">h", pixels, 2 * ((y + dy) * w + x + dx), value)
    seed = root / "template.fit"
    fits(seed, dict(SIMPLE="T", BITPIX=16, NAXIS=2, NAXIS1=w, NAXIS2=h,
                    OBJECT="'M31'", CREATOR="'ZWO Seestar S50'", BAYERPAT="'GRBG'",
                    FILTER="'IRCUT'", GAIN=80, EXPTIME=10, XBINNING=1, FRAMEID=0), pixels)
    if shutil.disk_usage(root).free < count * seed.stat().st_size + 3 * 2**30:
        raise RuntimeError("Large review requires 9 GiB free in the temporary directory")
    offset = seed.read_bytes().index(b"FRAMEID = ") + 10
    for i in range(count):
        path = lights / f"Light_{i:04}.fit"
        shutil.copyfile(seed, path)
        with path.open("r+b") as output:
            output.seek(offset)
            output.write(f"{i:20d}".encode("ascii"))

    request = dict(subs=str(lights), skip_dark=True)
    start = time.monotonic()
    scan = call("--session", dict(request, scan_detail="samples"), timeout=900)
    ready = time.monotonic()
    assert scan["count"] == count
    result = call("--session", dict(request, scan_detail="review", group=scan["group"],
                                   digest=scan["digest"]), timeout=900)
    done = time.monotonic()
    cards = result["cards"]
    assert len(cards) == count and all(c["jpeg"] for c in cards)
    for i, preview in enumerate(scan["previews"]):
        if preview:
            assert preview == cards[i]["jpeg"]
    print(f"{count} exposures including JSON decoding: samples {ready-start:.2f}s, review {done-ready:.2f}s")


with tempfile.TemporaryDirectory(prefix="darkroom desktop Ω ") as tmp:
    os.environ["DARKROOM_CACHE"] = str(Path(tmp) / "cache")
    os.environ["DARKROOM_STARNET_DIR"] = str(Path(tmp) / "unused")
    standalone(Path(tmp))
    review(Path(tmp))
    if "--large-review" in sys.argv[2:]:
        large_review(Path(tmp))

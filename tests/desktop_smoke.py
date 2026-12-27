"""Offline checks of the actual desktop helper protocol, including paths with spaces."""

import json
import math
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile


HELPER = Path(sys.argv[1]).resolve()


def call(command, request, *, reject=None):
    p = subprocess.run([HELPER, command], input=json.dumps(request).encode(),
                       capture_output=True, timeout=60)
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
    project = dict(work=str(work))
    assert call("--validate-finals", project)["valid"]
    editor = call("--editor", dict(project, op="open"))
    for ext in ("jpg", "tif"):
        dest = root / f"export.{ext}"
        call("--editor", dict(project, op="export", revision=editor["revision"],
                              edits={}, destination=str(dest)))
        assert dest.stat().st_size > 0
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
    print("Standalone stretch, both editor exports, interrupted finish, restart and stale edit passed")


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
    keep = dict(request, group=scan["group"], group_digest=scan["groupDigest"],
                excluded=[2, 3, 4])
    review = call("--session", dict(keep, scan_detail="calibration"))
    assert review["dark"] == "MasterDark_5.fit" and review["darkDelta"] == 0
    assert review["digest"] != scan["digest"]
    work = root / "stale"
    job = dict(keep, look=scan["look"], work=str(work))
    call("--session", dict(job, digest=scan["digest"]), reject="changed")
    master = darks / review["dark"]
    master.write_bytes(master.read_bytes()[:-1] + b"\1")
    call("--session", dict(job, digest=review["digest"]), reject="changed")
    assert not work.exists()
    print("Post-exclusion rematch, stale selection and changed master checks passed")


with tempfile.TemporaryDirectory(prefix="darkroom desktop Ω ") as tmp:
    os.environ["DARKROOM_CACHE"] = str(Path(tmp) / "cache")
    os.environ["DARKROOM_STARNET_DIR"] = str(Path(tmp) / "unused")
    standalone(Path(tmp))
    review(Path(tmp))

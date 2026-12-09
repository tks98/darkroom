"""Seestar observing plans kept as TOML files, and the QR codes the Seestar app imports.

A plan file lists targets with local start and end times::

    name = "M42 then M81 M82"
    date = "2026-12-08"          # the evening the plan starts (used only by `plan check`)
    exposure = 30                # sub length in seconds, for every target unless it sets its own
    lp_filter = false            # the LP (dual-band) filter, for every target unless it sets its own

    [[target]]
    name = "M 42"
    ra = "05:35:17.3"            # hours: "HH:MM:SS" or decimal hours
    dec = "-05:23:28"            # degrees: "DD:MM:SS" or decimal degrees
    start = "21:00"
    end = "03:30"                # a time before noon is after midnight

The Seestar app's plan QR code holds only a link,
``https://app.zwoastro.com/Seestar/plan?id=<shareId>``. The plan itself is JSON kept on
ZWO's server ``api.seestar.com``: the app POSTs it to ``/v1/share/plan/qrcode``, which
returns the QR image, and the scanning phone GETs ``/v1/share/plan/<id>``. The format
was reverse-engineered from the Seestar app 3.4.1 by seestarpy
(github.com/astronomyk/seestarpy, ``plan.py``). The app imported a plan in this format on
2026-12-08.

A shared plan is public to anyone with its link, and there is no way to delete it. It
holds the plan name, target names, sky coordinates, local start times and exposure
settings: no location, no account and no date.
"""
from __future__ import annotations

import base64
import datetime as dt
import json
import math
import os
import random
import re
import sys
import time
import tomllib
import urllib.parse
import urllib.request
from dataclasses import dataclass
from pathlib import Path

API = "https://api.seestar.com"
API_HOST = "api.seestar.com"
LINK_HOSTS = ("app.zwoastro.com", "test-app.zwoastro.com", "zwo.biz")
TIMEOUT = 30
MAX_RESPONSE = 4_000_000
# The headers the app sends. The share endpoints need no login.
HEADERS = {"Content-Type": "application/json", "X-Lang": "en", "x-service-platform": "seestar",
           "x-params": json.dumps({"platform": "darkroom"})}
DAY = 1440


@dataclass
class Target:
    name: str
    ra_hours: float
    dec_deg: float
    start_min: int          # minutes after the evening's midnight; above 1440 after midnight
    duration_min: int
    exposure_s: float
    lp_filter: bool


@dataclass
class Plan:
    name: str
    targets: list[Target]
    date: str | None = None

    @property
    def total_min(self) -> int:
        return sum(t.duration_min for t in self.targets)


# ---------------------------------------------------------------- parsing

def _sexagesimal(value, what: str) -> float:
    if isinstance(value, (int, float)) and not isinstance(value, bool):
        v = float(value)
        if not math.isfinite(v):
            raise ValueError(f"{what}: expected a finite number, got {value!r}")
        return v
    if not isinstance(value, str):
        raise ValueError(f"{what}: expected a number or 'HH:MM:SS', got {value!r}")
    s = re.sub(r"[hHdDmM°'\s]", ":", value.strip())
    s = re.sub(r'[sS"]', "", s)
    parts = [p for p in s.split(":") if p != ""]
    if not 1 <= len(parts) <= 3:
        raise ValueError(f"{what}: cannot read {value!r}")
    if any(p.startswith(("+", "-")) for p in parts[1:]):
        raise ValueError(f"{what}: cannot read {value!r}")
    try:
        nums = [float(p) for p in parts]
    except ValueError:
        raise ValueError(f"{what}: cannot read {value!r}") from None
    if not all(math.isfinite(n) for n in nums) or any(not (0 <= n < 60) for n in nums[1:]):
        raise ValueError(f"{what}: cannot read {value!r}")
    sign = -1.0 if parts[0].startswith("-") else 1.0
    mag = abs(nums[0]) + sum(n / 60 ** i for i, n in enumerate(nums[1:], 1))
    return sign * mag


def clock_to_min(hhmm: str) -> int:
    """'21:00' -> 1260 and '03:30' -> 1650: minutes after the evening's midnight. A time
    before noon belongs to the morning after."""
    try:
        h, m = (int(x) for x in str(hhmm).strip().split(":"))
    except ValueError:
        raise ValueError(f"time {hhmm!r}: expected HH:MM") from None
    if not (0 <= h < 24 and 0 <= m < 60):
        raise ValueError(f"time {hhmm!r}: expected HH:MM")
    return h * 60 + m + (DAY if h < 12 else 0)


def min_to_clock(minutes: int) -> str:
    return f"{minutes // 60 % 24:02d}:{minutes % 60:02d}"


def parse(data: dict, source: str = "plan") -> Plan:
    unknown = set(data) - {"name", "date", "exposure", "lp_filter", "target"}
    if unknown:
        raise ValueError(f"{source}: unknown key(s) {', '.join(sorted(unknown))}")
    name = str(data.get("name") or "").strip()
    if not name:
        raise ValueError(f"{source}: needs a name")
    date = data.get("date")
    if date is not None:
        date = str(date)
        dt.date.fromisoformat(date)
    raw_exp = data.get("exposure", 30)
    if isinstance(raw_exp, bool) or not isinstance(raw_exp, (int, float)):
        raise ValueError(f"{source}: exposure must be a positive number")
    exposure = float(raw_exp)
    if not (math.isfinite(exposure) and exposure > 0):
        raise ValueError(f"{source}: exposure must be positive")
    lp = bool(data.get("lp_filter", False))
    targets = []
    for i, t in enumerate(data.get("target") or [], 1):
        where = f"{source}: target {i}"
        unknown = set(t) - {"name", "ra", "dec", "start", "end", "exposure", "lp_filter"}
        if unknown:
            raise ValueError(f"{where}: unknown key(s) {', '.join(sorted(unknown))}")
        for key in ("name", "ra", "dec", "start", "end"):
            if key not in t:
                raise ValueError(f"{where}: needs {key}")
        ra, dec = _sexagesimal(t["ra"], f"{where} ra"), _sexagesimal(t["dec"], f"{where} dec")
        if not (0 <= ra < 24):
            raise ValueError(f"{where}: ra {t['ra']!r} is not in hours (0 to 24)")
        if not (-90 <= dec <= 90):
            raise ValueError(f"{where}: dec {t['dec']!r} is not in -90 to 90 degrees")
        start, end = clock_to_min(t["start"]), clock_to_min(t["end"])
        if end <= start:
            raise ValueError(f"{where}: end {t['end']} is not after start {t['start']}")
        t_exp = t.get("exposure", exposure)
        if isinstance(t_exp, bool) or not isinstance(t_exp, (int, float)):
            raise ValueError(f"{where}: exposure must be a positive number")
        exp = float(t_exp)
        if not (math.isfinite(exp) and exp > 0):
            raise ValueError(f"{where}: exposure must be positive")
        targets.append(Target(str(t["name"]).strip(), ra, dec, start, end - start, exp,
                              bool(t.get("lp_filter", lp))))
    if not targets:
        raise ValueError(f"{source}: has no [[target]]")
    targets.sort(key=lambda t: t.start_min)
    for a, b in zip(targets, targets[1:]):
        if a.start_min + a.duration_min > b.start_min:
            raise ValueError(f"{source}: {a.name} ({min_to_clock(a.start_min)}-"
                             f"{min_to_clock(a.start_min + a.duration_min)}) overlaps {b.name}")
    return Plan(name, targets, date)


def load(path: Path) -> Plan:
    with open(path, "rb") as f:
        return parse(tomllib.load(f), str(path))


# ---------------------------------------------------------------- the app's share format

def share_targets(plan: Plan, ids=None) -> list[dict]:
    """The plan's targets as the app's TargetItem dicts. The app drops targets without a
    positive, unique target_id when it imports a plan."""
    rng = random.Random()
    ids = list(ids) if ids is not None else rng.sample(range(100_000_000, 1_000_000_000), len(plan.targets))
    return [{
        "target_id": tid,
        "target_name": t.name,
        "alias_name": "",
        "target_ra_dec": [round(t.ra_hours, 6), round(t.dec_deg, 5)],
        "lp_filter": t.lp_filter,
        "start_min": t.start_min,
        "duration_min": t.duration_min,
        "mosaic": None,
        "camera": {"exp_ms": {"stack_l": int(round(t.exposure_s * 1000))}, "stack": {"capt_type": "stack"}},
        "second_camera": None,
        "mount": {"tracking": True},
        "camera_mode": "tele",
        "ai_generated": False,
    } for tid, t in zip(ids, plan.targets)]


def share_body(plan: Plan, ids=None, now_ms: int | None = None) -> dict:
    """The body the app POSTs. The PlanItem travels as a JSON string whose own payload is
    the target list, again as a JSON string."""
    now_ms = int(time.time() * 1000) if now_ms is None else now_ms
    item = {"id": "", "payload": json.dumps(share_targets(plan, ids)), "name": plan.name,
            "createTime": now_ms, "operationTime": now_ms, "operation": "update",
            "recommendDurationMinute": plan.total_min, "extra": json.dumps({"wideIncrementId": 0})}
    return {"payload": json.dumps(item),
            "metadata": {"planName": plan.name, "targetCount": len(plan.targets),
                         "shootingDurationMinutes": plan.total_min}}


def from_share(data: dict) -> Plan:
    """A Plan from the `data` of GET /v1/share/plan/<id>."""
    try:
        item = json.loads(data["payload"])
        items = json.loads(item.get("payload") or "[]")
        name = item.get("name") or (data.get("metadata") or {}).get("planName") or "Seestar plan"
        targets = []
        for t in items:
            ra, dec = t["target_ra_dec"]
            exp_ms = ((t.get("camera") or {}).get("exp_ms") or {}).get("stack_l")
            targets.append(Target(str(t["target_name"]), float(ra), float(dec), int(t["start_min"]),
                                  int(t["duration_min"]), exp_ms / 1000 if exp_ms else 0.0,
                                  bool(t.get("lp_filter", False))))
    except (KeyError, TypeError, ValueError, AttributeError) as e:
        raise ValueError("the shared plan is not in the expected format") from e
    targets.sort(key=lambda t: t.start_min)
    return Plan(name, targets)


def to_toml(plan: Plan) -> str:
    """A plan file for `plan`. Targets without their own exposure (an app plan that uses the
    global setting) get a comment instead of a value."""
    def q(s):
        return json.dumps(s, ensure_ascii=False)

    def hms(x, sign=False, wrap24=False):
        s = "-" if x < 0 else ("+" if sign else "")
        x = abs(x)
        d = int(x)
        m = int((x - d) * 60)
        sec = (x - d - m / 60) * 3600
        if sec >= 59.95:
            sec, m = 0.0, m + 1
        if m == 60:
            m, d = 0, d + 1
        if wrap24 and d >= 24:
            d %= 24
        return f"{s}{d:02d}:{m:02d}:{sec:04.1f}"

    exps = {t.exposure_s for t in plan.targets if t.exposure_s}
    lps = {t.lp_filter for t in plan.targets}
    lines = [f"name = {q(plan.name)}"]
    if plan.date:
        lines.append(f"date = {q(plan.date)}")
    common_exp = exps.pop() if len(exps) == 1 and all(t.exposure_s for t in plan.targets) else None
    if common_exp is not None:
        lines.append(f"exposure = {common_exp:g}")
    common_lp = lps.pop() if len(lps) == 1 else None
    if common_lp is not None:
        lines.append(f"lp_filter = {str(common_lp).lower()}")
    for t in plan.targets:
        lines += ["", "[[target]]", f"name = {q(t.name)}", f"ra = {q(hms(t.ra_hours, wrap24=True))}",
                  f"dec = {q(hms(t.dec_deg, sign=True))}",
                  f"start = {q(min_to_clock(t.start_min))}",
                  f"end = {q(min_to_clock(t.start_min + t.duration_min))}"]
        if common_exp is None:
            lines.append(f"exposure = {t.exposure_s:g}" if t.exposure_s
                         else "# exposure: the Seestar's own setting")
        if common_lp is None:
            lines.append(f"lp_filter = {str(t.lp_filter).lower()}")
    return "\n".join(lines) + "\n"


# ---------------------------------------------------------------- ZWO's share service

def _request(method: str, path: str, body: dict | None = None, timeout: float = TIMEOUT) -> dict:
    from .catalog import _ssl_context
    from .installer import _Redirects
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(API + path, data=data, method=method, headers=HEADERS)
    opener = urllib.request.build_opener(urllib.request.HTTPSHandler(context=_ssl_context()),
                                         _Redirects({API_HOST}))
    try:
        with opener.open(req, timeout=timeout) as r:
            raw = r.read(MAX_RESPONSE + 1)
            if len(raw) > MAX_RESPONSE:
                raise ValueError("ZWO's plan-sharing service sent an unexpectedly large reply")
            reply = json.loads(raw.decode("utf-8"))
    except OSError as e:
        raise OSError(f"could not reach ZWO's plan-sharing service: {e}") from None
    except ValueError as e:
        if "unexpectedly large" in str(e):
            raise
        raise ValueError("ZWO's plan-sharing service sent a reply that is not JSON") from None
    if not isinstance(reply, dict):
        raise ValueError("ZWO's plan-sharing service sent a reply that is not a JSON object")
    if reply.get("code") != 200:
        raise ValueError(f"ZWO's plan-sharing service refused: {reply.get('code')} {reply.get('msg')}")
    return reply.get("data") or {}


def upload_qr(plan: Plan) -> bytes:
    """Share `plan` and return the PNG QR code the server draws for it."""
    data = _request("POST", "/v1/share/plan/qrcode", share_body(plan))
    qr = data.get("qrcode") or ""
    if not qr:
        raise ValueError("ZWO's plan-sharing service returned no QR code")
    return base64.b64decode(qr.split(",", 1)[-1])


_SHARE_ID = re.compile(r"^[A-Za-z0-9_-]+$")


def share_id(link: str) -> str:
    link = link.strip()
    if "://" not in link:
        if not link or not _SHARE_ID.fullmatch(link):
            raise ValueError(f"not a share link or ID: {link!r}")
        return link
    url = urllib.parse.urlparse(link)
    sid = urllib.parse.parse_qs(url.query).get("id", [""])[0].strip()
    if url.hostname not in LINK_HOSTS or url.path != "/Seestar/plan" or not sid or not _SHARE_ID.fullmatch(sid):
        raise ValueError(f"not a Seestar plan link: {link!r}")
    return sid


def download(link: str) -> Plan:
    return from_share(_request("GET", f"/v1/share/plan/{urllib.parse.quote(share_id(link), safe='')}"))


# ---------------------------------------------------------------- altitudes

def _site(text: str | None) -> tuple[float, float]:
    text = text or os.environ.get("DARKROOM_SITE", "")
    if not text:
        raise ValueError("plan check needs the site: --site LAT,LON or DARKROOM_SITE=LAT,LON "
                         "(one decimal place is plenty)")
    try:
        lat, lon = (float(x) for x in text.split(","))
    except ValueError:
        raise ValueError(f"site {text!r}: expected LAT,LON in degrees, east positive") from None
    if not (math.isfinite(lat) and math.isfinite(lon) and -90 <= lat <= 90 and -180 <= lon <= 180):
        raise ValueError(f"site {text!r}: latitude must be -90..90 and longitude -180..180")
    return lat, lon


def _local_when(date: str, mins: list[int], tz) -> list[dt.datetime]:
    """Local wall-clock datetimes for each minute offset from the evening's midnight.
    When ``tz`` is None, resolve each timestamp with the OS local timezone rules for that
    date/time (so DST matches the plan date, not today)."""
    base = dt.datetime.combine(dt.date.fromisoformat(date), dt.time())
    if tz is None:
        return [(base + dt.timedelta(minutes=m)).astimezone() for m in mins]
    return [(base + dt.timedelta(minutes=m)).replace(tzinfo=tz) for m in mins]


def altitudes(plan: Plan, lat: float, lon: float, date: str, tz, step: int = 30) -> list[dict]:
    """Altitude of each target, the Sun and the Moon every `step` minutes of the target's
    slot, on the evening of `date` in time zone `tz` (None for the system local timezone on
    that date). Offline: astropy's own Earth rotation table and built-in ephemerides."""
    import warnings

    import astropy.units as u
    import numpy as np
    from astropy.coordinates import AltAz, EarthLocation, SkyCoord, get_body, get_sun
    from astropy.time import Time
    from astropy.utils import iers

    loc = EarthLocation(lat=lat * u.deg, lon=lon * u.deg)
    rows = []
    with iers.conf.set_temp("auto_download", False), iers.conf.set_temp("auto_max_age", None), \
            warnings.catch_warnings():
        warnings.simplefilter("ignore")
        for t in plan.targets:
            mins = list(range(t.start_min, t.start_min + t.duration_min, step)) + [t.start_min + t.duration_min]
            when = _local_when(date, mins, tz)
            times = Time(when)
            frame = AltAz(obstime=times, location=loc)
            star = SkyCoord(t.ra_hours * 15 * u.deg, t.dec_deg * u.deg)
            sun = get_sun(times)
            moon = get_body("moon", times, loc)
            lit = (1 - np.cos(sun.separation(moon).rad)) / 2
            alt = star.transform_to(frame).alt.deg
            sun_alt = sun.transform_to(frame).alt.deg
            moon_alt = moon.transform_to(frame).alt.deg
            sep = moon.separation(star).deg
            for i, w in enumerate(when):
                rows.append({"target": t.name, "time": w.strftime("%H:%M"), "alt": float(alt[i]),
                             "sun": float(sun_alt[i]), "moon": float(moon_alt[i]),
                             "moon_lit": float(lit[i]), "moon_sep": float(sep[i])})
    return rows


# ---------------------------------------------------------------- command line

PLAN_HELP = "Seestar observing plans as files, and the QR code the Seestar app imports"
PLAN_EPILOG = """\
A plan file is TOML. See docs/planning.md, or the files in plans/.

  darkroom plan show  PLAN.toml                 targets, times and the JSON the app gets
  darkroom plan check PLAN.toml --site 51.5,-0.1
                                                altitude, Sun and Moon over each slot
  darkroom plan qr    PLAN.toml --out plan.png  upload to ZWO and save the QR code
  darkroom plan import LINK --out PLAN.toml     a plan shared from the app, as a file

`qr` uploads the plan to ZWO's server, api.seestar.com. Anyone with the link or QR can
read it, and it cannot be deleted. It holds the plan name, targets, sky coordinates,
local times and exposure: no location and no account. It asks you to type yes first,
unless you pass --yes. Each run makes a new share.
"""


def add_parser(subparsers) -> None:
    import argparse
    p = subparsers.add_parser("plan", help=PLAN_HELP, description=PLAN_HELP, epilog=PLAN_EPILOG,
                              formatter_class=argparse.RawDescriptionHelpFormatter)
    sp = p.add_subparsers(dest="action", required=True, metavar="ACTION")
    q = sp.add_parser("show", help="print the targets, times and the JSON the app gets")
    q.add_argument("file", type=Path, help="plan file (TOML)")
    q = sp.add_parser("check", help="altitude of each target, the Sun and the Moon over its slot")
    q.add_argument("file", type=Path, help="plan file (TOML)")
    q.add_argument("--site", metavar="LAT,LON", help="observing site in degrees, east positive "
                   "(default: $DARKROOM_SITE). One decimal place is plenty")
    q.add_argument("--date", metavar="YYYY-MM-DD", help="the evening (default: the plan's date, else today)")
    q.add_argument("--tz", metavar="ZONE", help="time zone of the plan's times, e.g. America/Chicago "
                   "(default: this computer's)")
    q.add_argument("--min-alt", type=float, default=25, metavar="DEG", help="flag times below this altitude")
    q = sp.add_parser("qr", help="upload the plan to ZWO's share service and save its QR code")
    q.add_argument("file", type=Path, help="plan file (TOML)")
    q.add_argument("--out", type=Path, required=True, metavar="PNG", help="where to save the QR code")
    q.add_argument("--yes", action="store_true", help="upload without asking")
    q = sp.add_parser("import", help="download a plan shared from the Seestar app and write it as a file")
    q.add_argument("link", help="share link (what the QR code holds) or share ID")
    q.add_argument("--out", type=Path, metavar="FILE", help="plan file to write (default: print it)")
    p.set_defaults(func=run_plan)


def _summary(plan: Plan) -> str:
    lines = [f"{plan.name}: {len(plan.targets)} target(s), {plan.total_min // 60} h {plan.total_min % 60:02d} min"]
    for t in plan.targets:
        lines.append(f"  {min_to_clock(t.start_min)}-{min_to_clock(t.start_min + t.duration_min)}  "
                     f"{t.name:<14} RA {t.ra_hours:8.5f} h  Dec {t.dec_deg:+9.4f}  "
                     f"{t.exposure_s:g} s  {'LP filter' if t.lp_filter else 'no LP filter'}")
    return "\n".join(lines)


def _confirm(prompt: str) -> bool:
    if not sys.stdin.isatty():
        print("Not uploading: this is not an interactive terminal. Run again in a terminal and type yes, "
              "or pass --yes.", file=sys.stderr)
        return False
    try:
        return input(prompt).strip().lower() == "yes"
    except (EOFError, KeyboardInterrupt):
        print("")
        return False


def run_plan(a) -> int:
    if a.action == "import":
        plan = download(a.link)
        text = to_toml(plan)
        if a.out:
            if a.out.exists():
                raise ValueError(f"{a.out} exists; not overwriting it")
            a.out.write_text(text)
            print(f"wrote {a.out}")
        else:
            print(text, end="")
        return 0

    plan = load(a.file)
    if a.action == "show":
        print(_summary(plan))
        print()
        print(json.dumps(share_targets(plan, ids=range(1, len(plan.targets) + 1)), indent=1))
        return 0

    if a.action == "check":
        from zoneinfo import ZoneInfo
        lat, lon = _site(a.site)
        tz = ZoneInfo(a.tz) if a.tz else None
        date = a.date or plan.date or dt.date.today().isoformat()
        print(_summary(plan))
        tz_label = str(tz) if tz else (_local_when(date, [plan.targets[0].start_min], None)[0].tzname() or "local")
        print(f"\nevening of {date}; times are {tz_label}")
        last = None
        for r in altitudes(plan, lat, lon, date, tz):
            if r["target"] != last:
                print(f"\n{r['target']}")
                last = r["target"]
            flags = []
            if r["alt"] < a.min_alt:
                flags.append(f"below {a.min_alt:g} deg")
            if r["sun"] > -18:
                flags.append("twilight" if r["sun"] < 0 else "daylight")
            if r["moon"] > 0:
                flags.append(f"Moon up, {r['moon_lit'] * 100:.0f}% lit, {r['moon_sep']:.0f} deg away")
            print(f"  {r['time']}  alt {r['alt']:5.1f}  sun {r['sun']:6.1f}  moon {r['moon']:6.1f}"
                  + (f"   <- {'; '.join(flags)}" if flags else ""))
        return 0

    # qr: validate --out before uploading to ZWO's permanent public server
    out = a.out.expanduser()
    if out.is_dir():
        raise ValueError(f"--out {out} is a directory")
    if not out.parent.is_dir():
        raise ValueError(f"output directory does not exist: {out.parent}")
    if not os.access(out.parent, os.W_OK):
        raise ValueError(f"output directory is not writable: {out.parent}")
    print(_summary(plan))
    print("\nThis uploads the plan to ZWO's server (api.seestar.com). Anyone with the link can read it,\n"
          "and it cannot be deleted. It holds the names, coordinates, times and exposure above.")
    if not a.yes and not _confirm("Type yes to upload: "):
        print("Not uploaded.")
        return 1
    png = upload_qr(plan)
    out.write_bytes(png)
    print(f"saved {out}. In the Seestar app: Plan > Scan QR Code > Gallery.")
    return 0

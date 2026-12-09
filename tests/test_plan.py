"""darkroom plan: plan files, the Seestar app's share format, and the QR upload (with a fake
server: no network)."""
import base64
import datetime as dt
import json
from pathlib import Path
from zoneinfo import ZoneInfo

import pytest

from darkroom import cli, plan

REPO = Path(__file__).resolve().parents[1]

PLAN = """\
name = "Test night"
date = "2026-12-08"
exposure = 30

[[target]]
name = "M 42"
ra = "05:35:17.3"
dec = "-05:23:28"
start = "21:00"
end = "03:30"

[[target]]
name = "M 81"
ra = 9.92861
dec = 69.37
start = "03:30"
end = "05:30"
exposure = 20
lp_filter = true
"""


@pytest.fixture
def plan_file(tmp_path):
    p = tmp_path / "night.toml"
    p.write_text(PLAN)
    return p


def test_clock_minutes_count_past_midnight():
    assert plan.clock_to_min("21:00") == 1260
    assert plan.clock_to_min("00:00") == 1440
    assert plan.clock_to_min("03:30") == 1650
    assert plan.min_to_clock(1650) == "03:30"
    with pytest.raises(ValueError):
        plan.clock_to_min("25:00")


def test_load_reads_sexagesimal_and_decimal(plan_file):
    p = plan.load(plan_file)
    m42, m81 = p.targets
    assert m42.ra_hours == pytest.approx(5 + 35 / 60 + 17.3 / 3600)
    assert m42.dec_deg == pytest.approx(-(5 + 23 / 60 + 28 / 3600))
    assert (m42.start_min, m42.duration_min, m42.exposure_s, m42.lp_filter) == (1260, 390, 30, False)
    assert (m81.start_min, m81.duration_min, m81.exposure_s, m81.lp_filter) == (1650, 120, 20, True)
    assert p.total_min == 510


@pytest.mark.parametrize("change, message", [
    (('end = "05:30"', 'end = "04:00"\n'), None),
    (('start = "03:30"', 'start = "03:00"'), "overlaps"),
    (('ra = 9.92861', 'ra = 148.9'), "hours"),
    (('dec = 69.37', 'dec = 99'), "-90 to 90"),
    (('exposure = 20', 'exposre = 20'), "unknown key"),
])
def test_load_rejects_mistakes(tmp_path, change, message):
    p = tmp_path / "bad.toml"
    p.write_text(PLAN.replace(*change))
    if message is None:
        plan.load(p)
        return
    with pytest.raises(ValueError, match=message):
        plan.load(p)


def test_share_body_matches_the_app_format(plan_file):
    body = plan.share_body(plan.load(plan_file), ids=[111111111, 222222222], now_ms=1)
    assert body["metadata"] == {"planName": "Test night", "targetCount": 2, "shootingDurationMinutes": 510}
    item = json.loads(body["payload"])
    assert item["name"] == "Test night" and item["operation"] == "update"
    targets = json.loads(item["payload"])
    assert targets[0]["target_id"] == 111111111
    assert targets[0]["target_name"] == "M 42"
    assert targets[0]["target_ra_dec"] == [pytest.approx(5.588139, abs=1e-6), pytest.approx(-5.39111, abs=1e-5)]
    assert targets[0]["camera"]["exp_ms"]["stack_l"] == 30000
    assert targets[1]["camera"]["exp_ms"]["stack_l"] == 20000
    assert [t["lp_filter"] for t in targets] == [False, True]
    assert [(t["start_min"], t["duration_min"]) for t in targets] == [(1260, 390), (1650, 120)]


def test_random_target_ids_are_positive_and_unique(plan_file):
    ids = [t["target_id"] for t in plan.share_targets(plan.load(plan_file))]
    assert len(set(ids)) == 2 and all(100_000_000 <= i < 1_000_000_000 for i in ids)


def test_share_round_trip_through_toml(plan_file, tmp_path):
    original = plan.load(plan_file)
    body = plan.share_body(original)
    back = plan.from_share(body)
    out = tmp_path / "back.toml"
    out.write_text(plan.to_toml(back))
    again = plan.load(out)
    assert again.name == original.name
    for a, b in zip(again.targets, original.targets):
        assert (a.name, a.start_min, a.duration_min, a.exposure_s, a.lp_filter) == \
            (b.name, b.start_min, b.duration_min, b.exposure_s, b.lp_filter)
        assert a.ra_hours == pytest.approx(b.ra_hours, abs=1e-4)
        assert a.dec_deg == pytest.approx(b.dec_deg, abs=1e-3)


def test_share_id_from_links():
    assert plan.share_id("https://app.zwoastro.com/Seestar/plan?id=s7o56cz1") == "s7o56cz1"
    assert plan.share_id("seestar://zwo.biz/Seestar/plan?id=abc") == "abc"
    assert plan.share_id("abc123") == "abc123"
    with pytest.raises(ValueError):
        plan.share_id("https://example.com/Seestar/plan?id=x")


def test_qr_uploads_only_after_yes(plan_file, tmp_path, monkeypatch, capsys):
    sent = []

    def fake(method, path, body=None, timeout=plan.TIMEOUT):
        sent.append((method, path, body))
        return {"qrcode": "data:image/png;base64," + base64.b64encode(b"PNG").decode()}

    monkeypatch.setattr(plan, "_request", fake)
    out = tmp_path / "qr.png"
    monkeypatch.setattr("sys.stdin.isatty", lambda: False)
    assert cli.main(["plan", "qr", str(plan_file), "--out", str(out)]) == 1
    assert not sent and not out.exists()

    assert cli.main(["plan", "qr", str(plan_file), "--out", str(out), "--yes"]) == 0
    assert out.read_bytes() == b"PNG"
    assert sent[0][:2] == ("POST", "/v1/share/plan/qrcode")


def test_import_writes_a_plan_file(tmp_path, monkeypatch):
    body = plan.share_body(plan.parse({"name": "From app", "target": [
        {"name": "M 31", "ra": 0.712, "dec": 41.27, "start": "20:00", "end": "23:00"}]}))
    monkeypatch.setattr(plan, "_request", lambda method, path, body_=None, timeout=0: body)
    out = tmp_path / "app.toml"
    assert cli.main(["plan", "import", "https://app.zwoastro.com/Seestar/plan?id=x1", "--out", str(out)]) == 0
    p = plan.load(out)
    assert p.name == "From app" and p.targets[0].start_min == 1200
    assert cli.main(["plan", "import", "x1", "--out", str(out)]) == 1   # will not overwrite


def test_check_needs_a_site(plan_file, monkeypatch):
    monkeypatch.delenv("DARKROOM_SITE", raising=False)
    assert cli.main(["plan", "check", str(plan_file)]) == 1


def test_altitudes_offline():
    p = plan.parse({"name": "x", "target": [
        {"name": "M 42", "ra": "05:35:17.3", "dec": "-05:23:28", "start": "23:30", "end": "00:30"}]})
    rows = plan.altitudes(p, 51.5, -0.1, "2026-12-08", ZoneInfo("Europe/London"), step=60)
    assert [r["time"] for r in rows] == ["23:30", "00:30"]
    # M42 crosses the meridian near 00:15 local in December: altitude about 90 - 51.5 - 5.4
    assert rows[1]["alt"] == pytest.approx(33.1, abs=1.5)
    assert all(r["sun"] < -18 for r in rows)


def test_committed_plans_load():
    files = sorted((REPO / "plans").glob("*.toml"))
    assert files
    for f in files:
        plan.load(f)

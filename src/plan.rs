//! Seestar observing plans (TOML), offline solar/lunar/alt-az ephemeris (Jean Meeus),
//! and ZWO plan QR upload/import (`darkroom plan show|check|qr|import`).

use std::env;
use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::Path;
use std::time::Duration;

use base64::Engine;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, Offset, TimeZone, Utc};
use chrono_tz::Tz;
use rand::Rng;
use regex::Regex;

use crate::error::{Result, StageError};
use crate::paths::expand_str;

const API: &str = "https://api.seestar.com";
const DAY_MIN: i64 = 1440;

#[derive(Debug, Clone)]
pub struct PlanTarget {
    pub name: String,
    pub ra_hours: f64,
    pub dec_deg: f64,
    pub start_min: i64,
    pub duration_min: i64,
    pub exposure_s: f64,
    pub lp_filter: bool,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub name: String,
    pub targets: Vec<PlanTarget>,
    pub date: Option<String>,
}

impl Plan {
    pub fn total_min(&self) -> i64 {
        self.targets.iter().map(|t| t.duration_min).sum()
    }
}

fn parse_sexagesimal(v: &toml::Value, what: &str) -> Result<f64> {
    if let Some(f) = v.as_float() {
        if f.is_finite() {
            return Ok(f);
        }
    }
    if let Some(i) = v.as_integer() {
        return Ok(i as f64);
    }
    let s = v
        .as_str()
        .ok_or_else(|| StageError::new(format!("{what}: expected a number or 'HH:MM:SS'")))?;
    let cleaned = Regex::new(r"[hHdDmM°'\s]")
        .unwrap()
        .replace_all(s.trim(), ":");
    let cleaned = Regex::new(r#"[sS"]"#).unwrap().replace_all(&cleaned, "");
    let parts: Vec<&str> = cleaned.split(':').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() || parts.len() > 3 {
        return Err(StageError::new(format!("{what}: cannot read {s:?}")));
    }
    let nums: std::result::Result<Vec<f64>, _> = parts.iter().map(|p| p.parse::<f64>()).collect();
    let nums = nums.map_err(|_| StageError::new(format!("{what}: cannot read {s:?}")))?;
    if nums.iter().any(|n| !n.is_finite()) || nums[1..].iter().any(|&n| !(0.0..60.0).contains(&n)) {
        return Err(StageError::new(format!("{what}: cannot read {s:?}")));
    }
    let sign = if parts[0].starts_with('-') { -1.0 } else { 1.0 };
    let mut mag = nums[0].abs();
    for (i, &n) in nums[1..].iter().enumerate() {
        mag += n / 60.0f64.powi((i + 1) as i32);
    }
    Ok(sign * mag)
}

pub fn clock_to_min(hhmm: &str) -> Result<i64> {
    let parts: Vec<&str> = hhmm.trim().split(':').collect();
    if parts.len() != 2 {
        return Err(StageError::new(format!("time {hhmm:?}: expected HH:MM")));
    }
    let h: i64 = parts[0]
        .parse()
        .map_err(|_| StageError::new(format!("time {hhmm:?}: expected HH:MM")))?;
    let m: i64 = parts[1]
        .parse()
        .map_err(|_| StageError::new(format!("time {hhmm:?}: expected HH:MM")))?;
    if !(0..24).contains(&h) || !(0..60).contains(&m) {
        return Err(StageError::new(format!("time {hhmm:?}: expected HH:MM")));
    }
    Ok(h * 60 + m + if h < 12 { DAY_MIN } else { 0 })
}

pub fn min_to_clock(minutes: i64) -> String {
    format!("{:02}:{:02}", (minutes / 60).rem_euclid(24), minutes.rem_euclid(60))
}

pub fn load_plan(path: &Path) -> Result<Plan> {
    let text = fs::read_to_string(path)
        .map_err(|e| StageError::new(format!("cannot read plan {}: {e}", path.display())))?;
    let tbl: toml::Table = text
        .parse()
        .map_err(|e| StageError::new(format!("invalid TOML in {}: {e}", path.display())))?;
    let name = tbl
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| StageError::new(format!("{}: needs a name", path.display())))?;
    let date = tbl.get("date").and_then(|v| v.as_str()).map(|s| s.to_string());
    if let Some(ref d) = date {
        NaiveDate::parse_from_str(d, "%Y-%m-%d")
            .map_err(|_| StageError::new(format!("{}: invalid date {d:?}", path.display())))?;
    }
    let default_exp = tbl
        .get("exposure")
        .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
        .unwrap_or(30.0);
    let default_lp = tbl.get("lp_filter").and_then(|v| v.as_bool()).unwrap_or(false);

    let arr = tbl
        .get("target")
        .and_then(|v| v.as_array())
        .ok_or_else(|| StageError::new(format!("{}: has no [[target]]", path.display())))?;
    let mut targets = Vec::new();
    for (idx, item) in arr.iter().enumerate() {
        let t = item
            .as_table()
            .ok_or_else(|| StageError::new(format!("target {} is not a table", idx + 1)))?;
        let tname = t
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or_else(|| StageError::new(format!("target {}: needs name", idx + 1)))?
            .trim()
            .to_string();
        let ra = parse_sexagesimal(
            t.get("ra").ok_or_else(|| StageError::new("target needs ra"))?,
            "ra",
        )?;
        let dec = parse_sexagesimal(
            t.get("dec").ok_or_else(|| StageError::new("target needs dec"))?,
            "dec",
        )?;
        if !(0.0..24.0).contains(&ra) {
            return Err(StageError::new(format!("ra {ra} not in 0..24 hours")));
        }
        if !(-90.0..=90.0).contains(&dec) {
            return Err(StageError::new(format!("dec {dec} not in -90..90 deg")));
        }
        let start = clock_to_min(
            t.get("start")
                .and_then(|v| v.as_str())
                .ok_or_else(|| StageError::new("target needs start"))?,
        )?;
        let end = clock_to_min(
            t.get("end")
                .and_then(|v| v.as_str())
                .ok_or_else(|| StageError::new("target needs end"))?,
        )?;
        if end <= start {
            return Err(StageError::new(format!(
                "target {tname}: end is not after start"
            )));
        }
        let exp = t
            .get("exposure")
            .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
            .unwrap_or(default_exp);
        let lp = t.get("lp_filter").and_then(|v| v.as_bool()).unwrap_or(default_lp);
        targets.push(PlanTarget {
            name: tname,
            ra_hours: ra,
            dec_deg: dec,
            start_min: start,
            duration_min: end - start,
            exposure_s: exp,
            lp_filter: lp,
        });
    }
    if targets.is_empty() {
        return Err(StageError::new(format!("{}: has no [[target]]", path.display())));
    }
    targets.sort_by_key(|t| t.start_min);
    for w in targets.windows(2) {
        if w[0].start_min + w[0].duration_min > w[1].start_min {
            return Err(StageError::new(format!(
                "{} overlaps {}",
                w[0].name, w[1].name
            )));
        }
    }
    Ok(Plan { name, targets, date })
}

pub fn share_targets(plan: &Plan, fixed_ids: bool) -> Vec<serde_json::Value> {
    let mut rng = rand::thread_rng();
    plan.targets
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let tid: u64 = if fixed_ids {
                (i + 1) as u64
            } else {
                rng.gen_range(100_000_000..1_000_000_000)
            };
            serde_json::json!({
                "target_id": tid,
                "target_name": t.name,
                "alias_name": "",
                "target_ra_dec": [
                    (t.ra_hours * 1e6).round() / 1e6,
                    (t.dec_deg * 1e5).round() / 1e5,
                ],
                "lp_filter": t.lp_filter,
                "start_min": t.start_min,
                "duration_min": t.duration_min,
                "mosaic": null,
                "camera": {
                    "exp_ms": { "stack_l": (t.exposure_s * 1000.0).round() as i64 },
                    "stack": { "capt_type": "stack" }
                },
                "second_camera": null,
                "mount": { "tracking": true },
                "camera_mode": "tele",
                "ai_generated": false
            })
        })
        .collect()
}

pub fn to_toml(plan: &Plan) -> String {
    let fmt_hms = |x: f64, sign: bool, wrap24: bool| -> String {
        let s = if x < 0.0 { "-" } else if sign { "+" } else { "" };
        let ax = x.abs();
        let mut d = ax.floor() as i64;
        let mut m = ((ax - d as f64) * 60.0).floor() as i64;
        let mut sec = (ax - d as f64 - m as f64 / 60.0) * 3600.0;
        if sec >= 59.95 {
            sec = 0.0;
            m += 1;
        }
        if m == 60 {
            m = 0;
            d += 1;
        }
        if wrap24 && d >= 24 {
            d %= 24;
        }
        format!("{s}{d:02}:{m:02}:{sec:04.1}")
    };
    let mut lines = vec![format!("name = {:?}", plan.name)];
    if let Some(ref d) = plan.date {
        lines.push(format!("date = {d:?}"));
    }
    for t in &plan.targets {
        lines.push(String::new());
        lines.push("[[target]]".into());
        lines.push(format!("name = {:?}", t.name));
        lines.push(format!("ra = {:?}", fmt_hms(t.ra_hours, false, true)));
        lines.push(format!("dec = {:?}", fmt_hms(t.dec_deg, true, false)));
        lines.push(format!("start = {:?}", min_to_clock(t.start_min)));
        lines.push(format!("end = {:?}", min_to_clock(t.start_min + t.duration_min)));
        if t.exposure_s > 0.0 {
            lines.push(format!("exposure = {}", t.exposure_s));
        }
        lines.push(format!("lp_filter = {}", t.lp_filter));
    }
    lines.join("\n") + "\n"
}

fn summary(plan: &Plan) -> String {
    let tot = plan.total_min();
    let mut lines = vec![format!(
        "{}: {} target(s), {} h {:02} min",
        plan.name,
        plan.targets.len(),
        tot / 60,
        tot % 60
    )];
    for t in &plan.targets {
        lines.push(format!(
            "  {}-{}  {:<14} RA {:8.5} h  Dec {:+9.4}  {} s  {}",
            min_to_clock(t.start_min),
            min_to_clock(t.start_min + t.duration_min),
            t.name,
            t.ra_hours,
            t.dec_deg,
            t.exposure_s,
            if t.lp_filter { "LP filter" } else { "no LP filter" }
        ));
    }
    lines.join("\n")
}

// ---------------------------------------------------------------- Offline Meeus ephemeris

fn julian_day(utc: DateTime<Utc>) -> f64 {
    utc.timestamp() as f64 / 86400.0 + 2_440_587.5
}

fn gmst_deg(jd: f64) -> f64 {
    let t = (jd - 2_451_545.0) / 36525.0;
    (280.46061837 + 360.98564736629 * (jd - 2_451_545.0) + 0.000387933 * t * t
        - t * t * t / 38_710_000.0)
        .rem_euclid(360.0)
}

fn eq_to_alt_deg(ra_deg: f64, dec_deg: f64, lat_deg: f64, lon_deg: f64, jd: f64) -> f64 {
    let lst = (gmst_deg(jd) + lon_deg).rem_euclid(360.0);
    let ha = (lst - ra_deg).to_radians();
    let dec = dec_deg.to_radians();
    let lat = lat_deg.to_radians();
    let sin_alt = dec.sin() * lat.sin() + dec.cos() * lat.cos() * ha.cos();
    sin_alt.clamp(-1.0, 1.0).asin().to_degrees()
}

/// Low-precision solar equatorial coordinates (RA deg, Dec deg) accurate to ~0.01 deg (USNO/Meeus).
fn sun_ra_dec(jd: f64) -> (f64, f64) {
    let n = jd - 2_451_545.0;
    let l = (280.460 + 0.9856474 * n).rem_euclid(360.0);
    let g = (357.528 + 0.9856003 * n).rem_euclid(360.0).to_radians();
    let lam = (l + 1.915 * g.sin() + 0.020 * (2.0 * g).sin()).to_radians();
    let eps = (23.439 - 0.0000004 * n).to_radians();
    let ra = (eps.cos() * lam.sin()).atan2(lam.cos()).to_degrees().rem_euclid(360.0);
    let dec = (eps.sin() * lam.sin()).asin().to_degrees();
    (ra, dec)
}

/// Low-precision lunar equatorial coordinates (RA deg, Dec deg) accurate to ~0.2 deg (Meeus/USNO).
fn moon_ra_dec(jd: f64) -> (f64, f64) {
    let d = jd - 2_451_545.0;
    let t = d / 36525.0;
    let l0 = (218.316 + 13.176396 * d).rem_euclid(360.0);
    let m = (134.963 + 13.064993 * d).rem_euclid(360.0).to_radians();
    let f = (93.272 + 13.229350 * d).rem_euclid(360.0).to_radians();
    let lam = (l0 + 6.289 * m.sin()).to_radians();
    let beta = (5.128 * f.sin()).to_radians();
    let eps = (23.4393 - 0.0130 * t).to_radians();
    let x = beta.cos() * lam.cos();
    let y = eps.cos() * beta.cos() * lam.sin() - eps.sin() * beta.sin();
    let z = eps.sin() * beta.cos() * lam.sin() + eps.cos() * beta.sin();
    let ra = y.atan2(x).to_degrees().rem_euclid(360.0);
    let dec = z.clamp(-1.0, 1.0).asin().to_degrees();
    (ra, dec)
}

fn parse_site(site: Option<&str>) -> Result<(f64, f64)> {
    let text = site
        .map(|s| s.to_string())
        .or_else(|| env::var("DARKROOM_SITE").ok())
        .unwrap_or_default();
    if text.trim().is_empty() {
        return Err(StageError::new(
            "plan check needs the site: --site LAT,LON or DARKROOM_SITE=LAT,LON",
        ));
    }
    let parts: Vec<&str> = text.split(',').collect();
    if parts.len() != 2 {
        return Err(StageError::new(format!(
            "site {text:?}: expected LAT,LON in degrees, east positive"
        )));
    }
    let lat: f64 = parts[0].trim().parse().map_err(|_| StageError::new("invalid latitude"))?;
    let lon: f64 = parts[1].trim().parse().map_err(|_| StageError::new("invalid longitude"))?;
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return Err(StageError::new("latitude must be -90..90 and longitude -180..180"));
    }
    Ok((lat, lon))
}

fn zwo_request(method: &str, path: &str, body: Option<serde_json::Value>) -> Result<serde_json::Value> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(30))
        .build();
    let url = format!("{API}{path}");
    let req = agent
        .request(method, &url)
        .set("Content-Type", "application/json")
        .set("X-Lang", "en")
        .set("x-service-platform", "seestar")
        .set("x-params", r#"{"platform":"darkroom"}"#);
    let resp = if let Some(b) = body {
        req.send_string(&b.to_string())
    } else {
        req.call()
    }
    .map_err(|e| StageError::new(format!("could not reach ZWO's plan-sharing service: {e}")))?;

    let mut raw = String::new();
    resp.into_reader().take(4_000_000).read_to_string(&mut raw)?;
    let reply: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|_| StageError::new("ZWO's plan-sharing service sent a non-JSON reply"))?;
    if reply.get("code").and_then(|v| v.as_i64()) != Some(200) {
        return Err(StageError::new(format!(
            "ZWO's plan-sharing service refused: {:?} {:?}",
            reply.get("code"),
            reply.get("msg")
        )));
    }
    Ok(reply.get("data").cloned().unwrap_or(serde_json::json!({})))
}

pub fn run_plan_show(file: &Path) -> Result<()> {
    let plan = load_plan(file)?;
    println!("{}", summary(&plan));
    println!();
    println!(
        "{}",
        serde_json::to_string_pretty(&share_targets(&plan, true)).unwrap()
    );
    Ok(())
}

pub fn run_plan_check(
    file: &Path,
    site: Option<&str>,
    date_arg: Option<&str>,
    tz_arg: Option<&str>,
    min_alt: f64,
) -> Result<()> {
    let plan = load_plan(file)?;
    let (lat, lon) = parse_site(site)?;
    let date_str = date_arg
        .map(|s| s.to_string())
        .or_else(|| plan.date.clone())
        .unwrap_or_else(|| Local::now().format("%Y-%m-%d").to_string());
    let base_date = NaiveDate::parse_from_str(&date_str, "%Y-%m-%d")
        .map_err(|_| StageError::new(format!("invalid date {date_str:?} (expected YYYY-MM-DD)")))?;
    let tz: Option<Tz> = match tz_arg {
        Some(z) => Some(
            z.parse::<Tz>()
                .map_err(|_| StageError::new(format!("unknown time zone {z:?}")))?,
        ),
        None => None,
    };

    println!("{}", summary(&plan));
    println!(
        "\nevening of {date_str}; times are {}",
        tz_arg.unwrap_or("local")
    );

    let midnight = base_date.and_hms_opt(0, 0, 0).unwrap();
    for t in &plan.targets {
        println!("\n{}", t.name);
        let mut mins: Vec<i64> = (t.start_min..t.start_min + t.duration_min)
            .step_by(30)
            .collect();
        mins.push(t.start_min + t.duration_min);
        for m in mins {
            let naive: NaiveDateTime = midnight + chrono::Duration::minutes(m);
            let utc: DateTime<Utc> = if let Some(z) = tz {
                local_to_utc(&z, &naive)?
            } else {
                local_to_utc(&Local, &naive)?
            };
            let jd = julian_day(utc);
            let alt = eq_to_alt_deg(t.ra_hours * 15.0, t.dec_deg, lat, lon, jd);
            let (sra, sdec) = sun_ra_dec(jd);
            let (mra, mdec) = moon_ra_dec(jd);
            let sun_alt = eq_to_alt_deg(sra, sdec, lat, lon, jd);
            let moon_alt = eq_to_alt_deg(mra, mdec, lat, lon, jd);
            let moon_sep = crate::mosaic::separation_deg(mra, mdec, t.ra_hours * 15.0, t.dec_deg);
            let sun_moon_sep = crate::mosaic::separation_deg(sra, sdec, mra, mdec);
            let moon_lit = (1.0 - sun_moon_sep.to_radians().cos()) * 0.5;

            let mut flags = Vec::new();
            if alt < min_alt {
                flags.push(format!("below {min_alt} deg"));
            }
            if sun_alt > -18.0 {
                flags.push(if sun_alt < 0.0 { "twilight" } else { "daylight" }.into());
            }
            if moon_alt > 0.0 {
                flags.push(format!(
                    "Moon up, {:.0}% lit, {:.0} deg away",
                    moon_lit * 100.0,
                    moon_sep
                ));
            }
            let suffix = if flags.is_empty() {
                String::new()
            } else {
                format!("   <- {}", flags.join("; "))
            };
            println!(
                "  {}  alt {:5.1}  sun {:6.1}  moon {:6.1}{suffix}",
                naive.format("%H:%M"),
                alt,
                sun_alt,
                moon_alt
            );
        }
    }
    Ok(())
}

pub fn run_plan_qr(file: &Path, out: &Path, yes: bool) -> Result<()> {
    let plan = load_plan(file)?;
    let out = expand_str(&out.to_string_lossy());
    if out.is_dir() {
        return Err(StageError::new(format!("--out {} is a directory", out.display())));
    }
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() && !parent.is_dir() {
            return Err(StageError::new(format!(
                "output directory does not exist: {}",
                parent.display()
            )));
        }
    }
    println!("{}", summary(&plan));
    println!(
        "\nThis uploads the plan to ZWO's server (api.seestar.com). Anyone with the link can read it,\nand it cannot be deleted."
    );
    if !yes {
        if !io::stdin().is_terminal() {
            return Err(StageError::new(
                "not uploading: not an interactive terminal (run in a terminal and type yes, or pass --yes)",
            ));
        }
        print!("Type yes to upload: ");
        let _ = io::stdout().flush();
        let mut s = String::new();
        let _ = io::stdin().read_line(&mut s);
        if !s.trim().eq_ignore_ascii_case("yes") {
            println!("Not uploaded.");
            return Err(StageError::new("cancelled"));
        }
    }

    let now_ms = Utc::now().timestamp_millis();
    let item = serde_json::json!({
        "id": "",
        "payload": serde_json::to_string(&share_targets(&plan, false)).unwrap(),
        "name": plan.name,
        "createTime": now_ms,
        "operationTime": now_ms,
        "operation": "update",
        "recommendDurationMinute": plan.total_min(),
        "extra": r#"{"wideIncrementId":0}"#
    });
    let body = serde_json::json!({
        "payload": item.to_string(),
        "metadata": {
            "planName": plan.name,
            "targetCount": plan.targets.len(),
            "shootingDurationMinutes": plan.total_min()
        }
    });
    let data = zwo_request("POST", "/v1/share/plan/qrcode", Some(body))?;
    let qr = data.get("qrcode").and_then(|v| v.as_str()).unwrap_or("");
    if qr.is_empty() {
        return Err(StageError::new("ZWO's plan-sharing service returned no QR code"));
    }
    let b64 = qr.split(',').next_back().unwrap_or(qr);
    let png = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|e| StageError::new(format!("invalid QR base64: {e}")))?;
    fs::write(&out, png)?;
    println!(
        "saved {}. In the Seestar app: Plan > Scan QR Code > Gallery.",
        out.display()
    );
    Ok(())
}

pub fn run_plan_import(link: &str, out: Option<&Path>) -> Result<()> {
    let sid = share_id(link)?;
    let data = zwo_request("GET", &format!("/v1/share/plan/{sid}"), None)?;
    let item_str = data
        .get("payload")
        .and_then(|v| v.as_str())
        .ok_or_else(|| StageError::new("unexpected shared plan format"))?;
    let item: serde_json::Value = serde_json::from_str(item_str)
        .map_err(|_| StageError::new("unexpected shared plan format"))?;
    let name = item
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Seestar plan")
        .to_string();
    let t_str = item.get("payload").and_then(|v| v.as_str()).unwrap_or("[]");
    let items: Vec<serde_json::Value> = serde_json::from_str(t_str).unwrap_or_default();
    let mut targets = Vec::new();
    for t in items {
        let Some(rd) = t.get("target_ra_dec").and_then(|v| v.as_array()) else { continue };
        let (Some(ra), Some(dec)) = (rd.first().and_then(|v| v.as_f64()), rd.get(1).and_then(|v| v.as_f64())) else {
            continue;
        };
        let exp_ms = t
            .get("camera")
            .and_then(|c| c.get("exp_ms"))
            .and_then(|e| e.get("stack_l"))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        targets.push(PlanTarget {
            name: t.get("target_name").and_then(|v| v.as_str()).unwrap_or("Target").to_string(),
            ra_hours: ra,
            dec_deg: dec,
            start_min: t.get("start_min").and_then(|v| v.as_i64()).unwrap_or(0),
            duration_min: t.get("duration_min").and_then(|v| v.as_i64()).unwrap_or(60),
            exposure_s: exp_ms / 1000.0,
            lp_filter: t.get("lp_filter").and_then(|v| v.as_bool()).unwrap_or(false),
        });
    }
    targets.sort_by_key(|t| t.start_min);
    let plan = Plan { name, targets, date: None };
    let text = to_toml(&plan);
    if let Some(p) = out {
        if p.exists() {
            return Err(StageError::new(format!("{} exists; not overwriting it", p.display())));
        }
        fs::write(p, &text)?;
        println!("wrote {}", p.display());
    } else {
        print!("{text}");
    }
    Ok(())
}


/// A plan's local clock time as UTC. A time repeated when clocks go back takes the first
/// (earlier) instant; a time skipped when clocks go forward is read with the offset in force
/// just before the change, as Python's zoneinfo does, so `plan check` never fails on it.
pub fn local_to_utc<Z: TimeZone>(z: &Z, naive: &NaiveDateTime) -> Result<DateTime<Utc>> {
    if let Some(t) = z.from_local_datetime(naive).earliest() {
        return Ok(t.with_timezone(&Utc));
    }
    let before = *naive - chrono::Duration::hours(3);
    let off = z
        .from_local_datetime(&before)
        .earliest()
        .ok_or_else(|| StageError::new(format!("cannot place local time {naive} in the time zone")))?
        .offset()
        .fix()
        .local_minus_utc();
    Ok(Utc.from_utc_datetime(&(*naive - chrono::Duration::seconds(off as i64))))
}

const LINK_HOSTS: [&str; 3] = ["app.zwoastro.com", "test-app.zwoastro.com", "zwo.biz"];

/// The share id in a Seestar plan link (https://app.zwoastro.com/Seestar/plan?id=...), or a
/// bare id. Other hosts and paths are refused, so a pasted link cannot steer the request.
pub fn share_id(link: &str) -> Result<String> {
    let link = link.trim();
    let ok_id = |s: &str| !s.is_empty() && s.len() <= 128 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let Some(rest) = link.strip_prefix("https://").or_else(|| link.strip_prefix("http://")) else {
        if link.contains("://") || !ok_id(link) {
            return Err(StageError::new(format!("not a share link or ID: {link:?}")));
        }
        return Ok(link.to_string());
    };
    let bad = || StageError::new(format!("not a Seestar plan link: {link:?}"));
    let (hostpath, query) = rest.split_once('?').ok_or_else(bad)?;
    let (host, path) = hostpath.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((hostpath, String::new()));
    if !LINK_HOSTS.contains(&host.to_ascii_lowercase().as_str()) || path != "/Seestar/plan" {
        return Err(bad());
    }
    let query = query.split('#').next().unwrap_or("");
    let sid = query.split('&').find_map(|kv| kv.strip_prefix("id=")).ok_or_else(bad)?;
    if !ok_id(sid) {
        return Err(bad());
    }
    Ok(sid.to_string())
}

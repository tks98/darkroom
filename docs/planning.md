# Planning a night

`darkroom plan` keeps Seestar observing plans as files. It also makes the QR code that the Seestar app imports. The plans in [plans/](../plans) are the plans for nights already shot.

## A plan file

A plan file is TOML:

```toml
name = "M42 then M81 M82"
date = "2026-12-08"      # the evening; only `plan check` uses it
exposure = 30            # sub length in seconds
lp_filter = false        # true: the dual-band LP filter

[[target]]
name = "M 42"
ra = "05:35:17.3"        # hours: "HH:MM:SS" or decimal hours
dec = "-05:23:28"        # degrees: "DD:MM:SS" or decimal degrees
start = "21:00"
end = "03:30"            # a time before noon is the next morning

[[target]]
name = "M 81"
ra = "09:55:43.0"
dec = "+69:22:12"
start = "03:30"
end = "05:30"
```

Rules for the file:

- Times are local clock times. A time before noon is after midnight.
- Targets must not overlap.
- A target can set its own `exposure` and `lp_filter`. Otherwise it uses the values at the top of the file.
- The plan cannot set the gain. The app's own setting applies.

To combine nights, give a target the same name and coordinates every night. The Seestar puts the target name in the file names of the subs, so the same name keeps the nights together. It can replace the name with a catalogue name: a target named `"M 81"` was filed as `NGC 3031`. Use the name it filed the first night under. The same coordinates keep the framing the same. [Several nights](usage.md#several-nights) explains how to stack them.

## Commands

| Command | What it does |
|---|---|
| `darkroom plan show PLAN.toml` | Prints the targets and times, and the JSON that the app gets. |
| `darkroom plan check PLAN.toml --site LAT,LON` | Prints the altitude of each target, the Sun and the Moon over its time slot. |
| `darkroom plan qr PLAN.toml --out plan.png` | Uploads the plan to ZWO and saves the QR code. |
| `darkroom plan import LINK --out PLAN.toml` | Writes a plan shared from the app as a plan file. |

`check` works offline. Give the site with `--site`, or set `DARKROOM_SITE=LAT,LON`. One decimal place is enough. It flags times below 25° (`--min-alt`), twilight, and a Moon above the horizon. `--tz` sets the time zone of the plan's times. The default is the computer's time zone.

To import the QR code on the phone, open the Seestar app and go to **Plan > Scan QR Code > Gallery**. Then pick the image.

## What the upload shares

The QR code holds only a link, `https://app.zwoastro.com/Seestar/plan?id=<id>`. The plan itself is kept on ZWO's server, `api.seestar.com`. So `plan qr` uploads the plan there.

- Anyone with the link or the QR code can read the plan.
- You cannot delete a shared plan.
- The plan holds the plan name, the target names, the sky coordinates, the local start times and the exposure. It holds no location, no date and no account.
- Each run makes a new share. Run it once per plan.

`plan qr` asks you to type `yes` before it uploads. `--yes` skips the question.

The share format is not documented by ZWO. seestarpy found it by reverse-engineering the Seestar app 3.4.1 ([seestarpy](https://github.com/astronomyk/seestarpy), `plan.py`). An app update can change it. A plan in this format was imported and run on 8 December 2026.

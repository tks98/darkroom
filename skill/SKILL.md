---
name: darkroom
description: Process deep-sky astrophotography sub-frames into a finished image with the darkroom CLI (Siril, GraXpert, StarNet). Use when the user asks to stack, process, edit or finish astro subs or lights (for example from a ZWO Seestar), to reprocess or tune an image made with darkroom, or to debug a darkroom stage. Not for planetary, lunar or solar video stacking.
---

# darkroom: sub-frames to finished deep-sky image

darkroom is a command-line pipeline. Each stage reads the file of the previous
stage from a work directory and writes its own file:

| Stage | Tool | Output |
|---|---|---|
| `stack` | Siril: calibrate, register, reject, stack | `stack.fit` |
| `bge` | GraXpert background extraction | `bge.fits` |
| `color` | Siril plate solve + SPCC colour calibration | `spcc.fit` |
| `denoise` | GraXpert denoise model on the GPU | `denoised.fits` |
| `deconv` | optional, off by default: GraXpert deconvolution model | `deconvolved.fits` |
| `stretch` | Siril arcsinh + autostretch | `stretched.fit/.tif/.jpg` |
| `starnet` | StarNet2 star removal | `starless.tif` |
| `finish` | Python: enhance, shrink stars, recombine, crop | `final.tif/.jpg` |

The tool calculates the numbers. Your task is to look at the images. Decide
whether each stage improved them.

This skill works with any agent that can run shell commands. It also assumes
that you can look at images. If you cannot look at images, do these steps:

1. Tell the user the measurements that this skill asks for (frames kept, sky
   levels, clipped pixels, noise).
2. Make the preview JPGs anyway.
3. Ask the user to look at them before you continue.

## Before you start

0. If Siril, GraXpert or the denoise model is missing, `darkroom setup`
   installs them. On Linux or Windows, use the Docker image instead.
   `darkroom setup` asks before it installs GraXpert. Apple has not notarized
   the Mac build of GraXpert. That answer is the user's to give. Permission
   for GraXpert to run afterwards is also the user's to give. Never pass
   `--allow-unnotarized` for the user.
1. Find the repo. This skill's folder is `<repo>/skill`. Often a symlink in
   the agent's skills folder points to it, so resolve the link. Use
   `<repo>/.venv/bin/darkroom`.
   If there is no `.venv`, run `bash <repo>/setup.sh` first.
2. Run `darkroom doctor --work WORK --subs SUBS`. Fix every FAIL before
   processing. A WARN is information only. It does not block processing. See
   "Known failures".
3. Survey the data before you promise anything:
   - Count the FITS subs (`.fit`, `.fits` or `.fts`). The stack takes the subs
     that match the camera's `sub_glob`, or else all of them.
   - Read one FITS header (exposure, gain, temperature, filter, Bayer pattern,
     target).
   - Look at a few of the camera's preview JPGs, spread across the session.
4. Never write inside the folder that holds the user's raw subs. Never delete
   or move the raw subs. Work in a separate work directory on a disk with
   space. Stacking needs about 80 MB per sub (roughly 31 GB for 400 subs).

## Running it

```sh
darkroom init --work WORK --subs SUBS --dark-library DARKLIB   # or --dark FILE, or --no-dark
# a cooled camera with folders (or master files) of calibration frames:
darkroom init --work WORK --subs SUBS --dark DARKS --bias BIASES --flats FLATS
# look over WORK/darkroom.toml: [finish] crop, and [starnet] dir if StarNet is not from get-starnet
darkroom run --work WORK --to stack        # first time: one stage at a time
darkroom run --work WORK                   # later: everything that is out of date
```

`init` does these steps:

- It reads the FITS headers.
- It detects the camera preset.
- It picks the master dark (same exposure and gain, nearest temperature).
- It writes a commented `WORK/darkroom.toml`. This file lists every setting
  and the source of its value.

Read the summary from `init`: frame count, total integration, sensor
temperature range, and any warning.

`--dark`, `--bias` and `--flats` each take a master file or a folder of raw
frames. At stack time, darkroom stacks each folder into
`WORK/masters/master_*.fit`. `init` lists each set and checks it against the
lights. Tell the user every error and every warning.
[Calibration frames](https://github.com/tks98/darkroom/blob/main/docs/usage.md#calibration-frames)
gives the recipe, the rebuild rules and each check.

For a dual-band filter that SPCC does not list
(FITS filter such as "HaO3"), set `[color] narrowband`. For example, use
`"656.28/12,500.7/12,500.7/12"` (H-alpha on red, OIII on green and blue).

`run` executes the stages in order. It skips any stage with an up-to-date
output. After you change a setting, run it again. Only the affected stages
rerun. `--from STAGE` forces that stage and every stage after it. `--force`
forces all stages. Every stage is also a separate command, for example
`darkroom finish --work WORK --gamma 1.4`.
Precedence: flag > `darkroom.toml` > look preset > camera preset > built-in
default.

`stack` refuses to run when `WORK/process` already holds frames from an
earlier run. `--force` clears that folder first. `--reuse-registration`
re-frames and re-stacks the frames already there.

Logs are in `WORK/logs/`. When a stage fails, read its log before you change
anything.

## Checkpoints: look before moving on

The first time on a new target, run one stage at a time (`--to STAGE`). Check
each result. Make a JPG preview. Look at it. Tell the user what you see. A
problem is cheap to fix at the stage that caused it, and expensive to find at
the end.

### Calibration masters (cooled cameras, first `stack`)
- Read `logs/masters.log`. darkroom should stack every frame of each folder.
- Make a strongly stretched preview of `WORK/masters/master_flat.fit`. It is
  a raw CFA image. Bin it 2x2 and divide it by its median. Then show about
  0.85 to 1.05. The preview should be brightest near the middle and become
  darker smoothly toward the corners (vignetting). It may also show a few dark
  rings (dust donuts). Stars, a bright edge or a lopsided gradient mean bad
  flats. Tell the user.

### After `stack`
- Read `logs/stack.log` for the number of frames registered and kept. If the
  stack lost more than about 20% of frames, find the cause (for example
  cloud, wind or trailing).
- Quick-stretch the stack. Look at it at full frame, and at 1:1 in the centre
  and in one corner. Stars should be round to the corners.
- If the camera made its own stack of the same session, put the two stacks
  side by side. darkroom should be at least as good. If it is not, stop. Find
  the cause before you continue.
- Cloud: the default filters rank frames by star sharpness and roundness
  only. Frames with full cloud fail registration automatically. Frames with
  thin cloud can pass. Before you use `[stack] keep_bkg` / `keep_stars`,
  compare a filtered restack against the default for noise and gradient:
  (`darkroom stack --work WORK --reuse-registration --keep-bkg 70 --keep-stars 70 --out stack_clean`).
  On M13, a test dropped the 3 frames with the brightest sky and fewest stars
  (15 down to 12). The gradient did not change, and the stack became 6%
  noisier.
- With flats: compare the corners of a quick-stretched stack with its middle.
  They should be about equally bright, and the dust donuts should be gone. If
  you are not sure, stack once with `--flats none` into a second work
  directory. Compare the corner/centre background of the two stacks. (On
  NGC 2264 the flats lifted the corners from 0.64 to 0.70 of the centre's
  level.) Bright rings or bright corners mean over-correction. The cause is
  flats from another session or filter.
- Dark temperature: `init` or `stack` can warn that the master dark is more
  than 5 °C from the subs. In that case, also make a no-dark stack. Compare
  noise and hot pixels before you choose. (On the M31 data the dark was
  10.6 °C off. The no-dark stack was only 2% noisier, but it left isolated hot
  pixels.) Full write-up:
  [master dark](https://github.com/tks98/darkroom/blob/main/docs/troubleshooting.md#the-master-dark-does-not-match-the-subs).
- Framing: the default (`min`) keeps only the area common to all frames. If
  the mount drifted and that crop cuts into the target, compare
  `darkroom stack --work WORK --reuse-registration --framing cog --out stack_cog`.
  `cog` gives the full sensor frame, with edges about 20% noisier. `max` gives
  the bounding box of all frames. Its edges are ragged and much noisier, and
  its corners are empty. A `max` stack must be cropped, and its brightness
  scale differs from the other framings. To use a framing, set
  `[stack] framing`. Then restack.

### After `stack` on a mosaic
- `init` sets `[stack] mosaic = true` when the pointings in the headers
  spread over more than a quarter of the field. `stack` warns when the data
  looks like a mosaic but the setting is off. Do not stack a mosaic without
  this setting.
- Check "N of M frames plate-solved" and "frames stacked". On the Rosette
  mosaic, 139 of 151 frames solved and darkroom stacked 127. The unsolved
  frames were mostly frames with few stars. Far fewer solved frames mean one
  of these causes:
  - a wrong `[color] focal` or `pixel`
  - catalogues that darkroom could not download (`logs/stack_solve.log`)
- Look at a quick stretch of `stack_full.fit` (the whole canvas) for seams.
  Seams are tiles of different brightness or colour, or steps along frame
  edges. The stack is 32-bit to prevent exactly that. If seams show anyway,
  stop. Tell the user.
- Look at the crop that `stack` printed. `stack.fit` is the largest rectangle
  with data everywhere. With the default `[stack] mosaic_crop = "rotate"`,
  `stack` may turn it ("turned the ... canvas N deg"). On the diagonal
  Orion's Belt mosaic (around Alnilam, with the Flame and Horsehead nebulae), a
  turn of 27.5 deg kept 71% of the pixels with data, instead of 52% upright. North is then no longer up. If the user wants north up, set
  `mosaic_crop = "rect"`. Then restack with `--reuse-registration`. If the
  crop cuts the target, tell the user. Offer to crop `stack_full.fit` by hand
  instead.

### After `bge`
- The background should be even. Measure the sky in a coarse grid away from
  the target. The blocks should agree within a few percent.
- Look at `bge_background.fits`. It should be a smooth gradient. If it shows
  the shape of the target, the model removed real signal. In that case, raise
  `[bge] smoothing`.

### After `color`
- Read the SPCC lines in `logs/color.log`. Find how many stars Siril used,
  and whether Siril warned that the fit was imprecise. Tell the user about the
  warning. Do not hide it. Through the dual-band LP filter of the Seestar, the
  warning is expected. Siril's narrowband mode did not change the result.
- `color` keeps a local copy of SPCC's star spectra (`[color] spcc_local`,
  on by default). Before it runs Siril, it downloads what a new field needs.
  Its output says how much it downloaded, or that the copy already covered the
  field.
- If `color` stops because Siril "could not download the star spectra",
  see "Known failures". Do not skip colour calibration.
- The plate-solve result (pixel scale, field centre) should match the camera.

### After `denoise`
- Compare a 1:1 crop before and after. At the default strength, noise should
  drop by roughly half. The faint structure should not turn to plastic. If
  denoise removes detail, lower `[denoise] strength`.
- A stronger denoise can clean a grainy sky but make the target paler. In
  that case, keep `strength` for the target. Set `[denoise] sky_strength` for
  the sky (0.9 on M42). darkroom blends the two after the stretch. Check
  `stretched_mask.jpg`: white should cover the target and bright stars. Look
  for a seam at 1:1.

### After `deconv` (only when `[deconv] strength` > 0)
- The stage is off by default. It needs GraXpert's deconvolution model, which
  it downloads the first time. Read the measured star FWHM in
  `logs/deconv.log` (`psf auto: ...`). For a Seestar, 2 to 4 pixels is normal.
- Compare 1:1 crops of `denoised.fits` and `deconvolved.fits` at the same
  quick stretch. Use a bright star, the brightest part of the target, and a
  patch of sky. Fine structure should become slightly crisper and stars
  slightly tighter.
- Look for dark rings around bright stars. Also look for a crunchy, grainy sky
  or noise that became worms. If you see either, lower `[deconv] strength`. To
  disable the stage, set it to 0. Then compare again.

### After `stretch`
- The sky should be dark grey, not black. The brightest core should not be
  pure white. A flat, washed-out target means the arcsinh factor is too high.
  A blown core means the autostretch is too aggressive.
- If a galaxy core is white with no dust lanes inside it, try
  `[stretch] method = "ghs"` as a variant. This is Siril's generalised
  hyperbolic stretch. On M31 with SPCC colour, it prevented a blown core and
  showed the dust lanes to the centre. With `ghs_sp = "auto"`, the stage
  prints the sky level that it used as SP. This value should be a small number
  near the linear level of the sky (0.0023 on M31), not 0.
- If `[stretch] balance` is not 1,1,1, look for a colour cast (teal, purple)
  in the sky and the outer disk. Do this before you continue.

### After `starnet`
- Look at `starless.tif`. Look for blotches or holes where bright stars were.
  Also look for real detail (star clouds, small galaxies) that StarNet removed
  with the stars.

### After `finish`
Check these points at 1:1 in the core, each corner, any companion objects, and
an outer part of the target:
- Background neutral and even. Measure R, G and B as the median of all the
  pixels in a patch of sky. Do not measure only the darkest pixels. That
  method is biased toward the noisiest channel and shows a cast that is not
  there.
- No clipped highlights.
- Stars smaller, but all still present. If faint stars vanished, the star
  reduction is too strong.
- Colour plausible for the object. No colour fringe where the galaxy mask
  ends.

## Tuning: always compare variants

Never tune a look by changing one number and declaring it better. For every
aesthetic setting, do these steps:

1. Render two or three variants.
2. Put them side by side with the current result (full frame, plus 1:1 crops
   of the regions that matter).
3. Look at the sheet.
4. Choose one variant.
5. Tell the user which variant you chose and what was wrong with the others.

`finish` takes about a second, so variants are cheap:

```sh
darkroom finish --work WORK --gamma 1.4 --out try_g14
darkroom finish --work WORK --gamma 2.0 --out try_g20
```

The tables below are the short form. The full explanations, images and M31
results are in
[tuning](https://github.com/tks98/darkroom/blob/main/docs/tuning.md#how-far-is-too-far).

The main `finish` settings, their effect, and what too far looks like:

| Setting | Effect | Too far |
|---|---|---|
| `gamma` (star layer) | >1 shrinks stars by dimming halos more than cores | around 2.0 the field looks thinned out |
| `erode` | morphological star shrink | any value deletes the faint 1 to 2 px stars. Leave at 0 |
| `mid` | <0.5 brightens the starless layer | core blows out, background lifts |
| `sat` | overall saturation of the starless layer | noise turns into colour blotches |
| `yb` | stretches yellow/blue differences inside the target only | core goes green-yellow, arms purple (seen at 2.6 on M31) |
| `core` | lowers a near-white core, keeps its detail | flat, greyish core (0.4 on M31) |
| `sharpen` | masked unsharp mask on the target | halos along dust lanes, grain |
| `sharpen_radius` | 2 sharpens fine detail. Around 25 acts as local contrast and clears a hazy look (M31 with GHS: `sharpen` 0.8, radius 25) | `sharpen` 1.2 at radius 25 looked crunchy and grainy at 1:1 |
| `black` | black point on the starless layer. Raise it if the sky looks grey (0.06 took M31's sky from about 31/255 to 19/255) | 0.08 started eating the faint outer disk |
| `crop` | `"W:H"` (largest box of that shape centred on the brightest part of the target), or `"x,y,w,h"` | target touching the edge. Use `crop_center` if the centre is wrong |

These `[stretch]` settings are worth varying for a galaxy. `stretch`
overwrites `stretched.*`. Keep the current finish with `finish --out NAME`.
Then run `stretch`, `starnet` and `finish` again for each variant:

| Setting | Effect | Too far |
|---|---|---|
| `method = "ghs"` | generalised hyperbolic stretch around the sky level instead of arcsinh. Keeps a bright core from blowing out (`ghs_d` 4, `ghs_b` 12, `ghs_hp` 0.9, `ghs_sp` auto on M31) | not seen on M31. Compare against the asinh result before keeping it |
| `balance = "R,G,B"` | multiplies the linear channels before the stretch. `"0.92,0.90,1.18"` gave M31 a blue-lavender outer disk | `"0.78,1,1.32"` gave a teal cast. `"0.88,0.86,1.26"` with higher `[finish] sat` and `yb` gave a hard purple edge at the galaxy mask |

The `galaxy` look stays on `asinh` with `balance = "1,1,1"`. GHS with
`balance = "0.92,0.90,1.18"` is the suggested variant to try on a galaxy.

If a galaxy has a purple disk and a yellow core, a balance change will not fix
it. The image goes green first. Try `[finish] blue_shift` and `core_white`
instead:

| Setting | Effect | Too far |
|---|---|---|
| `blue_shift` | turns purple hues (Oklab 290 to 360) toward blue, leaves yellow and brown alone. 1 turned M31's purple disk blue | not seen at 1 on M31. Check the sky stays neutral and star halos have no blue fringe |
| `core_white` | takes colour out where the image is bright (Oklab lightness above 0.5, fully above 0.8). 0.75 made M31's yellow core cream-white | not tried above 0.75. Expect a grey core with no warm centre |

`yb`, `balance`, `blue_shift` and `core_white` are cosmetic. They make
regions easier to tell apart or shift the overall tint. The result is then no
longer measured colour. Tell the user this when you describe the result.

## Choosing a look

darkroom ships three looks. Pass `--look` to `init`, or set `[target] look`.
[Tuning](https://github.com/tks98/darkroom/blob/main/docs/tuning.md#looks)
describes each preset and its settings.

- `galaxy` (the default): StarNet removes the stars, darkroom enhances the
  galaxy, and the stars return at a smaller size.
- `cluster`: for targets that are made of stars. The look sets
  `[finish] stars = "keep"`. With this setting, StarNet does not run, and
  `gamma`, `star_strength`, `yb`, `core`, `sharpen` and `erode` have no
  effect.
- `nebula`: for emission nebulae. It has no yellow/blue push (`yb = 1`),
  because the push turns hydrogen-alpha orange.

If you are not sure which look applies, run the galaxy look once. Then look at
`starless.tif`. If the target is not in it, use `stars = "keep"`.

For a cluster, tune `[stretch] asinh` first. A value too low washes the core
to white. A value too high mottles the sky with colour noise. Then tune
`[finish] sat` and `black`. A small target needs `crop = "1:1"` (or another
shape) with `crop_scale` below 1.

For a nebula, check at 1:1 that the sky has not turned into coloured
speckles. If it has, lower `[finish] sat`. Also check that the faint outer gas
is visible. If it is not, raise `[stretch] target_bg` a little. Tell the user
that each look comes from one or two images.

## Known failures

Each item says what to recognise and what to do. The linked section in
`docs/troubleshooting.md` has the full symptom, cause and fix.

- GraXpert's own GPU denoise fails on recent macOS. darkroom does not use it.
  If `doctor` says the GPU check fell back to the CPU, `denoise` still works,
  about 15× slower.
  [Details](https://github.com/tks98/darkroom/blob/main/docs/troubleshooting.md#graxperts-gpu-denoise-fails-on-macos).
- Plate solve fails with a catalogue error, or `doctor` shows VizieR as a
  WARN. `color` fetches Gaia DR3 from ESA and retries by itself. If both
  servers are down, wait. Do not skip colour calibration.
  [Details](https://github.com/tks98/darkroom/blob/main/docs/troubleshooting.md#plate-solving-fails-because-the-catalogue-server-is-down).
- `color` stops because Siril "could not download the star spectra". The SPCC
  servers are down or rate-limiting (HTTP 429). Wait, then rerun the stage. Do
  not skip colour calibration. `darkroom catalog fetch --work DIR` fetches a
  field in advance.
  [Details](https://github.com/tks98/darkroom/blob/main/docs/troubleshooting.md#colour-calibration-stops-with-siril-could-not-download-the-star-spectra).
- `siril-cli` starts in `~/Pictures`. In a Siril script that you write by
  hand, pass absolute paths. Run it with `-i` on a copy of Siril's
  `config.1.4.ini`. darkroom never changes the user's Siril settings.
  [Details](https://github.com/tks98/darkroom/blob/main/docs/troubleshooting.md#siril-cli-cannot-find-the-script).
- `denoise`, `deconv` or `finish` refuses to write NaN or infinite values.
  Look at the output of the previous stage first. Crop the stack to the area
  with data. Then rerun. Do not bypass the check.
  [Details](https://github.com/tks98/darkroom/blob/main/docs/troubleshooting.md#a-stage-stops-with-nan-or-infinite-values).
- The stack reruns after subs were added or removed. This is intended. If
  the stack stops and asks for `--force`, ask the user before you pass it,
  because a restack takes a long time.
  [Details](https://github.com/tks98/darkroom/blob/main/docs/troubleshooting.md#the-stack-runs-again-after-subs-were-added-or-removed).
- StarNet is not installed. Run `darkroom get-starnet`. Tell the user that the
  licence will be printed and that they must type `accept`. The acceptance
  must be the user's own. Never pass `--accept-license` for the user. If
  `get-starnet` warns that darkroom has no pinned SHA-256, show the user the
  file, size and SHA-256 that it printed. The user decides whether to
  continue. Never pass `--allow-unpinned` for the user. On macOS, a StarNet2
  that Gatekeeper does not accept stays quarantined, and `doctor` prints how
  to allow it. Allowing it is the user's decision. Until then, the `cluster`
  look and `darkroom star-reduce` work without StarNet.
  [Details](https://github.com/tks98/darkroom/blob/main/docs/troubleshooting.md#starnet-is-not-installed).
  How `get-starnet` works and what the licence allows:
  [StarNet](https://github.com/tks98/darkroom/blob/main/docs/install.md#starnet).
- StarNet v2.0.2 is blocked by Gatekeeper. `doctor` reports the quarantine
  flag and the command that clears it
  (`xattr -dr com.apple.quarantine <folder>`). That is a security decision.
  Explain it to the user. Let the user run the command. Do not run it
  yourself. StarNet2 2.6 from `get-starnet` is signed and does not have this
  problem. [Details](https://github.com/tks98/darkroom/blob/main/docs/troubleshooting.md#starnet-v202-is-blocked-by-gatekeeper).
- In Docker, `docker/darkroom-docker` mounts the user's folders at `/subs`,
  `/darks` and `/work`. Use those paths inside the container. Under emulation
  on Apple Silicon, SPCC crashes. Run the `color` stage natively, or use the
  image on an x86-64 machine.
  [Details](https://github.com/tks98/darkroom/blob/main/docs/troubleshooting.md#colour-calibration-crashes-in-docker-on-apple-silicon).
  See also [Docker](https://github.com/tks98/darkroom/blob/main/docs/docker.md).
- "Python quit unexpectedly" on every Siril run (macOS 27, Siril 1.4.5, Siril
  bug #1957). The crash does not affect darkroom's results. Do not stop the
  run. The workaround changes Siril's own files. Explain it to the user and
  let the user decide.
  [Details](https://github.com/tks98/darkroom/blob/main/docs/troubleshooting.md#python-quit-unexpectedly-every-time-siril-runs).
- The shell is often zsh, which does not split unquoted variables into words.
  Quote paths, because the Seestar's folders contain spaces. Pass arguments
  explicitly. [Details](https://github.com/tks98/darkroom/blob/main/docs/troubleshooting.md#the-shell-splits-paths-with-spaces).

## Planning the next night

`darkroom plan` keeps Seestar plans as TOML files and makes the QR code that
the Seestar app imports. [Planning a night](https://github.com/tks98/darkroom/blob/main/docs/planning.md)
describes the file.

- To combine nights, use the target name and coordinates of the earlier
  nights.
- Run `darkroom plan check PLAN --site LAT,LON` to see the altitudes, the Sun
  and the Moon. Never write the site into a file.
- `darkroom plan qr` uploads the plan to ZWO's server. The share is public and
  cannot be deleted. Ask the user before each upload. Pass `--yes` only after
  the user approves.

## Housekeeping

- `WORK/process/` holds the calibrated and registered frames, which use most
  of the disk space. Ask the user before you delete the folder. If the user
  wants that every time, set `[stack] clean = true`.
- Keep the linear files (`stack.fit` … `denoised.fits`) and `darkroom.toml`
  with the result.

Sizes and details:
[disk space and cleanup](https://github.com/tks98/darkroom/blob/main/docs/usage.md#disk-space-and-cleanup).

## Privacy

FITS and TIFF headers from these cameras contain the latitude and longitude of
the observing site and a device ID. Before anything is shared, published or
committed, follow these rules:
- Share JPG or PNG rebuilt from pixels, with no EXIF, XMP or ICC data.
- Never put FITS or TIFF files, logs or `darkroom.toml` into a repository or a
  public post. `darkroom.toml` holds local paths.

The same rules for people:
[sharing results](https://github.com/tks98/darkroom/blob/main/docs/usage.md#sharing-results).

## Reporting to the user

Start with the result and how it compares with what the user had. State how
many frames the stack used and the total integration time. State plainly what
was not fixed (a bright core, a noisy edge) and what is cosmetic. Show the
image.

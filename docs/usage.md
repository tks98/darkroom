# Using darkroom

This page covers the CLI. For Windows desktop processing, see the [Windows walkthrough](../tutorials/windows.md). For the Mac app, see the illustrated guides to [choosing an input](../macos/README.md#choose-what-to-open), [editing](../macos/README.md#one-editing-session), [adding nights](../macos/README.md#living-projects) and [export](../macos/README.md#export-a-photograph).

## A new target

Describe the target once, then run it:

```sh
darkroom init --work m31 --subs path/to/lights --dark-library path/to/darklibrary
darkroom run  --work m31
```

`init` reads the FITS headers of the subs and writes `m31/darkroom.toml`. It detects the camera and picks a master dark. It also prints a summary that you should read: frame count, total integration time, the sensor temperature range over the session, and any warning. For the M31 data it looked like this:

```
  target        M 31
  subs          404 frames matching Light_*.fit
  exposure      30 s each, 3 h 22 min in total
  gain          200
  filter        IRCUT -> SPCC filter "UV/IR Block"
  sensor temp   median 10.9 C (range 8.6 to 21.4)
  optics        focal length 160 mm, pixel 2.9 um, Bayer GRBG
  camera        seestar-s30-pro (detected from the FITS header)
  look          galaxy
```

To choose the dark, use one of these flags:

- `--dark FILE` for one particular master dark
- `--dark DIR` for a folder of raw darks
- `--no-dark` to stack without one

With a cooled camera, add `--bias` and `--flats` (see [calibration frames](#calibration-frames)).

Use `--look cluster` for a target made of stars and `--look nebula` for an emission nebula (see [Looks](tuning.md#looks)).

The config file lists every setting. The settings that `init` did not set are commented out. Each one shows the value in effect and where that value comes from. So the file is also a record of how the image was made. Before the first run, set `[finish] crop` if you want one. darkroom finds a StarNet installed by `darkroom get-starnet` by itself. For any other StarNet, set `[starnet] dir` (or `DARKROOM_STARNET_DIR`).

## Calibration frames

The Seestar keeps its own master darks, and that is all it needs. With a cooled astronomy camera you usually have folders of raw calibration frames instead: darks, bias frames and flats. Give `init` the folders:

```sh
darkroom init --work ngc2264 --subs path/to/lights --dark path/to/darks --bias path/to/biases --flats path/to/flats
```

Each of `--dark`, `--bias` and `--flats` takes either a master file or a folder of raw frames. So do `[target] dark`, `bias` and `flats` in `darkroom.toml`. At stack time darkroom stacks each folder into a master in `<work>/masters`:

| Master | How |
|---|---|
| `master_bias.fit` | average of the bias frames, winsorized rejection (3 σ), no normalisation |
| `master_dark.fit` | the same for the darks. No bias is subtracted, since the lights get the whole dark |
| `master_flat.fit` | each flat minus the master bias, then averaged with multiplicative normalisation |

darkroom then calibrates the lights with the master dark, or with the master bias if there is no dark. It divides them by the master flat. The dark also gives the hot and cold pixels to fix.

darkroom checks the paths and contents of the calibration frames, including direct masters. A remount or a change to permissions alone no longer rebuilds a master. Checking calibration content reads those files even on a skipped run, which can take time on a slow drive. A changed bias also rebuilds the flat.

In the Beta 2 source, a saved flat records the bias file and its checksum, or that no bias was used. With the raw flats disconnected, a changed, added or removed bias stops processing. Reconnect the raw flats to rebuild. Older flat records that identify a bias only by path need one rebuild with the originals connected.

Keep your own masters separate from the generated files in `masters/`. If a generated file has changed outside darkroom or lost its record, move it aside before rebuilding. With the raw folders connected, `darkroom run --to stack --force` rebuilds the generated masters and stack.

Short flats (milliseconds) need no flat darks, because the bias replaces them. Without a bias, raw flats keep the camera's bias level and correct too weakly, and darkroom warns. With a dark and no raw flats, darkroom does not use the bias at all.

`init` lists each set with its frame count, exposure, gain, offset, filter, temperature and dates, and checks them against the lights:

- A different frame size or Bayer pattern is an error, because the frames cannot come from the same camera and settings.
- A different gain or offset is a warning. So is a dark of a different exposure, or a dark more than 5 °C from the lights.
- Flats taken through a different filter than the lights are a warning. So are flats taken more than one day before or after the lights.

The same checks run again before every stack. Temperature matters for darks only. Bias frames and flats are fine at any temperature.

Flats correct vignetting and dust shadows only when they match the optical train of the lights:

- the same filter
- the same focus
- the camera not rotated
- no dust moved in between

Ideally, take the flats right after the session. Check `masters/master_flat.fit` once, and the corners of the stack (see [what to check after stack](pipeline.md#what-to-check-after-stack)).

Tested on two targets from a ZWO ASI294MC Pro (Sony IMX294, cooled to 0 °C, gain 120), behind a dual-band Hα/OIII filter at 299 mm. The calibration frames were 18 darks of 300 s, 50 bias frames and 20 flats of 70 ms. I took no flat darks, because 70 ms flats are close enough to bias. I ran both targets with the earlier Python version. I have not rerun them with the Rust version.

- NGC 2264, 55 lights of 300 s: the master flat showed the vignetting (corners 0.93 to 1.02 of the median) and a handful of dust donuts, none deeper than about 0.5%. A stack without flats had corners 11% darker than the centre.
- NGC 292, the Small Magellanic Cloud, 96 lights of 300 s. They used the same darks and bias, and flats taken 21 days later. darkroom warned about the gap. The flats removed a similar falloff (corners 9% below the centre), and nothing looked over-corrected. With donuts this shallow, the test says little about dust from another session.

## Mosaics

The Seestar's mosaic mode moves the mount between frames. It takes a couple of frames at each pointing, at dozens of pointings, and covers a field bigger than the sensor. Normal registration matches every frame against one reference frame and drops the frames that do not overlap it. On a 151-frame Rosette mosaic that lost 58 frames (with the earlier Python version), and `framing = max` left visible rectangles of different depth.

`init` detects a mosaic from the pointings in the FITS headers, when they spread over more than a quarter of the field of view. It then writes `[stack] mosaic = true`. `stack` warns when a mosaic is stacked without it. Use `--mosaic` or `--no-mosaic` to override it for one run. In mosaic mode `stack`:

1. calibrates the frames as usual.
2. fetches the Gaia star spectra for the whole field into darkroom's local catalogue, if they are not there yet. It needs the network only for this.
3. plate-solves every frame with the native solver, using `[color] focal` and `pixel`. The solutions replace registration. In the Beta 2 source, check `logs/stack.log` for rejected exposures and the reason for each rejection. If too few frames register, check the pointing, focal length and pixel size before trying again.
4. keeps the best frames by sharpness and roundness, as usual. It stacks them in 32-bit onto one canvas that holds every frame. It normalises each frame on the areas where frames overlap.
5. finds a wide rectangle with data throughout, turning the image if that saves enough sky. By default, `mosaic_crop = "auto"` then trims edges covered by very few exposures. It keeps at least 70% of that rectangle, moves the plate solution with the crop and saves the original canvas as `stack_full.fit` when it crops.

`stack` prints how many frames were solved and stacked, and the crop. With the earlier Python version, 139 of 151 frames of the Rosette mosaic were solved, and most of the others had too few stars. The 215-frame Orion's Belt mosaic (around Alnilam, with the Flame and Horsehead nebulae) had pointings in a diagonal band.

The later stages need an image with data everywhere, so the canvas has to be cropped. On a diagonal mosaic an upright rectangle wastes most of the canvas. On the Orion's Belt mosaic the largest upright rectangle kept 52% of the pixels with data. So `stack` tries every angle. When the best angle keeps at least 10% more, `stack` turns the image before it crops. With the earlier version, the best angle on that mosaic was 27.5° clockwise, and the crop kept 71% of the pixels with data and all three belt stars, the Horsehead and the Flame Nebula.

A turned image is resampled once, with a cubic spline. Stars become about 2% wider and the noise does not change. North is no longer up, and the plate solution turns with the image. Set `[stack] mosaic_crop = "rect"` to keep the canvas upright (see [configuration](configuration.md#stack)). To keep the wider view, including the noisier edges, use `mosaic_crop = "rotate"`. You can also crop `stack_full.fit` yourself.

For a specific minimum depth, try [cropping by measured coverage](tuning.md#crop-by-measured-coverage) with a separate `--out` name. This overrides the rotation search. The peak may be in a small overlap, so check the logged dimensions and inspect the edges. In this mode, add `--maps` to keep the full image in the maps directory as `full.fit`.

To restack a mosaic with other `keep_*` settings, run `stack` again. A mosaic needs more memory than a normal stack, since the registered frames are as big as the whole canvas.

## Several nights

In the Beta 2 source, an unreadable night or a broken link to a light stops the scan. Check the folder named in the error, reconnect the drive or restore read permission, then retry. Removing a night folder entirely still counts as a change to the selection. Check the frame count before continuing.

To combine nights, put their subs in one folder, or point `subs` at a folder that holds one subfolder per night. darkroom reads the subfolders when the folder itself holds no FITS files. On the same disk, hard links (`ln`) into one folder take no extra space. Keep the exposure, gain and filter the same on every night. The master dark has to match the exposure and gain. If the dark library has darks at several temperatures, darkroom calibrates each sub with the one nearest to its temperature (see [picking a master dark](configuration.md#picking-a-master-dark)). With `framing = "min"` (the default) the result is cropped to the area that every night covers.

Look at each night's frames before you add them. `darkroom inspect` helps (see [checking the subs](#checking-the-subs)). A night with a bright Moon, or frames taken low in the sky or in twilight, add noise as well as signal. `[stack] keep_fwhm` and `keep_round` drop the blurriest frames of the whole set, but not frames that are merely noisy. Do not put those frames in the folder. The [gallery](gallery.md#two-nights) shows how M31 was combined from a dark night and a moonlit one.

## Checking the subs

`darkroom inspect --subs DIR` measures every sub without stacking or writing anything. It reports star size (FWHM, in pixels), roundness, the number of stars, the sky level and the sensor temperature, and lists the subs that stand out:

- `high-fwhm`: stars much wider than the median (focus, seeing or wind)
- `trailed`: stars not round
- `bright-sky`: sky much brighter than the median (Moon, twilight or haze)
- `few-stars`: less than half the median number of stars (cloud)

Add `--json` for every sub's numbers, and `--dark FILE` to subtract a master dark first. On the two nights of M81 (261 subs) it took about 1 s. It flagged 70 subs as `bright-sky` and `few-stars`. They are the second session's subs, taken at the end of twilight. The FWHM and roundness are the numbers that `stack` uses for `keep_fwhm` and `keep_round`. `inspect` does not change what `stack` keeps. To leave subs out, move them out of the folder, or set `keep_*`.

To see exactly which subs survive registration and the quality cuts, run `darkroom stack --work m42 --report-only` after `init`. Add `--report-frames` to see the reasons for each rejection. The [framing preview](tuning.md#preview-the-crop-and-frame-selection) also shows how much sky a few frames can cost you.

## Re-running

**In the Beta 2 source, stack algorithm 6 requires one restack for projects processed with version 5 or earlier.** Connect the original drives for the first `darkroom run`. Darkroom then records the algorithm version, the requested settings and a checksum of `stack.fit`. A restack also reruns the downstream stages included in that command.

`run` runs the stages in order and skips each stage whose output is up to date. A stage counts as up to date when all of these are true:

- its outputs exist
- its outputs are newer than its inputs
- its outputs were made with the settings now in force

So after you change a setting, run the command again, and darkroom redoes only the affected stages. A change to `[finish] gamma` takes about a second, while a change to `[stack]` redoes everything.

The stack's record also holds the number of subs and a digest of their paths, sizes, modification times and platform-specific change or creation times. This includes the night folders. Use `--force` if an importer preserves all of this metadata when replacing a light. Adding or removing a sub triggers a restack even when the new sub is dated before the last stack. The record tracks all matching master darks used for temperature selection. Darkroom verifies the saved stack by SHA-256 before reuse. Model stages also record the pinned model digest and requested execution provider. Switching `--cpu` on or off changes the settings for `stack`, `bge`, `denoise` and `deconv`.

Each record also holds the version of the stage's algorithm in darkroom. When a new version of darkroom changes how a stage computes its output, that stage and the stages after it run again. The records are the files `<work>/logs/<stage>.params.json`. They also hold the darkroom version, which does not cause a rerun.

`stack` keeps no registered frames, so every stack starts from the subs. Keep the work directory outside the raw sub and calibration folders. For `stack` and `finish`, `--out` takes a simple filename stem in the work directory. Paths and names reserved for other stages are rejected. The Beta 2 stacker also checks the main output, mosaic copy, maps, generated masters and logs before writing. Give outputs their own names and keep the log and master directories free of links. To try another framing, change `[stack] framing` (or pass `--framing` with another `--out` name) and run `stack` again.

| Flag | Effect |
|---|---|
| `--to STAGE` | stop after this stage |
| `--from STAGE` | redo this stage and everything after it, up to date or not |
| `--force` | redo everything |

The stages are `stack`, `bge`, `color`, `denoise`, the optional `deconv`, `stretch`, `starnet` and `finish`. [How it works](pipeline.md) describes each one.

If a drive is unplugged, a normal `run` can reuse a saved stack when the algorithm, requested settings and output checksum still match. If the lights are available, darkroom also checks their recorded identities. The Beta 2 source checks each available calibration input independently, including temperature-matched darks. If an older stack record lacks that evidence, reconnect the original drives and run again. A verified, unchanged stack can acquire the new checks without repeating the stack. Keep `logs/stack.params.json` with `stack.fit`. A missing record, changed input path or damaged output requires the source files again. Both `--force` and `--from stack` request a fresh stack.

## Running one stage

Every stage is also a command of its own. Flags override the config file, so you can try something without editing the file:

```sh
darkroom finish --work m31 --gamma 1.4 --out try_g14    # writes try_g14.tif/.jpg, leaves final.* alone
darkroom stack  --work m31 --framing cog --out stack_cog   # writes stack_cog.fit, leaves stack.fit alone
```

`darkroom <command> --help` lists every flag.

## Working offline

Colour calibration needs the Gaia DR3 star spectra of the field. darkroom downloads them the first time it processes a part of the sky, and keeps them (see [the `color` stage](pipeline.md#color)). Models and the SPCC database come from `darkroom fetch-models`. To process a target somewhere without internet access, prepare while you are online. Run `fetch-models`, then run the stages up to `color` once, or fetch the spectra ahead of time:

```sh
darkroom catalog fetch --ra 83.82 --dec -5.39 --radius 2   # any field, in degrees
darkroom catalog status                                     # how much of the sky is stored
```

`--radius` is in degrees and defaults to 2. A Seestar field needs about 15 MB. `darkroom doctor` shows how much of the sky the store holds. `darkroom catalog clear` deletes the store, and darkroom fetches it again when it needs it.

## Look at every stage

The first time you process a new target, run one stage at a time: `--to stack`, then `--to bge`, and so on. Examine each result before you continue. Most problems are visible right away and are cheaper to fix at the stage that caused them. [How it works](pipeline.md) lists what to check after each stage.

To compare versions of the look before you choose, see [comparing variants](tuning.md#comparing-variants).

## Disk space and cleanup

`stack` keeps no calibrated or registered frames in the work folder. It budgets one quarter of physical memory for calibrated frames, capped at 16 GB (`DARKROOM_STACK_RAM_GB` changes that). If they do not all fit, it retains some frames and rereads the uncached subs while stacking. The work folder holds stage outputs, logs, masters and an optional reusable denoise prediction. You can delete `.denoise-prediction.bin` when darkroom is idle. This frees about 100 MB for an uncropped 3840 × 2160 image. The next denoise edit will run inference again. The linear files (`stack.fit` through `denoised.fits`) are the largest. Keep them and `darkroom.toml`. Reprocessing from them is fast.

## Sharing results

FITS and TIFF headers from the Seestar contain the observing site's latitude and longitude and the telescope's device ID. Logs, `darkroom.toml`, recovery records and the Windows project’s `Exposures` list can reveal local paths. Keep the project folder private. Before you share or publish anything, obey these rules:

- Share JPG or PNG files rebuilt from the pixels, with no EXIF, XMP or ICC metadata.
- Do not put FITS files, TIFF files, logs or `darkroom.toml` in public places or in a repository.

## What has not been tested

I have run the Rust version end to end on macOS with Apple Silicon (Metal and CoreML) on three Seestar S30 Pro targets: M31, M42 and M81/M82. The [Windows 11 GPU comparison](releases/windows-gpu-benchmark.md) ran M31, M42 and M81 through export with CUDA and DirectML on an RTX 3080 Ti. The [earlier tests](benchmarks.md) stopped at stretch. The [Ubuntu validation](releases/linux-engine-validation.md) covers processing through export on the CPU and records the separate desktop checks.

Not run with the Rust version yet:

- StarNet on Windows or Linux.
- M13 from raw subs (the subs are gone; the gallery image starts from the Python version's background-extracted stack).
- The two original S30 mosaics from the Python runs and two ZWO ASI294MC Pro targets with raw darks, bias frames and flats.
- Frame-selection percentages other than 90.

I tuned each look on one or two images. The cluster look had only 7.5 minutes of data. The only test of automatic dark selection used a library of copies of one real master dark. darkroom does not support mono or LRGB data.

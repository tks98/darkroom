# Using darkroom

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

Each of `--dark`, `--bias` and `--flats` takes either a master file or a folder of raw frames. So do `[target] dark`, `bias` and `flats` in `darkroom.toml`. At stack time darkroom stacks each folder into a master in `<work>/masters` with Siril's usual recipe:

| Master | How |
|---|---|
| `master_bias.fit` | average of the bias frames, winsorized rejection (3 σ), no normalisation |
| `master_dark.fit` | the same for the darks. No bias is subtracted, since the lights get the whole dark |
| `master_flat.fit` | each flat minus the master bias, then averaged with multiplicative normalisation |

darkroom then calibrates the lights with the master dark, or with the master bias if there is no dark. It divides them by the master flat. The dark also gives the hot and cold pixels to fix.

darkroom rebuilds a master only when frames in its folder are added, removed or replaced, or, for the flat, when the bias changes. Otherwise it reuses the master. A rebuilt master causes a restack of the lights. If a folder is on a drive that is not connected, darkroom uses the master that it built from that folder earlier.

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

Tested on two targets from a ZWO ASI294MC Pro (Sony IMX294, cooled to 0 °C, gain 120), behind a dual-band Hα/OIII filter at 299 mm. The calibration frames were 18 darks of 300 s, 50 bias frames and 20 flats of 70 ms. I took no flat darks, because 70 ms flats are close enough to bias.

- NGC 2264, 55 lights of 300 s:
  - The three masters took 8 seconds. The stack registered all 55 frames and stacked 45 in 30 seconds.
  - The master flat shows the vignetting: corners 0.93 to 1.02 of the median, with the brightest point off-centre. It also shows a handful of dust donuts, none deeper than about 0.5%.
  - I stacked the lights again without flats. The ratio of the two stacks shows what the flats removed: corners 11% darker than the centre, and 22% from the brightest to the darkest part.
  - The darkest tenth of the sky in the corners rose from 0.64 to 0.70 of the centre's. The nebula, which fills the middle of the field, is the rest of that difference. The donuts are too shallow to see in either stack.
- NGC 292, the Small Magellanic Cloud, 96 lights of 300 s. They used the same darks and bias, and flats taken 21 days later. darkroom warned about the gap. All 96 registered, and 78 were stacked in 54 seconds. The flats removed a similar falloff (corners 9% below the centre), and nothing looked over-corrected. With donuts this shallow, the test says little about dust from another session.

## Mosaics

The Seestar's mosaic mode moves the mount between frames. It takes a couple of frames at each pointing, at dozens of pointings, and covers a field bigger than the sensor. Normal registration matches every frame against one reference frame and drops the frames that do not overlap it. On a 151-frame Rosette mosaic that lost 58 frames, and `framing = max` left visible rectangles of different depth.

`init` detects a mosaic from the pointings in the FITS headers, when they spread over more than a quarter of the field of view. It then writes `[stack] mosaic = true`. `stack` warns when a mosaic is stacked without it. Use `--mosaic` or `--no-mosaic` to override it for one run. In mosaic mode `stack`:

1. calibrates the frames as usual.
2. fetches the Gaia stars for the whole field from the ESA archive, in one query. It splits them into the per-frame catalogue files that Siril's plate solver reads, so solving needs no further downloads. Siril keeps these files in `~/Library/Application Support/org.siril.Siril/siril/download_cache` on a Mac and in `~/.config/siril/download_cache` on Linux. That is `$XDG_CONFIG_HOME/siril/download_cache` when that variable is set, and the cache volume in the Docker image. If Siril still asks for a file that darkroom did not predict, the [catalogue fallback](troubleshooting.md#plate-solving-fails-because-the-catalogue-server-is-down) fetches it. Then the frames that missed it are solved again.
3. plate-solves every frame, with `[color] focal` and `pixel`. The solutions replace registration.
4. keeps the best frames by sharpness and roundness, as usual. It stacks them in 32-bit onto one canvas that holds every frame. It normalises each frame on the areas where frames overlap, and feathers their edges.
5. crops the canvas to the largest rectangle that has data in every pixel, at the angle that keeps the most (see below). It keeps the plate solution and moves it with the crop. It keeps the uncropped canvas as `stack_full.fit`.

`stack` prints how many frames were solved and stacked, and the crop. On the Rosette mosaic, 139 of 151 frames were solved, and most of the others had too few stars. Of the solved frames, 127 were stacked, and the 2452×4140 canvas was cropped to 2416×3905. The 215-frame Orion's Belt mosaic (around Alnilam, with the Flame and Horsehead nebulae) had pointings in a diagonal band. Of its frames, 185 were solved and 173 stacked onto a 5017×4582 canvas.

The later stages need an image with data everywhere, so the canvas has to be cropped. On a diagonal mosaic an upright rectangle wastes most of the canvas. On the Orion's Belt mosaic the largest upright rectangle was 3737×2373, 52% of the pixels with data. So `stack` tries every angle. When the best angle keeps at least 10% more, `stack` turns the image before it crops.

On the Orion's Belt mosaic `stack` turned the canvas 27.5° clockwise and kept 4096×2951, 71% of the pixels with data. The crop holds all three belt stars, the Horsehead and the Flame Nebula. The Rosette mosaic is upright already, and its crop is the same as before (2416×3905, 96% of the pixels with data).

`stack` resamples a turned image once, with a cubic spline. Stars become about 2% wider and the noise does not change. North is no longer up, and the plate solution turns with the image. Set `[stack] mosaic_crop = "rect"` to keep the canvas upright (see [configuration](configuration.md#stack)). When the crop still removes too much, start from `stack_full.fit` and crop it yourself.

Tested on the Orion's Belt mosaic's turned crop:

- The angle search and the resampling took 11 seconds.
- GraXpert's background extraction gave a smooth model (3.5% from darkest to brightest).
- The sky was as even as on the upright crop. Block medians were within 0.5 to 1.3 times the noise per channel, against 0.5 to 1.2.
- Siril accepted the turned plate solution for colour calibration ("already plate solved").
- I did not check SPCC itself. Its spectral catalogue server was down that day. Siril crashed when the download failed, on the upright crop too.

`--reuse-registration` restacks an already solved mosaic, for example with other `keep_*` settings. A mosaic needs more disk space than a normal stack, since the registered frames are 32-bit and as big as the whole canvas.

## Several nights

darkroom stacks one folder of subs, so to combine nights, put their subs in one folder. On the same disk, hard links (`ln`) take no extra space. Links into each night's own folder also work, since darkroom links the subs into `<work>/process/subs` itself. Keep the exposure, gain and filter the same on every night. darkroom calibrates the stack with one master dark, and that dark has to match the exposure and gain. With `framing = "min"` (the default) the result is cropped to the area that every night covers.

Look at each night's frames before you add them. A night with a bright Moon, or frames taken low in the sky or in twilight, add noise as well as signal. `[stack] keep_fwhm` and `keep_round` drop the blurriest frames of the whole set, but not frames that are merely noisy. Do not put those frames in the folder. The [gallery](gallery.md#two-nights) shows how M31 was combined from a dark night and a moonlit one.

## Re-running

`run` runs the stages in order and skips each stage whose output is up to date. A stage counts as up to date when all of these are true:

- its outputs exist
- its outputs are newer than its inputs
- its outputs were made with the settings now in force

So after you change a setting, run the command again, and darkroom redoes only the affected stages. A change to `[finish] gamma` takes about a second, while a change to `[stack]` redoes everything.

The stack's record also holds the number of subs and a digest of their names. So if you add or remove a sub, the stack runs again, even when the new sub is dated before the last stack. Work directories stacked before this record existed stay up to date until their next real stack.

Each record also holds the version of the stage's algorithm in darkroom. When a new version of darkroom changes how a stage computes its output, that stage and the stages after it run again. darkroom writes the versions of Siril, GraXpert, onnxruntime and StarNet to the records in `<work>/logs/*.params.json` for reference. These versions do not cause a rerun.

`stack` refuses to run while `<work>/process` still holds the frames of an earlier stack, so frames from two runs never mix. It stops and asks for `--force`, which deletes those frames first. `--reuse-registration` re-frames and re-stacks the frames that are already there.

| Flag | Effect |
|---|---|
| `--to STAGE` | stop after this stage |
| `--from STAGE` | redo this stage and everything after it, up to date or not |
| `--force` | redo everything |

The stages are `stack`, `bge`, `color`, `denoise`, the optional `deconv`, `stretch`, `starnet` and `finish`. [How it works](pipeline.md) describes each one.

`run` keeps an existing stack when its subs folder, dark library or calibration frames are not available, for example on an unplugged drive. This applies only when the settings are the ones the stack was made with. If darkroom cannot apply a changed calibration setting (a mistyped path, frames of another size), the run fails.

## Running one stage

Every stage is also a command of its own. Flags override the config file, so you can try something without editing the file:

```sh
darkroom finish --work m31 --gamma 1.4 --out try_g14    # writes try_g14.tif/.jpg, leaves final.* alone
darkroom stack  --work m31 --reuse-registration --framing cog --out stack_cog
```

`darkroom <command> --help` lists every flag. `examples/m31.sh` is the whole M31 run written out as single commands.

## Working offline

Colour calibration needs star spectra that darkroom downloads for each new part of the sky (see [`spcc_local`](configuration.md#spccs-star-spectra-spcc_local)). Plate solving needs a star list from VizieR or ESA's archive. To process a target somewhere without internet access, prepare while you are online. Run its stages up to `color` once, or fetch the spectra ahead of time:

```sh
darkroom catalog fetch --work m31                          # the field of m31's image
darkroom catalog fetch --ra 83.82 --dec -5.39 --radius 2   # any field, in degrees
darkroom catalog status --work m31                         # what is stored; whether it covers m31
```

`catalog fetch --work` uses the plate-solved field of `spcc.fit` when that file exists. Otherwise it uses the pointing in the header of `bge.fits` or `stack.fit`, with a margin. `darkroom doctor --work DIR` also says whether the copy covers the field. Plate solving reads Siril's download cache, so a target that was solved before solves again offline.

## Look at every stage

The first time you process a new target, run one stage at a time: `--to stack`, then `--to bge`, and so on. Examine each result before you continue. Most problems are visible right away and are cheaper to fix at the stage that caused them. [How it works](pipeline.md) lists what to check after each stage.

To compare versions of the look before you choose, see [comparing variants](tuning.md#comparing-variants).

## Disk space and cleanup

The `stack` stage writes calibrated and registered frames to `<work>/process`: about 80 MB per sub, so 31 GB for the 404 M31 subs. You need them only to restack. Delete the folder when you are happy with the stack, or set `[stack] clean = true` and darkroom removes it after every successful stack. [Re-running](#re-running) explains what `stack` does while the folder still holds frames.

Keep the linear files (`stack.fit` through `denoised.fits`) and `darkroom.toml`. Reprocessing from them is fast.

## Sharing results

FITS and TIFF headers from the Seestar contain the observing site's latitude and longitude and the telescope's device ID. Logs and `darkroom.toml` hold your local paths. Before you share or publish anything, obey these rules:

- Share JPG or PNG files rebuilt from the pixels, with no EXIF, XMP or ICC metadata.
- Do not put FITS files, TIFF files, logs or `darkroom.toml` in public places or in a repository.

## What has not been tested

darkroom has run end to end only on macOS on Apple Silicon, with this data:

- Seestar S30 Pro: four targets (M31, M42, M81/M82 and M13).
- Original Seestar S30: two mosaics.
- ZWO ASI294MC Pro: two targets, calibrated with raw darks, bias frames and flats.

I tuned each look on one or two images. The cluster look had only 7.5 minutes of data.

Not tried yet:

- the CPU denoise path
- `setup.sh` on a fresh machine
- frame-selection percentages other than 90, except 70 on M13

The only test of automatic dark selection used a library of copies of one real master dark. darkroom does not support mono or LRGB data.

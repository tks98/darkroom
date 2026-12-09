# Configuration

Each work directory has a `darkroom.toml`, written by `darkroom init`. A setting can come from five places. The first one that sets it wins:

1. a command-line flag
2. `darkroom.toml`
3. the look preset (`[target] look`)
4. the camera preset (`[target] camera`)
5. the built-in default

Unknown keys and bad values are errors that name the file and the key. Relative paths are relative to the config file.

`examples/m31.toml` is the configuration behind the first one-night M31 image, and `examples/m13.toml` is the one the `cluster` look came from.

## [target]

| Key | Default | Meaning |
|---|---|---|
| `name` | from the FITS `OBJECT` | target name, for your own reference |
| `subs` | none | folder with the light subs: the FITS files (`.fit`, `.fits` or `.fts`, any case) that match the camera preset's `sub_glob` (`Light_*.fit` for the shipped presets), or every FITS file there when none matches. darkroom ignores other files. It links the chosen subs into `<work>/process/subs` and Siril works there, so nothing is written to this folder |
| `dark` | none | `"auto"` to pick from `dark_library`, `"none"`, the path of a master dark, or a folder of raw darks |
| `dark_library` | none | folder of master darks, used when `dark = "auto"` |
| `bias` | `"none"` | the path of a master bias, or a folder of raw bias frames (flag `--bias`) |
| `flats` | `"none"` | the path of a master flat, or a folder of raw flats (flag `--flats`) |
| `camera` | detected by `init` | camera preset name, or the path of your own `.toml` |
| `look` | `galaxy` | look preset name, or the path of your own `.toml` |

See [tuning](tuning.md#looks) for the look presets and [tuning](tuning.md#cameras) for the camera presets.

### Picking a master dark

With `dark = "auto"`, darkroom picks a master dark from the dark library in three steps:

1. It finds the masters with the same exposure as the subs.
2. It keeps the ones with the same gain.
3. It takes the one whose temperature is closest to the subs' median sensor temperature. Ties go to the newest.

It prints which dark it chose. It warns when the temperature is more than 5 °C off. The library layout is the Seestar's: `<library>/<exposure>s/MasterDark_*.fit`.

The Seestar's sensor is not cooled, so this matters more than it would with a cooled camera. During the M31 session the sensor fell from 21.4 °C to 8.6 °C, and the only master dark was from 21.5 °C. See [master dark temperature](troubleshooting.md#the-master-dark-does-not-match-the-subs) for what that did.

### Bias, flats and folders of raw frames

When `dark`, `bias` or `flats` is a folder, darkroom stacks it into `<work>/masters/master_dark.fit`, `master_bias.fit` or `master_flat.fit` before it calibrates the lights. [Calibration frames](usage.md#calibration-frames) gives the recipe, the rebuild rules and the checks against the lights.

darkroom records these settings only when they are set, so work directories made before the settings existed stay up to date.

## [stack]

| Key | Default | Meaning |
|---|---|---|
| `framing` | `min` | `min`, `cog` or `max` (see [tuning](tuning.md#framing)) |
| `keep_fwhm` | 90 | percent of frames kept, sharpest first (weighted FWHM) |
| `keep_round` | 90 | percent of frames kept, roundest stars first |
| `keep_bkg` | 100 (off) | percent of frames kept, darkest sky first |
| `keep_stars` | 100 (off) | percent of frames kept, most stars first |
| `clean` | false | delete `<work>/process` after a successful stack |
| `mosaic` | false (`init` turns it on for a mosaic) | plate-solve every frame and stack them onto one canvas (see [mosaics](usage.md#mosaics)) |
| `mosaic_crop` | `rotate` | how a mosaic's canvas is cropped: `rotate`, `rect` or `none` (see below) |
| `backend` | `siril` | `siril` (default), `rust` (native Rust/Metal `darkroom-stack`, 0 B temp disk), or `auto` (`rust` when built/installed, else `siril`) |

`framing` decides what to do with the edges when the frames do not line up exactly. See [tuning](tuning.md#framing).

With `mosaic = true`, the framing is always `max`, and darkroom then crops to the largest rectangle with data everywhere. If `framing` has another value, darkroom ignores it with a warning.

`mosaic_crop` (flag `--mosaic-crop`) decides that crop:

- `rotate`, the default, tries every angle. It turns the image when the largest rectangle at the best angle keeps at least 10% more pixels than the largest upright one. Otherwise it crops upright. A turned image no longer has north up, and darkroom resamples it once more (cubic spline).
- `rect` always crops upright and keeps the orientation. This is what darkroom did before `rotate` existed.
- `none` leaves the whole canvas, empty parts and all. The later stages do not expect this, so use it only to crop by hand.

Work directories stacked before this setting existed count as up to date. To re-crop one with `rotate`, restack it (`darkroom stack --reuse-registration` is enough).

### Frame selection

`keep_fwhm` and `keep_round` drop the blurriest frames and the ones with the most elongated stars. Frames that are fully clouded fail registration, so they drop from the stack automatically. `keep_bkg` and `keep_stars` can also drop frames with a bright sky or few stars. Thin cloud gives a frame both.

Compare before you rely on them. In the M13 data, thin cloud crossed several frames. I dropped the 3 stacked frames with the brightest sky and fewest stars (15 down to 12). The gradient did not change, and the stack was 6% noisier. Siril's rejection and normalisation had already handled the cloud.

## [bge]

| Key | Default | Meaning |
|---|---|---|
| `smoothing` | 0.1 | GraXpert background smoothing |
| `cpu` | false | run on the CPU instead of the GPU |

If `bge_background.fits` shows the outline of the target, the model has taken real signal with it. Then raise `smoothing`.

## [color]

| Key | Default | Meaning |
|---|---|---|
| `sensor` | `Sony IMX585` | sensor name as Siril's SPCC lists it |
| `filter` | `UV/IR Block` | filter name as Siril's SPCC lists it |
| `focal` | 160 | focal length in mm, for plate solving |
| `pixel` | 2.9 | pixel size in µm, for plate solving |
| `catalog` | `gaia` | Siril's plate-solve catalogue |
| `whiteref` | `Average Spiral Galaxy` | SPCC white reference |
| `catalog_fallback` | true | fetch Gaia DR3 from ESA when Siril's catalogue server is down |
| `narrowband` | `"none"` | SPCC narrowband mode: wavelength/bandwidth in nm for red, green and blue, for example `"656.28/12,500.7/12,500.7/12"`. It replaces `filter` |
| `spcc_local` | true | keep a local copy of the star spectra that SPCC needs for the field (fetched once), and run SPCC on it. Otherwise Siril downloads them each time |
| `backend` | `siril` | `siril` (default) or `native` (local Gaia XP plate solve + SPCC without Siril) |

The camera preset sets `sensor`, `filter`, `focal` and `pixel`, and `init` writes the values from the FITS header. The Seestar's IRCUT filter maps to `UV/IR Block` and its LP filter to `ZWO Seestar LP`.

### Dual-band filters: `narrowband`

SPCC models the filter with a transmission curve from Siril's database. If a dual-band filter is not in that database (an "HaO3" filter on an ASIAIR, for example), you can describe it by its bands. `narrowband` switches SPCC to its narrowband mode. It gives the wavelength and bandwidth of the band that each colour channel sees. For hydrogen-alpha and oxygen III on a colour camera, red sees Hα at 656.28 nm, and green and blue both see OIII at 500.7 nm:

```toml
[color]
narrowband = "656.28/12,500.7/12,500.7/12"
```

If you know your filter's bandwidths, use them. The result depends little on them. The flag is `--narrowband`, and `"none"` switches it off. When it is set, darkroom ignores `filter`. On the Seestar's LP filter, narrowband mode and the filter curve gave the same colour to within 0.3% (see [history](history.md#colour-through-the-lp-filter)).

Tested on:

- The Rosette mosaic, through the Seestar's LP filter. I compared the filter curve that the camera presets use ("ZWO Seestar LP") with narrowband mode. Narrowband mode used 656.3 nm and 20 nm for red, and 500.7 nm and 30 nm for green and blue. The colour factors were 0.896 / 1 / 0.914 and 0.896 / 1 / 0.911. That is a 0.3% difference in blue, and the images looked identical. Both fits used 1,241 stars, and both gave Siril's "imprecise solution" warning.
- NGC 2264 from a ZWO ASI294MC Pro behind a dual-band Hα/OIII filter, with `narrowband = "656.28/12,500.7/12,500.7/12"`. The bandwidths of this filter are not known. SPCC fitted 1,376 stars with factors 0.808 / 0.788 / 1, and it gave the "imprecise solution" warning too. The stretched image has red hydrogen, dark sky and blue-green around the cluster.

### SPCC's star spectra: `spcc_local`

SPCC needs the Gaia DR3 spectra of the stars in the field. Siril downloads them from its own servers on every run, Zenodo first. Siril 1.4.5 crashes when that server answers with an error (see [troubleshooting](troubleshooting.md#colour-calibration-stops-with-siril-could-not-download-the-star-spectra)).

With `spcc_local = true`, the default, the `color` stage first makes sure that darkroom's local copy covers the field. It fetches what is missing from the same servers, with retries, and it tries the next server when one fails. Then it runs SPCC on that copy, offline. darkroom fetches a field once. Later runs, and other targets in the same part of the sky, use what is there. A Seestar field takes about 15 MB.

The copy is in `<cache>/gaia-xpsampled` (`~/Library/Caches/darkroom` on a Mac, `~/.cache/darkroom` on Linux, `$DARKROOM_CACHE` when that is set). It holds Siril's catalogue files, `siril_cat1_healpix8_xpsamp_<n>.dat`, with only the parts of the sky that darkroom has fetched. `coverage.json` lists them. You can safely delete the folder, because darkroom fetches it again when needed. darkroom points Siril at it for the run only, through a throwaway copy of Siril's settings, so your own Siril settings do not change.

If the fetch fails on every server, Siril downloads the spectra itself, as it does with `spcc_local = false` (flag `--no-spcc-local`). The colour is the same either way: on M31 both gave the same factors and the same `spcc.fit`, pixel for pixel.

## [denoise]

| Key | Default | Meaning |
|---|---|---|
| `strength` | 0.6 | 0 to 1 |
| `sky_strength` | 0 (off) | 0 to 1: a second strength for the sky, blended in after the stretch. `strength` then sets the target. See below |
| `cpu` | false | run on the CPU instead of the Apple GPU (about 15 times slower) |

`sky_strength` blends a stronger denoise into the sky after the stretch. `strength` then sets the target. The flag is `--sky-strength` (on `denoise`, `deconv`, `stretch` and `run`). Setting it reruns `denoise` and everything after it. At 0 nothing changes, and existing work directories stay up to date. See [tuning](tuning.md#a-cleaner-sky-with-the-target-unchanged-sky_strength).

## [deconv]

This stage is an optional deconvolution with GraXpert's object deconvolution model, between `denoise` and `stretch`. It is off by default. It needs GraXpert's model (1.0.1, 279 MB). The first time, `darkroom deconv` has GraXpert download it. You can also download it with `darkroom fetch-models --deconv`. If the file is somewhere else, set `DARKROOM_DECONV_MODEL`.

| Key | Default | Meaning |
|---|---|---|
| `strength` | 0 (off) | 0 to 1. At 0 darkroom skips the stage and `stretch` reads `denoised.fits` |
| `psf` | `auto` | star FWHM in pixels, or `"auto"` to measure it from `denoised.fits` |
| `cpu` | false | run on the CPU instead of the GPU |

The flags are `darkroom deconv --strength 0.5 --psf 3.2 --cpu`. `darkroom run --cpu` also covers this stage. A change of `strength` from 0 to a value, or back to 0, reruns `stretch` and everything after it. Work directories made before this stage existed stay up to date while it is off.

Start at about 0.3 to 0.5, and compare 1:1 crops before and after. Dark rings around bright stars or a crunchy sky mean that the strength is too high.

## [stretch]

| Key | Default | Meaning |
|---|---|---|
| `method` | `asinh` | the first stretch: `asinh` (Siril's `asinh -human`) or `ghs` (Siril's generalised hyperbolic stretch, `ght`) |
| `asinh` | 25 | Siril arcsinh stretch factor (`asinh` method only) |
| `ghs_d` | 4 | `ghs` stretch strength, 0 to 10 |
| `ghs_b` | 12 | `ghs` local intensity, -5 to 15. Higher values concentrate the stretch around `ghs_sp` |
| `ghs_hp` | 0.9 | `ghs` highlight protection, 0 to 1. Above this level the stretch is linear |
| `ghs_sp` | `auto` | `ghs` symmetry point, 0 to `ghs_hp`, or `"auto"` for the sky level of the input |
| `balance` | `"1,1,1"` | R,G,B multipliers on the linear image before the stretch, each 0.5 to 2 |
| `shadows` | -2.5 | autostretch shadow clipping, in sigma |
| `target_bg` | 0.10 | autostretch target background level |
| `sat` | 0.35 | Siril saturation amount |
| `backend` | `siril` | `siril` (default) or `native` (in-process NumPy stretch without Siril) |

A low `asinh` gives a softer, flatter image with a brighter core. Higher values keep the core resolved and the star colours visible, but a value that is too high mottles the sky with colour noise. The galaxy and nebula looks use 25. The cluster look uses 100.

`method = "ghs"` replaces the arcsinh step with `ght -D= -B= -SP= -HP= -human`. The autostretch, saturation and saves after it are the same. I tried GHS on the two-night M31 stack with SPCC colour (D 4, b 12, HP 0.9, SP at the sky level of 0.0023). The core did not saturate to white, and the dust lanes showed all the way to the centre.

With `ghs_sp = "auto"`, darkroom measures the sky level of the linear input before the script runs. The sky level is the median of the mean of R, G and B (after `balance`), over the pixels that are not 0 in every channel. darkroom prints the value and writes it to `logs/stretch.log`.

`balance` multiplies R, G and B before the stretch (a Siril `ccm` line, which darkroom leaves out at 1,1,1). It is a cosmetic shift on top of SPCC, not measured colour. On the same M31 stack, `"0.92,0.90,1.18"` gave a blue-lavender outer disk. Pushed further, it goes wrong. `"0.78,1,1.32"` gave a teal cast. `"0.88,0.86,1.26"` with a higher `[finish] sat` and `yb` gave a hard purple edge where the finish galaxy mask ends.

The `galaxy` look keeps `asinh` and `balance = "1,1,1"`. For a galaxy with a bright core, `method = "ghs"` with `balance = "0.92,0.90,1.18"` is worth trying as a variant. Changing `method`, `balance` or a `ghs_*` setting (while `method = "ghs"`) reruns `stretch` and everything after it. Work directories stretched before these settings existed stay up to date while `method = "asinh"` and `balance = "1,1,1"`.

## [starnet]

| Key | Default | Meaning |
|---|---|---|
| `dir` | see below | folder with the StarNet command line and its weights |

darkroom looks for StarNet in this order:

1. `--starnet-dir`
2. `[starnet] dir`
3. `$DARKROOM_STARNET_DIR`
4. the newest StarNet2 installed by `darkroom get-starnet`

A folder with `starnet2` in it is StarNet2 2.6. A folder with `starnet++` in it is the older v2.0.2.

## [finish]

| Key | Default | Meaning |
|---|---|---|
| `stars` | `reduce` | `reduce`: StarNet removes the stars, darkroom enhances the rest, and the stars go back smaller. `keep`: no star removal, and StarNet does not run |
| `gamma` | 1.6 | above 1 shrinks stars (star layer only) |
| `star_strength` | 0.95 | brightness of the star layer |
| `mid` | 0.45 | midtone. Below 0.5 brightens |
| `sat` | 1.2 | saturation |
| `yb` | 1.8 | yellow and blue contrast inside the target (1 is off) |
| `core` | 0.3 | compress the brightest part of the target, keeping its detail (0 is off) |
| `blue_shift` | 0 | turn purple hues toward blue, 0 (off) to 1 (cosmetic) |
| `core_white` | 0 | take colour out of the brightest part of the image, 0 (off) to 1 (cosmetic) |
| `sharpen` | 0.8 | sharpening of the target |
| `sharpen_radius` | 2.0 | sharpening radius in pixels |
| `black` | 0.02 | black point |
| `erode` | 0 | erosion passes on the star layer |
| `neutral` | true | make the sky colour neutral |
| `crop` | `none` | `none`, pixels `"x,y,w,h"`, or a shape like `"2:3"` |
| `crop_center` | the target | `"x,y"` centre for a shape crop |
| `crop_scale` | 1.0 | fraction of the largest box of that shape |

With `stars = "keep"`, only `mid`, `sat`, `black`, `neutral`, `blue_shift`, `core_white` and the crop settings apply, to the whole image. The others work on the star layer or inside the target and need StarNet.

`gamma` and `erode` shrink the stars in different ways. See [tuning](tuning.md#shrinking-stars).

`yb`, `sharpen`, `core`, `blue_shift` and `core_white` change colour and detail in the finished image. See [tuning](tuning.md#colour-and-sharpening).

`crop`, `crop_center` and `crop_scale` choose the part of the image to keep. See [tuning](tuning.md#cropping).

## Value checks

darkroom checks values when it reads the settings, before any stage runs:

- `[color] focal` and `pixel`: above 0
- `[bge] smoothing`, `[denoise] strength` and `sky_strength`: from 0 to 1
- Stretch settings:
  - `[stretch] asinh`: above 0
  - `shadows`: from -10 to 0
  - `target_bg`: between 0 and 1
  - `sat`: at least -1
  - `method`: `asinh` or `ghs`
  - `ghs_d`: from 0 to 10
  - `ghs_b`: from -5 to 15
  - `ghs_hp`: from 0 to 1
  - `ghs_sp`: `"auto"` or from 0 to `ghs_hp`
  - `balance`: three numbers from 0.5 to 2
- Finish settings:
  - `[finish] gamma` and `sharpen_radius`: above 0
  - `mid`: between 0 and 1
  - `black`: from 0 to below 1
  - `sat`, `yb` and `sharpen`: at least 0
  - `core`, `star_strength`, `blue_shift` and `core_white`: from 0 to 1
  - `erode`: a whole number of at least 0

NaN and infinity are refused. The `[color]` names cannot contain a double quote.

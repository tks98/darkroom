# Configuration

Each work directory has a `darkroom.toml`, written by `darkroom init`. A setting can come from five places. The first one that sets it wins:

1. a command-line flag
2. `darkroom.toml`
3. the look preset (`[target] look`)
4. the camera preset (`[target] camera`)
5. the built-in default

Unknown keys and bad values are errors that name the file and the key. The old keys `backend` (in `[stack]`, `[bge]`, `[color]` and `[stretch]`), `spcc_mode`, `catalog_fallback` and `spcc_local` (in `[color]`), and `batch` and `threads` (in `[denoise]`) belong to the Python version. darkroom ignores them without a message. There is only one backend now, so they have no effect. Relative paths are relative to the config file.

`examples/m31.toml` is the configuration behind the first one-night M31 image, and `examples/m13.toml` is the one the `cluster` look came from.

## [target]

| Key | Default | Meaning |
|---|---|---|
| `name` | from the FITS `OBJECT` | target name, for your own reference |
| `subs` | none | folder with the light subs: the FITS files (`.fit`, `.fits` or `.fts`, any case) that match the camera preset's `sub_glob` (`Light_*.fit` for the shipped presets), or every FITS file there when none matches. If the folder holds no FITS files, darkroom reads the ones in each subfolder instead, for example one per night. It skips hidden folders and folders named `darks`, `dark`, `flats`, `flat`, `bias`, `masters` or `darklibrary`. darkroom ignores other files. darkroom never writes into this folder |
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

When the library holds matching darks at more than one temperature, `stack` uses all of them. It calibrates each sub with the dark nearest to that sub's `CCD-TEMP`, which helps when the nights of a set were at different temperatures. A sub without `CCD-TEMP` gets the dark from step 3. darkroom keeps the newest dark at each temperature.

It prints which dark it chose. It warns when the temperature is more than 5 °C off. The library layout is the Seestar's: `<library>/<exposure>s/MasterDark_*.fit`.

The Seestar's sensor is not cooled, so this matters more than it would with a cooled camera. During the M31 session the sensor fell from 21.4 °C to 8.6 °C, and the only master dark was from 21.5 °C. See [master dark temperature](troubleshooting.md#the-master-dark-does-not-match-the-subs) for what that did.

### Bias, flats and folders of raw frames

When `dark`, `bias` or `flats` is a folder, darkroom stacks it into `<work>/masters/master_dark.fit`, `master_bias.fit` or `master_flat.fit` before it calibrates the lights. [Calibration frames](usage.md#calibration-frames) gives the recipe, the rebuild rules and the checks against the lights.

The stack record identifies the selected calibration inputs by path and content. Changing a file's permissions or remounting the same drive at the same path leaves the calibration fingerprint unchanged.

## [stack]

| Key | Default | Meaning |
|---|---|---|
| `framing` | `min` | `min`, `coverage`, `cog` or `max` (see [tuning](tuning.md#framing)) |
| `crop_coverage` | 0 (off) | Minimum percentage of peak per-pixel RGB coverage, integer 1–100. Uses the full canvas and an upright crop, overriding `framing` and `mosaic_crop`. See [coverage crop](tuning.md#crop-by-measured-coverage) (flag `--crop-coverage`). |
| `keep_fwhm` | 90 | percent of frames kept, sharpest first (weighted FWHM) |
| `keep_round` | 90 | percent of frames kept, roundest stars first |
| `keep_bkg` | 100 (off) | percent of frames kept, darkest sky first |
| `keep_stars` | 100 (off) | percent of frames kept, most stars first. Counts up to 2,000 stars per frame, as `inspect` does. Frames tied at the cutoff all pass. |
| `clean` | false | accepted, but it does nothing: `stack` keeps no scratch folder (it deletes its own temporary file by itself) |
| `cpu` | false | stack on the CPU instead of the GPU (flag `--cpu`) |
| `mosaic` | false (`init` turns it on for a mosaic) | plate-solve every frame and stack them onto one canvas (see [mosaics](usage.md#mosaics)) |
| `mosaic_crop` | `auto` | Crop a mosaic with `auto`, `rotate`, `rect` or `none` (see below). |
| `drizzle` | 1 (off) | `1` debayers each sub and stacks it with a bicubic warp. `2` is Bayer drizzle: it puts the raw sensor pixels onto a grid with twice the resolution, with no debayering (flag `--drizzle`). See below |
| `pixfrac` | 0.8 | size of each dropped pixel for Bayer drizzle, from 0.1 to 1. A smaller value is sharper, but it needs more subs with more offset between them (flag `--pixfrac`) |

`framing` decides what to do with the edges when the frames do not line up exactly. See [tuning](tuning.md#framing).

`darkroom stack --work DIR --maps` saves [coverage and rejection maps](tuning.md#coverage-and-rejection-maps) alongside the stack. This command flag leaves saved settings and the stack cache key unchanged.

For a single field at 1×, `darkroom stack --report-only` previews the selection and geometric framing. A measured `crop_coverage` rectangle needs a complete integration. `--report` includes the same report while stacking. Both take `--work DIR` and optionally `--report-frames` for per-sub details. These [command flags](tuning.md#preview-the-crop-and-frame-selection) leave saved settings and the stack cache key unchanged.

`drizzle = 2` makes an image with twice the width and height, so every later stage works on four times the pixels. Settings in pixels keep their numbers, so they cover half the sky that they did. Double `[finish] crop` when it is in pixels (`"x,y,w,h"`), `crop_center` and `sharpen_radius`. A crop given as a shape (`"2:3"`) needs no change. `color` reads the drizzle factor from the stack and halves the pixel size for the plate solve by itself.

Drizzle helps most when the stars are small, about 2 pixels across or less. Seestar stars are about 4 pixels across, so the gain is small. I tried it on M81 and M42 on 10 December 2026. At the same image size, drizzle made the stars a little smaller and the sky a little smoother. It showed no new detail, M81's arms came out softer, and the run took three times as long (2 min 4 s against 37 s on M81). Most of that extra time is in `denoise` and StarNet.

With `crop_coverage = 0`, use `framing = "coverage"` for a single field at 1× to keep the [wider candidate](tuning.md#preview-the-crop-and-frame-selection) while using every selected exposure where it overlaps. At most three frames and at most 5% of the selected set can have partial coverage. If no wider candidate qualifies, darkroom uses the verified full-coverage crop. If neither crop exists, the stack stops with an error. Combining `coverage` with a mosaic or 2× drizzle gives an error.

With `mosaic = true`, darkroom uses `max` for any other framing setting. Both regular stacking and 2× drizzle taper the contribution of each panel over the outer 64 source pixels to soften seams.

When `crop_coverage` is off, `mosaic_crop` (flag `--mosaic-crop`) decides that crop:

- `auto`, the default, starts with the same wide rectangle as `rotate`. It trims shallow edges before background extraction, aiming for at least one third of the median depth in that rectangle, rounded up. If that would keep less than 70% of the wide area, it uses the highest lower minimum that retains at least 70%. If no minimum above one works, it keeps the wide crop. The log reports the decision.
- `rotate` keeps the wide rectangle, including shallow edges. It turns the image when the best angle keeps at least 10% more pixels than cropping upright. Both `auto` and `rotate` resample a turned image once, and the plate solution turns with it.
- `rect` always crops upright and keeps the orientation. This is what darkroom did before `rotate` existed.
- `none` leaves the whole canvas, empty parts and all. The later stages do not expect this, so use it only to crop by hand.

Depth is the smallest pre-clipping sample count across red, green and blue. A missing colour counts as zero. For a turn, the minimum includes all 16 input pixels touched by the cubic interpolation kernel. This measures exposure coverage. Unequal weights, gradients and rejection can still produce uneven noise.

Run `darkroom stack` again to change the crop. For a second version without replacing the default stack, use `darkroom stack --work WORK --mosaic-crop rotate --out wide`.

### Frame selection

`keep_fwhm` and `keep_round` drop the blurriest frames and the ones with the most elongated stars. Frames that are fully clouded fail registration, so they drop from the stack automatically. `keep_bkg` and `keep_stars` can also drop frames with a bright sky or few stars. Thin cloud gives a frame both.

Compare before you rely on them. In the M13 data, thin cloud crossed several frames. With the earlier Python version, I dropped the 3 stacked frames with the brightest sky and fewest stars (15 down to 12). The gradient did not change, and the stack was 6% noisier. The rejection and normalisation had already handled the cloud.

## [bge]

| Key | Default | Meaning |
|---|---|---|
| `smoothing` | 0.1 | background smoothing of GraXpert's model |
| `residual_chroma` | false | check for a broad single-channel cast after the model and subtract a bounded estimate before colour calibration |
| `cpu` | false | run on the CPU instead of the GPU |

If `bge_background.fits` shows the outline of the target, the model has taken real signal with it. Then raise `smoothing`.

Use `darkroom bge --residual-chroma` for broadband galaxy fields. The check looks for coherent variation in one channel exceeding three times the spread in each of the others. The saved background includes any correction. Disable it for emission fields or if real diffuse colour appears in the background model.

## [color]

When the first plate solution is weak, darkroom retries with green-channel stars and a smaller Gaia search area. Calibration requires at least 15 matches with a measured RMS error of at most 1.5 pixels. If it stops on a sparse field, check the pointing, focal length and pixel size before retrying.

| Key | Default | Meaning |
|---|---|---|
| `sensor` | `Sony IMX585` | sensor name as Siril's SPCC database lists it |
| `filter` | `UV/IR Block` | filter name as Siril's SPCC database lists it |
| `focal` | 160 | focal length in mm, for plate solving |
| `pixel` | 2.9 | pixel size in µm, for plate solving |
| `catalog` | `gaia` | accepted, but it does nothing: `color` always solves against the local Gaia XP catalogue |
| `whiteref` | `Average Spiral Galaxy` | SPCC white reference |
| `narrowband` | `"none"` | SPCC narrowband mode: wavelength/bandwidth in nm for red, green and blue, for example `"656.28/12,500.7/12,500.7/12"`. It replaces `filter` |

The camera preset sets `sensor`, `filter`, `focal` and `pixel`, and `init` writes the values from the FITS header. The Seestar's IRCUT filter maps to `UV/IR Block` and its LP filter to `ZWO Seestar LP`. The flags are `--sensor`, `--filter`, `--focal`, `--pixel`, `--whiteref` and `--narrowband`.

### Dual-band filters: `narrowband`

SPCC models the filter with a transmission curve from Siril's SPCC database. If a dual-band filter is not in that database (an "HaO3" filter on an ASIAIR, for example), you can describe it by its bands. `narrowband` switches SPCC to its narrowband mode. It gives the wavelength and bandwidth of the band that each colour channel sees. For hydrogen-alpha and oxygen III on a colour camera, red sees Hα at 656.28 nm, and green and blue both see OIII at 500.7 nm:

```toml
[color]
narrowband = "656.28/12,500.7/12,500.7/12"
```

If you know your filter's bandwidths, use them. The result depends little on them. The flag is `--narrowband`, and `"none"` switches it off. When it is set, darkroom ignores `filter`. Each wavelength must be from 300 to 1100 nm and each bandwidth above 0 and at most 200 nm.

Tested with the earlier Python version, which used Siril for SPCC:

- The Rosette mosaic, through the Seestar's LP filter. I compared the filter curve that the camera presets use ("ZWO Seestar LP") with narrowband mode. The colour factors were 0.896 / 1 / 0.914 and 0.896 / 1 / 0.911. That is a 0.3% difference in blue, and the images looked identical (see [history](history.md#colour-through-the-lp-filter)).
- NGC 2264 from a ZWO ASI294MC Pro behind a dual-band Hα/OIII filter, with `narrowband = "656.28/12,500.7/12,500.7/12"`. The bandwidths of this filter are not known. The stretched image has red hydrogen, dark sky and blue-green around the cluster.

I have not repeated these checks with the native SPCC of the Rust version.

### The star catalogue

`color` solves against darkroom's local copy of the Gaia DR3 XP spectra and runs SPCC on the same stars. It fetches the part of the sky it needs the first time, with retries, over HTTPS from Zenodo or Hugging Face. New cache records include a SHA-256 checksum of the local chunk to detect later damage. Older caches keep their size and index checks until rewritten. A Seestar field takes about 15 MB. Later runs, and other targets in the same part of the sky, use what is there.

The copy is in `<cache>/gaia-xpsampled` (`~/Library/Caches/darkroom` on a Mac, `~/.cache/darkroom` on Linux, `$DARKROOM_CACHE` when that is set). `darkroom catalog status` shows how much of the sky it holds. You can safely delete it (`darkroom catalog clear`), because darkroom fetches it again when needed.

## [denoise]

| Key | Default | Meaning |
|---|---|---|
| `model` | `"graxpert"` | `--denoise-model` on `run` or `denoise`. The experimental `"darkroom-v3"` option requires private research weights. |
| `strength` | 0.6 | 0 to 1 |
| `sky_strength` | 0 (off) | 0 to 1: a second strength for the sky, blended in after the stretch. `strength` then sets the target. See below |
| `stride` | 192 | step between the model's 256-pixel tiles, from 64 to 224 (flag `--stride` on `denoise`, `--denoise-stride` on `run`). `128` keeps the centre of each tile, as GraXpert does. Any other value blends the overlapping tiles with a cosine weight. See below |
| `cpu` | false | run on the CPU instead of the GPU (CoreML / DirectML / CUDA) |

The experimental model accepts images at least 256 pixels wide and high. It uses a fixed 224-pixel step and ignores `stride`. Set `DARKROOM_ML_MODEL` to the verified ONNX file or install `darkroom-v3.onnx` in the model directory. Darkroom checks its SHA-256 before prediction. These weights are neither bundled nor downloaded. Switching models invalidates the denoise prediction.

For GraXpert a larger `stride` makes fewer tiles. On M42, `stride = 192` took 7.2 s against 15.6 s for 128, with no seams at the tile edges. The two results differed by about 1/30 of the step between neighbouring pixels. On M31, M42 and M81 the finished images differed by about 1 level out of 255. So 192 has been the default since 10 December 2026. A work directory denoised before then runs `denoise` again once. To get the earlier result exactly, set `stride = 128`.

`sky_strength` blends a stronger denoise into the sky after the stretch. `strength` then sets the target. The flag is `--sky-strength` (on `denoise`, `deconv`, `stretch` and `run`). Setting it reruns `denoise` and everything after it. At 0 nothing changes, and existing work directories stay up to date. See [tuning](tuning.md#a-cleaner-sky-with-the-target-unchanged-sky_strength).

Darkroom keeps one reusable denoise prediction beside the outputs in `.denoise-prediction.bin`. Changing only a denoise strength reuses the prediction and rewrites the output FITS files. Darkroom checks the input and settings and verifies a SHA-256 checksum over the cache header and pixels. It recomputes the prediction if the file is damaged or uses an older format. The cache takes about 12 bytes per image pixel and can be deleted at any time. `darkroom run --force` recomputes the prediction when it runs `denoise`.

## [deconv]

This stage is an optional deconvolution with GraXpert's object deconvolution model, between `denoise` and `stretch`. It is off by default. It needs GraXpert's model (1.0.1, 279 MB). The first time, `darkroom deconv` downloads it. You can also download it ahead with `darkroom fetch-models --deconv`. If the file is somewhere else, set `DARKROOM_DECONV_MODEL`.

With CoreML, darkroom derives a faster graph locally from the verified upstream model. The derived file uses about 279 MB in the model cache. Darkroom verifies its SHA-256 before using it and rebuilds it if it is missing or damaged. If it cannot prepare or run the faster graph, it uses the upstream model. CPU, DirectML and CUDA use the upstream graph. Existing deconvolution results on macOS rerun once after the upgrade.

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
| `method` | `asinh` | the first stretch: `asinh` or `ghs` (generalised hyperbolic stretch) |
| `asinh` | 25 | `asinh` stretch factor (`asinh` method only) |
| `ghs_d` | 4 | `ghs` stretch strength, 0 to 10 |
| `ghs_b` | 12 | `ghs` local intensity, -5 to 15. Higher values concentrate the stretch around `ghs_sp` |
| `highlights` | 0 (off) | reserve headroom in bright regions using the linear input, from 0 to 1. Works with both stretch methods. Try 0.55 for a bright nebula core |
| `ghs_hp` | 0.9 | `ghs` highlight protection, 0 to 1. Above this level the stretch is linear |
| `ghs_sp` | `auto` | `ghs` symmetry point, 0 to `ghs_hp`, or `"auto"` for the sky level of the input |
| `balance` | `"1,1,1"` | R,G,B multipliers on the linear image before the stretch, each 0.5 to 2 |
| `shadows` | -2.5 | autostretch shadow clipping, in sigma |
| `target_bg` | 0.10 | autostretch target background level |
| `sat` | 0.35 | HSL saturation amount |

A low `asinh` factor gives a softer, flatter image with a brighter core. Higher values keep the core resolved and the star colours visible, but a value that is too high mottles the sky with colour noise. The galaxy and nebula looks use 25. The cluster look uses 100.

`method = "ghs"` replaces the `asinh` step with a generalised hyperbolic stretch (parameters D, b, SP and HP). The autostretch and saturation after it are the same. With the earlier Python version, I tried GHS on the two-night M31 stack with SPCC colour (D 4, b 12, HP 0.9, SP at the sky level of 0.0023). The core did not saturate to white, and the dust lanes showed all the way to the centre.

Use `darkroom stretch --work WORK --highlights 0.55` to preview highlight protection. It rolls off the brightest channel after saturation and scales all three channels together. The linear peak helps distinguish bright pixels that would otherwise map to the same white. Increasing the strength starts the roll-off earlier and can darken bright stars. It cannot recover detail missing from the input. With two denoise strengths, both stretches use the same rule before the mask is measured. To carry the change through star separation and finishing, set `highlights` in `[stretch]` and use `darkroom run --work WORK`.

With `ghs_sp = "auto"`, darkroom measures the sky level of the linear input before it stretches. The sky level is the median of the mean of R, G and B (after `balance`), over the pixels that are not 0 in every channel. darkroom prints the value and writes it to `logs/stretch.log`.

`balance` multiplies R, G and B before the stretch (nothing happens at 1,1,1). It is a cosmetic shift on top of SPCC, not measured colour. On the same M31 stack (earlier Python version), `"0.92,0.90,1.18"` gave a blue-lavender outer disk. Pushed further, it goes wrong. `"0.78,1,1.32"` gave a teal cast. `"0.88,0.86,1.26"` with a higher `[finish] sat` and `yb` gave a hard purple edge where the finish galaxy mask ends.

The `galaxy` look keeps `asinh` and `balance = "1,1,1"`. For a galaxy with a bright core, try `method = "ghs"` as a variant. A `balance` other than `1,1,1` multiplies every pixel before the stretch. `[finish] neutral` removes only the colour of the sky, so the balance also changes the colour of the stars. On M31, a blue balance of 1.18 made 20% of the bright stars blue-dominant. For stronger colour, first try a higher `[finish] sat` on the calibrated colour. Changing `method`, `balance` or a `ghs_*` setting (while `method = "ghs"`) reruns `stretch` and everything after it. Work directories stretched before these settings existed stay up to date while `method = "asinh"` and `balance = "1,1,1"`.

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
| `hdr` | 0 (off) | compress the large-scale brightness of bright regions on the starless layer, and show the structure inside them. An edge-preserving filter prevents a halo. See [tuning](tuning.md#a-bright-core-with-no-structure-hdr) |
| `green` | 0 (off) | remove a green cast from the finished image (SCNR, average neutral). It reduces green where green is above the mean of red and blue. 0 (off) to 1 |
| `blue_shift` | 0 | turn purple hues toward blue, 0 (off) to 1 (cosmetic) |
| `core_white` | 0 | take colour out of the brightest part of the image, 0 (off) to 1 (cosmetic) |
| `palette` | `rgb` | colours for dual-band data, such as subs taken through the Seestar's LP filter. `rgb` keeps the colours. `hoo` puts Hα (red) in red and OIII (the mean of green and blue) in green and blue. `foraxx` mixes the two in green, so areas with both turn gold. It changes the starless layer, so the stars keep their colour. With `stars = "keep"` there is no starless layer, and the palette changes the stars too. Through the IR-cut filter, green and blue are not OIII, so do not use `hoo` or `foraxx` there |
| `sharpen` | 0.8 | sharpening of the target |
| `sharpen_radius` | 2.0 | sharpening radius in pixels |
| `black` | 0.02 | black point |
| `chroma` | 0 (off) | smooth colour differences while keeping display brightness fixed, from 0 to 1. Try 0.6, then inspect fine colour detail at full size |
| `black_knee` | 0 (hard clip) | width of a soft knee at the black point. The knee moves values just below `black` toward 0 and does not cut them. Faint glow around the target then fades into the sky without a step. M81: 0.08 with `black = 0.10` |
| `erode` | 0 | erosion passes on the star layer |
| `neutral` | true | make the sky colour neutral |
| `crop` | `none` | `none`, pixels `"x,y,w,h"`, or a shape like `"2:3"` |
| `crop_center` | the target | `"x,y"` centre for a shape crop |
| `crop_scale` | 1.0 | fraction of the largest box of that shape |

Preview colour noise reduction with `darkroom finish --work WORK --chroma 0.6 --out colour_trial`. It runs after grading and cropping. Compare the trial with the same patch of the original at 100%. Raise the value for coloured speckles in faint regions, or lower it if fine colour boundaries soften. Brightness grain remains. To keep the change, set `chroma` in `[finish]`.

With `stars = "keep"`, only `mid`, `sat`, `chroma`, `black`, `black_knee`, `hdr`, `neutral`, `blue_shift`, `core_white`, `green` and the crop settings apply, to the whole image. The others work on the star layer or inside the target and need StarNet.

`gamma` and `erode` shrink the stars in different ways. See [tuning](tuning.md#shrinking-stars).

`yb`, `sharpen`, `core`, `hdr`, `blue_shift`, `core_white` and `green` change colour and detail in the finished image. See [tuning](tuning.md#colour-and-sharpening) and [a bright core with no structure](tuning.md#a-bright-core-with-no-structure-hdr).

`crop`, `crop_center` and `crop_scale` choose the part of the image to keep. See [tuning](tuning.md#cropping).

## Value checks

darkroom checks values when it reads the settings, before any stage runs:

- `[color] focal` and `pixel`: above 0
- `[bge] smoothing`, `[denoise] strength` and `sky_strength`: from 0 to 1
- `[stack] drizzle`: 1 or 2. `pixfrac`: from 0.1 to 1
- `[denoise] stride`: a whole number from 64 to 224
- Stretch settings:
  - `[stretch] asinh`: above 0
  - `shadows`: from -10 to 0
  - `target_bg`: between 0 and 1
  - `sat`: at least -1
  - `method`: `asinh` or `ghs`
  - `ghs_d`: from 0 to 10
  - `ghs_b`: from -5 to 15
  - `highlights` and `ghs_hp`: from 0 to 1
  - `ghs_sp`: `"auto"` or from 0 to `ghs_hp`
  - `balance`: three numbers from 0.5 to 2
- Finish settings:
  - `[finish] gamma` and `sharpen_radius`: above 0
  - `mid`: between 0 and 1
  - `black`: from 0 to below 1
  - `black_knee`: from 0 to 0.5
  - `chroma`, `hdr` and `green`: from 0 to 1
  - `sat`, `yb` and `sharpen`: at least 0
  - `core`, `star_strength`, `blue_shift` and `core_white`: from 0 to 1
  - `palette`: `rgb`, `hoo`, or `foraxx`
  - `erode`: a whole number of at least 0

NaN and infinity are refused. The `[color]` names cannot contain a double quote.

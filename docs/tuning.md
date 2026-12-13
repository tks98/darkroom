# Tuning the look

This page explains the settings that change how the finished image looks, and what they did on real targets. [Configuration](configuration.md) lists every key with its default.

## Comparing variants

When you tune how the image looks, render two or three versions and put them side by side before you choose. Judging one change at a time is how you get a green core. `finish` takes about a second, so variants are cheap:

```sh
darkroom finish --work m31 --gamma 1.0 --out try_g10
darkroom finish --work m31 --gamma 2.4 --out try_g24
```

Compare the full frame and 1:1 crops of the regions that matter.

[How far is too far](#how-far-is-too-far) shows what the main `finish` settings do and what they look like when pushed too far. [Configuration](configuration.md#finish) lists their defaults.

The stretch is slower to vary. `stretch` overwrites `stretched.*`, and then `starnet` and `finish` have to run again. Save your current finish with `--out`, then try the other stretch:

```sh
darkroom finish  --work m31 --out asinh_final
darkroom stretch --work m31 --method ghs --balance 0.92,0.90,1.18
darkroom starnet --work m31
darkroom finish  --work m31 --out ghs_final
```

`--method ghs` uses a generalised hyperbolic stretch instead of the `asinh` one. `--ghs-d`, `--ghs-b`, `--ghs-hp` and `--ghs-sp` set its parameters. `--ghs-sp auto` (the default) centres it on the sky level of the linear image. `--balance R,G,B` multiplies the colour channels before the stretch.

When you decide, put the settings in `[stretch]` in `darkroom.toml`. If you do not, the next `run` uses the settings in the file again. [Configuration](configuration.md#stretch) has the settings and what they did on M31.

## Highlight protection and colour noise reduction

Both controls range from 0 to 1 and start at 0. Check the same area at 100% after each change.

**If a bright centre looks flat**, check `stretched.tif` first. If the centre already looks white there, add `highlights = 0.55` to the existing `[stretch]` section of `darkroom.toml` and run `darkroom run --work WORK`. This also updates star separation when enabled. Lower the value if the bright gas or stars look too dim. If the stretch still shows structure and only the finished image clips, try `[finish] hdr` first. Detail lost in every exposure needs shorter exposures.

**If you see coloured speckles**, try a separate export:

```sh
darkroom finish --work WORK --chroma 0.6 --out colour_trial
```

Compare `colour_trial.tif` with `final.tif` around faint dust and small stars. Brightness grain remains. Try 0.95 if the speckles persist, or back off if fine colour boundaries soften. Save the chosen value as `chroma` under `[finish]`. The [gallery](gallery.md) shows both controls on M42 and colour smoothing alone on M31, M81 and M110.

## How far is too far

The tables below give each setting, its effect, and what too far looked like. Most of the examples come from M31.

### `finish` settings

| Setting | Effect | Too far |
|---|---|---|
| `gamma` (star layer) | >1 shrinks stars by dimming halos more than cores | around 2.0 the field looks thinned out |
| `erode` | morphological star shrink | any value deletes the faint 1 to 2 px stars. Leave at 0 |
| `mid` | <0.5 brightens the starless layer | core blows out, background lifts |
| `sat` | overall saturation of the starless layer | noise turns into colour blotches |
| `yb` | stretches yellow/blue differences inside the target only | core goes green-yellow, arms purple (seen at 2.6 on M31) |
| `core` | lowers a near-white core, keeps its detail | flat, greyish core (0.4 on M31) |
| `hdr` | compresses bright regions and brings out the structure inside them (M42: 0.5, M31: 0.3) | red specks and grain in the brightest gas (0.7 on M42) |
| `green` | removes a green cast, such as the green glow at M42's centre (M42: 0.8) | at 1, real green-teal (oxygen) gas turns grey |
| `sharpen` | masked unsharp mask on the target | halos along dust lanes, grain |
| `sharpen_radius` | 2 sharpens fine detail. Around 25 acts as local contrast and clears a hazy look (M31 with GHS: `sharpen` 0.8, radius 25) | `sharpen` 1.2 at radius 25 looked crunchy and grainy at 1:1 |
| `black` | black point on the starless layer. Raise it if the sky looks grey (0.06 took M31's sky from about 31/255 to 19/255) | 0.08 started eating the faint outer disk. With a hard clip, a high `black` leaves a hazy zone around a galaxy: add `black_knee` |
| `black_knee` | a soft knee at the black point, so the sky darkens without a step around the target (M81: `black = 0.10`, `black_knee = 0.08`, sky about 11/255) | a wide knee lifts the darkest sky again |
| `crop` | `"W:H"` (largest box of that shape centred on the brightest part of the target), or `"x,y,w,h"` | target touching the edge. Use `crop_center` if the centre is wrong |

### `stretch` settings

These `[stretch]` settings are worth varying for a galaxy. `stretch` overwrites `stretched.*`, so each variant needs `stretch`, `starnet` and `finish` again (see [comparing variants](#comparing-variants)).

| Setting | Effect | Too far |
|---|---|---|
| `method = "ghs"` | generalised hyperbolic stretch around the sky level instead of arcsinh. Keeps a bright core from blowing out (`ghs_d` 4, `ghs_b` 12, `ghs_hp` 0.9, `ghs_sp` auto on M31) | not seen on M31. Compare against the asinh result before keeping it |
| `balance = "R,G,B"` | multiplies the linear channels before the stretch. `"0.92,0.90,1.18"` gave M31 a blue-lavender outer disk | `"0.78,1,1.32"` gave a teal cast. `"0.88,0.86,1.26"` with higher `[finish] sat` and `yb` gave a hard purple edge at the galaxy mask |

The `galaxy` look stays on `asinh` with `balance = "1,1,1"`. GHS is the variant to try on a galaxy. A `balance` also changes the colour of the stars (see [colour and sharpening](#colour-and-sharpening)). [Configuration](configuration.md#stretch) has more on these settings.

### A bright core with no structure: `hdr`

`core` lowers a bright region through a blur of 12 pixels. A large bright area, such as the middle of M42, then shows as one flat shade. `hdr` works differently:

1. It splits the starless layer's log brightness into a base and the detail on top of the base. A guided filter (He, Sun and Tang) with a radius of 30 pixels makes the base. The filter follows edges, so it leaves no halo where a bright region ends.
2. Above 35% brightness, it compresses the base by `hdr` and strengthens the detail by up to 1 + 1.2 × `hdr`.
3. Below 35% nothing changes. The colour ratios stay the same. `hdr` works on the starless layer only, so it does not dim the stars.

On M42 the linear stack is not clipped in the nebula's centre. The centre is about 22 times the sky, and no pixel is near saturation. The stretch made it flat. `hdr = 0.5` brought out the folds of the bright gas around the Trapezium. At 0.7 red specks and grain show in the brightest gas. On M31, 0.3 gives the core a gradient instead of a white centre. The Trapezium stars themselves are still saturated in every 30 s sub, so they need short exposures.

### A purple disk and a yellow core

A balance change does not fix a galaxy with a purple disk and a yellow core. The image goes green first. Try `[finish] blue_shift` and `core_white` instead:

| Setting | Effect | Too far |
|---|---|---|
| `blue_shift` | turns purple hues (Oklab 290 to 360) toward blue, leaves yellow and brown alone. 1 turned M31's purple disk blue | not seen at 1 on M31. Check the sky stays neutral and star halos have no blue fringe |
| `core_white` | takes colour out where the image is bright (Oklab lightness above 0.5, fully above 0.8). 0.75 made M31's yellow core cream-white | not tried above 0.75. Expect a grey core with no warm centre |

`yb`, `balance`, `blue_shift` and `core_white` are cosmetic. They make regions easier to tell apart or shift the overall tint. The result is then no longer measured colour. See [colour and sharpening](#colour-and-sharpening).

## Framing

The Seestar re-centres the target during a session, so the frames do not line up exactly. Over the three M31 nights they wandered by several hundred pixels. Framing decides what to do with the edges:

![The same M31 stack framed three ways, at the same scale. "min: 1714x3376" is the narrowest. "cog: 2160x3840" is the full sensor frame. "max: 2605x4294" is the widest, with ragged, stepped black edges where no frame reached.](images/m31_framing.jpg)

- `min` keeps only the area every frame covers. It is the default.
- `coverage` looks for a larger crop that at least 95% of the selected frames cover completely. The other frames still contribute wherever they overlap. This works for single fields at 1×. Look at the outer edges for changes in noise.
- `cog` keeps a frame the size of the reference frame, centred on where the frames were on average. On M31 it was 2160×3840 instead of 1714×3376. Its edge strips are noisier, because fewer frames cover them.
- `max` keeps the bounding box of all frames (2605×4294). Its edges are ragged and much noisier, and 4.4% of it is never covered at all. Its brightness scale differs from the other two, and it always needs cropping.

### Preview the crop and frame selection

For a single field at 1×, try these commands after `init`. The first uses your current settings. The second tests a tighter roundness cut and lists every sub.

```sh
darkroom stack --work m42 --report-only
darkroom stack --work m42 --report-only --report-frames --keep-round 80
```

`--report-only` reads and calibrates the subs, registers them and applies the same cuts as `stack`. It stops before stacking. It leaves the work folder, logs, saved masters and skip records untouched. If a master needs rebuilding, the preview builds a temporary copy and removes it afterwards. Each preview reads the subs again.

On M42 the default cuts kept 703 of 816 subs. Here are the three rectangles from that preview.

| Rectangle | Size | Change from the current crop | Frames covering the whole rectangle |
|---|---|---|---|
| Current `min` | 1499 × 3481 | — | 703 |
| Full coverage | 1506 × 3490 | +0.73% | 703 |
| Wider candidate | 1671 × 3487 | +11.67% | 700 |

- **Current** uses your `framing` setting. The pixel offsets locate the upper left corner in the reference frame.
- **Full coverage** looks for the largest upright rectangle inside the reference frame covered by every selected sub. It checks the overlap row by row. This can recover a little more sky than the usual `min` calculation from the corners. The report identifies the subs that prevent each edge from growing by one pixel.
- **Wider candidate** checks groups of up to three limiting subs, at most 5% of the selection. It ranks groups by the corner calculation and checks the best candidate row by row. This is a bounded search and can miss other crops. On M42 the three listed subs totalled 90 seconds. With fewer than 20 selected subs it skips this search.

These are geometric estimates before pixel rejection. Coverage is the fraction of selected frames that cover the entire rectangle. The report holds registration fixed. A new selection can change the reference and the result. The report itself leaves the selection and framing alone.

Use `--report` in place of `--report-only` to stack as usual and include the report in `logs/stack.log`. Add `--report-frames` to either command for zero-based frame numbers, registration and quality star counts, weighted FWHM, roundness, sky level, registration error in pixels, weight and all failed cuts. A sub can fail several cuts. A missing exposure time makes its integration total unknown. The report includes local filenames, so check it before sharing.

### Stack with another framing

To try the wider candidate and leave `stack.fit` intact, run

```sh
darkroom stack --work m42 --framing coverage --out stack_coverage
```

This writes `stack_coverage.fit`. On M42 the result was 1671 × 3487, up 11.67% in area. All 703 selected frames went into the stack. Three covered only part of the rectangle. Their samples still count wherever they land and pass pixel rejection. The wider field can change the overall brightness scale because darkroom normalises the completed stack using its darkest and brightest values.

If no wider candidate qualifies, `coverage` uses the full-coverage rectangle. The rectangle always stays inside the reference frame. If you want to keep it, set `framing = "coverage"` under `[stack]` in `darkroom.toml` and run `darkroom run` again.

To compare framings, stack again with another `--out` name. Each run starts from the subs:

```sh
darkroom stack --work m31 --framing cog --out stack_cog
```

That writes `stack_cog.fit` and leaves `stack.fit` alone. To adopt one, set `[stack] framing` and run `stack` again.

Mosaics use `max`. The `framing = "coverage"` option is for single fields at 1×. See [configuration](configuration.md#stack) for how darkroom crops a mosaic.

### Crop by measured coverage

To recover more sky while limiting thin edges, try a separate output first.

```sh
darkroom stack --work m42 --crop-coverage 95 --out trial
```

Open `trial.fit` and check the corners. To use it in the pipeline, set `crop_coverage = 95` under `[stack]` and run again. Set it to 0 to return to your usual framing. When enabled, this option takes precedence over both `framing` and `mosaic_crop`.

Darkroom stacks the full bounding box and finds the largest upright rectangle that meets the threshold at **every pixel**. For each pixel it counts frames that reached each colour before clipping and uses the lowest of the three counts. Each colour must also have at least one accepted sample. A valid black pixel counts as covered. A clipped satellite trail can reduce the accepted count without cutting a hole in the footprint.

The percentage is relative to the highest such count on the canvas, rounded up to a whole frame. On M42 the peak was 703, so 95% required at least 668 frames at each pixel. Different frames can cover opposite edges. The faster `--framing coverage` option instead looks for a rectangle that nearly all selected frames cover in full before stacking.

| Target | Default | Geometric framing (`coverage`) | Measured crop at 95% | Gain over default |
|---|---|---|---|---:|
| M31 | 1714 × 3376 | 1732 × 3388 | 1837 × 3436 | 9.08% |
| M42 | 1499 × 3481 | 1671 × 3487 | 1746 × 3489 | 16.75% |

This crop preserves the pixel values of the normalised full canvas. It does no rotation or interpolation. The full canvas costs more to stack and its brightness scale can differ from a smaller framing. [Performance measurements](performance.md#measured-coverage-crop) include the variation in the added sky.

For an experimental automatic choice, try `darkroom stack --work m42 --crop-coverage auto --out trial_auto` or set `crop_coverage = "auto"`. The default stays off. Auto tests 5% to 100% in five-point steps after one integration. It takes the largest qualifying rectangle, preferring the stricter threshold on a tie. It ignores rectangles smaller than half the largest candidate and stops before saving if none passes. A manual percentage gives you control when the subject is off centre.

Auto samples every 67th pixel and compares the outer twelfth of the short side (at most 160 pixels) with the interior beyond two such bands. It uses the weakest colour's effective frame count after rejection. At both the median and the tenth percentile, the square root of the interior-to-edge count ratio must be at most 1.10. This estimates the noise cost under equal frame noise. It also limits the median absolute horizontal green difference to 1.15 times the neighbouring inner band's value. Each comparison needs at least 32 samples. These limits describe whole bands. An individual corner can be noisier, and real sky structure can affect the green measurement. Inspect the result before adopting it.

**Mosaics and 2× drizzle** can need a much lower percentage. Overlapping panels can give a high peak, and Bayer drizzle can leave red or blue samples sparse. Check the logged peak, minimum count and output dimensions. A strict setting can select only a small patch. If no 2 × 2 patch qualifies, darkroom stops before writing the image. Lower the percentage or set it to 0. For a diagonal mosaic, the default rotating crop may keep more of the target.

### Coverage and rejection maps

To see where the wider crop costs you signal, run a stack with `--maps`. For example, to leave the main stack alone, use

```sh
darkroom stack --work m42 --framing coverage --out wide --maps
```

Open the four 32-bit RGB FITS files in `m42/wide.maps/`. Each plane gives the count for one colour at the matching pixel of `wide.fit`. The numbers are in frames. Use a display stretch to see small differences.

| File | What it shows |
|---|---|
| `coverage.fit` | Frames that contributed after sigma clipping. Look for thin edges and gaps. |
| `rejected_low.fit` | Samples below the final low cut. |
| `rejected_high.fit` | Samples above the final high cut. A bright line can show a trail that clipping removed. |
| `effective.fit` | Equivalent number of equally weighted frames after clipping, computed as `sum(w)² / sum(w²)`. A few dominant frames lower this number. |

Add coverage and both rejection maps to see how many selected frames reached each pixel before clipping. A missing sample contributes zero to all four maps. With 2× Bayer drizzle a frame may reach a red sample and miss a blue one. The weights include sharpness and, where applicable, mosaic feathering and drizzle overlap. Effective counts describe the distribution of weights. Exposure times can vary, so treat the values as frame counts.

The maps use the full stack canvas. Combining `--maps` with a measured crop saves `full.fit` inside the snapshot directory, adding 12 MB per million canvas pixels. The digest identifies that full image. The log and the cropped FITS history give the zero-based crop offsets. Without `--maps`, the measured crop writes only the cropped stack. For a mosaic cropped by `mosaic_crop`, compare the maps with `<out>_full.fit`. This option works on CPU and GPU and can be combined with `--report`. It requires a real stack, so `--report-only` excludes it.

Without `--out`, look for `stack.maps/`. Each run with `--maps` saves a new directory (`stack.maps-2/`, `stack.maps-3/`, and so on) and logs its path. The four files take about 48 MB per million output pixels. The `stack.sha256` file identifies the corresponding full stack by its SHA-256 digest. Later stacks leave earlier snapshots in place. Delete unneeded snapshots to free the space.

## A cleaner sky with the target unchanged: `sky_strength`

A stronger denoise cleans a grainy sky, but it can make the target paler. The stretch (the autostretch, and GHS with `ghs_sp = "auto"`) takes its measurements from the sky. On a cleaner sky it stretches harder and lifts the bright target toward white. So a mix of two denoise strengths before the stretch changes nothing. The mix has to happen after the stretch.

With `sky_strength` above 0:

- The `denoise` stage writes a second image, `denoised_sky.fits`, at that strength, from the same model run.
- The `deconv` stage, when it is on, deconvolves that image too (`deconvolved_sky.fits`).
- The `stretch` stage measures the curve on the `strength` image and applies that same curve to the `sky_strength` image. The curve includes the GHS sky point, the autostretch's shadow clip and midtone, and the saturation floor.
- A curve measured on the cleaner sky image would stretch harder. The faint glow around the target would then be brighter in one version than in the other. The glow would show as a lighter ring where the mask changes from one version to the other.
- The stage then blends the two stretched images through a soft mask made from the sky version's brightness, blurred over 6 pixels. The sky comes from the `sky_strength` version, and the target and the bright stars come from the `strength` version. The change between them is smooth.

The result is the usual `stretched.tif`, `stretched.fit` and `stretched.jpg`, so StarNet and `finish` work as before. The stage also keeps `stretched_target.jpg`, `stretched_sky.jpg` and `stretched_mask.jpg` (white where the target version is used) for checking.

```toml
[denoise]
strength = 0.6        # the target
sky_strength = 0.9    # the sky
```

Try it when a stronger denoise fixes a noisy sky but turns the target pale. On M42 (2 h 11 min, low in the sky) it kept the nebula's colour from the 0.6 run and the sky noise of the 0.9 run. On ten hours of M31 the gain was small (see the [gallery](gallery.md#m42-the-orion-nebula)). The flag is `--sky-strength` (on `denoise`, `deconv`, `stretch` and `run`). Setting it reruns `denoise` and everything after it. At 0 nothing changes, and existing work directories stay up to date.

## Shrinking stars

darkroom dims the star layer with a gamma curve. The curve dims a star's faint halo more than its bright centre. Stars get smaller and fainter, but they all stay:

![The same patch of star field at full size with three star settings. "gamma 1.0" leaves the stars as stacked. "gamma 1.6", the default, makes them visibly smaller and dimmer. "gamma 2.4" makes the field noticeably thinner.](images/m31_gamma.jpg)

Above about 2.0, the field starts to look thinner. `erode` is kept for completeness. It shrinks stars with a minimum filter instead. Any value above 0 deletes the faint stars of 1 to 2 pixels entirely, which looks fake. Leave it at 0.

## Colour and sharpening

`yb` pushes yellow and blue apart inside the target only. This makes a galaxy's warm core and bluer arms easier to distinguish. It is cosmetic, not measured colour. On M31, 1.8 looked right. At 2.6 the core turned green-yellow and the arms purple.

`sharpen` applies an unsharp mask to the target's brightness. A mask keeps the sky out, so the sky noise does not change. Too much sharpening puts halos along dust lanes.

`core` is for a bright galaxy core that the stretch has pushed close to white. It works in three steps:

1. It splits the target's brightness into a smooth base and the detail on top of it.
2. It lowers the base where the base is above 55% brightness.
3. It keeps the detail.

The core then fades smoothly instead of flattening into a white disc. Colours keep their ratios, and nothing below the threshold changes.

On M31 at 0.3:

- No pixel in the centre is clipped any more. Before, 7% of the centre 60 pixels across was at 98% brightness or more.
- M110's core is tamed the same way.
- About 2% of the image changes.

At 0.4 the core starts to look flat and greyish. `core` cannot show structure the data does not have. At the Seestar's 4 arcseconds per pixel, M31's core is a smooth bulge.

`blue_shift` and `core_white` are a last colour pass on the finished image. They work in Oklab, a colour space in which hue and lightness can change separately. Both are cosmetic and off by default. Neither changes lightness.

`blue_shift` turns hues in the purple band (Oklab hue 290 to 360 degrees, strongest at 325) toward blue (275). It leaves other hues alone, such as a yellow core or brown dust lanes. `core_white` reduces colour where Oklab lightness is above 0.5, and reaches the full amount at 0.8. A bright core goes white, and the fainter disk keeps its colour.

On the two-night M31 stack (GHS, `balance = "0.92,0.90,1.18"`, `black = 0.06`, `sharpen = 0.8`, `sharpen_radius = 25`), the outer disk was purple (Oklab hue 320) and the core strongly yellow. `blue_shift = 1` and `core_white = 0.75` moved the disk to blue and the core to cream-white. That is close to the look of popular processed M31 images. The sky stayed neutral. A balance shift cannot do this. Removing red to turn purple into blue lets green dominate, which gave a green-teal cast and a yellow-green core.

The gallery's M31 no longer uses this tint. A `balance` is a gain applied before the stretch, and `neutral` only cancels the sky's colour, so the gain stays on every star. With a blue balance of 1.18, 20% of the bright stars came out blue-dominant and 1% red. The gallery now uses SPCC's colour with `sat = 2.0` and `yb = 2.1`, which gives a golden core and a bluer outer disk and star cloud from the data itself.

## Cropping

`crop = "2:3"` takes the largest box of that shape that fits. The box is centred on the brightest part of the blurred image (the starless image, or the stretched one when stars are kept). For a target that is small in the frame, `crop_scale` shrinks that box: M13 used `crop = "1:1"` with `crop_scale = 0.45`. `crop_center = "x,y"` overrides the centre when the brightest point is the wrong place. `"x,y,w,h"` crops by pixels.

## Looks

A look is a preset for `[stretch]` and `[finish]` (and the SPCC white reference). darkroom ships three, in `presets/looks/`:

- `galaxy`, the default, comes from M31. StarNet removes the stars, the galaxy is enhanced, and the stars go back smaller.
- `cluster` comes from M13 and is for targets made of stars. StarNet would remove the target itself and star reduction would dim it, so this look keeps the stars and skips StarNet. It stretches harder (`asinh = 100`) to keep the core resolved, and uses `sat = 1.3` and `black = 0.04`.
- `nebula` comes from two Seestar S30 mosaics of emission nebulae, taken through the Seestar's dual-band LP filter. They are the Rosette and the Orion's Belt mosaic (around Alnilam, with the Flame and Horsehead nebulae). It disables the yellow/blue push (`yb = 1`), because on the Rosette it turned the hydrogen-alpha red to orange. It stretches to a brighter background (`target_bg = 0.15`, `shadows = -2.8`) so that the faint outer gas shows. It also uses:
  - more saturation (`sat = 1.5`, where 1.6 added colour noise to the sky)
  - stronger star shrinking (`gamma = 1.8`) for star-rich Milky Way fields
  - a darker sky (`black = 0.04`)
  - gentler sharpening (0.5)
  - `core = 0.2`

I made each look from one or two images, and the cluster look from only 7.5 minutes of data. The nebula look's colour calibration used SPCC's normal (broadband) mode with the LP filter's curve. It is not yet tuned for a dual-band filter. If you are not sure which look a target needs, run the galaxy look once and open `starless.tif`. If the target is missing from it, use `stars = "keep"`.


With `stars = "keep"`, StarNet does not run, and `gamma`, `star_strength`, `yb`, `core`, `sharpen` and `erode` have no effect.

For a cluster, tune `[stretch] asinh` first. A value too low washes the core to white. A value too high mottles the sky with colour noise. Then tune `[finish] sat` and `black`. A small target needs `crop = "1:1"` (or another shape) with `crop_scale` below 1.

For a nebula, check at 1:1 that the sky has not turned into coloured speckles. If it has, lower `[finish] sat`. Also check that the faint outer gas is visible. If it is not, raise `[stretch] target_bg` a little.

### Making your own look

To make your own look:

1. Copy a file from `presets/looks/`.
2. Change it.
3. Set `look` to its path.

## Cameras

darkroom ships three camera presets:

- `seestar-s30-pro` (160 mm, Sony IMX585)
- `seestar-s30` for the original S30 (150 mm, the `ZWO Seestar S30` sensor entry in the SPCC database)
- `zwo-asi294mc-pro`, a cooled colour camera (Sony IMX294, 4.63 µm pixels, Bayer RGGB)

`init` detects the Seestars from the `CREATOR` keyword in the FITS header, and the ASI294MC Pro from `INSTRUME`. A preset whose text equals the header value wins. If no preset equals it, the longest matching text wins. So S30 Pro subs never get the S30 preset.

Besides the `[color]` values, each preset records:

- the Bayer pattern
- which files count as subs (`Light_*.fit`)
- how master darks are named, for `dark = "auto"`
- the filter-name mapping

The ASI294MC Pro preset has no focal length, because that depends on the telescope. `init` writes the subs' `FOCALLEN`. If the subs have none, set `[color] focal` yourself. The preset has no filter map either, because filter names are whatever the capture software was told.

# History

darkroom started as one-off scripts for a single night of M31 data from a Seestar S30 Pro: 404 subs of 30 seconds, taken on 2026-11-15. I turned the scripts into a package in five phases.

## Phase 1: the port

The scripts became a package with one command per stage. I ran the package end to end on the 404 subs. Every stage's pixel data was identical to the output of the hand-run scripts, and the final TIFF and JPEG were byte for byte the same.

One behaviour changed to get there. I had made the original StarNet input by reloading the stretched FITS file before I saved the TIFF. Saving the TIFF straight from memory gives slightly different 16-bit values (up to 11 in 65,535), because Siril assigns a colour profile on reload. So the stretch script now reloads too.

## Phase 2: `doctor` and `setup.sh`

Most of the first night's time went to environment problems, not to image processing:

- GraXpert's GPU denoise failed.
- VizieR was down.
- `siril-cli` paths were wrong.
- Gatekeeper blocked StarNet.

`darkroom doctor` checks for all of them, and `setup.sh` prepares a machine in one step.

## Phase 3: any target

This phase added:

- `darkroom.toml` and `darkroom init`
- camera and look presets
- automatic dark selection
- the catalogue fallback
- stack framing
- cropping by shape
- skipping stages that are up to date

I repeated the M31 run from a config that `init` wrote, with automatic dark selection among decoy darks and `crop = "2:3"`. Again every stage matched the original pixel for pixel, and the final files were byte-identical.

I tested the catalogue fallback against the real outage:

1. VizieR was down.
2. The plate solve failed.
3. The fallback fetched the list from ESA.
4. The retry succeeded.

## Phase 4: the agent skill

This phase added `skill/SKILL.md`. I first wrote it for Claude Code and later made it agent-neutral. There is also an `AGENTS.md` for agents that read that file instead. See [using darkroom with an AI agent](agents.md).

## Phase 5: a second target

The second target was M13, a globular cluster. I had 18 subs of 30 seconds from 2026-08-27, a session that cloud cut short, and 15 went into the stack (7.5 minutes). Stacking, background extraction, colour calibration and denoise all worked with the M31 settings. The catalogue fallback also worked unprompted on the new field. The finish did not:

- StarNet removed the whole cluster, since it is made of stars. The star shrink then dimmed what was left. This led to `[finish] stars = "keep"` and the `cluster` look.
- The cluster is small in the frame, so the crop needed `crop_scale`.
- Sky neutralisation added a blue cast. It measured the sky colour from the darker half of the sky pixels, which is biased toward the noisiest channel. On M13 it read blue as 0.022 low when the sky was neutral to within 0.002. It now uses every sky pixel.

The neutralisation fix also changes M31's final image slightly, by at most 0.0014 (a third of one 8-bit level). Every stage before `finish` is unchanged. The M31 images in the README at that time predated the fix.

Phase 5 also added the `keep_bkg` and `keep_stars` frame filters. They did not help on M13. See [frame selection](configuration.md#frame-selection).

## After phase 5: StarNet2 2.6 and Docker

StarNet2 2.6.2 came out with a native, signed Apple Silicon build, a new command line and a new licence. The licence lets other programs run the StarNet command line if the user downloads it from the official site and accepts the terms themselves. It forbids redistribution. That shaped two additions:

- `darkroom get-starnet`, which downloads StarNet2, shows its licence and installs it only after the user accepts.
- A Docker image that contains Siril and GraXpert but leaves StarNet to `get-starnet`.

On M31, StarNet2 2.6.2 gave the same starless image as StarNet v2.0.2, to within 0.01 of an 8-bit level. It took about 10 seconds instead of 50 to 75.

I also tried an open-source alternative, starrem2k13 (MIT), on the same image and rejected it. It left a ring where nearly every star had been, coloured halos, and a visible seam where its tiles meet.

I repeated the full M31 run in the Docker image under emulation on Apple Silicon. Siril's colour calibration crashed there (see [Docker](docker.md#colour-calibration-crashes-under-emulation)), so that stage ran natively. Every other stage ran in the container. On average the result matched the native one to 0.04 of an 8-bit level. The run also showed two things:

- Siril on Linux will not `cd` into a read-only folder, so `stack` now links the subs into the work folder when needed.
- Siril's AppImage only finds its Python module when `APPDIR` is set.

After that, I narrowed the image's role. Running the Mac pipeline inside Docker is slow and loses the GPU. So the image became how darkroom ships on Linux and Windows, and a native installer, `darkroom setup`, replaced it on the Mac.

`darkroom setup` downloads the official Siril and GraXpert builds and checks them against pinned hashes. Then it marks them for Gatekeeper the way a browser would. Siril's Mac build is notarized, but GraXpert's is not. So `setup` asks before it installs GraXpert, and it leaves the decision to allow GraXpert with the user.

## Mosaics and the Seestar S30

I made a Rosette Nebula mosaic with the original Seestar S30: 151 frames of 60 seconds at 86 pointings, about 1.5 × 2.5 degrees. It showed that registration against one reference frame does not work for mosaics. Registration dropped 58 frames, and `framing = max` left rectangles of different depth. `[stack] mosaic` instead plate-solves every frame and stacks the frames onto one canvas. See [mosaics](usage.md#mosaics).

First I had to discover three things by hand:

1. Registered frames must be 32-bit. In 16-bit, Siril's overlap normalisation logged thousands of overflow errors, and the mosaic was a patchwork of differently coloured tiles.
2. Siril's catalogue server was timing out, and one download per frame would have meant minutes of timeouts. So darkroom fetches the stars for the whole field in one query and writes them where Siril looks. Siril then solved without network access.
3. `seqplatesolve` drops the frames it cannot solve from the selection. So a second solve after the catalogue fallback has to select them again.

On the Rosette, darkroom solved 139 of 151 frames and stacked 127, with no visible seams. A 215-frame Alnilam mosaic gave 185 solved and 173 stacked. Colour calibration on the Rosette mosaic used 1615 stars but called its fit imprecise. Ordinary stacks are unchanged.

On Linux, darkroom first wrote the star lists to `~/.cache/siril/download_cache`. That path was a guess. Siril 1.4.5 keeps its download cache in its config folder instead: `~/.config/siril/download_cache` (`$XDG_CONFIG_HOME` when set). A plate solve in the Docker image showed this in its "Cannot create catalogue file" line. The fallback would still have worked, with one query and one timeout per pointing. With the path fixed, the Rosette stack in the Docker image (emulated on Apple Silicon) gave these results:

- It read all 151 catalogues from the cache with no download.
- It solved 139 of 151 frames in 17 seconds (3 seconds natively).
- It stacked 127.
- It cropped to 2415×3904, one pixel smaller each way than natively.

The same work added a camera preset for the original S30 (`seestar-s30`: 150 mm, its own SPCC sensor entry). Camera detection now prefers an exact match of the header value. Without one, it takes the longest matching text. So the S30 preset does not claim S30 Pro subs.

## Core compression

Another model's review of the M31 result said the core was close to a flat white blob. It was: 7% of the centre 60 pixels across was at 98% brightness or more. `[finish] core` compresses the brightest part of the target before the stars return to the image, and the `galaxy` look sets it to 0.3.

This change to the M31 result is deliberate. About 2% of the pixels move by more than 1/255, all in the core of M31 and of M110. The centre is no longer clipped. With `core = 0` the output matches the previous result to within 1/255. Work directories finished before this setting existed rerun `finish` once, because `core` is recorded whenever it is on.

The same review suggested a push of the outer disk toward blue and a harder denoise. I adopted neither. The disk colour is what SPCC measured, and `yb` already exaggerates it. Denoise at strength 0.8 instead of 0.6 cut pixel-level grain in the outer disk by 14%. It did not reduce the blotchy mottling there, which rose slightly. That mottling comes from too little integration time, not from noise that a denoiser removes.

## Optional deconvolution

A `deconv` stage now sits between `denoise` and `stretch`. It runs GraXpert's AI model for object deconvolution (1.0.1) through onnxruntime. I ported it from GraXpert 3.1's `deconvolution.py` the same way as the denoise stage. It is off by default (`[deconv] strength = 0`). When it is off:

- the stage is skipped
- `stretch` reads `denoised.fits` as before
- existing work directories stay up to date

On M31 with the stage off, darkroom skipped the stretch as up to date. A forced rerun gave a `stretched.fit` and `stretched.tif` identical to the earlier ones.

The model is GraXpert's and is under CC BY-NC-SA 4.0, so it is not in the repository. GraXpert downloads it from its own server the first time the stage runs. `psf = "auto"` measures the star size from the denoised image. On M31 it gave a median FWHM of 2.50 pixels from 252 stars, against 2.59 from Siril's `findstar` on the green channel. An earlier hand-run trial had assumed 3.2.

I ran the stage with strength 0.5 and a PSF of 3.2 pixels. On the Apple GPU it matched the same code on the CPU to 2e-6. It matched a hand-run prototype that used CoreML's default settings to at most 0.012, and to 7e-7 on average. That trial made the dust lanes near the core slightly crisper and the stars slightly tighter. The stage takes about 20 to 25 seconds on M31.

## Turned mosaic crops

The Alnilam mosaic's pointings formed a diagonal band. The largest upright rectangle with data everywhere was 3737×2373. It kept 52% of the pixels with data (39% of the 5017×4582 canvas). I tried three ways to keep more on that stack:

- Turning the image before cropping. The best angle was 31.75° and the crop was 4140×2814. That crop kept 69% of the pixels with data, with all three belt stars, the Horsehead and the Flame Nebula inside. The angle search and the resampling took 11 seconds.

  Turning resamples the image once more (cubic spline). Stars were about 2% wider and the noise was unchanged. Bilinear resampling would have smoothed the noise by 13% and left a pattern in it. The plate solution turns with the image. Stars found in the result were within 0.04 pixels of where the canvas's solution put them.
- Keeping the bounding box of the data (here the whole canvas, 26% of it empty). A smooth background and matching noise fill the empty parts. GraXpert's background extraction coped with it. But the finished picture still has to be a rectangle with data everywhere. So the fill only moves the crop to the end, and every stage would have to track the filled areas.
- Doing nothing (`none`), for cropping by hand.

Turning is now the default (`[stack] mosaic_crop = "rotate"`). It turns the image only when that keeps at least 10% more pixels than an upright crop. The Rosette mosaic is nearly upright, so darkroom crops it exactly as before (2416×3905, 96% of the pixels with data). Ordinary stacks are not affected either. `mosaic_crop = "rect"` keeps the old upright crop and north up. Work directories stacked before this setting existed are not re-cropped.

On the turned Alnilam crop, GraXpert's background extraction gave a smooth model (3.5% from darkest to brightest). The sky was as even as on the upright crop. Block medians were within 0.5 to 1.3 times the noise per channel, against 0.5 to 1.2 on the upright crop. Siril accepted the turned plate solution for colour calibration ("already plate solved"). I did not check SPCC itself. Its spectral catalogue server was down that day, and Siril crashed when the download failed, on the upright crop too.

## Colour through the LP filter

The Seestar's LP filter passes two narrow bands, hydrogen-alpha and oxygen III. Siril's SPCC can model it in two ways:

- with the filter's measured transmission curve ("ZWO Seestar LP", which the camera presets use)
- in narrowband mode, given each band's wavelength and width (656.3 nm and 20 nm for red, 500.7 nm and 30 nm for green and blue)

On the Rosette mosaic the two gave colour factors of 0.896 / 1 / 0.914 and 0.896 / 1 / 0.911. That is a 0.3% difference in blue, and the images looked identical. Both fits used 1,241 stars, and both drew Siril's "imprecise solution" warning. darkroom keeps the filter curve.

The comparison on the Orion-belt mosaic and with a G2V white reference did not finish. Zenodo, which serves SPCC's spectra, was down for several hours and then rate-limited the runs. Siril 1.4.5 crashes when that happens. The `color` stage now recognises that crash and explains it instead of showing Siril's log tail.

## Bias, flats and raw darks

Until here darkroom calibrated with a master dark only, which is what a Seestar provides. A cooled astronomy camera comes with folders of raw darks, bias frames and flats instead. So `[target] dark`, `bias` and `flats` now each take a master file or a folder.

darkroom stacks each folder into a master in `<work>/masters`, with Siril's usual recipe. Bias and darks are averaged without normalisation. Flats are calibrated with the bias and averaged with multiplicative normalisation. A master is rebuilt only when its frames change, and a rebuilt master restacks the lights.

SPCC's narrowband mode became a setting, `[color] narrowband`, for dual-band filters that Siril's filter database does not list.

M31 and the other Seestar results are unchanged. Without bias or flats, the stack script and the stack's skip record are the same as before.

I tested this on two targets from a ZWO ASI294MC Pro (Sony IMX294, cooled to 0 °C, gain 120). The camera was behind a dual-band Hα/OIII filter at 299 mm. The calibration frames were 18 darks of 300 s, 50 bias frames and 20 flats of 70 ms. There were no flat darks, since 70 ms flats are close enough to bias.

- NGC 2264, 55 lights of 300 s. The three masters took 8 seconds. The stack registered all 55 frames and stacked 45 in 30 seconds. The master flat shows the vignetting (corners 0.93 to 1.02 of the median, the brightest point off-centre). It also shows a handful of dust donuts, none deeper than about 0.5%.

  I also stacked the lights again without flats. The ratio of the two stacks shows what the flats removed: corners 11% darker than the centre, and 22% from the brightest to the darkest part. The darkest tenth of the sky in the corners rose from 0.64 to 0.70 of the centre's. The rest of that difference is the nebula, which fills the middle of the field. The donuts are too shallow to see in either stack.
- With `narrowband = "656.28/12,500.7/12,500.7/12"` (Hα on red, OIII on green and blue), SPCC fitted 1,376 stars with factors 0.808 / 0.788 / 1. This filter's bandwidths are not known. Siril gave its "imprecise solution" warning, as it did through the Seestar's LP filter. The stretched image has red hydrogen, dark sky and blue-green around the cluster.
- NGC 292, the Small Magellanic Cloud: 96 lights of 300 s. They used the same darks and bias, and flats taken 21 days later. darkroom warns about the gap. All 96 registered, and 78 were stacked in 54 seconds. The flats removed a similar falloff (corners 9% below the centre), and nothing looked over-corrected. But with donuts this shallow, the test says little about dust from another session.

The ASI294MC Pro got a camera preset, `zwo-asi294mc-pro`. darkroom detects the camera from the `INSTRUME` keyword.

## SPCC without Zenodo

SPCC reads its star spectra (Gaia DR3 XP sampled) from Siril's servers, Zenodo first, with HTTP range requests on every run. When Zenodo answered 5xx or 429, Siril 1.4.5 crashed instead of trying its other servers. A change to put another server first in `spcc_mirrors.json` did not help. Siril can also read the same catalogue from disk (`-catalog=localgaia`, with the folder in its `core.catalogue_gaia_photo` setting). But the full catalogue is 48 files of up to several GB each.

I read Siril's reader (`src/io/healpix/healpix.cpp` in 1.4.5) and found that it never needs a whole file. A file has three parts:

- a 128-byte header
- an index with one cumulative star count per level-8 HEALPix pixel
- the stars, sorted by pixel

A cone search reads the index entries around the pixels it touches, and then those stars. It only checks that the file is long enough for them.

So the `color` stage now builds such files with only the pixels a field needs. Each file has:

- the real header
- an index in which all other pixels have no stars
- the real records of the pixels fetched

The stage fetches these pixels itself, in Python, from the same servers. It retries with backoff and moves to the next server when one fails. It checks that every star it gets lies in the pixel it asked for. Siril runs on a throwaway copy of its settings (`siril-cli -i`). siril-cli saves its settings when a script ends, so a `set` would otherwise stay in the user's configuration.

On M31 (the 404-sub stack, `bge.fits` unchanged), the field from the header's pointing, with a margin for the solve, was 597 pixels in one file. The fetch took 23 seconds and 18 MB from Zenodo, and the file is 15 MB. Then I ran the stage with every connection from Siril sent to a dead proxy. That is enough to make an online SPCC fail (Siril crashed with "Couldn't connect to server").

On the local copy, SPCC read 4,333 stars and fitted 1,891, with factors 0.717 / 1.000 / 0.942. The linear fits were the same as in the earlier online runs. `spcc.fit` was identical, pixel for pixel, to the one from an online run. A second run fetched nothing. Siril's own settings file was unchanged.

## Fixes to the stack, the records and the maths on empty images

A review of the pipeline found five defects, now fixed. None of the fixes moves the output of a normal run. On synthetic images and on the stretched NGC 2264 image, these stages give results identical, bit for bit, to the code before:

- `finish`, with and without star removal, and with an aspect crop
- `denoise`
- `deconv`

The five fixes:

- Siril saved its settings at the end of every script. So `set16bits`, `set32bits` and `setext` changed the user's Siril preferences. A run of `set32bits` and `setext fits` on a scratch config left `force_16bit=false` and `extension=.fits` in it. Every script now runs on a throwaway copy (`siril-cli -i`), as the local SPCC run already did.

  A stack, an online SPCC run and a script with `set32bits` and `setext fits` left the user's `config.1.4.ini` unchanged, byte for byte. Siril still found the SPCC database: `spcc_list` and the online SPCC run worked. Its source shows that it finds the download cache and `spcc_mirrors.json` from its config folder, not from the `-i` file.
- The stack ran Siril's `link` in the subs folder. So it stacked every `.fit` there, whatever the camera's `sub_glob` said, and a folder of `.fits` subs failed. darkroom now links exactly the selected subs into `<work>/process/subs`. The selected subs are those that match `sub_glob`, or else every FITS file. `.fit`, `.fits` and `.fts` in any letter case count as FITS. Siril's `link` takes all three with `setext fit`: five subs named `.fits`, `.FTS`, `.fit` and `.Fits` were linked and stacked.
- The stack's record held only the settings. The skip check compared the dates of the subs that were there. So if a sub was deleted, or one dated before the last stack was added, the stack stayed "up to date". The record now has the number of selected subs and a digest of their names. For a mosaic, it also has the focal length and pixel size of the plate solve. An older record without them stays up to date until the next real stack.
- Records held the darkroom version, but nothing compared it. Each stage now has an algorithm version that the skip check compares. The records also list the versions of Siril, GraXpert, onnxruntime and StarNet used, for reference.
- On images with large areas of one level, the maths divided by zero:
  - `deconv` normalises each 512-pixel tile by its spread, which is 0 on an empty tile. A 1200 × 1200 image that was empty apart from a 200-pixel square was 86% NaN after the stage. Such tiles are now left unchanged.
  - `denoise` divides by each channel's MAD, which is 0 when more than half the channel is one level. It now uses a tiny spread there, which leaves that channel practically as it was.
  - In `finish`, an image of one level made the sky noise NaN and the whole result NaN. An empty target mask made the yellow/blue step NaN. A nebula that filled the frame left no sky to neutralise. These cases now log what they skip or which fallback they use.
  - All three stages refuse to write NaN or infinite values.

## Installer and packaging hardening

These changes followed a code review in November 2026:

- StarNet2 downloads are hash-checked for every 2.6.2 build. A build that darkroom has no hash for needs the user's confirmation.
- The zip extractor refuses entries that would land outside the target folder.
- The StarNet zip is unpacked only after the licence is accepted.
- On macOS, StarNet2 is marked as downloaded, like Siril and GraXpert, so Gatekeeper judges it.
- The denoise model is checked against a pinned size and SHA-256.
- The Docker image runs as an unprivileged user.
- CI builds the wheel and runs the tests against it.

None of this changes the image maths or the M31 output.

## A single zero pixel and the mosaic crop

The Alnilam stack has one pixel inside the covered area that is exactly 0 in one channel. The crop used to count any pixel with a 0 in any channel as empty. So that one pixel limited the rectangle to 31.75° and 4140×2814 (69% of the pixels with data). Now a pixel counts as empty only when all its channels are 0, and the crop ignores a small empty patch surrounded by data. On the same stack the crop became 27.5° and 4096×2951 (71%). It still holds the three belt stars, the Horsehead and the Flame Nebula, and it has no empty pixel.

## Two nights of M31

The README image now comes from two nights: the first night's 404 subs and 487 of the second night's 827. The second night was under an 84% Moon. I left out its frames from after M31 dropped below 35°, and its frames in twilight. Siril kept 734, 6 h 7 min in total.

Against the first night alone, the stack's signal-to-noise ratio rose by about 18% (outer disk 5.6 to 6.6, bright disk 19.5 to 23.2). darkroom has no multi-night mode. I put the subs in one folder with hard links. No code changed. See the [gallery](gallery.md#two-nights).

## A GHS stretch and a colour balance

`[stretch] method = "ghs"` swaps the arcsinh step for Siril's generalised hyperbolic stretch (`ght`). `[stretch] balance` multiplies R, G and B before either stretch. I tried both by hand on the two-night M31 stack first. With SPCC colour, GHS (D 4, b 12, HP 0.9, SP 0.0023, the sky median) kept the core from saturating to white. It also showed the dust lanes to the centre.

I tried three balances:

- 0.92, 0.90, 1.18 gave a blue-lavender outer disk.
- 0.78, 1, 1.32 went teal.
- 0.88, 0.86, 1.26, with a stronger finish saturation and yellow/blue push, left a hard purple edge at the galaxy mask.

`ghs_sp = "auto"` measures the sky median in Python before the script runs. The defaults (`asinh`, 1,1,1) leave the stretch script and existing work directories as they were. The `galaxy` look is unchanged.

## Purple to blue, and a white core

On the GHS version of M31 the disk was still purple and the core yellow. The popular processed versions show a blue disk and a white core. Measured in Oklab, the disk was at hue 320 against about 282, and the core's chroma was about 0.085 against 0.03. A change to the balance moved every colour together, and it went green before the purple went blue. So I added `[finish] blue_shift` and `core_white`, both in Oklab after the recombine:

- `blue_shift` is a hue-selective turn of purple toward blue.
- `core_white` is a lightness-weighted desaturation of the brightest areas.

With `blue_shift = 1` and `core_white = 0.75` the result matched the hand-made prototype to within rounding. Both are off by default.

## Three nights of M31

The README image now comes from three nights. A third, moonless night (7 December) added 576 subs, all taken with M31 above 35°. Siril kept 1,207 of the 1,467, 10 h 4 min in total.

Against the two-night stack, the signal-to-noise ratio rose by 26 to 40% along the disk (bright disk about 26 to 35, outer disk about 10 to 13.5). That is a little more than the 28% that integration time alone predicts, because the new frames had no Moon. The settings were the same as for the two-night image. The area all three nights cover is about 7% smaller in each direction, so the 2:3 crop is too. No code changed. See the [gallery](gallery.md#three-nights).

## Two denoise strengths, blended after the stretch

On M42, a denoise strength of 0.9 cut the sky noise by 40% against 0.6. But the nebula was paler, because the stretch is measured from the sky and stretched the cleaner image harder. A blend of the two denoised images before the stretch changed nothing for the same reason.

A blend after the stretch worked. Each version was stretched on its own. Then a soft mask from the 0.9 version's brightness joined them, with the target from 0.6 and the sky from 0.9. I first did this by hand for the M42 and M31 images.

`[denoise] sky_strength` now does it:

- `denoise` writes `denoised_sky.fits` from the same model run.
- `deconv`, when it is on, deconvolves it too.
- `stretch` stretches both images and blends them into the usual `stretched.*` files.

On M42 it reproduced the hand-made `stretched.tif`, `starless.tif` and `final.jpg` exactly. It is off by default, which leaves every stage's output and existing work directories as they were.

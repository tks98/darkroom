# History

darkroom started as one-off scripts for a single night of M31 data from a Seestar S30 Pro: 404 subs of 30 seconds, taken on 2026-11-15. I made the scripts into a package in five phases. This page records each change, why I made it and how I checked it. [Design notes](design-notes.md) has the internals.

Until the Rust rewrite, this page describes the Python version of darkroom, which drove Siril, GraXpert and StarNet. The current darkroom is a Rust rewrite (see [the Rust rewrite](#the-rust-rewrite)). Every measurement before that section comes from the Python version. I have not repeated them with the Rust version. Where an entry mentions Siril, GraXpert's program, `darkroom setup` or `.venv`, those no longer exist.

## Phase 1: the port

The scripts became a package with one command per stage. I ran it end to end on the 404 subs. Every stage's pixel data was identical to the hand-run scripts, and the final TIFF and JPEG were the same, byte for byte.

One behaviour changed to get there. The stretch script now reloads the stretched FITS file before it saves the TIFF, as my original scripts did (see [design notes](design-notes.md#colour-profile-on-reload)).

## Phase 2: `doctor` and `setup.sh`

Most of the first night's time went to environment problems:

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

I repeated the M31 run from a config that `init` wrote, with automatic dark selection among decoy darks and `crop = "2:3"`. Every stage matched the original pixel for pixel, and the final files were byte-identical.

I tested the catalogue fallback against a real outage:

1. VizieR was down.
2. The plate solve failed.
3. The fallback fetched the list from ESA.
4. The retry succeeded.

## Phase 4: the agent skill

This phase added `skill/SKILL.md`. I first wrote it for Claude Code and later made it agent-neutral. There is also an `AGENTS.md` for agents that read that file instead. See [using darkroom with an AI agent](agents.md).

## Phase 5: a second target

The second target was M13, a globular cluster: 18 subs of 30 seconds from 2026-08-27, a session that cloud stopped early. The stack used 15 (7.5 minutes). Stacking, background extraction, colour calibration and denoise worked with the M31 settings. The catalogue fallback also worked on the new field. The finish needed three changes:

- StarNet removed the whole cluster, since it is made of stars. The star shrink then dimmed what was left. This led to `[finish] stars = "keep"` and the `cluster` look.
- The cluster is small in the frame, so the crop needed `crop_scale`.
- Sky neutralisation added a blue cast. It measured the sky colour from the darker half of the sky pixels, which is biased toward the noisiest channel. On M13 it read blue as 0.022 low when the sky was neutral to within 0.002. It now uses every sky pixel.

The neutralisation fix changes M31's final image by at most 0.0014 (a third of one 8-bit level). Every stage before `finish` is unchanged. The M31 images in the README at that time predated the fix.

Phase 5 also added the `keep_bkg` and `keep_stars` frame filters. They did not help on M13. See [frame selection](configuration.md#frame-selection).

## After phase 5: StarNet2 2.6 and Docker

StarNet2 2.6.2 was released with a native, signed Apple Silicon build, a new command line and a new licence. The licence lets other programs run the StarNet command line if the user downloads it from the official site and accepts the terms. It forbids redistribution. So I added two things:

- `darkroom get-starnet`, which downloads StarNet2, shows its licence and installs it only after the user accepts.
- A Docker image that contains Siril and GraXpert and uses `get-starnet` for StarNet.

On M31, StarNet2 2.6.2 gave the same starless image as StarNet v2.0.2, to within 0.01 of an 8-bit level. It took about 10 seconds instead of 50 to 75. I rejected an open-source alternative (see [design notes](design-notes.md#starnet-alternatives)).

I repeated the full M31 run in the Docker image under emulation on Apple Silicon. Siril's colour calibration crashed there, so that stage ran natively. Every other stage ran in the container. On average the result matched the native one to 0.04 of an 8-bit level. The run found two Linux problems in Siril (see [design notes](design-notes.md#linux-and-the-appimage)).

Running the Mac pipeline inside Docker is slow and loses the GPU. So the image became how darkroom ships on Linux and Windows. A native installer, `darkroom setup`, replaced it on the Mac. `setup` downloads the official Siril and GraXpert builds, checks them against pinned hashes and marks them for Gatekeeper as a browser would. Siril's Mac build is notarized, but GraXpert's is not. So `setup` asks before it installs GraXpert, and the user decides whether to allow it.

## Mosaics and the Seestar S30

I made a Rosette Nebula mosaic with the original Seestar S30: 151 frames of 60 seconds at 86 pointings, about 1.5 × 2.5 degrees. Registration against one reference frame dropped 58 frames, and `framing = max` left rectangles of different depth. So I added `[stack] mosaic`, which plate-solves every frame and stacks the frames onto one canvas. See [mosaics](usage.md#mosaics), and [design notes](design-notes.md#mosaics) for the Siril details.

Results:

- Rosette: 139 of 151 frames solved and 127 stacked, with no visible seams.
- The Orion's Belt mosaic (around Alnilam, with the Flame and Horsehead nebulae): 185 of 215 solved and 173 stacked.
- Colour calibration on the Rosette mosaic used 1615 stars but called its fit imprecise.
- Ordinary stacks are unchanged.

On Linux, darkroom first wrote the star lists to the wrong Siril cache folder (see [design notes](design-notes.md#the-download-cache-on-linux)). With the path fixed, the Rosette stack in the Docker image read every catalogue from the cache (see [Docker](docker.md#the-cache-volume)).

The same work added a camera preset for the original S30, `seestar-s30`. Camera detection now prefers an exact match of the header value, so the S30 preset does not claim S30 Pro subs (see [cameras](tuning.md#cameras)).

## Core compression

Another model's review of the M31 result said the core was close to a flat white blob. It was: 7% of the centre 60 pixels across was at 98% brightness or more. `[finish] core` compresses the brightest part of the target before the stars return to the image. The `galaxy` look sets it to 0.3.

This change to the M31 result is deliberate. About 2% of the pixels move by more than 1/255, all in the core of M31 and of M110. The centre is no longer clipped. With `core = 0` the output matches the previous result to within 1/255. Work directories finished before this setting existed rerun `finish` once, because `core` is recorded whenever it is on.

The same review suggested a push of the outer disk toward blue and a harder denoise. I adopted neither:

- The disk colour is what SPCC measured, and `yb` already exaggerates it.
- Denoise at strength 0.8 instead of 0.6 cut pixel-level grain in the outer disk by 14%. The blotchy mottling there did not decrease, and it rose slightly.

That mottling comes from too little integration time. A denoiser does not remove it.

## Optional deconvolution

A `deconv` stage now sits between `denoise` and `stretch`. It runs GraXpert's AI model for object deconvolution (1.0.1) through onnxruntime. It is off by default (`[deconv] strength = 0`). When it is off:

- the stage is skipped
- `stretch` reads `denoised.fits` as before
- existing work directories stay up to date

On M31 with the stage off, darkroom skipped the stretch as up to date. A forced rerun gave a `stretched.fit` and `stretched.tif` identical to the earlier ones. With the stage on, the port matched GPU against CPU and a hand-run prototype (see [design notes](design-notes.md#deconvolution-port)).

The model is under CC BY-NC-SA 4.0, so it is not in the repository. GraXpert downloads it from its own server the first time the stage runs. [deconv](pipeline.md#deconv) gives the measured PSF, the trial result and the run time on M31.

## Turned mosaic crops

The Orion's Belt mosaic's pointings formed a diagonal band, and an upright crop kept only 52% of the pixels with data. So `[stack] mosaic_crop = "rotate"` is now the default. It turns the image when that keeps at least 10% more pixels than an upright crop. [Design notes](design-notes.md#mosaic-crop) gives the options I tried and the resampling checks.

- The Rosette mosaic is nearly upright, so darkroom crops it as before (2416×3905, 96% of the pixels with data).
- Ordinary stacks are not affected.
- `mosaic_crop = "rect"` keeps the old upright crop and north up.
- Work directories stacked before this setting existed are not re-cropped.

Background extraction and colour calibration accepted the turned crop (see [mosaics](usage.md#mosaics)).

## Colour through the LP filter

The Seestar's LP filter passes two narrow bands, hydrogen-alpha and oxygen III. Siril's SPCC can model it with the filter's measured transmission curve or in narrowband mode. On the Rosette mosaic the two gave the same colour to within 0.3%, so darkroom keeps the filter curve. [Dual-band filters](configuration.md#dual-band-filters-narrowband) gives the numbers.

The comparison on the Orion's Belt mosaic and with a G2V white reference did not finish. Zenodo, which serves SPCC's spectra, was down for several hours and then rate-limited the runs. Siril 1.4.5 crashes when that happens. The `color` stage now recognises that crash and explains it instead of showing Siril's log tail.

## Bias, flats and raw darks

Until here darkroom calibrated with a master dark only, which is what a Seestar provides. A cooled astronomy camera comes with folders of raw darks, bias frames and flats instead. So `[target] dark`, `bias` and `flats` now each take a master file or a folder. darkroom stacks each folder into a master in `<work>/masters` with Siril's usual recipe (see [calibration frames](usage.md#calibration-frames)).

SPCC's narrowband mode became a setting, `[color] narrowband`, for dual-band filters that Siril's filter database does not list.

M31 and the other Seestar results are unchanged. Without bias or flats, the stack script and the stack's skip record are the same as before.

I tested this on NGC 2264 and NGC 292 from a ZWO ASI294MC Pro behind a dual-band filter. The flats removed the expected vignetting, and nothing looked over-corrected. [Calibration frames](usage.md#calibration-frames) gives the details. The camera got a preset, `zwo-asi294mc-pro`, detected from the `INSTRUME` keyword.

## SPCC without Zenodo

When Zenodo answered 5xx or 429, Siril 1.4.5 crashed. The full local catalogue that Siril can read instead is 48 files of up to several GB each. So the `color` stage now builds small catalogue files with only the HEALPix pixels that a field needs. It runs SPCC on them offline. [Design notes](design-notes.md#spccs-local-catalogue-files) describes the file format and the fetch.

On M31, with every connection from Siril blocked, SPCC on the local copy gave a `spcc.fit` identical, pixel for pixel, to an online run. A second run fetched nothing. Siril's own settings file was unchanged.

## Fixes to the stack, the records and the maths on empty images

A review of the pipeline found five defects, now fixed. None of the fixes moves the output of a normal run. On synthetic images and on the stretched NGC 2264 image, `finish`, `denoise` and `deconv` give results identical, bit for bit, to the code before.

The five fixes:

- Siril saved its settings at the end of every script, so darkroom changed the user's Siril preferences. Every script now runs on a throwaway copy (`siril-cli -i`).
- The stack linked every `.fit` in the subs folder, whatever `sub_glob` said. It now links exactly the selected subs into `<work>/process/subs`.
- The stack stayed "up to date" after a sub was deleted or an older sub was added. The record now has the number of selected subs and a digest of their names.
- Nothing compared the darkroom version in the records. Each stage now has an algorithm version that the skip check compares.
- On images with large areas of one level, `deconv`, `denoise` and `finish` divided by zero. They now handle these cases, and all three refuse to write NaN or infinite values.

[Design notes](design-notes.md#siril-behaviour) gives the details of each.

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

A pixel now counts as empty only when all its channels are 0. Before, one pixel with a 0 in one channel limited the Orion's Belt mosaic's crop. The crop grew from 69% to 71% of the pixels with data (see [design notes](design-notes.md#empty-pixels)).

## Two nights of M31

The README image now comes from two nights: 734 subs, 6 h 7 min in total. The signal-to-noise ratio is about 18% higher than for the first night alone. darkroom has no multi-night mode, so I put the subs in one folder with hard links. No code changed. See the [gallery](gallery.md#two-nights).

## A GHS stretch and a colour balance

`[stretch] method = "ghs"` swaps the arcsinh step for Siril's generalised hyperbolic stretch (`ght`). `[stretch] balance` multiplies R, G and B before either stretch. I tried both by hand on the two-night M31 stack first. GHS kept the core from saturating to white. Of the balances I tried, each moved the disk colour, and the stronger ones went wrong (see [stretch](configuration.md#stretch)).

`ghs_sp = "auto"` measures the sky median in Python before the script runs. The defaults (`asinh`, 1,1,1) leave the stretch script and existing work directories as they were. The `galaxy` look is unchanged.

## Purple to blue, and a white core

On the GHS version of M31 the disk was still purple and the core yellow. The popular processed versions show a blue disk and a white core. Measured in Oklab, the disk was at hue 320 against about 282. The core's chroma was about 0.085 against 0.03. A change to the balance moved every colour together, and it went green before the purple went blue. So I added `[finish] blue_shift` and `core_white`, both in Oklab after the recombine:

- `blue_shift` is a hue-selective turn of purple toward blue.
- `core_white` is a lightness-weighted desaturation of the brightest areas.

With `blue_shift = 1` and `core_white = 0.75` the result matched the hand-made prototype to within rounding. Both are off by default.

## Three nights of M31

The README image now comes from three nights: 1,207 subs, 10 h 4 min in total. Against two nights, the signal-to-noise ratio rose by 26 to 40% along the disk (bright disk 26 to 35, outer disk 10 to 13.5). No code changed. See the [gallery](gallery.md#three-nights).

## Two denoise strengths, blended after the stretch

On M42, a denoise strength of 0.9 cut the sky noise by 40% against 0.6. But the nebula was paler, because the stretch measures the sky and stretched the cleaner image harder. A blend before the stretch changed nothing for the same reason. A blend after the stretch worked, and I first did it by hand for the M42 and M31 images.

`[denoise] sky_strength` now does it:

- `denoise` writes `denoised_sky.fits` from the same model run.
- `deconv`, when it is on, deconvolves it too.
- `stretch` stretches both images and blends them into the usual `stretched.*` files.

On M42 it reproduced the hand-made `stretched.tif`, `starless.tif` and `final.jpg` exactly. It is off by default, which leaves every stage's output and existing work directories as they were. See [sky_strength](tuning.md#a-cleaner-sky-with-the-target-unchanged-sky_strength).

## The Rust rewrite

I rewrote darkroom as one Rust program, on the branch `rust-v2`. It no longer needs Python, Siril or the GraXpert program. What changed:

- `stack` is native. It calibrates, debayers, registers and stacks on the GPU (`wgpu`: Metal, DirectX 12 or Vulkan), with a CPU fallback. It keeps no registered frames on disk, so the `process/` folder, `--reuse-registration` and `[stack] clean` are gone.
- `bge`, `denoise` and `deconv` run GraXpert's ONNX models with ONNX Runtime, so GraXpert's own GPU problems no longer apply.
- `color` plate-solves and runs SPCC natively. It uses a local Gaia DR3 XP catalogue (`darkroom catalog`) and Siril's SPCC database of sensor and filter curves. The VizieR and Zenodo workarounds are gone.
- `stretch` and `finish` are native. The `asinh` and GHS stretches are darkroom's own code, not Siril commands.
- `darkroom fetch-models` downloads the models and the SPCC database. `darkroom setup` is gone.
- The old `backend` keys are ignored. There is only one backend.
- StarNet is still an external program. `darkroom get-starnet` never accepts its licence for you.

The skip records moved to `<work>/logs/<stage>.params.json`, and every stage has algorithm version 2. A work directory made by the Python version therefore reruns every stage.

I have not compared the Rust output with the Python output pixel by pixel. The two will differ, because the stacker, the plate solver, SPCC and the stretch are new code. Treat any image from the Python version as a different process, and look at the Rust result stage by stage.

## One curve for the sky blend, and a soft black point

On two nights of M81 with `sky_strength = 1.0` and `black = 0.10`, the sky was darker but each galaxy sat in a hazy zone with an edge. Going outward from M81, the finished image held a plateau of about 15/255 out to 420 px and then dropped to 7. Without the sky blend, the same range fell only from 23 to 21.

The cause was in `stretch`. It measured a curve on each of the two denoised images (GHS's sky point, the autostretch's shadow clip and midtone, and the saturation floor). The cleaner sky image got a harder stretch, so the faint glow around the galaxy was brighter in one version than in the other, and the mask's hand-over showed as a ring. `stretch` now measures the curve on the `strength` image and applies it to both. Blending before the stretch would not fix it either: the stretch would then measure the cleaner sky and stretch the whole image harder, which made M42 paler in an earlier test.

The hard black point made it worse. It cut the sky to near black, while the galaxy's faint glow stayed above the clip and got multiplied up. `[finish] black_knee` adds a soft knee, so values just below `black` are compressed instead of cut. With the shared curve and `black_knee = 0.08`, the profile fell smoothly from 13 to 11, and the sky noise dropped from 9.1 to 1.1. The faintest outer arms got a little softer, because they sit where the mask hands over.

`stretch` is now algorithm version 3, so existing work directories rerun it once. Without `sky_strength` its output is unchanged, byte for byte. `black_knee` defaults to 0, which is the old hard clip.

I reran both gallery images with their settings to see how much this moves them (both use `sky_strength = 0.9`). With the old code the sky version got the harder stretch, so where the mask hands over (10 to 14% of the image) the blend was lifted by 2 to 4 levels out of 255, and on M31 the sky itself was 2 levels lower. With one curve that difference is 0. On M42 the finished image is 3 levels darker on average, mostly in the faint gas (9 levels at most). On M31 the sky went from 20 to 17, and the colour moved more than the brightness. The old sky version came out bluer, so `[finish] neutral` took more blue out of the whole image, and the gallery's `balance = "0.92,0.90,1.18"` was tuned with that. With the new code the same settings give a bluer, more violet disk. A blue balance of about 1.10 brings the inner disk back to the old tan. I left the gallery images alone in this change. The next entry rebuilds them.

## HDR for bright regions, green removal, and natural colour for M31

I looked at the M31 and M42 images again at 1:1. The middle of M42 was one flat pink shade with a green glow at the Trapezium. The linear stack is not clipped there: the centre is about 22 times the sky and no pixel is near saturation. The stretch had flattened it, and `core`, which lowers a bright region through a 12-pixel blur, kept it flat. Raising `core` or GHS's highlight protection changed little.

`[finish] hdr` splits the starless layer's log brightness into a base, from a guided filter with a radius of 30 pixels, and the detail on top. Above 35% brightness it compresses the base and strengthens the detail. The guided filter follows edges, so no halo forms where a bright region ends. It works on the starless layer, so the stars keep their brightness. `[finish] green` removes a green cast from the finished image (SCNR, average neutral). Both default to 0, and with that `finish` gives the same output, byte for byte.

M42 now uses `hdr = 0.5` and `green = 0.8`. The folds of gas around the Trapezium show, and the green glow is gone.

Most of M31's blue-violet disk came from `balance = "0.92,0.90,1.18"` and `blue_shift = 1`. The balance multiplies every pixel before the stretch, and `neutral` only removes the sky's colour, so it turned the stars blue as well: 20% of the bright stars were blue-dominant and 1% red. M31 now uses SPCC's colour with `sat = 2.0`, `yb = 2.1`, `mid = 0.40` and `hdr = 0.3`. The core is golden, and the bluer outer disk and the star cloud NGC 206 come from the data.

I also checked whether SPCC itself leans blue. It weights the Gaia star spectra by wavelength (energy to photon counts) but not the white reference. That looked like a bug at first. Siril does the same, though, and its source says the white references are already stored as photon counts, so darkroom matches Siril and I left it alone. The field stars toward M31 come out bluer than the galaxy because the galaxy's light is mostly from old, red stars.

## Deconvolution back on the GPU

After the CoreML change of 10 December 2026, `deconv` on M31 took 187 s instead of about 17 s. The log still said `deconvolution backend: CoreML`, but each 512-pixel tile took 2.9 s instead of 0.23 s.

That change told CoreML to expect fixed input shapes (`with_static_input_shapes`). The deconvolution model has a symbolic batch size, and `deconv` did not fix it, so CoreML accepted no part of the model and ONNX Runtime ran all of it on the CPU. `denoise` was not affected, because it already fixes its batch size at 8. To find the cause, I timed the stage with each CoreML compute-unit setting (all three took 92.7 s per pass) and then with static shapes off (7.4 s).

`deconv` now fixes the batch size at 3, one input per colour channel, which is what it sends. On M31 each pass takes 6.6 s and the stage 15 s. The output differs from the CPU result by at most 1.8e-6, on an image with a mean of 0.0029, so the algorithm version stays the same.

The same change also stopped `stack` from using a software GPU adapter. On GitHub's Windows runners, which have no GPU, wgpu picks WARP, Windows' software version of DirectX 12. After the stacking change of 10 December 2026, the GPU stack test crashed there with an access violation inside the driver. A software adapter is also slower than the Rayon CPU stacker, so `stack` and `doctor` now treat it as no GPU.

## Bayer drizzle, a sub inspector, and other additions

These additions came in two changes on 10 December 2026:

- `[stack] drizzle = 2` and `pixfrac`: Bayer drizzle onto a grid with twice the resolution, on the GPU and the CPU. A unit test checks that the GPU and CPU results agree.
- Per-sub master darks: when the dark library has darks at several temperatures, each sub gets the dark nearest to its own temperature.
- `subs` can point at a folder of nights. darkroom reads the subfolders when the folder itself holds no FITS files.
- Mosaics: frame edges fade over 64 pixels, and the stack matches panels by an offset only, so a bright panel no longer rescales a dark one.
- `[denoise] stride`: fewer, overlapping denoise tiles, blended with a cosine weight.
- `[finish] palette`: `hoo` and `foraxx` colours for dual-band data.
- `darkroom inspect`: measures every sub before a stack.
- A release workflow that builds binaries for macOS, Linux and Windows when someone pushes a version tag. No release exists yet.

I tested them on M81, M42 and M31. Without `drizzle`, the normal stacks match the earlier ones. At the same image size, drizzle made the stars a little smaller and the sky a little smoother. It showed no new detail on Seestar data, and the whole run took about three times as long (see [`[stack]`](configuration.md#stack)). `stride = 192` halved the time of `denoise` on M42 with no seams at the tile edges. My dark library has one dark, and I took all the data through the IR-cut filter. So I could not test the per-sub darks or the palettes on real data.

A review before merging fixed these problems:

- A mosaic stacked before this change counted as up to date, although the new blending changes its result. The stack record now notes the blending for mosaics, so they stack again once. Normal stacks are not affected.
- The per-sub darks were not in the stack record, so a change to the library did not restack.
- A sub without `CCD-TEMP` got the coldest dark. It now gets the dark that `dark = "auto"` picks for the whole set.
- `inspect` counted at most 200 stars per sub, so the star count could not show cloud. It now counts up to 2000. It still measures FWHM and roundness on 200 stars, as `stack` does. Its `--keep-fwhm` tip now counts only the subs with wide stars.
- The release job called `gh release` with no repository named, so it would have failed.

## Denoise stride 192 by default, and M81 from two sessions

I reran M31, M42 and M81/M82 with the current `main` and the gallery settings, once with `[denoise] stride = 192` and once with 128. On all three, 192 halved `denoise`: 10 to 11.5 s against 18 to 20.5 s. Each target runs the model twice, because each uses `sky_strength`. The finished images differed by about 1 level out of 255 on average, spread evenly as grain, with no pattern at the tile edges. Two runs at 128 differ from each other by 0.2 to 0.5 levels. `stride = 192` is now the default. A work directory denoised before this change has no `stride` in its record, so it runs `denoise` again once. With `stride = 128` the result is the same as before.

The M31 and M42 images in the gallery are from the earlier runs at 128. The reruns look the same, so I left them. The M81/M82 image is new. It uses both sessions, 1 h 46 min, and the settings from [one curve for the sky blend](#one-curve-for-the-sky-blend-and-a-soft-black-point). See the [gallery](gallery.md#m81-and-m82-work-in-progress).


## Pass 1 in blocks of rows, and no temporary file

On the Windows PC, `stack` took 16 s for M42 and 42 s for M31, against 13 s and 29 s on the Mac. Profiling (`DARKROOM_PROFILE=1`) showed that the GPU was not the cause: the CPU waited only 1 to 2 s for it. Pass 1 was limited by memory bandwidth. It made four whole-frame passes over each 33 MB sub, and 4 threads were as fast as 16.

Pass 1 now decodes, calibrates, measures and packs each sub 32 rows at a time, so the data stays in the CPU cache. Rereading the subs during stacking works the same way. On x86, packing to f16 uses the F16C instructions when the CPU has them. Rereading the subs is now faster than the temporary file on the Mac too, so it is the default everywhere and `stack` writes nothing but its output.

The output is the same, bit for bit, on M81, M42 and M31. M31's `stack` went from 42 s to 23 s on the PC and from 29 s to about 18 s on the Mac. [Performance](performance.md) describes this and the earlier speed work on both machines.

## Preparing the 2.0.0 release

Before tagging 2.0.0 I built the release archives with the release workflow and ran them. Three problems came up:

- The Windows zip held only `darkroom.exe`, so Windows loaded its own, possibly older, `DirectML.dll`. The zip now includes the DirectML library from the build, and on the test PC the program loads that copy.
- GitHub's `ubuntu-latest` is now Ubuntu 26.04, so the Linux binary needed glibc 2.43 and would not start on older distributions. The Linux build now runs on Ubuntu 22.04 and needs glibc 2.35.
- A new end-to-end test runs `init` and `run --to stack` on synthetic subs. On Windows, `init` in a debug build overflowed the 1 MB stack that Windows gives the main thread. The program now runs on a thread with an 8 MB stack, as it has on macOS and Linux. The release build was not affected.


## Faster CoreML deconvolution

Darkroom derives and caches a faster CoreML graph from the SHA-256-verified GraXpert object model. The five transposed convolutions use smaller convolutions and a pixel shuffle with the same learned weights. Warm M31 deconvolution took 12.16 s with the release build against about 16 s with the upstream graph. The M31 and M42 target and sky FITS files matched byte for byte. The macOS stage algorithm version advances because a different graph can change floating-point rounding. [Performance](performance.md#coreml-deconvolution-upsampling)

## Calibration, frame selection and denoise fixes

`stack` and `denoise` now use algorithm version 3. A normal `run` rebuilds older results once. On the M1 Max, the default M31 and M42 stacks, stride-192 denoise outputs and fixed-PSF deconvolution outputs matched their respective references byte for byte, including both target and sky. The M42 stride-128 denoise outputs also matched.

- Odd denoise strides need one extra pixel of padding on the bottom and right. Previously, tile workers could panic and the stage could still report success. Worker failures now stop the stage before it writes an output or saves a prediction. On M42 at stride 193, the largest absolute change from the old incomplete result was 0.00000901 for the target at strength 0.5 and 0.00001442 for the sky at strength 0.8. The new prediction format rejects old and damaged cache files.
- With `keep_stars = 50`, the stack now kept four of eight synthetic frames with 370 to 680 stars. It previously kept all eight because the count stopped at 200. With rejection disabled, the stacked pixels matched the old result exactly. Registration still uses up to 200 stars.
- Same-size replacements of raw calibration frames and changes to a flat's bias now invalidate generated masters. In a synthetic replacement test, the master dark level changed from 0.01 to 0.02 instead of staying at 0.01. The stack tracks secondary temperature-matched darks and distinguishes identical filenames in different folders. A frame without a temperature uses the selected master's full path.
- Switching CPU mode now invalidates the stack and background extraction records. A failed source read stops GPU stacking or deconvolution without repeating work on another backend.

## Stack validation and memory limits

Stack algorithm 4 validates Bayer phases and rejects nonfinite pixels before half-precision packing. Negative green neighborhoods use ordered bounds on CPU and GPU. Minimum framing checks the common footprint even after large rotations. A centred 481 × 301 pair a quarter turn apart has about 301 × 301 pixels in common. The old fallback kept all 481 columns. On the synthetic pair the new crop was 299 × 301 after fitting the transform to detected stars. Mosaic drizzle now applies the same 64-pixel edge weighting as regular mosaics. This can change the edges of overlapping panels.

The M31 and M42 reference stacks were byte-identical to the previous algorithm, with zero changed pixels. The [memory comparison](performance.md#sizing-the-frame-cache-to-the-machine) used the default Metal ring. Existing version 3 stack records cause one restack. Reconnect the original drives for that run.

### Coverage framing

A few shifted subs can narrow the crop for a whole night. The optional [coverage framing](tuning.md#preview-the-crop-and-frame-selection) allows up to three partial frames while at least 95% of the selection covers the entire rectangle. Every selected exposure still contributes where it overlaps and passes rejection.

On M42 the new mode kept all 703 selected subs and gained 11.67% in area. On M31 it kept 1,178 and gained 1.41%. In the area common to both framings M31 was pixel-identical. On M42 the wider field changed the global brightness scale by up to 0.0000195 on a 0–1 scale. See the [measurements](performance.md#framing-preview). The default remains `min`. Existing stacks need no rebuild unless the framing setting changes.

### Optional highlight protection and colour noise reduction

On M42 the Trapezium stars showed broken pink and cyan edges after recombination. In a 128 × 128 patch starting at (614, 1680) in the stretched TIFF, 8,229 pixels reached 65,535 in at least one channel. The denoised linear input had no full-scale pixels in that patch. Setting `[stretch] highlights = 0.55` brought the count to zero. After running star separation and finishing again, the jagged edges disappeared. Strength 1 also avoided clipping but dimmed more of the surrounding nebula. These settings do not restore the original colour ratios of already clipped input data.

The optional `[finish] chroma` filter averages red minus green and blue minus green in a 9 × 9 neighbourhood. Differences in brightness and colour reduce the weight across edges. The correction keeps the weighted display luma fixed. In the four trial exports the largest luma change from this filter alone after 16-bit rounding was less than one code value.

| Field | Chroma | Patch origin in final TIFF | Fine red–blue variation before → after |
| --- | ---: | --- | ---: |
| M31 | 0.60 | (330, 706) | 9.04 → 4.50 |
| M81 | 0.95 | (650, 970) | 5.97 → 1.50 |
| M110 | 0.95 | (895, 880) | 7.09 → 1.57 |
| M42, with highlights at 0.55 in both versions | 0.60 | (532, 1040) | 2.88 → 1.66 |

For each 96 × 96 patch on a 0–255 scale, subtract a Gaussian blur (sigma 1.5 pixels) from red minus blue. Report 1.4826 times the median absolute deviation of that residual. Real colour texture also contributes. These are local comparisons, not estimates of total image noise. Both controls default to zero. The original M42 stretch and all four original finishes reproduced their saved TIFFs byte for byte with the controls off.

## Beta 1 build 16 · Automatic galaxy processing

The original M81 plate solution had six Gaia matches at 2.12 pixels RMS. Retrying weak solutions on green and narrowing the matching catalogue produced 37 matches at 0.32 pixels RMS. The number of stars used for colour calibration rose from 65 to 1,021. All six bright reference stars checked by the sky overlay aligned. Colour stage version 3 rejects unrefined solutions and requires at least 15 matches within 1.5 pixels RMS.

New automatic imports of recognised IRCUT galaxies without star separation check for a residual single-channel gradient after background extraction. Only M81 triggered subtraction in this sample. The galaxy recipe also uses 0.9 sky denoising and 0.6 finish chroma. Existing projects keep their saved settings. Broad emission in one channel can resemble a cast, so check the saved background when faint colour matters.

I compared full-resolution automatic TIFFs with earlier imports of the same data. M81 and M110 used linear camera stacks. M31 and M42 used 36-light samples from multiple nights. The comparison used no star separation or manual edits.

| Target | Exposure | Red minus green spread | Fine colour variation | Mean absolute RGB change |
| --- | ---: | ---: | ---: | ---: |
| M81 | 35 min | 32.58 → 9.40 | 26.25 → 9.74 | 9.12 |
| M110 | 152 min | 6.98 → 7.24 | 13.89 → 4.32 | 4.70 |
| M31 | 15 min | 1.91 → 1.89 | 3.44 → 1.35 | 3.93 |
| M42 | 15 min 30 s | 1.85 → 1.85 | 1.52 → 1.52 | 0 |

Values use a 0–255 scale. Divide each image into eight columns and twelve rows. Skip the central six columns of the middle eight rows. For the 48 remaining tiles, take channel medians every third pixel along both axes. Spread is the difference between the 95th and 5th percentiles of tile red minus green. For fine variation, measure absolute changes in red minus green and blue minus green over four horizontal pixels at native resolution. Take the median within each tile, then across tiles. Both measures include real structure. Mean absolute change covers all pixels and channels.

M81 still shows some mottling. M110’s broad colour spread rose slightly despite less fine variation. Both raw stacks matched their earlier FITS files byte for byte, as did the final M42 TIFF.

## Darkroom for Mac · Beta 1

[Build 20](releases/macos-0.1.0-beta.1-build.20.md) brings the Rust pipeline to a SwiftUI workspace. Projects can span nights, preserve versions and recover edits. The app also imports existing images, offers local recommendations and supports optional agent access. See the [UI review](beta-ui-review.md) for tested workflows and limitations. Mac build numbers are independent of CLI versions.

## S50 colour and shallow mosaic edges

[Mac Beta 1, Build 21](releases/macos-0.1.0-beta.1-build.21.md) includes both changes below and keeps GraXpert 3.0.2 for noise reduction.

The S50 preset selects the ZWO Seestar S50 sensor and maps the LP and IRCUT filters. Older versions could read 250 mm from the header but silently use the default IMX585 sensor and UV/IR Block filter for an LP capture. Existing project settings are preserved. See [updating an S50 project](tuning.md#cameras).

On 100 ten-second Eagle lights, 86 frames survived selection. Automatic and explicitly configured S50 processing produced byte-identical colour-calibrated FITS files on the same background-corrected input. Both used 730 SPCC stars. Relative to the previous fallback, pooled R/G increased 0.42% and B/G fell 1.57% for 504 isolated bright peaks measured in radius-five apertures with a local background from radii 8–10. This compares configurations on one field. It does not establish absolute colour accuracy.

The default [mosaic crop](configuration.md#stack) now checks exposure counts before background extraction. For Heart, 165 of 200 ten-second lights contributed. The 4,126 × 3,408 full FITS and the explicit `rotate` result matched the earlier files byte for byte. The automatic crop kept 71.0% of the wide rectangle, with at least nine samples per colour before rejection. Every retained RGB value matched the corresponding wide-stack value exactly, offset by 77 columns and 298 rows. The plate solution moved with the crop.

| Heart, CLI nebula look with stars kept | Wide | Automatic |
|---|---:|---:|
| Size after the 25° turn | 2,956 × 2,319 | 2,607 × 1,866 |
| Gaia matches / RMS in pixels | 16 / 0.88 | 173 / 0.33 |
| Corner variation after colour calibration, ×10⁻⁶ | 293.5 | 141.8 |
| Corner variation after denoising, ×10⁻⁶ | 199.3 | 73.8 |

For each 160 × 160 corner, take the median absolute deviation of the horizontal second difference of mean RGB and divide by 0.67449 × √6. Report the median of the four corners. These are different sky regions. The measurement includes real structure and describes how noisy the new borders look. The denoiser stayed at GraXpert 3.0.2, strength 0.60 and stride 192. Some edge noise remains.

The Mac import worker processed both sessions with its recommended Nebula recipe, including GHS and 0.6 chroma smoothing. The final Heart TIFF's median corner variation fell from 0.08975 to 0.06383 on a 0–1 scale (29%). In a separate trial, [sky strength](tuning.md#a-cleaner-sky-with-the-target-unchanged-sky_strength) of 0.9 brought it to 0.04094. This also affects faint detail away from the edges, so the default denoise settings stay unchanged.

Both sessions are [Markus Pössel’s Seestar observations](https://zenodo.org/records/17843622), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Darkroom stacked, cropped, background-corrected and colour-calibrated the exposures, then denoised, stretched and finished the comparison images.

## Mac Beta 1, Build 22

Fixed a vertical flip in early processing previews for images without a row-order tag. During setup, Darkroom now cleans up an interrupted helper’s partial model file. The interface explains the first denoising batch and tells users what to do when a night has no new frames.

The [Sonoma walkthrough](beta-ui-review.md#sonoma-1461-builds-21-and-22) used two nights of M42 exposures. On the first-night repeat, the four checked linear FITS files, finished TIFF and exported JPEG matched Build 21 byte for byte. See the [Build 22 test guide](releases/macos-0.1.0-beta.1-build.22.md).

## Mac Beta 1, Build 23

At custom zoom levels the editor now switches to a percentage menu when the full control would crowd the project name or status. Wide windows keep the zoom shortcuts. The [Sonoma checks](beta-ui-review.md#build-23-zoom-and-export) cover switching looks, comparing versions and exporting M42. Image processing is unchanged.

## Mac Beta 1, Build 24

[Build 23](https://github.com/tks98/darkroom/pull/58) brought the Mac app to main. Build 24 changes packaging only. The app now carries the Rust and ONNX Runtime notices and a source reference. The packager compares the notices with reviewed checksums before signing and after mounting the DMG. See the [Build 24 notes](releases/macos-0.1.0-beta.1-build.24.md).

## Windows preview 0.1.8

The Windows library can reopen completed photographs and resume interrupted imports after validating the saved configuration and exposure selection. An exclusive file handle prevents two workspace processes from writing the same project.

Windows CPU denoising now processes one tile per batch to reduce memory use. On a 12-frame M42 test the largest change was 2.99 × 10⁻⁸ or less in the linear FITS files and 2 levels in the finished 16-bit TIFF. Windows denoise records move from version 3 to 4. The GPU batch size and Mac processing are unchanged. See [performance](performance.md#windows-cpu-denoising-on-low-memory-systems).

## Windows Beta 1 · Build 9

[The first Windows beta](releases/windows-0.1.0-beta.1-build.9.md) uses a per-user MSI with third-party notices, a source reference and a check for the Microsoft Visual C++ x64 runtime. Both exports of the 12-frame M42 project matched the earlier DirectML preview byte for byte.

## Desktop Beta 1

[Desktop Beta 1](releases/README.md#combined-release) brings the existing Mac Build 24 and Windows Build 9 installers together. Neither binary changed. The [tutorials](../tutorials/) show the first photograph on each platform.

## Linux desktop preview

The [GTK preview](../linux/) uses the shared Rust workspace helper. On Ubuntu, M81 hit a 4.5 GiB job limit with eight CPU denoise tiles. A single tile completed the same saved colour image. Linux denoise records advance from version 3 to 4 because changing the batch can change rounding. The final M81 TIFF differed from the Mac reference by 0.040 levels on average on a 0–255 scale. That [comparison](releases/linux-engine-validation.md) includes all platform differences. The original Linux run produced no final TIFF for a batch-only comparison.

## Beta 2 source · stack algorithm 6

An isolated bright sample could return to an otherwise flat stack after sigma clipping converged. In a 64-frame test, both Metal upload paths returned 0.015625 for a red pixel whose accepted samples were all zero. They now return zero. CPU, GPU and Bayer drizzle use the same final thresholds for the pixel and rejection maps. An initially constant channel keeps all its samples.

The stack header now follows the registration reference, including canvas offset, crop and drizzle. In a 2× test the scale changed from 0.001 to 0.0005 degrees per pixel. A mixed-duration test rejected the first 90-second frame and recorded the remaining 150 seconds. The earliest retained timestamp supplies the start time when every retained light has a comparable timestamp.

Two full single-field runs used 1,178 of 1,467 M31 and 703 of 816 M42 exposures. All 33,013,449 RGB samples matched the previous build exactly at stack, background extraction and colour calibration. The FITS headers changed. Earlier stacks need one rebuild with the original drives connected.

Mosaics now require six distinct image stars at each of three refinement steps, a measured residual of at most 1.5 pixels RMS and a plausible final plate scale and skew. Rejections name the sub and reason in the log. Two nine-exposure samples taken across the same M31 and M42 sessions retained all 18 frames in mosaic mode. Mean fit residuals changed from 0.361 to 0.349 pixels on M31 and from 0.417 to 0.384 on M42. With cropping off, the M31 canvas lost one row at the top. M42 kept its dimensions. Comparing common canvas coordinates on a 0–1 scale, the mean absolute RGB changes were 0.000021 and 0.000149 respectively, with maxima of 0.054 and 0.130. These are changes in resampling on overlapping single-field observations. A sparse multi-pointing mosaic still needs field testing.

See [engine measurements](performance.md#beta-2-engine-measurements) for the memory and timing checks.

## Beta 2 source · stack algorithm 7

Some observations close to the clipping threshold changed sides on the GPU. Metal reproduced the [Windows Vulkan discrepancy](releases/beta2-desktop-checks.md#output-comparison) on M42. Keeping more RGB precision between kernels and computing the fractional shift separately from the canvas position fixed that example. The green sample changed from 0.02093971 to 0.02666182, compared with 0.02666193 on the CPU. Neither the CPU calculation nor Bayer drizzle changed. The first new stack in an older project needs the original exposures again. Opening and exporting finished images does not rebuild them.

On nine M42 exposures, the mean absolute change **between Metal builds** was 0.00000567 on the linear 0–1 scale, with a maximum of 0.02533. For M31 (15 of 16 retained) it was 0.00000272, with a maximum of 0.01333. The number of RGB channel samples with different low or high rejection counts **between Metal and CPU** fell from 27,380 to 235 for M42 and from 31,809 to 268 for M31. Counts alone cannot establish that the same exposures survived each cut.

The [performance checks](performance.md#gpu-rejection-precision) include full sessions. [Four real S50 mosaics](releases/mosaic-validation.md) also retained their framing and improved CPU agreement. Small differences remain, especially on feathered borders.

## Beta 3 source

[Desktop Beta 3](releases/desktop-beta.3.md) addresses [audit items A–I](beta-3-engineering-audit.md). See the [installer checks](releases/beta3-desktop-checks.md) for recovery previews, setup cancellation and safe exports.

- Mac retries failed primary saves before leaving. The window and application delegates protect pending versions, undo and redo. Backup-only failures still allow navigation.
- Standalone imports now record finish completion and both file hashes. The Mac checks the TIFF bytes it loads and preserves legacy TIFF-only access. Reusing a stage requires verified downstream pixels. A changed source TIFF also blocks rendering new finish edits against a different image.
- After exclusions the desktop and agent workflows rematch the master dark to retained lights, including prior nights. In a five-light fixture, removing three 25 °C lights changed the selected dark from 25 °C to 5 °C for the two remaining lights. A legacy checkpoint that would use a different master requires a fresh review.
- Stack algorithm 8 reads FITS D exponents and rejects invalid scaling. A synthetic ramp that previously collapsed to one level now retains all 256 and matches E notation. Old generated masters rebuild online with the new decoder. Prebuilt, user-supplied masters stay untouched.
- Stretch algorithm 4 uses a neutral midtone if the fit reaches an endpoint. On a normalized ramp with zero shadows the previous calculation gave 50% non-finite pixels. The corrected output is finite throughout. The ordinary background fit is unchanged.

**Upgrade impact.** Reconnect the original lights and raw calibration folders before reprocessing an older project. Older stack and intermediate records require a rebuild. Opening an existing finished photo does not require reprocessing.

**Real-image check.** On Apple M1 Max, replaying stretch and finish from the same saved denoised M31 and M42 inputs with stars kept gave byte-identical stretched FITS, TIFF and JPEG and both final exports versus Beta 2. The three additional M42 dual-stretch JPEGs also matched. This comparison covered the last two stages, without StarNet or a new raw stack.

### Beta 3 background calibration

Stretch algorithm 5 fits the linked midtone after subtracting the black point and dividing by the remaining range. This is the same coordinate used to apply the curve. On equal RGB ramps with floors of 0.10, 0.25 and 0.40, all three medians reach the requested 0.10 within 0.000005. The target is measured before saturation, highlight protection, blending and finishing.

The following replay used the same saved denoised inputs before and after this change, GHS and stars kept. M42 used the Nebula look with the standard 0.04 black point, without the separated-star overrides. Sky is median luminance over the original darkest 45% of pixels. Bright is mean luminance over the original brightest 0.1%. Both masks stayed fixed. Measurements use the 16-bit final TIFFs and Rec. 709 weights on the stored RGB values.

| Target | Sky before → after | Bright before → after |
| --- | --- | --- |
| M31 | 0.0880 → 0.0744 | 0.7940 → 0.7856 |
| M42 | 0.1458 → 0.1166 | 0.7658 → 0.7501 |
| M81 | 0.1333 → 0.0750 | 0.8652 → 0.7938 |
| M110 | 0.1220 → 0.0737 | 0.9494 → 0.9233 |

The new renderings have darker skies, particularly M81 and M110. No luminance sample reached 0 or 0.999 in these comparisons. Review the black point when reprocessing an older custom recipe. An M42 test retaining a 0.13 black point while keeping stars drove the dim sky close to black. Existing finished images and saved settings stay untouched. No StarNet output was used.

## Beta 4 development · Denoising on low-memory Macs

On a Mac with at most 8 GiB of detected physical memory, GraXpert 3.0.2 now runs one tile at a time. This applies to Core ML and its CPU fallback. Larger Macs retain batches of eight. The stack cache override does not select the denoise batch.

We replayed each colour-calibrated M31 and M42 image with both batch sizes on one M1 Max at stride 192. The maximum absolute change in linear sample values across the target and sky FITS was 1.49 × 10⁻⁸ on M31 and 2.98 × 10⁻⁸ on M42. All samples were finite. The outputs differ in rounding, so low-memory Macs use denoise algorithm version 5. Other Macs retain version 3. Existing exports stay intact. See the [Phase 5 checks](beta-4-audit.md#phase-5--storage-independent-calibration-and-recovery).

With the same stretch and finish settings and stars kept, the final 16-bit TIFFs differed by at most two levels out of 65,535. On M31 0.116% of channel samples changed, and on M42 0.198% changed. Decoding the final JPEGs gave maximum changes of four and five levels out of 255 respectively, with fewer than 0.023% of channel samples changed in either field.

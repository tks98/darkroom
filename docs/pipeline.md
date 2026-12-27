# How it works

The Mac app, Windows app and CLI share the Rust processing engine. On the [Mac processing screen](../macos/README.md#process-the-exposures), the checklist marks the current stage and the preview shows the latest available image. This page describes processing from raw exposures. [Photograph imports](../macos/README.md#import-a-photograph) can start later in the pipeline. It runs seven stages, plus an optional deconvolution stage that is off by default. Each stage reads the file of the previous stage from the work directory and writes its own file. You can thus run any stage again without the stages before it. Each stage writes its log to `<work>/logs/<stage>.log`.

| Stage | What runs | Reads | Writes |
|---|---|---|---|
| `stack` | native: calibrate, debayer, register, reject, stack. On the GPU (`wgpu`) or the CPU | subs, calibration masters | `stack.fit` |
| `bge` | GraXpert's background model, run with ONNX Runtime | `stack.fit` | `bge.fits`, `bge_background.fits` |
| `color` | native: plate solve and SPCC, from a local Gaia DR3 XP catalogue and Siril's SPCC database | `bge.fits` | `spcc.fit` |
| `denoise` | GraXpert's denoise model, run with ONNX Runtime | `spcc.fit` | `denoised.fits` |
| `deconv` (optional, off by default) | GraXpert's deconvolution model, run with ONNX Runtime | `denoised.fits` | `deconvolved.fits` |
| `stretch` | native: asinh or GHS, then autostretch and saturation | `denoised.fits` (`deconvolved.fits` when `deconv` is on) | `stretched.fit`, `stretched.tif`, `stretched.jpg` |
| `starnet` | StarNet2, an external program that you install | `stretched.tif` | `starless.tif` |
| `finish` | native: enhance, shrink stars, recombine, crop | `stretched.tif`, `starless.tif` | `final.tif`, `final.jpg` |

![The stages in order, with the file each one passes to the next](images/diagrams/pipeline_stages.png)

No stage needs Python, Siril or the GraXpert program. The AI models and the SPCC database are downloaded once with `darkroom fetch-models`. StarNet is the only external program, and `darkroom get-starnet` installs it after you accept its licence.

Each section ends with what to check before you run the next stage. The images in this page come from the Rust version, on three nights of M31 from a Seestar S30 Pro (1,467 subs of 30 seconds). The numbers in the text come from earlier runs of the Python version on the first night alone, 404 subs (see [history](history.md)).

## stack

`stack` reads the selected subs. They are the FITS files that match the camera's `sub_glob`, or every FITS file in the folder when none matches. It never writes into the subs folder. For each sub it does these steps:

1. It subtracts the master dark, divides by the master flat, and fixes the hot and cold pixels that the dark shows. A master bias takes the place of the dark when there is no dark.
2. It converts the colour-filter data to RGB (RCD debayering). With `drizzle = 2` it skips this step. The stack then puts each raw pixel of each colour onto a grid with twice the resolution (see [drizzle](configuration.md#stack)).
3. It detects the stars and measures their sharpness and roundness.

It then registers the frames against the best reference frame, with a triangle match of the star patterns and a refinement of the fit. `keep_fwhm` and `keep_round` (90% by default) keep the sharpest and roundest frames. It warps each kept frame with a bicubic filter, normalises each channel to the reference, and stacks with winsorized sigma rejection (3 sigma). It weights each frame by its sharpness. The result is a 32-bit file.

![The steps of stack, from calibration to the sigma-clipped mean](images/diagrams/stack_steps.png)

darkroom does not write the calibrated frames to the work folder. It budgets a quarter of physical memory for them, capped at 16 GB (change this with `DARKROOM_STACK_RAM_GB`). Above that, it writes no file: the stacking pass reads the kept subs again and calibrates them as it goes. Both passes work on 32 rows of a sub at a time, so the data stays in the CPU cache. `DARKROOM_STACK_OVERFLOW=tempfile` instead writes the frames over the budget to a temporary file next to the output. That was faster on a Mac until 10 December 2026, and is now slower on both machines (see [performance](performance.md#frames-over-the-ram-budget)). The GPU stacks the image in strips, so it never needs all frames at once. `--cpu` (or `[stack] cpu = true`) uses the CPU instead.

The optional [`stack --maps`](tuning.md#coverage-and-rejection-maps) output records accepted frames, both rejection counts and the effective number of frames per pixel and colour. Later stages read only the stack.

With [`crop_coverage`](tuning.md#crop-by-measured-coverage) enabled, the stacker measures the weakest colour at every pixel as it reads the strips. It crops the normalised canvas in place and shifts the FITS reference pixel. This works without saving diagnostic files.

In Beta 2, the stack inherits sky coordinates from the registration reference. Darkroom adjusts the reference pixel for the canvas offset and crop, and the angular scale for drizzle. It drops incomplete or unsupported solutions. A later colour solve can supply a new solution. `LIVETIME` sums the retained exposures when every duration is known. Mixed durations have no common `EXPTIME`. When every retained exposure has a standard FITS timestamp, `DATE-OBS` gives the earliest start.

### What to check after stack

With calibration frames, check the masters before or after the first `stack`:

- The output of `stack` says how many frames went into each master. darkroom should stack every frame of each folder.
- Open `masters/master_flat.fit` with a strong stretch. It should show the vignetting (darker towards the corners) and perhaps dark rings from dust ("dust donuts").
- If the flat shows stars or gradients from a light source, or is brightest at an edge, the flats are bad.

Then check the stack:

- `logs/stack.log` gives how many frames were registered and kept. If the stack lost more than about 20% of the frames, find the cause, for example cloud, wind or trailing.
- Stars should be round all the way into the corners.
- If the camera made its own stack of the same session, compare the two. darkroom's stack should be at least as good.
- With flats, the corners should be about as bright as the middle, and the dust donuts should be gone. Over-corrected flats leave bright rings and bright corners.
- On a [mosaic](usage.md#mosaics), examine `stack_full.fit` for seams: tiles of different brightness or colour, or steps along frame edges. Also make sure that the crop does not cut the target.

## bge

GraXpert's AI background extraction model (version 1.0.1) models the sky glow, and darkroom subtracts it. darkroom runs the model itself with ONNX Runtime, with CoreML on macOS, DirectML on Windows, CUDA if you built with `--features cuda`, and the CPU otherwise. `--cpu` forces the CPU.

![Three panels of M31. "stack": the galaxy on a sky that is slightly brighter toward the lower right. "background model": a smooth grey gradient, dark at the upper left and light at the lower right, with its contrast exaggerated so it can be seen. "after bge": the same galaxy on an even sky.](images/m31_bge.jpg)

The model should be a smooth gradient. If it shows the outline of the target, it also removed real signal. In that case, raise `[bge] smoothing`.

### What to check after bge

- The sky should be even. Sky levels measured in a coarse grid away from the target should agree within a few percent.
- `bge_background.fits` should be a smooth gradient with no trace of the target.

## color

`color` plate-solves the image with a native solver, to find exactly which stars are in it. It matches them against the Gaia DR3 catalogue of star spectra (the XP spectra) that darkroom keeps on your disk. It then calibrates the colour against the measured spectra of those stars. This is spectrophotometric colour calibration (SPCC). It uses the sensor and filter curves from Siril's SPCC database, which `darkroom fetch-models` downloads. The sensor and filter come from the config.

The catalogue is fetched once for each part of the sky, from Siril's public mirrors, and stored in the cache. A Seestar field takes about 15 MB. After that, `color` works offline for that field. `darkroom catalog fetch` gets a field in advance (see [working offline](usage.md#working-offline)).

### What to check after color

Read the SPCC lines in `logs/color.log`. They give how many stars darkroom used and warn when the fit is imprecise. Through the Seestar's dual-band LP filter an imprecise-fit warning is expected. It appeared every time on the Rosette mosaic and on the Orion's Belt mosaic (around Alnilam, with the Flame and Horsehead nebulae), in the earlier Python version. The plate-solve result (pixel scale, field centre) should match the camera.

## denoise

This stage runs GraXpert's AI denoise model (version 3.0.2) on the linear image, with ONNX Runtime. darkroom reimplements GraXpert's tiling and blending around the model. A GPU run is much faster than a CPU run. `--cpu` forces the CPU.

In Beta 2, setting both strengths to zero skips model loading and inference. Darkroom still checks the input and writes the linear image clipped to the usual 0–1 range. A positive sky strength still needs a prediction even if the target strength is zero. An eligible strength-only rerun checks the saved prediction before trying to fetch the model.

### What to check after denoise

Compare a 1:1 crop before and after. At the default strength, the noise should drop by about half. Faint structure should not look like plastic. If denoise removes detail, lower `[denoise] strength`.

## deconv

This stage is optional and off by default (`[deconv] strength = 0`). When it is off, darkroom skips it, `stretch` reads `denoised.fits`, and nothing changes. When it is on, it runs GraXpert's object deconvolution AI model (version 1.0.1) on the denoised linear image. `stretch` then reads `deconvolved.fits` instead.

As with denoise, darkroom runs the model itself with ONNX Runtime. The model is GraXpert's (CC BY-NC-SA 4.0) and is not part of darkroom. Download it with `darkroom fetch-models --deconv`. darkroom checks the size and SHA-256 of the file before it uses it.

The model needs the size of the stars. The default, `[deconv] psf = "auto"`, measures it from `denoised.fits`. It fits a Gaussian to a few hundred isolated, unsaturated stars and takes the sigma-clipped median FWHM. To override the measurement, give a number instead.

In a trial on M31 with the earlier Python version, strength 0.5 with a PSF of 3.2 pixels made the dust lanes near the core slightly crisper. It also made the stars slightly tighter, with no visible artefacts. Too much strength shows as dark rings around bright stars and a crunchy, grainy sky. See [what to check after deconv](#what-to-check-after-deconv).

### What to check after deconv

1. Read the measured star FWHM in `logs/deconv.log` (`psf auto: ...`). For a Seestar, 2 to 4 pixels is normal.
2. Give `denoised.fits` and `deconvolved.fits` the same quick stretch.
3. Compare 1:1 crops of a bright star, the brightest part of the target and a patch of sky.

Fine structure should become slightly crisper and stars slightly tighter. Dark rings around bright stars, a crunchy, grainy sky or noise that became worms mean too much strength. In that case, lower `[deconv] strength`, or set it to 0 to disable the stage.

## stretch

`stretch` applies an `asinh` stretch, which brightens faint parts and keeps star colour. It then applies a linked autostretch and a little HSL saturation. This stage turns the linear data into an image that you can look at. It runs natively, with no other program.

With `[stretch] method = "ghs"`, a generalised hyperbolic stretch replaces the `asinh` step. That stretch centres on the sky level that darkroom measures from the linear image. `[stretch] balance` can multiply R, G and B before either stretch, as a cosmetic shift on top of SPCC. See [configuration](configuration.md#stretch).

With `[denoise] sky_strength` set, `denoise` also writes `denoised_sky.fits` at that strength. When `deconv` is on, it also writes `deconvolved_sky.fits`. This stage then measures the stretch curve on the normal version, applies that same curve to both, and blends them through a brightness mask. The target comes from the normal version and the sky from the stronger one. See [tuning](tuning.md#a-cleaner-sky-with-the-target-unchanged-sky_strength).

Optional `[stretch] highlights` uses the peak channel from the linear input to keep bright regions distinct after saturation. It scales all three output channels together. With two denoise strengths it acts on both versions before the brightness mask is made.

### What to check after stretch

- The sky should be dark grey, not black. The brightest core should not be pure white.
- A flat, washed-out target means that the `asinh` factor is too high. A blown core means that the autostretch is too aggressive.
- If a galaxy core is white with no dust lanes inside it, try `[stretch] method = "ghs"`.
- If `[stretch] balance` is not `1,1,1`, check the sky and the outer disk for a colour cast (teal, purple).
- With `[denoise] sky_strength` set, white in `stretched_mask.jpg` should cover the target and the bright stars. Check for a seam at 1:1.

## starnet

StarNet splits the stretched image into a starless image. StarNet is the one external program in darkroom, because its licence does not allow darkroom to include it. `darkroom get-starnet` installs StarNet2 after you accept the licence. darkroom can also run the older StarNet v2.0.2 if you point it at that folder. The two versions gave the same M31 result to within 0.01 of an 8-bit level in the earlier Python version. A change of version reruns this stage and `finish`. darkroom calculates the star layer later, as the difference. With `[finish] stars = "keep"` (the cluster look), darkroom skips this stage.

### What to check after starnet

Open `starless.tif`. Look for blotches or holes where bright stars were. Also look for real detail, such as star clouds or small galaxies, that StarNet removed with the stars.

## finish

With stars removed, `finish` works on two layers:

- The starless layer gets an optional HDR compression of its bright regions (`hdr`). Then it gets a black point (with an optional soft knee, `black_knee`), a midtone lift and saturation. `core` compresses its brightest part. Inside the target only, it then gets a yellow and blue contrast push and sharpening.
- A gamma curve shrinks the star layer.

`finish` combines the two layers with a screen blend, makes the sky neutral, and crops the result. When `blue_shift` and `core_white` are on, they then turn purple hues toward blue and remove colour from the brightest areas. `green`, when on, then takes out a green cast. Finally, optional `chroma` smooths colour differences across nearby pixels of similar brightness and colour while preserving display luma. It also works with `stars = "keep"`. [Configuration](configuration.md#finish) covers each setting with examples.

darkroom measures the sky colour as the median of every pixel outside the target. An earlier version measured only the darker half of those pixels. That method is biased toward whichever colour channel is noisiest. On M13 it added a blue cast to a sky that was already neutral. See [history](history.md#phase-5-a-second-target).

### What to check after finish

Examine the core, each corner, the edge of the target and any companion objects at full size:

- The sky should be neutral and even. Measure it as the median of all the pixels in a sky patch, not of the darkest pixels only.
- Nothing should be clipped.
- Stars should be smaller, and faint stars should still be there. If faint stars vanished, the star reduction is too strong.
- The colour should be plausible for the object, with no colour fringe where the galaxy mask ends.
- A large bright region (a nebula's centre) should show structure, not one flat shade. If it is flat, and the linear stack is not clipped there, try `[finish] hdr` at 0.3 to 0.5. See [tuning](tuning.md#a-bright-core-with-no-structure-hdr).
- A darker sky should fade into the target without a hazy zone or step around it. With a high `black`, add `black_knee`.

## Without StarNet

`darkroom star-reduce IN OUT` is a fallback that does not need StarNet. It makes a soft mask of star-sized bright spots and shrinks them with a minimum filter. It works on a stretched FITS file. Its `--k` flag (default 2.3) sets how far above the local background (a top-hat median) a spot must be to count as a star. It is weaker than the StarNet path, because it cannot separate stars that sit on top of the galaxy.

## Final-file checks

In Beta 2, a successful finish records the byte length and SHA-256 of both `final.jpg` and `final.tif` in `logs/finish.params.json`. Before replacing either file, the stage marks the record incomplete. If processing stops between the two writes, Darkroom rejects the mixed pair. The pipeline checks the pair before skipping finish. The Windows and Linux clients use the same Rust check before opening or exporting a finished project. The project library can list a saved session without reading every full-size TIFF.

For older projects and copies without a record, the helper decodes both files and checks that their dimensions match. This detects incomplete files but cannot prove which run produced two otherwise valid images. Keep the record with the project when copying it.

If verification fails, keep any independent edits and exports in a separate folder. Restore the original pair from backup or, with the [CLI](install.md#download-a-release) built from the same source and the required intermediate images available, run `darkroom finish --work PROJECT`. This replaces the two final files. Reopen the project and export to a new destination.

### Beta 3 source safeguards

For standalone linear FITS or TIFF, use values normalized to the detector range. The importer rejects likely detector counts when more than half the RGB samples have absolute value above 1. This is a guard against incompatible units, not automatic normalization. Display imports require every sample in 0–1. FITS numeric cards accept E and D exponents. A present but invalid BSCALE or BZERO stops the import.

The pipeline verifies size and SHA-256 of every intermediate consumed by another stage, including both sky and target branches. Missing fingerprints cause one rebuild from that stage. A mismatch regenerates the affected stage and its descendants. Extra diagnostic JPEGs and the background map retain existence and timestamp checks. Keep the stage records with a copied project. Standalone imports now use the same finish transaction, and the Mac checks the recorded TIFF against the bytes it displays. The editor checks the recorded sources before recomputing finish edits.

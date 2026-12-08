# How it works

darkroom runs seven stages, plus an optional deconvolution stage that is off by default. Each stage reads the file of the previous stage from the work directory and writes its own file. You can thus run any stage again without the stages before it. The external tools write their logs to `<work>/logs/`. Siril always runs on a temporary copy of its settings, so darkroom's scripts never change your Siril preferences.

| Stage | Tool | Reads | Writes |
|---|---|---|---|
| `stack` | Siril | subs, calibration masters | `stack.fit` |
| `bge` | GraXpert | `stack.fit` | `bge.fits`, `bge_background.fits` |
| `color` | Siril | `bge.fits` | `spcc.fit` |
| `denoise` | GraXpert's model, run with onnxruntime | `spcc.fit` | `denoised.fits` |
| `deconv` (optional, off by default) | GraXpert's model, run with onnxruntime | `denoised.fits` | `deconvolved.fits` |
| `stretch` | Siril | `denoised.fits` (`deconvolved.fits` when `deconv` is on) | `stretched.fit`, `stretched.tif`, `stretched.jpg` |
| `starnet` | StarNet2 | `stretched.tif` | `starless.tif` |
| `finish` | Python | `stretched.tif`, `starless.tif` | `final.tif`, `final.jpg` |

The numbers below come from the M31 run: 404 subs of 30 seconds from a Seestar S30 Pro, on an Apple Silicon Mac.

## stack

darkroom links the selected subs into `<work>/process/subs`. The selected subs are the FITS files that match the camera's `sub_glob`. Siril works from that folder, so it stacks exactly those files and never writes into the subs folder. Siril subtracts the master dark and fixes the hot and cold pixels found in the dark. It then converts the colour-filter data to RGB. Next, it registers the frames in two passes, and the first pass picks the best reference frame. It keeps the best 90% by star sharpness and the best 90% by star roundness. It stacks with winsorized sigma rejection and weights each frame by its sharpness.

For M31, 2 frames failed registration. The stack kept 346 of 404 frames, 2 h 53 min in all. The stack took about 3 minutes. The calibrated and registered frames in `process/` used 31 GB.

## bge

GraXpert's AI background extraction models the sky glow and subtracts it.

![Three panels of M31. "stack": the galaxy on a sky that is slightly brighter toward the lower right. "background model": a smooth grey gradient, dark at the upper left and light at the lower right, with its contrast exaggerated so it can be seen. "after bge": the same galaxy on an even sky.](images/m31_bge.jpg)

The model should be a smooth gradient. If it shows the outline of the target, it also removed real signal. In that case, raise `[bge] smoothing`. After this stage, the M31 sky was even to within a fraction of the noise across the frame.

## color

Siril plate-solves the image to find exactly which stars are in it. It then calibrates the colour against the measured spectra of those stars from the Gaia DR3 catalogue. This is spectrophotometric colour calibration (SPCC). It uses the sensor and filter profiles from the config.

For M31 the solve gave 3.68 arcseconds per pixel, and SPCC used 1,891 stars. Siril flagged the blue-channel fit as imprecise. The `color` log shows this flag.

Siril downloads its star lists from VizieR. When VizieR is unreachable, this stage fetches the list from ESA's Gaia archive instead and retries. See [the catalogue server](troubleshooting.md#plate-solving-fails-because-the-catalogue-server-is-down).

SPCC reads its star spectra from a local copy. This stage fetches that copy once for each part of the sky, from the same servers that Siril uses. Siril then reads the copy offline. For M31 that was 597 sky pixels and about 15 MB. See [`spcc_local`](configuration.md#spccs-star-spectra-spcc_local).

## denoise

This stage runs GraXpert's AI denoise model (version 3.0.2) on the linear image, through onnxruntime on the Apple GPU. GraXpert's own GPU path fails on macOS 27 ([details](troubleshooting.md#graxperts-gpu-denoise-fails-on-macos)). darkroom therefore reimplements GraXpert's tiling and blending around the same model.

For M31 it took 23 seconds, against about 5 minutes on the CPU. It halved the pixel noise: the robust sigma of neighbouring-pixel differences went from 0.000100 to 0.000048. The output matches GraXpert's own CPU result to within 1e-5, apart from a constant offset that GraXpert adds and the stretch removes.

## deconv

This stage is optional and off by default (`[deconv] strength = 0`). When it is off, darkroom skips it, `stretch` reads `denoised.fits`, and nothing changes. When it is on, it runs GraXpert's object deconvolution AI model (version 1.0.1) on the denoised linear image. `stretch` then reads `deconvolved.fits` instead.

As with denoise, darkroom runs the model itself through onnxruntime on the GPU. It uses the same 512-pixel tiles and normalisation as GraXpert 3.1. The model is GraXpert's (CC BY-NC-SA 4.0) and is not part of darkroom. The first time, `darkroom deconv` asks GraXpert to download it. You can also run `darkroom fetch-models --deconv`. darkroom checks the size and SHA-256 of the file before it uses it.

The model needs the size of the stars. The default, `[deconv] psf = "auto"`, measures it from `denoised.fits`. It fits a Gaussian to a few hundred isolated, unsaturated stars and takes the sigma-clipped median FWHM. On M31 that gave 2.50 pixels from 252 stars in about a second. Siril's `findstar` on the green channel of the same file gives a median of 2.59. To override the measurement, give a number instead.

In a trial on M31, strength 0.5 with a PSF of 3.2 pixels made the dust lanes near the core slightly crisper. It also made the stars slightly tighter, with no visible artefacts. The stage took about 20 to 25 seconds for 36 tiles on the Apple GPU. Too much strength shows as dark rings around bright stars and a crunchy, grainy sky. See the [checkpoint](../skill/SKILL.md) in the skill.

## stretch

Siril applies an arcsinh stretch, which brightens faint parts and keeps star colour. It then applies a linked autostretch and a little saturation. This stage turns the linear data into an image that you can look at.

With `[stretch] method = "ghs"`, Siril's generalised hyperbolic stretch replaces the arcsinh step. That stretch centres on the sky level that darkroom measures from the linear image. `[stretch] balance` can multiply R, G and B before either stretch, as a cosmetic shift on top of SPCC. See [configuration](configuration.md#stretch).

With `[denoise] sky_strength` set, `denoise` also writes `denoised_sky.fits` at that strength. When `deconv` is on, it also writes `deconvolved_sky.fits`. This stage then stretches both versions with the same settings and blends them through a brightness mask. The target comes from the normal version and the sky from the stronger one. See [configuration](configuration.md#a-cleaner-sky-with-the-target-unchanged-sky_strength).

## starnet

StarNet splits the stretched image into a starless image. darkroom runs StarNet2 2.6, which `darkroom get-starnet` installs. It can also run the older StarNet v2.0.2 if you point it at that folder. The two versions gave the same M31 result to within 0.01 of an 8-bit level. A change of version reruns this stage and `finish`. darkroom calculates the star layer later, as the difference. With `[finish] stars = "keep"` (the cluster look), darkroom skips this stage.

## finish

With stars removed, `finish` works on two layers:

- The starless layer gets a black point, a midtone lift and saturation. Inside the target only, it then gets a yellow and blue contrast push and sharpening.
- A gamma curve shrinks the star layer.

`finish` combines the two layers with a screen blend, makes the sky neutral, and crops the result. When `blue_shift` and `core_white` are on, they then turn purple hues toward blue and remove colour from the brightest areas. [Configuration](configuration.md#finish) covers each setting with examples.

darkroom measures the sky colour as the median of every pixel outside the target. An earlier version measured only the darker half of those pixels. That method is biased toward whichever colour channel is noisiest. On M13 it added a blue cast to a sky that was already neutral. See [history](history.md#phase-5-a-second-target).

## Without StarNet

`darkroom star-reduce IN OUT` is a fallback that does not need StarNet. It makes a soft mask of star-sized bright spots and shrinks them with a minimum filter. It works on a stretched FITS file. It is weaker than the StarNet path, because it cannot separate stars that sit on top of the galaxy.

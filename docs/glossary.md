# Glossary

Terms that the darkroom docs use, in alphabetical order. Where darkroom has a setting or a page about a term, the entry links to it.

### Arcsinh stretch

A stretch that uses the inverse hyperbolic sine curve. It brightens faint parts strongly and bright parts less, and it keeps the colour ratios of stars. darkroom's default stretch is `asinh` (see [stretch](pipeline.md#stretch) and [`[stretch]`](configuration.md#stretch)).

### Autostretch

A stretch that darkroom calculates from the image itself. It sets the black point from the sky noise and moves the sky to a target brightness. The `stretch` stage applies it after the arcsinh or GHS step.

### Background extraction

The removal of a gradient from the image. A gradient is a slow change in sky brightness across the frame, from light pollution, the Moon or twilight. The [`bge`](pipeline.md#bge) stage uses GraXpert's AI model to calculate the background and subtract it. `[bge] smoothing` controls how smooth that model is.

### Bayer pattern

The grid of red, green and blue filters over the pixels of a colour sensor. Each 2×2 block has one red, two green and one blue filter. The name, such as `RGGB` or `GRBG`, gives their order. Also called a colour filter array (CFA). Each camera preset records its pattern (see [cameras](tuning.md#cameras)).

### Bias frame

An exposure as short as the camera allows, taken with no light. It records the fixed offset and pattern of the sensor readout. darkroom uses a master bias to calibrate the flats, and the lights when there is no dark (see [calibration frames](usage.md#calibration-frames)).

### Bortle scale

A scale of night-sky darkness from 1 (the darkest sites) to 9 (an inner-city sky). The gallery images come from a Bortle 6 suburban site.

### CFA

Colour filter array. See [Bayer pattern](#bayer-pattern).

### Dark library

A folder of master darks for different exposures, gains and temperatures. With `--dark-library` (or `dark = "auto"`), darkroom picks the master dark that best matches the subs. The library layout is the Seestar's (see [picking a master dark](configuration.md#picking-a-master-dark)).

### Debayer

The conversion of raw colour-sensor data to a full RGB image. Each pixel records only one colour, so the other two are calculated from its neighbours. darkroom does this in the [`stack`](pipeline.md#stack) stage, before registration, with a two-pass RCD method.

### Deconvolution

A process that partly reverses the blur of the optics and the atmosphere. It needs the PSF of the image. The optional [`deconv`](pipeline.md#deconv) stage uses GraXpert's object deconvolution model and is off until `[deconv] strength` is above 0.

### Denoise

The reduction of random noise in the image. The [`denoise`](pipeline.md#denoise) stage runs GraXpert's AI denoise model on the linear image. `[denoise] strength` sets how strongly, and `sky_strength` can denoise the sky more than the target (see [`sky_strength`](tuning.md#a-cleaner-sky-with-the-target-unchanged-sky_strength)).

### Flat

An evenly lit exposure through the same optics as the lights. It records vignetting and the shadows of dust. darkroom divides the lights by a master flat (see [calibration frames](usage.md#calibration-frames)).

### Framing

What the `stack` stage keeps when the frames do not line up exactly. `min` keeps only the area that every frame covers. `coverage` lets up to three frames cover only part of the crop while at least 95% cover all of it. `cog` keeps a full sensor frame at the average position, and `max` keeps the bounding box of all frames. `[stack] framing` sets it (see [framing](tuning.md#framing)).

### FWHM

Full width at half maximum: the width of a star's profile at half its peak brightness, in pixels or arcseconds. A smaller FWHM means sharper stars. `[stack] keep_fwhm` keeps the sharpest frames by this measure, and `[deconv] psf` takes a FWHM.

### Gaia DR3

The third data release of the European Space Agency's Gaia mission. It gives positions for more than a billion stars, and low-resolution spectra for about 220 million of them. darkroom uses it for plate solving and for SPCC.

### GHS

Generalised hyperbolic stretch. Its parameters let you place the strongest part of the stretch at one brightness level. darkroom uses it with `[stretch] method = "ghs"` (see [stretch](pipeline.md#stretch) and [comparing variants](tuning.md#comparing-variants)).

### Gradient

A slow change in sky brightness across the frame. See [background extraction](#background-extraction).

### Guided filter

An edge-preserving blur (He, Sun and Tang). It smooths within a region but follows strong edges, so a base layer made with it leaves no halo where a bright region ends. `[finish] hdr` uses it (see [`hdr`](tuning.md#a-bright-core-with-no-structure-hdr)).

### HDR compression

High-dynamic-range compression. It lowers the large-scale brightness of a bright region and keeps or strengthens the detail inside it. A nebula's centre then shows structure, not one flat shade. darkroom does this with `[finish] hdr`. The other method is to take short exposures for the brightest part.

### HEALPix

A way to divide the sky into pixels of equal area, at several levels of detail. Siril publishes its Gaia spectra catalogue by HEALPix pixel. darkroom's local copy of those spectra holds only the pixels that it has fetched.

### Integration time

The total exposure time of the subs in a stack. The Mac [review screen](../macos/README.md#check-the-selection) sums the selected exposures. The finished image counts only those used. Elapsed time measures how long processing has run. 404 subs of 30 s, for example, are 3 h 22 min. The SNR grows with the square root of the integration time.

### Light

An exposure of the target, as opposed to a calibration frame. See [sub](#sub).

### Linear image

An image whose pixel values are in proportion to the light that the sensor collected. Linear images look almost black on a screen. The files from `stack.fit` to `denoised.fits` (and `deconvolved.fits`) are linear. A stretched image has had a curve applied to make faint parts visible. The files from `stretched.tif` onwards are stretched.

### Look

In the Mac editor, a [look](../macos/README.md#choose-a-look) changes the finish after processing. Natural, Balanced, Dramatic, Soft glow and Vivid are reversible.

Before stacking, the Mac **Processing preset** sets up the recipe. The CLI uses `init --look NAME` or `[target] look` to choose `galaxy`, `cluster` or `nebula`. These [presets](tuning.md#looks) set stretch, finish and the SPCC white reference.

### Magnitudes per square arcsecond

A unit of sky brightness. See [SQM](#sqm).

### Master dark

An average of many dark frames, taken with the lens covered at the exposure, gain and temperature of the lights. It records the sensor's thermal signal and its hot pixels. When you give one, darkroom subtracts it from every sub (see [when the dark does not match](troubleshooting.md#the-master-dark-does-not-match-the-subs)).

### Mosaic

A set of subs taken at many pointings to cover a field larger than the sensor. darkroom plate-solves every frame of a mosaic and stacks them onto one canvas (see [mosaics](usage.md#mosaics)).

### Oklab

A colour space in which lightness and hue can change separately. `[finish] blue_shift` and `core_white` work in Oklab (see [colour and sharpening](tuning.md#colour-and-sharpening)).

### One-shot colour (OSC)

A camera with a Bayer filter on its sensor, so that one exposure records all three colours. The Seestar is an OSC camera. darkroom does not support mono or LRGB data.

### Plate solve

The match of the star pattern in an image against a star catalogue. It gives the exact sky position, pixel scale and rotation of the image. The [`color`](pipeline.md#color) stage plate-solves before SPCC, against a local copy of Gaia DR3 (see [the star catalogue](troubleshooting.md#color-cannot-get-the-star-catalogue)).

### PSF

Point spread function: the shape into which the optics and the atmosphere spread the light of a point source, such as a star. Deconvolution needs it. `[deconv] psf` gives its FWHM, or measures it from the image with `"auto"` (see [deconv](pipeline.md#deconv)).

### Project

In the Mac app, the folder holding the recipe and processing results. [Edit history](../macos/README.md#edit-history-and-recovery-in-beta-1) lives separately on this Mac. Keep the original exposures connected if you plan to add nights.

### Registration

The alignment of all subs to one reference frame before they are stacked. darkroom registers in the [`stack`](pipeline.md#stack) stage, against the best reference frame. A mosaic uses a plate solve of each frame instead.

### Revision

A fresh stack created by [adding observations](../macos/README.md#living-projects) to a Mac project. The earlier revision and its edits stay available.

### SCNR

Subtractive chromatic noise reduction. It removes green that is above the mean of red and blue. One-shot-colour cameras often leave a green cast, and SCNR removes it. darkroom does it with `[finish] green`.

### SNR

Signal-to-noise ratio: the signal of the target divided by the noise. A higher SNR gives a smoother image. The [gallery](gallery.md) measures it as the median above the sky divided by the pixel-to-pixel noise.

### Soft knee

A black point that compresses the values just below it toward black instead of cutting them. A hard black point near the sky level leaves a hazy zone with an edge around a galaxy. darkroom uses `[finish] black_knee` (see [configuration](configuration.md#finish)).

### SPCC

Spectrophotometric colour calibration. It compares the colours of the stars in the image with their Gaia DR3 spectra, through the sensor and filter curves from Siril's SPCC database. The [`color`](pipeline.md#color) stage runs it. `[color] sensor`, `filter` and `whiteref` control it (see [`[color]`](configuration.md#color)).

### SQM

Sky Quality Meter, a handheld meter of sky brightness. It reads in magnitudes per square arcsecond (mag/arcsec²), and a higher number means a darker sky. The value of about 19.3 for the gallery site comes from a light-pollution atlas.

### Stack

The combination of many registered subs into one image. Random noise partly cancels, so the stack has a much higher SNR than one sub. darkroom's [`stack`](pipeline.md#stack) stage writes `stack.fit`.

### Star layer

The stars alone, without the target. darkroom calculates it as the stretched image minus the starless image. `finish` shrinks it and adds it to the starless image with a screen blend (see [shrinking stars](tuning.md#shrinking-stars)).

### Starless image

The stretched image with the stars removed, written by the `starnet` stage as `starless.tif`. `finish` enhances the target on this layer.

### StarNet

Third-party software that removes stars from an image with a neural network. darkroom runs StarNet2 in the [`starnet`](pipeline.md#starnet) stage. `darkroom get-starnet` installs it only after you accept its licence (see [StarNet](install.md#starnet)).

### Stretched image

An image with a curve applied to make faint parts visible. See [linear image](#linear-image).

### Sub

One exposure of the target, short for sub-frame. Also called a light. A stack combines many subs. `--subs` and `[target] subs` name the folder that holds them.

### Version

A [named edit](../macos/README.md#save-different-versions) on one stack, including its crop. To save a separate photograph, export a JPEG or TIFF.

### WCS

World Coordinate System: FITS header keywords that map each pixel to a position on the sky. A plate solve writes them. `darkroom catalog fetch` takes a sky position and radius, and fetches the stars for that field.

### Work directory

The folder that holds one target's `darkroom.toml`, the output of every stage and the logs. You name it with `--work`. It also holds `masters/` (masters built from raw calibration frames).

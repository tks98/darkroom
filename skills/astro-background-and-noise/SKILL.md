---
name: astro-background-and-noise
description: Background extraction, sky darkness and noise reduction for deep-sky images, including how to avoid halos and hazy rings around galaxies after darkening the sky. Use when you set a black point, run background removal, denoise the sky and the target differently, or see haze, a dark ring or a grainy ring around a bright object.
---

# Background and noise for deep-sky images

This skill covers the sky: removing gradients, choosing how dark it ends up, and reducing noise without leaving rings around the target. To run darkroom itself, see [the darkroom skill](../../skill/SKILL.md). For the method of comparing variants, see [astro-tuning-method](../astro-tuning-method/SKILL.md). For diagnosing artefacts of unknown origin, see [astro-artifact-diagnosis](../astro-artifact-diagnosis/SKILL.md). For stretching and local contrast, see [astro-stretch-and-contrast](../astro-stretch-and-contrast/SKILL.md).

The measurements below come from one data set: M81 and M82 with a Seestar S30 Pro, 30 s subs, Bortle 6 sky, 211 subs (1 h 46 min). Values are 8-bit display levels (0 to 255) of the finished JPG. Treat them as one worked example, not as constants.

## Order of operations

Do the steps in this order. Each later step assumes the earlier ones are clean.

1. Background extraction (gradients, light pollution), then check the model (next section).
2. Colour calibration.
3. Deconvolution, if you use it, before any noise reduction ([RC Astro manual](https://rc-astro.com/noisexterminator-2-ai3-user-manual-pixinsight)).
4. A moderate denoise on the linear data. Moderate means the faint structure still looks like data at 1:1.
5. Stretch.
6. Star removal.
7. On the starless layer only: sky-only noise reduction, soft black point, local contrast.
8. Recombine the stars, smaller.

In darkroom the stages are `bge`, `color`, `denoise`, `deconv`, `stretch`, `starnet`, `finish`. darkroom runs GraXpert's deconvolution model after its denoise, which differs from the general advice in step 3; its deconvolution is off by default. Early-evening subs, taken while the target was low and the sky not fully dark, had a strong gradient. The background step has to remove it, so check the result.

## Check the background model near the target

A background model must contain only the sky. Samples or an AI model can treat the faint outer light of a galaxy as sky and subtract it. The result is a dark ring around the galaxy. Reports of this: an [M31 gradient thread](https://app.astrobin.com/forum/topic/245723/processing/weird-gradient-i-cant-remove-through-pixinsight-m31), a [pipeline comparison](https://app.astrobin.com/forum/topic/236119/self-built-gradient-removal-pipeline-comparison-vs-pixinsight-wbpp-coma-cluster-leo-triplet-identical-data) where a tool "created the diffuse area", and [a paper on dark rings from sky estimation at galaxy scales](https://arxiv.org/pdf/2007.10349).

Run two checks:

1. Stretch the saved background model hard. It should be featureless at the galaxy positions: a smooth gradient, no blob, no ring.
2. Measure a radial profile of (image minus model), outward from the target: the median in annuli, elliptical for an inclined galaxy. Compare with the far sky.
   - A dip below the far sky near the galaxy means over-subtraction.
   - A slow rise toward the galaxy is real halo or under-subtraction.

Fixes for over-subtraction:

- Place samples well outside the visible halo. The outer disk of M81 extends well past the visible edge, so go further than looks necessary.
- Or replace the model inside an ellipse about 2x the size of the galaxy with a smooth surface fitted outside it.
- In darkroom, raise `[bge] smoothing` when `bge_background.fits` shows the target's shape.

## How dark the sky should be

Advice on forums and in tutorials converges on not pushing the sky to zero. A suggested sky level is about 0.08 to 0.09 normalised, which is about 22 to 30 of 255 ([Astrophotography Digital Imaging book, ch. 9](https://astropix.com/books/BGDA/CHAPTER9/909.HTM), [AstroBin thread on darker versus brighter backgrounds](https://app.astrobin.com/forum/topic/233809/darker-or-brighter-background-which-looks-better), [Telescope Live on background colour](https://telescope.live/blog/background-color-space)). Clipping also loses faint outer arms.

Use 22 to 30 as the default. Our M81 ended near 11 of 255 by the user's choice, darker than that advice. A black point of 0.12 on the same data took the sky to 5 of 255, crushed the outer arms and made the sky blotchy. About 10 of 255 was as dark as that data allowed. Never go to 0.

### Why a hard black point makes haze

A hard linear black point is y = (x - b) / (1 - b), clipped at 0. With b near the sky level:

- About half of the sky noise is clipped to 0, which leaves sparse speckle on black.
- The galaxy's faint outskirts sit above b, so they are not clipped. They are multiplied by 1/(1 - b), and so is their noise.
- The result reads as a hazy zone with an edge, even though the sky is darker.

In our case the profile showed a plateau of about 15 that ended near 420 px and dropped to 7. That is a step. The real galaxy glow, from a version without the sky tricks, fell only about 2 levels over the same range.

### Use a soft knee

Replace the clip with a soft knee. With b the black point and w the knee width:

```
g(x) = ((x - b) + sqrt((x - b)^2 + w^2)) / 2
```

Rescale so that g(0) maps to 0 and g(1) maps to 1. Values below b are compressed toward 0 instead of cut. Never aim the final sky at 0. See the sky levels above.

In darkroom, `[finish] black` is b and `[finish] black_knee` is w (0 means the old hard clip). The M81 choice was `black = 0.10`, `black_knee = 0.08`. GHS has the same property in its own stretch: below its shadow protection point it is linear, so it compresses instead of crushing ([Siril stretching docs](https://siril.readthedocs.io/en/stable/processing/stretching.html), [Siril GHS tutorial](https://siril.org/tutorials/ghs)).

## Sky-only denoise: avoid the ring

Goal: a smoother sky with the target left alone. The obvious method is two denoised versions (normal and strong) blended with a brightness mask. It fails in two ways.

### A brightness mask is the wrong control

After the stretch, the faint outskirts have the highest gain and the most visible noise. A brightness mask gives them only half of the treatment. They form a grainy ring between a smooth sky and a smooth core. Two passes with different textures also make the sky and the galaxy grain differ in character, not only in amount.

If you must use a mask, build it from blurred data, ideally linear, and test it on previews that cover the core, the faint outskirts and the sky ([PixInsight M81/M82 example](https://www.pixinsight.com/examples/M81M82/index.html)). One forum recommendation is a 2 to 3 px blur before building a range mask ([Ice in Space thread](https://www.iceinspace.com.au/forum/archive/index.php/t-160357.html)).

### The curve-mismatch trap

If you stretch the two versions separately, each gets its own auto-measured curve. The autostretch shadow clip is median + k * MAD, and the GHS symmetry point is the sky median. The cleaner sky version has lower noise, so it gets a harder stretch. The same faint glow then comes out brighter in one version than in the other. Where the mask hands over, you see a ring.

In our test, a sky-only denoise at a hard black point of 0.10 gave this: glow next to the galaxy 15, far sky 7, sky noise 5.9. The default look had glow 23, far sky 21, noise 9.1.

Fix: measure the curve once, on the target version, and apply that exact curve to both versions. Then blend after the stretch. In darkroom, `[denoise] sky_strength` now stretches the sky version with the target's curve.

Do not fix this by blending in linear space before the stretch. The stretch then measures the cleaner sky and stretches the whole image harder. In an earlier test on M42 this made the nebula paler.

With the curve fix and the soft knee together, the M81 numbers became: glow 13, far sky 11, sky noise 1.1. One cost remained: the faintest outer arms got a little softer, because they sit in the mask's transition zone and receive part of the strong sky denoise.

### Better: equalise the noise instead of masking by brightness

This is an idea from our research, not something darkroom does. For a point stretch y = f(x), the noise after the stretch is about f'(x) * sigma_x. Where the stretch gain is high (faint outskirts), noise is amplified. Treat those pixels like the sky, and protect the low-gain core. With D the strongly denoised image, Y the normal one:

```
sigma(x) = f'(x_lin_blurred) * sigma_lin      predicted noise per pixel
beta     = clamp(sigma_t / sigma(x), 0, 1)    fraction of the normal image to keep
out      = D + beta * (Y - D)
```

Smooth beta with a 3 to 5 px Gaussian. sigma_t is the residual grain you accept. The result has about sigma_t of grain everywhere, so there is no grainy ring. Test it as a variant against the mask blend.

## How other software does it

- StarTools Tracking records how each module changed every pixel's signal and noise, then runs noise reduction once at the end with a per-pixel strength from that history. Its denoiser works on wavelet scales ([intro to Tracking](https://www.startools.org/modules/introduction/tracking), [signal preservation](https://www.startools.org/tracking/tracking-is-signal-preservation), [Denoise usage](https://www.startools.org/modules/denoise/usage)). The exact internals are unpublished, so the formula above is an inference from the idea.
- PixInsight uses MultiscaleLinearTransform or MultiscaleMedianTransform on about 5 dyadic layers with a linear mask. Thresholds are about 3 to 5 sigma on layer 1 and smaller on later layers, with amount about 0.5 to 0.7. It warns against aiming for a perfectly smooth sky ([M81/M82 example](https://www.pixinsight.com/examples/M81M82/index.html)). NoiseXTerminator works on linear or stretched data.

## Signs of over-denoising

Look at 1:1, not at fit-to-screen:

- Plastic or waxy faint structure, dust lanes without texture.
- Blotchy sky: smooth patches with abrupt edges.
- A sky that is perfectly smooth and black. Real sky has some grain.
- Outer arms softer than in a version with less denoise. Compare the same crop before and after.

If you see them, lower the strength before changing anything else. In darkroom that is `[denoise] strength` (default 0.6), and `sky_strength` for the sky only.

## More integration beats more processing

A 29-minute single night of M81 was too noisy to tune into a good image. Adding a second night (total 1 h 46 min) did more than any setting. Before spending time on denoise variants, check how much integration there is. Suggest more subs when the noise is the limit.

Two smaller data checks from the same project:

- A master dark 11 to 15 C warmer than the subs leaves some hot pixels. Check at 1:1 before publishing.
- Check framing from a quick stretch of the stack before choosing a crop. A scope centred on M110 put M31 off to one side and cut its disk.

## Checks before you finish

1. Radial profile outward from the target: no step, no dip, a smooth fall.
2. Sky median and noise (standard deviation) in an empty patch: sky not at 0, noise lower than the target's grain.
3. 1:1 crops of the target, the faint outskirts, and empty sky.
4. Name the stage that introduced any artefact before you change a setting. Compare stage outputs and mask previews.

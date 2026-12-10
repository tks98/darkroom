---
name: astro-background-and-noise
description: Background extraction, sky darkness and noise reduction for deep-sky images. Includes how to avoid halos and hazy rings around galaxies after you darken the sky. Use when you set a black point, run background removal, or denoise the sky and the target differently. Also use when you see haze, a dark ring or a grainy ring around a bright object.
---

# Background and noise for deep-sky images

This skill covers the sky. It explains how to remove gradients, how to choose the sky darkness, and how to reduce noise without a ring around the target. To run darkroom itself, see [the darkroom skill](../../skill/SKILL.md). To compare variants, see [astro-tuning-method](../astro-tuning-method/SKILL.md). To diagnose artefacts of unknown origin, see [astro-artifact-diagnosis](../astro-artifact-diagnosis/SKILL.md). For stretching and local contrast, see [astro-stretch-and-contrast](../astro-stretch-and-contrast/SKILL.md).

The measurements below come from one data set. The data set is M81 and M82 with a Seestar S30 Pro, 30 s subs, Bortle 6 sky, 211 subs (1 h 46 min). The values are 8-bit levels (0 to 255) of the finished JPG. Treat them as one worked example. Do not treat them as constants.

## Order of operations

Do the steps in this order. Each later step assumes that the earlier steps are clean.

1. Do background extraction (gradients, light pollution). Then check the model (next section).
2. Do colour calibration.
3. Do deconvolution, if you use it, before any noise reduction ([RC Astro manual](https://rc-astro.com/noisexterminator-2-ai3-user-manual-pixinsight)).
4. Do a moderate denoise on the linear data. Moderate means the faint structure still looks like data at 1:1.
5. Stretch.
6. Remove the stars.
7. On the starless layer only, do these three things: sky-only noise reduction, soft black point, local contrast.
8. Recombine the stars, smaller.

In darkroom, the stages are `bge`, `color`, `denoise`, `deconv`, `stretch`, `starnet`, `finish`. darkroom runs the GraXpert deconvolution model after its denoise. This differs from the general advice in step 3. Its deconvolution is off by default.

Early-evening subs have a strong gradient. In those subs, the target was low and the sky was not fully dark. The background step has to remove the gradient. Check the result.

## Check the background model near the target

A background model must contain only the sky. Samples or an AI model can treat the faint outer light of a galaxy as sky and subtract it. The result is a dark ring around the galaxy. Reports of this:

- an [M31 gradient thread](https://app.astrobin.com/forum/topic/245723/processing/weird-gradient-i-cant-remove-through-pixinsight-m31)
- a [pipeline comparison](https://app.astrobin.com/forum/topic/236119/self-built-gradient-removal-pipeline-comparison-vs-pixinsight-wbpp-coma-cluster-leo-triplet-identical-data) where a tool "created the diffuse area"
- [a paper on dark rings from sky estimation at galaxy scales](https://arxiv.org/pdf/2007.10349)

Do two checks:

1. Stretch the saved background model hard. It must be featureless at the galaxy positions. It must be a smooth gradient with no blob and no ring.
2. Measure a radial profile of (image minus model), outward from the target. Use the median in annuli. Use elliptical annuli for an inclined galaxy. Compare the profile with the far sky.
   - A dip below the far sky near the galaxy means over-subtraction.
   - A slow rise toward the galaxy is real halo or under-subtraction.

Fixes for over-subtraction:

- Place samples well outside the visible halo. The outer disk of M81 extends well past the visible edge. Go further than looks necessary.
- Or replace the model inside an ellipse about 2x the size of the galaxy. Use a smooth surface that you fit outside the ellipse.
- In darkroom, raise `[bge] smoothing` when `bge_background.fits` has the target's shape.

## How dark the sky should be

Advice on forums and in tutorials converges on one point: do not push the sky to zero. A suggested sky level is about 0.08 to 0.09 normalised, which is about 22 to 30 of 255 ([Astrophotography Digital Imaging book, ch. 9](https://astropix.com/books/BGDA/CHAPTER9/909.HTM), [AstroBin thread on darker versus brighter backgrounds](https://app.astrobin.com/forum/topic/233809/darker-or-brighter-background-which-looks-better), [Telescope Live on background colour](https://telescope.live/blog/background-color-space)). Clipping also loses faint outer arms.

Use 22 to 30 as the default. Our M81 ended near 11 of 255 by the user's choice, which is darker than that advice. A black point of 0.12 on the same data took the sky to 5 of 255. It crushed the outer arms and made the sky blotchy. About 10 of 255 was as dark as that data allowed. Never go to 0.

### Why a hard black point makes haze

A hard linear black point is y = (x - b) / (1 - b), clipped at 0. Set b near the sky level. Then these things happen:

- The clip sets about half of the sky noise to 0. This leaves sparse speckle on black.
- The faint outskirts of the galaxy sit above b, so the clip does not touch them. The formula multiplies them by 1/(1 - b). It multiplies their noise too.
- The result looks like a hazy zone with an edge, even though the sky is darker.

In our case, the profile had a plateau of about 15. The plateau ended near 420 px and dropped to 7. That is a step. The real galaxy glow came from a version without the sky tricks. It fell only about 2 levels over the same range.

### Use a soft knee

Replace the clip with a soft knee. Let b be the black point and w be the knee width:

```
g(x) = ((x - b) + sqrt((x - b)^2 + w^2)) / 2
```

Rescale so that g(0) maps to 0 and g(1) maps to 1. The knee compresses the values below b toward 0. It does not cut them. Never aim the final sky at 0. See the sky levels above.

In darkroom, `[finish] black` is b and `[finish] black_knee` is w (0 means the old hard clip). The M81 choice was `black = 0.10`, `black_knee = 0.08`. GHS has the same property in its own stretch. Below its shadow protection point it is linear, so it compresses and does not crush ([Siril stretching docs](https://siril.readthedocs.io/en/stable/processing/stretching.html), [Siril GHS tutorial](https://siril.org/tutorials/ghs)).

## Sky-only denoise: avoid the ring

The goal is a smoother sky with the target left alone. The obvious method uses two denoised versions (normal and strong). You blend them with a brightness mask. This method fails in two ways.

### A brightness mask is the wrong control

After the stretch, the faint outskirts have the highest gain and the most visible noise. A brightness mask gives them only half of the treatment. They form a grainy ring between a smooth sky and a smooth core. Two passes with different textures also make the grain of the sky and the galaxy differ in character, not only in amount.

If you must use a mask, build it from blurred data, ideally linear. Test it on previews that cover the core, the faint outskirts and the sky ([PixInsight M81/M82 example](https://www.pixinsight.com/examples/M81M82/index.html)). One forum recommendation is a 2 to 3 px blur before you build a range mask ([Ice in Space thread](https://www.iceinspace.com.au/forum/archive/index.php/t-160357.html)).

### The curve-mismatch trap

Assume that you stretch the two versions separately. Each version gets its own auto-measured curve. The autostretch shadow clip is median + k * MAD. The GHS symmetry point is the sky median. The cleaner sky version has lower noise, so it gets a harder stretch. The same faint glow then comes out brighter in one version than in the other. Where the mask hands over, you see a ring.

In our test, a sky-only denoise at a hard black point of 0.10 gave these values:

- glow next to the galaxy: 15
- far sky: 7
- sky noise: 5.9

The default look had glow 23, far sky 21, noise 9.1.

Fix: measure the curve once, on the target version. Apply that exact curve to both versions. Then blend after the stretch. In darkroom, `[denoise] sky_strength` now stretches the sky version with the curve of the target.

Do not fix this problem by blending in linear space before the stretch. The stretch then measures the cleaner sky and stretches the whole image harder. In an earlier test on M42, this made the nebula paler.

With the curve fix and the soft knee together, the M81 numbers became: glow 13, far sky 11, sky noise 1.1. One cost remained. The faintest outer arms got a little softer. They sit in the transition zone of the mask, so they receive part of the strong sky denoise.

### Better: equalise the noise instead of masking by brightness

This is an idea from our research. darkroom does not do it. For a point stretch y = f(x), the noise after the stretch is about f'(x) * sigma_x. Where the stretch gain is high (faint outskirts), the stretch amplifies noise. Treat those pixels like the sky. Protect the low-gain core. Let D be the strongly denoised image and Y be the normal one:

```
sigma(x) = f'(x_lin_blurred) * sigma_lin      predicted noise per pixel
beta     = clamp(sigma_t / sigma(x), 0, 1)    fraction of the normal image to keep
out      = D + beta * (Y - D)
```

Smooth beta with a 3 to 5 px Gaussian. sigma_t is the residual grain that you accept. The result has about sigma_t of grain everywhere, so there is no grainy ring. Test it as a variant against the mask blend.

## How other software does it

- StarTools Tracking records how each module changed the signal and noise of every pixel. It then runs noise reduction once at the end. It sets a per-pixel strength from that history. Its denoiser works on wavelet scales ([intro to Tracking](https://www.startools.org/modules/introduction/tracking), [signal preservation](https://www.startools.org/tracking/tracking-is-signal-preservation), [Denoise usage](https://www.startools.org/modules/denoise/usage)). The authors have not published the exact internals. The formula above is an inference from the idea.
- PixInsight uses MultiscaleLinearTransform or MultiscaleMedianTransform on about 5 dyadic layers with a linear mask. Thresholds are about 3 to 5 sigma on layer 1 and smaller on later layers, with amount about 0.5 to 0.7. It warns against aiming for a perfectly smooth sky ([M81/M82 example](https://www.pixinsight.com/examples/M81M82/index.html)). NoiseXTerminator works on linear or stretched data.

## Signs of over-denoising

Look at 1:1, not at fit-to-screen:

- Plastic or waxy faint structure, dust lanes without texture.
- Blotchy sky: smooth patches with abrupt edges.
- A sky that is perfectly smooth and black. Real sky has some grain.
- Outer arms softer than in a version with less denoise. Compare the same crop before and after.

If you see any of these signs, lower the strength before you change anything else. In darkroom, that is `[denoise] strength` (default 0.6). Use `sky_strength` for the sky only.

## More integration beats more processing

A single night of M81 (29 minutes) was too noisy to tune into a good image. A second night (total 1 h 46 min) did more than any setting. Before you spend time on denoise variants, check how much integration there is. Suggest more subs when the noise is the limit.

Two smaller data checks from the same project:

- A master dark 11 to 15 C warmer than the subs leaves some hot pixels. Check at 1:1 before you publish.
- Check the framing from a quick stretch of the stack before you choose a crop. A scope centred on M110 put M31 off to one side and cut its disk.

## Checks before you finish

1. Make a radial profile outward from the target. It must have no step, no dip and a smooth fall.
2. Measure the sky median and noise (standard deviation) in an empty patch. The sky must not be at 0. The noise must be lower than the grain of the target.
3. Make 1:1 crops of the target, the faint outskirts, and empty sky.
4. Name the stage that introduced any artefact before you change a setting. Compare stage outputs and mask previews.

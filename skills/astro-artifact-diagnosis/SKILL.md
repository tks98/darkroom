---
name: astro-artifact-diagnosis
description: Symptom to cause to check to fix reference for deep-sky astrophotography images. Symptoms: halos and haze around galaxies, dark rings, mask seams, plastic or blotchy sky, crushed outer arms. More symptoms: blown cores, colour casts, star fringes, hot pixels and residual gradients. Use when an edited astro image looks wrong. The agent must find the cause before it changes settings.
---

# Astro artifact diagnosis

Use this file as a lookup. Find the symptom. Run the check. Apply the fix that the check supports. For the method (variants, profiles, finding the stage), see [astro-tuning-method](../astro-tuning-method/SKILL.md). For background and noise, see [astro-background-and-noise](../astro-background-and-noise/SKILL.md). For stretch and contrast, see [astro-stretch-and-contrast](../astro-stretch-and-contrast/SKILL.md). To run darkroom, follow [skill/SKILL.md](../../skill/SKILL.md).

Rule for every row: use the check to find the cause before you apply the fix. Several symptoms look alike. For example, a dark moat and a bright rim can come from a sharpening step or from background removal.

## Quick table

| Symptom | Likely causes | First check |
|---|---|---|
| Haze or halo around a galaxy, sky otherwise dark | Two differently denoised versions blended after separate stretches. Hard black point near the sky level. Real outer disk. | Radial profile: plateau then drop |
| Dark ring or moat around a galaxy | Large-radius unsharp mask. Background model over-subtracted. | Profile dips below far sky. Look at the saved background model |
| Visible seam or ring where two treatments meet | Brightness-mask blend of unequal versions | Preview the mask. Profile across the seam |
| Blotchy or plastic sky | Over-denoise, or a black point that cuts the noise into blobs | 1:1 crop of sky. Sky noise value |
| Outer arms missing or crushed | Black point too high, stronger denoise in the mask transition zone | Compare with a lower black point, same crop |
| Core or small bright galaxy turns white | Stretch too bright, too much sharpening | Pixel counts at 255 in the core. Compare a gentler stretch |
| Colour cast in the sky | Channel balance, calibration on a bad field, unequal channel noise | Median of each channel in an empty patch |
| Coloured fringe on stars | Registration or chromatic error, saturation push, star mask edge | 1:1 crop of bright stars, per-channel |
| Isolated hot pixels | Master dark taken at another temperature | Temperature of dark and subs. 1:1 crop |
| Gradient across the frame | Low-altitude or twilight subs, light pollution, bad flats | Coarse grid of sky medians after background removal |

## Haze or halo around galaxies

Seen on M81 and M82. After the processing darkened the sky, each galaxy had a hazy zone with a visible edge. The radial profile showed a plateau of about 15 (8-bit) out to about 420 px. The plateau dropped to 7 beyond it. The real glow falls only about 2 levels over that range.

Check:
1. Measure a profile outward from the galaxy in elliptical annuli (script in [astro-tuning-method](../astro-tuning-method/SKILL.md)). A plateau that ends in a step is processing. A smooth fall is real light.
2. Render the version with no sky treatment and compare. If the haze is absent there, a sky-only step caused it.
3. Preview any blend mask (white shows where each version applies). The step usually sits where the mask changes from one version to the other.

Cause 1: a brightness mask blended two versions (normal denoise for the target, strong denoise for the sky). Each version had its own auto-measured stretch curve. The autostretch shadow clip is median plus k times MAD. The GHS symmetry point is the sky median. The cleaner sky version has lower noise, so it received a harder stretch. The same faint glow came out brighter in one version than in the other. This made a ring where the mask changes from one version to the other.
- Fix: measure the stretch once, on the target version. Apply that exact curve to both versions. Blend after the stretch.
- Do not blend in linear space before the stretch. The stretch then measures the cleaner sky and stretches the whole image harder. In an earlier test this made the M42 nebula paler.
- darkroom: `[denoise] sky_strength` blends after the stretch. It stretches both versions with the curve measured on the `strength` version. See [tuning](../../docs/tuning.md#a-cleaner-sky-with-the-target-unchanged-sky_strength).

Cause 2: a hard linear black point near the sky level, y = (x - b) / (1 - b) clipped at 0. It sends the sky to black. It leaves the galaxy's faint outskirts above the clip and multiplies them by 1 / (1 - b). The outskirts then read as a hazy zone with an edge. Research agrees. The clip removes about half the sky noise (sparse speckle on black) and amplifies the noise of the outskirts ([BGDA, chapter 9](https://astropix.com/books/BGDA/CHAPTER9/909.HTM), [AstroBin: darker or brighter background](https://app.astrobin.com/forum/topic/233809/darker-or-brighter-background-which-looks-better), [Telescope Live: background colour space](https://telescope.live/blog/background-color-space)).
- Fix: use a soft knee, g(x) = ((x - b) + sqrt((x - b)^2 + w^2)) / 2, rescaled so g(0) = 0 and g(1) = 1. The knee compresses values below b toward 0 instead of cutting them.
- darkroom: `[finish] black_knee` (0 means the old hard clip). On M81, the chosen values were `black = 0.10` and `black_knee = 0.08`.
- GHS has no clip. Below its shadow-protection point it is linear, so it compresses instead of crushing ([Siril stretching](https://siril.readthedocs.io/en/stable/processing/stretching.html), [Siril GHS tutorial](https://siril.org/tutorials/ghs)).

Measured effect on M81 after both fixes: glow next to the galaxy 15 to 13, far sky 7 to 11, sky noise 5.9 to 1.1. Part of the haze can be real, because the outer disk of M81 extends well past its visible edge. Do not aim for a profile that drops to zero.

A cost remained. The faintest outer arms became a little softer. They sit in the mask transition zone and still receive part of the strong sky denoise.

## Dark ring or moat

Large-radius unsharp mask: out = L + a (L - G_sigma * L). Just outside a galaxy, the blurred light is higher than the local value. The unsharp mask therefore lowers the sky there (a dark moat roughly 1 to 2 sigma wide). Just inside the edge, it raises the light (a bright rim). A later black point clips the moat to black. The rim then reads as haze.
- Check: the profile shows a dip below the far-sky level just outside the edge, and a bump just inside. The moat is absent when the unsharp mask is off.
- Fix: limit the unsharp mask to a soft target mask. Clamp its negative lobe outside the target. Lower the amount. On M81, 0.8 whitened M82 and 0.5 was the balance. For halo-free local contrast, use a local Laplacian filter ([Paris et al.](https://people.csail.mit.edu/sparis/publi/2011/siggraph)) or an edge-aware (guided) filter.
- darkroom: `[finish] sharpen`, `sharpen_radius` (about 25 acts as local contrast). On M81, the value was sigma 25 px.

Background extraction over-subtracting: samples or an AI model treat the galaxy's faint outer light as sky. This leaves a dark ring ([AstroBin: M31 gradient](https://app.astrobin.com/forum/topic/245723/processing/weird-gradient-i-cant-remove-through-pixinsight-m31), [AstroBin: GraXpert created the diffuse area](https://app.astrobin.com/forum/topic/236119/self-built-gradient-removal-pipeline-comparison-vs-pixinsight-wbpp-coma-cluster-leo-triplet-identical-data), [arXiv 2007.10349](https://arxiv.org/pdf/2007.10349) on dark rings from sky estimation at galaxy scales).
- Check: save the background model. It should show no feature at the galaxy positions. A radial profile of (image minus model) should not dip below the far sky near the galaxy. A dip means over-subtraction. A slow rise means real halo or under-subtraction.
- Fix: place samples well outside the visible halo. Alternatively, replace the model inside an ellipse about twice the galaxy size with a smooth surface fitted outside it.
- darkroom: raise `[bge] smoothing` when the model shows the target outline.

## Seam where two treatments meet

Cause: a brightness mask is the wrong control for noise reduction. After the stretch, the faint outskirts have the highest gain and the most visible noise. A brightness mask gives them only half of the treatment. They form a grainy ring between a smooth sky and a smooth core. Two denoise passes with different textures also make the sky grain and the galaxy grain differ in character ([PixInsight M81/M82 example](https://www.pixinsight.com/examples/M81M82/index.html)).
- Check: preview the mask. Test on previews that cover the core, the faint outskirts and the sky. Build range masks from blurred data (blur 2 to 3 px first, per [this forum thread](https://www.iceinspace.com.au/forum/archive/index.php/t-160357.html)).
- Fix: use one curve for both versions (see the halo section).
- Better fix: weight by predicted noise. After a point stretch y = f(x), noise is about f'(x) times the linear noise. So the faint high-gain outskirts get the strong treatment, and the weighting protects the low-gain core.
- StarTools "Tracking" works on this idea, with a per-pixel history of signal and noise. The internals are unpublished, so this part is unverified. See [Tracking](https://www.startools.org/modules/introduction/tracking).
- Sketch: sigma(x) = f'(x_lin_blurred) * sigma_lin. Keep fraction beta = clamp(sigma_t / sigma(x), 0, 1). out = D + beta (Y - D), with D the strongly denoised image and Y the normal one. Smooth beta with a 3 to 5 px Gaussian.
- darkroom: `[denoise] strength` and `sky_strength`. Check `stretched_mask.jpg` at 1:1 for the seam.

## Blotchy or plastic sky

- Cause: denoise is too strong, or two denoise passes ran. A black point can also clip about half of the sky noise, which leaves isolated blobs. On M81, a black point of 0.12 (with knee) took the sky to 5/255 and made it blotchy.
- Check: 1:1 crop of empty sky and the noise value. In the M81 case, noise fell from 9.1 to 1.1. A near-zero value with a mottled look means over-smoothing.
- Fix: lower the strength. Run denoise once, before the stretch, on linear data. Do not aim for a perfectly smooth sky ([PixInsight example](https://www.pixinsight.com/examples/M81M82/index.html)). Do deconvolution before any noise reduction ([NoiseXTerminator manual](https://rc-astro.com/noisexterminator-2-ai3-user-manual-pixinsight)).
- For wavelet reduction, typical settings are about 5 layers and amount 0.5 to 0.7. Thresholds are 3 to 5 sigma on layer 1 and smaller on later layers (PixInsight MLT/MMT).
- darkroom: `[denoise] strength` (default 0.6), `[finish] black`, `black_knee`.

## Crushed outer arms

- Cause: the black point is too high. The faint outer disk sits just above the sky, and a clip removes it. In darkroom, a `black` of 0.08 removed the outer disk on M31, and 0.12 crushed the arms on M81. Part of the loss can come from the mask transition zone, where the arms take some strong denoise.
- Check: render the same crop with a lower black point and compare the arms. Look at the profile out to the edge of the visible disk.
- Fix: lower the black point. Use `black_knee`. Keep the sky level where the faintest arms survive. Published advice keeps the sky near 0.08 to 0.09 normalised (about 22 to 30 out of 255). The M81 result ended near 11 out of 255, which the user preferred. Treat that advice as a default, not a rule.

## Blown cores and small bright galaxies turning white

- Cause: a brighter stretch (lower midtone), or local contrast or sharpening on a bright small object. Both together cause it most.
- With the large-radius unsharp mask (radius 25) on, two settings turned M82 solid white and pushed M81's core toward clipping. The settings were a lower midtone (`mid` 0.38) with asinh, and `core_white` 0.75 with GHS.
- Even `core` 0.6 with asinh did not save M82. GHS with `sharpen` 0.5 kept M82's dust lane and red centre. Without the large-radius unsharp mask, the default asinh stretch kept M82's detail too.
- Check: count pixels at 255 in the core and in the brightest small object. Always look at the brightest small object, not only the main target.
- Fix: lower the sharpening amount first. Then try GHS with its symmetry point at the sky level, which protects highlights better.
- darkroom: `[stretch] method = "ghs"`, `[finish] core` (compresses the bright part and keeps detail), `[finish] sharpen`. Do not set `core` to 0.4 or more (flat, grey core on M31).
- A large bright region can come out as one flat shade (the middle of M42). First check the linear stack. If it is not clipped, the detail is there. Then `[finish] hdr` (0.3 to 0.5) reveals it without a halo.
- If the subs are saturated (the Trapezium stars at 30 s), only short exposures help.

## Colour cast in the sky

- Check: measure the median of R, G and B over all pixels in an empty patch. Do not use the darkest pixels. They bias toward the noisiest channel and show a cast that is not there.
- Causes:
  - A channel balance that is too strong (a teal cast at `"0.78,1,1.32"` on M31).
  - Calibration on a poor star field.
  - A gradient with colour.
  - Noise that turned into coloured blotches at high saturation.
- Fix: reset the balance. Then calibrate colour on a measured stack. Lower saturation if the sky speckles. darkroom: `[stretch] balance`, `[finish] neutral`, `[finish] sat`.
- A balance applied before the stretch is a gain on every pixel. `neutral` only subtracts the sky's colour, so the gain stays on the stars. On M31, a blue balance of 1.18 made 20% of bright stars blue-dominant and 1% red. To change the look of a galaxy, prefer more saturation of the calibrated colour (M31: `sat` 2.0) over a tint.
- A green cast in a bright nebula's centre (M42's Trapezium region) is common with one-shot-colour cameras. darkroom: `[finish] green` (0.8 on M42).

## Coloured fringes on stars

- Causes:
  - Channels registered or resampled differently.
  - A saturation push.
  - A star layer recombined with a mask whose edge catches the star halo.
  - `blue_shift` can also tint halos.
- Check: look at a 1:1 crop of bright stars, and at each channel alone. A fringe on one side only points to registration. A fringe all around points to saturation or recombination.
- Fix: lower saturation. Re-check registration. Compare star reduction settings (darkroom `[finish] gamma`, `star_strength`). Keep `erode` at 0, because it removes faint stars. I found no measurement of this on the M81 data. The causes are general practice and are not verified here.

## Hot pixels from mismatched darks

- Cause: the master dark has another sensor temperature than the subs. The only master dark on the M81 data was 11 to 15 C warmer than the subs.
- Check: compare the dark temperature with the subs (FITS header). Look for isolated bright pixels at 1:1 in sky and on dark areas of the galaxy.
- Fix: use a dark within a few degrees of the subs, or build one at the right temperature. Hot pixel rejection in the stack helps. Stack once with no dark and compare noise and hot pixels. On M31 data, the dark was 10.6 C off. The no-dark stack was only 2% noisier, but it kept isolated hot pixels.
- darkroom: `[target] dark = "auto"` warns above 5 C difference. See [master dark](../../docs/troubleshooting.md#the-master-dark-does-not-match-the-subs).

## Residual gradients from low or early-evening subs

- Cause: subs shot while the target was low or the sky was not fully dark carry a strong gradient. Flats with a different setup leave corner errors too.
- Check: measure a coarse grid of sky medians, away from the target, after background removal. Blocks should agree within a few percent.
- Fix: drop the worst subs only after you compare a filtered restack. On M13, dropping the three brightest-sky frames left the gradient unchanged and added 6% noise. Place background samples away from the target. Check that the model is featureless at the galaxy.
- darkroom: `[stack] keep_bkg`, `[bge] smoothing`.

## Order of operations that avoids most of these

1. Background extraction, checked with the profile check.
2. Colour calibration.
3. Deconvolution, then moderate linear denoise.
4. Stretch (one curve measured once).
5. Star removal, then on the starless layer: noise-equalising blend, soft black point, halo-free local contrast.
6. Recombine stars.

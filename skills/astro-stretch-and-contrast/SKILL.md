---
name: astro-stretch-and-contrast
description: Use for stretching, local contrast, saturation and star handling in deep-sky images. Covers how to bring out spiral arms without a dark moat or bright rim. Use it when you choose asinh or GHS. Use it when you check blown bright objects and cores. Use it when you apply large-radius unsharp mask or other local contrast. Use it when you adjust saturation and star size.
---

# Stretch and local contrast for deep-sky images

This skill covers how to turn linear data into a picture and add contrast without halos. To run darkroom, see [the darkroom skill](../../skill/SKILL.md). For the sky, black point and denoise, see [astro-background-and-noise](../astro-background-and-noise/SKILL.md). For the variant-comparison method, see [astro-tuning-method](../astro-tuning-method/SKILL.md). For halos and artefacts of unknown origin, see [astro-artifact-diagnosis](../astro-artifact-diagnosis/SKILL.md).

The worked example is M81 and M82 from a Seestar S30 Pro (30 s subs, Bortle 6, 211 subs, 1 h 46 min). Numbers are 8-bit display levels (0 to 255) unless stated.

## asinh or GHS

- asinh brightens faint parts and keeps star colour. It has one main control. A high factor gives a flat image with a brighter core. A factor that is too high mottles the sky with colour noise. In darkroom this is `[stretch] method = "asinh"` with `asinh` (default 25).
- GHS (generalised hyperbolic stretch) has a symmetry point (SP), a local intensity (b), a strength (D) and highlight protection (HP).
  - Below a shadow protection point the stretch is a linear segment, not a clip. It compresses faint noise and does not crush it ([Siril stretching docs](https://siril.readthedocs.io/en/stable/processing/stretching.html), [Siril GHS tutorial](https://siril.org/tutorials/ghs)).
  - Put SP at the sky level. The stretch is then symmetric around the background and spends its contrast above it.
  - HP protects the highlights. Above HP the stretch is linear, so cores keep their detail.
  - In darkroom, the settings are `method = "ghs"`, `ghs_d`, `ghs_b`, `ghs_hp`, and `ghs_sp = "auto"` (the sky median). Check that the printed SP is a small number near the linear sky level, not 0.

Try GHS as a variant when a bright core or companion goes white, especially after you add local contrast.

### Autostretch depends on noise

An autostretch measures the image. Its shadow clip is median + k * MAD, and GHS's SP is the sky median. A cleaner image has a smaller MAD, so it gets a harder stretch. This has two consequences:

- After a stronger denoise, the same image can look brighter or paler. Do not compare variants as if only the denoise changed.
- Never blend two versions of one image that you stretched with separately measured curves. The curves differ, and the blend has a ring. Measure once and apply the same curve to both. Details and numbers are in [astro-background-and-noise](../astro-background-and-noise/SKILL.md).

## Check the brightest small object and the core

A stretch is not done when the main target looks right. Check these at 1:1:

1. The brightest small object in the field. In the M81 field this was M82.
2. The core of the main target.
3. The brightest stars, for clipped white discs.

Our case: the large-radius unsharp mask (radius 25) was on. Two variants turned M82 solid white and pushed M81's core toward clipping. One variant had a lower midtone (`mid` 0.38) with asinh. The other had `core_white` 0.75 with GHS.

Even `core` 0.6 with asinh did not save M82. GHS with `sharpen` 0.5 kept M82's dust lane and red centre. Without the large-radius sharpen, the default asinh stretch kept M82's detail too.

In darkroom, these `[finish]` settings act on a bright core:

- `mid`: below 0.5 brightens the starless layer. Too far blows out the core and lifts the background.
- `core`: compresses the brightest part of the target and keeps its detail (0 is off). Too far gives a flat, greyish core.
- `core_white`: removes colour from the brightest part (cosmetic).

Count clipped pixels, or read the maximum in the object, instead of judging by eye alone.

## Large-radius unsharp mask

Unsharp mask (USM): out = L + a * (L - G_sigma * L), where G_sigma * L is L blurred with a Gaussian of radius sigma. With sigma around 25 px it acts as local contrast.

What it does well: it reveals spiral arms and removes a hazy look. On M81, sigma 25 px made the arms visible.

What it does wrong: just outside the galaxy, the blurred galaxy light is higher than the local value. USM pushes the sky down, which makes a dark moat about 1 to 2 sigma wide. Just inside the edge, USM pushes the image up, which makes a bright rim. A later black point clips the moat to black, and the rim reads as haze.

It also brightens bright regions. On the same data, amount 0.8 whitened M82 again. Amount 0.5 was the balance.

To keep it safe, do these steps:

1. Use a moderate amount. Start at 0.5 and compare with 0.3 and 0.8.
2. Restrict it to a soft target mask, with a wide feather. A hard mask edge makes its own ring.
3. Clamp the negative lobe outside the target. Where the result would fall below the input in the sky, keep the input.
4. Check the radial profile outward from the target before and after. A step or a dip is the moat or rim.
5. Check M82 or any small bright object again after you change the amount.

In darkroom, the settings are `[finish] sharpen` (amount, default 0.8) and `sharpen_radius` (default 2). Use about 25 for local contrast. `sharpen` at 1.2 and radius 25 looked crunchy and grainy at 1:1 on M31. darkroom masks the sharpening to the target. The notes do not document whether it also clamps the negative lobe outside the mask (unverified). Inspect the profile.

## Halo-free alternatives

These come from research. Use them when you write code. Use them also to explain what a tool does. The darkroom setting `[finish] hdr` uses the guided filter below as the base when it compresses bright regions (HDR). On M42, 0.5 revealed the folds of gas around the Trapezium. The stretch flattened these folds. There was no halo.

- Local Laplacian filter. This filter gives edge-aware local contrast and does not use a large Gaussian. So it does not make a moat or rim at the galaxy edge. Sources: [Paris, Hasinoff, Kautz, SIGGRAPH 2011](https://people.csail.mit.edu/sparis/publi/2011/siggraph), [CACM 2015 review](https://people.csail.mit.edu/sparis/publi/2015/cacm/Paris_15_Local_Laplacian_Filters.pdf).
- Guided filter (He, Sun and Tang). Use it as the base layer in a base and detail split. You can also use it to make an edge-aware mask. Its halos are smaller than a Gaussian base. Boost the detail layer (image minus base), not the base.
- Starlet (a trous B3-spline) wavelets. The kernel is [1, 4, 6, 4, 1] / 16 with holes between taps at each scale. Soft-threshold each scale at k_j * sigma_j * sigma(x), where sigma(x) is the predicted noise at that pixel. Boost only the significant coefficients on the large scales, so you do not boost noise. Sources: [arXiv 1003.5613](https://www.arxiv.org/pdf/1003.5613), [HAL hal-00017925](https://hal.archives-ouvertes.fr/hal-00017925).

Use the same radial profile check on all three. A method is halo-free only if the profile has no step or dip.

## Saturation and colour after the stretch

Stretching multiplies noise in the faint parts, and saturation then turns that noise into colour.

- Raise saturation after the stretch, in small steps. The first sign of too much is colour blotches in the sky and the outer disk.
- Check an empty sky patch at 1:1 for coloured speckle after every saturation change.
- In darkroom, the settings are `[stretch] sat` (default 0.35) and `[finish] sat` (default 1.2). Too far on `[finish] sat` turns noise into colour blotches.
- Check that the sky is neutral. Take R, G and B as the median of a whole sky patch, not the darkest pixels. The darkest pixels bias toward the noisiest channel.
- `balance`, `yb`, `blue_shift` and `core_white` are cosmetic, not measured colour. Tell the user.

## Stars

- Reduce stars after starless processing, as a separate layer. Then recombine. In darkroom, the settings are `[finish] gamma` (star layer, above 1 shrinks stars, default 1.6) and `star_strength`.
- Check that nothing removed faint stars. Compare star counts or a 1:1 crop of a busy corner before and after. `erode` removes faint 1 to 2 px stars at any value, so leave it at 0. At about `gamma` 2.0, the field looks thinner.
- Look at the starless layer for two faults. One fault is holes or blotches where bright stars were. The other is real detail (small galaxies, star clouds) that star removal removed.

## Worked example: M81 and M82

These are the steps in the order we took them. We made one change at a time. Each step had 3 or 4 variants side by side (full frame plus 1:1 crops of M81, M82 and empty sky):

1. Method: the default asinh kept M82's detail. Plain GHS kept it as well but left the arms flat.
2. Local contrast: `[finish] sharpen_radius = 25` revealed the arms. With it, asinh variants turned M82 white (even with `core` 0.6). GHS with `sharpen` 0.8 whitened it too. `method = "ghs"` with `sharpen = 0.5` kept M82's dust lane, so keep that pair.
3. Sky: `black = 0.10` with `black_knee = 0.08`, and `[denoise] sky_strength` with the shared curve. The sky ended near 11 of 255. The glow next to the galaxy was 13. Sky noise was 1.1 (from 9.1 in the default look).
4. Rejected: `black = 0.12` (sky at 5 of 255, outer arms crushed, blotchy sky), a lower midtone, and asinh with the large-radius sharpen (M82 white).
5. Check the final image. The radial profile has no plateau and no step. M82 is not white. The core is not clipped. The sky is not blotchy at 1:1.

The faintest outer arms stayed a little soft, because they sit in the transition zone of the sky denoise. Say so when you report.

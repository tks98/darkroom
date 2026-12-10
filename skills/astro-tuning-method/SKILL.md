---
name: astro-tuning-method
description: How to tune a deep-sky astrophotography image like a careful editor. Render variants and compare them side by side. Change one thing at a time. Measure sky level, noise and radial profiles instead of only looking. Find the stage that caused a problem. Use when an agent chooses settings for an astro image or judges whether an edit helped. Also use when a user says an image looks wrong (haze, halos, grain) and the agent must find out why.
---

# Tuning an astro image: method

This skill is about how to work, not which setting to pick. For related topics, use these skills:

- Symptom list with causes and fixes: [astro-artifact-diagnosis](../astro-artifact-diagnosis/SKILL.md)
- Sky and noise handling: [astro-background-and-noise](../astro-background-and-noise/SKILL.md)
- Stretch and contrast: [astro-stretch-and-contrast](../astro-stretch-and-contrast/SKILL.md)
- To run darkroom itself, follow [skill/SKILL.md](../../skill/SKILL.md).

The rules below apply to any tool.

## Principles

1. Compare variants. Never judge a single render.
2. Change one thing at a time.
3. Measure what the eye cannot rank: sky level, noise, and the profile outward from the target.
4. When something looks wrong, find the stage that made it before you add a setting that hides it.
5. Say which variant you chose and what was wrong with the others.

## Render variants and compare them

1. Render 3 or 4 variants that differ in one setting each, plus the current result as the baseline.
2. Build one comparison sheet with the same stretch and the same crops for every variant:
   - the full frame, scaled down
   - a 1:1 crop of the main target
   - a 1:1 crop of the brightest small object in the field (a companion galaxy, a bright nebula knot)
   - a 1:1 crop of empty sky
3. Look at the sheet first. Then read the numbers (next section).
4. Choose one variant. If none is good enough, say so and name the next change.

The brightest small object is the one that breaks first. On the M81 and M82 field, two variants turned M82 solid white and pushed M81's core toward clipping. Both variants used the large-radius unsharp mask (radius 25). One variant also used a lower midtone (`mid` 0.38) with asinh. The other variant also used `core_white` 0.75 with GHS. A third variant, `core` 0.6 with asinh, did not save M82 either. GHS with `sharpen` 0.5 kept M82's dust lane and red centre. The default asinh stretch without the large-radius sharpen also kept M82's detail. If you judge only M81, you miss all of this.

## Measure, do not only look

Values below are 8-bit (0 to 255) display values from the finished JPG. Measure on the JPG you will publish, or on the stretched image. Use the same one for every variant.

- Sky median and sky noise. Pick an empty patch (no stars, no galaxy light, away from corners). Report the median and the standard deviation. The median says how dark the sky is. The standard deviation says how smooth it is.
- Radial profile. Take the median in annuli that go outward from the target. For an inclined galaxy, use ellipses. Match them to its position angle and axis ratio. A halo appears as a plateau, a step or a bump. A real galaxy falls off smoothly.
- Clipped pixels. Count pixels at 0 and at 255 in the sky and in the core.

Read the profile with these rules:

- Smooth monotonic fall to the far-sky level: normal.
- Plateau that ends in a drop: a step. Something treated the region inside the drop differently from the sky outside it.
- Dip below the far sky next to the target: a dark moat (over-subtracted background, or an unsharp mask lobe).
- Slow rise toward the target over a long radius: real extended light, or under-subtracted background.

### Profile and sky check (Python, numpy and Pillow)

```python
import sys
import numpy as np
from PIL import Image

# usage: python profile.py image.jpg CX CY PA_DEG AXIS_RATIO R_MAX STEP SKY_X SKY_Y SKY_SIZE
# CX CY: target centre in pixels. PA_DEG: position angle of the major axis,
# measured from +x toward +y (image rows run downward). AXIS_RATIO: minor/major, 1.0 for a circle.
# R_MAX and STEP: semi-major axis range in pixels. SKY_X SKY_Y SKY_SIZE: a square empty patch.
path, cx, cy, pa, q, rmax, step, sx, sy, ss = sys.argv[1:]
cx, cy, pa, q, rmax, step = float(cx), float(cy), float(pa), float(q), float(rmax), float(step)
sx, sy, ss = int(sx), int(sy), int(ss)

img = np.asarray(Image.open(path).convert("L"), dtype=np.float64)
h, w = img.shape
yy, xx = np.mgrid[0:h, 0:w]
t = np.deg2rad(pa)
dx, dy = xx - cx, yy - cy
major = dx * np.cos(t) + dy * np.sin(t)
minor = -dx * np.sin(t) + dy * np.cos(t)
r = np.sqrt(major**2 + (minor / q) ** 2)  # semi-major axis of the ellipse through each pixel

sky = img[sy:sy + ss, sx:sx + ss]
print(f"sky median {np.median(sky):.1f}  sky std {sky.std():.2f}  (patch {ss}x{ss} at {sx},{sy})")
print("r_inner r_outer  median")
for r0 in np.arange(0, rmax, step):
    m = (r >= r0) & (r < r0 + step)
    if m.any():
        print(f"{r0:6.0f} {r0 + step:6.0f}  {np.median(img[m]):6.1f}")
```

Run it on every variant with the same arguments. Put the columns next to each other. If bright stars are inside the annuli, mask them out. Medians ignore a few stars, but not many. Measure the sky patch on the same image you profile.

## Worked example: M81 haze

Data: ZWO Seestar S30 Pro, 30 s subs, Bortle 6, 211 subs (1 h 46 min), field with M81 and M82. The user reported "a really weird haze around each of the galaxies, lots of haloing", but the sky was darker than before. The medians are for elliptical annuli from 200 to 680 px outward from M81.

| Variant | Glow next to the galaxy | Far sky | Sky noise |
|---|---|---|---|
| Default look, black 0.05 | 23 | 21 | 9.1 |
| Strong sky-only denoise and hard black point 0.10 | 15 (plateau out to about 420 px) | 7 | 5.9 |
| Same, after the two fixes | 13 | 11 | 1.1 |

Reading it:

- The default variant fell smoothly. The real galaxy glow (from the variant with no sky treatment) falls only about 2 levels over that range.
- The second variant held a plateau near 15 out to about 420 px and then dropped to 7. That is a step, not a falloff, so it is a processing artefact. The profile turned an impression ("hazy") into a radius and a size.
- The third variant removed the step. The halo was not fully gone (13 against a far sky of 11), and the faintest outer arms became a little softer. State that cost.

## Find the stage that introduced it

Do not add a setting until you know where the problem starts.

1. Save the output of every stage (linear stack, background-subtracted, colour-calibrated, denoised, stretched, final).
2. Quick-stretch each output with the same curve. Look at the same crop of each. The first stage where the problem appears is the cause.
3. If the problem appears only at the end, check each blend and mask. Use a preview of the mask itself (white where the blend uses one variant).
4. Run the radial profile on the stage outputs, not only the final image.

In the M81 case, the haze was absent in the variant with no sky tricks. The haze appeared when the blend combined two differently denoised variants. So the cause was in the sky treatment. It had two parts, the blend and the hard black point (see the halo entry in [astro-artifact-diagnosis](../astro-artifact-diagnosis/SKILL.md)).

## Know when integration beats processing

If the data is too noisy to hold a stretch, no setting fixes it. A single 29 minute night of M81 was too noisy to tune into a good image. A second night (total 1 h 46 min) did more than any setting. Before a long tuning session, ask whether more subs are available. Check the noise in an empty patch of the linear stack. If the sky grain is the main complaint and the stack holds only a few tens of minutes, recommend more integration time. Say so in the report.

## Check framing before cropping

Crop from a quick stretch of the stack, not from the raw frame. On a Seestar run, the scope centred on M110. M31 sat off to one side, and its disk was cut. Look at the whole stack. Locate the target and any companions. Then pick the crop. In darkroom, the framing setting is `[stack] framing` (`min`, `cog`, `max`). The crop settings are `[finish] crop`, `crop_center` and `crop_scale`. Do not remove a bright companion by accident when you crop.

## Other checks before you finish

- Dark frames: if the subs and the master dark have different temperatures, expect hot pixels. In this project, the only master dark was 11 to 15 C warmer than the subs. Look for isolated bright pixels at 1:1 before you publish.
- Gradient: early-evening subs (target low, sky not fully dark) have a strong gradient. Check the sky in a coarse grid after background removal.
- Sky depth is a matter of taste. Published advice suggests that you keep the sky near 22 to 30 out of 255, so that faint outer light survives. In the M81 case, the user preferred about 11. Offer the default. Let the user choose. A black point that put the sky at 5 began to crush the outer arms. It also made the sky blotchy.

## Report

End with a short report:

1. The result, and how it compares with what the user had.
2. The variants you rendered, the one you chose, and what was wrong with each other variant (halo, crushed arms, white core, grain).
3. The numbers: sky median, sky noise, and the profile step size before and after.
4. What remains: any halo left, any softness, any cosmetic colour work.
5. What more integration time would do, when that applies.

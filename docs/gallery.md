# Gallery

Targets processed with darkroom, with the settings that differ from the defaults. Every image here is a JPEG rebuilt from pixel data, with no metadata.

I made these images with the earlier Python version of darkroom, which stacked with Siril. I have not remade them with the Rust version, so a Rust run on the same subs will differ in detail. The finishing settings listed here still exist under the same names.

I took M31, M42 and M81/M82 from the same suburban site, under a Bortle 6 sky. A light-pollution atlas puts its brightness at about 19.3 mag/arcsec². I did not measure it. The scope is a ZWO Seestar S30 Pro in equatorial mode: 160 mm focal length and a Sony IMX585 one-shot-colour sensor. Calibration used its own 5-frame master dark, with no flats or bias.

## M31, the Andromeda Galaxy

![M31, the Andromeda Galaxy, with M32 below the core and M110 at upper right, running diagonally across a dense star field.](images/m31_final.jpg)

ZWO Seestar S30 Pro at gain 200, Bortle 6: three nights, 1,207 subs of 30 s, 10 h 4 min in total (see [two nights](#two-nights) and [three nights](#three-nights) below). Galaxy look, `crop = "2:3"`, and the optional deconvolution stage at `strength = 0.5` with the PSF measured from the image (2.5 px), plus these changes from the look's defaults:

```toml
[denoise]
strength = 0.6                 # the galaxy
sky_strength = 0.9             # the sky, blended in after the stretch

[stretch]
method = "ghs"                 # keeps the core from blowing out to white
balance = "0.92,0.90,1.18"     # cooler tint before the stretch

[finish]
black = 0.06                   # darker sky (about 19/255 instead of 31)
sharpen = 0.8
sharpen_radius = 25            # local contrast: clears the hazy look
blue_shift = 1                 # purple disk -> blue
core_white = 0.75              # yellow core -> cream-white
```

The balance, `blue_shift` and `core_white` are cosmetic. I chose them to look like the popular processed versions of M31, and did not measure them. With the galaxy look's defaults the core is yellow and the disk purple-grey. See [tuning](tuning.md#colour-and-sharpening).

The image also uses two denoise strengths, `[denoise] strength = 0.6` and `sky_strength = 0.9`, as described under [M42](#m42-the-orion-nebula). The galaxy and M110 come from the 0.6 version and the sky from the 0.9 version. The two are joined after the stretch through a brightness mask. (I first made these images by hand, before the setting existed.)

On M31 the gain is small, because ten hours left the sky almost free of noise already. Against the 0.6 run alone, the disk has about 11% more colour: 29.8 against 26.8, as max minus min of R, G and B. The faint outer disk has about 12% less noise at the same brightness.

![Three pairs of 1:1 crops from M31. Left of each pair, "before": the core is a bright white disc and the dust lanes are soft. Right, "core 0.3 + deconv 0.5": the core fades smoothly with no white disc, and the dust lanes and stars are slightly crisper. The bottom pair shows M110, whose core is also less washed out.](images/m31_core_deconv.jpg)

These are full-size crops of the core, the dust lanes beside it and M110, from the first night alone. They show the image before and after the two additions from November 2026. Core compression (`[finish] core = 0.3`, now the galaxy look's default) leaves no pixel in the centre clipped. Before it, 7% of the centre 60 pixels across was at 98% brightness or more. Deconvolution makes the dust lanes and stars slightly crisper.

Both versions still show the blotchy texture in the faint outer disk. It comes from too little integration time, and a stronger denoise did not remove it. See [history](history.md#core-compression).

![Three panels of the same M31 field. Left, "one 30 s sub": a grey frame where only the bright core and a few stars are visible. Middle, "stacked, quick stretch": the full galaxy and its satellites appear, mostly neutral in colour. Right, "finished": the final processed image.](images/m31_progression.jpg)

From one 30 s sub to the stack and the finished image. The middle panel is the stack with only a quick stretch.

### Two nights

The first night (15 November) gave 404 subs of 30 s under a dark sky, all of them usable. The second night (20 November) gave 827 subs under an 84% Moon, 34° from M31. The sky was 1.6 to 2 times brighter, each frame was about 30% noisier, and stars were about 15% wider (5.2 against 4.5 pixels).

I scored every sub for M31's altitude, the Sun's altitude, sky level, noise, star count and star size. All 404 subs from the first night went into one folder. So did the 487 from the second night taken before M31 dropped below 35°. After that the star count halved, and the last frames were in dawn light. The stack kept 734 of the 891, 6 h 7 min in total.

Against the first night alone, the signal-to-noise ratio of the stack rose by about 18%. It went from 5.6 to 6.6 in the faint outer disk and from 19.5 to 23.2 in the bright disk. The moonlit frames add less than dark ones, so the gain is less than the 30% that the sky noise alone predicted. The outer disk is a little smoother, with less colour mottling. At the size of the image above, the two versions are hard to tell apart.

Colour calibration matched the first night's (factors 0.715 / 1.000 / 0.956). The area both nights cover is about 7% smaller than one night's, so the 2:3 crop is too.

### Three nights

A third night (7 December) gave 576 subs of 30 s with a 4% Moon below the horizon. M31 stayed between 36° and 90° and the Sun was below −23° for every frame, so all of them went into the folder. The sky level in the raw frames was about 8% above the first night's, far below the moonlit second night's. The stack kept 1,207 of the 1,467 subs, 10 h 4 min in total. The settings were the same as above.

![Two versions of M31 side by side. Left, "two nights, 6 h 7 min". Right, "three nights, 10 h 4 min": the faint outer disk reaches further, the star clouds along the disk are more distinct, and the frame is slightly tighter around the galaxy.](images/m31_three_nights.jpg)

Against the two-night stack, the signal-to-noise ratio rose by 26 to 40% along the disk:

- bright disk: 26 to 27 before, about 35 after
- outer disk: 9.5 to 11 before, 13 to 14 after
- faint northeast end: 4.1 before, 5.5 after

I measured it on the colour-calibrated linear stacks, in 60-pixel boxes at the same sky positions. The measure is the median above the sky divided by the pixel-to-pixel noise. Integration time alone predicts 28%. The gain is a little larger because the new frames are moonless. A third of the two-night set was taken under the Moon.

In the image, the faint outer disk reaches further and the star clouds in the disk are easier to separate. At 1:1 the texture of the outer disk is smoother.

Colour calibration moved little (factors 0.737 / 1.000 / 0.932). The area all three nights cover is 1476 × 3377 pixels, against 1589 × 3497 for two, because each night's framing was a little different. The galaxy fills more of the 2:3 crop, so two corners of the image above are now galaxy halo rather than sky.

## M42, the Orion Nebula

![The Orion Nebula: a pink and white cloud with dark lanes, the four Trapezium stars visible in its bright centre, and the blue Running Man Nebula above it, in a field of stars.](images/m42_final.jpg)

ZWO Seestar S30 Pro at gain 200, Bortle 6, two nights (7 and 8 December) through the IR-cut filter rather than the dual-band LP filter. The LP filter would have removed most of the blue reflection nebulae, such as the Running Man (NGC 1977) at the top. Broadband data also lets SPCC calibrate the colour as it does for galaxies. M42 never climbs above 42° from the site, so only subs taken above about 25° went into the folder: 301 of 432 from the first night (below 25° the sky grew up to 1.7 times brighter) and all 515 from the second, whose [plan](planning.md) ended as M42 reached 25°. The stack kept 714 of the 816, 5 h 57 min in total.

The second night more than doubled the integration. Against the one-night stack (262 frames, 2 h 11 min), the sky noise in the linear stack fell from 0.000175 to 0.000112, and the signal-to-noise of the bright nebula rose by 1.61 times. The square root of the frame ratio predicts 1.65. In the image, the sky is smoother and the brown dust at the edges of the frame shows more clearly. The bright nebula changed little.

Nebula look, plus:

```toml
[denoise]
strength = 0.6                 # the nebula
sky_strength = 0.9             # the sky, blended in after the stretch (see below)

[stretch]
method = "ghs"                 # asinh blew the Trapezium region out to white

[finish]
crop = "2:3"
core = 0.5
mid = 0.38
black = 0.13                   # darker sky
sat = 2.0
sharpen = 0.8
sharpen_radius = 25            # local contrast on the gas structure
```

I tuned the nebula look on dual-band mosaics. On broadband M42 its asinh stretch turned the centre into a white disc, even with `core = 0.5`. GHS kept the gas around the Trapezium and the four stars themselves, and the large-radius sharpen restored the contrast that GHS removes.

The look's brighter background (`target_bg = 0.15`, against 0.10 for galaxies) is there to show faint outer gas. Much of the dark area around M42 is in fact dust. On the first night's 2 h 11 min, with M42 at 25 to 42° and through far more air than M31 at the zenith, the sky was grainy.

On that night's data, a strength of 0.9 cut the noise in a patch of empty sky by 40%, from 10.9 to 6.4 levels out of 255. It also showed dust that was lost in the grain at 0.6. But the nebula was paler. Its average colour fell from 44.9 to 37.1 (max minus min of R, G and B, out of 255).

The cause was the stretch, not the smoothing. With less noise in the sky the autostretch stretched harder, which lifted the bright nebula toward white. So a blend of the two denoised images through a brightness mask before the stretch changed nothing, because the sky sets the stretch.

So the image above uses `[denoise] sky_strength = 0.9` next to `strength = 0.6`. With this setting:

1. darkroom denoises at both strengths.
2. It stretches each version on its own.
3. It blends the stretched images through a soft mask made from the 0.9 image's brightness. The mask is 0 on the sky and 1 on the nebula, the Running Man and the bright stars, blurred over 6 pixels.
4. StarNet and `finish` then run on the blend.

The nebula keeps the 0.6 version's colour and contrast: 44.9 and 51 before, 45.0 and 49 after. The sky keeps the 0.9 version's noise (6.4). No seam shows at 1:1. I first made the image by hand this way. The setting gives the same `stretched.tif`, pixel for pixel.

![The same field of M42 side by side. Left, "Seestar in-app stack (946 frames, 2 nights)": a faint nebula with a white, blown-out centre and little outer gas. Right, "darkroom (714 frames, 2 nights)": the Trapezium region, much more of the outer gas and dark dust, and the blue Running Man Nebula.](images/m42_seestar_vs_darkroom.jpg)

On the left is the Seestar app's own stack of both nights. After each night the app had a stack of that session only (430 and 497 frames). Its Deep Sky Stack tool (Post-Processing in the app) then restacked all 947 saved subs on the telescope in about an hour, and kept 946. That includes the 131 low subs from the first night that darkroom left out. The app's stack has no plate solution, so I plate-solved it with Siril, and it is resampled onto darkroom's field through the two solutions.

What was not fixed:

- The Trapezium stars and the brightest gas around them are saturated in every 30 s sub (about 750 pixels a frame). A second night does not change that. The core detail above is what survives it. A proper HDR image would need a set of short exposures.
- SPCC reported its usual "imprecise solution" warning, with 934 stars and factors 0.653 / 0.959 / 1.000.
- The bottom corners of the frame are about 12/255 brighter than the top ones. Some of that is dust below the nebula and some is a leftover gradient.

## M81 and M82 (work in progress)

![The galaxies M81 and M82 in a star field. M81, below centre, is a yellow-white spiral seen at an angle, with its arms faint around a bright core. M82, near the top, is a thin edge-on galaxy crossed by a dark dust lane.](images/m81_m82_final.jpg)

This target is still in progress. It has one night so far, and I plan to add more.

ZWO Seestar S30 Pro at gain 200, Bortle 6, through the IR-cut filter: one night (8 December) after M42 set, from 3:32 to 5:50 am. Siril kept 167 of 191 subs of 30 s, 1 h 24 min in total. The sky brightened by only about 7% toward dawn, so no subs were left out. The galaxy look's defaults are unchanged. The only setting is the crop around the two galaxies:

```toml
[finish]
crop = "404,970,1200,1600"     # M81 and M82; the full frame also holds NGC 3077 and a fourth, smaller galaxy
```

The plan named the target `M 81`, but the Seestar filed the subs as `NGC 3031`, M81's catalogue name.

What it shows so far:

- The background is even across the frame (23 to 26 out of 255) and neutral.
- M81's inner spiral arms and M82's dust lane are visible.
- Stars are round to the corners.

What one night does not yet show:

- M81's faint outer arms.
- The red hydrogen plumes above and below M82. Through the IR-cut filter from a Bortle 6 sky these need many hours.

SPCC reported its usual "imprecise solution" warning, with 1468 stars and factors 0.732 / 1.000 / 0.959. The master dark was 14.8 °C warmer than the subs.

## M13, the Hercules Cluster

![The globular cluster M13: a dense ball of yellow-white stars with a resolved edge, in a square crop with a few field stars.](images/m13_final.jpg)

ZWO Seestar S30 Pro: 15 of 18 subs of 30 s, 7.5 minutes in total, cut short by cloud. It uses the cluster look, which keeps the stars and skips StarNet. The crop is `crop = "1:1"` with `crop_scale = 0.45`, because the cluster is small in the frame. With so little integration time the sky is noisy at full size.

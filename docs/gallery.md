# Gallery

Targets processed with darkroom, with the settings that differ from the defaults. Every image here is a JPEG rebuilt from pixel data, with no metadata.

## M31, the Andromeda Galaxy

![M31, the Andromeda Galaxy, with M32 below the core and M110 at upper right, running diagonally across a dense star field.](images/m31_final.jpg)

ZWO Seestar S30 Pro at gain 200: three nights, 1,207 subs of 30 s, 10 h 4 min in total (see [two nights](#two-nights) and [three nights](#three-nights) below). Galaxy look, `crop = "2:3"`, and the optional deconvolution stage at `strength = 0.5` with the PSF measured from the image (2.5 px), plus these changes from the look's defaults:

```toml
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

The balance, `blue_shift` and `core_white` are cosmetic: they were chosen to look like the popular processed versions of M31, not measured. With the galaxy look's defaults the core is yellow and the disk purple-grey; see [configuration](configuration.md#colour-and-sharpening).

![Three pairs of 1:1 crops from M31. Left of each pair, "before": the core is a bright white disc and the dust lanes are soft. Right, "core 0.3 + deconv 0.5": the core fades smoothly with no white disc, and the dust lanes and stars are slightly crisper. The bottom pair shows M110, whose core is also less washed out.](images/m31_core_deconv.jpg)

Full-size crops of the core, the dust lanes beside it and M110 from the first night alone, before and after the two additions from November 2026. Core compression (`[finish] core = 0.3`, now the galaxy look's default) leaves no pixel in the centre clipped; before it, 7% of the centre 60 pixels across was at 98% brightness or more. Deconvolution makes the dust lanes and stars slightly crisper. The blotchy texture in the faint outer disk is still there in both: it comes from too little integration time, and a stronger denoise did not remove it. See [history](history.md#core-compression).

### Two nights

The first night (15 November) gave 404 subs of 30 s under a dark sky, all of them usable. The second (20 November) gave 827, under an 84% Moon 34° from M31: the sky was 1.6 to 2 times brighter, each frame about 30% noisier, and stars about 15% wider (5.2 against 4.5 pixels). Every sub was scored for M31's altitude, the Sun's altitude, sky level, noise, star count and star size. All 404 from the first night and the 487 from the second taken before M31 dropped below 35° went into one folder; after that the star count halved and the last frames were in dawn light. Siril kept 734 of the 891, 6 h 7 min in total.

Against the first night alone, the signal-to-noise ratio of the stack rose by about 18%: from 5.6 to 6.6 in the faint outer disk and from 19.5 to 23.2 in the bright disk. The moonlit frames count for less than dark ones, so this is less than the 30% the sky noise alone predicted. The outer disk is a little smoother, with less colour mottling; at the size of the image above the two versions are hard to tell apart. Colour calibration matched the first night's (factors 0.715 / 1.000 / 0.956). The area both nights cover is about 7% smaller than one night's, so the 2:3 crop is too.

### Three nights

A third night (7 December) gave 576 subs of 30 s with a 4% Moon below the horizon. M31 stayed between 36° and 90° and the Sun was below −23° for every frame, so all of them went in. The sky level in the raw frames was about 8% above the first night's, far below the moonlit second night's. Siril kept 1,207 of the 1,467 subs, 10 h 4 min in total, and the settings were the same as above.

![Two versions of M31 side by side. Left, "two nights, 6 h 7 min". Right, "three nights, 10 h 4 min": the faint outer disk reaches further, the star clouds along the disk are more distinct, and the frame is slightly tighter around the galaxy.](images/m31_three_nights.jpg)

Against the two-night stack, the signal-to-noise ratio rose by 26 to 40% along the disk: from 26 to 27 to about 35 in the bright disk, from 9.5 to 11 to 13 to 14 in the outer disk, and from 4.1 to 5.5 at the faint northeast end. It was measured on the colour-calibrated linear stacks, in 60-pixel boxes at the same sky positions, as the median above the sky divided by the pixel-to-pixel noise. Integration time alone predicts 28%. The gain is a little larger because the new frames are moonless, while a third of the two-night set was taken under the Moon. In the image, the faint outer disk reaches further and the star clouds in the disk are easier to separate. At 1:1 the texture of the outer disk is smoother. Colour calibration moved little (factors 0.737 / 1.000 / 0.932). The area all three nights cover is 1476 × 3377 pixels, against 1589 × 3497 for two, because each night's framing was a little different. The galaxy fills more of the 2:3 crop, so two corners of the image above are now galaxy halo rather than sky.

## M42, the Orion Nebula

![The Orion Nebula: a pink and white cloud with dark lanes, the four Trapezium stars visible in its bright centre, and the blue Running Man Nebula above it, in a field of stars.](images/m42_final.jpg)

ZWO Seestar S30 Pro at gain 200, one night (8 December) through the IR-cut filter rather than the dual-band LP filter. The LP filter would have removed most of the blue reflection nebulae (the Running Man, NGC 1977, at the top), and broadband data lets SPCC calibrate the colour as it does for galaxies. M42 never climbs above 42° from the site, so the 301 of 432 subs taken above 25° went into the folder. Below that the sky grew up to 1.7 times brighter. Siril kept 262, 2 h 11 min in total.

Nebula look, plus:

```toml
[stretch]
method = "ghs"                 # asinh blew the Trapezium region out to white

[finish]
crop = "2:3"
core = 0.35
mid = 0.38
black = 0.07
sharpen = 0.8
sharpen_radius = 25            # local contrast on the gas structure
```

The nebula look was tuned on dual-band mosaics. On broadband M42 its asinh stretch turned the centre into a white disc, even with `core = 0.5`. GHS kept the gas around the Trapezium and the four stars themselves, and the large-radius sharpen restored the contrast GHS takes out. A saturation of 1.7 instead of the look's 1.5 made little difference and was not kept.

What was not fixed:

- The Trapezium stars and the brightest gas around them are saturated in every 30 s sub (about 750 pixels a frame). The core detail above is what survives that. A proper HDR image would need a set of short exposures.
- SPCC reported its usual "imprecise solution" warning, with 932 stars and factors 0.658 / 0.972 / 1.000.
- The bottom of the frame's sky is about 5/255 brighter than the top.

## M13, the Hercules Cluster

![The globular cluster M13: a dense ball of yellow-white stars with a resolved edge, in a square crop with a few field stars.](images/m13_final.jpg)

ZWO Seestar S30 Pro: 15 of 18 subs of 30 s, 7.5 minutes in total, cut short by cloud. Cluster look, which keeps the stars and skips StarNet; `crop = "1:1"` with `crop_scale = 0.45`, because the cluster is small in the frame. With so little integration time the sky is noisy at full size.

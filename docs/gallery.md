# Gallery

Targets processed with darkroom, with the settings that differ from the defaults. Every image here is a JPEG rebuilt from pixel data, with no metadata.

I made these images with the Rust version in December 2026, with optional [highlight protection and colour noise reduction](tuning.md#highlight-protection-and-colour-noise-reduction). The new 1:1 pairs show the previous finish on the left and the updated finish on the right. Open each pair at full size to see the difference. M13 is the exception: its raw subs are gone (see [below](#m13-the-hercules-cluster)). Some measurements in the text come from the Python version's stacks, and say so. [Rust and Python](#rust-and-python) compares the two versions' results, and [benchmarks](benchmarks.md) their speed.

I took M31, M42 and M81/M82 from the same suburban site, under a Bortle 6 sky. A light-pollution atlas puts its brightness at about 19.3 mag/arcsec². I did not measure it. The scope is a ZWO Seestar S30 Pro in equatorial mode: 160 mm focal length and a Sony IMX585 one-shot-colour sensor. Calibration used its own 5-frame master dark, with no flats or bias.

The [Mac walkthrough](../macos/README.md#from-exposures-to-a-photograph) uses a shorter Orion Nebula stack with 31 frames and stars kept. The [M42 image below](#m42-the-orion-nebula) uses 703 frames.

## M31, the Andromeda Galaxy

![M31, the Andromeda Galaxy, running diagonally across a dense star field: a cream-gold core, a golden inner disk with brown dust lanes, and fainter lilac outer arms with the blue star cloud NGC 206, with M32 below the core and M110 at upper right.](images/m31_final_2026-12-12.jpg)

ZWO Seestar S30 Pro at gain 200, Bortle 6: three nights, 1,178 subs of 30 s, 9 h 49 min in total (see [two nights](#two-nights) and [three nights](#three-nights) below). Galaxy look, `crop = "2:3"`, and the optional deconvolution stage at `strength = 0.5` with the PSF measured from the image (2.5 px), plus these changes from the look's defaults:

```toml
[denoise]
strength = 0.6                 # the galaxy
sky_strength = 0.9             # the sky, blended in after the stretch

[stretch]
method = "ghs"                 # keeps the core from blowing out to white

[finish]
mid = 0.40                     # a little brighter, for the outer disk
sat = 2.0                      # more of the measured colour
yb = 2.1
hdr = 0.3                      # a gradient in the core instead of a white centre
black = 0.06                   # darker sky
sharpen = 0.8
sharpen_radius = 25            # local contrast: clears the hazy look
core_white = 0.75              # yellow core -> cream
chroma = 0.60
```

![M31 at 1:1. The dust lanes retain their shape as the small coloured speckles in the disk soften on the right.](images/m31_detail_2026-12-12.jpg)

The colour is SPCC's, with more saturation. The golden core and the bluer outer arms and star cloud NGC 206 are in the data. `yb` and `core_white` are cosmetic: they push yellow and blue apart inside the galaxy and take some colour out of the brightest part of the core.

An earlier version of this image used `balance = "0.92,0.90,1.18"` and `blue_shift = 1` to make the disk blue-violet, like many popular processed M31 images. The balance multiplies every pixel, and `neutral` only removes the sky's colour, so the stars turned blue too: 20% of the bright stars came out blue-dominant and 1% red. Without the tint, the stars keep the colours SPCC measured. They still look bluer than the galaxy, whose light comes mostly from old, red stars. See [tuning](tuning.md#colour-and-sharpening).

The image also uses two denoise strengths, `[denoise] strength = 0.6` and `sky_strength = 0.9`, as described under [M42](#m42-the-orion-nebula). The galaxy and M110 come from the 0.6 version and the sky from the 0.9 version. The two are joined after the stretch through a brightness mask. (I first made these images by hand, before the setting existed.)

On M31 the gain is small, because ten hours left the sky almost free of noise already. Against the 0.6 run alone, the disk has about 11% more colour: 29.8 against 26.8, as max minus min of R, G and B. The faint outer disk has about 12% less noise at the same brightness.

![Three pairs of 1:1 crops from M31. Left of each pair, "before": the core is a bright white disc and the dust lanes are soft. Right, "core 0.3 + deconv 0.5": the core fades smoothly with no white disc, and the dust lanes and stars are slightly crisper. The bottom pair shows M110, whose core is also less washed out.](images/m31_core_deconv.jpg)

These are full-size crops of the core, the dust lanes beside it and M110, from all three nights. They show the image before and after the two additions from November 2026. The measurement below is from the Python version on the first night alone. Core compression (`[finish] core = 0.3`, now the galaxy look's default) leaves no pixel in the centre clipped. Before it, 7% of the centre 60 pixels across was at 98% brightness or more. Deconvolution makes the dust lanes and stars slightly crisper.

Both versions still show the blotchy texture in the faint outer disk. It comes from too little integration time, and a stronger denoise did not remove it. See [history](history.md#core-compression).

![Three panels of the same M31 field. Left, "one 30 s sub": a grey frame where only the bright core and a few stars are visible. Middle, "stacked, quick stretch": the full galaxy and its satellites appear, mostly neutral in colour. Right, "finished": the final processed image.](images/m31_progression.jpg)

From one 30 s sub to the stack and the finished image. The middle panel is the stack with only a quick stretch.

### Two nights

The first night (15 November) gave 404 subs of 30 s under a dark sky, all of them usable. The second night (20 November) gave 827 subs under an 84% Moon, 34° from M31. The sky was 1.6 to 2 times brighter, each frame was about 30% noisier, and stars were about 15% wider (5.2 against 4.5 pixels).

I scored every sub for M31's altitude, the Sun's altitude, sky level, noise, star count and star size. All 404 subs from the first night went into one folder. So did the 487 from the second night taken before M31 dropped below 35°. After that the star count halved, and the last frames were in dawn light. The Rust stack kept 715 of the 891, 5 h 58 min in total (the Python version kept 734).

On the Python version's stacks, against the first night alone, the signal-to-noise ratio of the stack rose by about 18%. It went from 5.6 to 6.6 in the faint outer disk and from 19.5 to 23.2 in the bright disk. The moonlit frames add less than dark ones, so the gain is less than the 30% that the sky noise alone predicted. The outer disk is a little smoother, with less colour mottling. At the size of the image above, the two versions are hard to tell apart.

The area both nights cover is about 7% smaller than one night's, so the 2:3 crop is too.

### Three nights

A third night (7 December) gave 576 subs of 30 s with a 4% Moon below the horizon. M31 stayed between 36° and 90° and the Sun was below −23° for every frame, so all of them went into the folder. The sky level in the raw frames was about 8% above the first night's, far below the moonlit second night's. The stack kept 1,178 of the 1,467 subs, 9 h 49 min in total (the Python version kept 1,207). The settings were the same as above.

![Two versions of M31 side by side. Left, "two nights, 5h 58m". Right, "three nights, 9h 49m". At this size the two look almost the same; the three-night version's faint outer disk is slightly smoother.](images/m31_three_nights.jpg)

On the Python version's stacks, against the two-night stack, the signal-to-noise ratio rose by 26 to 40% along the disk:

- bright disk: 26 to 27 before, about 35 after
- outer disk: 9.5 to 11 before, 13 to 14 after
- faint northeast end: 4.1 before, 5.5 after

I measured it on the colour-calibrated linear stacks, in 60-pixel boxes at the same sky positions. The measure is the median above the sky divided by the pixel-to-pixel noise. Integration time alone predicts 28%. The gain is a little larger because the new frames are moonless. A third of the two-night set was taken under the Moon.

In the image, the faint outer disk reaches further and the star clouds in the disk are easier to separate. At 1:1 the texture of the outer disk is smoother.

Colour calibration moved little (factors 0.652 / 0.920 / 1.000 for two nights, 0.696 / 0.941 / 1.000 for three, with blue set to 1). The area all three nights cover is 1714 × 3376 pixels, against 1573 × 3505 for two, because each night's framing was a little different.

## M42, the Orion Nebula

![The Orion Nebula: a pink-magenta cloud with folds of brighter gas around its centre, blue-white outer wings and dark dust lanes, and the blue Running Man Nebula above it, in a field of stars.](images/m42_final_2026-12-12.jpg)

ZWO Seestar S30 Pro at gain 200, Bortle 6, two nights (7 and 8 December) through the IR-cut filter rather than the dual-band LP filter. The LP filter would have removed most of the blue reflection nebulae, such as the Running Man (NGC 1977) at the top. Broadband data also lets SPCC calibrate the colour as it does for galaxies. M42 never climbs above 42° from the site, so only subs taken above about 25° went into the folder: 301 of 432 from the first night (below 25° the sky grew up to 1.7 times brighter) and all 515 from the second, whose [plan](planning.md) ended as M42 reached 25°. The stack kept 703 of the 816, 5 h 52 min in total (the Python version kept 714).

The second night more than doubled the integration. On the Python version's stacks, against the one-night stack (262 frames, 2 h 11 min), the sky noise in the linear stack fell from 0.000175 to 0.000112, and the signal-to-noise of the bright nebula rose by 1.61 times. The square root of the frame ratio predicts 1.65. In the image, the sky is smoother and the brown dust at the edges of the frame shows more clearly. The bright nebula changed little.

Nebula look, plus:

```toml
[denoise]
strength = 0.6                 # the nebula
sky_strength = 0.9             # the sky, blended in after the stretch (see below)

[stretch]
method = "ghs"                 # asinh blew the Trapezium region out to white
highlights = 0.55

[finish]
crop = "0,605,1499,2248"       # same 2:3 field in both versions
chroma = 0.60
core = 0.5
mid = 0.38
black = 0.13                   # darker sky
sat = 2.0
sharpen = 0.8
sharpen_radius = 25            # local contrast on the gas structure
hdr = 0.5                      # structure in the bright centre
green = 0.8                    # no green glow at the Trapezium
```

![M42 at 1:1. The bright stars near the Trapezium have fewer jagged pink and cyan edges on the right.](images/m42_detail_2026-12-12.jpg)

Here both settings changed. In a 128 × 128 patch around the Trapezium, 8,229 pixels hit the maximum in at least one channel of the stretched TIFF. With `highlights = 0.55` that count fell to zero. The final image also uses `chroma = 0.60` to soften colour speckles. See the [measurements for all four fields](history.md#optional-highlight-protection-and-colour-noise-reduction).

`hdr` compresses the bright centre and brings out the folds of gas in it, and `green` removes a green glow at the Trapezium. See [tuning](tuning.md#a-bright-core-with-no-structure-hdr).

I tuned the nebula look on dual-band mosaics. On broadband M42 its asinh stretch turned the centre into a white disc, even with `core = 0.5`. GHS showed more of the gas around the Trapezium, and the large-radius sharpen restored the contrast that GHS removes.

The look's brighter background (`target_bg = 0.15`, against 0.10 for galaxies) is there to show faint outer gas. Much of the dark area around M42 is in fact dust. On the first night's 2 h 11 min, with M42 at 25 to 42° and through far more air than M31 at the zenith, the sky was grainy.

On that night's data, a strength of 0.9 cut the noise in a patch of empty sky by 40%, from 10.9 to 6.4 levels out of 255. It also showed dust that was lost in the grain at 0.6. But the nebula was paler. Its average colour fell from 44.9 to 37.1 (max minus min of R, G and B, out of 255).

The cause was the stretch, not the smoothing. With less noise in the sky the autostretch stretched harder, which lifted the bright nebula toward white. So a blend of the two denoised images through a brightness mask before the stretch changed nothing, because the sky sets the stretch.

So the image above uses `[denoise] sky_strength = 0.9` next to `strength = 0.6`. With this setting:

1. darkroom denoises at both strengths.
2. It stretches both versions with one curve, measured on the 0.6 version.
3. It blends the stretched images through a soft mask made from the 0.9 image's brightness. The mask is 0 on the sky and 1 on the nebula, the Running Man and the bright stars, blurred over 6 pixels.
4. StarNet and `finish` then run on the blend.

In the original blend test, before highlight protection, the nebula kept the 0.6 version's colour and contrast: 44.9 and 51 before, 45.0 and 49 after. The sky keeps the 0.9 version's noise (6.4). No seam shows at 1:1. I first made the image by hand this way. The setting gives the same `stretched.tif`, pixel for pixel.

![The same field of M42 side by side. Left, "Seestar in-app stack (946 frames, 2 nights)": a small nebula with a white, blown-out centre, faint dull red gas and a barely visible Running Man. Right, "darkroom (703 frames, 2 nights)": a pink nebula with folds of gas in its bright centre, much more of the outer gas and dark dust, and the blue Running Man Nebula.](images/m42_seestar_vs_darkroom_2026-12-12.jpg)

On the left is the Seestar app's own stack of both nights. After each night the app had a stack of that session only (430 and 497 frames). Its Deep Sky Stack tool (Post-Processing in the app) then restacked all 947 saved subs on the telescope in about an hour, and kept 946. That includes the 131 low subs from the first night that darkroom left out. The app's stack has no plate solution, so I plate-solved it with Siril, and it is resampled onto darkroom's field through the two solutions.

What was not fixed:

- The Trapezium stars and the brightest gas around them are saturated in every 30 s sub (about 750 pixels a frame). A second night does not change that. `hdr` brings out the gas around them, but the stars themselves would need a set of short exposures.
- SPCC used 1,300 stars, with factors 0.598 / 0.875 / 1.000.
- The bottom corners of the frame are about 11/255 brighter than the top ones. Some of that is dust below the nebula and some is a leftover gradient.

## M81 and M82 (work in progress)

![The galaxies M81 and M82 on a dark, even sky with many small stars. M81, lower centre, is a yellow-white spiral seen at an angle, with blue-grey arms that wind out from a bright core. M82, upper centre, is a thin, cream, edge-on galaxy with a dark dust lane and a reddish centre.](images/m81_m82_final_2026-12-12.jpg)

This target is still in progress. It has two sessions so far, and it needs more hours.

ZWO Seestar S30 Pro at gain 200, Bortle 6, through the IR-cut filter, in two sessions:

- 9 December, 3:32 to 5:49 am, after M42 set: 191 subs of 30 s. The sky brightened by only about 7% toward dawn.
- 9 December, 6:59 to 7:39 pm: 70 subs, at the end of twilight. The sky in these subs was about 2.5 times brighter, and the background step removed a strong gradient.

The stack kept 211 of the 261 subs, 1 h 46 min in total. Galaxy look, plus:

```toml
[denoise]
sky_strength = 1.0             # the strongest denoise on the sky, blended in after the stretch

[stretch]
method = "ghs"                 # keeps M82 and M81's core from clipping

[finish]
chroma = 0.95
hdr = 0.4                      # M82 and M81's core no longer clip to white
black = 0.10                   # darker sky
black_knee = 0.08              # the faint glow fades into the sky without a step
sharpen = 0.5                  # large-radius local contrast for the arms
sharpen_radius = 25
crop = "285,687,1200,1600"     # M81 and M82; the full frame also holds NGC 3077 and a fourth, smaller galaxy
```

![M81 at 1:1. With colour smoothing on the right, the faint spiral arms show less red and blue speckling.](images/m81_m82_detail_2026-12-12.jpg)

The plan named the target `M 81`, but the Seestar filed the subs as `NGC 3031`, M81's catalogue name.

Against the one-night image:

- The sky is darker and smoother: about 10 out of 255 against 23, with noise of 1.7 levels against 7.7 in the emptiest parts. It is even across the frame, within 4 levels, and neutral.
- M81's spiral arms show further out from the core.
- M82 shows more of its faint outer disk.

The first try at these settings left a hazy zone with an edge around each galaxy. [History](history.md#one-curve-for-the-sky-blend-and-a-soft-black-point) describes the cause and the fix. `black_knee` is part of the fix. A brighter stretch turned M82 solid white, so GHS stays. `sharpen` at 0.8 whitened M82 again, so it is 0.5 here. Even so, `finish` clipped 1,144 pixels of M82 to white, and 555 of M81's core. The stretch left them below white, and the midtone, the black point and the sharpening pushed them over. `hdr = 0.4` compresses the bright parts and keeps their detail. It brings M82 down to 21 clipped pixels and M81's core to none, and the dust lane and reddish centre of M82 show. At 0.5 and above, both galaxies looked flat and grey. At 0.3, about 200 pixels of M82 still clipped.

What the data does not yet show:

- M81's faintest outer arms.
- The red hydrogen plumes above and below M82. Through the IR-cut filter from a Bortle 6 sky these need many hours.

SPCC used 1,457 stars, with factors 0.678 / 0.933 / 1.000. The master dark was 14.6 °C warmer than the subs' median temperature.

## M110, a satellite of Andromeda

![M110 above and to the right of Andromeda’s bright core, with M32 below it and the disk of M31 crossing the field diagonally.](images/m110_final_2026-12-12.jpg)

This separate pointing kept 254 of 306 exposures of 30 seconds each, for 2 h 7 min. The automatic crop favoured the bright disk of M31. M110 is the small oval above and to the right of the centre. This version keeps the original framing and deliberately blue colour balance so the only change in the pair is colour smoothing.

![M110 at 1:1. The right panel shows fewer coloured speckles in the faint outer halo. The overall blue tint remains.](images/m110_detail_2026-12-12.jpg)

Galaxy look with these changes:

```toml
[deconv]
strength = 0.5

[stretch]
method = "ghs"
balance = "0.92,0.90,1.18"

[finish]
crop = "2:3"
sharpen = 0.8
sharpen_radius = 25
black = 0.06
blue_shift = 1
core_white = 0.75
chroma = 0.95
```

## M13, the Hercules Cluster

![The globular cluster M13: a dense ball of white-gold stars with a resolved edge, in a square crop with an orange star at left, a bright blue star lower right and a small galaxy in the top-left corner.](images/m13_final.jpg)

ZWO Seestar S30 Pro: 15 of 18 subs of 30 s, 7.5 minutes in total, cut short by cloud. It uses the cluster look, which keeps the stars and skips StarNet. The crop is `crop = "1:1"` with `crop_scale = 0.45`, because the cluster is small in the frame. With so little integration time the sky is noisy at full size. The raw subs are no longer kept, so this image starts from the Python version's background-extracted stack (`bge.fits`). The Rust version ran everything after it: `color`, `denoise`, `stretch` and `finish`.

## Rust and Python

These earlier comparisons used the same subs and settings through both versions, before highlight protection and colour smoothing. The images were resampled onto the same field. The Python version stacked with Siril and ran GraXpert's programs. The Rust version does all of it itself.

![M81 and M82 side by side. Left, "Python version (Siril, GraXpert)"; right, "Rust version". The two are nearly identical.](images/m81_rust_vs_python.jpg)

![M42 side by side. Left, "Python version (Siril, GraXpert)"; right, "Rust version". The two are nearly identical.](images/m42_rust_vs_python.jpg)

![M31 side by side. Left, "Python version (Siril, GraXpert)": a warmer outer disk with stronger dust contrast. Right, "Rust version": the same galaxy with a more violet outer disk.](images/m31_rust_vs_python.jpg)

The two agree closely. The Rust version's colour factors are 8 to 12% lower in red and green than Siril's (see [benchmarks](benchmarks.md#do-the-two-versions-and-the-two-machines-agree)), which shows most in M31's outer disk.

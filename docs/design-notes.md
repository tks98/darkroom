# Design notes

These notes are for people who work on darkroom's code. Users do not need them. [History](history.md) gives the dated record of each change.

Most of this page describes the Python version, which drove Siril and GraXpert. It is kept as history. The sections on Siril, the AppImage, mosaics (the Siril parts), SPCC downloads and SPCC's local catalogue files, and the stack records describe code that the Rust version replaced. The Rust version has its own native stacker, plate solver and SPCC (see the module comments in `src/`). The sections on the mosaic crop, the deconvolution port, maths on empty images and StarNet alternatives still describe ideas that the Rust version keeps, but I have not re-measured their numbers with it.

## Siril behaviour

### Settings saved at the end of a script

siril-cli saves its settings when a script ends. So `set16bits`, `set32bits` and `setext` in darkroom's scripts changed the user's Siril preferences. A run of `set32bits` and `setext fits` on a scratch config left `force_16bit=false` and `extension=.fits` in it.

Every script now runs on a throwaway copy of the settings (`siril-cli -i`). The local SPCC run used this first. I checked it with three runs: a stack, an online SPCC run and a script with `set32bits` and `setext fits`. After them the user's `config.1.4.ini` was unchanged, byte for byte.

Siril still found the SPCC database: `spcc_list` and the online SPCC run worked. Its source shows that it finds the download cache and `spcc_mirrors.json` from its config folder, not from the `-i` file.

### Colour profile on reload

I made the original StarNet input by reloading the stretched FITS file before I saved the TIFF. Siril assigns a colour profile on reload. So a TIFF saved straight from memory has slightly different 16-bit values, up to 11 in 65,535. The stretch script reloads too, so that its output matches the hand-run scripts.

### Linux and the AppImage

- Siril on Linux will not `cd` into a read-only folder. So `stack` links the subs into the work folder when needed.
- Siril's AppImage only finds its Python module when `APPDIR` is set.

I found both in the first full M31 run in the Docker image.

### Linking the subs

Siril's `link` takes `.fit`, `.fits` and `.fts` with `setext fit`. In a test, five subs named `.fits`, `.FTS`, `.fit` and `.Fits` were linked and stacked.

Earlier, the stack ran `link` in the subs folder. So it stacked every `.fit` there, whatever the camera's `sub_glob` said. A folder of `.fits` subs failed. darkroom now links exactly the selected subs into `<work>/process/subs`. The selected subs match `sub_glob`, or else they are every FITS file. `.fit`, `.fits` and `.fts` in any letter case count as FITS.

### Mosaics

I had to discover three things by hand before `[stack] mosaic` worked:

1. Registered frames must be 32-bit. In 16-bit, Siril's overlap normalisation logged thousands of overflow errors. The mosaic was a patchwork of differently coloured tiles.
2. Siril's catalogue server was timing out. One download per frame would have meant minutes of timeouts. So darkroom fetches the stars for the whole field in one query and writes them where Siril looks. Siril then solved without network access.
3. `seqplatesolve` removes the frames it cannot solve from the selection. So a second solve after the catalogue fallback has to select them again.

### The download cache on Linux

On Linux, darkroom first wrote the star lists to `~/.cache/siril/download_cache`. That path was a guess. Siril 1.4.5 keeps its download cache in its config folder: `~/.config/siril/download_cache` (`$XDG_CONFIG_HOME` when set). A plate solve in the Docker image showed this in its "Cannot create catalogue file" line.

The catalogue fallback would still have worked with the wrong path. It would have needed one query and one timeout per pointing.

### SPCC downloads

SPCC reads its star spectra (Gaia DR3 XP sampled) from Siril's servers, Zenodo first. It makes HTTP range requests on every run. When Zenodo answered 5xx or 429, Siril 1.4.5 crashed. It did not try its other servers. A change to put another server first in `spcc_mirrors.json` did not help.

Siril can also read the same catalogue from disk (`-catalog=localgaia`, with the folder in its `core.catalogue_gaia_photo` setting). But the full catalogue is 48 files of up to several GB each. The next section describes how darkroom makes a small local copy instead.

## SPCC's local catalogue files

I read Siril's reader (`src/io/healpix/healpix.cpp` in 1.4.5). It never needs a whole file. A file has three parts:

- a 128-byte header
- an index with one cumulative star count per level-8 HEALPix pixel
- the stars, sorted by pixel

A cone search reads the index entries around the pixels it touches, and then those stars. It only checks that the file is long enough for them.

So the `color` stage builds such files with only the pixels that a field needs. Each file has these parts:

- the real header
- an index in which all other pixels have no stars
- the real records of the pixels fetched

The stage fetches these pixels itself, in Python, from the same servers. It retries with backoff and moves to the next server when one fails. It checks that every star it gets lies in the pixel it asked for. Siril runs on a throwaway copy of its settings (`siril-cli -i`), because a `set` would otherwise stay in the user's configuration.

### The M31 check

I used the 404-sub M31 stack with `bge.fits` unchanged:

- The field came from the header's pointing, with a margin for the solve. It was 597 pixels in one file.
- The fetch took 23 seconds and 18 MB from Zenodo. The file is 15 MB.
- I sent every connection from Siril to a dead proxy. That is enough to make an online SPCC fail (Siril crashed with "Couldn't connect to server").
- On the local copy, SPCC read 4,333 stars and fitted 1,891, with factors 0.717 / 1.000 / 0.942.
- The linear fits were the same as in the earlier online runs. `spcc.fit` was identical, pixel for pixel, to the one from an online run.
- A second run fetched nothing. Siril's own settings file was unchanged.

## Mosaic crop

### Options I tried

The Orion's Belt mosaic (around Alnilam, with the Flame and Horsehead nebulae) has pointings in a diagonal band. The largest upright rectangle with data everywhere was 3737×2373. It kept 52% of the pixels with data, and 39% of the 5017×4582 canvas. I tried three ways to keep more:

- Turn the image before the crop. The best angle was 31.75° and the crop was 4140×2814. That crop kept 69% of the pixels with data, with all three belt stars, the Horsehead and the Flame Nebula inside. The angle search and the resampling took 11 seconds.
- Keep the bounding box of the data. Here that is the whole canvas, 26% of it empty. A smooth background and matching noise fill the empty parts. GraXpert's background extraction coped with it. But the finished picture still has to be a rectangle with data everywhere. So the fill only moves the crop to the end, and every stage would have to track the filled areas.
- Do nothing (`none`), for a crop by hand.

I chose the turn. It became `[stack] mosaic_crop = "rotate"`.

### Resampling

Turning resamples the image once more, with a cubic spline. Stars were about 2% wider and the noise was unchanged. Bilinear resampling would have smoothed the noise by 13% and left a pattern in it. The plate solution turns with the image. Stars found in the result were within 0.04 pixels of where the canvas's solution put them.

### Empty pixels

The Orion's Belt mosaic has one pixel inside the covered area that is exactly 0 in one channel. The crop used to count a pixel with a 0 in any channel as empty. So that one pixel limited the rectangle to 31.75° and 4140×2814 (69% of the pixels with data).

Now a pixel counts as empty only when all its channels are 0. The crop also ignores a small empty patch that data surrounds. On the same stack the crop became 27.5° and 4096×2951 (71%). It still holds the three belt stars, the Horsehead and the Flame Nebula, and it has no empty pixel.

## Deconvolution port

I ported the `deconv` stage from GraXpert 3.1's `deconvolution.py`, the same way as the denoise stage. It runs GraXpert's object deconvolution model (1.0.1) through onnxruntime. I checked the port with strength 0.5 and a PSF of 3.2 pixels:

- On the Apple GPU it matched the same code on the CPU to 2e-6.
- It matched a hand-run prototype that used CoreML's default settings to at most 0.012, and to 7e-7 on average.

The hand-run trial had assumed a PSF of 3.2 pixels. `psf = "auto"` later measured 2.50 pixels on M31 (see [deconv](pipeline.md#deconv)).

## Stack records and skip logic

The stack's record first held only the settings. The skip check compared the dates of the subs that were there. So the stack stayed "up to date" in two cases: a sub was deleted, or a sub dated before the last stack was added.

The record now has the number of selected subs and a digest of their names. For a mosaic, it also has the focal length and pixel size of the plate solve. An older record without them stays up to date until the next real stack.

Records held the darkroom version, but nothing compared it. Each stage now has an algorithm version that the skip check compares. The records also list the versions of Siril, GraXpert, onnxruntime and StarNet used, for reference.

## Maths on empty images

On images with large areas of one level, the maths divided by zero:

- `deconv` normalises each 512-pixel tile by its spread, which is 0 on an empty tile. A 1200 × 1200 image that was empty apart from a 200-pixel square was 86% NaN after the stage. Such tiles are now left unchanged.
- `denoise` divides by each channel's MAD. The MAD is 0 when more than half the channel is one level. The stage now uses a tiny spread there, which leaves that channel practically as it was.
- In `finish`, an image of one level made the sky noise NaN and the whole result NaN. An empty target mask made the yellow/blue step NaN. A nebula that filled the frame left no sky to neutralise. These cases now log what they skip or which fallback they use.

All three stages refuse to write NaN or infinite values.

I checked these fixes on synthetic images and on the stretched NGC 2264 image. The stages below gave results identical, bit for bit, to the code before:

- `finish`, with and without star removal, and with an aspect crop
- `denoise`
- `deconv`

## StarNet alternatives

I tried an open-source alternative to StarNet, starrem2k13 (MIT), on the M31 image and rejected it. It left a ring where nearly every star had been. It also left coloured halos, and a visible seam where its tiles meet.

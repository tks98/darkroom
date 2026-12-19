# Darkroom

Turn a folder of Seestar exposures into a finished deep-sky photograph. **Darkroom for Mac** guides you through choosing frames, stacking, editing and exporting. Add another night later and compare both results without losing your earlier edits.

The same Rust engine powers a **command-line tool** on macOS, Windows and Linux. For automation, the current source also provides an opt-in local **MCP server** that can process approved inputs, compare previews and propose edits.

[Mac beta](#darkroom-for-mac) · [CLI quick start](#quick-start) · [Agent workflow](docs/agent-workflow.md) · [Gallery](docs/gallery.md)

![Two images side by side. Left: M31, the Andromeda Galaxy, with satellite galaxies M32 (below the core) and M110 (upper right), running diagonally with a cream-gold core, a golden inner disk with brown dust lanes and fainter lilac outer arms. Right: M42, the Orion Nebula, a pink-magenta cloud with folds of bright gas at its centre, blue-white outer wings and dark dust, with the blue Running Man Nebula above it.](docs/images/m31_m42_2026-12-12.jpg)

I took both with a Seestar S30 Pro under a Bortle 6 suburban sky (about 19.3 mag/arcsec²). Left, M31: three nights, 9 h 49 min of 30 s subs. Right, M42: two nights, 5 h 52 min. Both were processed with the Rust version. The [gallery](docs/gallery.md) also includes M81/M82, M110 and M13. See the 1:1 crops for examples of [highlight protection and colour noise reduction](docs/tuning.md#highlight-protection-and-colour-noise-reduction).

## Darkroom for Mac

**Beta 1 · Build 21** runs on Apple silicon with macOS Sonoma 14 or later. See the [installation options](docs/install.md#darkroom-for-mac) and [Build 21 notes](docs/releases/macos-0.1.0-beta.1-build.21.md). The test DMG is ad hoc signed and macOS may block it. Back up projects before opening them in the beta.

![Darkroom showing the Orion Nebula after stacking 31 exposures, with the Balanced look selected and JPEG and TIFF export options](docs/images/mac_workspace_beta1_20_2026-12-13.png)

1. Drop in a Seestar S30, S30 Pro or S50 folder. Review the frames and click **Process**. Already have an image? [Import a photograph](macos/README.md#import-a-photograph).
2. Click a look, compare with **B**, and save versions with **⌘S**. Use Guide, curves or selective edits to refine the result.
3. Export with **⌘E**. To combine sessions, [add observations](macos/README.md#living-projects) and compare nights.

First launch checks for GraXpert models and Siril colour profiles. Allow about 700 MB for a fresh setup. Darkroom processes your images locally without either application. StarNet is optional. Build 21 also [trims noisy mosaic edges](docs/usage.md#mosaics) and saves the wider stack.

## Compared with the Seestar's own stack

![Side-by-side comparison of the same field of M31. Left, labelled "Seestar in-app stack (402 frames, 1 night)": a grey-beige galaxy with a bright core, faint low-contrast dust lanes and a brown-grey sky. Right, labelled "darkroom (1178 frames, 3 nights)": the same galaxy with a cream-gold core, a golden inner disk, lilac outer arms, clearer brown dust lanes and a darker, more neutral background.](docs/images/m31_seestar_vs_darkroom_2026-12-12.jpg)

![Side-by-side comparison of the same field of M42. Left, labelled "Seestar in-app stack (946 frames, 2 nights)": a small nebula with a white, blown-out centre, faint dull red gas and a barely visible Running Man. Right, labelled "darkroom (703 frames, 2 nights)": a pink nebula with folds of gas in its bright centre, much more of the outer gas and dark dust, and the blue Running Man Nebula.](docs/images/m42_seestar_vs_darkroom_2026-12-12.jpg)

The M31 comparison sets the app's stack of one night against darkroom's three. The M42 one uses two nights on both sides, because the app's Deep Sky Stack can restack saved subs from several sessions. Most of the difference came from three steps: Gaia colour calibration, denoising before the stretch, and a separate star layer. M31's colour is the calibrated colour with more saturation. Only the cream core and the stronger yellow and blue contrast inside the galaxy are cosmetic. [Tuning](docs/tuning.md#colour-and-sharpening) explains it.

## How it works

darkroom runs seven stages. Each stage reads the previous stage's output from a work directory:

1. `stack`: Native Rust + `wgpu` GPU stacker (Metal / DX12 / Vulkan, or Rayon CPU fallback) calibrates, RCD-debayers, aligns and Winsorized-sigma stacks the subs (plus native multi-pointing mosaic stacking).
2. `bge`: Direct ONNX inference with GraXpert's background-extraction model removes the sky gradient.
3. `color`: Native local TAN-WCS plate solver + spectrophotometric colour calibration (SPCC) against ESA Gaia DR3 XP star spectra that darkroom fetches once for each part of the sky and keeps (`darkroom catalog`), with Siril's SPCC database of sensor and filter curves.
4. `denoise`: Direct ONNX inference with GraXpert's denoise model (CoreML on macOS, DirectML on Windows, optional CUDA on NVIDIA, or CPU).
5. `stretch`: Native `asinh` or Generalized Hyperbolic Stretch (`ghs`) + linked autostretch and HSL saturation, with optional highlight protection.
6. `starnet`: Optional external [StarNet](https://www.starnetastro.com) CLI separates the stars from the target.
7. `finish`: Native Rust star reduction, core and HDR compression of bright regions, sharpening, a soft black point, sky neutralisation, green removal, cropping, Oklab colour grading and optional colour noise reduction.

An optional `deconv` stage sharpens the linear image with GraXpert's deconvolution ONNX model. darkroom skips a stage when its output is up to date. A change to a finishing setting therefore reruns only the last stage or two. [How it works](docs/pipeline.md) has the details.

## Quick start

**Command line.** The stable v2.0.0 archives contain the CLI. Build from this source for the latest features, including `sky` and `mcp`. Neither workflow requires Python, Siril or the GraXpert application. StarNet is optional.

The [releases page](https://github.com/tks98/darkroom/releases) has ready-built programs for macOS on Apple Silicon, Windows and Linux (see [install](docs/install.md#download-a-release)). To build from source, you need [rustup](https://rustup.rs) on macOS, Windows, or Linux. The repository pins Rust 1.86 in `rust-toolchain.toml`, and rustup installs it on the first build.

```sh
git clone https://github.com/tks98/darkroom.git
cd darkroom
cargo build --release
# Optional: enable NVIDIA CUDA execution provider on Windows/Linux:
# cargo build --release --features cuda

# Download GraXpert ONNX models + SPCC database (SHA-256 verified):
./target/release/darkroom fetch-models
# Check GPU, ONNX backends, models, and optional StarNet:
./target/release/darkroom doctor

# Initialise a work directory and run the pipeline:
./target/release/darkroom init --work m31 --subs path/to/lights --dark-library path/to/darklibrary
./target/release/darkroom run  --work m31
```

On macOS/Linux, `bash setup.sh` builds the release binary, links the agent skill, downloads models, and runs `darkroom doctor`. To install `darkroom` onto your `PATH`, run `cargo install --path .`. On Linux or Windows you can also use the [Docker image](docs/docker.md).

Keep the work directory outside the folders that hold your raw images and calibration frames. `init` reads the FITS headers, picks a master dark and writes a `darkroom.toml` you can edit. The first time, go one stage at a time with `--to STAGE` and look at each result.

**Upgrading an existing work directory?** This source version uses stack algorithm 4. Reconnect your input drives before the first `darkroom run` so it can rebuild an older stack once. See [re-running a project](docs/usage.md#re-running) for offline use and skip rules.

## Documentation

To identify objects in a solved project, run `darkroom sky --work WORK --download` once to install the optional catalogue. Omit `--download` for offline use. The command returns JSON with pixel positions. The [Mac sky viewer](macos/README.md#explore-the-sky) can export a labelled JPEG.

See the [project direction](docs/project-direction.md) for the native app, agent integration, release priorities and comparison plan.

- [Agent workflow](docs/agent-workflow.md) · process an approved source over MCP, compare edits and export, or work on shared Mac snapshots
- [Getting started](docs/getting-started.md): from install to a first finished image
- [Installing](docs/install.md)
- [Running darkroom in Docker](docs/docker.md)
- [Using darkroom](docs/usage.md): `init`, `run`, single stages, calibration frames, several nights
- [Configuration](docs/configuration.md): every setting and its default
- [Tuning the look](docs/tuning.md): framing, [crop by measured coverage](docs/tuning.md#crop-by-measured-coverage), [coverage and rejection maps](docs/tuning.md#coverage-and-rejection-maps), stars, colour, cropping, the looks, comparing variants
- [How it works](docs/pipeline.md): each stage, and what to check after it
- [Planning a night](docs/planning.md): Seestar plans as files, and the QR code the app imports
- [Benchmarks](docs/benchmarks.md): times on a Mac and a Windows PC, against the Python version
- [Performance](docs/performance.md): what makes it fast on a Mac and on a Windows PC, and how to profile it
- [Troubleshooting](docs/troubleshooting.md)
- [Glossary](docs/glossary.md)
- [Gallery](docs/gallery.md): M31, M42, M81/M82 (in progress) and M13
- [Using darkroom with an AI agent](docs/agents.md)
- [History](docs/history.md) and [design notes](docs/design-notes.md): how darkroom was built and checked

## Speed

The stacker budgets a quarter of physical memory for calibrated frames, capped at 16 GB. In [two M1 Max comparisons](docs/performance.md#sizing-the-frame-cache-to-the-machine), peak process memory fell by 36% on M31 and 40% on M42. Both stacked FITS files matched the previous build byte for byte.

On an M1 Max, the whole pipeline takes about 30 seconds for two sessions of M81/M82 (261 subs), StarNet2 included. Three nights of M31 (1,467 subs) take about 75 seconds. The earlier Python version, which stacked with Siril, took 3 to 9 minutes on the same data. I have also run it up to `stretch` on a Windows PC with an RTX 3080 Ti, with CUDA and DirectML. [Benchmarks](docs/benchmarks.md) has every stage on both machines.

## Limitations

I have run the full pipeline on macOS with Apple Silicon (Metal and CoreML), and `stack` to `stretch` on Windows 11 with an NVIDIA GPU (Vulkan, with CUDA or DirectML). StarNet and `finish` have not been run on Windows. Linux builds and passes the tests in CI, but I have not run the pipeline there. The images above and in the gallery come from the Rust version, except M13 (see the [gallery](docs/gallery.md#m13-the-hercules-cluster)). The Rust camera checks include an S30 mosaic of the Heart Nebula and an S50 session on the Eagle Nebula. The ASI294MC Pro runs used the earlier Python version. darkroom does not support mono or LRGB data.

## Licence

Copyright (C) 2026 tks98. Released under the GNU General Public License, version 3 or later. See [LICENSE](LICENSE). It is GPL because the BGE/denoise/deconv tiling and colour/stretch algorithms reimplement GPL-3 algorithms from GraXpert and Siril.

## Credits

darkroom uses open models and data without redistributing them: [GraXpert](https://graxpert.com) ONNX models (CC BY-NC-SA 4.0), [Siril SPCC database](https://gitlab.com/free-astro/siril-spcc-database) (GPL-3), and optionally [StarNet](https://www.starnetastro.com). Star positions and colours come from the European Space Agency mission [Gaia](https://www.cosmos.esa.int/gaia), through the [ESA Gaia archive](https://gea.esac.esa.int/archive/). The Gaia Data Processing and Analysis Consortium processed the data.

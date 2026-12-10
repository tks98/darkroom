# darkroom

Fast, pure-Rust astrophotography editing from the command line, with cross-platform GPU acceleration. Use it directly or through an agent.

Point it at a folder of sub-frames from a night of imaging. **darkroom** calibrates, registers, and stacks them on the GPU (`wgpu`: Metal on macOS, DirectX 12 on Windows, Vulkan on Windows/Linux, with automatic multi-core CPU fallback), removes the sky gradient and noise with [GraXpert](https://graxpert.com)'s ONNX models (CoreML / DirectML / CUDA / CPU via `ort`), plate-solves and calibrates colour locally against ESA Gaia star spectra, stretches the linear data, optionally separates stars with [StarNet](https://www.starnetastro.com), and finishes the image It is a single native binary with **no Python, Siril, or GraXpert program to install**.

![Two images side by side. Left: M31, the Andromeda Galaxy, with satellite galaxies M32 (below the core) and M110 (upper right), running diagonally with a cream-white core, blue outer arms and brown dust lanes. Right: M42, the Orion Nebula, a pink and white cloud with dark lanes and the four Trapezium stars in its centre, with the blue Running Man Nebula above it.](docs/images/m31_m42.jpg)

I took both with a Seestar S30 Pro under a Bortle 6 suburban sky (about 19.3 mag/arcsec²). Left, M31: three nights, 10 h 4 min of 30 s subs. Right, M42: two nights, 5 h 57 min. The [gallery](docs/gallery.md) has the settings, full-size crops and M13.

## Compared with the Seestar's own stack

![Side-by-side comparison of the same field of M31. Left, labelled "Seestar in-app stack (1 night)": a grey-white galaxy with a soft core and faint, low-contrast dust lanes. Right, labelled "darkroom (3 nights)": the same galaxy with a cream-white core, blue outer arms, clearer brown dust lanes, smaller stars and a darker, more neutral background.](docs/images/m31_seestar_vs_darkroom.jpg)

![Side-by-side comparison of the same field of M42. Left, labelled "Seestar in-app stack (946 frames, 2 nights)": a faint nebula with a white, blown-out centre and little outer gas. Right, labelled "darkroom (714 frames, 2 nights)": the Trapezium region, much more of the outer gas and dark dust, and the blue Running Man Nebula.](docs/images/m42_seestar_vs_darkroom.jpg)

The M31 comparison sets the app's stack of one night against darkroom's three. The M42 one uses two nights on both sides, because the app's Deep Sky Stack can restack saved subs from several sessions. Most of the difference came from three steps: Gaia colour calibration, denoising before the stretch, and a separate star layer. Some of the M31 colour is a cosmetic choice, the blue disk and the white core in particular. [Tuning](docs/tuning.md#colour-and-sharpening) explains it.

## How it works

darkroom runs seven stages. Each stage reads the previous stage's output from a work directory:

1. `stack`: Native Rust + `wgpu` GPU stacker (Metal / DX12 / Vulkan, or Rayon CPU fallback) calibrates, RCD-debayers, aligns and Winsorized-sigma stacks the subs (plus native multi-pointing mosaic stacking).
2. `bge`: Direct ONNX inference with GraXpert's background-extraction model removes the sky gradient.
3. `color`: Native local TAN-WCS plate solver + spectrophotometric colour calibration (SPCC) against ESA Gaia DR3 XP star spectra that darkroom fetches once for each part of the sky and keeps (`darkroom catalog`), with Siril's SPCC database of sensor and filter curves.
4. `denoise`: Direct ONNX inference with GraXpert's denoise model (CoreML on macOS, DirectML on Windows, optional CUDA on NVIDIA, or CPU).
5. `stretch`: Native `asinh` or Generalized Hyperbolic Stretch (`ghs`) + linked autostretch and HSL saturation.
6. `starnet`: Optional external [StarNet](https://www.starnetastro.com) CLI separates the stars from the target.
7. `finish`: Native Rust star reduction, core compression, sharpening, sky neutralisation, cropping, and Oklab colour grading.

An optional `deconv` stage sharpens the linear image with GraXpert's deconvolution ONNX model. darkroom skips a stage when its output is up to date. A change to a finishing setting therefore reruns only the last stage or two. [How it works](docs/pipeline.md) has the details.

## Quick start

You need [rustup](https://rustup.rs) on macOS, Windows, or Linux. The repository pins Rust 1.86 in `rust-toolchain.toml`, and rustup installs it on the first build.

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

`init` reads the FITS headers, picks a master dark and writes a `darkroom.toml` you can edit. The first time, go one stage at a time with `--to STAGE` and look at each result.

## Documentation

- [Getting started](docs/getting-started.md): from install to a first finished image
- [Installing](docs/install.md)
- [Running darkroom in Docker](docs/docker.md)
- [Using darkroom](docs/usage.md): `init`, `run`, single stages, calibration frames, several nights
- [Configuration](docs/configuration.md): every setting and its default
- [Tuning the look](docs/tuning.md): framing, stars, colour, cropping, the looks, comparing variants
- [How it works](docs/pipeline.md): each stage, and what to check after it
- [Planning a night](docs/planning.md): Seestar plans as files, and the QR code the app imports
- [Troubleshooting](docs/troubleshooting.md)
- [Glossary](docs/glossary.md)
- [Gallery](docs/gallery.md): M31, M42, M81/M82 (in progress) and M13
- [Using darkroom with an AI agent](docs/agents.md)
- [History](docs/history.md) and [design notes](docs/design-notes.md): how darkroom was built and checked

## Limitations

I develop darkroom on macOS with Apple Silicon (Metal and CoreML). It compiles for Windows (DirectX 12 and DirectML) and Linux (Vulkan, and CPU or CUDA), but I have not run the pipeline on them. The images above and in the gallery come from the earlier Python version, which stacked with Siril. I have not remade them with the Rust version. The Python version processed one-shot-colour data from three cameras: the Seestar S30 Pro, the original S30 and a ZWO ASI294MC Pro. darkroom does not support mono or LRGB data.

## Licence

Copyright (C) 2026 tks98. Released under the GNU General Public License, version 3 or later. See [LICENSE](LICENSE). It is GPL because the BGE/denoise/deconv tiling and colour/stretch algorithms reimplement GPL-3 algorithms from GraXpert and Siril.

## Credits

darkroom uses open models and data without redistributing them: [GraXpert](https://graxpert.com) ONNX models (CC BY-NC-SA 4.0), [Siril SPCC database](https://gitlab.com/free-astro/siril-spcc-database) (GPL-3), and optionally [StarNet](https://www.starnetastro.com). Star positions and colours come from the European Space Agency mission [Gaia](https://www.cosmos.esa.int/gaia), through the [ESA Gaia archive](https://gea.esac.esa.int/archive/). The Gaia Data Processing and Analysis Consortium processed the data.

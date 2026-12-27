# Darkroom for Mac, Windows and Linux

Turn a folder of Seestar exposures into a finished deep-sky photograph. Darkroom stacks the frames, corrects uneven skies, calibrates colour against Gaia stars and reduces noise. Processing runs locally on your computer.

<p align="center">
  <a href="https://github.com/tks98/darkroom/releases/download/desktop-beta.3/Darkroom-0.1.0-beta.3-build.27-macOS-arm64-adhoc.dmg"><img src="docs/images/button_mac_2026-12-19.png" width="266" alt="Download Darkroom for Mac (DMG)"></a>
  <a href="https://github.com/tks98/darkroom/releases/download/desktop-beta.3/Darkroom-0.1.21-win-x64.msi"><img src="docs/images/button_windows_2026-12-19.png" width="318" alt="Download Darkroom for Windows (MSI)"></a>
  <a href="https://github.com/tks98/darkroom/releases/download/desktop-beta.3/Darkroom-0.1.0-beta.3-build.20-linux-amd64.deb"><img src="docs/images/button_linux_2026-12-21.svg" width="276" alt="Download Darkroom for Linux (Ubuntu DEB)"></a>
</p>

<p align="center">
  Beta 3 · Apple silicon, macOS 14+ · Windows 11 x64 · Ubuntu 24.04 amd64<br>
  <a href="tutorials/">Tutorials</a> · <a href="docs/install.md">Installation help</a> · <a href="https://github.com/tks98/darkroom/releases/tag/desktop-beta.3">Release notes and checksums</a>
</p>

## Example photographs

![Two images side by side. Left: M31, the Andromeda Galaxy, with satellite galaxies M32 (below the core) and M110 (upper right), running diagonally with a cream-gold core, a golden inner disk with brown dust lanes and fainter lilac outer arms. Right: M42, the Orion Nebula, a pink-magenta cloud with folds of bright gas at its centre, blue-white outer wings and dark dust, with the blue Running Man Nebula above it.](docs/images/m31_m42_2026-12-12.jpg)

I photographed Andromeda (left) and Orion (right) with a Seestar S30 Pro under a Bortle 6 suburban sky. Andromeda combines three nights and 9 h 49 min of exposure. This deeper Orion image combines two nights and 5 h 52 min. Explore the [gallery](docs/gallery.md) or inspect [full-resolution crops](docs/tuning.md#highlight-protection-and-colour-noise-reduction).

<details>
<summary>Compare Darkroom with the Seestar’s own stacks</summary>


![Side-by-side comparison of the same field of M31. Left, labelled "Seestar in-app stack (402 frames, 1 night)": a grey-beige galaxy with a bright core, faint low-contrast dust lanes and a brown-grey sky. Right, labelled "darkroom (1178 frames, 3 nights)": the same galaxy with a cream-gold core, a golden inner disk, lilac outer arms, clearer brown dust lanes and a darker, more neutral background.](docs/images/m31_seestar_vs_darkroom_2026-12-12.jpg)

![Side-by-side comparison of the same field of M42. Left, labelled "Seestar in-app stack (946 frames, 2 nights)": a small nebula with a white, blown-out centre, faint dull red gas and a barely visible Running Man. Right, labelled "darkroom (703 frames, 2 nights)": a pink nebula with folds of gas in its bright centre, much more of the outer gas and dark dust, and the blue Running Man Nebula.](docs/images/m42_seestar_vs_darkroom_2026-12-12.jpg)

The Andromeda comparison uses one night in Seestar and three in Darkroom. Both Orion stacks use two nights, with different frame counts. The examples show what I got from each workflow. The exposure times and processing settings differ. [Tuning](docs/tuning.md#colour-and-sharpening) covers the colour and sharpening choices.

</details>

## What’s new in Beta 3

Darkroom now rechecks the dark frame after you exclude exposures and verifies saved images before reusing them. If processing stops, you can view the last verified photograph while keeping the project available to resume. If you stop setup, Darkroom keeps files that finished downloading and passed verification.

**Upgrading?** Back up your projects, library and edit history. You can still open finished photographs offline. Reprocessing an older project needs the original exposures and may take a full run. The corrected stretch can give a darker sky, especially with a custom black point. [See the changes and upgrade guide](docs/releases/desktop-beta.3.md)

## Your first photograph

1. **Install Darkroom Beta.** Read the [installation guide](docs/install.md) before opening the download. The Mac app is unnotarized and the Windows and Linux installers are unsigned.
2. **Download the processing files.** Allow about 750 MB for models and camera profiles. Stay online for the first colour calibration of a new field. You can skip StarNet.
3. **Open your Seestar folder.** Choose the folder containing the original `Light_*.fit` or `Light_*.fits` exposures. Its name often ends in `_sub`. Start with a single target and exposure length.
4. **Review and process.** Check the frame count and try the recommended look. Darkroom stacks the exposures, corrects the background, calibrates colour and reduces noise.
5. **Export your photograph.** Choose JPEG for sharing or 16-bit TIFF for further editing. The Library lets you reopen a finished project or resume interrupted processing.

[**See the illustrated tutorials**](tutorials/) · [Mac walkthrough](tutorials/mac.md) · [Windows walkthrough](tutorials/windows.md) · [Linux walkthrough](tutorials/linux.md)

## Command line and automation

The [stable CLI](https://github.com/tks98/darkroom/releases/tag/v2.0.0) runs on macOS, Windows and Linux. All three desktop apps use the same Rust engine. For the latest commands, including `mcp` and `sky`, [build from source](docs/install.md#install-from-source).

### Quick start

From a terminal with the CLI on your path, use a new work folder outside your originals. Replace the example input path with your own. This example skips dark subtraction and keeps the stars. If you have matching calibration frames, use [a master dark or library](docs/getting-started.md#describe-the-target) instead of `--no-dark`.

```sh
darkroom fetch-models
darkroom doctor
darkroom init --work m31 --subs path/to/lights --no-dark
darkroom run --work m31 --stars keep
```

[Inspect each stage](docs/getting-started.md#first-stack-from-the-command-line) · [Use an AI agent](docs/agents.md) · [Run in Docker](docs/docker.md)

## How it works

Darkroom saves intermediate files as it stacks, removes background gradients, calibrates colour, reduces noise, stretches the image and applies finishing adjustments. You can also sharpen linear data with deconvolution or separate stars with [StarNet](docs/install.md#starnet). Changing a finishing adjustment reuses earlier results.

The [pipeline guide](docs/pipeline.md) covers each stage, GPU and CPU processing, GraXpert inference and Gaia colour calibration.

## Documentation

[Documentation index](docs/) · [Troubleshooting](docs/troubleshooting.md) · [Gallery](docs/gallery.md) · [Project direction](docs/project-direction.md) · [Release notes](docs/releases/)

## Speed

The stacker budgets a quarter of physical memory for calibrated frames, capped at 16 GB. In [two M1 Max comparisons](docs/performance.md#sizing-the-frame-cache-to-the-machine), peak process memory fell by 36% on M31 and 40% on M42. Both stacked FITS files matched the previous build byte for byte.

On an M1 Max, the whole pipeline takes about 30 seconds for two sessions of M81/M82 (261 subs), StarNet2 included. Three nights of M31 (1,467 subs) take about 75 seconds. The earlier Python version, which stacked with Siril, took 3 to 9 minutes on the same data. The [Windows GPU comparison](docs/releases/windows-gpu-benchmark.md) covers M31, M42 and M81 through export on an RTX 3080 Ti with DirectML and CUDA. [Benchmarks](docs/benchmarks.md) has every stage on both machines.

## Limitations

I have run the full pipeline on macOS with Apple Silicon (Metal and CoreML), and through `finish` on Windows 11 with an NVIDIA GPU (Vulkan, with CUDA or DirectML) with StarNet off. The [Ubuntu CPU test](docs/releases/linux-engine-validation.md) also reached `finish` with StarNet off. The [Linux app](linux/) targets Ubuntu 24.04 amd64. The images above and in the gallery come from the Rust version, except M13 (see the [gallery](docs/gallery.md#m13-the-hercules-cluster)). The Rust camera checks include an S30 mosaic of the Heart Nebula and an S50 session on the Eagle Nebula. The ASI294MC Pro runs used the earlier Python version. darkroom does not support mono or LRGB data.

## Licence

Copyright (C) 2026 tks98. Released under the GNU General Public License, version 3 or later. See [LICENSE](LICENSE). It is GPL because the BGE/denoise/deconv tiling and colour/stretch algorithms reimplement GPL-3 algorithms from GraXpert and Siril.

## Credits

darkroom uses open models and data without redistributing them: [GraXpert](https://graxpert.com) ONNX models (CC BY-NC-SA 4.0), [Siril SPCC database](https://gitlab.com/free-astro/siril-spcc-database) (GPL-3), and optionally [StarNet](https://www.starnetastro.com). Star positions and colours come from the European Space Agency mission [Gaia](https://www.cosmos.esa.int/gaia), through the [ESA Gaia archive](https://gea.esac.esa.int/archive/). The Gaia Data Processing and Analysis Consortium processed the data.

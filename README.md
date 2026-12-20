# Darkroom for Mac and Windows

Turn a folder of Seestar exposures into a finished deep-sky photograph. Darkroom stacks the frames, corrects uneven skies, calibrates colour against Gaia stars and reduces noise. Processing runs locally on your computer.

<p align="center">
  <a href="https://github.com/tks98/darkroom/releases/download/macos-0.1.0-beta.1-build.24/Darkroom-0.1.0-beta.1-build.24-macOS-arm64-adhoc.dmg"><img src="docs/images/button_mac_2026-12-19.png" width="266" alt="Download Darkroom for Mac (DMG)"></a>
  <a href="https://github.com/tks98/darkroom/releases/download/windows-0.1.0-beta.1-build.9/Darkroom-0.1.9-win-x64.msi"><img src="docs/images/button_windows_2026-12-19.png" width="318" alt="Download Darkroom for Windows (MSI)"></a>
</p>

| Beta 1 | Requirements | Installation | Checksum and release notes |
|---|---|---|---|
| [Mac](macos/README.md) | Apple silicon · macOS 14 or later | [Open the unnotarized app](docs/install.md#darkroom-for-mac) | [Build 24](https://github.com/tks98/darkroom/releases/tag/macos-0.1.0-beta.1-build.24) |
| [Windows](windows/README.md) | Windows 11 x64 · Visual C++ v14 x64 runtime | [Install the unsigned MSI](docs/install.md#darkroom-for-windows) | [Build 9](https://github.com/tks98/darkroom/releases/tag/windows-0.1.0-beta.1-build.9) |

Both apps can take a Seestar folder through processing and export. The Mac also includes interactive editing, versions and import of existing stacks and photographs. Back up your projects before trying either beta. [See the gallery](docs/gallery.md).

## Your first photograph on Windows

Open **Darkroom Beta** and choose **Download missing files**. Allow about 700 MB. Drop in a folder of original Seestar Light FITS exposures. Darkroom identifies the camera, counts the frames and recommends a look.

[![Windows reviewing 12 Orion exposures from a Seestar S30 Pro and recommending Nebula](docs/images/review_windows_2026-12-19.png)](docs/images/review_windows_2026-12-19.png)

Choose **Process photograph**, then **Export JPEG** for sharing or **Export 16-bit TIFF** for further editing. The **Library** lets you reopen a photograph or resume interrupted processing. [Windows guide](windows/README.md)

[![The finished Orion Nebula in the Windows app with JPEG and 16-bit TIFF export controls](docs/images/photo_windows_2026-12-19.png)](docs/images/photo_windows_2026-12-19.png)

## Your first photograph on Mac

![Orion Nebula in Darkroom with the Balanced look selected and JPEG and TIFF export controls](docs/images/mac/hero_b22_2026-12-19.png)

1. **Set up once.** Drag Darkroom Beta into Applications. Open it and choose **Download files**. Allow about 700 MB for processing models and camera profiles. You can leave StarNet out. [First-launch guide](macos/README.md#first-launch)
2. **Drop in a folder.** Choose the folder containing the original `Light_*.fit` or `Light_*.fits` files from your Seestar S30, S30 Pro or S50. It often ends in `_sub`. You can also [open an existing stack or photograph](macos/README.md#import-a-photograph).
3. **Choose Process.** Start with **Recommended** and the starred preset. Darkroom checks the frames and updates the preview as it works. You can [stop and resume](macos/README.md#recover-an-interrupted-import) from the Library.

[![Review two nights of Orion exposures and select the Nebula preset](docs/images/mac/review_b22_2026-12-19.png)](docs/images/mac/review_b22_2026-12-19.png)

Here Darkroom found 36 exposures across two nights. After alignment and quality checks, 31 frames contributed **15 minutes 30 seconds** of light to the Orion photograph above. [Follow the full Orion walkthrough](macos/README.md#from-exposures-to-a-photograph).

## Compare, edit and export on Mac

Click a look to apply it. Press **B** and drag the divider to compare your edit with the original at the same zoom. Save a version with **⌘S** and export a JPEG with **⌘E**. Choose [16-bit TIFF](macos/README.md#export-a-photograph) to continue editing elsewhere.

![Before and after view of the Orion Nebula with the comparison divider and brightness and saturation controls](docs/images/mac/compare_b22_2026-12-19.png)

- **Want a starting point?** [Guide](macos/README.md#guided-finishing) lets you compare suggested edits before applying one.
- **Want more control?** Adjust [RGB curves and black and white points](macos/README.md#curves-and-levels) or [edit the sky, stars and subject separately](macos/README.md#selective-edits).
- **Captured another night?** Choose **File → Add Observations** to [combine nights](macos/README.md#living-projects). Compare the new stack with the earlier one and keep both versions.

## Example photographs

![Two images side by side. Left: M31, the Andromeda Galaxy, with satellite galaxies M32 (below the core) and M110 (upper right), running diagonally with a cream-gold core, a golden inner disk with brown dust lanes and fainter lilac outer arms. Right: M42, the Orion Nebula, a pink-magenta cloud with folds of bright gas at its centre, blue-white outer wings and dark dust, with the blue Running Man Nebula above it.](docs/images/m31_m42_2026-12-12.jpg)

I photographed Andromeda (left) and Orion (right) with a Seestar S30 Pro under a Bortle 6 suburban sky. Andromeda combines three nights and 9 h 49 min of exposure. This deeper Orion image combines two nights and 5 h 52 min. Explore the [gallery](docs/gallery.md) or inspect [full-resolution crops](docs/tuning.md#highlight-protection-and-colour-noise-reduction).

<details>
<summary>Compare Darkroom with the Seestar’s own stacks</summary>


![Side-by-side comparison of the same field of M31. Left, labelled "Seestar in-app stack (402 frames, 1 night)": a grey-beige galaxy with a bright core, faint low-contrast dust lanes and a brown-grey sky. Right, labelled "darkroom (1178 frames, 3 nights)": the same galaxy with a cream-gold core, a golden inner disk, lilac outer arms, clearer brown dust lanes and a darker, more neutral background.](docs/images/m31_seestar_vs_darkroom_2026-12-12.jpg)

![Side-by-side comparison of the same field of M42. Left, labelled "Seestar in-app stack (946 frames, 2 nights)": a small nebula with a white, blown-out centre, faint dull red gas and a barely visible Running Man. Right, labelled "darkroom (703 frames, 2 nights)": a pink nebula with folds of gas in its bright centre, much more of the outer gas and dark dust, and the blue Running Man Nebula.](docs/images/m42_seestar_vs_darkroom_2026-12-12.jpg)

The Andromeda comparison uses one night in Seestar and three in Darkroom. Both Orion stacks use two nights, with different frame counts. The examples show what I got from each workflow. The exposure times and processing settings differ. [Tuning](docs/tuning.md#colour-and-sharpening) covers the colour and sharpening choices.

</details>

## Command line and automation

The same Rust engine powers the Mac app and the cross-platform CLI. You can [run individual processing stages](docs/usage.md), [automate a workflow with an agent](docs/agent-workflow.md) or [build the Mac app from source](macos/README.md#build-from-source).

### Quick start

The [stable v2.0.0 archives](https://github.com/tks98/darkroom/releases/tag/v2.0.0) contain the CLI for macOS, Windows and Linux. Build from this source for the latest features, including `sky` and `mcp`. Neither workflow requires Python, Siril or the GraXpert application. StarNet is optional.

To build from source, you need [rustup](https://rustup.rs) on macOS, Windows, or Linux. The repository pins Rust 1.86 in `rust-toolchain.toml`, and rustup installs it on the first build.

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

**Upgrading an existing work directory?** Reconnect your input drives before the first `darkroom run` in case Darkroom needs to rebuild your stack. See [re-running a project](docs/usage.md#re-running) for offline use and skip rules.

To identify objects in a solved project, run `darkroom sky --work WORK --download` once to install the optional catalogue. Omit `--download` for offline use. The command returns JSON with pixel positions. The [Mac sky viewer](macos/README.md#explore-the-sky) can export a labelled JPEG.

## How it works

Darkroom saves intermediate files as it stacks, removes background gradients, calibrates colour, reduces noise, stretches the image and applies finishing adjustments. You can also sharpen linear data with deconvolution or separate stars with [StarNet](docs/install.md#starnet). Changing a finishing adjustment reuses earlier results.

The [pipeline guide](docs/pipeline.md) covers each stage, GPU and CPU processing, GraXpert inference and Gaia colour calibration.

## Documentation

See the [project direction](docs/project-direction.md) for the native app, agent integration, release priorities and comparison plan.

- [Darkroom for Mac](macos/README.md) · [first photograph](macos/README.md#from-exposures-to-a-photograph), [recovery](macos/README.md#recover-an-interrupted-import) and [adding a night](macos/README.md#living-projects)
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
- [Gallery](docs/gallery.md): M31, M42, M81/M82 (in progress), M110 and M13
- [Using darkroom with an AI agent](docs/agents.md)
- [History](docs/history.md) and [design notes](docs/design-notes.md): how darkroom was built and checked

## Speed

The stacker budgets a quarter of physical memory for calibrated frames, capped at 16 GB. In [two M1 Max comparisons](docs/performance.md#sizing-the-frame-cache-to-the-machine), peak process memory fell by 36% on M31 and 40% on M42. Both stacked FITS files matched the previous build byte for byte.

On an M1 Max, the whole pipeline takes about 30 seconds for two sessions of M81/M82 (261 subs), StarNet2 included. Three nights of M31 (1,467 subs) take about 75 seconds. The earlier Python version, which stacked with Siril, took 3 to 9 minutes on the same data. The [Windows GPU comparison](docs/releases/windows-gpu-benchmark.md) covers M31, M42 and M81 through export on an RTX 3080 Ti with DirectML and CUDA. [Benchmarks](docs/benchmarks.md) has every stage on both machines.

## Limitations

I have run the full pipeline on macOS with Apple Silicon (Metal and CoreML), and through `finish` on Windows 11 with an NVIDIA GPU (Vulkan, with CUDA or DirectML) with StarNet off. Linux builds and passes the tests in CI, but I have not run the pipeline there. The images above and in the gallery come from the Rust version, except M13 (see the [gallery](docs/gallery.md#m13-the-hercules-cluster)). The Rust camera checks include an S30 mosaic of the Heart Nebula and an S50 session on the Eagle Nebula. The ASI294MC Pro runs used the earlier Python version. darkroom does not support mono or LRGB data.

## Licence

Copyright (C) 2026 tks98. Released under the GNU General Public License, version 3 or later. See [LICENSE](LICENSE). It is GPL because the BGE/denoise/deconv tiling and colour/stretch algorithms reimplement GPL-3 algorithms from GraXpert and Siril.

## Credits

darkroom uses open models and data without redistributing them: [GraXpert](https://graxpert.com) ONNX models (CC BY-NC-SA 4.0), [Siril SPCC database](https://gitlab.com/free-astro/siril-spcc-database) (GPL-3), and optionally [StarNet](https://www.starnetastro.com). Star positions and colours come from the European Space Agency mission [Gaia](https://www.cosmos.esa.int/gaia), through the [ESA Gaia archive](https://gea.esac.esa.int/archive/). The Gaia Data Processing and Analysis Consortium processed the data.

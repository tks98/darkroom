# Getting started

[Mac app](#first-photograph-on-mac) · [Command line](#first-stack-from-the-command-line) · [Glossary](glossary.md)

## First photograph on Mac

[Check the Mac beta requirements](install.md#darkroom-for-mac). On first launch, choose **Download files** and then **Continue**. You can leave StarNet out.

![Darkroom’s empty workspace with the drop area, Import and Open existing projects](images/mac/start_b22_2026-12-19.png)

1. Drop in the folder with your Seestar `Light_*.fit` files. A parent folder with several nights also works. If you have one finished image or stack, [choose that file](../macos/README.md#import-a-photograph). To resume editing an existing project, choose **Open existing projects**.
2. Check the target, camera and selected frames. Leave **Recommended** and the starred preset selected for a first run. Choose **Process** and keep the source drive connected.
3. Try **Balanced**, then click another look and wait for it to render. Press **B** to compare. Save a version with **⌘S**. Choose **Export JPEG** (⌘E) for a copy in **Pictures → Darkroom Exports**.

[Follow the illustrated Orion walkthrough](../macos/README.md#from-exposures-to-a-photograph) for frame review, progress, cropping and export. If you stopped partway through, [resume in Library](../macos/README.md#recover-an-interrupted-import).

## First stack from the command line

The command-line example uses one night of M31 subs in a work directory called `m31`. Each section links to the page with the details. The [glossary](glossary.md) explains the terms.

![Three panels of the same M31 field. Left, "one 30 s sub": a grey frame where only the bright core and a few stars are visible. Middle, "stacked, quick stretch": the full galaxy and its satellites appear, mostly neutral in colour. Right, "finished": the final processed image.](images/m31_progression.jpg)

## What you need

- A Mac, Windows or Linux machine, with a [release](install.md#download-a-release) of darkroom or rustup to build it (the repository picks Rust 1.86). darkroom has been run on Apple Silicon and on Windows with an NVIDIA GPU; see the [install guide](install.md) for each system. On Linux or Windows without a GPU, the [Docker image](docker.md) is an option, but it runs on the CPU.
- A folder of subs of one target, as FITS files. Use the same exposure, gain and filter for all of them.
- A master dark that matches the exposure and gain of the subs. The Seestar keeps its own master darks. A cooled camera usually has folders of raw darks, bias frames and flats instead (see [calibration frames](usage.md#calibration-frames)).
- RAM for the stack. darkroom budgets a quarter of physical memory for calibrated frames, capped at 16 GB. Beyond that it reads the subs a second time while it stacks, and writes no temporary file.

## Install

```sh
git clone https://github.com/tks98/darkroom.git
cd darkroom
cargo build --release
./target/release/darkroom fetch-models
```

1. Clone the repository.
2. Change to the `darkroom` folder.
3. Build the program. It is `target/release/darkroom`. Put it on your `PATH` with `cargo install --path .`, or run it by its path.
4. Download the AI models and the SPCC database.

`bash setup.sh` does the build, links the agent skill, downloads the models and runs `darkroom doctor`. [Installing](install.md) describes each step.

StarNet is the one program that darkroom does not include. `darkroom get-starnet` prints StarNet2's licence in full. The decision to accept the licence is yours, and darkroom never accepts it for you. It installs StarNet2 only after you type `accept`. You can skip StarNet and use the `cluster` look or `darkroom star-reduce` instead.

## Check the installation

```sh
darkroom doctor
```

`doctor` checks the GPU, ONNX Runtime, the AI models, the SPCC database, the Gaia star store and StarNet. It prints a fix for each problem. A `WARN` is information. Fix every `FAIL` before you process anything.

## Describe the target

```sh
darkroom init --work m31 --subs path/to/lights --dark path/to/MasterDark.fit
```

`init` reads the FITS headers of the subs. It creates the work directory and writes `m31/darkroom.toml`. It detects the camera from the headers.

Other ways to give the dark:

- `--dark-library DIR` picks a master dark from a library at stack time.
- `--dark DIR` stacks a folder of raw darks into a master.
- `--no-dark` stacks without a dark.

The default look is `galaxy`. Use `--look cluster` for a star cluster and `--look nebula` for an emission nebula (see [looks](tuning.md#looks)).

`init` prints a summary. Read it before you continue. It gives the frame count, the total integration time, the sensor temperature range and any warning. A warning about the dark temperature is explained in [troubleshooting](troubleshooting.md#the-master-dark-does-not-match-the-subs).

## Read darkroom.toml

`darkroom.toml` lists every setting. The settings that `init` did not set are commented out. Each one shows the value in effect and where that value comes from. A flag on the command line overrides the file. [Configuration](configuration.md) lists the settings, and [Tuning the look](tuning.md) shows what they do.

Before the first run, check two settings:

1. Set `[finish] crop` if you want a crop, for example `"2:3"` (see [cropping](tuning.md#cropping)).
2. Set `[starnet] dir` only if `darkroom get-starnet` did not install your StarNet.

## Run one stage at a time

The first time, run one stage at a time with `--to STAGE`. Examine each result before you start the next stage. A problem is easier to fix at the stage that caused it. `run` skips the stages that are up to date, so each command runs only the next stage.

```sh
darkroom run --work m31 --to stack
darkroom run --work m31 --to bge
darkroom run --work m31 --to color
darkroom run --work m31 --to denoise
darkroom run --work m31 --to stretch
darkroom run --work m31 --to starnet
darkroom run --work m31 --to finish
```

The files up to `denoised.fits` are linear and look almost black. Open them in a FITS viewer that can stretch the display, or look at the later stages instead. Each stage writes its files in the work directory and its log in `m31/logs/`:

1. [`stack`](pipeline.md#stack) writes `stack.fit`. `logs/stack.log` should show that most frames were kept. Stars should be round all the way into the corners.
2. [`bge`](pipeline.md#bge) writes `bge.fits` and `bge_background.fits`. The sky in `bge.fits` should be even. The background model should be a smooth gradient with no trace of the target.
3. [`color`](pipeline.md#color) writes `spcc.fit`. Read the SPCC lines in `logs/color.log` for the number of stars used and any warning about an imprecise fit.
4. [`denoise`](pipeline.md#denoise) writes `denoised.fits`. At the default strength the noise should fall by about half. Faint structure should keep its texture.
5. [`stretch`](pipeline.md#stretch) writes `stretched.fit`, `stretched.tif` and `stretched.jpg`. The sky should be dark grey. The brightest part of the target should not be pure white.
6. [`starnet`](pipeline.md#starnet) writes `starless.tif`. Check for blotches where bright stars were. Also check for real detail that StarNet removed with the stars.
7. [`finish`](pipeline.md#finish) writes `final.tif` and `final.jpg`. At full size, the sky should be neutral and nothing should be clipped. Faint stars should still be there.

With the `cluster` look, darkroom keeps the stars and skips `starnet`.

The optional [`deconv`](pipeline.md#deconv) stage runs between `denoise` and `stretch`. It is off by default. To try it, set `[deconv] strength = 0.5`. Then run `--to deconv`. It writes `deconvolved.fits`, and `stretch` then reads that file. The first time, it downloads GraXpert's deconvolution model, unless you ran `darkroom fetch-models --deconv`. Too much strength shows as dark rings around bright stars and a grainy sky.

If a stage fails, read its log first. Then see [Troubleshooting](troubleshooting.md). [How it works](pipeline.md) has a longer list of checks for each stage.

## Make later changes

After the first image, edit `darkroom.toml` and run all the stages:

```sh
darkroom run --work m31
```

darkroom redoes only the stages that the change affects. A change to `[finish]` takes about a second. A change to `[stack]` redoes everything. `--from STAGE` redoes one stage and all the stages after it. `--force` redoes every stage. [Re-running](usage.md#re-running) explains when a stage counts as up to date.

## Try a setting

Each stage is also a command of its own. Its flags override the file. The `finish` stage takes about a second, so you can render several variants and compare them:

```sh
darkroom finish --work m31 --gamma 1.4 --out try_g14
darkroom finish --work m31 --gamma 2.0 --out try_g20
```

Each command writes a `.tif` and a `.jpg` with the name you give to `--out`. It does not change `final.tif` or `final.jpg`. Put two or three variants side by side before you choose. Then write the value you chose into `[finish]` in `darkroom.toml`. If you do not, the next `run` uses the value in the file again.

`darkroom finish --help` lists every flag. A change to the stretch is slower, because `starnet` and `finish` must run again. [Comparing variants](tuning.md#comparing-variants) shows how to do it. The [gallery](gallery.md) lists the settings that I used for M31, M42, M81/M82 and M13.

## Clean up and share

`stack` keeps no calibrated frames in the work folder, so there is nothing big to delete. Keep `darkroom.toml` and the linear files from `stack.fit` to `denoised.fits`. Reprocessing from them is fast.

Seestar FITS and TIFF headers contain the latitude and longitude of the site. Share only the JPG files. [Sharing results](usage.md#sharing-results) has the details.

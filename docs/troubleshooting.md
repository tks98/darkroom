# Troubleshooting

## Darkroom for Mac

| What you see | What to try |
| --- | --- |
| macOS blocks the test app | Check the [installation notes](install.md#darkroom-for-mac) and verify where the copy came from. Leave macOS protections enabled. |
| Setup stops during a download | Check free space and your connection. Choose **Retry download**. The interrupted file starts again. Verified files stay in place. Reopen [Setup](../macos/README.md#first-launch) with **⌘,**. |
| No exposures found, or a missing `final.tif` | [Check the input](../macos/README.md#choose-what-to-open). Import the folder with original Light files or its parent. For one existing stack, select the RGB file. For unfinished work, look in Library. |
| The frame count looks low | Check the chosen group and nights. Duplicates are skipped. [Review frames](../macos/README.md#check-the-selection) shows your selection. The [stacking mode](../macos/README.md#smart-stacking) and alignment determine the final count. |
| The preview still shows the previous step | The [caption](../macos/README.md#process-the-exposures) describes the latest available image. The checklist shows the active step. Noise reduction starts counting tiles after the first batch. |
| Another night adds no exposures | Choose a folder with new compatible Light files. [Add Observations](../macos/README.md#living-projects) skips earlier selections and copies. |
| The project drive was disconnected | Reconnect the original project, exposure and calibration drives at their previous locations. In Library choose [Resume processing](../macos/README.md#recover-an-interrupted-import) for an interrupted job, or click the recent project to reopen it. |
| Compare or export is unavailable | Apply or cancel the crop and let the full render finish. If a preview was cancelled, choose **Resume preview**. Compare needs an edit. |
| An export fails | Check free space and permissions. Use [a new filename](../macos/README.md#export-a-photograph) outside source, calibration and project folders. |
| The corners of a mosaic look noisy | Check at 100% and [crop](../macos/README.md#crop-the-image) further if needed. When automatic framing crops the mosaic it saves the wider stack as `stack_full.fit`. |

When reporting a problem, include your build, macOS version, Mac model, the step and a redacted error message. Check screenshots for paths, locations and device identifiers. Keep raw images, project files and logs private.

## Darkroom for Windows

| What you see | What to try |
| --- | --- |
| The MSI requests Visual C++ or Windows warns about the publisher | Follow [Windows installation](install.md#darkroom-for-windows). Verify the MSI and use Microsoft’s x64 runtime. |
| The folder has several groups | Select one compatible exposure group. Beta 3 stores a list of original paths for new subset projects. Keep the originals connected. |
| Processing needs Gaia data or a disconnected drive | Restore internet access or reconnect the original drive at the same letter. [Resume the saved project](../windows/README.md#continue-an-interrupted-session). |
| Denoising is slow | Check the provider below the preview. CPU fallback can take minutes even when background correction used DirectML. |

## Command-line diagnostics

Start with `darkroom doctor`. It checks most of the problems below and prints a fix. When a stage fails, read its log in `<work>/logs/` before you change anything.

## `doctor` says the GPU or ONNX Runtime is missing

`doctor` reports the GPU that `stack` found (Metal, DirectX 12 or Vulkan) and the ONNX Runtime execution providers (CoreML on macOS, DirectML on Windows, CUDA only in a `--features cuda` build). Without a usable GPU, `stack` falls back to the CPU by itself, and the AI stages fall back to the CPU too. They still work, but they are slower. `stack` also uses the CPU when the only adapter is a software one, such as WARP on a Windows machine with no GPU, because the software adapter is slower than darkroom's own CPU code. `--cpu` on `stack`, `bge`, `denoise`, `deconv` and `run` forces the CPU. Use it to check whether a problem comes from the GPU.

## CUDA is not used

In a `--features cuda` build, darkroom tries CUDA first. If CUDA does not load, it uses DirectML on Windows or the CPU, without stopping. Current source builds check provider registration in `doctor`. The stage logs identify the provider selected for each model. Confirm performance with tile timings because individual operations can still run on CPU. CUDA needs CUDA 12 and cuDNN 9 for CUDA 12, with both `bin` folders on `PATH` (see [CUDA on an NVIDIA GPU](install.md#cuda-on-an-nvidia-gpu-windows-or-linux)). CUDA 13 alone is not enough: the ONNX Runtime that darkroom uses is built against CUDA 12. The two can be installed side by side.

## `denoise` or `deconv` is much slower than usual

The stage log names the backend (`deconvolution backend: CoreML`), but that does not prove that the model runs on the GPU. CoreML runs only models with fixed input shapes. If a model input keeps a symbolic size, ONNX Runtime runs the whole model on the CPU and still reports CoreML. The stage then takes about 14 times as long, and the CPU is busy for all of it.

To find this, read the time for each tile in the stage log. On an M1 Max, one 512-pixel `deconv` tile takes about 0.2 s and one batch of `denoise` tiles about 0.4 s. A time near the `--cpu` time means that the model ran on the CPU. Until 10 December 2026, `deconv` had this fault on macOS. On M31 it took 187 s instead of 15 s.

## The build stops in `ort-sys` with "The system cannot find the path specified"

The ONNX Runtime crate darkroom uses (`ort-sys` 2.0.0-rc.10) copies its libraries next to the program, to a folder it works out from cargo's build layout. Newer cargo releases changed that layout (cargo 1.100 does), and on Windows the copy then fails. The repository pins Rust 1.86 in `rust-toolchain.toml` for this reason, and rustup uses it by itself. If you see the error, check that `cargo --version` in the repository says 1.86, and that `RUSTUP_TOOLCHAIN` or `rustup override` does not pick another version.

## Darkroom refuses an output name or a generated master

Use a plain stem such as `--out trial_2`. Darkroom supplies the extension and writes inside the work directory. A path such as `./stack` or a name belonging to another stage can overwrite a file while leaving its old settings in place. Darkroom rejects those names. Keep your work directory separate from the raw frames.

If darkroom says a file under `masters/` is untracked or changed, preserve it outside that directory before rebuilding. If it is your own master dark, supply its new path with `--dark`. To regenerate a master from raw darks, connect the folder and run the stack again.

## A light has a different Bayer pattern or nonfinite pixels

Check the file named in the error. A crop or flip can change the Bayer pattern even when dimensions match. Group lights by sensor layout and stack each group separately. For a nonfinite pixel error, re-export the affected file from the original capture or point darkroom at a separate folder of known-good copies. Keep the original subs intact.

## `stack` is slow on a hard disk

`stack` first reads, calibrates and measures every sub, at the speed of the drive that holds them. On the Windows PC in the [benchmarks](benchmarks.md), with the subs on a hard disk, that first pass took 32 s for M81's 191 subs and 127 s for M42's 816, against 3.4 s and 15 s from an SSD.

The default frame budget is a quarter of physical memory, capped at 16 GB. This holds about 258 full-size S30 Pro frames on a 16 GiB machine. For a larger session, `stack` reads the kept subs a second time while stacking, so the speed of the drive counts twice. An earlier version wrote those frames to a temporary file next to the output instead. With it, M31's 1,467 subs took 521 s to stack on that hard disk, against 108 s on an NVMe SSD. Put the subs on an SSD, or set `DARKROOM_STACK_RAM_GB` higher if the machine has the RAM.

## The models or the SPCC database are missing

`bge`, `denoise` and `deconv` need GraXpert's models, and `color` needs Siril's SPCC database. `darkroom fetch-models` downloads them (add `--deconv` for the deconvolution model). It checks the size and SHA-256 of each file. `doctor` shows which are present. If a model is somewhere else, point `DARKROOM_BGE_MODEL`, `DARKROOM_GRAXPERT_MODEL` (denoise), `DARKROOM_DECONV_MODEL` or `DARKROOM_SPCC_DB` at it.

## `color` cannot get the star catalogue

`color` plate-solves against darkroom's local copy of the Gaia DR3 XP star spectra. The first time it processes a part of the sky, it downloads what that field needs from Siril's public mirrors. It tries the next mirror when one fails. If every mirror fails, the stage stops and says so. Wait, then run the stage again. Do not skip colour calibration.

After darkroom has fetched a field once, colour calibration of that field needs no network. To fetch a field in advance, run `darkroom catalog fetch --ra DEG --dec DEG --radius DEG` while you are online. `darkroom catalog status` shows what is stored and `darkroom catalog clear` deletes it. `doctor` also reports how much of the sky the store covers.

darkroom checks every downloaded star lies in the sky area it was asked for. `coverage.json` records the size and an index digest of each file. If a file is later truncated, damaged or replaced, its area counts as missing and is downloaded again. If `color` says a local Gaia XP file is damaged, run `catalog fetch` for that field again. Stores written before these checks existed are downloaded again once.

If `color` says that its input has no RA/DEC position in the FITS header, it cannot plate-solve locally. The subs need to carry the pointing.

## The master dark does not match the subs

The Seestar's sensor is not cooled, so its temperature changes during the night. During the M31 session it fell from 21.4 °C to 8.6 °C (median 10.9 °C). The only master dark was taken at 21.5 °C, before the session started. That is 10.6 °C from the median of the subs. `init` and `stack` warn when the dark is more than 5 °C from the subs.

For that data the difference was small. With the earlier Python version, a stack without the dark was 2% noisier in the background and kept some isolated hot pixels. On M13, the dark (6.8 °C off) still gave about 4% less noise than no dark at all. When `init` or `stack` warns, also make a `dark = "none"` stack. Compare the noise and the hot pixels of the two stacks before you choose. Darks taken at the end of a session, when the sensor has cooled, would match better.

## StarNet v2.0.2 is blocked by Gatekeeper

This applies only to the old StarNet v2.0.2. StarNet2 2.6, which `darkroom get-starnet` installs, is signed and runs natively on Apple Silicon.

The v2.0.2 command-line version for macOS is an unsigned Intel binary that runs under Rosetta. macOS Gatekeeper blocks it until you choose to allow it. That decision is yours to make.

If you clear the quarantine flag on the StarNet folder, StarNet can run:

```sh
xattr -dr com.apple.quarantine path/to/StarNetv2CLI_MacOS
```

`doctor` reports the flag and never clears it. It never runs a quarantined StarNet that Gatekeeper would block, or a StarNet whose quarantine flag it cannot read. Running one of these would show the macOS warning. Until StarNet is allowed, the `cluster` look and `darkroom star-reduce` work without it. You can also install StarNet2 with `darkroom get-starnet`.

## StarNet is not installed

`doctor` reports that it finds no StarNet. The `starnet` stage needs StarNet to separate the stars from the target.

`darkroom get-starnet` downloads StarNet2 from its official site. It prints the licence and installs StarNet2 only after you type `accept`. Accepting the licence is your decision. darkroom never accepts it for you. [Installing StarNet](install.md#starnet) describes every step of the command.

darkroom looks for StarNet in `--starnet-dir`, then `[starnet] dir`, then `$DARKROOM_STARNET_DIR`, then the newest install from `get-starnet`.

If darkroom has no pinned SHA-256 for the build, `get-starnet` warns you. It prints the file name, size and SHA-256 and continues only if you type `yes`. That decision is also yours.

On macOS, a StarNet2 that Gatekeeper does not accept stays quarantined. darkroom does not run it, and `doctor` prints how to allow it. Allowing it is your decision.

Until StarNet is installed, the `cluster` look (`[finish] stars = "keep"`) and `darkroom star-reduce` work without it.

## A stage stops with NaN or infinite values

`denoise`, `deconv` and `finish` check their result. They refuse to write an image with NaN or infinite pixels, so they do not pass garbage to the next stage. The message is "the result has N NaN or infinite value(s); nothing was written". Look at the output of the previous stage first.

An image with large empty areas is a poor input, for example a mosaic stacked with `mosaic_crop = "none"` or a stack framed with `max`. Crop the stack to the area with data (`mosaic_crop = "rotate"` or `"rect"`, or `framing = "min"`). Then run again. Do not try to bypass the check.

## The shell splits paths with spaces

The Seestar names its folders with spaces (`M 31_sub`). Quote paths in the shell. In zsh, an unquoted variable that holds several arguments is passed as one argument. So write the arguments out.

## The stack runs again after subs were added or removed

The stack's record holds the number of selected subs and a digest of their names. So if you add or remove a sub, the stack runs again. This also happens when the new sub is dated before the last stack. darkroom does this on purpose.

A restack takes a long time, so decide before you add subs. [Re-running](usage.md#re-running) explains how `run` decides what to redo.

## A run does not redo a stage that you expected

`run` skips a stage whose output is newer than its input and whose record in `<work>/logs/<stage>.params.json` matches the settings now in force. Use `--from STAGE` to redo a stage and all the stages after it, or `--force` to redo everything. A stage command such as `darkroom finish --work DIR` always runs.

## The stack needs more disk space than expected

`stack` writes no calibrated frames to disk. It uses up to a quarter of physical memory by default, capped at 16 GB for frames, and reads the subs again for the rest. With `DARKROOM_STACK_OVERFLOW=tempfile` it writes the frames over the budget to a temporary file next to the output instead, and deletes the file when the stack ends. That file can be tens of GB. A stack that is killed may leave it behind. You can delete it.

## An unexpected error with a one-line message

darkroom reports an error (for example, a folder it cannot write to, or a value it cannot parse) as one line and exits with a non-zero code. The message names the file and the key when a setting is the cause. For a bug report, include the command, the message, the stage log from `<work>/logs/` and the output of `darkroom doctor --json`. Remove any home paths first.

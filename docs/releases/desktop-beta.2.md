# Darkroom Desktop Beta 2

Beta 2 focuses on keeping projects recoverable and reducing differences between CPU and GPU stacking. Features are frozen. Only fixes and validation remain before release. [Desktop Beta 1](https://github.com/tks98/darkroom/releases/tag/desktop-beta.1) remains the public download.

The Windows and Linux candidates include the [shared desktop editor](../desktop-editor.md). See the [installed checks and outstanding release work](beta2-desktop-checks.md#frozen-installer-upgrades) before promoting these builds.

## Before upgrading

Close Darkroom. Back up the project folders, original exposures and your library. On Mac, include edit history in the backup. Install the new build on the same account. Keep the old installer until you have checked your work.

A finished photo can open and export without rebuilding its stack. To resume an interrupted exposure project, reconnect the originals and calibration files at their previous locations. Stack algorithm 7 rebuilds older stacks the next time processing reaches that stage. Allow time and space for a full run. Keep projects on their original platform.

| Platform | Candidate | Requirements |
| --- | --- | --- |
| [Mac](../../macos/README.md) | Build 25, DMG | Apple silicon, macOS 14 or newer. Ad hoc signed and unnotarized. |
| [Windows](../../windows/README.md) | Build 20, MSI 0.1.20 | Windows 11 x64 with the Visual C++ x64 runtime. Unsigned per-user installer. |
| [Linux](../../linux/README.md) | Build 19, DEB 0.1.0~beta2+19 | Ubuntu 24.04 amd64. Vulkan stacking where supported and CPU inference. |

See [installation](../install.md) for platform requirements and security prompts. The installers include third-party notices. Processing models and colour data download separately. GraXpert remains the default. StarNet and the experimental CUDA backend are separate.

## What changed

- **Mac** offers recovery options for a damaged library, follows renamed projects more reliably and protects newer edits from stale saves.
- **Windows and Linux** verify both finished files before opening or exporting a photo. Windows can select compatible exposure groups without creating links. Linux lets you continue without an unusable dark library.
- **Recovery** shows the active operation. Windows restores the hardware summary after denoising. Linux hides actions for the previous photo while it resumes another project.
- **Stacking** checks calibration inputs and unreadable folders, preserves more precision on GPU and corrects FITS coordinates and duration. RGB buffer sizes stay the same. The Metal stacking phase took about 5–6% longer in two full sessions.
- **Large images** use bounded output buffers. Dual stretch avoids several full-size intermediate files.

## Check the results

[Desktop tests](beta2-desktop-checks.md) · [M81 and Heart Nebula mosaics](mosaic-validation.md) · [Performance and precision](../performance.md#gpu-rejection-precision) · [History](../history.md#beta-2-source--stack-algorithm-7)

GPU and CPU outputs can still differ near clipping thresholds and mosaic edges. Keep your settings, logs, FITS files and TIFFs private. Share a JPEG or PNG after checking it for identifying details.

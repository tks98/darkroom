# Darkroom Desktop Beta 2

[Download Desktop Beta 2](https://github.com/tks98/darkroom/releases/tag/desktop-beta.2) · [Installation and security prompts](../install.md) · [First photograph](../../tutorials/)

You can now add another night, inspect individual exposures, edit a photograph and save named versions on Mac, Windows and Ubuntu. [See the Windows and Linux controls](../desktop-editor.md) or [follow the Mac walkthrough](../../macos/README.md).

## Before upgrading

Close Darkroom. Back up the project folders, original exposures and your library. On Mac, include edit history in the backup. Install the new build on the same account. Keep the old installer until you have checked your work.

A finished photo can open and export without rebuilding its stack. To resume an interrupted exposure project, reconnect the originals and calibration files at their previous locations. Stack algorithm 7 rebuilds older stacks the next time processing reaches that stage. Allow time and space for a full run. Keep projects on their original platform.

| Platform | Download | Requirements |
| --- | --- | --- |
| [Mac](../../macos/README.md) | [Build 25, DMG](https://github.com/tks98/darkroom/releases/download/desktop-beta.2/Darkroom-0.1.0-beta.2-build.25-macOS-arm64-adhoc.dmg) | Apple silicon, macOS 14 or newer. Ad hoc signed and unnotarized. |
| [Windows](../../windows/README.md) | [Build 20, MSI 0.1.20](https://github.com/tks98/darkroom/releases/download/desktop-beta.2/Darkroom-0.1.20-win-x64.msi) | Windows 11 x64 with the Visual C++ x64 runtime. Unsigned per-user installer. |
| [Linux](../../linux/README.md) | [Build 19, DEB 0.1.0~beta2+19](https://github.com/tks98/darkroom/releases/download/desktop-beta.2/Darkroom-0.1.0-beta.2-build.19-linux-amd64.deb) | Ubuntu 24.04 amd64. Vulkan stacking where supported and CPU inference. |

See [installation](../install.md) for platform requirements and security prompts. The installers include third-party notices. Processing models and colour data download separately. GraXpert remains the default. StarNet and the experimental CUDA backend are separate.

## What changed

- **Windows and Linux** can open a single image, review frames, add another night, compare looks and save edits as named versions. The editor includes cropping, a histogram, masks, curves and black and white points. Export from the editor to include changes. Export from the project screen to keep the original result.
- **Windows and Linux libraries** identify same-target sessions by date and time for screen readers. Linux distinguishes an unavailable checkpoint from a resumable project.
- **Mac** offers recovery options for a damaged library, follows renamed projects more reliably and protects newer edits from stale saves.
- **Windows and Linux** verify both finished files before opening or exporting a photo. Windows can select compatible exposure groups without creating links. Linux lets you continue without an unusable dark library.
- **Recovery** shows the active operation. Windows restores the hardware summary after denoising. Linux hides actions for the previous photo while it resumes another project.
- **Stacking** checks calibration inputs and unreadable folders, preserves more precision on GPU and corrects FITS coordinates and duration. RGB buffer sizes stay the same. The Metal stacking phase took about 5–6% longer in two full sessions.
- **Large images** use bounded output buffers. Dual stretch avoids several full-size intermediate files.

## Check the results

[Upgrade and accessibility tests](beta2-desktop-checks.md#frozen-installer-upgrades) · [Hardware and additional nights](beta2-desktop-checks.md#final-hardware-and-additional-night-tests) · [M81 and Heart Nebula mosaics](mosaic-validation.md) · [Performance and precision](../performance.md#gpu-rejection-precision) · [History](../history.md#beta-2-source--stack-algorithm-7)

GPU and CPU outputs can still differ near clipping thresholds and mosaic edges. Keep your settings, logs, FITS files and TIFFs private. Share a JPEG or PNG after checking it for identifying details.

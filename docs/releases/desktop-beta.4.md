# Darkroom Desktop Beta 4 candidate

**Feature freeze.** This is a draft for testing. [Desktop Beta 3](desktop-beta.3.md) remains the public download. The candidate builds come from [8e64504](https://github.com/tks98/darkroom/tree/8e645042736b5ce4a8cbcd035d87b4a02a2a41cb).

| Platform | Candidate | Requirements |
|---|---|---|
| Mac | Build 28, DMG | Apple silicon, macOS 14 or later. Ad hoc signed, without notarization. |
| Windows | Build 22, MSI 0.1.22 | Windows 11 x64 and the Visual C++ v14 x64 runtime 14.44 or newer. Unsigned, per user. |
| Linux | Build 21, DEB | Ubuntu 24.04 amd64. Unsigned. CPU inference, with Vulkan stacking on supported devices. |

## What changes for photographers

- Returning to frame review can reuse a verified inspection. The first scan still reads the exposures and can take time on a slow drive.
- On Mac, a failed project switch no longer leaves a pending preview blocking export. On Windows and Linux, Undo after a rejected draft returns to the last accepted edit. Conflicting actions wait for the preview.
- Keyboard users can adjust more controls and follow focus through review. Frame descriptions and setup progress give screen readers more information. The [accessibility checks](../beta-4-audit.md#screen-reader-checks) list exactly what was exercised.
- Building calibration masters from large folders uses less memory. Existing master files still work.
- Macs with 8 GiB of RAM or less process one denoising tile at a time. This can take longer. If processing stops, check disk space, close other applications and resume from the library. Keep the original exposures and calibration folders connected.

## Before upgrading

Close Darkroom and back up the library, project folders, named versions and original exposures. Install under the same account and keep each project on its original platform. Reopen a saved version and check the settings before reprocessing.

GraXpert remains the default. Existing exports stay intact. When you reprocess on a low-memory Mac, Darkroom recomputes denoising because changing the batch can affect rounding. On the two [measured images](../history.md#beta-4-development--denoising-on-low-memory-macs), finished 16-bit TIFFs changed by at most two levels per channel.

## Candidate verification

The [candidate test workflow](https://github.com/tks98/darkroom/actions/runs/52410017297) passed on all three platforms. The Mac build passed the disk image, ad hoc signature, bundled notices and helper checks. The [Windows and Ubuntu packages](https://github.com/tks98/darkroom/actions/runs/52410016988) passed their checksum checks. Compared with the Phase 4 packages, the Ubuntu GTK executable matched exactly and the helper changed. Of 514 files in the MSI cabinets, the two Windows app binaries, helper and source pointer changed. File differences alone do not establish behaviour. The earlier VM checks apply to the builds identified in the audit.

## Checks before publication

The [engineering audit](../beta-4-audit.md) records measurements and their limits. Follow the [release checklist](README.md) with the final installers. Test upgrading from Beta 3 on each platform, including reopening earlier edits and versions, processing an additional night, cancelling and resuming, and checking both exports. Include a physical 8 GiB Mac in the low-memory check where available. Recheck GPU providers on supported hardware. Keep the public download links on Beta 3 until the new assets and their checksums are verified.

# Darkroom Desktop Beta 4

[Downloads and checksums](https://github.com/tks98/darkroom/releases/tag/desktop-beta.4) · [Installation and security prompts](../install.md) · [First photograph](../../tutorials/) · [Test results](beta4-desktop-checks.md)

| Download | Requirements |
| --- | --- |
| [Mac Build 28 · DMG](https://github.com/tks98/darkroom/releases/download/desktop-beta.4/Darkroom-0.1.0-beta.4-build.28-macOS-arm64-adhoc.dmg) | Apple silicon, macOS 14 or later. Ad hoc signed, without Apple notarization. |
| [Windows Build 22 · MSI 0.1.22](https://github.com/tks98/darkroom/releases/download/desktop-beta.4/Darkroom-0.1.22-win-x64.msi) | Windows 11 x64, Visual C++ v14 x64 runtime 14.44 or newer. Unsigned per-user installer. |
| [Linux Build 21 · DEB](https://github.com/tks98/darkroom/releases/download/desktop-beta.4/Darkroom-0.1.0-beta.4-build.21-linux-amd64.deb) | Ubuntu 24.04 amd64. Unsigned package. Vulkan stacking where supported, CPU inference. |

## What changes for photographers

- Returning to frame review can reuse a verified inspection. The first scan still reads the exposures and can take time on a slow drive.
- On Mac, a failed project switch no longer leaves a pending preview blocking export. On Windows and Linux, Undo after a rejected draft returns to the last accepted edit. Conflicting actions wait for the preview.
- Keyboard users can adjust more controls and follow focus through review. Frame descriptions and setup progress give screen readers more information. The [accessibility checks](../beta-4-audit.md#screen-reader-checks) list exactly what was exercised.
- Building calibration masters from large folders uses less memory. Existing master files still work.
- Macs with 8 GiB of RAM or less process one denoising tile at a time. This can take longer. If processing stops, check disk space, close other applications and resume from the library. Keep the original exposures and calibration folders connected.

## Before upgrading

Close Darkroom and back up the library, project folders, named versions and original exposures. Install under the same account and keep each project on its original platform. Reopen a saved version and check the settings before reprocessing.

GraXpert remains the default. Existing exports stay intact. When you reprocess on a low-memory Mac, Darkroom recomputes denoising because changing the batch can affect rounding. On the two [measured images](../history.md#beta-4-development--denoising-on-low-memory-macs), finished 16-bit TIFFs changed by at most two levels per channel.

Beta 3 stacks remain compatible. Upgrades from Beta 1 or 2 may need a full restack. Allow time and disk space for that first run.

## Source and checksums

All three installers use [8e64504](https://github.com/tks98/darkroom/tree/8e645042736b5ce4a8cbcd035d87b4a02a2a41cb). The [matching source archive](https://github.com/tks98/darkroom/releases/download/desktop-beta.4/Darkroom-0.1.0-beta.4-source.tar.gz) covers all three. The combined desktop tag includes the publication notes. Each installer includes third-party notices. The [Linux notices](https://github.com/tks98/darkroom/releases/download/desktop-beta.4/Darkroom-0.1.0-beta.4-build.21-linux-amd64-notices.tar.gz) are also available separately.

Check your download against its individual `.sha256` file or [SHA256SUMS.txt](https://github.com/tks98/darkroom/releases/download/desktop-beta.4/SHA256SUMS.txt). [Stable CLI downloads](https://github.com/tks98/darkroom/releases/tag/v2.0.0) remain separate.

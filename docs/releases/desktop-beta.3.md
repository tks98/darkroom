# Darkroom Desktop Beta 3

[Downloads and checksums](https://github.com/tks98/darkroom/releases/tag/desktop-beta.3) · [Installation and security prompts](../install.md) · [First photograph](../../tutorials/) · [Test results](beta3-desktop-checks.md)

Beta 3 protects your work if a drive disconnects, a download stops or an edit cannot be saved. It also changes how Darkroom measures the sky when stretching linear photographs.

| Download | Requirements |
| --- | --- |
| [Mac Build 27 · DMG](https://github.com/tks98/darkroom/releases/download/desktop-beta.3/Darkroom-0.1.0-beta.3-build.27-macOS-arm64-adhoc.dmg) | Apple silicon, macOS 14 or later. Ad hoc signed, without Apple notarization. |
| [Windows Build 21 · MSI 0.1.21](https://github.com/tks98/darkroom/releases/download/desktop-beta.3/Darkroom-0.1.21-win-x64.msi) | Windows 11 x64, Visual C++ v14 x64 runtime 14.44 or newer. Unsigned per-user installer. |
| [Linux Build 20 · DEB](https://github.com/tks98/darkroom/releases/download/desktop-beta.3/Darkroom-0.1.0-beta.3-build.20-linux-amd64.deb) | Ubuntu 24.04 amd64. Unsigned package. Vulkan stacking where supported, CPU inference. |

## Before upgrading

1. Close Darkroom. Back up the originals, project folders, library and edit history, including named versions. Install under the same account. Keep projects on their original platform.
2. Open a finished photograph and check your edits. Existing results stay as saved. You can open a finished photograph without connecting the telescope drive.
3. Before resuming or reprocessing, reconnect the original exposures and calibration folders at their old locations. Stack algorithm 8 rebuilds earlier stacks. Allow time and space for a full run. To keep an older revision with its named versions on Windows or Linux, preserve that project and process into a new one.

## What you’ll notice

- **Recovery.** You can view the last verified photograph of an interrupted project without marking it complete. That photo may be from an earlier attempt. Older pending single-image imports may need the original file before they can show a verified preview.
- **Editing.** If the Mac cannot save your history, you can stay in the editor, retry or explicitly discard unsaved changes. Darkroom checks saved inputs before reusing them for an edit or another processing stage.
- **Processing.** After excluding exposures, check the updated dark match. Darkroom also reads FITS scaling values written with D exponents and rejects invalid scaling.
- **Background brightness.** The stretch now accounts for the black point when fitting the midtone. Skies can look darker. Check faint detail before reusing a high custom black point. [See the M31, M42, M81 and M110 measurements](../history.md#beta-3-background-calibration).
- **Setup.** Cancel stops the download batch on Windows and Linux. On Mac, choose **Stop after this file**. Retry reuses verified files. GraXpert remains the default denoiser. Models and colour data download separately. StarNet is optional.
- **Export.** On Windows and Linux, choose JPEG or TIFF and leave off the extension or use one that matches. Export from the editor to include changes. Project TIFFs can contain private metadata. On drives that cannot safely create a new file, export locally and copy the finished file to the drive. This includes some exFAT volumes on Mac.

## Source and checksums

Each installer includes third-party notices. Download its matching `.sha256` file or use `SHA256SUMS.txt`. The release includes a [Mac source archive](https://github.com/tks98/darkroom/releases/download/desktop-beta.3/Darkroom-0.1.0-beta.3-macOS-source.tar.gz) and a [shared Windows and Linux archive](https://github.com/tks98/darkroom/releases/download/desktop-beta.3/Darkroom-0.1.0-beta.3-source.tar.gz). The combined desktop tag includes the final documentation. [Stable CLI downloads](https://github.com/tks98/darkroom/releases/tag/v2.0.0) remain separate.

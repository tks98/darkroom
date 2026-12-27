# Desktop Beta 3 installer checks

The Windows and Linux installers and Mac Build 26 used [8dece3b](https://github.com/tks98/darkroom/tree/8dece3b8c3f94338169a547240fd56d249814c95). [Mac Build 27](https://github.com/tks98/darkroom/tree/f9c7ca7bc8900fe0824cf5be696bed67967abd7a) adds guidance for unsupported export volumes. [Download Beta 3](desktop-beta.3.md). See the [engineering audit](../beta-3-engineering-audit.md) for the original failure cases and [history](../history.md#beta-3-source) for the image changes.

## Published builds

The Mac DMG was built locally. The [Ubuntu and Windows workflow](https://github.com/tks98/darkroom/actions/runs/52122550341) built short-lived review artifacts. A push to a beta branch with `[desktop-candidates]` in the tip commit message requests those builds. This creates no tags or releases. The Windows package records the source commit. All three package builders checked the third-party notices.

| Platform | Version | SHA-256 |
| --- | --- | --- |
| Apple silicon DMG | Build 27 | `e2fe433baa10a604aab356b867d7383a8eadabad413baf11de7dba74f4bb77d2` |
| Windows x64 MSI | 0.1.21 | `d9a678e56b7e274248f8f066ecc9422426b024ee031b5e2f2060f9b1ca4b8044` |
| Ubuntu 24.04 amd64 DEB | 0.1.0~beta3+20 | `a4050568b03bab43c6c81a1bd025ce9bff9bfbefd7f5aee2c968485993b5de90` |

## Recovery and image integrity

The [offline helper checks](../../tests/desktop_smoke.py) run across process boundaries. They cover pending imports, changed or missing originals, an incorrect recovery ID, invalid finish records, changed master darks, stale edit inputs and both kinds of export. A verified preview never promotes the project to complete. It can show a photograph from an earlier attempt.

For the upgrade check, use a synthetic 384 × 384 RGB FITS image in stretch-only mode, with no network, external star separation or model files required. Save a named adjustment on a completed Beta 2 project. Keep a separate import for testing interrupted processing. Install the new build over Beta 2. Check the saved version before doing any new processing. Compare project copies byte for byte, try both edited exports, and verify that a name collision never replaces a file.

**Legacy case.** Beta 2 standalone imports lack a finish record. Finished legacy projects still open. Pending imports without that record cannot supply a verified preview. Reconnect the original and resume. After the new finish, disconnect it again and check the read-only preview. A copied checkpoint at a different path correctly fails the resume check. Deliberately reprocessing a finished photograph can change its revision. Windows and Linux keep named edits with the original revision. Preserve the finished project if those versions are needed.

## Installed applications

- **Mac Build 26.** Mounted the ad hoc signed DMG, verified the app signature and installed it in an isolated Applications directory on Apple silicon. Launched with a fresh home and again after replacing Build 25. Checked a named version through the packaged shared helper, recovery after reconnect, unchanged source hashes, and both exports. The native Swift suite separately covered Mac history and carried edits. This was a local install without browser quarantine.
- **Ubuntu.** On the offline x64 GNOME VM, upgraded the installed Beta 2 +19 package, verified package integrity, launched the GTK client and checked the pending library entry. Simulated interruption between helper success and the library update. With the source disconnected, **View** showed a read-only image. Reconnected it and used **Resume** in the UI. Only then did the library mark the entry complete. Removal preserved the project and library. Reinstalled with a fresh home and cache and repeated the helper checks.
- **Windows.** Verified the installer hashes inside the offline Windows 11 Enterprise x64 VM. Installed the Microsoft x64 runtime with elevation and the MSI under the standard test account. Confirmed a responsive WinUI window. The first launch exceeded a six-second test delay. Allowed startup to finish before checking shutdown. Tested the packaged helper, uninstalled and confirmed the project remained. Then installed 0.1.20, created a project with a saved version, upgraded to 0.1.21 and reopened it. Original hashes, edited and project exports, extension checks, collision handling, preview with the source offline, incorrect recovery ID and a competing writer all passed. These checks exercised the engine from PowerShell. They did not drive the file pickers.

The first Windows checksum sidecar used CRLF. The digest matched, but macOS `shasum -c` interpreted the carriage return as part of the filename. The candidate workflow now writes a single LF, verified with a test file on Windows. This does not change the MSI itself.

## Additional coverage

A local TCP stream stalled during file two of setup. Cancellation preserved the first verified model, an unrelated partial, library and versions, and allowed retry. A child-process test exercised the three-second shutdown limit. The [editor tests](../../src/editor/tests.rs) check conflicting extensions, 16-bit TIFF, metadata removal from a synthetic legacy JPEG, a competing destination writer and a source replacement during verification.

## Hardware and usability

The packaged helpers processed nine 30-second S30 Pro broadband exposures of M42 at full resolution. A second import added seven exposures from another night and a renamed copy of an original. The scan identified one duplicate. All three stack logs reported 9 of 9 and 15 of 16 frames, yielding 1671 × 3823 and 1612 × 3663 pixels. The tests used the Nebula look, recommended mode, stars kept and no dark. See [background calibration](../history.md#beta-3-background-calibration) for the separate four-target stretch comparisons.

| Host | Stacking | Denoising | First project |
| --- | --- | --- | ---: |
| Apple M1 Max, Build 27 | Metal | Core ML | 13.1 s |
| GeForce RTX 3080 Ti, MSI administrative extraction | Vulkan | DirectML | 17.6 s |
| Intel HD 530, Ubuntu 24.04 container with physical GPU access | Vulkan | CPU | 452.4 s |

These are single processing times with cached setup data, excluding import and export. The Ubuntu environment had three CPU cores and 6 GiB of memory. CPU denoising accounted for 432.8 seconds of its first run. The Windows run used the packaged engine without replacing an existing desktop installation. The separate VM checks above exercised installed applications.

- **Mac.** Repeated the clean install and packaged recovery checks with Build 27. The native test suite passed. Used accessibility actions to open Setup, download real processing files and return to import. The combined project took 12.0 seconds. Both JPEG and TIFF exports for both projects matched Build 26 byte for byte.
- **Windows.** The combined project took 16.1 seconds. On Mac and Windows both projects resumed without stage execution. Their exports matched the corresponding final files, and the originals and first project retained their hashes. A separate live denoise download in an isolated cache on each machine stopped at the helper’s first progress event with no partial model left behind.
- **Linux.** Opened the first project in GTK on a 1280 × 800 virtual display. Used keyboard navigation to enter the editor, generated the five looks, applied Natural and saved a named version. Exported the full-size edit through the GTK file picker and decoded the 1671 × 3823 JPEG. Tested both project export formats through the packaged engine.

On a Mac exFAT disk image, the filesystem refused exclusive rename for JPEG and TIFF. The new message directs the user to save locally and copy in Finder. The failed saves left no partial file. No physical exFAT card or browser quarantine was tested in this pass. Accessibility checks here do not establish spoken screen-reader output.

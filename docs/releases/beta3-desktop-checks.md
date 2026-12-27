# Desktop Beta 3 candidate checks

These checks cover [8dece3b](https://github.com/tks98/darkroom/tree/8dece3b8c3f94338169a547240fd56d249814c95). [Beta 2](desktop-beta.2.md) remains the public release. See the [engineering audit](../beta-3-engineering-audit.md) for the original failure cases and [history](../history.md#beta-3-source) for the image changes.

## Candidate builds

The Mac DMG was built locally. The [Ubuntu and Windows workflow](https://github.com/tks98/darkroom/actions/runs/52122550341) built short-lived review artifacts. A push to a beta branch with `[desktop-candidates]` in the tip commit message requests those builds. This creates no tags or releases. The Windows package records the source commit. All three package builders checked the third-party notices.

| Platform | Version | SHA-256 |
| --- | --- | --- |
| Apple silicon DMG | Build 26 | `6707f95a749edf7b4fd5486203c3bf319b1b759b45629c2dbb483aa65e4d7b90` |
| Windows x64 MSI | 0.1.21 | `d9a678e56b7e274248f8f066ecc9422426b024ee031b5e2f2060f9b1ca4b8044` |
| Ubuntu 24.04 amd64 DEB | 0.1.0~beta3+20 | `a4050568b03bab43c6c81a1bd025ce9bff9bfbefd7f5aee2c968485993b5de90` |

## Recovery and image integrity

The [offline helper checks](../../tests/desktop_smoke.py) run across process boundaries. They cover pending imports, changed or missing originals, an incorrect recovery ID, invalid finish records, changed master darks, stale edit inputs and both kinds of export. A verified preview never promotes the project to complete. It can show a photograph from an earlier attempt.

For the upgrade check, use a synthetic 384 × 384 RGB FITS image in stretch-only mode, with no network, external star separation or model files required. Save a named adjustment on a completed Beta 2 project. Keep a separate import for testing interrupted processing. Install the new build over Beta 2. Check the saved version before doing any new processing. Compare project copies byte for byte, try both edited exports, and verify that a name collision never replaces a file.

**Legacy case.** Beta 2 standalone imports lack a finish record. Finished legacy projects still open. Pending imports without that record cannot supply a verified preview. Reconnect the original and resume. After the new finish, disconnect it again and check the read-only preview. A copied checkpoint at a different path correctly fails the resume check. Deliberately reprocessing a finished photograph can change its revision. Windows and Linux keep named edits with the original revision. Preserve the finished project if those versions are needed.

## Installed applications

- **Mac.** Mounted the ad hoc signed DMG, verified the app signature and installed it in an isolated Applications directory on Apple silicon. Launched with a fresh home and again after replacing Build 25. Checked a named version through the packaged shared helper, recovery after reconnect, unchanged source hashes, and both exports. The native Swift suite separately covered Mac history and carried edits. This was a local install without browser quarantine.
- **Ubuntu.** On the offline x64 GNOME VM, upgraded the installed Beta 2 +19 package, verified package integrity, launched the GTK client and checked the pending library entry. Simulated interruption between helper success and the library update. With the source disconnected, **View** showed a read-only image. Reconnected it and used **Resume** in the UI. Only then did the library mark the entry complete. Removal preserved the project and library. Reinstalled with a fresh home and cache and repeated the helper checks.
- **Windows.** Verified the installer hashes inside the offline Windows 11 Enterprise x64 VM. Installed the Microsoft x64 runtime with elevation and the MSI under the standard test account. Confirmed a responsive WinUI window. The first launch exceeded a six-second test delay. Allowed startup to finish before checking shutdown. Tested the packaged helper, uninstalled and confirmed the project remained. Then installed 0.1.20, created a project with a saved version, upgraded to 0.1.21 and reopened it. Original hashes, edited and project exports, extension checks, collision handling, preview with the source offline, incorrect recovery ID and a competing writer all passed. These checks exercised the engine from PowerShell. They did not drive the file pickers.

The first Windows checksum sidecar used CRLF. The digest matched, but macOS `shasum -c` interpreted the carriage return as part of the filename. The candidate workflow now writes a single LF, verified with a test file on Windows. This does not change the MSI itself.

## Additional coverage

A local TCP stream stalled during file two of setup. Cancellation preserved the first verified model, an unrelated partial, library and versions, and allowed retry. A child-process test exercised the three-second shutdown limit. The [editor tests](../../src/editor/tests.rs) check conflicting extensions, 16-bit TIFF, metadata removal from a synthetic legacy JPEG, a competing destination writer and a source replacement during verification.

See [background calibration](../history.md#beta-3-background-calibration) for the four real-image comparisons. These used saved inputs. They did not repeat the entire hardware processing matrix. Physical exFAT media, fresh browser downloads, live network interruption and spoken screen-reader output need separate checks before publication.

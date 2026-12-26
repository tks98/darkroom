# Beta 2 desktop checks

25 December 2026 · Local candidates for [Windows](../../windows/README.md#beta-2-source-candidate) and [Ubuntu](../../linux/README.md#beta-2-source-candidate). The public installers remain [Beta 1](README.md#combined-release).

## First installed workflow

Each offline x86-64 VM processed the same nine 30-second S30 Pro broadband exposures of M42 with the recommended Nebula look, no master dark and no StarNet. Each guest had three virtual CPUs, 7 GiB of memory and a 1280 × 800 desktop. Model files and colour data were staged in advance.

| Check | Windows 11 Enterprise LTSC | Ubuntu 24.04 |
| --- | --- | --- |
| Installation | Microsoft x64 runtime installed by an administrator, then per-user MSI 0.1.10 in passive mode | Installed 0.1.0~beta2+0, then upgraded to +1 after processing. Package integrity passed. |
| Selection | Added nine copies with gain changed from 200 to 100. A standard account selected gain 200. The exposure list contained all nine originals and zero copies. | An empty sibling dark library triggered a warning. Continuing without a dark led to a new scan and saved that choice. |
| Cancellation | Cancelled during colour calibration and closed the app. | Cancelled after background correction and closed the app. |
| Library | Resumed at colour calibration and finished in 7 min 11 s after resume. | Resumed at colour calibration, then reopened the finished project after the package upgrade. |
| Export | 3,698,386-byte JPEG and 45,276,558-byte TIFF | 3,698,372-byte JPEG and 45,276,558-byte TIFF |

On each platform the stack and background-corrected files kept their SHA-256 hashes through recovery. Each export matched its project file and the corresponding **same-platform** Beta 1 run. The platforms produced different bytes. Uninstalling preserved the project outputs, exports and all nine original input hashes.

## Damage checks to repeat

1. Copy the two finished images to a disposable folder without the logs. Open the intact pair.
2. While the preview is visible, truncate only the copied TIFF to 128 bytes. Try exporting it to a new destination. Both clients cleared the preview, disabled export and wrote no new file.
3. Try opening the damaged pair with its intact JPEG. Both clients rejected it. The intact project remained usable. Windows also showed the failed check in Library.
4. For recorded projects, the Rust regression test covers a same-size edit and a finish interrupted between file replacements. A local CLI replay after an incomplete finish regenerated both synthetic images byte for byte.

## Scope of the first runs

The final Linux package was exercised from saved-project open through both exports and damage checks. Processing and cancellation ran on the earlier candidate. Linux compilation overlapped CPU processing, so do not compare elapsed times. Windows can still show the last inference provider in the footer after completion. Use the completion message and export controls to identify a finished run.

Repeat online setup, the public download path, GPU checks and the full workflow on release builds before publishing. The VM checks cover one target and do not establish GPU performance.

## Rust input protection after the VM runs

These checks used disposable synthetic FITS files on macOS. The Windows and Linux installers above predate these fixes. Four CLI regression tests failed against the previous executable and passed after the changes.

| Check | Result |
| --- | --- |
| Choose a stack output that would overwrite the supplied bias, including when a dark calibrates the lights | The stacker rejected the collision before writing. The tests also cover the secondary mosaic output. |
| Change the bias while the raw flats are disconnected | Processing stopped. After reconnection, the test flat rebuilt with a value of 0.21875 instead of the stale 0.234375. |
| Disconnect one calibration input and change another | The remaining change prevented reuse of the saved stack. |
| Remove read permission on one of two nights | The previous executable replaced an eight-frame stack with four frames. The updated executable identified the unreadable night and preserved the stack, log and settings record byte for byte. |

Valid eight-frame CPU stacks matched the previous executable byte for byte, both uncalibrated and with a dark, bias and raw flats. The release build, macOS app checks and 146 enabled Rust tests passed. The optional CPU deconvolution comparison also passed separately.

## Stack algorithm 6 and output memory

These source checks also postdate the VM installers. On the M1 Max, the release build, 160 enabled Rust tests, optional CPU deconvolution comparison and macOS app checks passed. See [image changes](../history.md#beta-2-source--stack-algorithm-6) and [measurements](../performance.md#beta-2-engine-measurements).

| Scenario | Check |
| --- | --- |
| Rejection | A spike against a flat background was rejected on CPU, both Metal RGB upload paths and 2× Bayer drizzle. The tests include unequal weights, near-constant channels and diagnostic counts. |
| FITS coordinates and duration | The test rejected a 90-second first frame, followed the chosen reference and verified sky-to-pixel round trips on three grids, including drizzle. |
| Mosaic registration | Tests covered a six-star fit, duplicate matches, failed refinement and invalid geometry. Nine real exposures from each of M31 and M42 registered in mosaic mode. |
| GPU memory limits | Forced one, two and eight RGB slots on Metal, then compared all pixels and four maps on a rotated fixture. |
| Image publication | A nonfinite sample in the last chunk left an existing FITS intact. Both FITS row orders matched the displayed TIFF. Dual stretch left unrelated files under the old temporary names untouched. |
| Strength changes | Zero strengths bypassed inference. Nonzero sky strength reused the correct prediction when the target strength was zero. |

## Mac recovery checks

The local Mac build passed `bash macos/test.sh` with disposable libraries. The [recovery guide](../../macos/README.md#in-the-local-beta-2-build) describes the choices available when the index is damaged. The recovery screen also fit a 980 × 520 SwiftUI window.

- With a malformed record between two interrupted imports, both valid jobs survived. A missing index could be recovered from its backup. A failed read offered Retry and blocked writes.
- Moving a folder away and back retained edits after an undo and a new branch of edits. A copy opened independently. Conflicting histories stayed intact, and the app reported the conflict.
- Blocking only the backup write preserved the newest named version through a subsequent edit. The app rejected a stale write and repaired the backup after access returned.

## Rebuilt packages with stack algorithm 6

The private packages below include the Rust input and output changes in `a2ad34c`. Both builds used the locked dependencies and passed their notice checks. The offline guests used the same nine M42 exposures and CPU settings as the first runs.

### Ubuntu 24.04

Installed `0.1.0~beta2+2` and checked the package with `dpkg -V`. After cancellation during denoising, the library reopened the session at denoising. The stack, background correction and colour calibration kept their timestamps and SHA-256 digests. Both exports matched the project files. Truncating a disposable TIFF after its preview opened stopped export and left no destination file. Uninstalling preserved the project, both exports and the nine inputs.

In a separate headless CPU replay under WSL, the helpers from +1 and +2 produced byte-identical JPEG and TIFF files. Both hashes matched the Ubuntu VM exports. The Linux build environment also passed 161 enabled engine tests and seven GTK client tests.

### Windows 11 Enterprise LTSC

The Microsoft x64 runtime and per-user MSI 0.1.11 both returned zero. A standard account processed M42 using the keyboard, cancelled during colour calibration, reopened Darkroom and resumed from Library. The app reported completion 7 min 17 s after resume. The stack and background file kept their timestamps and hashes. Both exports matched the project files and the recorded 0.1.10 hashes. The same checks and all nine input hashes passed after uninstall.

The footer still displayed **Denoising on CPU** after completion. The finished photograph and exports were available. Separately, the packaged Windows helper passed `windows/test-recovery.ps1` on the build PC, including the wrong recovery ID, concurrent use, stack reuse, byte-identical TIFF recovery and rejection of a truncated TIFF.

### Remaining release checks

The guests used preloaded models and colour data. Repeat online setup and accelerated processing on physical hardware before publishing. Include a real sparse multi-pointing mosaic and verify upgrade with and without the original drive connected. The first new stack needs the originals. Compare exports within each platform. Windows and Linux produced different bytes for this session.

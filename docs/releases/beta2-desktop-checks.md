# Beta 2 desktop checks

25 December 2026 · Local candidates for [Windows](../../windows/README.md#beta-2-source-candidate) and [Ubuntu](../../linux/README.md#beta-2-source-candidate). The public installers remain [Beta 1](README.md#combined-release).

## Installed workflow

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

## Scope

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

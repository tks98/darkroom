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

In 0.1.11 the footer still displayed **Denoising on CPU** after completion. The finished photograph and exports were available. Separately, the packaged Windows helper passed `windows/test-recovery.ps1` on the build PC, including the wrong recovery ID, concurrent use, stack reuse, byte-identical TIFF recovery and rejection of a truncated TIFF.

## Online setup and GPU checks

25 December 2026 · The Windows MSI 0.1.12 changes the footer. The Ubuntu package is still `0.1.0~beta2+2`. All runs below used the same nine M42 lights, Nebula, no dark and no StarNet. Logs identified the actual stack backend and both ONNX providers. A successful hardware probe alone does not establish which provider ran.

### Windows 11 clean installation

After installing the x64 runtime and MSI 0.1.12 in a fresh Enterprise LTSC guest, a standard user chose **Download missing files** and saw **Models and colour profiles ready**. The guest used CPU stacking and inference. Cancelling during denoising restored the idle hardware summary. **Resume processing** returned to denoising and the photo finished in 8 min after resume.

The [UI Automation test](../../windows/test-status.ps1) observed **Denoising on CPU** and passed when the finished view showed the exact pre-run summary again. Both exports matched the project files and the earlier offline Windows results. All nine input hashes still matched. The error path shares the same cleanup code, but this test did not induce a model failure.

### Accelerated runs

| Environment | Stacking | Background and denoising |
| --- | --- | --- |
| Windows packaged helper, GeForce RTX 3080 Ti | Vulkan | DirectML |
| Ubuntu 24.04 GTK package, Intel HD Graphics 530 | Vulkan | CPU |
| Windows optional CUDA build, RTX 3080 Ti | Vulkan | CUDA |
| Ubuntu 24.04 under WSL 2, optional CUDA build, RTX 3080 Ti | Rayon CPU | CUDA |

On the NVIDIA PC the Windows helper from the MSI staging directory started with an empty cache. It reported all three dependencies missing, downloaded the background and denoise models and Siril database, then reported all three ready. The matched run with Gaia data cached took 15.0 seconds, including 0.7 seconds for stacking and 9.2 seconds for the denoise stage. A separate recovery test with a discovered master dark also passed. The PC had no interactive desktop session.

The installed GTK app ran on a virtual display in a disposable Ubuntu 24.04 container with access to the physical Intel GPU. **Download files** populated an empty cache. Colour calibration fetched two Gaia XP chunks and matched 155 stars. The Vulkan log recorded 15 staged upload groups and all nine exposures stacked in 1.2 seconds.

The optional CUDA checks used separate release builds of the workspace helper with CUDA 12 and cuDNN 9. Neither installer bundles this backend. Both models ran on CUDA and denoising used batches of eight. These were single functional checks under different loads. Do not infer a provider speed ranking from them.

### Output comparison

The GTK app's JPEG and 16-bit TIFF exports matched their project files byte for byte. All original exposure hashes were unchanged. The Linux CPU replay matched the earlier Ubuntu VM exports. In each of the first two comparisons below, the two stack FITS files had identical SHA-256 digests.

For each 2,000 × 3,773 final TIFF pair, take the absolute difference of all 22,638,000 RGB channel samples and divide by 257 to express the result on a 0–255 scale.

| Pair | Mean | 99th percentile | Maximum | Samples over 1 |
| --- | ---: | ---: | ---: | ---: |
| Windows DirectML vs Windows CUDA | 0.0055 | 0.0195 | 8.93 | 25 |
| Linux CPU vs WSL CUDA, both CPU stacked | 0.0052 | 0.0156 | 10.05 | 24 |
| Linux CPU vs Intel Vulkan with CPU inference | 0.0340 | 0.1907 | 33.67 | 58,225 |
| Linux CPU vs Windows Vulkan with DirectML | 0.0330 | 0.1868 | 33.67 | 58,178 |

The largest differences from the Linux CPU reference were at the same green sample in both Vulkan runs. At zero-based column 1164, row 1109, the Windows Vulkan stack already differed from the WSL CPU stack before inference (0.020940 vs 0.026662). The difference persisted through colour calibration and stretching.

To isolate stacking, I copied the same project configuration into two new work folders on the Windows PC. I ran the same CLI with `stack --maps` and `stack --maps --cpu`. The Vulkan stack matched the packaged helper's stack byte for byte. At that sample, Vulkan rejected one high observation and the CPU retained all nine. The low or high rejection count differed in 27,365 of 22,638,000 samples (0.12%). Of 28,115 linear stack samples differing by more than 0.0001, 27,343 also differed in rejection counts. This narrows the discrepancy to examine next. It does not tell us which decision was better.

## Rejection follow-up on stack algorithm 7

The same nine M42 exposures reproduced the green discrepancy on Metal. At the affected location, CPU, updated Metal and updated Intel Vulkan now all keep the high observation. The new Vulkan CLI ran on an Intel HD Graphics 530 with 15 staged upload groups under Ubuntu 24.04. All nine original hashes were unchanged. For the [precision experiment and timings](../performance.md#gpu-rejection-precision), compare each GPU against CPU on its own machine.

| Field and backend | Low or high counts differing from CPU, algorithm 6 → 7 | Mean absolute linear difference from CPU, algorithm 7 | Maximum, algorithm 7 |
| --- | ---: | ---: | ---: |
| M42, Metal | 27,380 → 235 | 0.000000043 | 0.002555 |
| M31, Metal, 15 of 16 retained | 31,809 → 268 | 0.000000022 | 0.000940 |
| M42, Intel Vulkan | Earlier count unavailable → 227 | 0.000000042 | 0.002555 |

For each of the three Mac M42 stacks, we repeated background extraction on CPU, SPCC, Core ML denoising and the same Nebula finish with StarNet off. Relative to the CPU-stacked TIFF, the mean absolute difference on a 0–255 scale fell from 0.0730 to 0.00394. The number of channel samples differing by more than one level fell from 68,675 to 630. The maximum fell from 46.03 to 26.26. These are small overall differences with some larger individual outliers.

The [real mosaic check](mosaic-validation.md) covers sparse and deep M81 and Heart Nebula selections. The release build, 163 enabled Rust tests and Mac app checks passed. The optional CPU deconvolution comparison passed separately. The new GPU regression tests cover a rejection near a half-float rounding boundary and a subpixel warp far from the origin. They return early when no GPU is available.

## Upgrading from Beta 1

We installed the published Beta 1, completed one M42 project and interrupted a second after stacking, then installed Beta 2 over it under the same account. To simulate a disconnected drive, we moved only the test exposure folder. These CPU checks used candidates with stack algorithm 6. The GPU change above and GTK correction below came later.

- **Windows 11 Enterprise LTSC x64 VM, MSI 0.1.9 to 0.1.12.** With the original folder offline the two library records, two project markers, two stacks and two finished files kept their hashes across installation and offline use. The finished photo exported as JPEG and TIFF. The interrupted job asked for the original folder. After reconnection, it rebuilt the algorithm 5 stack with algorithm 6 and finished in 7 min 48 s. Both projects were marked finished. The two JPEGs and the offline JPEG export matched byte for byte. The three TIFF hashes also matched. All nine original hashes were unchanged.
- **Ubuntu 24.04, Build 15 to 0.1.0~beta2+2.** In separate disposable installations under WSL 2 with a virtual display, we upgraded with and without the originals connected. The full-size finished project opened and exported both formats offline. Resume required reconnection and started stacking again. The connected run finished the second project using nine central crops and exported both formats. Each export matched its project file.
- **macOS, source check.** In a disposable library, a Beta 1 build saved two edits and a named version on a synthetic TIFF. Current code kept the library entry while the project was offline, reopened both edits and the version after reconnection, and preserved redo after an undo and reopen. This exercised the history code with isolated storage, without installing a DMG.

During the Linux tests, resuming another project left the previous photo’s instructions and controls in the sidebar. The rebuilt GTK client now shows the active recovery instead. Cancelling restores the earlier photo and controls. We checked resume, cancellation and missing originals with the rebuilt client and the +2 helper. All eight GTK tests passed.

### Remaining release checks

Rebuild the packages with stack algorithm 7 and the GTK fix. Repeat the upgrade and export checks with the release artifacts. Verify the installed Windows GUI and the new shader on a physical NVIDIA desktop. The Intel Vulkan and Metal results above do not establish NVIDIA parity.

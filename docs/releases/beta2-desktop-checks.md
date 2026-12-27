# Beta 2 desktop checks

25 December 2026 · Local candidates for [Windows](../../windows/README.md#review-combine-and-edit) and [Ubuntu](../../linux/README.md#review-combine-and-edit). The public installers remain [Beta 1](README.md#combined-release).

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

The local Mac build passed `bash macos/test.sh` with disposable libraries. The [recovery guide](https://github.com/tks98/darkroom/blob/desktop-beta.2/macos/README.md#in-beta-2) describes the choices available when the index is damaged. The recovery screen also fit a 980 × 520 SwiftUI window.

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

## Release candidate verification

The three installers use [source 15d5aff](https://github.com/tks98/darkroom/tree/15d5aff7562ab52f7266f51d0d241682fcfca45d) and stack algorithm 7. The [upgrade guide](desktop-beta.2.md) lists requirements. The earlier checks above refer to their original builds.

### Mac Build 25

Both local DMGs passed their recorded SHA-256 checks. We mounted Builds 24 and 25 read-only, verified the signatures and copied each app to the same disposable installation location in turn. The packaged engines each processed the nine full-resolution S30 Pro exposures of M42 with no dark, Nebula and StarNet off. Build 25 used Metal and Core ML denoising, finished in 15.7 seconds and produced a 2,000 × 3,773 photo.

Each app launched with an isolated home. We used a Swift test harness compiled from the respective sources with the packaged helpers to save a saturation change and a named version, verify them after upgrade, and test JPEG and TIFF export without the source exposures. Reopening and exporting again reproduced both files byte for byte. This did not exercise the Finder security prompt or the Save panel.

An initial CLI fixture used a one-time `--stars keep` override while the saved recipe still requested StarNet. The editor could open the final photograph but could not render new edits without the missing starless layer. We repeated the history and export check with the setting saved in the recipe before editing. See [Mac recovery notes](https://github.com/tks98/darkroom/blob/desktop-beta.2/macos/README.md#in-beta-2). Desktop imports save the choice.

### Windows Build 13

- On the physical RTX 3080 Ti desktop, we ran the WinUI app from the MSI administrative image, leaving the installed Beta 1 in place. UI Automation imported nine full-size M42 exposures. The recommended look used a discovered 30-second dark with a temperature warning. The app finished in 24 seconds. Logs confirmed Vulkan stacking and DirectML for background extraction and denoising. The footer returned to the hardware summary. Both exports matched the project files. The helper also passed the recovery and damage script.
- For the separate GPU comparison we used the same nine lights without the dark and ran the matching Windows CLI with `stack --maps` and `stack --cpu --maps`. The MSI helper matched the build output by SHA-256. At the original green sample CPU measured 0.02666193 and Vulkan 0.02666182. Neither rejected a high observation. Across 22,638,000 samples, rejection count differences fell from 27,365 to 227. The new mean absolute linear difference was 0.0000000419 with a maximum of 0.002555.
- A clean Windows 11 x64 VM installed the runtime and published Build 9, then downloaded the models and colour data. We processed nine 1,024 × 1,280 central crops of the same lights and interrupted a second run. The per-user MSI upgrade to Build 13 preserved all eight checked project files with the originals offline. We opened the completed project, exported both formats and confirmed the interrupted project requested reconnection. After restoring the source path, the interrupted project rebuilt its stack and finished in 1 min 44 s. Its JPEG and TIFF matched the Beta 1 outputs and offline exports exactly. Uninstall retained both projects, exports and all nine input hashes.

### Ubuntu Build 16

We used an offline Ubuntu 24.04 x64 VM with the processing models and colour data already available. The published Build 15 processed nine 1,024 × 1,280 M42 crops on CPU. We cancelled a second project after stacking, closed the app and disconnected the exposure folder.

Installing Build 16 over Build 15 preserved the SHA-256 hashes of both library entries, import records and stacks plus the finished JPEG and TIFF. The library directory retained mode 0700 and the records retained mode 0600. The finished project opened offline and both exports matched the project files byte for byte. Resume asked for the original drive and left the finished photo accessible. After reconnection, the sidebar showed recovery controls and the interrupted project rebuilt its stack with algorithm 7. The finished project kept algorithm 5.

Both projects finished with byte-identical JPEG and TIFF files on this CPU fixture. Uninstall preserved all 12 checked project, export and library files and all nine original hashes.

## Shared editor candidates

These offline x64 VM checks use a copy of a solved 1,499 × 3,481 Orion project, nine 30-second S30 Pro broadband lights and a private model and catalogue cache. Stars were kept. The editor and raw processing tests use separate copies. Neither guest measures hardware acceleration.

### Ubuntu 24.04 amd64, Build 18

Installed the DEB and verified the package files. In GTK, dragged a crop corner to produce a 1,359 × 3,080 view, moved the comparison divider, displayed Orion sky labels and saved a version. Selected eight of nine frames in **Review frames**. The import manifest excluded the correct file. All eight selected frames stacked on the CPU.

The smaller offline Gaia cache lacked coverage for this selection. After supplying the full local catalogue cache, a library resume kept the stack and background files byte-for-byte with unchanged modification times. Colour calibration matched 151 stars in the plate solve. Cancelled during CPU denoising. This test did not run the new stack to completion.

Fixed a library caption that counted excluded frames. Rebuilt and reinstalled the package, repeated the selection and checked the new record showed eight frames. The installed helper read the existing named version, generated nine review cards, rendered a comparison and histogram, undid the edit and exported both formats. Verified the nine originals and five project files against their input hashes. Removed the package. The separate Linux suite passed ten tests, including retained frame counts when adding another night.

### Windows x64, physical hardware

Ran the packaged workspace helper on the build PC using [the recovery test](../../windows/test-recovery.ps1) with `-ExcludeFirst`. The first build correctly rejected a changed selection but gave an unhelpful missing-file error. A different frame list produces a different manifest filename. Build 18 identifies a changed exposure list or missing originals and asks the user to reconnect or import again.

With the corrected helper the nine review cards were available and eight exposures stacked at 1,671 × 3,823. The log recorded Vulkan on a GeForce RTX 3080 Ti (0.9 seconds for stacking) and DirectML for denoising (4.3 seconds after loading). These are individual stage observations on a small fixture. The recovery test rejected a different exclusion of the same size, a wrong recovery ID and concurrent access. Regenerating a missing final TIFF preserved the stack modification time and reproduced the TIFF bytes. A truncated TIFF with a valid JPEG failed validation.

### Windows 11 x64, standard account

Restored the clean offline evaluation VM, verified the Microsoft runtime installer and installed the runtime with administrator credentials. The per-user MSI ran under a standard account. In Build 17, opened the finished Orion project, displayed its RGB histogram, crop outline, split comparison and sky labels, applied a visual look and saved a named version. The version survived an upgrade to Build 18. The installed helper rendered the sky and comparison views, returned all nine thumbnails and exported both formats. The originals and project files passed all 14 checksum checks.

The upgrade exposed two issues. The bottom row of frame review was clipped in a short window. Alt+F4 bypassed the draft confirmation during cropping. Build 19 adjusts the preview height, lets the review panel scroll and shares the discard prompt between the editor and window close actions.

After upgrading to Build 19, verified both selection actions were visible at the default size on a 1,280 × 800 desktop. Excluding the second frame showed eight retained. Dragged a crop, used Alt+F4 and kept editing. The comparison showed the retained 1,238 × 2,866 crop against the version from Build 17. Confirming discard on the next close exited the app. The helper reproduced both Build 18 exports and reported the saved version. MSI removal succeeded. The test wrapper then looked for an unrelated processing project that was absent. A separate post-removal check found the version record and verified all 14 original file hashes.

### Export comparison

Using the same copied project, set the editor recipe to `{"sat":1.75,"levelBlack":0.025}` and exported JPEG and TIFF with the installed helpers. The Linux and Windows hashes differed. We reproduced each VM's hashes separately on the physical PC using the packaged Windows helper and the unpacked Ubuntu package under WSL. We decoded the full files and compared absolute differences across 15,654,057 RGB channel samples per format.

| Format | Samples that differed | Maximum absolute difference |
| --- | ---: | ---: |
| 16-bit TIFF | 258 | 2 out of 65,535 |
| JPEG decoded to 8-bit RGB | 127 | 3 out of 255 |

These observations cover one project and one edit. They do not establish platform-wide numerical tolerances. Byte-for-byte recovery on the same backend remains a separate check.

## Frozen installer upgrades

These tests cover the installed apps on offline x64 VMs using CPU processing, preloaded processing models and a local Gaia cache. The input was nine real 30-second M42 exposures cropped to 1,024 × 1,280 pixels. Each test starts with the published Beta 1 installer, a finished project and a second project cancelled after stacking. The library and projects stay in place during the upgrade. These checks do not measure network setup or GPU performance.

| Candidate file | SHA-256 |
| --- | --- |
| `Darkroom-0.1.20-win-x64.msi` | `29f4ee4e6a97e37d071818ee7f6b6f2375c9de1d151c8c6988397ebf09f9366d` |
| `darkroom-preview_0.1.0~beta2+19_amd64.deb` | `597d7daac1671a835ddf87c2d7cec14822363a59ef2a90558dbd2598ddcbb150` |

### Ubuntu 24.04, Build 15 to Build 19

The DEB upgrade preserved nine hashes across the library, import records, stacks and completed outputs. An earlier failed import had left a third library entry without a checkpoint. The candidate shows **Unavailable** for that entry and keeps it for reconnection. New failed requests that never created a project folder no longer leave a Resume button.

With the source folder disconnected, the saved image opened and exported in both formats. The interrupted project gave a reconnect prompt. With Orca enabled on Wayland, we checked the AT-SPI names and Orca speech log for keyboard navigation, including project identity, state and timestamp, the recovery dialog, Cancel, completion and the saved export path. The original buttons announced only the action.

After reconnecting the exposures, Resume rebuilt the stack with algorithm 7. The saved Beta 1 project retained algorithm 5. Colour calibration matched 114 Gaia stars. The two JPEGs were identical, as were the two 16-bit TIFFs. The offline and resumed exports matched their project originals byte for byte. Removing the package preserved all 15 project, library and export hashes plus all nine exposure hashes. The library directory and record permissions were 0700 and 0600 respectively.

We also tabbed through the editor, checking Orca prompts for the original toggle, editing mode, looks, selective edits and the version name field. Orca read progress percentages during denoising. It announced the finished photograph description when opening the saved project. The progress log ended at 100% on the resumed run.

### Windows 11 x64, Build 9 to Build 20

Used a standard account on the clean evaluation VM. Verified the Microsoft runtime signature and package hashes. Only the runtime needed administrator credentials. The published Build 9 MSI completed one photograph and we cancelled a second during denoising.

The first run on Build 19 exposed a library accessibility issue. UI Automation named rows by target and status alone. Two saved projects of the same target would have identical names. Build 20 includes the local session date and time, falling back to the folder name for older projects.

Opening the saved project on Build 19 rewrote its library entry with four optional fields set to null. Removing just these fields from a test copy reproduced the original SHA-256. We restored the test record from that verified copy and checked all eight hashes before repeating the upgrade from Build 9.

The Build 20 MSI returned zero and preserved all eight hashes. The disconnected source triggered a reconnect message on Resume. The finished project still opened and exported JPEG and TIFF. Reopening it produced the same library record hash as on Build 19, with the seven remaining hashes unchanged.

After reconnecting, the interrupted project rebuilt its algorithm 5 stack with algorithm 7 and finished in 55 seconds. Both library entries were complete. All four exports matched their project files byte for byte, and both runs produced identical JPEG and TIFF hashes. The MSI uninstalled successfully. We rechecked ten library and project hashes, all four exported files and the nine originals after removal.

With Narrator running, we used the keyboard to select projects, trigger recovery, reach Cancel, export both formats and enter the editor. UI Automation exposed distinct timestamps even after both M42 rows had the same status. We inspected the editor names for comparison, canvas tool, mask view, looks, version name and exports. The headless console provided focus and UI Automation evidence only. We could not verify Narrator audio.

## Final hardware and additional-night tests

All three packages used the same nine 30-second M42 broadband exposures from 8 December and seven from 9 December, plus a renamed duplicate of one earlier frame. The S30 Pro frames were processed with the recommended stacking mode, Nebula look and stars kept. The new projects recorded seven additions and 16 distinct exposures. The stacker registered all 16 and retained 14 on each system. All original hashes and all regular files in the earlier project remained unchanged.

| Package and test path | Stacking | Denoising | First project | Combined project |
| --- | --- | --- | ---: | ---: |
| Mac Build 25, helper in mounted DMG | M1 Max, Metal | Core ML | 17.5 s | 12.3 s |
| Windows Build 20, helper extracted from MSI | RTX 3080 Ti, Vulkan | DirectML | 25.5 s | 16.9 s |
| Ubuntu Build 19, installed GTK client in a container with physical GPU access | Intel HD 530, Vulkan | CPU | 92.5 s denoising | 60.0 s denoising |

Mac and Windows timings cover one processing request after inspection. Both used full-resolution exposures. The second run had warm caches and a smaller common field. Both helpers rejected a duplicate-only addition and a destination inside the previous project. Both verified the finished outputs. The combined JPEGs were 1,744 × 3,584. The mean absolute difference between Mac and Windows was 0.71 per decoded 8-bit channel, with a 99th percentile of 3. These are observations for one field and do not define tolerances for other images.

The Ubuntu test used central 1,024 × 1,280 Bayer crops on an isolated X display with three CPU cores. Only denoising time is reported for those crops. **Add another night** showed seven additional frames and nine previous ones. Both exports matched their project files byte for byte. **Open previous project** returned to the original image. The [VM checks](#frozen-installer-upgrades) separately cover installation and keyboard workflows. Narrator audio and exhaustive screen-reader coverage of advanced editing controls remain unverified.

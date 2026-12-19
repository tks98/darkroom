# Beta 1 macOS interface review

December 2026 · Builds 17–23

**Recommendation.** Stay in Beta 1. A beginner should be able to open the folder they have, understand the current step, recover a session and export a photograph. The next release decision needs observations of first-time users.

The [illustrated walkthrough](../macos/README.md#from-exposures-to-a-photograph) follows a two-night M42 sample. See the [Build 22 pipeline checks](#build-22-release-checks) and [Build 23 zoom and export checks](#build-23-zoom-and-export).

## What changed in build 18

| Observed friction | Change | Regression check |
|---|---|---|
| The first screen offered a folder picker for optional StarNet alongside required downloads. | Keep the picker in Setup via the gear. Hide unavailable star separation during import. | Check first launch with no models, then reopen Setup. |
| Open Folder depended on which view was visible. The File menu only offered Import. | Put both commands in the native File menu. Open Folder accepts a parent folder, a target or finished projects. | Try the parent of an exposure folder on Sonoma and check that review opens. |
| A second drop could replace a reviewed selection. | Keep review active until the user cancels or processes it. Escape also cancels raw review. | Drop a project during review and verify exclusions survive. |
| The compact Versions control requested 54 points and occupied 63 on the test Mac. | Reserve 66 points. Keep the zoom menu for narrow canvases. | Measure the actual editor at three widths and a custom zoom. |
| The completion panel put export and continued editing below five looks. | Pin these actions below the scrollable cards. | At minimum height, check that the buttons are visible with the first look in view. |
| 31 exposures of 30 seconds displayed as 16 minutes. Short captures could show no duration. | Report integration to the nearest second and guard invalid durations. | Check 15m 30s for M42. |

## Coverage

- **Sonoma 14.6.1 guest.** Verified the build 17 disk image and signature, reopened M31, switched looks, zoomed, undid an edit and exported a separate JPEG. In build 18, opened the parent folder from the File menu and processed M31 with the live preview visible. The stack used 50 of 60 frames (25 minutes). Both export buttons and Continue Editing were visible without scrolling. Exported a new JPEG and verified it opened in Finder Quick Look.
- **Native host.** Inspected rendered SwiftUI screens at short and wide sizes with a real M42 project, exposure groups, a simulated first launch and an interrupted library entry. Checked frame review, the sidebar, Looks, crop, guided finishing, selective edits, curves, sky labels and night comparison. The comparison used two M42 projects to exercise the layout. The previous build 17 processing run also checked the output TIFF against build 16.
- **Automated.** The existing macOS CI step runs `bash macos/test.sh`. It now mounts the editor offscreen with synthetic pixels. It checks the canvas, Versions and zoom geometry at 980, 1100 and 1360 points, including the sidebar and the extra custom zoom segment. Replaying the layout check against build 16 failed on the Versions and zoom collision. The same check passed on build 18. State tests cover import routing, selection protection, preview cancellation, undo, history recovery, snapshots, sharing and export safeguards.

## Build 19 recovery and layout checks

- **Keyboard navigation on Sonoma 14.6.1.** The guest froze when Control-F7 turned off keyboard navigation with Versions or compact Zoom focused. A process sample showed repeated key-view traversal. The window now clears popup focus for that shortcut on Sonoma. Retested both controls with the packaged build. Tab and Shift-Tab moved focus, Space opened Versions and Escape dismissed it. After each toggle the File menu still responded. Exported the existing M31 project and opened the new JPEG in Quick Look. The automated test checks shortcut recognition. Keep the focus sequence as a VM test.
- **Full disk.** A 32 MiB write to a disposable 20 MiB HFS+ volume left a zero-byte photo with the old export code. The new writer left the filename free, successfully retried with a small payload and refused to replace that file. JPEG, TIFF and annotated JPEG use this writer. Automated tests also simulate a competing save between the write and final rename.
- **Missing files.** Resume checks the source, project, parent revision and selected calibration location off the main thread. The library retains the interrupted job if a path is missing. Tests simulate a missing directory, restore it and repeat the check.
- **Model installation.** An offline test sends an incomplete stream through the installer, forces an installation conflict, then retries with complete bytes. It checks cleanup and the installed content.
- **Compact layouts.** Checked a 980 × 520 library and an 880 × 450 comparison sheet with five long names pointing at the same M42 project. Recovery puts the interruption status first. The comparison picker keeps the folder suffix visible. These are layout fixtures, not five independent stacks.

## Build 20 beginner workflow on Sonoma 14.6.1

A reviewer with no project context described actions from screenshots. A separate operator drove the VM. These results establish that the controls work. They cannot measure unassisted human success. The guest used an existing test account and installed models. Its first run opened the first folder by launch argument. The repeat used the Import panel.

| Task | What happened | Change or check |
|---|---|---|
| Process a night | Recommended stacking used 9 of 11 M42 lights for 4m 30s. The reviewer read the selected exposure total as a possible wait estimate. | Label the exposure time and distinguish importing from reopening projects. |
| Change and restore a look | VoiceOver activated Natural and then Balanced. The canvas returned from Edited to Processed. The reviewer was unsure how Nebula related to Balanced. | Call Nebula a processing preset. Explain how to undo a finishing look. |
| Include a second night | The reviewer wanted to export the first image for safekeeping. Add Night produced revision 2 with 18 of 22 lights for 9m. Both revisions opened side by side again after relaunch. The first TIFF retained its checksum. | Explain preservation before adding a night and show the revision number for added nights in the library and sidebar. |
| Share the preferred result | Exported the wider second revision to an empty folder and opened the 1,155 × 827 JPEG in Finder Quick Look. | Checked its dimensions and framing against the chosen revision. |
| Recover a project | Stopped during denoise, detached the disposable source volume, tried Resume, then remounted it. Darkroom kept the job. The reviewer could follow the alert but found the project code ambiguous. | Identify the drive, folder and selected exposure count on the card and in the Resume button’s accessibility label. |

**Test data.** Two sets of eleven 30-second lights from different nights, cropped to 768 × 896 at even Bayer offsets to keep virtual CPU inference practical. No matching dark was selected. No StarNet processing. These fixtures test interaction and recovery, not full-field quality or speed.

**VoiceOver.** Used the guest’s actual VoiceOver Item Chooser, activation commands and caption panel. Before the fix an active step exposed only its title, and the cursor could fall back to Close after processing. Confirmed the updated exposure total, Complete, In progress, Waiting, the descriptive Resume button and focus on the result heading. This was a targeted screen-reader test without an audio assessment.

**Volume recovery.** Used an HFS+ disk image mounted as a separate volume in the guest. Verified all 22 light checksums and the saved stack’s checksum, inode, modification time and size. Both recovered TIFFs matched the uninterrupted first-night TIFF byte for byte, including after quitting and reopening the final build before resuming. The source must return to the same path. Rebinding a moved source requires separate validation of its identity.

## Build 21 local checks

On 19 December 2026, the Apple silicon build passed the automated Mac suite on macOS 27.0.1. Checks covered first launch, editor layouts, Metal previews, recovery, version history and exports. The 128 standard Rust tests passed, including S50 header selection and mosaic cropping. The separate CPU deconvolution parity test also passed.

The [Build 21 installer](releases/macos-0.1.0-beta.1-build.21.md) passed its checksum and ad hoc signature checks. From the read-only disk image, the processing helper found its runtime with both an empty and a populated cache. The empty cache needed background correction, noise reduction and colour profiles. All three were ready in the populated cache. No model transfer or interactive Sonoma session was part of this run.

## Sonoma 14.6.1, Builds 21 and 22

On 19 December 2026, a keyboard-driven walkthrough used the packaged apps in a Parallels guest at 1,020 × 640 points. Build 21 started with fresh preferences, an empty library and an empty model cache in the existing test account. The test used mounted, checksum-verified local disk images. It did not exercise Gatekeeper on an internet download. The two nights used the real M42 cutouts described above. These timings and image dimensions apply only to the test fixtures.

| Task | Observation |
|---|---|
| First launch | Downloaded both GraXpert models and the Siril profiles. Terminated the downloader during noise reduction. Retry kept the completed background model and finished setup. StarNet was absent. |
| Process and export | The recommended Nebula preset registered 11 of 11 exposures and kept 9, giving 4m 30s. Gaia calibration used 64 stars. Opened the 587 × 717 JPEG in Finder Quick Look. |
| Try an edit | Saved a named version, applied a different look, compared before and after and restored the saved version. Checked the crop boundary, guided finishing, curves, selective editing and a downloaded sky catalogue. |
| Add a night | Adding the same exposures was refused. Adding the second folder showed 11 previous and 11 new exposures. After recovery, revision 2 used 18 frames for 9m, calibrated on 117 stars and opened beside revision 1. |
| Interrupt and recover | Stopped during noise reduction, quit and detached the sample volume. Used VoiceOver’s Item Chooser to find Resume by source and frame count. The missing-drive alert retained the job. After remounting, the stack and calibrated FITS retained their hashes, inodes, timestamps and lengths. All 22 source hashes and the first revision’s stack, TIFF and JPEG were unchanged. |
| Export the revision | The second JPEG received a distinct name. Neither JPEG contained EXIF, XMP or ICC data. The exported 1,089 × 701 TIFF was 16-bit and byte-identical to the project’s finished TIFF. |

### Defects and repeat checks

- Build 21 left a 359,490,387-byte temporary model after the helper stopped. Build 22 removed the new partial when the same test interrupted a transfer at 65,166,002 bytes. Retry completed. Tests protect existing files, concurrent transfers, directories and symlinks. Cleanup applies when the app observes a failed setup helper. A power failure or termination of the whole app can still leave a partial file.
- Setup suggested **Later** while the button was unavailable. Build 22 hides the hint during downloads. The duplicate-night alert now explains what to choose next without Rust debug formatting.
- Denoising showed 0% until a whole batch completed. Build 22 showed an animated indicator and a first-batch message, then 8 of 16 tiles.
- The early previews flipped vertically when colour calibration began. Unlabelled rows were displayed bottom-up before calibration set their orientation to top-down. The preview helper now anticipates that choice only for jobs that run colour calibration. Tests cover explicit row orders and uncalibrated imports.

The packaged Build 22 reopened the two-night project. Its frame-review sheet showed all 11 first-night exposures selected for a fresh import. Reprocessing that night produced byte-identical stack, background-corrected, calibrated and denoised FITS files, finished TIFF and exported JPEG relative to Build 21. The stack and background previews now agreed with the orientation of the calibrated preview. No original or earlier export changed.

The Mac suite also checked compact, transition and wide layouts, interrupted jobs, disk-full cleanup, conflicting exports, damaged edit history and stale edits. VoiceOver checks used the guest’s captions and activation commands. The walkthrough was automated and did not measure independent beginner comprehension or spoken audio.

## Build 22 release checks

On 19 December 2026, the checksum-verified local DMG passed ad hoc signature verification. On an M1 Max, the packaged helper found the runtime with an isolated home and reported three missing downloads. With the existing cache it found all three ready. The locked Rust tests passed (128 standard tests), as did the release build and Mac integration suite.

**Full-resolution imports.** The packaged Mac helper processed two sets of [Markus Pössel’s Seestar observations](https://zenodo.org/records/17843622) with the recommended Nebula preset, no dark and no star separation. Both sets used ten-second LP exposures. These checks exercised the app’s import, processing and JPEG helpers directly. The [earlier M42 walkthrough](#sonoma-1461-builds-21-and-22) covered the interface.

| Field | Accepted exposures | Calibration stars | Export |
|---|---:|---:|---:|
| Eagle Nebula, S50 | 86 of 100 | 730 | 929 × 1,806 |
| Heart Nebula mosaic, S30 | 165 of 200 | 1,252 | 2,607 × 1,866 |

The Eagle import selected the S50 sensor and LP curve. Repeating colour calibration with a copy of the older configuration retained its IMX585 and UV/IR Block settings. The configuration checksum stayed unchanged.

Heart kept the 4,126 × 3,408 canvas in `stack_full.fit`. Automatic framing kept 71% of the rotated rectangle with at least nine samples per colour before rejection. At full resolution, the corners still showed more colour noise than the centre. The median corner variation was 0.06383, matching the [earlier measurement](history.md#s50-colour-and-shallow-mosaic-edges). All 300 input checksums matched after processing. Neither JPEG contained EXIF, XMP or ICC data.

**Network loss on Sonoma 14.6.1.** In a fresh cache, the installed Build 22 setup helper reached 10% of the denoiser download before the guest’s Ethernet service was disabled. The transfer timed out after 56 seconds. There was no partial or installed model. After reconnecting, retry downloaded and verified 477,703,971 bytes, reported Ready and left no temporary files. This was a separate test from terminating the helper in the UI.

## Remaining release checks

1. Run the first-time user session below and record observed problems.
2. Repeat recovery with a physical external drive. The guest used a disk image.
3. Check the full keyboard path, VoiceOver, increased contrast and scaled displays on real hardware.

Keep screenshot review for visual changes. Add a focused automated assertion when a workflow breaks. Avoid pixel-perfect golden images across macOS releases.

## First-time user session

Use a separate test account, two compatible nights of sample exposures and an empty export folder. Keep personal projects and observing locations out of the session. Give the participant one task at a time. Let them choose the controls. If they ask for help, record where they got stuck before giving a hint.

1. “You took these photos last night. Make a finished image you would share with a friend.” Observe the folder they select, how they interpret setup and quality warnings, and when they think processing is complete.
2. “Try a different look, then get your original result back.” Check whether they expect hovering, clicking or saving to affect their photo.
3. “You captured another night. Include it, compare both results and keep the earlier one.” Check that they can identify each revision after reopening Darkroom.
4. “Save the version you prefer and show me the file you would send.” Open the exported file and check it against their choice.
5. In a separate interrupted test project, disconnect only the disposable sample volume. “Please finish this project.” Observe whether they can recover after reconnection without starting over.

Record each task as independent, prompted or blocked. Note the first wrong turn and the participant’s own words. Treat any lost work, wrong revision or unintentionally shared private file as a release blocker. Rerun the affected task after a fix.

## Build 22 documentation check

With Looks open at a content size of 1,120 × 712 points, zooming the Orion Nebula to 103% added a fifth segment to the zoom control. The target name shortened and the Processed badge wrapped onto two lines. This was visible in the native SwiftUI view during screenshot capture. **Fit** removed the extra segment.

## Build 23 zoom and export

The [new header](images/mac/custom_zoom_b23_2026-12-19.png) keeps the status on one line. At 1,120 × 712 points on the test Mac, the 103% menu left room for Orion Nebula and Processed. Sonoma could fit all five zoom segments at the same width. Both layouts retain the selected percentage.

- **Regression test.** Six window configurations from 980 to 1,360 points cover three fixtures, including a long name and a native Orion project with the Nights control. The test sets 103%, checks header space and control bounds, then resets to Fit. With the Build 22 header, the long-name case at 1,085 points left only 296 points before Versions and failed the 340-point check. All 18 combinations passed with the fix.
- **Packaging.** The locked Rust suite passed 128 tests. The separate deconvolution model parity test, release build, Mac tests and packaging checks passed locally. The disk image and ad hoc signatures verified on the host and the Sonoma 14.6.1 VM. An empty cache reported the three expected downloads.
- **Sonoma.** The layout test also passed in the guest. The two-night project's original TIFF checksum stayed unchanged during the test. In the installed app, the 18-frame M42 project reopened, the look changed and Compare showed both versions at 115%. Fit restored the full view. Finder showed the newly exported JPEG.

This pass covered the editor and packaging. Full import, image comparisons and interrupted downloads were last checked on [Build 22](#build-22-release-checks). The [remaining release checks](#remaining-release-checks) still need a first-time user and physical hardware.

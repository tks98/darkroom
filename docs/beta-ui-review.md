# Beta 1 macOS interface review

December 2026 · Builds 17–19

**Recommendation.** Stay in Beta 1. A beginner should be able to open the folder they have, understand the current step, recover a session and export a photograph. The next release decision needs observations of first-time users.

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

## Remaining release checks

1. Run the first-time user session below and record observed problems.
2. Physically reconnect an external drive during recovery and interrupt a real model transfer. The offline tests cover the failure states separately.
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

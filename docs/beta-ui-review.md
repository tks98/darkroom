# Beta 1 macOS interface review

December 2026 · Builds 17 and 18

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

## Remaining release checks

1. Watch a first-time user complete a fresh installation through export without prompting. Check whether they understand Later, the group picker, quality warnings and what the preview represents.
2. Repeat with a disconnected source drive, an interrupted download and insufficient destination space. Verify recovery messaging and that no original is overwritten.
3. Check keyboard-only navigation, VoiceOver, increased contrast and scaled displays on real hardware. A layout pass cannot establish accessibility.
4. Check a long project name and several nights at minimum height. Confirm a user can find the remaining targets by scrolling, identify the previous revision and export their intended version.

Keep screenshot review for visual changes. Add a focused automated assertion when a workflow breaks. Avoid pixel-perfect golden images across macOS releases.

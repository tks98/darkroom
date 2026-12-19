# Darkroom for Mac · Beta 1 (Build 23)

**Local test build for Apple silicon, macOS Sonoma 14 or later.** This installer is ad hoc signed and has no Apple notarization. Keep macOS security protections enabled. See [installation options](../install.md#darkroom-for-mac).

[Illustrated first photograph](../../macos/README.md#from-exposures-to-a-photograph) · [Installation and setup](#test-the-installer) · [Troubleshooting](../troubleshooting.md#darkroom-for-mac)

![Orion Nebula with the Processed badge, Nights and Versions menus and a compact 103% zoom control](../images/mac/custom_zoom_b23_2026-12-19.png)

## Changes since Build 22

Custom zoom now switches to a percentage menu when the shortcuts would squeeze the project name or wrap the status badge. Resize the window while comparing two versions. The selected zoom stays the same. Press **⌘0** for Fit.

This build includes the [preview and setup fixes](macos-0.1.0-beta.1-build.22.md#changes-since-build-21) and [S50 and mosaic changes](macos-0.1.0-beta.1-build.21.md#what-changed). See the [Build 23 test record](../beta-ui-review.md#build-23-zoom-and-export) and [release checklist](README.md).

## What to watch for

- On mosaics, check the corners at 100% before exporting. Shallow borders can still show colour noise after automatic framing. You can crop further in the editor. Darkroom retains the full canvas in `stack_full.fit` when it crops a mosaic.
- If a download stalls, wait for Setup to report the failure. Reconnect and choose **Retry download**. An interrupted file starts again from the beginning.

## Test the installer

Close other copies of Darkroom. Back up your originals and projects. Older builds may be unable to open updated edit histories. Use the disk image and checksum from the same trusted source. In the folder containing both files, run

```sh
shasum -a 256 -c Darkroom-0.1.0-beta.1-build.23-macOS-arm64-adhoc.dmg.sha256
```

Stop if the checksum fails. Copy **Darkroom Beta** to Applications. Follow the [first-launch guide](../../macos/README.md#first-launch) and allow about 700 MB for a fresh setup. Internet access is also needed for Gaia data when calibrating new fields. Processing uses GraXpert locally. StarNet is optional.

1. [Import a folder](../../macos/README.md#choose-what-to-open) with **⌘I**. Review the selected frames and choose **Process**.
2. During [noise reduction](../../macos/README.md#process-the-exposures), check that the preview holds its orientation. Choose **Stop and save progress** and [resume from Library](../../macos/README.md#recover-an-interrupted-import).
3. Save a version with **⌘S**. Try a different look, compare with **B** and [export a JPEG](../../macos/README.md#export-a-photograph) with **⌘E**. Reopen the project and restore the saved version.
4. Try **File → Add Observations** with [a different night](../../macos/README.md#living-projects) and compare revisions with **⌘Y**.

When reporting a problem, include your Mac model, macOS version, build, steps and redacted message. Keep project files, logs and original images private. Check screenshots for site details and paths.

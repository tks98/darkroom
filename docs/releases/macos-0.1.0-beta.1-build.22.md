# Darkroom for Mac · Beta 1 (Build 22)

**Local test build for Apple silicon, macOS Sonoma 14 or later.** This installer is ad hoc signed and has no Apple notarization. Keep macOS security protections enabled. See [installation options](../install.md#darkroom-for-mac).

## Changes since Build 21

- If a processing helper stops in the middle of a model download, Setup removes that helper’s new partial model file. Choose **Retry download** to fetch the missing file again. Files that passed their checks stay in place.
- On Seestar images without a row-order tag, the early previews now match the orientation used by colour calibration. This change affects previews only.
- During the first noise-reduction pass, an animated bar shows that work is underway. Tile counts appear after the first batch completes.
- Adding a night that contains only earlier exposures explains how to choose another folder.

The [Build 21 camera and mosaic changes](macos-0.1.0-beta.1-build.21.md#what-changed) are included. Older S50 projects keep their previous settings.

## What to watch for

- On mosaics, check the corners at 100% before exporting. Shallow borders can still show colour noise after automatic framing. You can crop further in the editor. Darkroom retains the full canvas in `stack_full.fit` when it crops a mosaic.
- If a download stalls, wait for Setup to report the failure. Reconnect and choose **Retry download**. An interrupted file starts again from the beginning.

See the [Build 22 checks](../beta-ui-review.md#build-22-release-checks) for the tested cameras, output sizes and network recovery results.

## Test the installer

Close other copies of Darkroom. Back up your originals and projects. Older builds may be unable to open updated edit histories. Use the disk image and checksum from the same trusted source. In the folder containing both files, run

```sh
shasum -a 256 -c Darkroom-0.1.0-beta.1-build.22-macOS-arm64-adhoc.dmg.sha256
```

Stop if the checksum fails. Copy **Darkroom Beta** to Applications. Follow the [first-launch guide](../../macos/README.md#first-launch) and allow about 700 MB for a fresh setup. Internet access is also needed for Gaia data when calibrating new fields. Processing uses GraXpert locally. StarNet is optional.

Import an exposure folder with **⌘I**, review the selected frames and choose **Process**. Save a version with **⌘S** and export a JPEG with **⌘E**. Try **File → Add Observations** with a different night and compare the revisions with **⌘Y**.

When reporting a problem, include your Mac model, macOS version, build, steps and redacted message. Keep project files, logs and original images private. Check screenshots for site details and paths.

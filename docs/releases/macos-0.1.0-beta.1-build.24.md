# Darkroom for Mac · Beta 1 (Build 24)

**[Public beta for Apple silicon, macOS Sonoma 14 or later](https://github.com/tks98/darkroom/releases/tag/macos-0.1.0-beta.1-build.24).** This installer is ad hoc signed and has no Apple notarization. Keep macOS security protections enabled. See [installation options](../install.md#darkroom-for-mac).

[Illustrated first photograph](../../macos/README.md#from-exposures-to-a-photograph) · [Installation and setup](#test-the-installer) · [Troubleshooting](../troubleshooting.md#darkroom-for-mac)

## Changes since Build 23

This build updates the installer. The [editor and zoom controls](macos-0.1.0-beta.1-build.23.md#changes-since-build-22), processing engine and GraXpert settings are unchanged.

To see the source reference and licences, Control-click **Darkroom Beta** in Finder, choose **Show Package Contents** and open **Contents → Resources**. Open `Source.txt` for the source link. The same folder contains Darkroom’s `LICENSE.txt`, `Third-Party Notices.txt` and `Rust Library Notices.html`.

The packager checks the notices before signing and on the mounted image. The local signature verifies the bundle’s integrity. Apple has not verified the publisher. See the [release checklist](README.md#build-24-release-review).

## What to watch for

- On mosaics, check the corners at 100% before exporting. Shallow borders can still show colour noise after automatic framing. You can crop further in the editor. Darkroom retains the full canvas in `stack_full.fit` when it crops a mosaic.
- If a download stalls, wait for Setup to report the failure. Reconnect and choose **Retry download**. An interrupted file starts again from the beginning.

## Test the installer

Close other copies of Darkroom. Back up your originals and projects. Older builds may be unable to open updated edit histories. Use the disk image and checksum from the same trusted source. In the folder containing both files, run

```sh
shasum -a 256 -c Darkroom-0.1.0-beta.1-build.24-macOS-arm64-adhoc.dmg.sha256
```

Stop if the checksum fails. Copy **Darkroom Beta** to Applications. Follow the [first-launch guide](../../macos/README.md#first-launch) and allow about 700 MB for a fresh setup. Internet access is also needed for Gaia data when calibrating new fields. Processing uses GraXpert locally. StarNet is optional.

1. [Import a folder](../../macos/README.md#choose-what-to-open) with **⌘I**. Review the selected frames and choose **Process**.
2. During [noise reduction](../../macos/README.md#process-the-exposures), check that the preview holds its orientation. Choose **Stop and save progress** and [resume from Library](../../macos/README.md#recover-an-interrupted-import).
3. Save a version with **⌘S**. Try a different look, compare with **B** and [export a JPEG](../../macos/README.md#export-a-photograph) with **⌘E**. Reopen the project and restore the saved version.
4. Try **File → Add Observations** with [a different night](../../macos/README.md#living-projects) and compare revisions with **⌘Y**.

When reporting a problem, include your Mac model, macOS version, build, steps and redacted message. Keep project files, logs and original images private. Check screenshots for site details and paths.

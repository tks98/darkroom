# Darkroom for Mac · Beta 1 (Build 21)

**Local test build for Apple silicon running macOS Sonoma 14 or later.** The disk image is ad hoc signed. Apple has not notarized it. Keep normal security protections enabled. See [installation options](../install.md#darkroom-for-mac) and [building from source](../../macos/README.md#build-from-source).

## What changed

- New Seestar S50 imports use the S50 camera profile when the headers identify the telescope. Earlier projects keep their settings. Check the [camera and filter](../tuning.md#cameras) or import the original lights into a new project.
- Automatic [mosaic framing](../usage.md#mosaics) trims noisy edges where very few exposures overlap. If Darkroom crops the canvas, it keeps the wider stack in `stack_full.fit`.
- Setup explains which files Darkroom checks and when it needs internet access. Noise reduction uses GraXpert 3.0.2 locally. You can adjust the strength without installing another app or choosing a model.

## Test the installer

Back up your projects and original exposures. Older builds may be unable to open updated edit histories. Close other copies of Darkroom and use a fresh project.

With the disk image and checksum in the same directory, run

```sh
shasum -a 256 -c Darkroom-0.1.0-beta.1-build.21-macOS-arm64-adhoc.dmg.sha256
```

Stop if the check fails. A matching checksum confirms that the file matches the supplied digest. Obtain both from a trusted source.

1. Copy **Darkroom Beta** to Applications. At [first launch](../../macos/README.md#first-launch), choose **Download files** if prompted. Allow about 700 MB for the GraXpert models and Siril colour profiles. Colour calibration also downloads Gaia data for new fields. StarNet is optional.
2. Drop in a Seestar S30, S30 Pro or S50 exposure folder. Review the selected frames and choose **Process**. Keep the source drive connected. To start with an existing picture, use **File → Import**.
3. Click a look, compare with **B** and save a version with **⌘S**. Export a JPEG or TIFF with **⌘E**. Reopen the project and check that your saved version is still there.

When reporting a problem, include the build, Mac model, macOS version, steps and redacted error message. Keep original images, logs and project files private. Check screenshots for paths and observing details.

# Darkroom for Mac · Beta 1 (Build 20)

Turn a Seestar folder into a finished photograph, refine a stack you already have, or add another night without losing your favourite edit.

**Apple silicon · macOS Sonoma 14 or later.** This test build is ad hoc signed and has no Apple notarization. macOS may block a downloaded copy. Leave security protections enabled. You can [build locally from source](https://github.com/tks98/darkroom/tree/macos-0.1.0-beta.1-build.20/macos#build-from-source). The stable command-line downloads are [separate](https://github.com/tks98/darkroom/releases/tag/v2.0.0).

For an unidentified developer warning, macOS may offer **Open Anyway** in **System Settings → Privacy & Security**. This is a per-app trust decision. Read [Apple’s guidance](https://support.apple.com/en-us/102445) first. If you cannot verify the source, or macOS reports malware or damage, stop. Keep Gatekeeper enabled.

## Before opening a project

Back up projects and originals. Older builds may be unable to open updated edit histories. Close other versions of Darkroom and start with a fresh project. Keep drives with source exposures connected.

For a local test, keep the DMG and its checksum together. In their folder run

```sh
shasum -a 256 -c Darkroom-0.1.0-beta.1-build.20-macOS-arm64-adhoc.dmg.sha256
```

Stop if verification fails. A checksum verifies the file against the supplied digest. It cannot establish the developer’s identity.

## Try your first image

1. Copy **Darkroom Beta** to Applications. Choose **Download files** for missing models and camera profiles (about 700 MB). The first colour calibration for a field also needs internet access. StarNet is optional and distributed separately.
2. Drop in a Seestar S30 or S30 Pro folder, review frames, choose a processing preset and click **Process**. Or use **File → Import** for an RGB FITS, TIFF, JPEG or PNG.
3. Click a look, compare with **B**, then save a version with **⌘S**. Try guided adjustments, masks or curves. Export a JPEG or TIFF with **⌘E**.
4. For another night of compatible exposures, choose **File → Add Observations**. Compare the new revision with the earlier one using **⌘Y**.

Build 20 distinguishes exposure from processing time, clarifies presets and looks, and announces processing stages to VoiceOver. The beta also supports edit recovery, sky labels on solved images and opt-in agent access. An agent may receive image previews when you enable sharing.

[Report a problem](https://github.com/tks98/darkroom/issues) with the build number, Mac model, macOS version, steps and redacted message. Keep raw images, TIFFs, logs and project files private. Check screenshots for paths and site details.

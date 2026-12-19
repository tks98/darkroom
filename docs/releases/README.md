# Mac release checklist

[Beta 1, Build 23](macos-0.1.0-beta.1-build.23.md) is the local test candidate. Keep the ad hoc DMG private.

## Build 23 release review

**Source merge.** The [custom zoom regression](../beta-ui-review.md#build-23-zoom-and-export) is fixed. Check that the reviewed commit passes the [test workflow](../../.github/workflows/tests.yml) on macOS, Linux and Windows. Confirm the diff has no project data, private paths, model weights or installer binaries. Merging to main leaves the CLI release and the Mac draft separate.

**Public installer.** Hold the release. The test app includes Darkroom’s GPL licence and statically links ONNX Runtime 1.22.0. The mounted disk image lacks a third-party notices file. Review the shipped Rust and native dependencies, include the applicable notices with the app and check them on the mounted image. Start with the [ONNX Runtime licence](https://github.com/microsoft/onnxruntime/blob/v1.22.0/LICENSE) and [upstream notices](https://github.com/microsoft/onnxruntime/blob/v1.22.0/ThirdPartyNotices.txt). Provide the corresponding source for the exact build.

The test Mac had no valid signing identity. Complete the user and hardware checks below, then verify the signed, notarized installer from the reviewed main commit. Keep older private test assets out of the public draft.

## Candidate checks

The [Build 22 checks](../beta-ui-review.md#build-22-release-checks) cover empty and populated caches, recovery after network loss, S50 profile selection, legacy settings, shallow mosaic edges and full-resolution JPEG export. The [Sonoma walkthrough](../beta-ui-review.md#sonoma-1461-builds-21-and-22) covers two nights of M42, interrupted processing and VoiceOver navigation.

- Check the [illustrated guide](../../macos/README.md) and [README](../../README.md#darkroom-for-mac) against the candidate. For changed screens, capture the native views with a project that keeps stars. Inspect every image for paths, identifiers and location details. Rebuild PNGs from pixels, verify that metadata is absent and use new filenames. Update links in the docs and draft release.
- Ask a first-time user to complete the [five tasks](../beta-ui-review.md#first-time-user-session) in a fresh account. Record which steps needed help.
- Check recovery on a physical external drive, keyboard navigation, spoken VoiceOver feedback, increased contrast and scaled displays on real hardware. Record the OS and build.

## Distribution

1. Check the build number, About panel, tester guide and [Mac build instructions](../../macos/README.md#build-from-source). Run the locked Rust tests and release build, then the Mac tests and packaging checks. Review the [UI test record](../beta-ui-review.md).
2. Use a separate Mac tag such as `macos-0.1.0-beta.1-build.23`. The [CLI workflow](../../.github/workflows/release.yml) owns `v*` tags. Keep the Mac draft marked as a prerelease and leave Latest on the stable CLI.
3. Before public distribution, replace ad hoc signing in the packaging process. Sign the nested executables, app and DMG with Developer ID Application, using hardened runtime for the code and secure timestamps. Submit the DMG to [Apple for notarization](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution), staple the accepted ticket and validate it. Keep credentials out of Git.
4. Regenerate the checksum after stapling. Update the filename, signing status and instructions throughout the bundle, docs and release. Replace draft assets, verify the downloaded checksum and test Gatekeeper, setup, import, resume and export on a separate Mac with normal security settings.
5. Confirm the release points to the reviewed main commit and the corresponding source builds the shipped code. Rebuild and repeat validation if the shipped contents change. Check source links, privacy and the release preview before publishing.

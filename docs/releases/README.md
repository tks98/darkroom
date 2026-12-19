# Mac release checklist

[Beta 1, Build 22](macos-0.1.0-beta.1-build.22.md) is the local test candidate. Keep the ad hoc DMG private. See the [Sonoma test record](../beta-ui-review.md#sonoma-1461-builds-21-and-22) for the issues reproduced on Build 21 and the repeat checks.

## Candidate checks

- Use the Build 22 source and confirm that the S50 camera preset and mosaic crop tests pass. Check the installed helper with an empty cache and a populated cache. The required setup files are background correction, noise reduction and camera colour profiles. No separate GraXpert app or StarNet installation is required.
- In a fresh account, finish an exposure folder, reopen the project and export a version. Exercise a separate S50 import and a mosaic with sparse edges. Confirm that existing S50 projects retain their settings and that a cropped mosaic keeps the full stack.
- Recheck first launch, interrupted downloads, VoiceOver and external-drive recovery using the [remaining UI checks](../beta-ui-review.md#remaining-release-checks). Record the OS and build tested.

## Distribution

1. Check the build number, About panel, tester guide and [Mac build instructions](../../macos/README.md#build-from-source). Run the locked Rust tests and release build, then the Mac tests and packaging checks. Review the [UI test record](../beta-ui-review.md).
2. Use a separate Mac tag such as `macos-0.1.0-beta.1-build.22`. The [CLI workflow](../../.github/workflows/release.yml) owns `v*` tags. Keep the Mac draft marked as a prerelease and leave Latest on the stable CLI.
3. Before public distribution, replace ad hoc signing in the packaging process. Sign the nested executables, app and DMG with Developer ID Application, using hardened runtime for the code and secure timestamps. Submit the DMG to [Apple for notarization](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution), staple the accepted ticket and validate it. Keep credentials out of Git.
4. Regenerate the checksum after stapling. Update the filename, signing status and instructions throughout the bundle, docs and release. Replace draft assets, verify the downloaded checksum and test Gatekeeper, setup, import, resume and export on a separate Mac with normal security settings.
5. Confirm the release points to the reviewed main commit and the corresponding source builds the shipped code. Rebuild and repeat validation if the shipped contents change. Check source links, privacy and the release preview before publishing.

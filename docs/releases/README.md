# Mac release checklist

[Beta 1, Build 24](macos-0.1.0-beta.1-build.24.md) is the local test candidate. Keep the ad hoc DMG private.

## Build 24 release review

**Source.** [PR #58](https://github.com/tks98/darkroom/pull/58) merged Build 23 into main. Its [zoom and export tests](../beta-ui-review.md#build-23-zoom-and-export) cover the editor. Build 24 makes packaging and documentation changes only. The stable CLI and Mac prerelease are separate.

**Public installer.** Hold the release. The test Mac has no Developer ID signing identity. Complete the user and physical hardware checks below. Review the included notices and corresponding source against the final build, then verify the signed, notarized download on another Mac. Keep previous ad hoc assets private.

## Checking licences and source

- The [packaging script](../../macos/package-alpha.sh) packages the GPL licence, Rust standard library notices, and source reference. The [notice generator](../../macos/release/notices.py) reads Cargo’s actual build messages, including cached artifacts, macros and build tools. Build 24 covers 227 external package versions. Some of these are only used during compilation.
- The generator checks the linked ONNX Runtime archive against the reviewed Apple silicon build. It includes the [1.22.0 licence](https://github.com/microsoft/onnxruntime/blob/v1.22.0/LICENSE) and [upstream notices](https://github.com/microsoft/onnxruntime/blob/v1.22.0/ThirdPartyNotices.txt). For eight crates that omit standalone licence files it uses [pinned supplemental texts](../../macos/release/notice-sources.txt). The MIT text for `block` identifies the package author from Cargo. The `malloc_buf` text comes from the upstream licence added after 0.0.6. The CC0 text for `hexf-parse` comes from Creative Commons.
- On a dependency or toolchain update, inspect the added and removed packages and check for embedded third-party code and notices. Reconcile the actual runtime archive, version and supplemental sources. Run the commands below from the repository root to inspect the two generated files. Update [the two digests](../../macos/release/notices.sha256) only after reviewing the changes. A passing checksum only confirms a match with the reviewed files.
- Check `Source.txt` inside the mounted app. For distribution, require a link to the reviewed main commit and make the corresponding source available alongside the binary. An uncommitted local build can have a generic repository link.

```sh
mkdir -p target/notice-review
cargo build --locked --release --bin darkroom --example workspace \
    --message-format=json-render-diagnostics >target/notice-review/build.jsonl
python3 macos/release/notices.py target/notice-review/build.jsonl target/notice-review
(cd target/notice-review && shasum -a 256 'Third-Party Notices.txt' 'Rust Library Notices.html')
```

## Candidate checks

The [Build 22 checks](../beta-ui-review.md#build-22-release-checks) cover empty and populated caches, recovery after network loss, S50 profile selection, legacy settings, shallow mosaic edges and full-resolution JPEG export. The [Sonoma walkthrough](../beta-ui-review.md#sonoma-1461-builds-21-and-22) covers two nights of M42, interrupted processing and VoiceOver navigation.

- Check the [illustrated guide](../../macos/README.md) and [README](../../README.md#darkroom-for-mac) against the candidate. For changed screens, capture the native views with a project that keeps stars. Inspect every image for paths, identifiers and location details. Rebuild PNGs from pixels, verify that metadata is absent and use new filenames. Update links in the docs and draft release.
- Ask a first-time user to complete the [five tasks](../beta-ui-review.md#first-time-user-session) in a fresh account. Record which steps needed help.
- Check recovery on a physical external drive, keyboard navigation, spoken VoiceOver feedback, increased contrast and scaled displays on real hardware. Record the OS and build.

## Distribution

1. Check the build number, About panel, tester guide and [Mac build instructions](../../macos/README.md#build-from-source). Run the locked Rust tests and release build, then the Mac tests and packaging checks. Review the [UI test record](../beta-ui-review.md).
2. Use a separate Mac tag such as `macos-0.1.0-beta.1-build.24`. The [CLI workflow](../../.github/workflows/release.yml) owns `v*` tags. Keep the Mac draft marked as a prerelease and leave Latest on the stable CLI.
3. Before public distribution, replace ad hoc signing in the packaging process. Sign the nested executables, app and DMG with Developer ID Application, using hardened runtime for the code and secure timestamps. Submit the DMG to [Apple for notarization](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution), staple the accepted ticket and validate it. Keep credentials out of Git.
4. Regenerate the checksum after stapling. Update the filename, signing status and instructions throughout the bundle, docs and release. Replace draft assets, verify the downloaded checksum and test Gatekeeper, setup, import, resume and export on a separate Mac with normal security settings.
5. Confirm the release points to the reviewed main commit and the corresponding source builds the shipped code. Rebuild and repeat validation if the shipped contents change. Check source links, privacy and the release preview before publishing.

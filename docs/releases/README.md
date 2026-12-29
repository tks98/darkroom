# Desktop releases

[Desktop Beta 4](desktop-beta.4.md) covers installation, upgrades and limitations. See the [installer and hardware checks](beta4-desktop-checks.md) and [previous release](desktop-beta.3.md).

## Combined release

[Desktop Beta 4](https://github.com/tks98/darkroom/releases/tag/desktop-beta.4) groups [Mac Build 28](https://github.com/tks98/darkroom/tree/macos-0.1.0-beta.4-build.28), [Windows Build 22](https://github.com/tks98/darkroom/tree/windows-0.1.0-beta.4-build.22) and [Linux Build 21](https://github.com/tks98/darkroom/tree/linux-0.1.0-beta.4-build.21). The three installers share one source archive. The combined tag includes the final documentation.

[Desktop Beta 3](https://github.com/tks98/darkroom/releases/tag/desktop-beta.3) groups [Mac Build 27](https://github.com/tks98/darkroom/releases/tag/macos-0.1.0-beta.3-build.27), [Windows Build 21](https://github.com/tks98/darkroom/releases/tag/windows-0.1.0-beta.3-build.21) and [Linux Build 20](https://github.com/tks98/darkroom/releases/tag/linux-0.1.0-beta.3-build.20). The Mac source archive includes the final export guidance. Windows and Linux share a source archive. Use the named archives listed in the release for the matching installer sources.

[Desktop Beta 2](https://github.com/tks98/darkroom/releases/tag/desktop-beta.2) groups [Mac Build 25](https://github.com/tks98/darkroom/releases/tag/macos-0.1.0-beta.2-build.25), [Windows Build 20](https://github.com/tks98/darkroom/releases/tag/windows-0.1.0-beta.2-build.20) and [Linux Build 19](https://github.com/tks98/darkroom/releases/tag/linux-0.1.0-beta.2-build.19). All three packages use the [same source revision](https://github.com/tks98/darkroom/tree/018b44fe3f96a2356aa3311e3549d251e613e41b). The combined tag also includes the final documentation. See [hardware and upgrade results](beta2-desktop-checks.md#frozen-installer-upgrades).

[Desktop Beta 1](https://github.com/tks98/darkroom/releases/tag/desktop-beta.1) groups Mac Build 24, Windows Build 9 and Linux Build 15. Each platform retains its own build tag and published checksums. The combined tag identifies the documentation at publication. Use the three named source archives to reproduce the installers.

For a combined release, verify each installer against its platform checksum, compare each source archive with the corresponding build tag and include individual SHA-256 files and a combined checksum list. Link to the tutorials, signing information, known limitations and platform test records. Download the published assets again and check all three README buttons. Keep [stable CLI downloads](https://github.com/tks98/darkroom/releases/tag/v2.0.0) linked by version because GitHub’s Latest link can point to the desktop release.

## Platform builds

[Local Beta 2 desktop checks](beta2-desktop-checks.md) cover recovery, selection, export integrity and uninstall on Windows and Ubuntu.

[Windows Beta 1, Build 9](windows-0.1.0-beta.1-build.9.md) · [Windows build and test instructions](../../windows/README.md)

## Linux candidate checklist

[Linux Beta 1, Build 15](linux-0.1.0-beta.1-build.15.md) · [Installer and engine checks](linux-engine-validation.md)

1. Follow the [Ubuntu build instructions](../../linux/README.md). The package builder matches both Cargo release logs to their lockfiles, verifies the ONNX Runtime archive and checks the generated files against `linux/notices.sha256`. Review changes to the upstream sources and licences before updating a digest.
2. Verify the SHA-256, install on Ubuntu 24.04 amd64, run `dpkg -V darkroom-preview` and check the launcher and notices. Exercise first launch, sample frames, processing, cancellation, upgrade, recovery and both exports. Confirm that removal preserves projects.
3. Record hardware results separately from CPU and WSL tests in the [Linux validation report](linux-engine-validation.md). Keep the test package off public releases until the candidate has been reviewed. Pair any public installer with its checksum, corresponding source, third-party notices and known limitations.

## Windows release checklist

1. Follow the [packaging guide](../../windows/README.md#build-the-installer). Check that the MSI version upgrades the previous per-user install, the source tag matches `SOURCE.txt` and the installed notice hashes match the reviewed inputs.
2. Test the [Windows walkthrough](../../tutorials/windows.md) from a clean x64 installation. Test the runtime prerequisite, model downloads, Gaia access, cancellation, restart, recovery, export and uninstall. Compare exported bytes with the final files and verify original hashes. Record CPU and hardware GPU tests separately in the [test plan](windows-preview-plan.md).
3. Use a separate `windows-*` tag and publish the MSI with its SHA-256 file. Document signing status and known limitations. Download the public assets again, verify the hash and check all three README buttons. Preserve the stable CLI release.

## Mac release checklist

[Beta 1, Build 24](https://github.com/tks98/darkroom/releases/tag/macos-0.1.0-beta.1-build.24) is a public prerelease for Apple silicon. See the [installer notes](macos-0.1.0-beta.1-build.24.md).

## Build 24 release review

**Source.** [PR #58](https://github.com/tks98/darkroom/pull/58) merged Build 23 into main. Its [zoom and export tests](../beta-ui-review.md#build-23-zoom-and-export) cover the editor. Build 24 makes packaging and documentation changes only. The stable CLI and Mac prerelease are separate.

**Public installer.** Build 24 is an ad hoc signed beta with no Apple notarization. [Installation instructions](../install.md#darkroom-for-mac) explain the per-app exception. The Sonoma VM check used a local copy. First-time user testing, physical drive recovery, accessibility and a browser-downloaded installation still need independent confirmation. Keep earlier private assets out of the release.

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

- Check the [illustrated guide](../../macos/README.md) and [README](../../README.md) against the candidate. For changed screens, capture the native views with a project that keeps stars. Inspect every image for paths, identifiers and location details. Rebuild PNGs from pixels, verify that metadata is absent and use new filenames. Update links in the docs and draft release.
- Ask a first-time user to complete the [five tasks](../beta-ui-review.md#first-time-user-session) in a fresh account. Record which steps needed help.
- Check recovery on a physical external drive, keyboard navigation, spoken VoiceOver feedback, increased contrast and scaled displays on real hardware. Record the OS and build.

## Distribution

1. Check the build number, About panel, tester guide and [Mac build instructions](../../macos/README.md#build-from-source). Run the locked Rust tests and release build, then the Mac tests and packaging checks. Review the [UI test record](../beta-ui-review.md).
2. Use a separate Mac tag such as `macos-0.1.0-beta.1-build.24`. The [CLI workflow](../../.github/workflows/release.yml) owns `v*` tags. Mark the standalone Mac build as a prerelease.
3. For an ad hoc prerelease, disclose the signing status and link to Apple’s guidance. Verify the published DMG, source archive, checksums and tag.
4. For a future notarized release, replace ad hoc signing in the packaging process. Sign the nested executables, app and DMG with Developer ID Application, using hardened runtime for the code and secure timestamps. Submit the DMG to [Apple for notarization](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution), staple the accepted ticket and validate it. Keep credentials out of Git.
5. Regenerate the checksum after stapling. Update the filename, signing status and instructions throughout the bundle, docs and release. Replace draft assets, verify the downloaded checksum and test Gatekeeper, setup, import, resume and export on a separate Mac with normal security settings.
6. Confirm the release points to the reviewed main commit and the corresponding source builds the shipped code. Rebuild and repeat validation if the shipped contents change. Check source links, privacy and the release preview before publishing.

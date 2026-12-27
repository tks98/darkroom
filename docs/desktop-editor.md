# Shared desktop editing in Beta 2

This describes the source branch. The Beta 1 downloads and the earlier Beta 2 installers predate this work.

## Try it on Windows or Linux

1. Open a finished project, choose a folder of original Seestar exposures or use **Open a single image**. JPEG and PNG go straight to editing after import. For a colour TIFF or three-plane RGB FITS stack, choose **Already stretched** if the photo already looks right. For linear data, choose stretch only or full processing. Full processing requires the models and at least 256 pixels on each side.
2. For an exposure folder, pick one compatible group if prompted. Review the target, suggested look and processing mode. To combine nights, open the earlier finished exposure project, select **Add another night** and select the new folder. Keep the earlier files connected. Darkroom checks compatibility and duplicates and creates a separate project. The earlier project retains its own edits.
3. On the finished photograph, choose **Edit and compare**. Open **Choose a look** for five previews generated from your photo. Click a thumbnail to apply it. **Suggest selective edits** checks the current picture for local adjustments. There may be no suggestions.
4. Adjust **Light and colour**, selective controls, levels and curves. Use the mask menu to see the subject, stars, background or curve mask. Set each crop edge as a percentage to trim. **Show original** keeps the same framing. Return to **Edited** before saving. A project with just the two finished files still supports cropping, selective edits, levels and curves.
5. Name the edit and choose **Save version**. Use the version list to recall it later. Undo and redo track up to 32 states during this editing session. Only named versions survive closing the editor. To share the edit, export JPEG or 16-bit TIFF **inside the editor**. Export from the project screen copies the original processed image.

Keep projects in place. Windows and Linux store named recipes separately from processing checkpoints, in the local application data directory under `darkroom/versions-v1`. Back up this directory with the library and projects. A different project location, a changed configuration or a changed source TIFF gives a different revision. Reopen the original at its former location to see its saved versions. The Mac retains its existing history, recovery and agent grants. Libraries are local to each platform.

## How a change reaches the apps

| Responsibility | Owner |
| --- | --- |
| Inspect inputs, list compatible groups and processing modes, validate a new night and recover the exact selection | [Rust import](../src/import/mod.rs), [single images](../src/import/single.rs) and [prior nights](../src/import/living.rs) |
| Define the five looks, control metadata, crop rounding, comparison framing and draft history | [Rust editor](../src/editor/mod.rs) |
| Render finish, automatic masks, levels, curves and elliptical masks | [Finish](../src/finish.rs), [experiments](../src/experiment.rs), [selective edits](../src/selective.rs) and [tone](../src/tone.rs) |
| Adapt requests to the private desktop process | [Workspace](../examples/workspace.rs) |
| Native presentation, file pickers, draft UI and processing library | [SwiftUI](../macos/Result.swift), [WinUI](../windows/PhotoEditor.cs) and [GTK](../linux/src/editor.rs) |

The helper reads one JSON request from standard input for `--editor`. Its result is an `@scan` JSON line. This is a private app interface. Ship the matching helper and client together.

- `open` checks both finished files and returns schema 1, a revision, controls, available looks, preview views and named versions. Windows and Linux generate their panels from these controls. Mac reads the same look values through its existing workspace request and retains its native controls and preview cache.
- `preview`, `guide`, `looks`, `save` and `export` require the revision. Submit absolute numeric settings in `edits`. The helper rejects invalid controls and empty crops. The preview response carries a bounded history. Send it back with step −1 or +1 to undo or redo. Keep the latest successful response only.
- `before` and `mask` are preview-only. The helper renders before cropping so the local mask stays anchored to the image. Preview JPEGs have a maximum edge of 1,440 pixels. The five look thumbnails are generated serially on demand. Renders still use full-resolution inputs and can be slow on large mosaics.
- Version files contain a name and a recipe. The Rust helper rechecks the revision after rendering a save or export. It publishes a new file via a temporary sibling and a hard link, so an existing file wins a name collision. Use a local filesystem with hard-link support and copy the finished export to removable media if necessary.

For a new control, implement the operation and limits in Rust first. Add its label and section to the editor and check that the default leaves older projects unchanged. Update the native Mac control and the cross-client fixture. For an incompatible protocol change, increment the schema and test the old client's error. Keep the raw inputs, full processing recipe and library out of UI fixtures.

## Release checks

- Run `cargo test --locked` and `cargo test --locked --example workspace`. The [contract tests](../src/editor/tests.rs) cover all five looks, four mask previews, undo branches, invalid inputs, old revisions, named versions and destination collisions. The workspace test compares TIFF bytes from the SwiftUI and manifest-based helper paths for the same look, masked curve, selective edit and crop.
- Run `bash macos/test.sh`, `cargo test --locked --manifest-path linux/Cargo.toml` and the [Windows build](../windows/README.md#build-the-installer). CI checks the helper paths on all three operating systems and compiles the native code. Installer tests remain separate.
- On each installed build, open a Beta 1 project offline, import a single image, process a new exposure group, cancel and resume a second night, then reopen both projects. Confirm the earlier project's inputs, exports and versions remain intact. Test two crops, invalid values, undo, redo, mask views, close confirmation, restart, both exports and an existing destination. Check that a missing drive or a new project revision cannot silently accept an old draft.

**Local checks so far.** The Mac suite and Rust tests passed. On Ubuntu 24.04 ARM64 under Xvfb the GTK app and actual Rust helper opened a synthetic 480 × 360 project. Applying Dramatic, trimming the left edge and selecting the original kept a 324 × 360 frame. A named version restored after restart and exported a 324 × 360 JPEG and 16-bit TIFF. All four project files kept their checksums. The same session covered undo, redo, a mask, discard confirmation and standalone JPEG import. Windows received a managed type check against WinUI references. Native Windows XAML compilation and installed x64 tests remain outstanding.

**Remaining differences.** The Mac has direct crop handles, a draggable comparison, interactive histogram, sky labels, extended guide, frame-by-frame review and deeper history and revision navigation. Windows and Linux use edge sliders and a comparison toggle. Their draft history and local versions do not migrate Mac history. Installed performance and accessibility need a separate pass before publishing.

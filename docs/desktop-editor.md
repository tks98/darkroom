# Shared desktop editing in Beta 3

These tools are in [Desktop Beta 3](releases/desktop-beta.3.md). For Mac, see [one editing session](../macos/README.md#one-editing-session).

## Recovery, setup and export

- Interrupted project with a saved photograph? Choose **View** on Linux or open the pending project on Windows. On Mac choose **View last photograph read-only** in the recovery menu. A verified preview can be from an earlier attempt. Resume still needs the originals. Older standalone imports can lack the finish record needed for this check.
- Full processing needs setup files. Opening a finished photo, editing an already stretched image and stretch-only import can work without those downloads. On Windows and Linux, Cancel stops the setup batch. On Mac, **Stop after this file** finishes the current file first. Retry uses files that finished verification.
- In Windows and Linux, choose the export format first. Leave off the extension or use a matching one. The app refuses conflicting extensions and existing files. Project JPEG export strips private metadata without recompressing the scans. Project TIFF preserves the original file, which can contain private information. Use the editor to export the current adjustments.

## Try it on Windows or Linux

1. Open a finished project, choose a folder of original Seestar exposures or use **Open a single image**. JPEG and PNG go straight to editing after import. For a colour TIFF or three-plane RGB FITS stack, choose **Already stretched** if the photo already looks right. For linear data, choose stretch only or full processing. Full processing requires the models and at least 256 pixels on each side.
2. For an exposure folder, pick one compatible group if prompted. Review the target, suggested look and processing mode. Open **Review frames** to inspect individual exposures. Check star counts, width (FWHM), roundness and background before clearing the inclusion box or using **Exclude warnings**. Apply the selection to keep it for this run and any recovery. The originals stay in place. To combine nights, open the earlier finished exposure project, select **Add another night** and select the new folder. Keep the earlier files connected. Darkroom checks compatibility and duplicates and creates a separate project. The earlier project retains its own edits.
3. On the finished photograph, choose **Edit and compare**. Open **Choose a look** for five previews generated from your photo. Click a thumbnail to apply it. **Suggest selective edits** checks the current picture for adjustments including highlights and colour noise when available. There may be no suggestions.
4. Adjust **Light and colour**, selective controls, levels and curves. Use the mask menu to see the subject, stars, background or curve mask. Click the left or right half of the RGB histogram to set a black or white point, then fine-tune under Levels. Choose **Crop** and drag a corner, or adjust the edge percentages. Choose **Compare** and drag the divider to compare with the original or a saved version at the current crop. **Identify sky** labels a solved project using the D3-Celestial catalogue. It may offer a download. Return to **Edit** and the **Edited** view before saving. A project with just the two finished files still supports cropping, selective edits, levels and curves.
5. Name the edit and choose **Save version**. Use the version list to recall it later. Undo and redo track up to 32 states during this editing session. Only named versions survive closing the editor. To share the edit, export JPEG or 16-bit TIFF **inside the editor**. Export from the project screen copies the original processed image.

Keep projects in place. Windows and Linux store named recipes separately from processing checkpoints, in the local application data directory under `darkroom/versions-v1`. Back up this directory with the library and projects. A different project location, a changed configuration or a changed source TIFF gives a different revision. Reopen the original at its former location to see its saved versions. The Mac retains its existing history, recovery and agent grants. Libraries are local to each platform.

## How a change reaches the apps

| Responsibility | Owner |
| --- | --- |
| Inspect inputs, list compatible groups and processing modes, validate a new night and recover the exact selection | [Rust import](../src/import/mod.rs), [single images](../src/import/single.rs) and [prior nights](../src/import/living.rs) |
| Define the five looks, control metadata, crop rounding, comparison framing, histogram, sky coordinates and draft history | [Rust editor](../src/editor/mod.rs) and [canvas](../src/editor/canvas.rs) |
| Render finish, automatic masks, levels, curves and elliptical masks | [Finish](../src/finish.rs), [experiments](../src/experiment.rs), [selective edits](../src/selective.rs) and [tone](../src/tone.rs) |
| Adapt requests to the private desktop process | [Workspace](../examples/workspace.rs) |
| Native presentation, file pickers, draft UI and processing library | [SwiftUI](../macos/Result.swift), [WinUI](../windows/PhotoEditor.cs) and [GTK](../linux/src/editor.rs) |

The helper reads one JSON request from standard input for `--editor`. Its result is an `@scan` JSON line. This is a private app interface. Ship the matching helper and client together.

- `open` checks both finished files and returns schema 1, a revision, controls, available looks, preview views and named versions. Windows and Linux generate their panels from these controls. Mac reads the same look values through its existing workspace request and retains its native controls and preview cache.
- `preview`, `guide`, `looks`, `save` and `export` require the revision. Submit absolute numeric settings in `edits`. The helper rejects invalid controls and empty crops. The preview response carries a bounded history. Send it back with step −1 or +1 to undo or redo. Keep the latest successful response only.
- Apply changed exclusions with `scan_detail=calibration`, the same group, the original `groupDigest` as `group_digest`, and the complete list of excluded indices. Keep the previous review until this succeeds. Display the returned dark and temperature difference. Process and resume with the resulting digest and exclusions.
- Use `--session` with `scan_detail=review`, the selected group and its digest to fetch the ordered review cards on demand. Send the excluded zero-based indices with processing and recovery requests. Changing the group clears the selection.
- `canvas` selects the crop, comparison or sky preview. For comparison, send the optional reference recipe. Both sides use the current crop. Request a catalogue download only on explicit action. Native clients draw the divider and sky overlays. They stay out of the exported pixels.
- `before` and `mask` are preview-only. The helper renders before cropping so the local mask stays anchored to the image. Preview JPEGs have a maximum edge of 1,440 pixels. The five look thumbnails are generated serially on demand. Renders still use full-resolution inputs and can be slow on large mosaics.
- Version files contain a name and a recipe. The Rust helper rechecks the revision after rendering a save or export. Beta 2 publishes by hard link. The Beta 3 helper uses a no-replace move, falling back to a hard link if unsupported. If neither is available, save locally and copy the file to the destination.
- Beta 3 requires `format` (`jpg` or `tif`) for an editor export. For a project copy use `--export-final` with `work`, `destination` and `format`. Both return the actual `saved` path. Use `--recovery-preview` with the original session request to return verified JPEG bytes without completing the library entry.

On the Beta 4 development branch, send `restore: true` with the first Undo after a failed preview to retry the last accepted draft without moving the history cursor. The scan protocol is unchanged. The [frame review cache](performance.md#frame-inspection) is a disposable local copy of thumbnails and captions. Always send the selection digest, including on a repeat review.

For a new control, implement the operation and limits in Rust first. Add its label and section to the editor and check that the default leaves older projects unchanged. Update the native Mac control and the cross-client fixture. For an incompatible protocol change, increment the schema and test the old client's error. Keep the raw inputs, full processing recipe and library out of UI fixtures.

## Release checks

- Run `cargo test --locked` and `cargo test --locked --example workspace`. The [contract tests](../src/editor/tests.rs) cover all five looks, four mask previews, undo branches, invalid inputs, old revisions, named versions and destination collisions. The workspace test compares TIFF bytes from the SwiftUI and manifest-based helper paths for the same look, masked curve, selective edit and crop.
- Run `bash macos/test.sh`, `cargo test --locked --manifest-path linux/Cargo.toml` and the [Windows build](../windows/README.md#build-the-installer). CI checks the helper paths on all three operating systems and compiles the native code. Installer tests remain separate.
- On each installed build, open a Beta 1 project offline, import a single image, process a new exposure group, cancel and resume a second night, then reopen both projects. Confirm the earlier project's inputs, exports and versions remain intact. Test two crops, invalid values, undo, redo, mask views, close confirmation, restart, both exports and an existing destination. Check that a missing drive or a new project revision cannot silently accept an old draft.

**Local checks so far.** The Mac suite and Rust tests passed. On Ubuntu 24.04 ARM64 under Xvfb the GTK app and actual Rust helper opened a synthetic 480 × 360 project. Applying Dramatic, trimming the left edge and selecting the original kept a 324 × 360 frame. A named version restored after restart and exported a 324 × 360 JPEG and 16-bit TIFF. All four project files kept their checksums. The same session covered undo, redo, a mask, discard confirmation and standalone JPEG import. See the [installed x64 checks](releases/beta2-desktop-checks.md#shared-editor-candidates) for the newer release candidates.

**Platform boundaries.** The Mac retains its history repair and revision management, agent grants and annotated sky export. Windows and Linux can reopen the preceding project and compare saved edits. Sky labels are preview-only there. Named versions stay local. Keep the platform-specific libraries separate. See the [frozen installer checks](releases/beta2-desktop-checks.md#frozen-installer-upgrades) for the scope of the upgrade and accessibility tests. Hardware performance is a separate check.

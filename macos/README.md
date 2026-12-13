# Darkroom for macOS · workspace prototype

Build on a Mac with Xcode and the repository’s Rust toolchain. From the repository root run

```sh
bash macos/build.sh
open target/Darkroom.app
```

## From exposures to a photograph

1. Drag a Seestar S30 or S30 Pro target folder onto the window or choose **Import** (⌘I). Use the original Light FITS files, with one target, filter, exposure and gain. A folder of night folders also works. Keep the exposures connected throughout processing.
2. Review the camera, frame count and suggested look. Quality flags are advisory. The stacker decides which frames to use. Common catalogue names select a starting look. For an unknown subject the LP filter suggests Nebula and other filters suggest Galaxy. Use Cluster for a star field.
3. Darkroom looks for a `darklibrary` in or next to the exposure folder. Choose another library or skip dark calibration if needed. Check the temperature warning when the closest match differs by more than 5 °C. Star separation is optional and requires an already installed, runnable [StarNet](../docs/install.md#starnet). Without it the app keeps stars in the image.
4. Choose **Process**. The default destination is a new project under Pictures/Darkroom. You can choose a different parent outside the raw and calibration folders. Allow disk space for intermediates and network access for missing models, colour calibration data and Gaia catalogue queries. Processing runs locally. The app displays the active stage. Cancel or press Escape to stop a scan or processing job. If a project has already been created, a Finder link shows the partial files. Retrying creates a fresh project.
5. Choose **Export → JPEG for sharing** (⌘E) or **16-bit TIFF** for editing. Choose a new filename. Finder reveals the exported file. JPEGs are rebuilt from pixels. Keep TIFFs, FITS, logs and project settings private.

The project stores the processing recipe in `darkroom.toml`. Galaxy and Nebula start with GHS, highlight compression and colour noise reduction. M42 also uses stretch highlight protection and a stronger sky denoise. The broadband M42 recipe with separated stars uses the gallery contrast settings and keeps the full field. These are Mac import choices. Shipped CLI presets stay unchanged.

Drop a finished project to reopen it or use **Open a processed session**. During development, pass a raw folder or one or more finished projects to `target/Darkroom.app/Contents/MacOS/Darkroom`.

## One editing session

1. Open a folder containing `final.tif`, `darkroom.toml`, `stretched.tif` and, unless stars are kept, `starless.tif`. The saved TIFF is the comparison baseline. On first open the controls start from the current configuration, so earlier command-line overrides may give a different result. Reopening restores the last edit and its history.
2. Choose Fit for composition or 100% for one image pixel per display pixel. Drag to pan and double-click to toggle zoom. The RGB graph samples a small display copy on a logarithmic scale. Use the original data to measure clipping.
3. Try Colour noise reduction at 0.60. After a 180 ms pause the app renders the full-resolution finish in the background. **Cancel** stops the preview and keeps the settings. **Render preview** (⌘Return) retries it. **Compare** (B) toggles the last render and the saved TIFF. Export waits for the displayed edit to match the controls.
4. Use **Undo** (⌘Z) or **Redo** (⇧⌘Z). Each slider drag is one step. Reset returns to the project’s initial settings and can be undone.
5. Export the displayed result to a new name. Previews leave the imported recipe, original TIFF and stage records untouched.

The Mac stores up to 100 undo steps per project in Application Support under `Darkroom/History/v1`. History holds numeric settings and the current position. The lookup uses the resolved project path, original TIFF bytes and initial control values. Moving the project, replacing the image or changing the initial values can start a separate history. The history stays on this Mac.

Basic and Advanced expose the same settings. Advanced adds black point, green removal and star gamma. The highlight slider controls finish HDR. Changing stretch highlight protection after import requires rerunning from the stretch stage in the CLI.

## Boundary between Swift and Rust

```text
AppKit window + SwiftUI workspace
    Library (sessions, selection, in-memory edits, saved/preview comparison)
        Engine (Foundation.Process, arguments and JSON, one job at a time)
            bundled workspace helper (examples/workspace.rs)
                inspect::inspect_subs → run_init_with_recipe → run_pipeline_observed
                config::resolve → pipeline::finish_params_from_settings
                finish::run_finish → private preview TIFF → Swift
```

The helper links the existing darkroom crate. It ships inside the local app bundle and uses no shell, network service or CLI log parsing. Cargo builds it as an explicit example so the normal CLI and default install stay unchanged.

- **Import** uses the helper’s `--session` mode. A JSON request without a work path inspects the frames. A request with a work path validates the selection digest and creates a fresh project. Explicit `@scan` and `@stage` records carry the scan result and stage transitions. The regular pipeline handles model checks, progress logs and skip records. A failed run can leave a partial project. A retry creates a new one.
- **Inspect** takes the project directory as its only argument. The response contains resolved finish values and optional target, camera, look, frame count and exposure. Only selected fields leave the FITS header.
- **Render** also takes a new output directory. Standard input contains a JSON object of allowed numeric finish overrides. Rust validates them with the CLI configuration rules and reads the existing TIFF inputs. It requires a fresh destination. Swift loads the completed TIFF and removes the private scratch directory on success or failure. A failed request leaves the last preview intact.
- **Ownership** stays with the Mac app for windows, session selection, display and explicit export. Rust owns processing, defaults and validation. Full frames travel by file. There is no cross-language pixel pointer or shared mutable engine state.

## Local checks

Run `bash macos/test.sh` for offline Swift and helper integration checks with a synthetic RGB TIFF. Run `cargo test --locked --example workspace` for the Rust import checks. The Swift checks exercise the drop and export handlers directly. Check Finder drag and the save panel manually on a Mac.

## Next increments

1. **Responsive jobs.** Opening finished projects is synchronous and all opened TIFFs stay in memory today. Move folder reads off the main thread and keep a bounded image cache.
2. **Interactive display.** Profile pan and zoom on mosaics before introducing an MTKView and tiled textures. Keep a SwiftUI fallback. Use reduced-resolution renders while dragging only after comparing them against full-resolution Rust output. A display preview must never become the export source.
3. **Advanced processing.** Add stage history, input quality, stretch, masks and diagnostics to the inspector. Keep one document and one pipeline across both modes.

This is a local development app. Distribution packaging, signing, sandbox bookmarks, accessibility review and cross-platform front ends remain future work.

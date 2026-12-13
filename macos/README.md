# Darkroom for macOS · workspace prototype

Build on a Mac with Xcode and the repository’s Rust toolchain. From the repository root run

```sh
bash macos/build.sh
open target/Darkroom.app
```

Use **Open work folder** (⌘O) to select one or more completed work directories. For development, `target/Darkroom.app/Contents/MacOS/Darkroom /path/to/work` also accepts directories as arguments.

## One editing session

1. Open a folder containing `final.tif`, `darkroom.toml`, `stretched.tif` and, unless stars are kept, `starless.tif`. The saved TIFF is the comparison baseline. The controls start from the current configuration, so earlier command-line overrides may give a different result.
2. Choose Fit for composition or 100% for one image pixel per display pixel. Drag to pan and double-click to toggle zoom. The RGB graph samples a small display copy on a logarithmic scale. Use the original data to measure clipping.
3. Try Colour noise reduction at 0.60. **Render preview** (⌘Return) runs the full finish in the background. **Compare** (B) toggles the last render and the saved TIFF. Reset restores the initial settings. Render again to see them.
4. Export the displayed TIFF to a new name. Edits live in memory until the app closes. The app does not save a recipe, modify stage records or overwrite project files.

Basic and Advanced expose the same settings. Advanced adds black point, green removal and star gamma. The highlight slider controls finish HDR. Stretch highlight protection requires an earlier pipeline run and is outside this prototype.

## Boundary between Swift and Rust

```text
AppKit window + SwiftUI workspace
    Library (sessions, selection, in-memory edits, saved/preview comparison)
        Engine (Foundation.Process, arguments and JSON, one job at a time)
            bundled workspace helper (examples/workspace.rs)
                config::resolve → pipeline::finish_params_from_settings
                finish::run_finish → private preview TIFF → Swift
```

The helper links the existing darkroom crate. It ships inside the local app bundle and uses no shell, network service or CLI log parsing. Cargo builds it as an explicit example so the normal CLI and default install stay unchanged.

- **Inspect** takes the project directory as its only argument. The response contains resolved finish values and optional target, camera, look, frame count and exposure. Only selected fields leave the FITS header.
- **Render** also takes a new output directory. Standard input contains a JSON object of allowed numeric finish overrides. Rust validates them with the CLI configuration rules and reads the existing TIFF inputs. It requires a fresh destination. Swift loads the completed TIFF and removes the private scratch directory on success or failure. A failed request leaves the last preview intact.
- **Ownership** stays with the Mac app for windows, session selection, display and explicit export. Rust owns processing, defaults and validation. Full frames travel by file. There is no cross-language pixel pointer or shared mutable engine state.

## Next increments

1. **Import and Process.** Add a folder picker for subs and a separate work location. Run `inspect::inspect_subs` and `pipeline::run_init` before offering a recommended look. Route processing through `pipeline::run_pipeline` to reuse its stage checks. Show prerequisites and let the user resolve missing models or StarNet explicitly. Never write inside the subs folder.
2. **Responsive jobs.** Opening folders is synchronous and all opened TIFFs stay in memory today. Move folder reads off the main thread, retain thumbnails plus a bounded image cache and add versioned progress, failure and cancellation events. Keep exports tied to the last successful settings. Add undo and a persistent per-project recipe before supporting edits across launches.
3. **Interactive display.** Profile pan and zoom on mosaics before introducing an MTKView and tiled textures. Keep a SwiftUI fallback. Use reduced-resolution renders while dragging only after comparing them against full-resolution Rust output. A display preview must never become the export source.
4. **Advanced processing.** Add stage history, input quality, stretch, masks and diagnostics to the inspector. Keep one document and one pipeline across both modes.

This is a local development app. Distribution packaging, signing, sandbox bookmarks, accessibility review and cross-platform front ends remain future work.

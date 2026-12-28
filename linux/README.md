# Darkroom for Linux

Linux Beta 3 targets Ubuntu 24.04 x86-64 with GNOME on Wayland. It uses GTK 4, libadwaita and the same Rust workspace helper as Mac and Windows. [Download and install Build 20](../docs/install.md#darkroom-for-linux) · [First photograph](../tutorials/linux.md) · [Release notes](../docs/releases/desktop-beta.3.md)

![Finished Orion photograph and export controls in Linux Beta 1](../docs/images/linux_orion_final_beta1_2026-12-21.png)

## Review, combine and edit

Use **Review frames** to choose exposures before processing. For a later session, open the finished project, choose **Add another night** and select the new exposures. Darkroom creates a separate project and keeps the earlier one.

**Keyboard controls in the Beta 4 development build.** In **Review frames**, press Left or Right to browse, or Home and End to jump to the first or last exposure. Tab to the inclusion checkbox and press Space to toggle it. **Apply selection** keeps the changes. Escape cancels them. If processing files are missing, **Check setup** keeps your selection while you decide whether to download them. In **Compare**, Tab to the divider and use the arrow keys to move it without rendering again.

Choose **Edit and compare** to try looks, crop, adjust curves or work on stars and background separately. Save a named version and export from the editor to include the changes. See the [editor walkthrough](../docs/desktop-editor.md) and [Beta 3 release notes](../docs/releases/desktop-beta.3.md).

If Darkroom discovers an unusable dark library, fix the library and reopen the exposures, or choose **Continue without a dark**. The app scans again and saves that choice for recovery. Check the calibration message before processing.

**Saved** in the project library means a processing run completed. Darkroom checks both output files when you open the project and again before export. See [final-file checks](../docs/pipeline.md#final-file-checks).

**Upgrading from Beta 1 or 2.** Close Darkroom and install the newer package over the existing one. Keep your Pictures projects and [private library index](#pick-up-where-you-left-off). You can open a finished photograph without the original exposures. To resume an interrupted project, reconnect the originals at their previous location. Beta 3 rebuilds the older stack because the stacking algorithm changed, so the first resume can take as long as a new run.

## Build from source

Start in the repository root with rustup installed. The engine and the desktop have separate lockfiles so CLI builds need no GTK development packages.

```sh
sudo apt-get update
sudo apt-get install build-essential pkg-config libssl-dev libadwaita-1-dev python3 curl
cargo test --locked
cargo test --locked --manifest-path linux/Cargo.toml
cargo build --release --locked --example workspace
cargo build --release --locked --manifest-path linux/Cargo.toml
cp target/release/examples/workspace linux/target/release/
linux/target/release/darkroom-linux
```

Keep both executables together and rebuild both after changing the helper protocol. The [Linux preview workflow](../.github/workflows/linux-preview.yml) also builds a temporary test archive. The [released Linux CLI](../docs/install.md#download-a-release) is separate.

## Make a photograph

![Review of twelve Orion exposures with first, middle and last samples](../docs/images/linux_orion_review_beta1_2026-12-21.png)

1. Let the app check the [models and colour data](../docs/install.md#models-and-databases-darkroom-fetch-models). Use **Download files** if prompted. The first colour calibration may need internet access for [Gaia data](../docs/install.md#the-star-catalogue).
2. Select **Choose exposures** and open a local Seestar Light folder with one target, filter and exposure length. Use the black-and-white samples to check the field. The app shows up to three frames from the beginning, middle and end. Check the count, camera, recommended look and calibration message.
3. Select **Process photograph**. The percentage refers to the current operation. The clock shows total elapsed time. Projects go in a new session folder under **Pictures → Darkroom**. After the first checkpoint, you can cancel and pick **Project library → Resume** later. **Process photograph** always creates a fresh project.
4. Use **Show project folder** to locate the saved files. Choose **Export JPEG** for sharing or **Export 16-bit TIFF** for editing. Pick a new filename. Darkroom refuses to overwrite an existing file.
5. **Open project** takes a finished folder containing both `final.jpg` and `final.tif`. It previews the JPEG and copies the chosen original export without re-encoding. It does not resume an interrupted project.

## Pick up where you left off

Open **Project library** to see recent projects sorted by their last saved record. **Open** shows a finished image without requiring the original exposures. **Resume** asks the Rust helper to verify the original selection, calibration, recipe and checkpoint and reuse valid stages. Reconnect external drives at the original paths first. If the selection, settings or project location changed, preserve the old project and start a new photograph. Projects created before the library was introduced can still be opened with **Open project**.

In Beta 3, **Unavailable** means Darkroom could not find the checkpoint for an unfinished project. Reconnect the project drive and select **Check**. If the original import stopped before it created a checkpoint, start a new photograph. The library keeps old entries when a drive is missing. In the library, use Tab to move between projects and Enter to activate the focused button. Orca announces the target, status and time with the action.

The library index lives in `$XDG_DATA_HOME/darkroom/library` (normally `~/.local/share/darkroom/library`). It contains local paths. Keep it private and back it up with your Pictures projects. Restore both at their original locations.

## Check exposure accessibility

In the GNOME test session, open **Review frames**. Run `/usr/bin/python3 linux/test-review.py` from the repository root and return to the dialog within five seconds. The [read-only check](test-review.py) uses AT-SPI to compare the exposure number, inclusion label, keyboard focus and quality descriptions. Repeat after pressing End and Tab. With Orca running, also listen for the selected exposure, inclusion state and warnings. The script checks what the app exposes to assistive technology, and cannot verify speech.

## Build an Ubuntu test package

Run `bash linux/package-deb.sh` from the repository root on Ubuntu 24.04 amd64. It builds the app and helper, verifies notices and creates the test package and checksum in `dist/`. Keep the package and its checksum together. From that directory run the following commands, stopping if verification fails.

```sh
sha256sum -c darkroom-preview.deb.sha256
sudo apt install ./darkroom-preview.deb
```

Launch **Darkroom Beta** from Applications. The internal package name remains `darkroom-preview` so earlier testers can upgrade in place. The package is unsigned. A checksum verifies the file against the supplied digest. Get both from a trusted build. See `/usr/share/doc/darkroom-preview/` for the application licence and notices. To uninstall, run `sudo apt remove darkroom-preview`. Projects and caches stay in place.

The default Linux build probes for Vulkan stacking and uses CPU inference. The setup screen shows detected capabilities. Check the actual backend in the project's stage logs. To try CUDA, build the companion with `cargo build --locked --release --features cuda --example workspace` and copy the helper and its two provider libraries beside the source-built desktop executable. Dereference the Cargo cache symlinks with `cp -L target/release/examples/workspace target/release/libonnxruntime_providers_{shared,cuda}.so linux/target/release/` in Bash. Read the [CUDA prerequisites](../docs/install.md#cuda-on-an-nvidia-gpu-windows-or-linux) first.

See the [Beta 3 validation record](../docs/releases/beta3-desktop-checks.md) for tested configurations and open checks. Keep project folders private as described in [Sharing results](../docs/usage.md#sharing-results).

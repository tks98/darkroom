# Darkroom for Linux

This experimental GTK 4 and libadwaita app uses the same Rust workspace helper as Mac and Windows. The first build targets Ubuntu 24.04 x86-64 with GNOME on Wayland. It runs from a build directory. There is no Linux desktop installer in Desktop Beta 1.

![M81 and M82 in the Ubuntu preview with JPEG and TIFF export controls](../docs/images/linux_m81_2026-12-21.png)

## Build from source

Start in the repository root with rustup installed. The engine and the desktop have separate lockfiles so CLI builds need no GTK development packages.

```sh
sudo apt-get update
sudo apt-get install build-essential pkg-config libadwaita-1-dev
cargo test --locked
cargo test --locked --manifest-path linux/Cargo.toml
cargo build --release --locked --example workspace
cargo build --release --locked --manifest-path linux/Cargo.toml
cp target/release/examples/workspace linux/target/release/
linux/target/release/darkroom-linux
```

Keep both executables together and rebuild both after changing the helper protocol. The [Linux preview workflow](../.github/workflows/linux-preview.yml) also builds a temporary test archive. The [released Linux CLI](../docs/install.md#download-a-release) is separate.

## Make a photograph

1. Let the app check the [models and colour data](../docs/install.md#models-and-databases-darkroom-fetch-models). Use **Download files** if prompted. The first colour calibration may need internet access for [Gaia data](../docs/install.md#the-star-catalogue).
2. Select **Choose exposures** and open a local Seestar Light folder with one target, filter and exposure length. Check the count, camera, recommended look and calibration message.
3. Select **Process photograph**. The percentage refers to the current operation. The clock shows total elapsed time. Projects go in a new session folder under **Pictures → Darkroom**. Cancellation can leave a partial project. Processing again starts a fresh one.
4. Choose **Export JPEG** for sharing or **Export 16-bit TIFF** for editing. Pick a new filename. Darkroom refuses to overwrite an existing file.
5. **Open project** takes a finished folder containing both `final.jpg` and `final.tif`. It previews the JPEG and copies the chosen original export without re-encoding. It does not resume an interrupted project.

This preview has no project library, manual editor, multi-group chooser or StarNet setup. See the [Ubuntu validation record](../docs/releases/linux-engine-validation.md) for tested configurations and open checks. Keep project folders private as described in [Sharing results](../docs/usage.md#sharing-results).

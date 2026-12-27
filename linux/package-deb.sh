#!/usr/bin/env bash
# Run from the repository root. Capture the exact artifacts for notice generation.
set -euo pipefail
test "$(dpkg --print-architecture)" = amd64
mkdir -p target dist
# A restored Cargo build can reference an ORT archive in a previous runner's
# home directory. Re-run its build script before verifying the linked file.
cargo clean --release --locked -p ort-sys
cargo build --release --locked --example workspace --message-format=json-render-diagnostics >target/linux-engine.jsonl
cargo build --release --locked --manifest-path linux/Cargo.toml --message-format=json-render-diagnostics >target/linux-desktop.jsonl
python3 linux/collect_notices.py dist/Notices
pkg=$(mktemp -d)
trap 'rm -rf "$pkg"' EXIT
app="$pkg/usr/lib/darkroom-preview"
install -D -m755 linux/target/release/darkroom-linux "$app/darkroom-linux"
install -m755 target/release/examples/workspace "$app/workspace"
install -D -m644 LICENSE "$pkg/usr/share/doc/darkroom-preview/copyright"
cp -r dist/Notices "$pkg/usr/share/doc/darkroom-preview/"
install -D -m644 linux/darkroom.png "$pkg/usr/share/icons/hicolor/256x256/apps/io.github.tks98.DarkroomPreview.png"
mkdir -p "$pkg/usr/share/applications" "$pkg/DEBIAN" dist
cat >"$pkg/usr/share/applications/io.github.tks98.DarkroomPreview.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Darkroom Beta
Comment=Process Seestar photographs
Exec=/usr/lib/darkroom-preview/darkroom-linux
Icon=io.github.tks98.DarkroomPreview
Terminal=false
Categories=Graphics;Photography;
DESKTOP
cat >"$pkg/DEBIAN/control" <<CONTROL
Package: darkroom-preview
Version: 0.1.0~beta2+${GITHUB_RUN_NUMBER:-18}
Architecture: amd64
Maintainer: Darkroom contributors <noreply@github.com>
Depends: libadwaita-1-0 (>= 1.4), libgtk-4-1 (>= 4.10), libc6 (>= 2.39), libssl3t64, libstdc++6, libgcc-s1, ca-certificates
Recommends: libvulkan1, mesa-vulkan-drivers
Description: Native Seestar image processing beta for Ubuntu 24.04
CONTROL
dpkg-deb --root-owner-group --build "$pkg" dist/darkroom-preview.deb
dpkg-deb -c dist/darkroom-preview.deb
(cd dist && sha256sum darkroom-preview.deb >darkroom-preview.deb.sha256)

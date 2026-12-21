#!/usr/bin/env bash
# Local Ubuntu QA only. Run from the repository root after building both binaries.
set -euo pipefail
test "$(dpkg --print-architecture)" = amd64
pkg=$(mktemp -d)
trap 'rm -rf "$pkg"' EXIT
app="$pkg/usr/lib/darkroom-preview"
install -D -m755 linux/target/release/darkroom-linux "$app/darkroom-linux"
install -m755 target/release/examples/workspace "$app/workspace"
install -D -m644 LICENSE "$pkg/usr/share/doc/darkroom-preview/copyright"
mkdir -p "$pkg/usr/share/applications" "$pkg/DEBIAN" dist
cat >"$pkg/usr/share/applications/io.github.tks98.DarkroomPreview.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Darkroom Preview
Comment=Process Seestar photographs
Exec=/usr/lib/darkroom-preview/darkroom-linux
Icon=image-x-generic
Terminal=false
Categories=Graphics;Photography;
DESKTOP
cat >"$pkg/DEBIAN/control" <<CONTROL
Package: darkroom-preview
Version: 0.1.0~alpha1+${GITHUB_RUN_NUMBER:-0}
Architecture: amd64
Maintainer: Darkroom contributors <noreply@github.com>
Depends: libadwaita-1-0 (>= 1.4), libgtk-4-1 (>= 4.10), libc6 (>= 2.39), libstdc++6, libgcc-s1, ca-certificates
Recommends: libvulkan1, mesa-vulkan-drivers
Description: Native Seestar image processing preview for Ubuntu 24.04
CONTROL
dpkg-deb --root-owner-group --build "$pkg" dist/darkroom-preview.deb
dpkg-deb -c dist/darkroom-preview.deb

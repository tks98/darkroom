#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked --release --example workspace --bin darkroom
app=target/Darkroom.app/Contents
mkdir -p "$app/MacOS"
cp target/release/darkroom "$app/MacOS/darkroom-cli"
cp target/release/examples/workspace "$app/MacOS/workspace"
swiftc -swift-version 5 macos/*.swift -o "$app/MacOS/Darkroom"
cat >"$app/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Darkroom</string>
<key>CFBundleIdentifier</key><string>org.darkroom.workspace.prototype</string>
<key>CFBundleExecutable</key><string>Darkroom</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST

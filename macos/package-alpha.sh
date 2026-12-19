#!/bin/bash
# Build an ad hoc signed Apple silicon beta. No uploads or Apple account access.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -sm) == "Darwin arm64" ]] || { echo "Build on an Apple silicon Mac." >&2; exit 1; }
name="Darkroom Beta"
version=0.1.0
build=24
label="Beta 1"
identifier=com.github.tks98.darkroom.beta
stem="Darkroom-$version-beta.1-build.$build-macOS-arm64-adhoc"
out="$PWD/target/beta"
builder="${DMGBUILD:-$PWD/target/dmg-tools/bin/dmgbuild}"
[[ -x "$builder" ]] || { echo "Install dmgbuild as described in macos/README.md." >&2; exit 1; }
mkdir -p "$out"
tmp=$(mktemp -d "$out/staging.XXXXXXXX")
mount="$tmp/mounted"
eject_image() {
    # Finder or a just-exited smoke test can briefly hold the volume open.
    local delay
    for delay in 1 2 3; do
        hdiutil detach "$mount" && return 0
        sleep "$delay"
    done
    hdiutil detach "$mount"
}
cleanup() {
    if mount | grep -Fq " on $mount ("; then
        eject_image >/dev/null || return 1
    fi
    rm -rf "$tmp"
}
trap cleanup EXIT
stage="$tmp/volume"
app="$stage/$name.app"
bin="$app/Contents/MacOS"
resources="$app/Contents/Resources"
mkdir -p "$bin" "$resources" "$tmp/Darkroom.iconset" "$mount"

# Set the Swift minimum explicitly. Rust uses its own (older) deployment
# target, including for compiler plugins which run on the build host.
unset MACOSX_DEPLOYMENT_TARGET
export CARGO_TARGET_DIR="$PWD/target/alpha-engine"
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build"
cargo build --release --locked --example workspace --bin darkroom \
    --message-format=json-render-diagnostics >"$tmp/build.jsonl"
python3 macos/release/notices.py "$tmp/build.jsonl" "$resources"
notices="$PWD/macos/release/notices.sha256"
(cd "$resources" && shasum -a 256 -c "$notices") || {
    echo "Review the changed notices before updating macos/release/notices.sha256." >&2
    exit 1
}
cp "$CARGO_TARGET_DIR/release/darkroom" "$bin/darkroom-cli"
cp "$CARGO_TARGET_DIR/release/examples/workspace" "$bin/workspace"
swiftc -O -swift-version 5 -target arm64-apple-macosx14.0 macos/*.swift -o "$bin/Darkroom"
swift macos/release/icon.swift "$tmp/Darkroom.iconset"
iconutil -c icns "$tmp/Darkroom.iconset" -o "$resources/Darkroom.icns"
cp LICENSE "$resources/LICENSE.txt"
install -m 644 "macos/release/Read Me.txt" "$stage/Read Me.txt"

# Development builds may have uncommitted files. Only identify a source
# revision when the tracked inputs match and no extra source files exist.
repo=https://github.com/tks98/darkroom
source_url="$repo (local build, exact source revision unavailable)"
if revision=$(git rev-parse --verify HEAD 2>/dev/null) &&
    changes=$(git status --porcelain --untracked-files=all -- Cargo.toml Cargo.lock rust-toolchain.toml \
        LICENSE src examples macos presets shaders) && [[ -z "$changes" ]]; then
    source_url="$repo/tree/$revision"
fi
printf '%s\n' "Darkroom for Mac · $label · Build $build" "$source_url" >"$resources/Source.txt"
cat "$resources/Source.txt"

cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>$name</string>
<key>CFBundleDisplayName</key><string>$name</string>
<key>CFBundleIdentifier</key><string>$identifier</string>
<key>CFBundleExecutable</key><string>Darkroom</string>
<key>CFBundleIconFile</key><string>Darkroom.icns</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$build</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>LSApplicationCategoryType</key><string>public.app-category.photography</string>
<key>NSHighResolutionCapable</key><true/>
<key>NSHumanReadableCopyright</key><string>$label · Build $build · Ad hoc signed · GPL-3.0-or-later</string>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"

for exe in "$bin/darkroom-cli" "$bin/Darkroom" "$bin/workspace"; do
    [[ $(lipo -archs "$exe") == arm64 ]]
    xcrun vtool -show-build "$exe" | awk '/minos / { ok = ($2+0 <= 14) } END { exit !ok }'
    if LC_ALL=C grep -aFq "$HOME/" "$exe"; then
        echo "Local home path in $exe" >&2; exit 1
    fi
    otool -L "$exe" | awk 'NR > 1 && $1 !~ /^\/(System\/Library|usr\/lib)\// { print "Unexpected dependency", $1; exit 1 }'
done

codesign --force --sign - --timestamp=none --options runtime --identifier "$identifier.cli" "$bin/darkroom-cli"
codesign --force --sign - --timestamp=none --options runtime --identifier "$identifier.workspace" "$bin/workspace"
codesign --force --sign - --timestamp=none --options runtime "$app"
codesign --verify --deep --strict --verbose=2 "$app"

swift macos/release/background.swift "$stage/sky.tiff"
cat > "$stage/layout.json" <<JSON
{
    "title": "$name 1",
    "background": "sky.tiff",
    "icon": "$name.app/Contents/Resources/Darkroom.icns",
    "icon-size": 88,
    "text-size": 13,
    "window": {"size": {"width": 640, "height": 420}},
    "contents": [
        {"path": "$name.app", "x": 156, "y": 182},
        {"path": "/Applications", "type": "link", "x": 484, "y": 182},
        {"path": "Read Me.txt", "x": 320, "y": 290}
    ]
}
JSON
(cd "$stage" && "$builder" -s layout.json "$name 1" "$tmp/$stem.dmg")
hdiutil verify "$tmp/$stem.dmg"
hdiutil attach -readonly -nobrowse -mountpoint "$mount" "$tmp/$stem.dmg"
mounted="$mount/$name.app"
test -s "$mount/.DS_Store"
test -f "$mount/Read Me.txt"
[[ $(readlink "$mount/Applications") == /Applications ]]
codesign --verify --deep --strict --verbose=2 "$mounted"
codesign --verify --strict "$mounted/Contents/MacOS/workspace"
[[ $(plutil -extract CFBundleVersion raw "$mounted/Contents/Info.plist") == "$build" ]]
[[ $(plutil -extract CFBundleShortVersionString raw "$mounted/Contents/Info.plist") == "$version" ]]
[[ $(plutil -extract CFBundleIdentifier raw "$mounted/Contents/Info.plist") == "$identifier" ]]
grep -Fxq "Darkroom for Mac · $label · Build $build" "$mount/Read Me.txt"
cmp "macos/release/Read Me.txt" "$mount/Read Me.txt"
installed="$mounted/Contents/Resources"
cmp LICENSE "$installed/LICENSE.txt"
cmp "$resources/Source.txt" "$installed/Source.txt"
(cd "$installed" && shasum -a 256 -c "$notices")
if [[ -n $(find "$mounted" -type f \( -iname '*.onnx' -o -iname '*.pt' -o -iname '*.pth' \) -print -quit) ]]; then
    echo "Unexpected model weights in the application bundle." >&2
    exit 1
fi
for command in denoise run; do
    "$mounted/Contents/MacOS/darkroom-cli" "$command" --help >"$tmp/$command-help"
    if grep -Fq -- '--denoise-model' "$tmp/$command-help"; then
        echo "The beta should use the standard GraXpert denoiser." >&2
        exit 1
    fi
done
"$mounted/Contents/MacOS/darkroom-cli" mcp --help >"$tmp/mcp-help"
mkdir "$tmp/home"
env -i PATH=/usr/bin:/bin:/usr/sbin:/sbin HOME="$tmp/home" DARKROOM_CACHE="$tmp/home/cache" \
    "$mounted/Contents/MacOS/workspace" --setup check | sed -n 's/^@scan //p' >"$tmp/check.json"
check_setup() {
    local value
    value=$(plutil -extract "$1" raw "$tmp/check.json")
    if [[ "$value" != "$2" ]]; then
        echo "First launch expected $1 to be $2, got $value" >&2
        exit 1
    fi
}
check_setup runtime true
# A clean install should offer exactly these downloads, in setup order.
files=(bge denoise color)
check_setup files "${#files[@]}"
for i in "${!files[@]}"; do
    check_setup "files.$i.id" "${files[$i]}"
    check_setup "files.$i.state" missing
done
eject_image
mv "$tmp/$stem.dmg" "$out/"
(cd "$out" && shasum -a 256 "$stem.dmg" >"$stem.dmg.sha256" && shasum -a 256 -c "$stem.dmg.sha256")
echo "Ad hoc signed, not notarized: $out/$stem.dmg"

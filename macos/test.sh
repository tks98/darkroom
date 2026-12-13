#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
bash macos/build.sh
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cp target/Darkroom.app/Contents/MacOS/workspace "$dir/"
swiftc -swift-version 5 macos/{Editing,Engine,Projects,Import,Result,LivePreview,Workspace}.swift macos/tests/main.swift -o "$dir/checks"
"$dir/checks" "$dir"

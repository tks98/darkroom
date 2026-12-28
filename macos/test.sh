#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
bash macos/build.sh
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cp target/Darkroom.app/Contents/MacOS/darkroom-cli "$dir/"
cp target/Darkroom.app/Contents/MacOS/workspace "$dir/"
sources=(macos/{AgentAccess,Agent,Preview,Curves,Sky,Selective,Living,StackReview,Analysis,Canvas,Editing,Engine,Setup,Projects,Import,Result,LivePreview,Workspace}.swift)
if [[ ${1:-} == --beginner ]]; then
    shift
    if [[ $# -lt 1 || $# -gt 2 || ! -d "$1/lights" || ( $# == 2 && "${2:-}" != --resume ) ]]; then
        echo "Usage: bash macos/test.sh --beginner SCRATCH_DIRECTORY [--resume]" >&2
        exit 2
    fi
    swiftc -swift-version 5 "${sources[@]}" macos/tests/Beginner/main.swift -o "$dir/flow"
    DARKROOM_STARNET_DIR="$dir/no-stars" "$dir/flow" "$@"
    exit
fi
swiftc -swift-version 5 "${sources[@]}" macos/tests/{Layout,HistoryRecovery,LibraryRecovery,main}.swift -o "$dir/checks"
mkdir "$dir/home"
HOME="$dir/home" CFFIXED_USER_HOME="$dir/home" DARKROOM_CACHE="$dir/home/cache" \
DARKROOM_BGE_MODEL="$dir/home/background/model.onnx" DARKROOM_GRAXPERT_MODEL="$dir/home/noise.onnx" \
DARKROOM_SPCC_DB="$dir/home/colour" DARKROOM_STARNET_DIR="$dir/home/stars" \
"$dir/checks" "$dir"

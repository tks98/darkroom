#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
bash macos/build.sh
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cp target/Darkroom.app/Contents/MacOS/darkroom-cli "$dir/"
cp target/Darkroom.app/Contents/MacOS/workspace "$dir/"
swiftc -swift-version 5 macos/{AgentAccess,Agent,Preview,Curves,Sky,Selective,Living,StackReview,Analysis,Canvas,Editing,Engine,Setup,Projects,Import,Result,LivePreview,Workspace}.swift macos/tests/{Layout,HistoryRecovery,LibraryRecovery,main}.swift -o "$dir/checks"
mkdir "$dir/home"
HOME="$dir/home" CFFIXED_USER_HOME="$dir/home" DARKROOM_CACHE="$dir/home/cache" \
DARKROOM_BGE_MODEL="$dir/home/background/model.onnx" DARKROOM_GRAXPERT_MODEL="$dir/home/noise.onnx" \
DARKROOM_SPCC_DB="$dir/home/colour" DARKROOM_STARNET_DIR="$dir/home/stars" \
"$dir/checks" "$dir"

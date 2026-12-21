#!/bin/bash
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
contents="$stage/GitRefreshTests.app/Contents"
mkdir -p "$contents/MacOS"
cp "$repo/mac/Info.plist" "$contents/Info.plist"
ln -s Nullwave "$contents/MacOS/workbench-core"
source "$repo/script/build_core.sh"
build_workbench_core "$repo" --lib
xcrun swiftc "${swift_core_args[@]}" -O -swift-version 5 -parse-as-library -target "$(uname -m)-apple-macosx13.0" \
    "$repo/mac/WorktreeDevelopment.swift" \
    "$repo/mac/GitChanges.swift" "$repo/tests/GitRefreshTests.swift" -o "$contents/MacOS/Nullwave"
"$contents/MacOS/Nullwave"

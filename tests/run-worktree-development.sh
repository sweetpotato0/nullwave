#!/bin/bash
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
source "$repo/script/build_core.sh"
build_workbench_core "$repo" --lib
xcrun swiftc "${swift_core_args[@]}" -O -swift-version 5 -parse-as-library -target "$(uname -m)-apple-macosx13.0" \
    "$repo/mac/WorktreeDevelopment.swift" "$repo/tests/WorktreeDevelopmentTests.swift" -o "$stage/worktree-tests"
"$stage/worktree-tests"

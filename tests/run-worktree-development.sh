#!/bin/bash
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
xcrun swiftc -O -swift-version 5 -parse-as-library -target "$(uname -m)-apple-macosx13.0" \
    "$repo/mac/WorktreeDevelopment.swift" "$repo/tests/WorktreeDevelopmentTests.swift" -o "$stage/worktree-tests"
"$stage/worktree-tests"

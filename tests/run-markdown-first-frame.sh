#!/bin/bash
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
sources=()
for file in "$repo"/mac/*.swift; do
    if [[ "$file" == */WorkbenchApp.swift ]]; then
        sed '/^@main$/d' "$file" > "$stage/WorkbenchApp.swift"
        sources+=("$stage/WorkbenchApp.swift")
    else
        sources+=("$file")
    fi
done
xcrun swiftc -O -swift-version 5 -parse-as-library -target "$(uname -m)-apple-macosx13.0" \
    "${sources[@]}" "$repo/tests/MarkdownFirstFrameTests.swift" -o "$stage/test"
"$stage/test" "$@"

#!/bin/bash
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
case "${1:-}" in
    file-preview) tests=("$repo/tests/FileSelectionTests.swift" "$repo/tests/FileImagePreviewTests.swift") ;;
    markdown-first-frame) tests=("$repo/tests/MarkdownFirstFrameTests.swift") ;;
    *) echo "Usage: $0 {file-preview|markdown-first-frame} [arguments ...]" >&2; exit 2 ;;
esac
shift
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
    "${sources[@]}" "${tests[@]}" -o "$stage/test"
"$stage/test" "$@"

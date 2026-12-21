#!/bin/bash
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
contents="$stage/CodexTUIToolRuntimeTests.app/Contents"
executable="$contents/MacOS/Nullwave"
mkdir -p "$contents/MacOS" "$stage/codex" "$stage/claude"
cp "$repo/mac/Info.plist" "$contents/Info.plist"
/usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier local.nullwave.tests.codex-tui-tools' "$contents/Info.plist"
ln -s Nullwave "$contents/MacOS/workbench-core"
sources=()
for file in "$repo"/mac/*.swift; do
    if [[ "$file" == */WorkbenchApp.swift ]]; then
        sed '/^@main$/d' "$file" > "$stage/WorkbenchApp.swift"
        sources+=("$stage/WorkbenchApp.swift")
    else
        sources+=("$file")
    fi
done
source "$repo/script/build_core.sh"
build_workbench_core "$repo" --lib
xcrun swiftc "${swift_core_args[@]}" -swift-version 5 -parse-as-library -target "$(uname -m)-apple-macosx13.0" \
    "${sources[@]}" "$repo/tests/CodexTUIToolRuntimeTests.swift" -o "$executable"
export CODEX_HOME="$stage/codex" CLAUDE_CONFIG_DIR="$stage/claude"
"$executable" "$stage"

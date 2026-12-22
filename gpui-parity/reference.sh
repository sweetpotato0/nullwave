#!/bin/bash
# Build the repository's views with a test entry point, as in tests/run-macos-tests.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
repo="$PWD"
out="$repo/gpui-parity/target/pixels"
case "${1:-}" in
    "") live=NO ;;
    --recheck-live) live=YES; out="$repo/gpui-parity/target/recheck-windows" ;;
    --live|--host) live=YES; out="$repo/gpui-parity/target/windows" ;;
    *) echo "Usage: $0 [--live|--recheck-live|--host]" >&2; exit 2 ;;
esac
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
contents="$stage/Reference.app/Contents"
mkdir -p "$out" "$contents/MacOS" "$contents/Resources" "$stage"/{data,codex,claude}
cp mac/Info.plist "$contents/Info.plist"
/usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier local.nullwave.tests.pixel-reference' "$contents/Info.plist"
cp mac/Resources/ToolIcons-*.svg "$contents/Resources/"
export CODEX_HOME="$stage/codex" CLAUDE_CONFIG_DIR="$stage/claude"
source script/build_core.sh
build_workbench_core "$repo" --lib

sources=()
for file in mac/*.swift; do
    case "$file" in
        mac/WorkbenchApp.swift)
            sed '/^@main$/d' "$file" > "$stage/WorkbenchApp.swift"
            cat >> "$stage/WorkbenchApp.swift" <<'SWIFT'

@MainActor func emptyDesktop() -> some View {
    let state = SharedWorkbenchState()
    precondition(state.shelf.projects.isEmpty && state.scheduledTasks.tasks.isEmpty)
    return Desktop(shelf: state.shelf, changes: state.changes, inspector: state.inspector, shared: state)
}
SWIFT
            sources+=("$stage/WorkbenchApp.swift") ;;
        mac/OneTerminal.swift)
            # Leave the empty launcher's initial path lookup pending during the
            # live capture. The real task otherwise resolves local tools.
            sed '/let paths = await Task.detached(priority: .utility) {/i\
            if PixelControl.live { return }
' "$file" > "$stage/OneTerminal.swift"
            grep -q 'if PixelControl.live' "$stage/OneTerminal.swift"
            cat >> "$stage/OneTerminal.swift" <<'SWIFT'

extension OneTerminal {
    @MainActor static func launcherSample() -> some View {
        let terminal = OneTerminal(workspace: Workspace(), draft: .constant(""), onNew: {}, onOpen: {})
        return terminal.hero(narrow: false)
    }
}
SWIFT
            sources+=("$stage/OneTerminal.swift") ;;
        mac/OneTelemetry.swift)
            # Keep the meter in its initial, unsampled state for live captures.
            sed '/func start(_ observer: UUID, cadence: Cadence = .summary) {/a\
        if PixelControl.live { return }
' "$file" > "$stage/OneTelemetry.swift"
            grep -q 'if PixelControl.live' "$stage/OneTelemetry.swift"
            sources+=("$stage/OneTelemetry.swift") ;;
        mac/SignalDisplay.swift)
            # Seed only the input state in the test build. Leave the original
            # control's drawing, layout, animation and event handlers unchanged.
            sed -e 's/pressed: configuration.isPressed)/pressed: configuration.isPressed || PixelControl.pressed)/' \
                -e 's/@State private var pointer: CGPoint?$/@State private var pointer: CGPoint? = PixelControl.pointer/' \
                "$file" > "$stage/SignalDisplay.swift"
            grep -q 'PixelControl.pressed' "$stage/SignalDisplay.swift"
            grep -q 'PixelControl.pointer' "$stage/SignalDisplay.swift"
            cat >> "$stage/SignalDisplay.swift" <<'SWIFT'

extension SignalDisplay {
    static func sample(phase: Double, pointer: CGSize) -> some View {
        Trace(phase: phase, pointer: pointer)
    }
}
SWIFT
            sources+=("$stage/SignalDisplay.swift") ;;
        *) sources+=("$file") ;;
    esac
done
if [[ "${1:-}" == --host ]]; then
    xcrun swiftc "${swift_core_args[@]}" -swift-version 5 -parse-as-library -target "$(uname -m)-apple-macosx13.0" \
        -DGPUI_HOST -emit-library "${sources[@]}" gpui-parity/Reference.swift -o "$contents/MacOS/libParityHost.dylib"
    (cd gpui-parity && MACOSX_DEPLOYMENT_TARGET=13.0 cargo build --locked --features live-capture)
    cp gpui-parity/target/debug/nullwave-gpui-parity "$contents/MacOS/Nullwave"
else
    (cd gpui-parity && cargo run --locked -- --fixtures) > "$stage/fixtures.tsv"
    xcrun swiftc "${swift_core_args[@]}" -swift-version 5 -parse-as-library -target "$(uname -m)-apple-macosx13.0" \
        "${sources[@]}" gpui-parity/Reference.swift gpui-parity/WindowCapture.swift -o "$contents/MacOS/Nullwave"
fi
codesign --force --sign - "$stage/Reference.app"
mkdir -p "$stage/reference/repeat"
capture() {
    local args=("$2" "$stage/fixtures.tsv")
    if [[ "$2" == --live-host* ]]; then args=("$2"); fi
    "$contents/MacOS/Nullwave" "${args[@]}" -pixelLive "$live" -nullwave.projectIndexWidth 244 -oneRestore NO -oneTheme Obsidian -oneFollowSystemAppearance NO \
            -oneFontTracking 0 -oneBackdrop "$1" -oneStill YES -nullwave.appDataDirectory "$stage/data" \
            -nullwave.plugin.wechatClawBot.enabled NO -AppleLanguages '(zh-Hans)' -AppleLocale zh_CN
}
if [[ "${1:-}" == --host ]]; then
    rc=0
    capture 光学极光 --live-host || rc=$?
    capture 纯净深色 --live-host-plain || rc=$?
    exit "$rc"
elif [[ "$live" == YES ]]; then
    capture 光学极光 "$stage/reference"
    capture 纯净深色 "$stage/reference"
else
    for dest in "$stage/reference" "$stage/reference/repeat"; do
        for backdrop in 光学极光 纯净深色; do
            capture "$backdrop" "$dest"
        done
    done
fi
# Only publish the new set once both captures have completed.
mkdir -p "$out/repeat"
cp "$stage/reference/"*.swift.png "$out/"
cp "$stage/reference/repeat/"*.swift.png "$out/repeat/"

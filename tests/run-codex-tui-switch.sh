#!/bin/bash
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
contents="$stage/CodexTUISwitchTests.app/Contents"
executable="$contents/MacOS/Nullwave"
mkdir -p "$contents/MacOS" "$contents/Resources" "$stage/codex"
cp "$repo/mac/Info.plist" "$contents/Info.plist"
/usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier local.nullwave.tests.codex-tui-switch' "$contents/Info.plist"
/usr/bin/ditto "$repo/mac/Resources/Terminal" "$contents/Resources/Terminal"
xcrun clang -O2 "$repo/mac/pty-session.c" -o "$contents/MacOS/pty-session"
ln -s Nullwave "$contents/MacOS/workbench-core"
cat > "$stage/fixture-codex" <<'SH'
#!/bin/sh
printf '%s\n' "$*" >> "$CODEX_TUI_ARGS_LOG"
printf 'Codex TUI fixture ready\r\n'
trap 'exit 0' HUP TERM INT
while :; do sleep 1; done
SH
chmod +x "$stage/fixture-codex"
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
    "${sources[@]}" "$repo/tests/CodexTUISwitchTests.swift" -o "$executable"
export CODEX_HOME="$stage/codex"
export WORKBENCH_CODEX_BIN="$stage/fixture-codex"
export CODEX_TUI_ARGS_LOG="$stage/codex-cli-arguments.log"
export CODEX_TUI_THREAD_COUNTER="$stage/thread-counter"
export CODEX_TUI_REQUESTS_LOG="$stage/codex-app-server-requests.log"
"$executable" "$stage"

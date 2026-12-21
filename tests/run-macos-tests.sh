#!/bin/bash
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
if [[ "${1:-}" == agent-launch ]]; then
    exec /bin/bash "$repo/tests/run-agent-launch.sh"
fi
case "${1:-}" in
    antigravity-launch) exec /bin/bash "$repo/tests/run-antigravity-launch.sh" ;;
    kimi-launch) exec /bin/bash "$repo/tests/run-kimi-launch.sh" ;;
    app-lifecycle) tests=("$repo/tests/AppLifecycleTests.swift") ;;
    agent-management) tests=("$repo/tests/AgentManagementTests.swift") ;;
    collaboration-agent-adapters) tests=("$repo/tests/CollaborationAgentAdapterTests.swift") ;;
    agent-permissions) tests=("$repo/tests/AgentPermissionsTests.swift") ;;
    app-data-directory) tests=("$repo/tests/AppDataDirectoryTests.swift") ;;
    conversation-inspector) tests=("$repo/tests/ConversationInspectorTests.swift") ;;
    child-polling) tests=("$repo/tests/ChildPollingTests.swift") ;;
    overview-scroll) tests=("$repo/tests/OverviewScrollTests.swift") ;;
    overview-filter) tests=("$repo/tests/MatrixFilterTests.swift") ;;
    session-badge) tests=("$repo"/tests/*BadgeTests.swift "$repo/tests/SessionAnimationTests.swift") ;;
    session-input) tests=("$repo/tests/SessionInputTests.swift") ;;
    scheduled-tasks) tests=("$repo/tests/ScheduledTaskTests.swift") ;;
    transcript-images) tests=("$repo/tests/TranscriptImageTests.swift") ;;
    file-resources) tests=("$repo/tests/FileResourceTests.swift") ;;
    file-preview) tests=("$repo/tests/FileSelectionTests.swift" "$repo/tests/FileImagePreviewTests.swift") ;;
    composer-images) tests=("$repo/tests/ComposerImageTests.swift") ;;
    markdown-parser) tests=("$repo/tests/TerminalMarkdownTests.swift") ;;
    markdown-first-frame) tests=("$repo/tests/MarkdownFirstFrameTests.swift") ;;
    codex-presentation) tests=("$repo/tests/CodexPresentationTests.swift") ;;
    codex-tui-events) tests=("$repo/tests/CodexTUIEventPresentationTests.swift") ;;
    transcript-work) tests=("$repo/tests/TranscriptWorkTests.swift") ;;
    sidebar-launch) tests=("$repo/tests/SidebarLaunchTests.swift") ;;
    wechat) tests=("$repo/tests/WeChatTests.swift") ;;
    *) echo "Usage: $0 {agent-launch|antigravity-launch|kimi-launch|app-lifecycle|agent-management|collaboration-agent-adapters|agent-permissions|conversation-inspector|child-polling|overview-scroll|overview-filter|session-badge|session-input|scheduled-tasks|transcript-images|file-resources|file-preview|composer-images|markdown-parser|markdown-first-frame|sidebar-launch|codex-presentation|codex-tui-events|transcript-work|wechat} [arguments ...]" >&2; exit 2 ;;
esac
suite="$1"
shift
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
sources=()
for file in "$repo"/mac/*.swift; do
    if [[ "$suite" == markdown-parser && "$file" != */OneMarkdown.swift ]]; then continue; fi
    if [[ "$file" == */WorkbenchApp.swift ]]; then
        sed '/^@main$/d' "$file" > "$stage/WorkbenchApp.swift"
        sources+=("$stage/WorkbenchApp.swift")
    else
        sources+=("$file")
    fi
done
executable="$stage/test"
optimization="-O"
if [[ "$suite" == app-lifecycle ]]; then
    contents="$stage/AppLifecycleTests.app/Contents"
    executable="$contents/MacOS/Nullwave"
    mkdir -p "$contents/MacOS" "$stage/codex" "$stage/claude"
    cp "$repo/mac/Info.plist" "$contents/Info.plist"
    /usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier local.nullwave.tests.app-lifecycle' "$contents/Info.plist"
    export CODEX_HOME="$stage/codex" CLAUDE_CONFIG_DIR="$stage/claude"
fi
if [[ "$suite" == session-input ]]; then
    contents="$stage/SessionInputTests.app/Contents"
    executable="$contents/MacOS/Nullwave"
    mkdir -p "$contents/MacOS" "$stage/codex"
    cp "$repo/mac/Info.plist" "$contents/Info.plist"
    /usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier local.nullwave.tests.session-input' "$contents/Info.plist"
    ln -s Nullwave "$contents/MacOS/workbench-core"
    export CODEX_HOME="$stage/codex"
fi
if [[ "$suite" == conversation-inspector ]]; then
    contents="$stage/InspectorTests.app/Contents"
    executable="$contents/MacOS/Nullwave"
    mkdir -p "$contents/MacOS" "$stage/codex"
    cp "$repo/mac/Info.plist" "$contents/Info.plist"
    /usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier local.nullwave.tests.inspector' "$contents/Info.plist"
    ln -s Nullwave "$contents/MacOS/workbench-core"
    export CODEX_HOME="$stage/codex"
fi
if [[ "$suite" == file-resources ]]; then
    contents="$stage/FileResourceTests.app/Contents"
    mkdir -p "$contents/MacOS" "$contents/Resources"
    cp "$repo/mac/Info.plist" "$contents/Info.plist"
    /usr/bin/ditto "$repo/mac/Resources/FileSyntax" "$contents/Resources/FileSyntax"
    executable="$contents/MacOS/Nullwave"
fi
if [[ "$suite" == child-polling ]]; then
    contents="$stage/ChildPollingTests.app/Contents"
    executable="$contents/MacOS/Nullwave"
    mkdir -p "$contents/MacOS"
    cp "$repo/mac/Info.plist" "$contents/Info.plist"
    /usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier local.nullwave.tests.child-polling' "$contents/Info.plist"
    ln -s Nullwave "$contents/MacOS/workbench-core"
fi
if [[ "$suite" == codex-presentation ]]; then
    contents="$stage/PresentationTests.app/Contents"
    executable="$contents/MacOS/Nullwave"
    mkdir -p "$contents/MacOS" "$contents/Resources" "$stage/codex" "$stage/claude"
    cp "$repo/mac/Info.plist" "$contents/Info.plist"
    /usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier local.nullwave.tests.presentation' "$contents/Info.plist"
    /usr/bin/ditto "$repo/mac/Resources/Terminal" "$contents/Resources/Terminal"
    cp "$repo/mac/Resources/ToolIcons-codex.svg" "$contents/Resources/"
    xcrun clang "$repo/mac/pty-session.c" -o "$contents/MacOS/pty-session"
    ln -s Nullwave "$contents/MacOS/workbench-core"
    cat > "$stage/fixture-cli" <<'SH'
#!/bin/sh
echo 'CLI window fixture ready'
while IFS= read -r line; do printf 'echo: %s\n' "$line"; done
SH
    chmod +x "$stage/fixture-cli"
    export CODEX_HOME="$stage/codex" CLAUDE_CONFIG_DIR="$stage/claude"
    export WORKBENCH_CODEX_BIN="$stage/fixture-cli" WORKBENCH_SHELL_BIN=/bin/sh
    set -- "$stage" "$@"
fi
if [[ "$suite" == sidebar-launch ]]; then
    contents="$stage/SidebarTests.app/Contents"
    executable="$contents/MacOS/Nullwave"
    mkdir -p "$contents/MacOS" "$stage/codex" "$stage/claude"
    cp "$repo/mac/Info.plist" "$contents/Info.plist"
    /usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier local.nullwave.tests.sidebar' "$contents/Info.plist"
    install -m 755 "$repo/tests/fixtures/SidebarLaunchCore.py" "$contents/MacOS/workbench-core"
    export CODEX_HOME="$stage/codex" CLAUDE_CONFIG_DIR="$stage/claude"
    set -- "$stage" "$@"
fi
if [[ "$suite" == agent-management ]]; then
    set -- "$stage" "$@"
fi
if [[ "$suite" == session-badge || "$suite" == wechat ]]; then
    contents="$stage/SessionBadgeTests.app/Contents"
    executable="$contents/MacOS/Nullwave"
    mkdir -p "$contents/MacOS" "$stage/codex" "$stage/claude"
    cp "$repo/mac/Info.plist" "$contents/Info.plist"
    /usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier local.nullwave.tests.session-badge' "$contents/Info.plist"
    mkdir -p "$contents/Resources"
    /usr/bin/ditto "$repo/mac/Resources/Terminal" "$contents/Resources/Terminal"
    xcrun clang -O2 "$repo/mac/pty-session.c" -o "$contents/MacOS/pty-session"
    ln -s Nullwave "$contents/MacOS/workbench-core"
    export CODEX_HOME="$stage/codex" CLAUDE_CONFIG_DIR="$stage/claude"
    if [[ "$suite" == wechat ]]; then
        optimization="-Onone"
        /usr/libexec/PlistBuddy -c 'Set :CFBundleIdentifier local.nullwave.tests.wechat' "$contents/Info.plist"
        export WORKBENCH_SHELL_BIN=/bin/sh
        mkdir -p "$stage/bin"
        for tool in CODEX CLAUDE KIMI GROK ANTIGRAVITY CURSOR CODEBUDDY; do
            install -m 755 "$repo/tests/fixtures/WeChatAgent.sh" "$stage/bin/$tool"
            export "WORKBENCH_${tool}_BIN=$stage/bin/$tool"
        done
    fi
    set -- "$stage" "$@"
fi
source "$repo/script/build_core.sh"
build_workbench_core "$repo" --lib
xcrun swiftc "${swift_core_args[@]}" "$optimization" -swift-version 5 -parse-as-library -target "$(uname -m)-apple-macosx13.0" \
    "${sources[@]}" "${tests[@]}" -o "$executable"
"$executable" "$@"

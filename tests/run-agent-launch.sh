#!/bin/bash
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/project"
cat > "$stage/fake-agent" <<'SH'
#!/bin/sh
for argument do printf '%s\n' "$argument"; done
SH
chmod +x "$stage/fake-agent"

run_agent() {
    local command="$1"
    local mode="$2"
    env \
        NULLWAVE_PROJECT="$stage/project" \
        NULLWAVE_EXECUTABLE="$stage/fake-agent" \
        NULLWAVE_COMMAND="$command" \
        NULLWAVE_AGENT_PERMISSION_MODE="$mode" \
        NULLWAVE_EXPLICIT_BIN=1 \
        /bin/bash "$repo/mac/Resources/Terminal/agent-launch"
}

codex_workspace="$(run_agent codex workspace)"
[[ "$codex_workspace" == *'approval_policy="on-request"'* ]]
[[ "$codex_workspace" == *'sandbox_mode="workspace-write"'* ]]

claude_workspace="$(run_agent claude workspace)"
[[ "$claude_workspace" == *"--permission-mode"*"acceptEdits"* ]]

claude_unrestricted="$(run_agent claude unrestricted)"
[[ "$claude_unrestricted" == *"--dangerously-skip-permissions"* ]]

codebuddy_workspace="$(run_agent codebuddy workspace)"
[[ "$codebuddy_workspace" != *"--permission-mode"* ]]

echo "PASS shared permission modes map to supported terminal CLI arguments"

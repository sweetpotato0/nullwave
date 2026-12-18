#!/bin/bash
set -euo pipefail
repo="$(cd "$(dirname "$0")/.." && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

exe="$stage/agy"
capture="$stage/arguments"
cp "$repo/tests/fixtures/TerminalActivityCLI.sh" "$exe"
chmod +x "$exe"

NULLWAVE_AGY_RESUME_ID="01234567-89ab-7cde-8fab-abcdef123456" \
NULLWAVE_ALLOW_ALL_PERMISSIONS=1 \
TERMINAL_CAPTURE_ARGS="$capture" \
    /bin/sh "$repo/mac/Resources/Terminal/antigravity-launch" "$exe" "$repo/mac/Resources/Terminal"

actual="$(cat "$capture")"
expected="$(printf '%s\n' '--dangerously-skip-permissions' '--conversation' '01234567-89ab-7cde-8fab-abcdef123456')"
if [[ "$actual" != "$expected" ]]; then
    printf 'Expected AGY resume arguments:\n%s\nReceived:\n%s\n' "$expected" "$actual" >&2
    exit 1
fi
printf 'PASS Antigravity launcher resumes the saved conversation\n'

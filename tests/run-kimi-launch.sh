#!/bin/bash
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

exe="$stage/kimi"
capture="$stage/arguments"
output="$stage/output"
cat > "$exe" <<'SH'
#!/bin/sh
if [ "$1" = "--version" ]; then printf '%s\n' "$KIMI_TEST_VERSION"; exit 0; fi
printf '%s\n' "$@" > "$TERMINAL_CAPTURE_ARGS"
SH
chmod +x "$exe"

run_kimi() {
    local version="$1"
    local id="$2"
    local workspace_id="01234567-89ab-7cde-8fab-abcdef123456"
    KIMI_TEST_VERSION="$version" \
    NULLWAVE_PROJECT="$stage" \
    NULLWAVE_EXECUTABLE="$exe" \
    NULLWAVE_COMMAND=kimi \
    NULLWAVE_EXPLICIT_BIN="$exe" \
    NULLWAVE_KIMI_ID="$workspace_id" \
    NULLWAVE_KIMI_RESUME_ID="$id" \
    OSC7577_TOKEN="kimi-launch-test-token" \
    TERMINAL_CAPTURE_ARGS="$capture" \
        /bin/sh "$repo/mac/Resources/Terminal/agent-launch" > "$output"
}

session_id="01234567-89ab-7cde-8fab-abcdef123456"
run_kimi "Kimi CLI version 1.6.0" ""
expected="$(printf '%s\n' '--session' "$session_id")"
actual="$(cat "$capture")"
if [[ "$actual" != "$expected" ]]; then
    printf 'Expected legacy Kimi arguments:\n%s\nReceived:\n%s\n' "$expected" "$actual" >&2
    exit 1
fi

expected_argv="$(printf '%s' "kimi,--session,$session_id" | /usr/bin/base64 | /usr/bin/tr -d '\r\n')"
if ! LC_ALL=C /usr/bin/grep -Fq "argv=$expected_argv" "$output"; then
    printf 'Legacy Kimi launcher did not report its native session ID\n' >&2
    exit 1
fi

/usr/bin/ruby -e '
  output = File.binread(ARGV[0])
  token = ARGV[1]
  match = output.match(/\e\]7577;(.+?)\e\\/m) or abort "missing OSC 7577 report"
  payload = match[1]
  body, mac = payload.split(":mac=", 2)
  expected = `printf %s #{body.inspect}:#{token.inspect} | /usr/bin/shasum -a 256`.split.first
  abort "invalid OSC 7577 authentication" unless mac == expected
' "$output" "kimi-launch-test-token"

code_session="session_21234567-89ab-7cde-8fab-abcdef123456"
run_kimi "Kimi Code version 2.0.0" "$code_session"
expected="$(printf '%s\n' '-r' "$code_session")"
actual="$(cat "$capture")"
if [[ "$actual" != "$expected" ]]; then
    printf 'Expected Kimi Code 2 resume arguments:\n%s\nReceived:\n%s\n' "$expected" "$actual" >&2
    exit 1
fi

printf 'PASS legacy Kimi identity reporting and Kimi Code 2 session resume\n'

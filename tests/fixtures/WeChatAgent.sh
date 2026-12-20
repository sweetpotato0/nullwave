#!/bin/sh
# Local test double for the transcript and PTY launch paths.
tool=$(basename "$0")
case "$1" in
    --version) echo "version 2.0"; exit 0 ;;
    --help) exit 0 ;;
    --print)
        IFS= read -r line || exit 1
        case "$line" in
            *native-prompt*) printf '%s\n' '{"type":"result","subtype":"success","result":"native-claude-answer"}' ;;
            *) exit 2 ;;
        esac
        exit 0
        ;;
esac
printf 'local history before message\n'
while IFS= read -r line; do
    if [ "$line" = "unconfirmed" ]; then
        printf 'still processing\n'
        sleep 2
        printf 'second answer without status\n'
        continue
    fi
    case "$tool" in
        CODEX|GROK|ANTIGRAVITY|CLAUDE)
            name=$(echo "$tool" | tr '[:upper:]' '[:lower:]')
            printf '\033]7501;state=working:app=%s\007' "$name"
            printf 'answer-%s %s\n' "$tool" "$line"
            printf '\033]7501;state=done:app=%s\007' "$name"
            ;;
        *) printf 'answer-%s %s\n' "$tool" "$line" ;;
    esac
done

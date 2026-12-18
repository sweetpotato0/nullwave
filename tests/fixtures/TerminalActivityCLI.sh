#!/bin/sh
# A local TUI stand-in. No interaction with accounts, services or user sessions.
case "$1" in --version|--help) exit 0 ;; esac
tool=${0##*/}
session=$2
plugin=$4
if [ -n "${TERMINAL_CAPTURE_ARGS:-}" ]; then
    printf '%s\n' "$@" > "$TERMINAL_CAPTURE_ARGS"
fi
if [ "$tool" = "antigravity" ]; then exit 0; fi
printf 'fixture ready\n'
while IFS= read -r action; do
    case "$tool" in
        claude)
            case "$action" in
                work) event=UserPromptSubmit ;;
                ask) event=PermissionRequest ;;
                continue) event=PostToolUse ;;
                done) event=Stop ;;
                *) continue ;;
            esac
            printf '{"session_id":"%s","cwd":"%s","hook_event_name":"%s"}\n' "$session" "$PWD" "$event" |
                /bin/sh "$plugin/hooks/identity.sh"
            ;;
        codex|grok)
            case "$action" in
                work) state="state=working:app=$tool" ;;
                ask) state="state=blocked:app=$tool:kind=permission" ;;
                done) state="state=done:app=$tool" ;;
                clear) state="state=clear" ;;
                *) continue ;;
            esac
            printf '\033]7501;%s\007' "$state"
            ;;
    esac
done

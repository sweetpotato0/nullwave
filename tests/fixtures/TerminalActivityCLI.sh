#!/bin/sh
# A local TUI stand-in. No interaction with accounts, services or user sessions.
tool=${0##*/}
if [ "$tool" = "kimi" ] && [ "$1" = "--version" ]; then
    printf 'Kimi Code version 2.0.0\n'
    exit 0
fi
case "$1" in --version|--help) exit 0 ;; esac
session=
plugin=
if [ -n "${TERMINAL_CAPTURE_ARGS:-}" ]; then
    # Tests wait for the capture to appear. Publish only the complete argument list.
    capture_tmp="${TERMINAL_CAPTURE_ARGS}.$$"
    printf '%s\n' "$@" > "$capture_tmp" || exit 1
    /bin/mv -f "$capture_tmp" "$TERMINAL_CAPTURE_ARGS" || exit 1
fi
while [ "$#" -gt 0 ]; do
    case "$1" in
        --session-id|--resume)
            session=$2
            shift 2
            ;;
        --plugin-dir)
            plugin=$2
            shift 2
            ;;
        *) shift ;;
    esac
done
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

#!/bin/sh
# Only persist identity and lifecycle; user text and model output never enter the file.
[ -d "${NULLWAVE_CLAUDE_OBSERVER:-}" ] || exit 0
umask 077
file=$(/usr/bin/mktemp "$NULLWAVE_CLAUDE_OBSERVER/identity.XXXXXXXX") || exit 0
trap 'rm -f "$file"' EXIT
extract_identity() {
    if [ -x /usr/bin/jq ]; then
        /usr/bin/jq -ce 'select(.agent_id == null and (.session_id | type) == "string" and (.cwd | type) == "string") | {id:.session_id, cwd:.cwd, event:.hook_event_name}'
    else
        /usr/bin/ruby -rjson -e '
            row = JSON.parse(STDIN.read)
            exit 1 unless row["agent_id"].nil? && row["session_id"].is_a?(String) && row["cwd"].is_a?(String)
            puts JSON.generate(id: row["session_id"], cwd: row["cwd"], event: row["hook_event_name"])
        '
    fi
}
if extract_identity > "$file" && [ -s "$file" ]; then
    case "$(cat "$file")" in
        *'"event":"PermissionRequest"'*|*'"event":"PreToolUse"'*)
            : > "$NULLWAVE_CLAUDE_OBSERVER/waiting" ;;
        *) [ ! -f "$NULLWAVE_CLAUDE_OBSERVER/waiting" ] || /bin/rm -f "$NULLWAVE_CLAUDE_OBSERVER/waiting" ;;
    esac
    /bin/mv -f "$file" "$NULLWAVE_CLAUDE_OBSERVER/active.json"
fi
exit 0

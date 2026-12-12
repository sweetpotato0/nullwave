if [[ -n ${WORKBENCH_HAD_ZDOTDIR-} ]]; then
  export ZDOTDIR="$WORKBENCH_REAL_ZDOTDIR"
else
  unset ZDOTDIR
fi
# macOS /etc/zshrc sets its default while ZDOTDIR still points at the integration.
if [[ ${HISTFILE-} == "$WORKBENCH_SHELL_INIT/.zsh_history" ]]; then
  HISTFILE="${ZDOTDIR:-$HOME}/.zsh_history"
fi
[[ ! -r ${ZDOTDIR:-$HOME}/.zshrc ]] || source "${ZDOTDIR:-$HOME}/.zshrc"
unset WORKBENCH_REAL_ZDOTDIR WORKBENCH_HAD_ZDOTDIR WORKBENCH_SHELL_INIT
autoload -Uz add-zsh-hook
_workbench_preexec() {
  emulate -L zsh
  builtin printf '\e]777;ST;%s;working\a' "$WORKBENCH_TERMINAL_ID"
  (( ${#1} > 0 && ${#1} <= 8192 )) || return 0
  # Only the shell's parsed command reaches this hook. TTY input at e.g. a
  # sudo/password prompt is handled inside the program and never captured.
  local encoded
  encoded=$(builtin printf %s "$1" | /usr/bin/base64) || return 0
  builtin printf '\e]777;WB;%s;%s\a' "$WORKBENCH_TERMINAL_ID" "${encoded//$'\n'/}"
}
add-zsh-hook preexec _workbench_preexec
_workbench_precmd() {
  builtin printf '\e]777;ST;%s;ready\a' "$WORKBENCH_TERMINAL_ID"
}
add-zsh-hook precmd _workbench_precmd

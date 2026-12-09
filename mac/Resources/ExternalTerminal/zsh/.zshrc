if [[ -n ${WORKBENCH_HAD_ZDOTDIR-} ]]; then
  export ZDOTDIR="$WORKBENCH_REAL_ZDOTDIR"
else
  unset ZDOTDIR
fi
[[ ! -r ${ZDOTDIR:-$HOME}/.zshrc ]] || source "${ZDOTDIR:-$HOME}/.zshrc"
unset WORKBENCH_REAL_ZDOTDIR WORKBENCH_HAD_ZDOTDIR WORKBENCH_SHELL_INIT
autoload -Uz add-zsh-hook
_workbench_preexec() {
  emulate -L zsh
  (( ${#1} > 0 && ${#1} <= 8192 )) || return 0
  # Only the shell's parsed command reaches this hook. TTY input at e.g. a
  # sudo/password prompt is handled inside the program and never captured.
  local encoded
  encoded=$(builtin printf %s "$1" | /usr/bin/base64) || return 0
  builtin printf '%s\n' "${encoded//$'\n'/}" >> "$WORKBENCH_HISTORY_FILE"
}
add-zsh-hook preexec _workbench_preexec

# Read the user's own startup files. Keep ZDOTDIR pointed here only until
# the interactive shell has loaded the command-history integration.
if [[ -n ${WORKBENCH_HAD_ZDOTDIR-} ]]; then
  export ZDOTDIR="$WORKBENCH_REAL_ZDOTDIR"
else
  unset ZDOTDIR
fi
[[ ! -r ${ZDOTDIR:-$HOME}/.zshenv ]] || source "${ZDOTDIR:-$HOME}/.zshenv"
WORKBENCH_REAL_ZDOTDIR=${ZDOTDIR:-$HOME}
WORKBENCH_HAD_ZDOTDIR=${ZDOTDIR+1}
export ZDOTDIR="$WORKBENCH_SHELL_INIT"

# amux's zsh integration: tells the terminal where each prompt and command
# starts and ends (OSC 133) and which folder the shell is in (OSC 7).
[[ -z "${_amux_integrated-}" ]] || builtin return 0
typeset -g _amux_integrated=1 _amux_ran=
builtin autoload -Uz add-zsh-hook

# Percent-encodes $1 into REPLY, byte by byte.
_amux_encode() {
  builtin emulate -L zsh
  builtin local LC_ALL=C c hex
  REPLY=
  builtin local i
  for (( i = 1; i <= ${#1}; i++ )); do
    c=${1[i]}
    case $c in
      [-._~/A-Za-z0-9]) REPLY+=$c ;;
      *) builtin printf -v hex '%%%02X' "'$c"; REPLY+=$hex ;;
    esac
  done
}

_amux_cwd() {
  _amux_encode "$PWD"
  builtin print -rn -- $'\e]7;file://'"${HOST}${REPLY}"$'\a'
}

# First among the precmd hooks, while $? is still the command's status.
_amux_precmd() {
  builtin local ret=$?
  if [[ -n $_amux_ran ]]; then
    builtin print -rn -- $'\e]133;D;'"$ret"$'\a'
    _amux_ran=
  fi
  _amux_cwd
}

# Last among the precmd hooks, after any theme has written its prompt:
# the prompt ends where the command line starts.
_amux_prompt_end() {
  [[ $PS1 == *$'\e]133;B\a'* ]] || PS1="$PS1"$'%{\e]133;B\a%}'
  # Stay first and last as hooks come and go.
  precmd_functions=(_amux_precmd ${precmd_functions:#_amux_(precmd|prompt_end)} _amux_prompt_end)
  # Zsh draws its whole prompt again after a resize, so the terminal clears
  # it from this mark down. What other hooks print stays above the mark: zsh
  # does not print that again.
  builtin print -rn -- $'\e]133;A;redraw=1\a'
}

_amux_preexec() {
  _amux_ran=1
  _amux_encode "$1"
  builtin print -rn -- $'\e]133;C;cmdline_url='"$REPLY"$'\a'
}

precmd_functions=(_amux_precmd $precmd_functions _amux_prompt_end)
add-zsh-hook preexec _amux_preexec

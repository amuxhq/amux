# amux starts bash with this as its rc file. Read what bash itself would
# have read (the login files for a login shell, else ~/.bashrc), then add
# amux's hooks: where each prompt and command starts and ends (OSC 133) and
# which folder the shell is in (OSC 7).
if [[ -n "${AMUX_BASH_LOGIN-}" ]]; then
  builtin unset AMUX_BASH_LOGIN
  [[ -r /etc/profile ]] && builtin source /etc/profile
  for _amux_file in ~/.bash_profile ~/.bash_login ~/.profile; do
    if [[ -r "$_amux_file" ]]; then
      builtin source "$_amux_file"
      break
    fi
  done
  builtin unset _amux_file
elif [[ -r ~/.bashrc ]]; then
  builtin source ~/.bashrc
fi

if [[ -z "${_amux_integrated-}" ]]; then
  _amux_integrated=1
  _amux_first=1

  # Percent-encodes $1 into REPLY, byte by byte.
  _amux_encode() {
    local LC_ALL=C s=$1 c hex i
    REPLY=
    for (( i = 0; i < ${#s}; i++ )); do
      c=${s:i:1}
      case $c in
        [-._~/A-Za-z0-9]) REPLY+=$c ;;
        *) builtin printf -v hex '%%%02X' "'$c"; REPLY+=$hex ;;
      esac
    done
  }

  # First in PROMPT_COMMAND, while $? is still the command's status.
  _amux_prompt_start() {
    local ret=$?
    [[ -n $_amux_first ]] || builtin printf '\e]133;D;%s\a' "$ret"
    _amux_first=
    # Bash draws only a prompt's last line again after a resize.
    builtin printf '\e]133;A;redraw=last\a'
    _amux_encode "$PWD"
    builtin printf '\e]7;file://%s%s\a' "${HOSTNAME-}" "$REPLY"
    # The person's own hooks read the status too.
    return "$ret"
  }

  # Last in PROMPT_COMMAND, after anything that rewrites the prompt.
  _amux_prompt_end() {
    [[ $PS1 == *'\[\e]133;B\a\]'* ]] || PS1="$PS1"'\[\e]133;B\a\]'
    # Of a command over several lines bash edits, and draws, the last.
    [[ $PS2 == *'\[\e]133;B\a\]'* ]] || PS2="$PS2"'\[\e]133;B\a\]'
  }

  # Expanded by PS0 as a command starts (bash 4.4 and later), in a
  # subshell: it prints the mark and the command line from history.
  _amux_command() {
    local line
    line=$(HISTTIMEFORMAT= builtin history 1)
    line=${line#*[0-9]  }
    _amux_encode "$line"
    builtin printf '\e]133;C;cmdline_url=%s\a' "$REPLY"
  }

  # One to a line: a person's own often ends in `;`. From bash 5.1 it may
  # be an array.
  _amux_hooks=(_amux_prompt_start "${PROMPT_COMMAND[@]}" _amux_prompt_end)
  builtin unset PROMPT_COMMAND
  builtin printf -v PROMPT_COMMAND '%s\n' "${_amux_hooks[@]}"
  builtin unset _amux_hooks
  if (( BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4) )); then
    PS0='$(_amux_command)'"${PS0-}"
  fi
fi

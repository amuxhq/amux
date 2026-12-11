# The shell a journey's terminals run, the same on every Mac: a short
# prompt, no history of anybody's, and the grey suggestion fish and
# zsh-autosuggestions draw after the cursor, which → accepts.
PROMPT='%F{green}%1~%f $ '
unset HISTFILE
setopt interactive_comments
suggestions=('git status --short' 'sh ./check.sh')

suggest() {
  local past
  POSTDISPLAY=
  region_highlight=()
  for past in $suggestions; do
    if [[ -n $BUFFER && $past == ${BUFFER}?* ]]; then
      POSTDISPLAY=${past#$BUFFER}
      region_highlight=("${#BUFFER} $(( ${#BUFFER} + ${#POSTDISPLAY} )) fg=8")
      break
    fi
  done
}
accept() {
  if [[ -n $POSTDISPLAY && $CURSOR == ${#BUFFER} ]]; then
    BUFFER+=$POSTDISPLAY
    CURSOR=${#BUFFER}
  else
    zle .forward-char
  fi
}
finish() { POSTDISPLAY= }
zle -N zle-line-pre-redraw suggest
zle -N zle-line-finish finish
zle -N accept
bindkey '^[[C' accept
bindkey '^[OC' accept

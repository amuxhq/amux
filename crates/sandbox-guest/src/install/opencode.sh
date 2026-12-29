#!/bin/sh
# Installs OpenCode for whoever runs this, and links it where every program
# looks.
set -eu
command -v opencode >/dev/null && exit 0
# Fetched first: a download that fails would be an empty script that works.
script=$(curl -fsSL https://opencode.ai/install)
printf '%s\n' "$script" | bash -s -- --no-modify-path >&2
test -x "$HOME/.opencode/bin/opencode"
ln -sf "$HOME/.opencode/bin/opencode" /usr/local/bin/opencode

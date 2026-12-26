#!/bin/sh
# Installs Claude Code for whoever runs this, and links it where every
# program looks.
set -eu
command -v claude >/dev/null && exit 0
# Fetched first: a download that fails would be an empty script that works.
script=$(curl -fsSL https://claude.ai/install.sh)
printf '%s\n' "$script" | bash >&2
test -x "$HOME/.local/bin/claude"
ln -sf "$HOME/.local/bin/claude" /usr/local/bin/claude

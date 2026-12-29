#!/bin/sh
# Installs Antigravity's command for whoever runs this, and links it where
# every program looks.
set -eu
command -v agy >/dev/null && exit 0
# Fetched first: a download that fails would be an empty script that works.
script=$(curl -fsSL https://antigravity.google/cli/install.sh)
printf '%s\n' "$script" | bash >&2
test -x "$HOME/.local/bin/agy"
ln -sf "$HOME/.local/bin/agy" /usr/local/bin/agy

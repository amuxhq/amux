#!/bin/sh
# Installs Grok for whoever runs this, and links it where every program looks.
set -eu
command -v grok >/dev/null && exit 0
# Fetched first: a download that fails would be an empty script that works.
script=$(curl -fsSL https://x.ai/cli/install.sh)
printf '%s\n' "$script" | bash >&2
test -x "$HOME/.grok/bin/grok"
ln -sf "$HOME/.grok/bin/grok" /usr/local/bin/grok

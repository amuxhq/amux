#!/bin/sh
# Installs Claude Code for whoever runs this, and links it where every
# program looks.
set -eu
command -v claude >/dev/null && exit 0
curl -fsSL https://claude.ai/install.sh | bash >&2
ln -sf "$HOME/.local/bin/claude" /usr/local/bin/claude

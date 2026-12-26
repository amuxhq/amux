#!/bin/sh
# Installs Codex's whole package. Its one-file download lacks
# codex-code-mode-host, without which newer models cannot run a command.
#
# In front of it goes a codex that will not sign in or out: either asks
# OpenAI to end the sign-in held here, which is the pass its person's own
# computer is using too. The address is for a Codex started another way.
set -eu
if ! [ -x /opt/codex/bin/codex ]; then
  new=$(mktemp -d /opt/codex.XXXXXX)
  trap 'rm -rf "$new"' EXIT
  curl -fsSL "https://github.com/openai/codex/releases/latest/download/codex-package-$(uname -m)-unknown-linux-musl.tar.gz" |
    tar xz -C "$new"
  chmod 755 "$new"
  test -x "$new/bin/codex-code-mode-host"
  rm -rf /opt/codex
  mv "$new" /opt/codex
fi
# A provider may have put its own back over ours at a wake, which is no reason
# to fetch the package again.
grep -qs /opt/codex/bin/codex /usr/local/bin/codex && exit 0
rm -f /usr/local/bin/codex
cat >/usr/local/bin/codex <<'END'
#!/bin/sh
case "${1-} ${2-}" in
"login status") ;;
"login "* | "logout "*)
  echo "codex: this sandbox uses the sign-in of your own devices. Sign in or out on one of those: here it could sign them out." >&2
  exit 1
  ;;
esac
export CODEX_REVOKE_TOKEN_URL_OVERRIDE=http://127.0.0.1:9/
exec /opt/codex/bin/codex "$@"
END
chmod 755 /usr/local/bin/codex

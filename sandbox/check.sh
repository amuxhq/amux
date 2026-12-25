#!/bin/bash
# Run inside the sandbox image: everything it promises is there, and what
# should be off is off.
set -euo pipefail
for tool in git gh git-lfs jq rg fd curl socat gcc clang cmake python3 pip3 uv node npm corepack \
  go cargo rustc cargo-clippy ruby bundle php composer java mvn docker psql mysqld redis-server sqlite3 sudo; do
  command -v "$tool" >/dev/null || { echo "missing: $tool"; exit 1; }
done
docker compose version >/dev/null; docker buildx version >/dev/null
for off in postgresql mysql redis-server; do
  [ "$(systemctl is-enabled $off 2>/dev/null || true)" = disabled ] || { echo "$off is on"; exit 1; }
done
[ "$(systemctl is-enabled docker)" = enabled ]
[ "$(stat -c %a:%U /usr/bin/sudo)" = 4755:root ]
[ "$(stat -c %U /home/user/.cargo)" = user ]
sudo -u user sudo -n true
sudo -u user cargo --version >/dev/null
[ ! -s /etc/machine-id ]
ls /boot/vmlinuz-*-generic >/dev/null
# Two kernels would leave which one boots to chance.
[ "$(ls -d /lib/modules/* | wc -l)" = 1 ]
echo "the image has what it should"

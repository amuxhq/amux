#!/bin/bash
# Makes the disk and the kernel that sandboxes on a Mac start from, which a Mac
# can't: the image for ARM, unpacked and fitted out as a computer does with its
# own. Run build.sh first, which checks what this unpacks. It needs Docker and
# `sudo` on ARM Linux, and 15 GB of room.
#
#   sandbox/disk.sh <folder>    leaves disk.zst and kernel.zst there
set -euo pipefail
mkdir -p "$1"
out=$(cd "$1" && pwd)
cd "$(dirname "$0")"
[ "$(uname -m)" = aarch64 ] || { echo "a Mac's sandboxes are ARM"; exit 1; }
# As for a computer's: a Mac's first sandbox waits for this download.
limit=$((2 * 1000 * 1000 * 1000))

work=$(mktemp -d -p "$out")
trap 'sudo rm -rf "$work"' EXIT
mkdir "$work/root"
docker buildx build --quiet --output type=tar,dest=- . \
  | sudo tar -x -p --same-owner --numeric-owner --xattrs --xattrs-include='*' -C "$work/root"
sudo machine/fit-out.sh "$work/root" mac
sudo cat "$work"/root/boot/vmlinuz-*-generic | gzip -dc > "$work/kernel"
# What a machine sees as its size. It takes only what is written.
sudo mkfs.ext4 -q -F -m 1 -L amux-root -d "$work/root" "$work/disk" 100G
sudo rm -rf "$work/root"
sudo e2fsck -fn "$work/disk"
for name in kernel disk; do
  zstd -q -f -9 -T0 --long=27 "$work/$name" -o "$out/$name.zst"
done
size=$(cat "$out/disk.zst" "$out/kernel.zst" | wc -c)
echo "the disk and kernel: $((size / 1000000)) MB compressed"
[ "$size" -le "$limit" ] || { echo "over the limit of $((limit / 1000000)) MB"; exit 1; }

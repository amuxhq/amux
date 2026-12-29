#!/bin/sh
# Adds to the sandbox image unpacked in ROOT what it needs as a machine of its
# own, and wouldn't use at a provider.
#
#   fit-out.sh ROOT link   for a Linux computer, which gives a machine a link
#   fit-out.sh ROOT mac    for a Mac, which opens every connection for it
set -eu
root=$1 network=$2
here=$(cd "$(dirname "$0")" && pwd)
units=etc/systemd/system

# What the image has at a path goes first: a link there would be followed out
# of it.
clear() { mkdir -p "$root/$(dirname "$1")"; rm -rf "${root:?}/$1"; }
put() { clear "$1"; cat > "$root/$1"; chmod "${2:-644}" "$root/$1"; }
link() { clear "$2"; ln -s "$1" "$root/$2"; }
start() { link "/usr/lib/systemd/system/$1" "$units/$2.wants/$1"; }

# Its own disk, and the one amux and the agents are on.
put etc/fstab <<'END'
/dev/vda / ext4 defaults,discard 0 1
LABEL=amux-tools /opt/amux ext4 ro,nofail 0 0
END
mkdir -p "$root/opt/amux"
for tool in amux claude codex; do
  link "/opt/amux/bin/$tool" "usr/local/bin/$tool"
done

put usr/local/lib/amux-run 755 < "$here/amux-run"
put "$units/amux-run.socket" < "$here/amux-run.socket"
put "$units/amux-run@.service" < "$here/amux-run@.service"
link "/$units/amux-run.socket" "$units/sockets.target.wants/amux-run.socket"
echo vmw_vsock_virtio_transport | put etc/modules-load.d/amux.conf

link ../run/systemd/resolve/stub-resolv.conf etc/resolv.conf
start systemd-resolved.service sysinit.target
case $network in
  link)
    # The kernel's command line says what the link is.
    start systemd-network-generator.service sysinit.target
    start systemd-networkd.service multi-user.target ;;
  mac)
    # Names are asked for at the address the Mac answers at.
    printf '[Resolve]\nDNS=10.213.0.1\n' | put etc/systemd/resolved.conf.d/amux.conf
    put "$units/amux-net.service" < "$here/amux-net.service"
    link "/$units/amux-net.service" "$units/multi-user.target.wants/amux-net.service" ;;
  *) echo "no such network: $network" >&2; exit 1 ;;
esac

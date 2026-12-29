#!/usr/bin/env python3
"""Builds the image sandboxes on a Mac start as, on a Mac, without Docker.

    build-image.py OUT --engine MAC_VM --amux AMUX_FOR_ARM_LINUX

A machine started from Ubuntu's own base system and kernel, all of it in
memory, makes the disk and runs `sandbox/install.sh` on it. OUT is then a
folder with `disk`, `kernel` and `amux`. MAC_VM is `crates/mac-vm`'s program, signed
to run machines.
"""

import argparse
import gzip
import hashlib
import json
import re
import shutil
import stat
import subprocess
import sys
import tarfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORK = ROOT / "target/sandbox-mac/image"
SERIES = "noble"
BASE = "https://cdimage.ubuntu.com/ubuntu-base/releases/24.04/release/"
PACKAGES = "http://ports.ubuntu.com/ubuntu-ports/"
# What the machine needs before it can reach any more, beside its kernel.
NEEDS = ["iproute2", "nftables", "kmod", "zstd"]
# What a sandbox sees its disk as. It takes only what is written.
DISK = 100 << 30
KERNEL = 128 << 20

BUILD = r"""#!/bin/bash
# In the machine that makes the disk, all of which is in memory.
fail() { echo "FAILED: $1"; sync; echo o > /proc/sysrq-trigger; sleep 9; }
trap 'fail "line $LINENO"' ERR
set -eE
export PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin HOME=/root DEBIAN_FRONTEND=noninteractive
mount -t proc proc /proc; mount -t sysfs sys /sys; mount -t devtmpfs dev /dev 2>/dev/null || true
ln -s /proc/self/fd /dev/fd; ln -s fd/0 /dev/stdin; ln -s fd/1 /dev/stdout; ln -s fd/2 /dev/stderr
mkdir -p /dev/pts /dev/shm; mount -t devpts devpts /dev/pts; mount -t tmpfs tmp /tmp
date -s "@$(cat /build/now)" >/dev/null
echo "STEP getting the first packages in"
dpkg --force-depends --force-confnew -i /build/debs/*.deb >/tmp/dpkg.log 2>&1 || { tail -5 /tmp/dpkg.log; false; }
depmod -a
ip link set lo up
/build/amux internal network > /tmp/net.log 2>&1 &
for i in $(seq 100); do nft list table ip amux >/dev/null 2>&1 && break; sleep 0.1; done
nft list table ip amux >/dev/null || { cat /tmp/net.log; false; }

echo "STEP making the disk"
mkfs.ext4 -q -F -m 1 -L amux-root /dev/vda
mkdir /disk; mount -o discard /dev/vda /disk
tar -xpf /build/base.tar -C /disk
for each in proc sys dev; do mount --rbind /$each /disk/$each; done
mount -t tmpfs run /disk/run
echo 'nameserver 10.213.0.1' > /disk/etc/resolv.conf
cp /build/install.sh /build/check.sh /disk/tmp/

echo "STEP installing"
KERNEL=linux-image-virtual chroot /disk bash /tmp/install.sh > /tmp/install.log 2>&1 || { tail -40 /tmp/install.log; false; }
: > /disk/etc/machine-id; rm -f /disk/var/lib/dbus/machine-id
sh /build/machine/fit-out.sh /disk mac
echo "STEP checking"
chroot /disk bash /tmp/check.sh
rm -f /disk/tmp/*.sh /disk/tmp/got
gzip -dc /disk/boot/vmlinuz-*-generic > /tmp/kernel
printf '%-16s' "$(stat -c %s /tmp/kernel)" | cat - /tmp/kernel > /dev/vdb
df -h /disk | tail -1
umount -R /disk/run /disk/proc /disk/sys /disk/dev 2>/dev/null || true
fuser -km /disk 2>/dev/null || true
umount /disk || umount -l /disk
e2fsck -fp /dev/vda > /dev/null || [ $? -le 1 ]
sync
echo "DONE"
echo o > /proc/sysrq-trigger; sleep 9
"""


def curl(url: str, to: Path) -> Path:
    new = to.with_name(to.name + ".new")
    subprocess.run(["curl", "-fsSL", "--retry", "3", "-o", new, url], check=True)
    new.rename(to)
    return to


def checked(url: str, digest: str) -> Path:
    path = WORK / url.rsplit("/", 1)[1]
    if not path.exists():
        curl(url, path)
    if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
        path.unlink()
        sys.exit(f"{url} is not what it should be")
    return path


def stanzas(text: str):
    for block in text.split("\n\n"):
        fields = re.findall(r"^([A-Za-z0-9-]+): (.*)$", block, re.M)
        if fields:
            yield dict(fields)


def packages() -> dict:
    """Every package of Ubuntu's for ARM, the newest of each."""
    known = {}
    for suite in [SERIES, f"{SERIES}-updates", f"{SERIES}-security"]:
        url = f"{PACKAGES}dists/{suite}/main/binary-arm64/Packages.gz"
        index = gzip.decompress(curl(url, WORK / f"{suite}.gz").read_bytes()).decode()
        for one in stanzas(index):
            known[one["Package"]] = one
    return known


def with_needs(names: list, known: dict, has: set) -> list:
    """These packages and all they need that isn't there."""
    found, look = [], list(names)
    while look:
        name = look.pop()
        if name in has or name not in known:
            continue
        has.add(name)
        found.append(name)
        for need in known[name].get("Depends", "").split(","):
            first = re.match(r"\s*([a-z0-9.+-]+)", need)
            if first:
                look.append(first[1])
    return found


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    parser.add_argument("--engine", type=Path, required=True)
    parser.add_argument("--amux", type=Path, required=True)
    asked = parser.parse_args()
    WORK.mkdir(parents=True, exist_ok=True)

    sums = curl(BASE + "SHA256SUMS", WORK / "SHA256SUMS").read_text()
    digest, name = re.findall(r"([0-9a-f]{64}) \*(\S+-base-arm64\.tar\.gz)", sums)[-1]
    base = checked(BASE + name, digest)
    known = packages()
    with tarfile.open(base) as system:
        status = system.extractfile("var/lib/dpkg/status").read().decode()
    has = {one["Package"] for one in stanzas(status)}
    kernel = re.search(r"linux-image-\S+-generic", known["linux-image-virtual"]["Depends"])[0]
    names = [*with_needs(NEEDS, known, has), kernel, kernel.replace("image", "modules", 1)]
    debs = [checked(PACKAGES + known[one]["Filename"], known[one]["SHA256"]) for one in names]

    folder = asked.out.resolve().with_suffix(".new")
    shutil.rmtree(folder, ignore_errors=True)
    build = folder / "root/build"
    (build / "debs").mkdir(parents=True)
    for deb in debs:
        # The kernel's own package wants a boot loader: only its kernel is
        # used, from here.
        if deb.name.startswith("linux-image"):
            subprocess.run(["bsdtar", "-xf", deb, "-C", folder, "data.tar*"], check=True)
            subprocess.run(["bsdtar", "-xf", *folder.glob("data.tar*"), "-C", folder, "./boot"], check=True)
        else:
            shutil.copy(deb, build / "debs")
    packed = next((folder / "boot").glob("vmlinuz-*")).read_bytes()
    (folder / "first-kernel").write_bytes(gzip.decompress(packed))
    (build / "base.tar").write_bytes(gzip.decompress(base.read_bytes()))
    shutil.copy(asked.amux, build / "amux")
    for script in ["install.sh", "check.sh"]:
        shutil.copy(ROOT / "sandbox" / script, build)
    shutil.copytree(ROOT / "sandbox/machine", build / "machine")
    now = subprocess.run(["date", "+%s"], capture_output=True, text=True, check=True).stdout
    (build / "now").write_text(now)
    start = folder / "root/init"
    start.write_text(BUILD)
    start.chmod(start.stat().st_mode | stat.S_IXUSR)

    with open(folder / "first-files", "wb") as first:
        archive = ["bsdtar", "--format=newc", "-cf", "-"]
        subprocess.run([*archive, f"@{base}"], stdout=first, check=True)
        own = [*archive, "--uid", "0", "--gid", "0", "-C", folder / "root", "."]
        subprocess.run(own, stdout=first, check=True)
    for name, size in [("disk", DISK), ("kernel-disk", KERNEL)]:
        with open(folder / name, "wb") as empty:
            empty.truncate(size)
    machine = {
        "processors": 8,
        "memory_mib": 6144,
        "kernel": "first-kernel",
        "arguments": "console=hvc0 quiet panic=1",
        "first_files": "first-files",
        "drives": [
            {"file": "disk", "is_read_only": False},
            {"file": "kernel-disk", "is_read_only": False},
        ],
    }
    (folder / "machine.json").write_text(json.dumps(machine))
    subprocess.run([asked.engine.resolve(), folder], check=True, timeout=3600)
    said = (folder / "console").read_text(errors="replace")
    print(said[-3000:])
    if "\nDONE" not in said.replace("\r", ""):
        sys.exit("the image was not made")
    made = (folder / "kernel-disk").read_bytes()
    (folder / "kernel").write_bytes(made[16 : 16 + int(made[:16])])
    for name in ["first-kernel", "first-files", "kernel-disk", "machine.json", "console", "pid", "api", "vsock"]:
        (folder / name).unlink()
    for path in [folder / "root", folder / "boot", *folder.glob("data.tar*")]:
        shutil.rmtree(path) if path.is_dir() else path.unlink()
    shutil.copy(asked.amux, folder / "amux")
    shutil.rmtree(asked.out, ignore_errors=True)
    folder.rename(asked.out)
    size = (asked.out / "disk").stat().st_blocks * 512
    print(f"{asked.out}: a disk of {size / 1e9:.1f} GB, and its kernel")


main()

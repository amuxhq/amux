#!/usr/bin/env python3
"""Builds amux for ARM Linux on a Mac: what runs inside its sandboxes.

    build-amux.py OUT

Zig is the C compiler and the linker, with the C library of an old enough
Linux. Buck2 has no tools for ARM Linux yet; once it has, this goes.
"""

import hashlib
import os
import runpy
import stat
import subprocess
import sys
import tarfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WORK = ROOT / "target/sandbox-mac"
TARGET = "aarch64-unknown-linux-gnu"
ZIG_TARGET = "aarch64-linux-gnu.2.31"

COMPILER = """#!/bin/sh
# cc-rs and rustc name the target their way, and ask for what Zig has itself.
# The Cortex-A53 has a fault that linkers can work around. No Mac has one.
for arg do
  shift
  case "$arg" in
    -lgcc_s) set -- "$@" -lunwind ;;
    --target=*|-lgcc|-lgcc_eh|-Wl,-Bdynamic|-Wl,--fix-cortex-a53-843419|-Wl,--no-undefined-version) ;;
    *) set -- "$@" "$arg" ;;
  esac
done
exec "{zig}" {tool} "$@"
"""


def fetched(pin: dict, name: str) -> Path:
    """The unpacked archive a pin names, checked."""
    folder = WORK / f"{name}-{pin['sha256'][:12]}"
    if folder.exists():
        return folder / pin["strip_prefix"]
    archive = WORK / f"{name}.download"
    subprocess.run(["curl", "-fsSL", "--retry", "3", "-o", archive, pin["url"]], check=True)
    got = hashlib.sha256(archive.read_bytes()).hexdigest()
    if got != pin["sha256"]:
        sys.exit(f"{pin['url']} is not what it should be")
    new = folder.with_suffix(".new")
    with tarfile.open(archive) as all_of_it:
        all_of_it.extractall(new, filter="tar")
    archive.unlink()
    new.rename(folder)
    return folder / pin["strip_prefix"]


def main() -> None:
    out = Path(sys.argv[1]).resolve()
    WORK.mkdir(parents=True, exist_ok=True)
    pins = runpy.run_path(str(ROOT / "third-party/ghostty/pins.bzl"))["PINS"]
    zig = fetched(pins["zig"]["aarch64-macos"], "zig")
    terminal = WORK / f"terminal-{pins['version']}/libghostty-vt.a"
    terminal.parent.mkdir(exist_ok=True)
    if not terminal.exists():
        source, deps = fetched(pins["source"], "ghostty"), fetched(pins["deps"], "ghostty-deps")
        build = ROOT / "third-party/ghostty/build.sh"
        subprocess.run(["/bin/sh", build, zig, source, deps, ZIG_TARGET, terminal], check=True)
    tools = {"cc": f"cc -target {ZIG_TARGET}", "cxx": f"c++ -target {ZIG_TARGET}", "ar": "ar"}
    for name, tool in tools.items():
        path = WORK / name
        path.write_text(COMPILER.format(zig=zig / "zig", tool=tool))
        path.chmod(path.stat().st_mode | stat.S_IXUSR)
    name = TARGET.replace("-", "_")
    env = {
        **os.environ,
        "AMUX_GHOSTTY_VT_LIB": str(terminal),
        f"CC_{name}": str(WORK / "cc"),
        f"CXX_{name}": str(WORK / "cxx"),
        f"AR_{name}": str(WORK / "ar"),
        f"CARGO_TARGET_{name.upper()}_LINKER": str(WORK / "cc"),
        "CARGO_TARGET_DIR": str(WORK / "target"),
        # Good enough to try things with, in a fraction of the time.
        "CARGO_PROFILE_RELEASE_LTO": "off",
        "CARGO_PROFILE_RELEASE_CODEGEN_UNITS": "16",
        "CARGO_PROFILE_RELEASE_OPT_LEVEL": "2",
        "CARGO_PROFILE_RELEASE_STRIP": "symbols",
    }
    command = ["cargo", "build", "--locked", "--release", "--target", TARGET]
    subprocess.run([*command, "-p", "amux", "--bin", "amux"], cwd=ROOT, env=env, check=True)
    built = WORK / "target" / TARGET / "release/amux"
    new = out.with_suffix(".new")
    new.write_bytes(built.read_bytes())
    new.chmod(0o755)
    new.rename(out)
    print(f"{out}: {out.stat().st_size // 1_000_000} MB")


main()

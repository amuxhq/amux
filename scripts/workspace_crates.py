"""The workspace's crates as build/crates.bzl lists them, for the scripts
that run Cargo over the whole workspace.

`just buckify` writes that file from the manifests and `just parity` holds
it to them, so it is the one list of the crates and what each depends on.
"""

from __future__ import annotations

import json
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CRATES_BZL = ROOT / "build/crates.bzl"
# The terminal client is not built for Windows (crates/tui/BUCK): it uses
# Unix terminal and signal APIs throughout.
TERMINAL = "tui"


def crates(path: Path = CRATES_BZL) -> dict:
    """build/crates.bzl's CRATES: each crate's dependencies, by name."""
    return json.loads(path.read_text().split("CRATES = ", 1)[1])


def unix_only(table: dict) -> set[str]:
    """The crates that cannot build for Windows: the terminal client and
    every crate that depends on one of them on every platform, as a tool
    built on it alone does. A crate that takes it only under a Unix `cfg`
    (amux, testnet) builds without it."""
    left_out = {TERMINAL}
    grew = True
    while grew:
        grew = False
        for name, crate in table.items():
            needs = crate.get("deps", []) + crate.get("dev", [])
            if name not in left_out and any(dep.removeprefix("//crates/").split(":")[0] in left_out
                                            for dep in needs if dep.startswith("//crates/")):
                left_out.add(name)
                grew = True
    return left_out


def excluded_here() -> list[str]:
    """Cargo's `--exclude` options for a `--workspace` run on this machine:
    the Unix-only crates on Windows, none elsewhere."""
    if os.name != "nt":
        return []
    return [option for name in sorted(unix_only(crates())) for option in ("--exclude", name)]

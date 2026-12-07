#!/usr/bin/env python3
"""Type-check every Windows-compatible workspace crate and test (`[check]` only).

Runs in `<windows>-testing-dev` on a Linux worker without codegen or linking,
using Buck2's default `deferred` materialization mode so it executes
concurrently with `just test` and `just lint` inside `just premerge` without
triggering a `--materializations none` daemon state-sync barrier.

CI's Windows job still calls `just check-windows` to link the test binaries.

    check_windows.py [--target-platforms PLAT] [buck2 build args...]
"""

import os
import platform
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
BUCK2 = (["sh"] if os.name == "nt" else []) + [str(ROOT / "scripts/buck2")]


def default_windows_platform() -> str:
    if os.name == "nt":
        override = os.environ.get("AMUX_WINDOWS_PLATFORM")
        if override:
            host = override
        else:
            host = "windows-arm64" if platform.machine().lower() in ("arm64", "aarch64") else "windows"
    else:
        host = os.environ.get("AMUX_WINDOWS_PLATFORM", "windows")
    return f"root//build/platforms:{host}-testing-dev"


def has_target_platforms(args: list[str]) -> bool:
    return any(a == "--target-platforms" or a.startswith("--target-platforms=") for a in args)


def main(argv: list[str] | None = None) -> int:
    build_args = list(sys.argv[1:] if argv is None else argv)
    if not has_target_platforms(build_args):
        build_args = ["--target-platforms", default_windows_platform(), *build_args]

    targets = subprocess.check_output(
        [*BUCK2, "uquery", "kind('^rust_(library|binary)$', //crates/...)"],
        cwd=ROOT,
        text=True,
        stderr=subprocess.DEVNULL,
    ).split()
    if not targets:
        print("check-windows-types: no Rust targets matched //crates/...")
        return 0

    return subprocess.run(
        [
            *BUCK2,
            "build",
            "--keep-going",
            "--skip-incompatible-targets",
            *build_args,
            *[f"{t}[check]" for t in targets],
        ],
        cwd=ROOT,
    ).returncode


if __name__ == "__main__":
    sys.exit(main())

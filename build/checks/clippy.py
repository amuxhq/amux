#!/usr/bin/env python3
"""Run clippy over the workspace's own crates, failing on any finding.

What `cargo clippy --workspace --all-targets -- -D warnings` does under
Cargo: every library, binary and test binary under crates/ (or under the
target patterns given) is checked (each target's `[clippy.txt]` subtarget,
with the toolchain's clippy.toml and denied lints), and any warning fails
the run. Third-party crates are not checked.

Defaults to `<host>-testing-dev` so clippy shares compiled dependency rmetas
with `just test` and `just build` instead of compiling the workspace twice
(`shipping-dev` + `testing-dev`) during `just premerge`. Pass
`--target-platforms ...` explicitly to lint another configuration.

    clippy.py [--target-platforms PLAT] [//crates/foo: ...] [buck2 build args...]
"""

import os
import platform
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# scripts/buck2 is a shell script, which Windows can't start itself.
BUCK2 = (["sh"] if os.name == "nt" else []) + [str(ROOT / "scripts/buck2")]


def default_testing_platform() -> str:
    if sys.platform == "darwin":
        host = "macos"
    elif os.name == "nt":
        override = os.environ.get("AMUX_WINDOWS_PLATFORM")
        if override:
            host = override
        else:
            host = "windows-arm64" if platform.machine().lower() in ("arm64", "aarch64") else "windows"
    else:
        host = "linux"
    return f"root//build/platforms:{host}-testing-dev"


_VALUE_FLAGS = {
    "--target-platforms",
    "--target-universe",
    "-c",
    "--config",
    "--config-file",
    "--flagfile",
    "--isolation-dir",
    "--out",
    "-m",
    "--modifier",
}


def split_args(argv: list[str]) -> tuple[list[str], list[str]]:
    """Separate Buck2 target patterns (`//...`) from buck2 build flags."""
    patterns: list[str] = []
    build_args: list[str] = []
    i = 0
    while i < len(argv):
        arg = argv[i]
        if arg == "--targets":
            i += 1
            while i < len(argv) and not argv[i].startswith("-"):
                patterns.append(argv[i])
                i += 1
            continue
        if arg in _VALUE_FLAGS and i + 1 < len(argv):
            build_args.append(arg)
            build_args.append(argv[i + 1])
            i += 2
            continue
        if arg.startswith("//") or arg.startswith("root//"):
            patterns.append(arg)
        else:
            build_args.append(arg)
        i += 1
    return patterns or ["//crates/..."], build_args


def has_target_platforms(args: list[str]) -> bool:
    return any(a == "--target-platforms" or a.startswith("--target-platforms=") for a in args)


def main(argv: list[str] | None = None) -> int:
    patterns, build_args = split_args(sys.argv[1:] if argv is None else argv)
    if not has_target_platforms(build_args):
        build_args = ["--target-platforms", default_testing_platform(), *build_args]

    if len(patterns) == 1:
        query_expr = f"kind('^rust_(library|binary)$', {patterns[0]})"
    else:
        query_expr = f"kind('^rust_(library|binary)$', set({' '.join(patterns)}))"

    targets = subprocess.check_output(
        [*BUCK2, "uquery", query_expr],
        cwd=ROOT,
        text=True,
        stderr=subprocess.DEVNULL,
    ).split()
    if not targets:
        print(f"clippy: no Rust targets matched {' '.join(patterns)}")
        return 0
    built = subprocess.run(
        # A denied lint fails its target's clippy action
        # (build/toolchains/bootstrap-guard.py), so every target is built
        # whatever fails, to report them all.
        [*BUCK2, "build", "--keep-going", "--skip-incompatible-targets", *build_args, "--show-full-output", *[t + "[clippy.txt]" for t in targets]],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    if built.returncode != 0:
        sys.stderr.write(built.stderr)
        return built.returncode
    findings = 0
    for line in built.stdout.splitlines():
        _, _, path = line.partition(" ")
        text = Path(path).read_text() if path else ""
        if text.strip():
            findings += 1
            print(text.rstrip())
    if findings:
        print(f"\nclippy: findings in {findings} of {len(targets)} targets")
        return 1
    print(f"clippy: {len(targets)} targets clean")
    return 0


if __name__ == "__main__":
    sys.exit(main())

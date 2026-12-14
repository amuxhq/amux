#!/usr/bin/env python3
"""Fast inner-loop verification for changed Rust crates and scripts (`just fast`).

Inspects changed files (`git diff --name-only <base>...HEAD` plus unstaged and
untracked edits), maps touched `crates/<name>/...` paths to their Buck2
packages and touched `scripts/...` paths to `//:script-tests-*`, and runs ONLY
those unit tests (plus integration tests with `--integration`) and Clippy in
`<host>-testing-dev` — skipping Windows cross-builds, Apple Swift compiles,
and whole-workspace integration tails.

    fast.py [--base REF] [--integration] [--no-lint] [--dry-run] [CRATE_OR_TARGET...]

With `--typecheck PLATFORM` it only type-checks those crates and their test
code, without linking or running anything (`just typecheck`).
"""

from __future__ import annotations

import argparse
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BUCK2 = (["sh"] if os.name == "nt" else []) + [str(ROOT / "scripts/buck2")]
PY = [sys.executable] if os.name == "nt" else [str(ROOT / "scripts/py")]


def parse_porcelain_z(raw: bytes) -> list[str]:
    """Parse `git status --porcelain=v1 -z -uall`, keeping both sides of renames."""
    entries = raw.split(b"\0")
    paths: list[str] = []
    i = 0
    while i < len(entries):
        entry = entries[i]
        i += 1
        if len(entry) < 4:
            continue
        status_xy = entry[:2].decode("utf-8", errors="replace")
        path = entry[3:].decode("utf-8", errors="surrogateescape")
        if path:
            paths.append(path)
        # In porcelain v1 -z, renames/copies (`R` or `C` in X or Y) emit the
        # original path as the immediately following NUL-terminated entry.
        if ("R" in status_xy or "C" in status_xy) and i < len(entries):
            orig = entries[i].decode("utf-8", errors="surrogateescape")
            i += 1
            if orig:
                paths.append(orig)
    return paths


def changed_files(root: Path, base: str) -> list[str]:
    """Return workspace-relative paths changed vs `base` or dirty in the tree."""
    paths: set[str] = set()
    # `--no-renames` emits both old and new paths for cross-crate moves; `-z`
    # disables C-style quoting of non-ASCII or space-containing filenames.
    diff = subprocess.run(
        ["git", "diff", "--name-only", "-z", "--no-renames", f"{base}...HEAD"],
        cwd=root,
        capture_output=True,
    )
    if diff.returncode != 0:
        err = diff.stderr.decode("utf-8", errors="replace").strip()
        raise SystemExit(f"fast: git diff against {base!r} failed: {err or f'exit {diff.returncode}'}")
    for entry in diff.stdout.split(b"\0"):
        if entry:
            paths.add(entry.decode("utf-8", errors="surrogateescape"))

    status = subprocess.run(
        ["git", "status", "--porcelain=v1", "-z", "-uall"],
        cwd=root,
        capture_output=True,
    )
    if status.returncode != 0:
        err = status.stderr.decode("utf-8", errors="replace").strip()
        raise SystemExit(f"fast: git status failed: {err or f'exit {status.returncode}'}")
    paths.update(parse_porcelain_z(status.stdout))
    return sorted(paths)


def affected_crates(paths: list[str], root: Path) -> list[str]:
    """Map changed file paths to existing `crates/<name>` names."""
    crates: set[str] = set()
    for p in paths:
        parts = Path(p).parts
        if len(parts) >= 2 and parts[0] == "crates":
            crate = parts[1]
            if (root / "crates" / crate / "BUCK").exists():
                crates.add(crate)
    return sorted(crates)


def affected_script_tests(paths: list[str], root: Path) -> list[str]:
    """Map changed `scripts/...` paths to matching `//:script-tests-<stem>` targets."""
    tests_dir = root / "scripts" / "tests"
    if not tests_dir.is_dir():
        return []
    available = {
        p.name.removesuffix("_test.py")
        for p in tests_dir.glob("*_test.py")
        if p.is_file()
    }
    if not available:
        return []
    matched: set[str] = set()
    unmapped_script = False
    for raw in paths:
        parts = Path(raw).parts
        if len(parts) < 2 or parts[0] != "scripts":
            continue
        if len(parts) >= 3 and parts[1] == "tests" and parts[-1].endswith("_test.py"):
            stem = parts[-1].removesuffix("_test.py")
            if stem in available:
                matched.add(stem)
                continue
        stem = Path(parts[-1]).stem.replace("-", "_")
        if stem in available:
            matched.add(stem)
        else:
            unmapped_script = True
    if unmapped_script and not matched:
        matched = available
    return [f"//:script-tests-{stem}" for stem in sorted(matched)]


def normalize_packages(args: list[str], root: Path) -> list[str]:
    """Normalize explicit crate names or Buck2 patterns into `//crates/<c>:`."""
    pkgs: list[str] = []
    for item in args:
        if item.startswith("//") or item.startswith("root//"):
            pkgs.append(item)
        else:
            name = item.removeprefix("crates/").strip("/")
            if not (root / "crates" / name / "BUCK").exists():
                raise SystemExit(f"fast: unknown crate {item!r} (no crates/{name}/BUCK)")
            pkgs.append(f"//crates/{name}:")
    return pkgs


def test_targets(packages: list[str], root: Path, *, include_integration: bool = False) -> list[str]:
    """Query Buck2 for test targets in `packages` (unit only unless `include_integration`)."""
    if not packages:
        return []
    if len(packages) == 1:
        expr = f"kind('^_amux_test$', {packages[0]})"
    else:
        expr = f"kind('^_amux_test$', set({' '.join(packages)}))"
    out = subprocess.check_output(
        [*BUCK2, "uquery", expr],
        cwd=root,
        text=True,
        stderr=subprocess.DEVNULL,
    ).split()
    if include_integration:
        return out
    return [t for t in out if t.endswith(":unit") or t.endswith("-unit")]


def typecheck_command(packages: list[str], platform: str, root: Path) -> list[str]:
    """The build of the `[check]` output of every library, binary and test binary in `packages`."""
    targets = subprocess.check_output(
        [*BUCK2, "uquery", f"kind('^rust_(library|binary)$', set({' '.join(packages)}))"],
        cwd=root,
        text=True,
        stderr=subprocess.DEVNULL,
    ).split()
    return [
        *BUCK2,
        "build",
        "--target-platforms",
        platform,
        "--skip-incompatible-targets",
        *[f"{t}[check]" for t in targets],
    ]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Run fast Buck2 unit tests + clippy on changed crates and scripts")
    parser.add_argument("--base", default="origin/main", help="git ref to diff HEAD against (default: origin/main)")
    parser.add_argument("--integration", action="store_true", help="include integration test targets of changed crates")
    parser.add_argument("--no-lint", action="store_true", help="skip clippy")
    parser.add_argument("--typecheck", metavar="PLATFORM", help="only type-check, for this Buck2 target platform")
    parser.add_argument("--dry-run", action="store_true", help="print commands without executing them")
    parser.add_argument("crates", nargs="*", help="optional crate names or Buck2 patterns (default: changed vs --base)")
    args = parser.parse_args(argv)

    script_targets: list[str] = []
    if args.crates:
        packages = normalize_packages(args.crates, ROOT)
    else:
        changed = changed_files(ROOT, args.base)
        crates = affected_crates(changed, ROOT)
        packages = [f"//crates/{c}:" for c in crates]
        script_targets = affected_script_tests(changed, ROOT)

    if args.typecheck:
        if not packages:
            print(f"typecheck: no changed Rust crates vs {args.base}")
            return 0
        print(f"typecheck: packages = {' '.join(packages)}", flush=True)
        command = typecheck_command(packages, args.typecheck, ROOT)
        if args.dry_run:
            print(f"typecheck (dry-run): {' '.join(command)}")
            return 0
        return subprocess.run(command, cwd=ROOT).returncode

    if not packages and not script_targets:
        print(f"fast: no changed Rust crates or scripts vs {args.base}")
        return 0

    if packages:
        print(f"fast: packages = {' '.join(packages)}", flush=True)
    if script_targets:
        print(f"fast: script tests = {' '.join(script_targets)}", flush=True)

    targets = test_targets(packages, ROOT, include_integration=args.integration) + script_targets
    if args.dry_run:
        if targets:
            print(f"fast (dry-run): buck2 test {' '.join(targets)}")
        if packages and not args.no_lint:
            print(f"fast (dry-run): clippy.py --targets {' '.join(packages)}")
        return 0

    if script_targets:
        rc = subprocess.run([*PY, str(ROOT / "build/checks/inputs.py"), *script_targets], cwd=ROOT).returncode
        if rc != 0:
            return rc

    if targets:
        test_cmd = [
            *BUCK2,
            "test",
            *targets,
            "--exclude",
            "live",
            "--exclude",
            "nightly",
            "--exclude",
            "release",
            "--exclude",
            "unsharded",
            "--skip-incompatible-targets",
            "--",
            "--timeout",
            "600",
        ]
        rc = subprocess.run(test_cmd, cwd=ROOT).returncode
        if rc != 0:
            return rc
    else:
        print("fast: no matching test targets in changed packages", flush=True)

    if packages and not args.no_lint:
        lint_cmd = [*PY, str(ROOT / "build/checks/clippy.py"), "--targets", *packages]
        rc = subprocess.run(lint_cmd, cwd=ROOT).returncode
        if rc != 0:
            return rc

    return 0


if __name__ == "__main__":
    sys.exit(main())

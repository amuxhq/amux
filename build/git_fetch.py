"""Remote-executable git fetch for third-party Rust dependencies.

Replaces the prelude's `git_fetch` (which is hardcoded `local_only = True` and
ships with mode 0755, shifting its action digest on Windows NTFS where `+x` is
not preserved). Kept non-executable (0644) and invoked via `python3` so Linux,
macOS, and Windows compute byte-identical RE action digests.
"""

from __future__ import annotations

import argparse
import shutil
import subprocess
import sys
import time
from pathlib import Path

MAX_RETRIES = 5


def find_git() -> str:
    found = shutil.which("git")
    if found:
        return found
    for path in ("/usr/bin/git", "/usr/local/bin/git"):
        if Path(path).is_file():
            return path
    return "git"


def run(cmd: list[str], *, check: bool, retries: int = MAX_RETRIES) -> str:
    try:
        proc = subprocess.run(
            cmd,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            encoding="utf-8",
            check=check,
        )
    except OSError as exc:
        print(exc, file=sys.stderr)
        sys.exit(1)
    except subprocess.CalledProcessError as exc:
        print(exc.stderr, file=sys.stderr)
        if "The requested URL returned error: 429" in exc.stderr and retries > 0:
            time.sleep(2 ** (MAX_RETRIES - retries))
            return run(cmd, check=check, retries=retries - 1)
        sys.exit(exc.returncode)
    return proc.stdout


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--git-dir", type=Path, required=True)
    parser.add_argument("--work-tree", type=Path, required=True)
    parser.add_argument("--repo", required=True)
    parser.add_argument("--rev", required=True)
    args = parser.parse_args()

    args.work_tree.mkdir(parents=True, exist_ok=True)
    git = [find_git(), f"--git-dir={args.git_dir}", f"--work-tree={args.work_tree}"]

    run([*git, "init"], check=True)
    run([*git, "config", "core.autocrlf", "false"], check=False)
    run([*git, "remote", "remove", "origin"], check=False)
    run([*git, "remote", "add", "origin", args.repo], check=True)
    run([*git, "fetch", "--depth=1", "origin", args.rev], check=True)

    fetched = run([*git, "rev-parse", "FETCH_HEAD"], check=True).strip()
    if fetched != args.rev:
        raise RuntimeError(f"fetched the wrong commit: expected {args.rev}, got {fetched}")

    run([*git, "checkout", "FETCH_HEAD"], check=True)


if __name__ == "__main__":
    main()

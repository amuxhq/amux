#!/usr/bin/env python3
"""Fail when a state-machine core's source could block, wait or share state.

The daemon, relay, agent process and supervisor, and each link's path
machine, decide everything in one
`step` over typed inputs and outputs; sockets, timers, codecs and the async
runtime belong to the drivers around them. This check holds the sources to
that: no core's source, comments aside, names `Mutex` or `RwLock`, calls
`spawn`, or writes `async` or `.await`. That no core links the async
runtime at all is the dependency policy's rule
(scripts/check-dependency-policy.py).

    cores-check.py

Which crates are cores is the dependency policy's: the crates it holds to
a core's dependencies, and the ring the cores record their inputs in, which
is held to the same rule. It runs as a Buck2 test over every crate's Rust
files (the root BUCK file).
"""

from __future__ import annotations

import importlib.util
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]


def policy():
    spec = importlib.util.spec_from_file_location("dependency_policy", ROOT / "scripts/check-dependency-policy.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


CORES = policy().RUNTIME_FREE
FORBIDDEN = [
    (re.compile(r"\bMutex\b"), "a Mutex"),
    (re.compile(r"\bRwLock\b"), "an RwLock"),
    (re.compile(r"\bspawn\b"), "a spawn"),
    (re.compile(r"\basync\b"), "async"),
    (re.compile(r"\.await\b"), "an await"),
]
COMMENT = re.compile(r"//.*$")


def forbidden_in_source(core: str) -> list[str]:
    found = []
    for path in sorted((ROOT / "crates" / core).rglob("*.rs")):
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            code = COMMENT.sub("", line)
            for pattern, what in FORBIDDEN:
                if pattern.search(code):
                    found.append(f"{path.relative_to(ROOT)}:{number}: {what}: {line.strip()}")
    return found


def main() -> int:
    failures = []
    for core in CORES:
        if not (ROOT / "crates" / core / "src").exists():
            failures.append(f"{core}: no such crate")
            continue
        failures.extend(f"{core}: {finding}" for finding in forbidden_in_source(core))
    if failures:
        print("cores check failed:", file=sys.stderr)
        for failure in failures:
            print(f"  - {failure}", file=sys.stderr)
        return 1
    print(f"cores check passed: {', '.join(CORES)} carry no lock, spawn or await")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

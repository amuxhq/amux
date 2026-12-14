#!/usr/bin/env python3
"""Fail when a state-machine core's source could block, wait or share state.

The daemon, relay, agent process, terminal and supervisor, and each link's
path machine, decide everything in one `step` over typed inputs and outputs;
sockets, timers, codecs and the async runtime belong to the drivers around
them. This check holds the sources to that: no core's source (comments and
string/char literals aside) names `Mutex` or `RwLock`, calls `spawn`, or
writes `async` or `.await`. That no core links the async runtime at all is
the dependency policy's rule (scripts/check-dependency-policy.py).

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


def _scan_char_literal(text: str, start: int) -> int | None:
    n = len(text)
    if start + 2 >= n or text[start] != "'":
        return None
    nxt = text[start + 1]
    if nxt in ("\n", "'"):
        return None
    if nxt == "\\":
        j = start + 2
        if j >= n:
            return None
        esc = text[j]
        if esc == "u" and j + 1 < n and text[j + 1] == "{":
            close = text.find("}", j + 2)
            return close + 2 if close != -1 and close + 1 < n and text[close + 1] == "'" else None
        if esc == "x" and j + 3 < n and text[j + 3] == "'":
            return j + 4
        return j + 2 if j + 1 < n and text[j + 1] == "'" else None
    return start + 3 if text[start + 2] == "'" else None


def strip_rust_noncode(text: str) -> str:
    """Replace Rust line/block comments and string/char literals with spaces
    while preserving newlines, so docs and strings never false-positive."""
    out = list(text)
    n = len(text)
    i = 0
    while i < n:
        ch = text[i]
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            while i < n and text[i] != "\n":
                out[i] = " "
                i += 1
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            depth = 1
            out[i] = out[i + 1] = " "
            i += 2
            while i < n and depth > 0:
                if text[i] == "/" and i + 1 < n and text[i + 1] == "*":
                    depth += 1
                    out[i] = out[i + 1] = " "
                    i += 2
                elif text[i] == "*" and i + 1 < n and text[i + 1] == "/":
                    depth -= 1
                    out[i] = out[i + 1] = " "
                    i += 2
                else:
                    if text[i] != "\n":
                        out[i] = " "
                    i += 1
            continue
        if ch in ("r", "b", "c") and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            if ch == "b" and i + 1 < n and text[i + 1] == "'":
                end = _scan_char_literal(text, i + 1)
                if end is not None:
                    for p in range(i, end):
                        if out[p] != "\n":
                            out[p] = " "
                    i = end
                    continue
            j = i + 2 if ch in ("b", "c") and i + 1 < n and text[i + 1] == "r" else i + 1
            if (ch == "r" or j > i + 1) and j < n and text[j] in ("#", '"'):
                k = j
                while k < n and text[k] == "#":
                    k += 1
                if k < n and text[k] == '"':
                    end_seq = '"' + "#" * (k - j)
                    end = text.find(end_seq, k + 1)
                    stop = n if end == -1 else end + len(end_seq)
                    for p in range(i, stop):
                        if out[p] != "\n":
                            out[p] = " "
                    i = stop
                    continue
        if ch == "'":
            end = _scan_char_literal(text, i)
            if end is not None:
                for p in range(i, end):
                    if out[p] != "\n":
                        out[p] = " "
                i = end
                continue
        if ch == '"':
            out[i] = " "
            i += 1
            while i < n:
                if text[i] == "\\" and i + 1 < n:
                    if out[i] != "\n":
                        out[i] = " "
                    if out[i + 1] != "\n":
                        out[i + 1] = " "
                    i += 2
                    continue
                if text[i] == '"':
                    out[i] = " "
                    i += 1
                    break
                if out[i] != "\n":
                    out[i] = " "
                i += 1
            continue
        i += 1
    return "".join(out)


def forbidden_in_source(core: str) -> list[str]:
    found = []
    for path in sorted((ROOT / "crates" / core).rglob("*.rs")):
        raw = path.read_text(encoding="utf-8")
        raw_lines = raw.splitlines()
        code_lines = strip_rust_noncode(raw).splitlines()
        for number, (raw_line, code) in enumerate(zip(raw_lines, code_lines), 1):
            for pattern, what in FORBIDDEN:
                if pattern.search(code):
                    found.append(f"{path.relative_to(ROOT)}:{number}: {what}: {raw_line.strip()}")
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

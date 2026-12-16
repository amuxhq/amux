#!/usr/bin/env python3
"""Quarantined flaky tests: schema check, ledger, runner, probe, verify and diff guard.

    quarantine.py check [--root DIR] [--tracked FILE]
    quarantine.py list [--root DIR] [--json]
    quarantine.py run [--root DIR] [FILTER]
    quarantine.py probe [--root DIR] [--rounds N] [--load] [--fail-on-broken] [FILTER]
    quarantine.py verify [--no-load] [--no-fetch] TARGET TEST [COUNT]
    quarantine.py diff-check [--root DIR] [--base REF] [--head REF]

Every quarantined test stays compiled and checked in place, excluded from the
ordinary push/landing gates across Rust (`crates/`), journeys
(`journeys/manifest.json`), Apple (`apps/apple/`), Android (`apps/android/`)
and JavaScript (`js/`), and carries structured metadata directly beside its
quarantine marker (no central manifest file, so parallel branches never
conflict).

`check` (the Buck2 check `//:quarantine-check`) enforces two rules:
1. Every quarantine marker carries valid structured metadata (`since`, `main`,
   `platforms`, `rate`, `repro`, `symptom`).
2. No test is silently skipped or ignored outside the quarantine format and
   the explicit allowlist of nightly/manual/fixture ignores.

`diff-check` enforces the quarantine-only commit rule: a branch that adds a
new quarantine marker may not mix in unrelated code changes. Land the
quarantine alone off `origin/main`, then `just merge-main`.
"""

from __future__ import annotations

import argparse
import contextlib
from dataclasses import asdict, dataclass
import datetime
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import time
from typing import Callable, Iterator

ROOT = Path(os.path.abspath(__file__)).parents[1]

VALID_PLATFORMS = frozenset({"linux", "macos", "windows", "ios", "android", "all"})
REQUIRED_FIELDS = ("since", "main", "platforms", "rate", "repro", "symptom")
HEX_SHA_RE = re.compile(r"^[0-9a-f]{7,40}$")
DATE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")

# Soft budgets reported by `list` and `probe` (never hard failures in premerge,
# so a timer never blocks unrelated work).
SOFT_COUNT_BUDGET = 5
SOFT_AGE_DAYS = 14

# Existing non-quarantine ignores/skips explicitly allowlisted so no agent can
# sidestep quarantine rules with an unclassified `#[ignore]` or `.skip(...)`.
RUST_MANUAL_ALLOWLIST: tuple[tuple[str, str], ...] = (
    ("crates/qualification/src/perf/mod.rs", "spawned only by sampler_reads_a_child_process"),
    ("crates/replay-support/tests/repro.rs", "runs a SeaweedFS container:"),
    ("crates/node/src/seal.rs", "rewrites the committed fixture"),
    ("crates/node/tests/upgrade.rs", "writes a fixture;"),
    ("crates/node/tests/review_files.rs", "a measurement: run alone in a release build"),
    ("crates/ghostty-vt/src/tests.rs", "a measurement, not a check"),
    ("crates/terminal/tests/integration.rs", "a measurement, not a check"),
)

APPLE_MANUAL_ALLOWLIST: frozenset[str] = frozenset({
    "apps/apple/Mac/Tests/ChatBench.swift",
    "apps/apple/Mac/Tests/TypingBench.swift",
    "apps/apple/Mac/Tests/AcpLiveWalk.swift",
    "apps/apple/Mac/Tests/ChatPerf.swift",
    "apps/apple/Mac/Tests/ReviewPerf.swift",
    "apps/apple/Packages/AmuxFeatures/Tests/AmuxFeaturesTests/ReviewPerfTests.swift",
})

JS_MANUAL_ALLOWLIST: tuple[tuple[str, str], ...] = (
    ("js/extension/test/e2e/tour.spec.ts", "!process.env.AMUX_TOUR"),
)

JS_SKIP_DIRS = frozenset({"node_modules", "dist", "dist-dev", "test-results", "playwright-report", "tour"})
JS_EXTENSIONS = (".ts", ".tsx", ".js", ".mjs")


@dataclass(frozen=True)
class Entry:
    surface: str  # rust | journey | apple | android | js
    path: str
    line: int
    name: str
    target: str
    since: str
    main: str
    platforms: tuple[str, ...]
    rate: str
    repro: str
    symptom: str

    def age_days(self, today: datetime.date | None = None) -> int:
        ref = today or datetime.date.today()
        return (ref - datetime.date.fromisoformat(self.since)).days


@dataclass(frozen=True)
class Violation:
    path: str
    line: int
    message: str

    def format(self) -> str:
        return f"{self.path}:{self.line}: {self.message}"


# --- metadata parsing & validation ------------------------------------------


def parse_comment_block(lines: list[str], end_index: int) -> tuple[int, dict[str, str]] | None:
    """Look directly above line `end_index` (0-based) for a `// quarantine:`
    comment block. Returns (header_line_1based, fields) or None."""
    i = end_index - 1
    block_lines: list[tuple[int, str]] = []
    while i >= 0:
        stripped = lines[i].strip()
        if not stripped.startswith("//"):
            break
        block_lines.append((i + 1, stripped))
        if stripped == "// quarantine:":
            break
        i -= 1
    if not block_lines or block_lines[-1][1] != "// quarantine:":
        return None
    block_lines.reverse()
    header_line = block_lines[0][0]
    fields: dict[str, str] = {}
    for line_no, text in block_lines[1:]:
        body = text[2:].strip()
        if not body or ":" not in body:
            fields[f"__bad_line_{line_no}"] = body
            continue
        key, value = body.split(":", 1)
        fields[key.strip()] = value.strip()
    return header_line, fields


def validate_metadata(
    path: str, line: int, raw: dict[str, object], violations: list[Violation]
) -> dict[str, object] | None:
    """Validate required quarantine metadata fields. Appends any Violations and
    returns normalized dict (with `platforms` as tuple[str, ...]) or None."""
    bad = False
    for key in raw:
        if key.startswith("__bad_line_"):
            violations.append(Violation(path, line, f"malformed quarantine metadata line: {raw[key]!r}"))
            bad = True
        elif key not in REQUIRED_FIELDS:
            violations.append(Violation(path, line, f"unknown quarantine metadata key {key!r}"))
            bad = True
    for req in REQUIRED_FIELDS:
        if req not in raw or (isinstance(raw[req], str) and not raw[req].strip()):
            violations.append(Violation(path, line, f"quarantine metadata missing required key {req!r}"))
            bad = True
    if bad:
        return None

    since = str(raw["since"]).strip()
    if not DATE_RE.match(since):
        violations.append(Violation(path, line, f"quarantine `since` must be YYYY-MM-DD, got {since!r}"))
        bad = True
    else:
        try:
            datetime.date.fromisoformat(since)
        except ValueError:
            violations.append(Violation(path, line, f"quarantine `since` is not a valid date: {since!r}"))
            bad = True

    main_sha = str(raw["main"]).strip()
    if not HEX_SHA_RE.match(main_sha):
        violations.append(Violation(path, line, f"quarantine `main` must be a 7-40 char lowercase hex SHA, got {main_sha!r}"))
        bad = True

    raw_platforms = raw["platforms"]
    if isinstance(raw_platforms, list):
        plats = tuple(str(p).strip() for p in raw_platforms if str(p).strip())
    else:
        plats = tuple(p.strip() for p in str(raw_platforms).split(",") if p.strip())
    if not plats or any(p not in VALID_PLATFORMS for p in plats):
        violations.append(
            Violation(
                path,
                line,
                f"quarantine `platforms` must be from {sorted(VALID_PLATFORMS)}, got {raw_platforms!r}",
            )
        )
        bad = True

    rate = str(raw["rate"]).strip()
    repro = str(raw["repro"]).strip()
    symptom = str(raw["symptom"]).strip()
    if not rate or not repro or not symptom:
        violations.append(Violation(path, line, "quarantine `rate`, `repro` and `symptom` must be non-empty"))
        bad = True

    if bad:
        return None
    return {
        "since": since,
        "main": main_sha,
        "platforms": plats,
        "rate": rate,
        "repro": repro,
        "symptom": symptom,
    }


# --- code lexing helpers (strip comments/strings cleanly) -------------------


def _line_offsets(text: str) -> list[int]:
    offsets = [0]
    for idx, ch in enumerate(text):
        if ch == "\n":
            offsets.append(idx + 1)
    return offsets


def _offset_to_line(offsets: list[int], pos: int) -> int:
    lo, hi = 0, len(offsets) - 1
    while lo < hi:
        mid = (lo + hi + 1) // 2
        if offsets[mid] <= pos:
            lo = mid
        else:
            hi = mid - 1
    return lo + 1


def _scan_rust_char_literal(text: str, start: int) -> int | None:
    """If `text[start]` (which must be `'`) opens a Rust char literal such as
    `'a'`, `'\"'`, `'\\''`, `'\\x7f'`, or `'\\u{1234}'`, return the index right
    after the closing `'`. Return None for lifetimes like `'a` or `'static`."""
    n = len(text)
    if start + 2 >= n or text[start] != "'":
        return None
    nxt = text[start + 1]
    if nxt == "\n" or nxt == "'":
        return None
    if nxt == "\\":
        # Escaped char literal: \', \\, \n, \xNN, \u{...}
        j = start + 2
        if j >= n:
            return None
        esc = text[j]
        if esc == "u" and j + 1 < n and text[j + 1] == "{":
            close = text.find("}", j + 2)
            if close != -1 and close + 1 < n and text[close + 1] == "'":
                return close + 2
            return None
        if esc == "x" and j + 3 < n and text[j + 3] == "'":
            return j + 4
        if j + 1 < n and text[j + 1] == "'":
            return j + 2
        return None
    if text[start + 2] == "'":
        return start + 3
    return None


def _strip_rust_noncode(text: str) -> str:
    """Replace Rust comments and string/char literals with spaces while
    preserving line structure, so attribute matching ignores comments/strings."""
    out = list(text)
    n = len(text)
    i = 0
    while i < n:
        ch = text[i]
        # Line comment
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            while i < n and text[i] != "\n":
                out[i] = " "
                i += 1
            continue
        # Block comment (nested in Rust)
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
        # Raw string r#"..."# / br#"..."#
        if ch in ("r", "b"):
            j = i + 1
            if ch == "b" and j < n and text[j] == "r":
                j += 1
            if (ch == "r" or j > i + 1) and j < n and text[j] in ("#", '"'):
                # Only treat as raw string if preceded by non-identifier char.
                if i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_"):
                    hashes = 0
                    k = j
                    while k < n and text[k] == "#":
                        hashes += 1
                        k += 1
                    if k < n and text[k] == '"':
                        end_seq = '"' + "#" * hashes
                        end = text.find(end_seq, k + 1)
                        stop = n if end == -1 else end + len(end_seq)
                        for p in range(i, stop):
                            if out[p] != "\n":
                                out[p] = " "
                        i = stop
                        continue
        # Byte-char literal b'...' / char literal '...' (without matching lifetimes like 'a or 'static).
        if ch == "b" and i + 1 < n and text[i + 1] == "'" and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            end = _scan_rust_char_literal(text, i + 1)
            if end is not None:
                for p in range(i, end):
                    if out[p] != "\n":
                        out[p] = " "
                i = end
                continue
        if ch == "'":
            end = _scan_rust_char_literal(text, i)
            if end is not None:
                for p in range(i, end):
                    if out[p] != "\n":
                        out[p] = " "
                i = end
                continue
        # Ordinary string literal (keep contents blanked, preserve quotes? No,
        # blank contents inside quotes so `"#[ignore]"` is never matched, while
        # keeping the quote delimiters when inside an attribute? Actually we
        # scan the *original* text for the attribute body once we find `#[`!)
        if ch == '"':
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
                    i += 1
                    break
                if out[i] != "\n":
                    out[i] = " "
                i += 1
            continue
        i += 1
    return "".join(out)


def _strip_c_comments(text: str) -> str:
    """Replace // and /* */ comments with spaces (preserving newlines) while
    leaving string literals intact."""
    out = list(text)
    n = len(text)
    i = 0
    while i < n:
        ch = text[i]
        if ch in ('"', "'", "`"):
            quote = ch
            i += 1
            while i < n:
                if text[i] == "\\" and i + 1 < n:
                    i += 2
                    continue
                if text[i] == quote:
                    i += 1
                    break
                i += 1
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            while i < n and text[i] != "\n":
                out[i] = " "
                i += 1
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            out[i] = out[i + 1] = " "
            i += 2
            while i < n:
                if text[i] == "*" and i + 1 < n and text[i + 1] == "/":
                    out[i] = out[i + 1] = " "
                    i += 2
                    break
                if out[i] != "\n":
                    out[i] = " "
                i += 1
            continue
        i += 1
    return "".join(out)


# --- Rust scanner -----------------------------------------------------------

RUST_ATTR_START_RE = re.compile(r"#!?\[")
RUST_IGNORE_RE = re.compile(r"^\s*ignore\s*(?:=\s*\"((?:[^\"\\]|\\.)*)\")?\s*$", re.DOTALL)
RUST_CFG_ATTR_IGNORE_RE = re.compile(r"^\s*cfg_attr\s*\((.*)\)\s*$", re.DOTALL)
RUST_FN_RE = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)")
FLAKY_REPRO_RE = re.compile(r"\bjust\s+flaky\b(?:\s+--[a-z-]+)*\s+(//[^\s]+)\s+([^\s]+)")


def _extract_balanced_bracket(masked: str, original: str, open_pos: int) -> tuple[str, int] | None:
    """Given `[` at `open_pos`, find the matching `]` in `masked` and return
    (original inner text, close_pos)."""
    depth = 0
    for i in range(open_pos, len(masked)):
        if masked[i] == "[":
            depth += 1
        elif masked[i] == "]":
            depth -= 1
            if depth == 0:
                return original[open_pos + 1 : i], i
    return None


def _unescape_rust_string(raw: str) -> str:
    # Handle line-continuation `\` followed by newline + whitespace.
    raw = re.sub(r"\\\n[ \t]*", "", raw)
    return raw.replace('\\"', '"').replace("\\\\", "\\")


def _infer_rust_target_and_name(path: str, fn_name: str, repro: str) -> tuple[str, str]:
    repro_match = FLAKY_REPRO_RE.search(repro)
    if repro_match:
        return repro_match.group(1), repro_match.group(2)
    parts = Path(path).parts
    if len(parts) >= 3 and parts[0] == "crates":
        crate = parts[1]
        if parts[2] == "src":
            return f"//crates/{crate}:unit", fn_name
        if parts[2] == "tests":
            stem = Path(path).stem
            qualified = fn_name if stem == "integration" else f"{stem}::{fn_name}"
            return f"//crates/{crate}:integration", qualified
    return path, fn_name


def _find_attached_comment_block(
    lines: list[str], masked_lines: list[str], attr_line_0: int
) -> tuple[int, dict[str, str]] | None:
    """Walk upward past sibling attributes (including multi-line attributes
    like `#[tokio::test(...)]`) to find a `// quarantine:` block directly above
    the attribute stack. Uses `masked_lines` for bracket counting so brackets
    inside string/char literals or comments are ignored."""
    i = attr_line_0
    bracket_depth = 0
    while i > 0:
        prev = masked_lines[i - 1].strip()
        if bracket_depth > 0:
            # Inside a multi-line sibling attribute: walk until its opening `#[` line.
            bracket_depth += prev.count("]") - prev.count("[")
            i -= 1
            if bracket_depth < 0:
                bracket_depth = 0
            continue
        if prev.startswith("#["):
            i -= 1
            continue
        if prev.endswith("]"):
            depth = prev.count("]") - prev.count("[")
            if depth > 0:
                bracket_depth = depth
                i -= 1
                continue
        break
    return parse_comment_block(lines, i)


def _find_following_fn_name(lines: list[str], masked_lines: list[str], end_line_0: int) -> str | None:
    bracket_depth = 0
    for i in range(end_line_0 + 1, min(len(lines), end_line_0 + 25)):
        stripped = masked_lines[i].strip()
        if not stripped:
            continue
        if bracket_depth > 0:
            bracket_depth += stripped.count("[") - stripped.count("]")
            if bracket_depth < 0:
                bracket_depth = 0
            continue
        if stripped.startswith("#["):
            depth = stripped.count("[") - stripped.count("]")
            if depth > 0:
                bracket_depth = depth
            continue
        match = RUST_FN_RE.match(lines[i])
        if match:
            return match.group(1)
        break
    return None


def _is_rust_manual_allowlisted(path: str, reason: str) -> bool:
    if path.startswith("crates/models/") and reason.startswith("nightly bounds:"):
        return True
    for allowed_path, prefix in RUST_MANUAL_ALLOWLIST:
        if path == allowed_path and reason.startswith(prefix):
            return True
    return False


def scan_rust(path: str, text: str) -> tuple[list[Entry], list[Violation]]:
    entries: list[Entry] = []
    violations: list[Violation] = []
    masked = _strip_rust_noncode(text)
    offsets = _line_offsets(text)
    lines = text.splitlines()
    masked_lines = masked.splitlines()
    claimed_quarantine_headers: set[int] = set()

    for match in RUST_ATTR_START_RE.finditer(masked):
        open_pos = match.end() - 1
        extracted = _extract_balanced_bracket(masked, text, open_pos)
        if not extracted:
            continue
        inner, close_pos = extracted
        line_no = _offset_to_line(offsets, match.start())
        end_line_no = _offset_to_line(offsets, close_pos)

        # Direct `#[ignore]` or `#[ignore = "..."]`
        ignore_match = RUST_IGNORE_RE.match(inner)
        if ignore_match:
            raw_reason = ignore_match.group(1)
            if raw_reason is None:
                violations.append(
                    Violation(
                        path,
                        line_no,
                        'bare `#[ignore]` is forbidden; use `#[ignore = "quarantine: <summary>"]` with a `// quarantine:` metadata block',
                    )
                )
                continue
            reason = _unescape_rust_string(raw_reason).strip()
            if _is_rust_manual_allowlisted(path, reason):
                continue
            if not reason.startswith("quarantine:"):
                violations.append(
                    Violation(
                        path,
                        line_no,
                        f'unclassified `#[ignore = "{reason}"]`; flaky tests must use `#[ignore = "quarantine: <summary>"]` with a `// quarantine:` block',
                    )
                )
                continue
            summary = reason.removeprefix("quarantine:").strip()
            if not summary:
                violations.append(Violation(path, line_no, '`#[ignore = "quarantine: ..."]` must include a non-empty summary'))
                continue
            block = _find_attached_comment_block(lines, masked_lines, line_no - 1)
            if block is None:
                violations.append(
                    Violation(
                        path,
                        line_no,
                        'missing `// quarantine:` metadata block directly above `#[ignore = "quarantine: ..."]`',
                    )
                )
                continue
            header_line, fields = block
            claimed_quarantine_headers.add(header_line)
            validated = validate_metadata(path, header_line, fields, violations)
            if validated is None:
                continue
            fn_name = _find_following_fn_name(lines, masked_lines, end_line_no - 1)
            if not fn_name:
                violations.append(Violation(path, line_no, '`#[ignore = "quarantine: ..."]` must be attached to a test `fn`'))
                continue
            target, qualified = _infer_rust_target_and_name(path, fn_name, str(validated["repro"]))
            entries.append(
                Entry(
                    surface="rust",
                    path=path,
                    line=line_no,
                    name=qualified,
                    target=target,
                    since=str(validated["since"]),
                    main=str(validated["main"]),
                    platforms=tuple(validated["platforms"]),  # type: ignore[arg-type]
                    rate=str(validated["rate"]),
                    repro=str(validated["repro"]),
                    symptom=str(validated["symptom"]),
                )
            )
            continue

        # `#[cfg_attr(..., ignore...)]`: only `miri` is allowed.
        cfg_match = RUST_CFG_ATTR_IGNORE_RE.match(inner)
        if cfg_match:
            body = cfg_match.group(1)
            if re.search(r"\bignore\b", body):
                # Allow `#[cfg_attr(miri, ignore = "...")]`
                if re.match(r"^\s*miri\s*,\s*ignore\s*=\s*\"", body, re.DOTALL):
                    continue
                violations.append(
                    Violation(
                        path,
                        line_no,
                        'conditional `cfg_attr(..., ignore)` is forbidden (except `miri`); quarantine globally with `#[ignore = "quarantine: ..."]` and record `platforms:` in the metadata block',
                    )
                )

    # Reject orphan `// quarantine:` comment blocks.
    for idx, line in enumerate(lines, start=1):
        if line.strip() == "// quarantine:" and idx not in claimed_quarantine_headers:
            violations.append(
                Violation(path, idx, 'orphan `// quarantine:` block not followed by `#[ignore = "quarantine: ..."]`')
            )

    return entries, violations


# --- Journeys scanner -------------------------------------------------------


def scan_journeys(path: str, text: str) -> tuple[list[Entry], list[Violation]]:
    entries: list[Entry] = []
    violations: list[Violation] = []
    try:
        data = json.loads(text)
    except json.JSONDecodeError as error:
        violations.append(Violation(path, error.lineno, f"invalid JSON: {error.msg}"))
        return entries, violations

    lines = text.splitlines()
    for story in data.get("journeys", []):
        if "quarantine" not in story:
            continue
        story_id = str(story.get("id", "<unknown>"))
        line_no = 1
        needle = f'"id": "{story_id}"'
        for idx, line in enumerate(lines, start=1):
            if needle in line:
                line_no = idx
                break
        raw = story["quarantine"]
        if not isinstance(raw, dict):
            violations.append(Violation(path, line_no, f'journey {story_id!r} `quarantine` must be a JSON object'))
            continue
        validated = validate_metadata(path, line_no, raw, violations)
        if validated is None:
            continue
        clients = story.get("clients", [])
        target = f"journey:{','.join(clients)}" if clients else "journey"
        entries.append(
            Entry(
                surface="journey",
                path=path,
                line=line_no,
                name=story_id,
                target=target,
                since=str(validated["since"]),
                main=str(validated["main"]),
                platforms=tuple(validated["platforms"]),  # type: ignore[arg-type]
                rate=str(validated["rate"]),
                repro=str(validated["repro"]),
                symptom=str(validated["symptom"]),
            )
        )
    return entries, violations


# --- Apple (Swift) scanner --------------------------------------------------

SWIFT_SKIP_RE = re.compile(r'\bXCTSkip\s*\(\s*"((?:[^"\\]|\\.)*)"\s*\)')
SWIFT_BARE_SKIP_RE = re.compile(r"\bXCTSkip\s*\(")
SWIFT_DISABLED_RE = re.compile(r"@(?:Test|Suite)\s*\([^)]*\.disabled\b")
SWIFT_FUNC_RE = re.compile(r"^\s*(?:override\s+)?func\s+(test[A-Za-z0-9_]*)\s*\(")
SWIFT_ENV_GUARD = 'ProcessInfo.processInfo.environment["AMUX_RUN_QUARANTINED"] != "1"'


def _enclosing_func(lines: list[str], line_0: int, pattern: re.Pattern[str]) -> str:
    for i in range(line_0, -1, -1):
        match = pattern.match(lines[i])
        if match:
            return match.group(1)
    return f"line_{line_0 + 1}"


def scan_apple(path: str, text: str) -> tuple[list[Entry], list[Violation]]:
    entries: list[Entry] = []
    violations: list[Violation] = []
    stripped = _strip_c_comments(text)
    lines = text.splitlines()
    stripped_lines = stripped.splitlines()
    claimed_headers: set[int] = set()

    for idx, line in enumerate(stripped_lines):
        line_no = idx + 1
        if SWIFT_DISABLED_RE.search(line):
            violations.append(
                Violation(
                    path,
                    line_no,
                    'Swift Testing `.disabled(...)` is forbidden; quarantine with an `AMUX_RUN_QUARANTINED` `XCTSkip("quarantine: ...")` guard and `// quarantine:` block',
                )
            )
        if not SWIFT_BARE_SKIP_RE.search(line):
            continue
        if path in APPLE_MANUAL_ALLOWLIST:
            continue
        match = SWIFT_SKIP_RE.search(line)
        if not match or not match.group(1).startswith("quarantine:"):
            violations.append(
                Violation(
                    path,
                    line_no,
                    'unclassified `XCTSkip(...)`; flaky tests must use `if ProcessInfo.processInfo.environment["AMUX_RUN_QUARANTINED"] != "1" { throw XCTSkip("quarantine: <summary>") }` with a `// quarantine:` block',
                )
            )
            continue
        summary = match.group(1).removeprefix("quarantine:").strip()
        if not summary:
            violations.append(Violation(path, line_no, '`XCTSkip("quarantine: ...")` must include a non-empty summary'))
            continue
        # Check for the env guard on this line or the preceding line.
        guard_line_0: int | None = None
        if SWIFT_ENV_GUARD in line:
            guard_line_0 = idx
        elif idx > 0 and SWIFT_ENV_GUARD in stripped_lines[idx - 1]:
            guard_line_0 = idx - 1
        if guard_line_0 is None:
            violations.append(
                Violation(
                    path,
                    line_no,
                    f'`XCTSkip("quarantine: ...")` must be guarded by `if {SWIFT_ENV_GUARD}` so `just quarantine run` can execute it',
                )
            )
            continue
        block = parse_comment_block(lines, guard_line_0)
        if block is None:
            violations.append(Violation(path, line_no, "missing `// quarantine:` metadata block directly above the guard"))
            continue
        header_line, fields = block
        claimed_headers.add(header_line)
        validated = validate_metadata(path, header_line, fields, violations)
        if validated is None:
            continue
        fn_name = _enclosing_func(lines, idx, SWIFT_FUNC_RE)
        target = "//apps/apple:AmuxMacTests" if path.startswith("apps/apple/Mac/") else "//apps/apple:"
        entries.append(
            Entry(
                surface="apple",
                path=path,
                line=line_no,
                name=fn_name,
                target=target,
                since=str(validated["since"]),
                main=str(validated["main"]),
                platforms=tuple(validated["platforms"]),  # type: ignore[arg-type]
                rate=str(validated["rate"]),
                repro=str(validated["repro"]),
                symptom=str(validated["symptom"]),
            )
        )

    for idx, line in enumerate(lines, start=1):
        if line.strip() == "// quarantine:" and idx not in claimed_headers:
            violations.append(Violation(path, idx, 'orphan `// quarantine:` block not followed by a guarded `XCTSkip("quarantine: ...")`'))

    return entries, violations


# --- Android (Kotlin) scanner -----------------------------------------------

KOTLIN_IGNORE_RE = re.compile(r"@Ignore\b")
KOTLIN_ASSUME_QUARANTINE_RE = re.compile(
    r'\b(?:org\.junit\.)?(?:Assume\.)?assumeTrue\s*\(\s*"quarantine:([^"]*)"\s*,\s*System\.getenv\(\s*"AMUX_RUN_QUARANTINED"\s*\)\s*==\s*"1"\s*\)'
)
KOTLIN_FUN_RE = re.compile(r"^\s*(?:@[A-Za-z0-9_]+\s+)*fun\s+(`[^`]+`|[A-Za-z_][A-Za-z0-9_]*)\s*\(")


def scan_android(path: str, text: str) -> tuple[list[Entry], list[Violation]]:
    entries: list[Entry] = []
    violations: list[Violation] = []
    stripped = _strip_c_comments(text)
    lines = text.splitlines()
    stripped_lines = stripped.splitlines()
    claimed_headers: set[int] = set()

    for idx, line in enumerate(stripped_lines):
        line_no = idx + 1
        if KOTLIN_IGNORE_RE.search(line):
            violations.append(
                Violation(
                    path,
                    line_no,
                    '`@Ignore` is forbidden in Android tests; quarantine with `org.junit.Assume.assumeTrue("quarantine: <summary>", System.getenv("AMUX_RUN_QUARANTINED") == "1")` and a `// quarantine:` block',
                )
            )
            continue
        if "assumeTrue" in line and "quarantine:" in line:
            match = KOTLIN_ASSUME_QUARANTINE_RE.search(line)
            if not match or not match.group(1).strip():
                violations.append(
                    Violation(
                        path,
                        line_no,
                        'malformed Kotlin quarantine guard; expected `Assume.assumeTrue("quarantine: <summary>", System.getenv("AMUX_RUN_QUARANTINED") == "1")`',
                    )
                )
                continue
            block = parse_comment_block(lines, idx)
            if block is None:
                violations.append(Violation(path, line_no, "missing `// quarantine:` metadata block directly above `assumeTrue`"))
                continue
            header_line, fields = block
            claimed_headers.add(header_line)
            validated = validate_metadata(path, header_line, fields, violations)
            if validated is None:
                continue
            fn_name = _enclosing_func(lines, idx, KOTLIN_FUN_RE)
            parts = Path(path).parts
            # apps/android/<module>/... -> //apps/android/<module>:
            if len(parts) >= 4 and parts[2] == "core":
                target = f"//apps/android/core/{parts[3]}:"
            elif len(parts) >= 3:
                target = f"//apps/android/{parts[2]}:"
            else:
                target = "//apps/android/..."
            entries.append(
                Entry(
                    surface="android",
                    path=path,
                    line=line_no,
                    name=fn_name,
                    target=target,
                    since=str(validated["since"]),
                    main=str(validated["main"]),
                    platforms=tuple(validated["platforms"]),  # type: ignore[arg-type]
                    rate=str(validated["rate"]),
                    repro=str(validated["repro"]),
                    symptom=str(validated["symptom"]),
                )
            )

    for idx, line in enumerate(lines, start=1):
        if line.strip() == "// quarantine:" and idx not in claimed_headers:
            violations.append(Violation(path, idx, "orphan `// quarantine:` block not followed by `Assume.assumeTrue(\"quarantine: ...\")`"))

    return entries, violations


# --- JavaScript / TypeScript scanner ----------------------------------------

JS_SKIP_CALL_RE = re.compile(r"\b(?:test|it|describe)\.skip\s*\(")
JS_QUARANTINE_SKIP_RE = re.compile(
    r'\b(?:test|it|describe)\.skip\s*\(\s*!process\.env\.AMUX_RUN_QUARANTINED\s*,\s*["\']quarantine:([^"\']*)["\']\s*\)'
)
JS_TEST_NAME_RE = re.compile(r"""^\s*(?:test|it|describe)\s*\(\s*["'`]([^"'`]+)["'`]""")


def scan_js(path: str, text: str) -> tuple[list[Entry], list[Violation]]:
    entries: list[Entry] = []
    violations: list[Violation] = []
    stripped = _strip_c_comments(text)
    lines = text.splitlines()
    stripped_lines = stripped.splitlines()
    claimed_headers: set[int] = set()

    for idx, line in enumerate(stripped_lines):
        line_no = idx + 1
        if not JS_SKIP_CALL_RE.search(line):
            continue
        if any(path == p and token in line for p, token in JS_MANUAL_ALLOWLIST):
            continue
        match = JS_QUARANTINE_SKIP_RE.search(line)
        if not match or not match.group(1).strip():
            violations.append(
                Violation(
                    path,
                    line_no,
                    'unclassified `.skip(...)`; flaky JS tests must use `test.skip(!process.env.AMUX_RUN_QUARANTINED, "quarantine: <summary>")` with a `// quarantine:` block',
                )
            )
            continue
        block = parse_comment_block(lines, idx)
        if block is None:
            violations.append(Violation(path, line_no, "missing `// quarantine:` metadata block directly above `test.skip(...)`"))
            continue
        header_line, fields = block
        claimed_headers.add(header_line)
        validated = validate_metadata(path, header_line, fields, violations)
        if validated is None:
            continue
        name = _enclosing_func(lines, idx, JS_TEST_NAME_RE)
        target = "//js:e2e" if "/e2e/" in path else "//js:unit"
        entries.append(
            Entry(
                surface="js",
                path=path,
                line=line_no,
                name=name,
                target=target,
                since=str(validated["since"]),
                main=str(validated["main"]),
                platforms=tuple(validated["platforms"]),  # type: ignore[arg-type]
                rate=str(validated["rate"]),
                repro=str(validated["repro"]),
                symptom=str(validated["symptom"]),
            )
        )

    for idx, line in enumerate(lines, start=1):
        if line.strip() == "// quarantine:" and idx not in claimed_headers:
            violations.append(Violation(path, idx, "orphan `// quarantine:` block not followed by `test.skip(!process.env.AMUX_RUN_QUARANTINED, ...)`"))

    return entries, violations


# --- repository walk --------------------------------------------------------


def is_scanned_path(rel: str) -> str | None:
    if rel == "journeys/manifest.json":
        return "journey"
    if rel.startswith("crates/") and rel.endswith(".rs"):
        return "rust"
    if rel.startswith("apps/apple/") and rel.endswith(".swift"):
        return "apple"
    if rel.startswith("apps/android/") and rel.endswith(".kt"):
        return "android"
    if rel.startswith("js/") and rel.endswith(JS_EXTENSIONS):
        parts = set(Path(rel).parts)
        if parts.isdisjoint(JS_SKIP_DIRS):
            return "js"
    return None


def scan_file(rel: str, text: str) -> tuple[list[Entry], list[Violation]]:
    kind = is_scanned_path(rel)
    if kind == "rust":
        return scan_rust(rel, text)
    if kind == "journey":
        return scan_journeys(rel, text)
    if kind == "apple":
        return scan_apple(rel, text)
    if kind == "android":
        return scan_android(rel, text)
    if kind == "js":
        return scan_js(rel, text)
    return [], []


def discover_files(root: Path) -> list[str]:
    found: list[str] = []
    manifest = root / "journeys" / "manifest.json"
    if manifest.is_file():
        found.append("journeys/manifest.json")
    for base, ext, skip in (
        ("crates", (".rs",), frozenset({"target"})),
        ("apps/apple", (".swift",), frozenset({".build"})),
        ("apps/android", (".kt",), frozenset({"build"})),
        ("js", JS_EXTENSIONS, JS_SKIP_DIRS),
    ):
        top = root / base
        if not top.is_dir():
            continue
        for dirpath, dirnames, filenames in os.walk(top):
            dirnames[:] = sorted(d for d in dirnames if d not in skip)
            for filename in sorted(filenames):
                if filename.endswith(ext):
                    rel = Path(dirpath, filename).relative_to(root).as_posix()
                    found.append(rel)
    return sorted(found)


def scan_tree(root: Path, tracked_file: Path | None = None) -> tuple[list[Entry], list[Violation]]:
    entries: list[Entry] = []
    violations: list[Violation] = []
    files = discover_files(root)
    if tracked_file is not None:
        if not tracked_file.is_file():
            violations.append(
                Violation(
                    str(tracked_file),
                    1,
                    "tracked file list missing; run `scripts/py build/checks/inputs.py`",
                )
            )
        else:
            seen = set(files)
            for rel in tracked_file.read_text(encoding="utf-8").splitlines():
                rel = rel.strip()
                if rel and is_scanned_path(rel) and rel not in seen:
                    violations.append(
                        Violation(
                            rel,
                            1,
                            "tracked source file is missing from `//:quarantine-check` inputs in BUCK",
                        )
                    )
    for rel in files:
        text = (root / rel).read_text(encoding="utf-8")
        file_entries, file_violations = scan_file(rel, text)
        entries.extend(file_entries)
        violations.extend(file_violations)
    entries.sort(key=lambda e: (e.since, e.surface, e.path, e.line))
    return entries, violations


# --- diff-check (quarantine-only commit guard) ------------------------------

ALLOWED_ADDED_QUARANTINE_PATTERNS: tuple[re.Pattern[str], ...] = (
    re.compile(r"^\s*//\s*quarantine:\s*$"),
    re.compile(r"^\s*//\s+(?:since|main|platforms|rate|repro|symptom):\s+\S.*$"),
    re.compile(r'^\s*#\[ignore\s*=\s*"quarantine:.*"\s*\]\s*$'),
    re.compile(r'^\s*if\s+ProcessInfo\.processInfo\.environment\["AMUX_RUN_QUARANTINED"\]\s*!=\s*"1"\s*\{\s*$'),
    re.compile(r'^\s*throw\s+XCTSkip\s*\(\s*"quarantine:.*"\s*\)\s*$'),
    re.compile(r'^\s*if\s+ProcessInfo\.processInfo\.environment\["AMUX_RUN_QUARANTINED"\]\s*!=\s*"1"\s*\{\s*throw\s+XCTSkip\s*\(\s*"quarantine:.*"\s*\)\s*\}\s*$'),
    re.compile(r"^\s*\}\s*$"),
    re.compile(r"^\s*import\s+org\.junit\.Assume\s*$"),
    re.compile(r'^\s*(?:org\.junit\.)?(?:Assume\.)?assumeTrue\s*\(\s*"quarantine:.*"\s*,\s*System\.getenv\(\s*"AMUX_RUN_QUARANTINED"\s*\)\s*==\s*"1"\s*\)\s*$'),
    re.compile(r'^\s*(?:test|it|describe)\.skip\s*\(\s*!process\.env\.AMUX_RUN_QUARANTINED\s*,\s*["\']quarantine:.*["\']\s*\)\s*;?\s*$'),
)


def _git(root: Path, *args: str, check: bool = True) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["git", *args], cwd=root, text=True, capture_output=True, check=check
    )


def _entries_at_ref(root: Path, ref: str, paths: list[str]) -> set[tuple[str, str, str]]:
    """Return {(surface, path, name)} for scanned files in `paths` at `ref`."""
    found: set[tuple[str, str, str]] = set()
    for rel in paths:
        if not is_scanned_path(rel):
            continue
        shown = _git(root, "show", f"{ref}:{rel}", check=False)
        if shown.returncode != 0:
            continue
        file_entries, _ = scan_file(rel, shown.stdout)
        for entry in file_entries:
            found.add((entry.surface, entry.path, entry.name))
    return found


def _json_only_added_quarantine(before_text: str, after_text: str) -> str | None:
    """Verify `journeys/manifest.json` changed ONLY by adding `"quarantine"`
    fields to existing stories. Returns an error message or None."""
    try:
        before = json.loads(before_text)
        after = json.loads(after_text)
    except json.JSONDecodeError as error:
        return f"invalid JSON in journeys/manifest.json: {error}"
    if set(before.keys()) != set(after.keys()) or before.get("journeys") is None or after.get("journeys") is None:
        return "journeys/manifest.json changed outside `journeys`"
    b_stories = before["journeys"]
    a_stories = after["journeys"]
    if len(b_stories) != len(a_stories):
        return "journeys/manifest.json added or removed journeys alongside a quarantine"
    for b_item, a_item in zip(b_stories, a_stories):
        b_clean = {k: v for k, v in b_item.items() if k != "quarantine"}
        a_clean = {k: v for k, v in a_item.items() if k != "quarantine"}
        if b_clean != a_clean:
            return f"journey {b_item.get('id')!r} modified non-quarantine fields alongside a quarantine"
    return None


def check_diff(root: Path, base: str, head: str = "HEAD") -> list[str]:
    """Enforce the quarantine-only diff rule between `base` and `head`.
    Returns a list of error strings (empty means pass)."""
    changed_proc = _git(root, "diff", "--name-only", base, head, check=False)
    if changed_proc.returncode != 0:
        return [f"git diff {base}..{head} failed: {changed_proc.stderr.strip()}"]
    changed = [p for p in changed_proc.stdout.splitlines() if p]
    if not changed:
        return []

    before_entries = _entries_at_ref(root, base, changed)
    after_entries = _entries_at_ref(root, head, changed)
    added = sorted(after_entries - before_entries)
    if not added:
        return []

    errors: list[str] = []
    for rel in changed:
        kind = is_scanned_path(rel)
        if kind is None:
            errors.append(
                f"{rel}: modified alongside new quarantine(s) {added}; a commit that adds a quarantine must touch only the quarantined test(s)"
            )
            continue
        if kind == "journey":
            b_show = _git(root, "show", f"{base}:{rel}", check=False)
            a_show = _git(root, "show", f"{head}:{rel}", check=False)
            if b_show.returncode != 0 or a_show.returncode != 0:
                errors.append(f"{rel}: cannot be added or deleted alongside a quarantine")
                continue
            err = _json_only_added_quarantine(b_show.stdout, a_show.stdout)
            if err:
                errors.append(f"{rel}: {err}")
            continue

        # For source files, every added/removed diff line must be part of a
        # quarantine annotation/guard (never production code or test deletions).
        diff_text = _git(root, "diff", "-U0", base, head, "--", rel).stdout
        added_block: list[str] = []

        def _flush_added_block() -> None:
            nonlocal added_block
            if not added_block:
                return
            idx = 0
            while idx < len(added_block):
                content = added_block[idx]
                if not content.strip():
                    idx += 1
                    continue
                if any(pat.match(content) for pat in ALLOWED_ADDED_QUARANTINE_PATTERNS):
                    idx += 1
                    continue
                # Accept rustfmt-wrapped multi-line `#[ignore = "quarantine: ..."]` attributes,
                # using the Rust lexer to locate the matching `]` outside string literals.
                if re.match(r"^\s*#\[ignore\b", content):
                    rest = "\n".join(added_block[idx:])
                    rest_masked = _strip_rust_noncode(rest)
                    open_pos = rest_masked.find("[")
                    extracted = (
                        _extract_balanced_bracket(rest_masked, rest, open_pos)
                        if open_pos != -1
                        else None
                    )
                    if extracted is not None:
                        inner, close_pos = extracted
                        trailing = rest_masked[close_pos + 1 :].split("\n", 1)[0].strip()
                        if not trailing:
                            ignore_match = RUST_IGNORE_RE.match(inner)
                            if ignore_match and ignore_match.group(1) is not None:
                                reason = _unescape_rust_string(ignore_match.group(1)).strip()
                                if reason.startswith("quarantine:"):
                                    consumed_lines = rest[: close_pos + 1].count("\n") + 1
                                    idx += consumed_lines
                                    continue
                errors.append(
                    f"{rel}: adds non-quarantine line `{content.strip()}` alongside a new quarantine"
                )
                idx += 1
            added_block = []

        for raw_line in diff_text.splitlines():
            if raw_line.startswith(("---", "+++", "@@", "diff ", "index ", "new file", "deleted file")):
                _flush_added_block()
                continue
            if raw_line.startswith("-"):
                _flush_added_block()
                errors.append(
                    f"{rel}: removes line `{raw_line[1:].strip()}` alongside a new quarantine; quarantine commits must not delete or edit existing code"
                )
                continue
            if raw_line.startswith("+"):
                added_block.append(raw_line[1:])
        _flush_added_block()
    return errors


# --- run / probe / verify ---------------------------------------------------


def host_platform() -> str:
    sys_name = platform.system().lower()
    if sys_name == "darwin":
        return "macos"
    if sys_name == "windows":
        return "windows"
    return "linux"


def _can_run_on_host(entry: Entry, host: str) -> bool:
    if entry.surface == "apple":
        return host == "macos"
    if entry.surface in ("android", "js"):
        return host == "linux"
    if entry.surface == "journey":
        return host != "windows"
    return True


RUNNER_SUMMARY_RE = re.compile(r"(?m)^(\d+)\s+passed,\s+(\d+)\s+failed\s*$")


def parse_runner_summary(output: str) -> tuple[int, int] | None:
    """Return (passed, failed) from the test runner's final summary line, or
    None when no runner summary was printed (e.g., build/infra failure)."""
    matches = RUNNER_SUMMARY_RE.findall(output)
    if not matches:
        return None
    passed, failed = matches[-1]
    return int(passed), int(failed)


def classify_verify_result(returncode: int, output: str) -> tuple[str, int, int]:
    """Classify a `flake-verify` run on origin/main.

    Returns (status, passed, failed) where status is:
      - "reproduced": at least one test case actually failed
      - "not_reproduced": at least one test case ran, 0 failed, and exit == 0
      - "error": build error, invalid target/filter (0 tests matched), or runner error
    """
    summary = parse_runner_summary(output)
    if summary is None:
        return "error", 0, 0
    passed, failed = summary
    if passed + failed == 0:
        return "error", 0, 0
    if failed > 0:
        return "reproduced", passed, failed
    if returncode != 0:
        return "error", passed, failed
    return "not_reproduced", passed, failed


def probe_verdict(passed: int | None, total: int, probe: bool) -> str:
    """Classify a single run or multi-round probe outcome. A single probe
    passing N/N is reported as PASSED (not HEALED), since a load-sensitive
    flake can pass a small probe without being fixed."""
    if passed is None:
        return "UNSUPPORTED"
    if passed == total:
        return "PASSED" if probe else "PASS"
    if passed == 0:
        return "BROKEN" if probe else "FAIL"
    return "FLAKING" if probe else "FAIL"


def probe_rust_command(root: Path, entry: Entry, rounds: int, load: bool = False) -> tuple[list[str], dict[str, str]]:
    """Build the command and extra env vars to probe a quarantined Rust test."""
    env = {
        "AMUX_RUN_QUARANTINED": "1",
        "AMUX_TEST_NO_RETRY": "1",
    }
    if load:
        cmd = [
            "sh",
            str(root / "scripts" / "flaky.sh"),
            "--load",
            "--ignored-only",
            "--probe",
            entry.target,
            entry.name,
            str(rounds),
        ]
        return cmd, env
    env.update(
        {
            "AMUX_TEST_IGNORED": "only",
            "AMUX_TEST_REPEAT": str(rounds),
            "AMUX_TEST_PROBE": "1",
        }
    )
    cmd = [str(root / "scripts" / "buck2"), "run", entry.target, "--", entry.name]
    return cmd, env


def _try_lock(lock) -> bool:
    if os.name == "nt":
        import msvcrt

        try:
            msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
            return True
        except OSError:
            return False
    import fcntl

    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return True
    except BlockingIOError:
        return False


def _wait_lock(lock) -> None:
    if os.name == "nt":
        while not _try_lock(lock):
            time.sleep(0.2)
        return
    import fcntl

    fcntl.flock(lock, fcntl.LOCK_EX)


@contextlib.contextmanager
def acquire_lock(lock_path: Path, on_wait: Callable[[], None] | None = None) -> Iterator[None]:
    """Serialize access to a shared cache directory across concurrent agents."""
    lock_path.parent.mkdir(parents=True, exist_ok=True)
    with open(lock_path, "w", encoding="utf-8") as lock:
        if not _try_lock(lock):
            if on_wait is not None:
                on_wait()
            _wait_lock(lock)
        try:
            yield
        finally:
            if os.name == "nt":
                import msvcrt

                with contextlib.suppress(OSError):
                    msvcrt.locking(lock.fileno(), msvcrt.LK_UNLCK, 1)
            else:
                import fcntl

                with contextlib.suppress(OSError):
                    fcntl.flock(lock, fcntl.LOCK_UN)


def _run_entry_rounds(root: Path, entry: Entry, rounds: int, load: bool = False) -> tuple[int | None, int, str]:
    """Run one quarantined entry `rounds` times. Returns (passed_or_none, total, detail).

    Returns passed=None for surfaces whose Buck2 test targets run hermetically
    and would silently drop AMUX_RUN_QUARANTINED and return a cached pass.
    """
    env = dict(os.environ)
    env["AMUX_RUN_QUARANTINED"] = "1"
    env["AMUX_TEST_NO_RETRY"] = "1"
    if entry.surface == "rust":
        cmd, extra_env = probe_rust_command(root, entry, rounds, load=load)
        env.update(extra_env)
        proc = subprocess.run(cmd, cwd=root, env=env, text=True, capture_output=True)
        out = proc.stdout + proc.stderr
        summary = parse_runner_summary(out)
        if summary is None:
            return 0, rounds, f"no test-runner summary found (exit {proc.returncode}):\n{out}"
        passed, failed = summary
        total = passed + failed
        if total == 0:
            return 0, rounds, f"matched 0 ignored tests for {entry.target} {entry.name!r}"
        return passed, total, out

    if entry.surface == "journey":
        passed = 0
        last_out = ""
        for _ in range(rounds):
            cmd = ["just", "journey", "terminal", entry.name]
            proc = subprocess.run(cmd, cwd=root, env=env, text=True, capture_output=True)
            last_out = proc.stdout + proc.stderr
            if proc.returncode == 0:
                passed += 1
        return passed, rounds, last_out

    return (
        None,
        rounds,
        f"quarantine run/probe is unsupported for surface {entry.surface!r}: "
        "its Buck2 test target runs hermetically and drops AMUX_RUN_QUARANTINED "
        "(run the test directly with AMUX_RUN_QUARANTINED=1 outside the Buck2 cache instead)",
    )


def cmd_check(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    tracked = Path(args.tracked) if args.tracked else None
    entries, violations = scan_tree(root, tracked_file=tracked)
    if violations:
        for v in violations:
            print(v.format(), file=sys.stderr)
        print(f"quarantine-check: {len(violations)} violation(s) found", file=sys.stderr)
        return 1
    print(f"quarantine-check: ok ({len(entries)} quarantined)")
    return 0


def cmd_list(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    entries, violations = scan_tree(root)
    if violations:
        for v in violations:
            print(v.format(), file=sys.stderr)
    today = datetime.date.today()
    if args.json:
        payload = [asdict(e) | {"age_days": e.age_days(today)} for e in entries]
        print(json.dumps(payload, indent=2))
        return 1 if violations else 0
    if not entries:
        print("No quarantined tests.")
        return 1 if violations else 0
    print(f"Quarantined tests ({len(entries)} total; soft budget <= {SOFT_COUNT_BUDGET}, <= {SOFT_AGE_DAYS}d):\n")
    for e in entries:
        age = e.age_days(today)
        age_tag = f"{age}d (OVER BUDGET)" if age > SOFT_AGE_DAYS else f"{age}d"
        print(f"  [{e.surface}] {e.target} :: {e.name}  ({age_tag}, since {e.since}, main@{e.main})")
        print(f"    platforms: {', '.join(e.platforms)} | rate: {e.rate}")
        print(f"    symptom:   {e.symptom}")
        print(f"    repro:     {e.repro}")
        print(f"    location:  {e.path}:{e.line}")
    if len(entries) > SOFT_COUNT_BUDGET:
        print(f"\nWARNING: {len(entries)} quarantined tests exceeds soft budget of {SOFT_COUNT_BUDGET}.")
    return 1 if violations else 0


def cmd_run_or_probe(args: argparse.Namespace, probe: bool) -> int:
    root = Path(args.root).resolve()
    entries, violations = scan_tree(root)
    if violations:
        for v in violations:
            print(v.format(), file=sys.stderr)
        return 1
    filt = args.filter or ""
    selected = [
        e for e in entries if not filt or filt in e.name or filt in e.path or filt in e.target or filt == e.surface
    ]
    if not selected:
        print("No matching quarantined tests.")
        return 0
    rounds = args.rounds if probe else 1
    load = bool(getattr(args, "load", False)) if probe else False
    host = host_platform()
    today = datetime.date.today()
    broken = 0
    unsupported = 0
    failed_any = 0
    for e in selected:
        if not _can_run_on_host(e, host):
            print(f"SKIPPED  [{e.surface}] {e.target} :: {e.name} (incompatible with {host}; age {e.age_days(today)}d)")
            continue
        passed, total, output = _run_entry_rounds(root, e, rounds, load=load)
        verdict = probe_verdict(passed, total, probe)
        if passed is None:
            unsupported += 1
            failed_any += 1
            print(f"{verdict:11} [{e.surface}] {e.target} :: {e.name} ({output}; age {e.age_days(today)}d)", file=sys.stderr)
            continue
        if passed == 0:
            broken += 1
        if passed < total:
            failed_any += 1
        load_note = " under --load" if load and e.surface == "rust" else ""
        print(f"{verdict:8} [{e.surface}] {e.target} :: {e.name} ({passed}/{total} passed{load_note}; age {e.age_days(today)}d)")
        if verdict in ("BROKEN", "FLAKING", "FAIL"):
            tail = "\n".join(output.splitlines()[-25:])
            if tail:
                print(tail)
    if probe:
        extra = f"; {unsupported} unsupported" if unsupported else ""
        print(
            f"\nquarantine probe summary: {len(selected)} total "
            f"(soft budget <= {SOFT_COUNT_BUDGET}, <= {SOFT_AGE_DAYS}d); {broken} hard-broken{extra}"
        )
        if args.fail_on_broken and broken:
            return 1
        return 0
    return 1 if failed_any else 0


def cmd_diff_check(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    errors = check_diff(root, args.base, args.head)
    if errors:
        for err in errors:
            print(f"quarantine diff-check: {err}", file=sys.stderr)
        print(
            "quarantine diff-check: land a standalone quarantine commit off origin/main, then `just merge-main`",
            file=sys.stderr,
        )
        return 1
    return 0


def cmd_verify(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    if not args.no_fetch:
        fetched = _git(root, "fetch", "--quiet", "origin", "main", check=False)
        if fetched.returncode != 0:
            print(f"flake-verify: warning: git fetch origin main failed: {fetched.stderr.strip()}", file=sys.stderr)
    main_sha = _git(root, "rev-parse", "origin/main").stdout.strip()
    short_sha = main_sha[:10]

    state = Path.home() / ".cache" / "amux" / "flake-verify"
    tree = state / "tree"
    with acquire_lock(
        state / "lock",
        on_wait=lambda: print("flake-verify: another verify is running; waiting for it", flush=True),
    ):
        if not (tree / ".git").exists():
            print(f"flake-verify: creating clean worktree at {tree}", flush=True)
            _git(root, "worktree", "add", "--detach", str(tree), main_sha)
        else:
            _git(tree, "reset", "--quiet", "--hard")
            _git(tree, "clean", "--quiet", "-fdx", "-e", ".buckconfig.local", "-e", "buck-out", "-e", "js/node_modules")
            _git(tree, "switch", "--quiet", "--detach", main_sha)

        # Mirror .buckconfig.local so the verify worktree shares the same build host / NativeLink cache.
        local_cfg = root / ".buckconfig.local"
        if local_cfg.is_file():
            shutil.copy2(local_cfg, tree / ".buckconfig.local")

        cmd = ["sh", str(tree / "scripts" / "flaky.sh")]
        if not args.no_load:
            cmd.append("--load")
        cmd.extend([args.target, args.test, str(args.count)])
        print(f"flake-verify: running {args.target} {args.test} ({args.count} rounds) on origin/main@{short_sha}", flush=True)
        captured_lines: list[str] = []
        with subprocess.Popen(
            cmd,
            cwd=tree,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            errors="replace",
        ) as proc:
            assert proc.stdout is not None
            for line in proc.stdout:
                sys.stdout.write(line)
                sys.stdout.flush()
                captured_lines.append(line)
            returncode = proc.wait()
    captured = "".join(captured_lines)
    status, passed, failed = classify_verify_result(returncode, captured)
    if status == "error":
        print(
            f"\nflake-verify: ERROR on origin/main@{short_sha} (exit {returncode}; {passed} passed, {failed} failed).\n"
            "Could not run the test (build failure, invalid target/filter, or runner error). Do NOT quarantine.",
            file=sys.stderr,
        )
        return 2
    if status == "not_reproduced":
        print(
            f"\nflake-verify: NOT REPRODUCED on origin/main@{short_sha} ({passed}/{passed} passed).\n"
            "Treat the failure on your branch as a deterministic regression and fix it.",
            file=sys.stderr,
        )
        return 1

    today = datetime.date.today().isoformat()
    plat = host_platform()
    load_flag = " --load" if not args.no_load else ""
    print(
        f"\nflake-verify: REPRODUCED on origin/main@{short_sha} ({passed} passed, {failed} failed).\n"
        "Land a standalone quarantine commit directly off origin/main (never inside a feature branch):\n\n"
        "// quarantine:\n"
        f"//   since: {today}\n"
        f"//   main: {short_sha}\n"
        f"//   platforms: {plat}\n"
        f"//   rate: failed within {args.count} rounds{' under --load' if not args.no_load else ''}\n"
        f"//   repro: just flaky{load_flag} --ignored {args.target} {args.test} {args.count}\n"
        "//   symptom: <concise failure symptom>\n"
        '#[ignore = "quarantine: <concise failure symptom>"]\n',
        flush=True,
    )
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)

    p_check = sub.add_parser("check", help="validate all quarantine metadata and ban unclassified ignores/skips")
    p_check.add_argument("--root", default=str(ROOT))
    p_check.add_argument("--tracked", help="path to tracked files list (build/checks/inputs/tracked)")

    p_list = sub.add_parser("list", help="list all quarantined tests sorted by age")
    p_list.add_argument("--root", default=str(ROOT))
    p_list.add_argument("--json", action="store_true")

    p_run = sub.add_parser("run", help="run quarantined tests once on this host")
    p_run.add_argument("--root", default=str(ROOT))
    p_run.add_argument("filter", nargs="?")

    p_probe = sub.add_parser("probe", help="probe every quarantined test for N rounds to spot passing/flaking/broken tests")
    p_probe.add_argument("--root", default=str(ROOT))
    p_probe.add_argument("--rounds", type=int, default=10)
    p_probe.add_argument("--load", action="store_true", help="keep every CPU core busy beside Rust probes")
    p_probe.add_argument("--fail-on-broken", action="store_true")
    p_probe.add_argument("filter", nargs="?")

    p_diff = sub.add_parser("diff-check", help="fail if new quarantines are mixed with non-quarantine changes")
    p_diff.add_argument("--root", default=str(ROOT))
    p_diff.add_argument("--base", default="origin/main")
    p_diff.add_argument("--head", default="HEAD")

    p_verify = sub.add_parser("verify", help="verify whether a failing test reproduces on origin/main")
    p_verify.add_argument("--root", default=str(ROOT))
    p_verify.add_argument("--no-load", action="store_true")
    p_verify.add_argument("--no-fetch", action="store_true")
    p_verify.add_argument("target")
    p_verify.add_argument("test")
    p_verify.add_argument("count", nargs="?", type=int, default=20)

    args = parser.parse_args()
    if args.command == "check":
        return cmd_check(args)
    if args.command == "list":
        return cmd_list(args)
    if args.command == "run":
        return cmd_run_or_probe(args, probe=False)
    if args.command == "probe":
        return cmd_run_or_probe(args, probe=True)
    if args.command == "diff-check":
        return cmd_diff_check(args)
    if args.command == "verify":
        return cmd_verify(args)
    return 2


if __name__ == "__main__":
    sys.exit(main())

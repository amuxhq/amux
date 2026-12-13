#!/usr/bin/env python3
"""Persistent local flake ledger (`just flakes`).

Records `FLAKY SIGNAL` and `CONFIRMED FAIL` events emitted by
`build/test-runner.py` under failing Buck2 test targets (`✗ Fail: ...`) into a
per-machine JSONL file outside any worktree, alongside host load average and
git context. A landing's checks run on the landing host, out of this machine's
sight, so `just land` records a stopped landing's events here from its log
(`record_landing`). That lets developers and agents tell a repeat flake apart
from a one-off local load hiccup without hammering the machine with 50-round
stress tests.

Usage:
    scripts/flake_log.py report [--days 14] [--all] [--test SUBSTR] [--json] [--clear]
    scripts/flake_log.py run -- COMMAND...
"""

from __future__ import annotations

import argparse
from collections import defaultdict
import datetime
import json
import os
from pathlib import Path
import re
import subprocess
import sys

ANSI_RE = re.compile(r"\x1b\[[0-9;]*[a-zA-Z]")
FAIL_TARGET_RE = re.compile(r"✗ Fail:\s+(\S+)")
PASS_TARGET_RE = re.compile(r"✓ Pass:\s+(\S+)")
FLAKY_RE = re.compile(
    r"FLAKY SIGNAL\s+(\S+)\s+\(failed in ([0-9.]+)s,\s+PASSED retry in ([0-9.]+)s;"
)
# A suite split into shards runs as `:integration-0`, `:integration-1` and so
# on, and adding a test can move any other to a different one.
SHARD_RE = re.compile(r"-\d+$")
CONFIRMED_RE = re.compile(r"CONFIRMED FAIL\s+(\S+)\s+\(failed 2/2\)")

ACTIVE_ENV = "AMUX_FLAKE_LOG_ACTIVE"
LOG_PATH_ENV = "AMUX_FLAKE_LOG"


def default_log_path() -> Path | None:
    """Return the per-machine flake log path, or None when logging is disabled."""
    override = os.environ.get(LOG_PATH_ENV)
    if override is not None:
        return Path(override) if override.strip() else None
    if os.environ.get("CI"):
        return None
    if sys.platform == "darwin":
        return Path.home() / "Library/Logs/amux/flakes.jsonl"
    if os.name == "nt":
        base = os.environ.get("LOCALAPPDATA") or str(Path.home())
        return Path(base) / "amux/flakes.jsonl"
    state = os.environ.get("XDG_STATE_HOME") or str(Path.home() / ".local/state")
    return Path(state) / "amux/flakes.jsonl"


def normalize_target(raw: str) -> str:
    if raw.startswith("root//"):
        return raw[len("root"):]
    return raw


def parse_events(text: str) -> list[dict[str, object]]:
    """Extract FLAKY SIGNAL and CONFIRMED FAIL events inside failing Buck2
    test target blocks (`✗ Fail: ...`). Passing targets (such as unit tests of
    test-runner.py itself) are ignored."""
    events: list[dict[str, object]] = []
    current_target: str | None = None
    for raw_line in text.splitlines():
        line = ANSI_RE.sub("", raw_line)
        fail_match = FAIL_TARGET_RE.search(line)
        if fail_match:
            current_target = normalize_target(fail_match.group(1))
            continue
        if PASS_TARGET_RE.search(line) or "Tests finished:" in line:
            current_target = None
            continue
        if current_target is None:
            continue
        flaky_match = FLAKY_RE.search(line)
        if flaky_match:
            events.append({
                "kind": "flaky",
                "target": current_target,
                "test": flaky_match.group(1),
                "failed_s": float(flaky_match.group(2)),
                "retry_s": float(flaky_match.group(3)),
            })
            continue
        confirmed_match = CONFIRMED_RE.search(line)
        if confirmed_match:
            events.append({
                "kind": "confirmed",
                "target": current_target,
                "test": confirmed_match.group(1),
            })
    return events


def _git_info(root: Path) -> tuple[str, str]:
    def run(*args: str) -> str:
        try:
            out = subprocess.check_output(
                ["git", *args],
                cwd=root,
                stderr=subprocess.DEVNULL,
                text=True,
                timeout=5,
            )
            return out.strip()
        except (OSError, subprocess.SubprocessError):
            return ""

    return run("rev-parse", "--abbrev-ref", "HEAD"), run("rev-parse", "--short", "HEAD")


def _loadavg_1m() -> float | None:
    if hasattr(os, "getloadavg"):
        try:
            return round(os.getloadavg()[0], 2)
        except OSError:
            return None
    return None


def record_from_text(
    text: str,
    *,
    root: Path | None = None,
    log_path: Path | None = None,
    source: str = "test",
) -> list[dict[str, object]]:
    """Parse `text` for flake/confirmed-fail lines and append them to the local
    JSONL ledger. Never raises on I/O errors."""
    parsed = parse_events(text)
    if not parsed:
        return []
    repo_root = root or Path.cwd()
    branch, sha = _git_info(repo_root)
    return _append(
        parsed,
        log_path=log_path,
        at=datetime.datetime.now(datetime.timezone.utc),
        source=source,
        loadavg=_loadavg_1m(),
        branch=branch,
        sha=sha,
        worktree=repo_root.name,
    )


def record_landing(
    text: str, *, at: datetime.datetime, branch: str, sha: str, log_path: Path | None = None
) -> list[dict[str, object]]:
    """Record the events in a landing's log, which ran on the landing host:
    its load is not known here, and this machine's would mislead."""
    return _append(parse_events(text), log_path=log_path, at=at, source="landing", loadavg=None, branch=branch, sha=sha)


def _append(
    events: list[dict[str, object]], *, log_path: Path | None, at: datetime.datetime, source: str, **context: object
) -> list[dict[str, object]]:
    path = log_path if log_path is not None else default_log_path()
    if path is None or not events:
        return []
    ts = at.replace(microsecond=0).isoformat().replace("+00:00", "Z")
    enriched = [{"ts": ts, "source": source, **event, **context} for event in events]
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("a", encoding="utf-8") as handle:
            for row in enriched:
                handle.write(json.dumps(row, separators=(",", ":")) + "\n")
    except OSError:
        return []
    return enriched


def load_entries(
    log_path: Path,
    *,
    days: int = 14,
    include_confirmed: bool = False,
    test_filter: str = "",
    now: datetime.datetime | None = None,
) -> list[dict[str, object]]:
    if not log_path.exists():
        return []
    cutoff = None
    if days > 0:
        ref = now or datetime.datetime.now(datetime.timezone.utc)
        cutoff = ref - datetime.timedelta(days=days)
    entries: list[dict[str, object]] = []
    for line in log_path.read_text(encoding="utf-8", errors="replace").splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            row = json.loads(line)
        except json.JSONDecodeError:
            continue
        if not isinstance(row, dict):
            continue
        kind = row.get("kind")
        if not include_confirmed and kind != "flaky":
            continue
        if cutoff is not None:
            ts_raw = row.get("ts")
            if isinstance(ts_raw, str):
                try:
                    ts = datetime.datetime.fromisoformat(ts_raw.replace("Z", "+00:00"))
                    if ts < cutoff:
                        continue
                except ValueError:
                    pass
        if test_filter:
            haystack = f"{row.get('target', '')} {row.get('test', '')}"
            if test_filter not in haystack:
                continue
        entries.append(row)
    # A landing is recorded under the time it was sent, after it has stopped.
    return sorted(entries, key=lambda row: str(row.get("ts", "")))


def format_report(entries: list[dict[str, object]], *, log_path: Path, days: int, include_confirmed: bool) -> str:
    label = "events" if include_confirmed else "flaky signals"
    window = f"last {days}d" if days > 0 else "all time"
    if not entries:
        return f"No local {label} recorded ({window}) in {log_path}."

    grouped: dict[tuple[str, str, str], list[dict[str, object]]] = defaultdict(list)
    for row in entries:
        target = SHARD_RE.sub("", str(row.get("target", "")))
        key = (str(row.get("kind", "")), target, str(row.get("test", "")))
        grouped[key].append(row)

    ordered = sorted(
        grouped.items(),
        key=lambda item: (-len(item[1]), str(item[1][-1].get("ts", "")), item[0]),
    )
    lines = [f"Local {label} ({len(entries)} total across {len(ordered)} test(s), {window}; {log_path}):", ""]
    for (kind, target, test), rows in ordered:
        loads = [float(r["loadavg"]) for r in rows if isinstance(r.get("loadavg"), (int, float))]
        avg_load = f"avg load {sum(loads) / len(loads):.1f}" if loads else "load n/a"
        last_ts = str(rows[-1].get("ts", ""))
        tag = "REPEAT " if len(rows) >= 2 and kind == "flaky" else ""
        kind_tag = f"[{kind}] " if include_confirmed else ""
        lines.append(f"  {len(rows):3d}x  {tag}{kind_tag}{target} :: {test}  (last {last_ts}, {avg_load})")

    lines.append("")
    lines.append("Recent events:")
    for row in entries[-10:]:
        ts = str(row.get("ts", ""))
        kind = str(row.get("kind", ""))
        target = str(row.get("target", ""))
        test = str(row.get("test", ""))
        load = row.get("loadavg")
        load_str = f"load={load}" if isinstance(load, (int, float)) else "load=?"
        if row.get("source") == "landing":
            load_str = "landing"
        branch = str(row.get("branch", ""))
        timing = ""
        if kind == "flaky" and "failed_s" in row and "retry_s" in row:
            timing = f" {row['failed_s']}s->pass {row['retry_s']}s"
        lines.append(f"  {ts}  [{kind}] {target} :: {test}{timing} ({load_str}, {branch})")
    return "\n".join(lines)


def cmd_run(command: list[str], *, source: str) -> int:
    if command[:1] == ["--"]:
        command = command[1:]
    if not command:
        print("flake_log.py run: missing command", file=sys.stderr)
        return 2
    # Interactive human terminals keep Buck2's SuperConsole untouched; nested
    # calls (e.g. `just premerge` -> `just test`) defer to the outer recorder.
    if os.environ.get(ACTIVE_ENV) == "1" or sys.stdout.isatty() or default_log_path() is None:
        return subprocess.call(command)

    env = dict(os.environ, **{ACTIVE_ENV: "1"})
    proc = subprocess.Popen(
        command,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
    )
    assert proc.stdout is not None
    chunks: list[bytes] = []
    try:
        while chunk := proc.stdout.read(4096):
            chunks.append(chunk)
            sys.stdout.buffer.write(chunk)
            sys.stdout.buffer.flush()
    finally:
        rc = proc.wait()
    if rc != 0:
        text = b"".join(chunks).decode("utf-8", errors="replace")
        record_from_text(text, root=Path.cwd(), source=source)
    return rc


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)

    p_report = sub.add_parser("report", help="summarize recorded local flakes")
    p_report.add_argument("--days", type=int, default=14, help="lookback window in days (0 = all)")
    p_report.add_argument("--all", action="store_true", dest="include_confirmed", help="include CONFIRMED FAIL entries")
    p_report.add_argument("--test", default="", help="substring filter on target or test name")
    p_report.add_argument("--json", action="store_true", dest="as_json")
    p_report.add_argument("--clear", action="store_true", help="truncate the local flake log")
    p_report.add_argument("--log", type=Path, default=None)

    p_run = sub.add_parser("run", help="run a test command and record any flakes when non-interactive")
    p_run.add_argument("--source", default="test")
    p_run.add_argument("rest", nargs=argparse.REMAINDER)

    args = parser.parse_args(argv)
    if args.command == "run":
        return cmd_run(args.rest, source=args.source)

    log_path = args.log or default_log_path()
    if log_path is None:
        print("Local flake logging is disabled (CI or empty AMUX_FLAKE_LOG).")
        return 0
    if args.clear:
        log_path.unlink(missing_ok=True)
        print(f"Cleared {log_path}.")
        return 0
    entries = load_entries(
        log_path,
        days=args.days,
        include_confirmed=args.include_confirmed,
        test_filter=args.test,
    )
    if args.as_json:
        print(json.dumps(entries, indent=2))
        return 0
    print(format_report(entries, log_path=log_path, days=args.days, include_confirmed=args.include_confirmed))
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Run `just premerge`: the Buck2 tests and, beside them, the checks that stay scripts.

    premerge.py PATTERN...

`just test PATTERN...` runs every test and repository check in the graph,
each from the cache unless its inputs changed, and its output goes straight
to the terminal. The checks that stay scripts (docs/BUILD.md, "Repository
checks") share nothing with it but Buck2's daemon, which serves concurrent
commands, so they run at the same time, each with its output kept. A line
says when each finishes; at the end, the output of every one that failed is
printed in full, and the run fails if anything did.
"""

import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
JUST = os.environ.get("JUST", "just")
# The repository's Python (scripts/py picks one), for its other scripts;
# scripts/py is a sh script, which Windows can't start directly.
PY = [sys.executable] if os.name == "nt" else [str(ROOT / "scripts/py")]

# The checks that stay scripts, each a recipe of the root justfile, and why
# none is a Buck2 test: each queries Buck2's own graph, which no action of
# that graph can, or reads the checkout as a whole. None runs Cargo here:
# what they need of Cargo they read from a Linux worker's (build/cargo.bzl),
# and the checks that run Cargo are Buck2 tests in the root BUCK file
# (`fmt-check`, `shear`, `deny` and the like), so this machine needs no
# Rust toolchain for any of it.
# Fast Buck2 graph-only checks (`uquery`/`cquery`, no compilation) run
# concurrently ahead of the build/test wave so multi-call queries cannot be
# starved past their 300 s budgets by `--materializations none` vs deferred
# daemon state-sync barriers while a cold `just test` runs for several minutes.
GRAPH_CHECKS = [
    # Each crate's BUCK against its Cargo.toml: a query of Buck2's graph.
    "parity",
    # What ships carries no test crate or feature: a query of the configured graph.
    "shipping-check",
    # Which gated CI job a change runs: that the Apple apps' graphs read
    # nothing only they test outside their globs in build/ci-jobs.toml.
    "ci-jobs-check",
]

SCRIPTS = [
    # Type-check the desktop shipping binaries without test features (rmeta only).
    "shipping-build",
    # Clippy: Buck2 actions, cached like the tests, but a build of every
    # target's clippy output, which `buck2 test` doesn't build.
    "lint",
]

# Every Windows library, binary and test binary, type-checked (`[check]` rmeta
# only, no codegen or linking) on a Linux worker: CI runs Windows' tests only
# when a change reaches what only Windows tests (build/ci-jobs.toml), so a
# change that stops Windows compiling is caught here instead, for every change.
# Uses Buck2's default `deferred` materialization mode so it runs concurrently
# with `just test` and `just lint` without a daemon state-sync stall; CI's
# Windows job runs full linking (`just check-windows`). With no Linux worker in
# reach it is skipped and says so, as the linux-only tests are.
WINDOWS = "check-windows-types"
WINDOWS_SHIPPING = "shipping-build-windows"

# On Windows, clippy for Linux too, on a Linux worker: `lint` there lints
# Windows' build, which leaves out every `cfg(unix)` item, so a warning only
# Linux's build has would pass here and fail the land. A Mac or a Linux
# machine lints as it always has, since Linux's or its own build there holds
# the Unix code. Skipped with no Linux worker in reach, as check-windows-types is.
LINUX_LINT = ("lint-linux", ["lint", "--target-platforms", "root//build/platforms:linux-testing-dev"])

# Every Swift module of the iPhone app and the Mac app, their packages and
# their test bundles, compiled but not linked or run (`just apple-build`):
# CI builds the apps only for a change it judges theirs (build/ci-jobs.toml),
# and a change to the Rust or the protocol beneath them can break their
# Swift without touching a file of theirs. Runs immediately after the main
# test/lint wave so its `-c amux.uniffi_swift_host=true` and `--materializations
# none` flags never serialize Buck2's daemon against `just test`, and so
# `macos-testing-dev` is already warm for `uniffi-swift`. Off a Mac those
# graphs don't configure, so it is skipped and says so.
APPLE = "apple-build"


def main(patterns: list[str]) -> int:
    # Each check by name, with the recipe and arguments that run it.
    scripts = [(name, [name]) for name in SCRIPTS]
    post_scripts: list[tuple[str, list[str]]] = []
    # Where actions go (whether the build host is in reach, on a Mac) is
    # decided once, here, and every recipe below is told it rather than
    # asking again: one that found the host gone mid-run would switch the
    # mode and restart Buck2's daemon under the rest (scripts/buck-config.py).
    mode = subprocess.run(
        [*PY, str(ROOT / "scripts/buck-config.py"), "decide"],
        cwd=ROOT, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, text=True, check=True,
    ).stdout.strip()
    # Prevent parallel `git` calls (`just`, `inputs.py`, `ci_jobs.py`) from
    # refreshing `.git/index`, which otherwise forces Buck2 to serialize
    # concurrent `cquery`/`uquery` checks behind long-running test builds.
    # AMUX_FLAKE_LOG_ACTIVE=1 avoids double-recording when `just test` runs
    # inside `premerge` (which records from `tests_log` below).
    env = dict(os.environ, AMUX_BUCK_MODE=mode, GIT_OPTIONAL_LOCKS="0", AMUX_FLAKE_LOG_ACTIVE="1")
    reach: list[bool] = []

    def linux() -> bool:
        """Whether a Linux worker is in reach, asked once and only if needed."""
        if not reach:
            asked = subprocess.run([*PY, str(ROOT / "scripts/buck-config.py"), "linux"], cwd=ROOT, env=env, stdin=subprocess.DEVNULL)
            reach.append(asked.returncode == 0)
        return reach[0]

    if linux():
        scripts.append((WINDOWS, [WINDOWS]))
        if os.name != "nt":
            scripts.append((WINDOWS_SHIPPING, [WINDOWS_SHIPPING]))
    else:
        print(f"premerge: {WINDOWS} skipped: no Linux worker is in reach to build Windows on", flush=True)
    if os.name == "nt":
        if linux():
            scripts.append(LINUX_LINT)
        else:
            print(f"premerge: {LINUX_LINT[0]} skipped: no Linux worker is in reach to lint Linux's build on", flush=True)
    if sys.platform == "darwin":
        post_scripts.append((APPLE, [APPLE]))
    else:
        print(f"premerge: {APPLE} skipped: the Apple apps' Swift compiles only on a Mac", flush=True)
    started = time.monotonic()
    wall_start = time.time()
    # What the check targets read from outside the checkout is written now,
    # before any Buck2 command starts, so `just test` below, which writes it
    # too, finds nothing left to change. Buck2's daemon runs two commands at
    # once only while they see the same files: a write after clippy's build
    # has started holds the tests until that build ends.
    subprocess.run([*PY, str(ROOT / "build/checks/inputs.py")], cwd=ROOT, env=env, check=True, stdin=subprocess.DEVNULL)
    logs = Path(tempfile.mkdtemp(prefix="premerge-"))
    running: dict[str, tuple[subprocess.Popen, Path, float]] = {}
    tests: subprocess.Popen | None = None

    def stop(signum, _frame):
        for child, _, _ in running.values():
            child.terminate()
        if tests is not None:
            tests.terminate()
        sys.exit(128 + signum)

    signal.signal(signal.SIGTERM, stop)
    signal.signal(signal.SIGINT, stop)

    failed: list[tuple[str, list[str], Path | None, int, float, bool]] = []
    outcomes: list[dict[str, object]] = []
    graph_scripts = [(name, [name]) for name in GRAPH_CHECKS]
    recipes_by_name = {name: recipe for name, recipe in [*graph_scripts, *scripts, *post_scripts]}

    def _poll_finished() -> None:
        for name, (child, log, since) in list(running.items()):
            if child.poll() is None:
                continue
            del running[name]
            took = time.monotonic() - since
            recipe = recipes_by_name[name]
            if child.returncode == 0:
                print(f"premerge: {name} passed ({took:.1f} s)", flush=True)
                outcomes.append({
                    "name": name,
                    "ok": True,
                    "exit_code": 0,
                    "elapsed_s": round(took, 2),
                    "rerun": " ".join(["just", *recipe]),
                })
            else:
                print(f"premerge: {name} FAILED (exit {child.returncode}, {took:.1f} s); its output follows the tests", flush=True)
                failed.append((name, recipe, log, child.returncode, took, True))

    for name, recipe in graph_scripts:
        log = logs / f"{name}.log"
        with log.open("wb") as out:
            child = subprocess.Popen([JUST, *recipe], cwd=ROOT, env=env, stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
        running[name] = (child, log, time.monotonic())
    while running:
        _poll_finished()
        if running:
            time.sleep(0.05)

    for name, recipe in scripts:
        log = logs / f"{name}.log"
        with log.open("wb") as out:
            child = subprocess.Popen([JUST, *recipe], cwd=ROOT, env=env, stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
        running[name] = (child, log, time.monotonic())
    tests_log = logs / "tests.log"
    tests_started = time.monotonic()
    tests = subprocess.Popen(
        [JUST, "test", *patterns],
        cwd=ROOT,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        stdin=subprocess.DEVNULL,
    )

    def _tee_tests() -> None:
        assert tests.stdout is not None
        with tests_log.open("wb") as sink:
            while chunk := tests.stdout.read(4096):
                sink.write(chunk)
                sink.flush()
                sys.stdout.buffer.write(chunk)
                sys.stdout.buffer.flush()

    tee_thread = threading.Thread(target=_tee_tests, daemon=True)
    tee_thread.start()

    tests_rc: int | None = None
    tests_took: float | None = None
    while running or tests_rc is None:
        _poll_finished()
        if tests_rc is None:
            polled = tests.poll()
            if polled is not None:
                tests_rc = polled
                tests_took = time.monotonic() - tests_started
        if running or tests_rc is None:
            time.sleep(0.1)
    tee_thread.join(timeout=10)
    assert tests_took is not None
    tests_cmd = ["test", *patterns]
    if tests_rc == 0:
        outcomes.append({
            "name": " ".join(["just", *tests_cmd]),
            "ok": True,
            "exit_code": 0,
            "elapsed_s": round(tests_took, 2),
            "rerun": " ".join(["just", *tests_cmd]),
        })
    else:
        failed.append((" ".join(["just", *tests_cmd]), tests_cmd, tests_log, tests_rc, tests_took, False))
        _record_local_flakes(tests_log)

    for name, recipe in post_scripts:
        log = logs / f"{name}.log"
        with log.open("wb") as out:
            child = subprocess.Popen([JUST, *recipe], cwd=ROOT, env=env, stdout=out, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
        running[name] = (child, log, time.monotonic())
    while running:
        _poll_finished()
        if running:
            time.sleep(0.05)

    # Where the tests' time went (build/checks/timing.py), so a landing's
    # log says it for the build host too.
    ours = [log for log in (ROOT / "buck-out/v2/log").glob("*_test_*_events.pb.zst") if log.stat().st_mtime >= wall_start]
    if ours:
        newest = max(ours, key=lambda log: log.stat().st_mtime)
        try:
            subprocess.run([*PY, str(ROOT / "build/checks/timing.py"), str(newest)], cwd=ROOT, env=env, stdin=subprocess.DEVNULL, timeout=300)
        except subprocess.TimeoutExpired:
            print("timing: no summary (it took over five minutes)", flush=True)

    for name, recipe, log, rc, took, replay_log in failed:
        first_errors: list[str] = []
        if log is not None and log.exists():
            text = log.read_text(errors="replace")
            if replay_log:
                print(f"\n==== premerge: {name} failed ====", flush=True)
                sys.stdout.write(text)
            first_errors = _extract_first_errors(text)
        outcomes.append({
            "name": name,
            "ok": False,
            "exit_code": rc,
            "elapsed_s": round(took, 2),
            "rerun": " ".join(["just", *recipe]),
            "log": str(log) if log is not None else None,
            "first_errors": first_errors,
        })
    took = time.monotonic() - started
    _write_summary(ROOT / "target/premerge-summary.json", ok=not failed, elapsed_s=took, checks=outcomes)
    if failed:
        print(f"\npremerge: FAILED after {took:.0f} s ({len(failed)} failing):", flush=True)
        for item in [o for o in outcomes if not o["ok"]][:6]:
            print(f"  - {item['name']} (exit {item['exit_code']}): rerun `{item['rerun']}`", flush=True)
            for err in item.get("first_errors", [])[:2]:
                print(f"      {err}", flush=True)
        print("  summary: target/premerge-summary.json", flush=True)
        return 1
    print(f"premerge: passed in {took:.0f} s (summary: target/premerge-summary.json)", flush=True)
    return 0


_ERROR_LINE = re.compile(r"(error(\[E\d+\])?:|FAILED|✗ Fail:|warning:|BUILD ERRORS|panicked at)", re.IGNORECASE)


def _extract_first_errors(text: str, limit: int = 3) -> list[str]:
    hits: list[str] = []
    for line in text.splitlines():
        stripped = line.strip()
        if stripped and _ERROR_LINE.search(stripped):
            hits.append(stripped[:200])
            if len(hits) >= limit:
                break
    if not hits:
        for line in reversed(text.splitlines()):
            stripped = line.strip()
            if stripped:
                hits.append(stripped[:200])
                break
    return hits


def _record_local_flakes(tests_log: Path) -> None:
    try:
        sys.path.insert(0, str(ROOT / "scripts"))
        import flake_log
        if tests_log.exists():
            flake_log.record_from_text(
                tests_log.read_text(encoding="utf-8", errors="replace"),
                root=ROOT,
                source="premerge",
            )
    except Exception:
        pass


def _write_summary(path: Path, *, ok: bool, elapsed_s: float, checks: list[dict[str, object]]) -> None:
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        payload = {
            "ok": ok,
            "elapsed_s": round(elapsed_s, 2),
            "checks": checks,
        }
        path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    except OSError:
        pass


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

#!/usr/bin/env python3
"""Run one of amux's nightly checks: what no push or landing waits for.

    nightly.py KIND [MODEL...]

KIND is one of:

    models    the protocol models at their CI and nightly bounds (`just
              models-nightly`); model names, the modules of the models'
              integration tests, narrow it to those models
    address   the tests that reach unsafe code and C under the address
              sanitizer (`just sanitize address`)
    thread    the same under the thread sanitizer (`just sanitize thread`)
    devices   the simulated life of the Mac engine's devices, from ten
              thousand seeds, others each night, where a change runs two hundred
    fuzz      bounded fuzz smoke run across every fuzz target (`just fuzz-smoke`)
    quarantine  re-probe every quarantined flaky test across 10 rounds to
                spot healed (`10/10`) and hard-broken (`0/10`) tests

These look for faults rarer than a change should wait on, and take longer:
the models are exhaustive searches that run for hours. The quarantine probe
and the devices build through Buck2, so they need a Linux worker in reach, as
`just test` does. The deep checks workflow
(.github/workflows/deep.yml) runs each kind on `nova` at low priority, and
the models one job per model. Run one here with the same command to reproduce a job.

Every step runs whichever failed before it, and the run ends with one line
naming the kind and the steps that failed, exiting non-zero if any did.
"""

from __future__ import annotations

import argparse
import datetime
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

# The devices run in slices, each short enough for the time one test may take.
SLICE, SLICES = 1_000, 10
FIRST_SEED = datetime.date.today().toordinal() * SLICE * SLICES

# Each kind's steps: a name and the command, run from the checkout.
KINDS: dict[str, list[tuple[str, list[str]]]] = {
    "models": [
        ("the models at their CI and nightly bounds", ["just", "models-nightly"]),
    ],
    "address": [
        ("the address sanitizer", ["just", "sanitize", "address"]),
    ],
    "thread": [
        ("the thread sanitizer", ["just", "sanitize", "thread"]),
    ],
    "devices": [
        (
            f"the Mac engine's devices from seed {first}",
            ["env", f"FIRST={first}", f"SEEDS={SLICE}", "scripts/buck2", "run", "//crates/vm-devices:integration"],
        )
        for first in range(FIRST_SEED, FIRST_SEED + SLICE * SLICES, SLICE)
    ],
    "fuzz": [
        ("the fuzz targets", ["just", "fuzz-smoke", "--seconds", "15"]),
    ],
    "quarantine": [
        ("re-probing quarantined tests", ["scripts/py", "scripts/quarantine.py", "probe", "--load", "--rounds", "10", "--fail-on-broken"]),
    ],
}


def say(what: str) -> None:
    print(f"{datetime.datetime.now().isoformat(timespec='seconds')} nightly: {what}", flush=True)


def run(kind: str, models: list[str]) -> int:
    commit = subprocess.run(["git", "rev-parse", "HEAD"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    say(f"{kind} at {commit[:12] or 'an unknown commit'}")
    failed = []
    for name, command in KINDS[kind]:
        command = command + models
        say(f"{name}: {' '.join(command)}")
        started = datetime.datetime.now()
        status = subprocess.run(command, cwd=ROOT, stdin=subprocess.DEVNULL).returncode
        took = datetime.datetime.now() - started
        say(f"{name}: {'passed' if status == 0 else f'failed (exit {status})'} after {str(took).split('.')[0]}")
        if status != 0:
            failed.append(name)
    if failed:
        say(f"{kind} FAILED: {'; '.join(failed)}")
        return 1
    say(f"{kind} passed")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("kind", choices=sorted(KINDS))
    parser.add_argument("models", nargs="*", metavar="MODEL", help="with models, the models to check")
    args = parser.parse_args()
    if args.models and args.kind != "models":
        parser.error("only the models kind takes model names")
    return run(args.kind, args.models)


if __name__ == "__main__":
    sys.exit(main())

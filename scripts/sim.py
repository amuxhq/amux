#!/usr/bin/env python3
"""Walk the testnet's simulated stories by seed.

Runs the `simnet` crate's tests, which are the stories that run on the
simulated net, under TESTNET_MODE=simulated: a few seeds per story by
default, `--seeds N` for N of them, `--seed N` for exactly one (how a
failing seed is reproduced). Names after the options narrow the run to the
stories whose test names contain them.
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import subprocess
import sys

import workspace_crates


ROOT = Path(__file__).resolve().parents[1]
SIMULATED = "simulated"
# The crate whose tests are the simulated net's stories and its own tests
# (//crates/simnet:simulated is the same selection under Buck2).
STORIES = "simnet"


def walk(seed: int | None, seeds: int | None, filters: list[str]) -> int:
    """Runs the simulated stories; returns nextest's exit status."""
    env = dict(os.environ, TESTNET_MODE=SIMULATED)
    env.pop("TESTNET_SEED", None)
    env.pop("TESTNET_SEEDS", None)
    if seed is not None:
        env["TESTNET_SEED"] = str(seed)
    if seeds is not None:
        env["TESTNET_SEEDS"] = str(seeds)
    # The whole workspace's scope, as every other Cargo test run here builds
    # with, so the stories reuse that build: naming the package instead
    # unifies the dependencies' features differently and rebuilds every
    # workspace crate beneath it. The filter below picks which tests run,
    # not which crates build, so on Windows the crates that do not build
    # there are left out of the workspace.
    command = ["cargo", "nextest", "run", "--locked", "--no-fail-fast", "--workspace"]
    command += workspace_crates.excluded_here()
    command += ["-E", f"package({STORIES})"]
    # Each story's output whole as it ends, unindented, so its walked line
    # reads as the story printed it; the stories still run side by side.
    command += ["--success-output", "immediate", "--failure-output", "immediate", "--no-output-indent"]
    if seeds is not None:
        command += ["--profile", "seeds"]
    command += ["--", *filters]
    shown = ["TESTNET_MODE=simulated"] + [f"{k}={env[k]}" for k in ("TESTNET_SEED", "TESTNET_SEEDS") if k in env]
    print("$", *shown, *command, flush=True)
    return subprocess.run(command, cwd=ROOT, env=env).returncode


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    which = parser.add_mutually_exclusive_group()
    which.add_argument("--seed", type=int, help="run exactly this seed")
    which.add_argument("--seeds", type=int, help="run this many seeds from 0")
    parser.add_argument("filters", nargs="*", help="run only stories whose test names contain one of these")
    arguments = parser.parse_args()
    return walk(arguments.seed, arguments.seeds, arguments.filters)


if __name__ == "__main__":
    sys.exit(main())

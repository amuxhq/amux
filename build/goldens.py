#!/usr/bin/env python3
"""Re-record the goldens: `just goldens [TARGET...]`.

A golden test compares what the code draws or emits with a file committed
beside it, and rewrites the file instead when its update switch is set. Under
`just test` the tests run in NativeLink's sandbox, where nothing they write
reaches the checkout, and no switch is set (scripts/no-update-flags.sh). This
runs the named test targets with `buck2 run` instead: the same runner, here,
from the checkout's root, with every update switch on, so each golden is
rewritten where it is committed. Review the diff, then commit it; the next
`just test` reruns only the tests that read what changed.

With no targets it re-records the goldens of the interpreters, the terminal
client and the views; on Windows, which does not build the terminal client,
those of the interpreters and the views. `//crates/testnet:terminal-journeys` re-records every
terminal journey; `just journey terminal NAME` with `UPDATE_JOURNEY_GOLDENS=1`
re-records one, and the phone's journeys keep `just ios`.
"""

import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import workspace_crates  # noqa: E402

# scripts/buck2 is a shell script, which Windows can't start itself.
BUCK2 = (["sh"] if os.name == "nt" else []) + [str(ROOT / "scripts/buck2")]

# Each crate's switch; setting them all is harmless, since each test reads
# only its own.
SWITCHES = {
    "INTERPRET_UPDATE_GOLDENS": "1",
    "UPDATE_GOLDENS": "1",
    "UI_VIEW_UPDATE_GOLDENS": "1",
    "UPDATE_JOURNEY_GOLDENS": "1",
}

DEFAULT_TARGETS = [
    "//crates/interpret:unit",
    "//crates/interpret:integration",
    "//crates/tui:unit",
    "//crates/tui:integration",
    "//crates/ui-format:unit",
    "//crates/app-core:integration",
]
# Where goldens are committed: beside each crate's tests, and the terminal
# journeys' screens.
GOLDENS = ["crates", "journeys/goldens/terminal"]


def default_targets() -> list[str]:
    """DEFAULT_TARGETS this machine builds: on Windows, none of a crate it
    cannot build, which Buck2 would refuse to run."""
    if os.name != "nt":
        return DEFAULT_TARGETS
    left_out = workspace_crates.unix_only(workspace_crates.crates())
    return [target for target in DEFAULT_TARGETS if target.removeprefix("//crates/").split(":")[0] not in left_out]


def main() -> int:
    targets = sys.argv[1:] or default_targets()
    env = dict(os.environ, **SWITCHES)
    failed = []
    for target in targets:
        print(f"goldens: {target}", flush=True)
        if subprocess.run([*BUCK2, "run", target], cwd=ROOT, env=env).returncode != 0:
            failed.append(target)
    changed = subprocess.run(
        ["git", "status", "--short", "--", *GOLDENS], cwd=ROOT, capture_output=True, text=True
    ).stdout
    print("\nchanged:\n" + (changed or "  nothing\n"), end="")
    if failed:
        # A test that re-records still fails when what it checks beside the
        # golden is wrong.
        print(f"goldens: failed in {', '.join(failed)}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

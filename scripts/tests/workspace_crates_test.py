"""Which crates a Windows Cargo run leaves out (scripts/workspace_crates.py),
judged from a table shaped as build/crates.bzl's."""

import importlib.util
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent.parent


def load(name: str):
    spec = importlib.util.spec_from_file_location(name, SCRIPTS / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


workspace_crates = load("workspace_crates")


def crate(deps=(), when=None, dev=()):
    return {"version": "0.1.0", "deps": list(deps), "when": when or {}, "optional": {}, "dev": list(dev)}


class UnixOnlyTest(unittest.TestCase):
    def test_the_terminal_and_what_needs_it_everywhere_are_left_out(self):
        table = {
            "os": crate(),
            "tui": crate(["//crates/os:os"], {"cfg(unix)": ["//third-party/rust:libc"]}),
            "shot": crate(["//crates/tui:tui"]),
            "bench": crate(["//crates/shot:shot"]),
            "checks": crate(dev=["//crates/tui:tui"]),
            # Takes it only on Unix, so it builds for Windows without it.
            "amux": crate(["//crates/os:os"], {"cfg(unix)": ["//crates/tui:tui"]}),
        }
        self.assertEqual(workspace_crates.unix_only(table), {"tui", "shot", "bench", "checks"})


if __name__ == "__main__":
    unittest.main()

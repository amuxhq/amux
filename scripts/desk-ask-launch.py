#!/usr/bin/env python3
"""Open a built Mac app, the argument, as the daemon does when a device asks this Mac to
pair, and check that it shows no window and quits once nobody asks.

Two daemons of the checkout's own build run on installations of their own, and
one asks the other. The app is opened hidden, so a window it wrongly made would
not show on the desktop either; only its Dock icon comes and goes."""

from pathlib import Path
from tempfile import TemporaryDirectory
import os
import re
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
APP = Path(sys.argv[1]).resolve()
AMUX = ROOT / ".wt/build/amux"
# As `open` in crates/amux/src/mac_app.rs opens the released app, and hidden.
OPEN = ["/usr/bin/open", "-g", "-F", "-j", "--env", "AMUX_OPENED_FOR_ASK=1"]
WINDOWS = """
import CoreGraphics
import Foundation
let pid = Int(CommandLine.arguments[1])!
let all = CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as! [[String: Any]]
print(all.filter { $0[kCGWindowOwnerPID as String] as? Int == pid && $0[kCGWindowLayer as String] as? Int == 0 }.count)
"""


class Installation:
    def __init__(self, root: Path, name: str):
        self.root = root / name
        (self.root / "home").mkdir(parents=True)
        self.config = self.root / "config.toml"
        self.config.write_text(
            f'host_name = "{name}"\nroot = "{self.root / "data"}"\n'
            'supervisor = true\nupdates = "manual"\nkeep_awake = false\ntelemetry = false\n'
        )
        self.env = {key: value for key, value in os.environ.items() if not key.startswith("AMUX_")} | {
            "HOME": str(self.root / "home"),
            "AMUX_CONFIG": str(self.config),
            "AMUX_TEST_DISCOVERY_MODE": "disabled",
        }
        subprocess.run([AMUX, "server", "start"], env=self.env, check=True, stdout=subprocess.DEVNULL)

    def pair(self, *target: str) -> subprocess.Popen:
        return subprocess.Popen(
            [AMUX, "pair", *target], env=self.env, text=True,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        )

    def ask(self, address: str) -> subprocess.Popen:
        asking, said = self.pair(address), ""
        while "[y/N]" not in said:
            read = asking.stdout.read(1)
            if not read:
                raise SystemExit(f"could not ask {address}: {said}")
            said += read
        return asking

    def address(self) -> str:
        said = self.pair()
        for line in said.stdout:
            if found := re.search(r"amux pair \S+:(\d+)", line):
                said.terminate()
                return f"127.0.0.1:{found[1]}"
        raise SystemExit("amux pair printed no address")

    def stop(self):
        subprocess.run([AMUX, "server", "stop"], env=self.env, stdout=subprocess.DEVNULL)


def running() -> int | None:
    found = subprocess.run(
        ["/usr/bin/pgrep", "-f", str(APP / "Contents/MacOS/Amux")], capture_output=True, text=True)
    return int(found.stdout.split()[0]) if found.stdout else None


def until(what: str, check, seconds: float = 15):
    end = time.monotonic() + seconds
    while not (found := check()):
        if time.monotonic() > end:
            raise SystemExit(f"never saw {what}")
        time.sleep(0.1)
    return found


def main():
    if running():
        raise SystemExit(f"{APP} is already running; quit it first")
    with TemporaryDirectory(prefix="amux-ask-") as dir:
        root = Path(dir).resolve()
        source = root / "windows.swift"
        source.write_text(WINDOWS)
        subprocess.run(["/usr/bin/xcrun", "swiftc", source, "-o", root / "windows"], check=True)

        def windows(pid: int) -> int:
            return int(subprocess.run([root / "windows", str(pid)], capture_output=True, text=True, check=True).stdout)

        studio, laptop = Installation(root, "studio"), Installation(root, "laptop")
        try:
            address = studio.address()
            asking = laptop.ask(address)
            print("- laptop asks studio to pair, and waits")

            environment = ["--env", f"AMUX_CONFIG={studio.config}"]
            subprocess.run([*OPEN, *environment, APP], check=True)
            pid = until("the app running", running)
            for _ in range(8):
                time.sleep(0.5)
                assert running() == pid, "the app quit while the ask waited"
                assert windows(pid) == 0, "the app made a window"
            print("- the app opened for it, and made no window in four seconds")

            asking.terminate()
            until("the app quit once laptop stopped asking", lambda: not running())
            print("- laptop stopped asking, and the app quit")

            time.sleep(11)  # A device rests ten seconds after an ask that came to nothing.
            asking = laptop.ask(address)
            subprocess.run([*OPEN, *environment, APP], check=True)
            pid = until("the app running again", running)
            time.sleep(2)
            assert windows(pid) == 0, "the app made a window"
            subprocess.run(["/usr/bin/open", "-g", APP], check=True)
            until("a window, opening the app as the Dock does", lambda: windows(pid) > 0)
            asking.terminate()
            time.sleep(3)
            assert running() == pid, "the app quit under the person who opened it"
            print("- opened by a person it has its window, and stays once laptop stopped asking")
        finally:
            if pid := running():
                os.kill(pid, 15)
            laptop.stop()
            studio.stop()
    print("ask-launch: passed")


if __name__ == "__main__":
    main()

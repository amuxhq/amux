"""Run the desktop app, or run it where nobody sees it.

`just desk run` opens the app on this checkout's own amux. `just desk unseen
STEPS` runs the same app with its windows off every display, on a net made
for the run (crates/desk-app/world.json, or another topology with `--world`),
and takes both down when it ends. `--here` runs it on the amux AMUX_CONFIG
names instead, and leaves that as it was. The net's first host is as one set
up long ago; with `--new` the app opens on setting up.
"""

from __future__ import annotations

import json
import os
import signal
import socket
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# The sh scripts, which Windows can't start itself.
SH = ["sh"] if os.name == "nt" else []
WORLD = ROOT / "crates/desk-app/world.json"


def built(target: str) -> Path:
    command = [*SH, str(ROOT / "scripts/built"), target]
    done = subprocess.run(command, cwd=ROOT, check=False, capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(f"{done.stderr}\ndesk: {target} was not built")
    return Path(done.stdout.strip())


def run(arguments: list[str]) -> int:
    """The app in the foreground, on this checkout's amux and no other."""
    if not os.environ.get("AMUX_CONFIG"):
        sys.exit("desk: AMUX_CONFIG names no amux: run this in a tree made by wt")
    amux = str(ROOT / ".wt/build/amux")
    quiet = {"stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    if os.name == "nt" and os.path.exists(amux):
        # Windows lets nobody write over a program that runs.
        subprocess.run([amux, "server", "stop"], check=False, **quiet)
    subprocess.run(["just", "build"], cwd=ROOT, check=True)
    if subprocess.run([amux, "status"], check=False, **quiet).returncode != 0:
        subprocess.run([amux, "server", "start"], check=True)
    if sys.platform == "darwin":
        app = built("//apps/apple:AmuxDesk") / "Contents/MacOS/AmuxDesk"
    else:
        app = built("//crates/desk-app:desk-app-bin")
    return subprocess.run([str(app), *arguments], check=False).returncode


def ask(control: str, request: dict[str, object]) -> None:
    host, port = control.rsplit(":", 1)
    with socket.create_connection((host, int(port)), timeout=20) as door:
        door.sendall(json.dumps(request).encode() + b"\n")
        reply = json.loads(door.makefile().readline())
    if "ok" not in reply:
        sys.exit(f"desk: the net refused {request}: {reply}")


def unseen(arguments: list[str]) -> int:
    world, here, new = WORLD, False, False
    while arguments and arguments[0] in ("--world", "--here", "--new"):
        match arguments.pop(0):
            case "--here":
                here = True
            case "--new":
                new = True
            case _:
                world = Path(arguments.pop(0))
    app = built("//crates/desk-app:desk-unseen")
    if here:
        return subprocess.run([str(app), *arguments], check=False).returncode
    env = dict(os.environ, TESTNET_BINARIES=str(built("//crates/provider-fakes:binaries")))
    testnet = built("//crates/testnet:testnet-bin")
    with tempfile.TemporaryFile() as log:
        # Stopped politely, this leaves by the same door as at its end.
        signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
        net = subprocess.Popen(
            [str(testnet), "serve", str(world)],
            env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=log, text=True,
        )
        try:
            ready = net.stdout.readline()
            if not ready:
                log.seek(0)
                sys.exit(f"desk: the net did not start\n{log.read().decode(errors='replace')}")
            ready = json.loads(ready)
            host = ready["hosts"][0]
            if not new:
                ask(ready["control"], {"SetUp": {"host": host["name"]}})
            env = dict(os.environ, AMUX_CONFIG=host["config"])
            return subprocess.run([str(app), *arguments], env=env, check=False).returncode
        finally:
            net.terminate()
            try:
                net.wait(timeout=20)
            except subprocess.TimeoutExpired:
                net.kill()


def main() -> int:
    does = {"run": run, "unseen": unseen}
    name, *rest = sys.argv[1:] or [""]
    if name not in does:
        print(__doc__, file=sys.stderr)
        return 2
    return does[name](rest)


if __name__ == "__main__":
    sys.exit(main())

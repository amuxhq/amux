"""Run the desktop app, or run it where nobody sees it.

`just desk run` opens the app on this checkout's own amux, and `just desk run
--net` on a net made for the run, with agents that play a script. `just desk
unseen STEPS` runs the same app with its windows off every display, always on
such a net unless `--here` says this checkout's amux.

For a made net, `--world FILE` takes another topology than
crates/desk-app/world.json. Its first host is as one set up long ago; with
`--new` the app opens on setting up. `--first HOME`, unseen only, is as on a
machine whose person has that folder for a home: with no amux in it yet, the
app installs this checkout's, from a feed made for the run, and one an earlier
run left there is installed but not running. `--fast` is the app compiled as a release
is: for films, where a slow build draws too few frames to see what moves.
"""

from __future__ import annotations

import argparse
import contextlib
import json
import os
import platform
import signal
import socket
import subprocess
import sys
import tempfile
from collections.abc import Iterator
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# The sh scripts, which Windows can't start itself.
SH = ["sh"] if os.name == "nt" else []
HOST = "macos" if sys.platform == "darwin" else "windows"
if HOST == "windows" and platform.machine().lower() in ("arm64", "aarch64"):
    HOST = "windows-arm64"
# As a release is compiled, with what drives it.
FAST = [f"--target-platforms=root//build/platforms:{HOST}-testing-release"]
WORLD = ROOT / "crates/desk-app/world.json"


def built(target: str, *options: str) -> Path:
    command = [*SH, str(ROOT / "scripts/built"), target, *options]
    done = subprocess.run(command, cwd=ROOT, check=False, capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(f"{done.stderr}\ndesk: {target} was not built")
    return Path(done.stdout.strip())


def ask(control: str, request: dict[str, object] | str) -> None:
    host, port = control.rsplit(":", 1)
    with socket.create_connection((host, int(port)), timeout=20) as door:
        door.sendall(json.dumps(request).encode() + b"\n")
        reply = json.loads(door.makefile().readline())
    if "ok" not in reply:
        sys.exit(f"desk: the net refused {request}: {reply}")


@contextlib.contextmanager
def net(world: Path, new: bool) -> Iterator[tuple[str, str]]:
    """A net that lasts as long as this: the config of its first host, and
    where it is told what to do."""
    env = dict(os.environ, TESTNET_BINARIES=str(built("//crates/provider-fakes:binaries")))
    testnet = built("//crates/testnet:testnet-bin")
    with tempfile.TemporaryFile() as log:
        # Stopped politely, this leaves by the same door as at its end.
        signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
        serving = subprocess.Popen(
            [str(testnet), "serve", str(world)],
            env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=log, text=True,
        )
        ready = None
        try:
            line = serving.stdout.readline()
            if not line:
                log.seek(0)
                sys.exit(f"desk: the net did not start\n{log.read().decode(errors='replace')}")
            ready = json.loads(line)
            first = json.loads(world.read_text())["hosts"][0]["name"]
            host = next(it for it in ready["hosts"] if it["name"] == first)
            if not new:
                ask(ready["control"], {"SetUp": {"host": host["name"]}})
            yield host["config"], ready["control"]
        finally:
            if ready is None:
                serving.terminate()
            else:
                # Asked, since Windows ends what it terminates on the spot, and
                # an amux that the net has supervised would go on without it.
                # One that ends by itself already may not answer.
                with contextlib.suppress(OSError, ValueError):
                    ask(ready["control"], "Shutdown")
            try:
                serving.wait(timeout=20)
            except subprocess.TimeoutExpired:
                serving.kill()


@contextlib.contextmanager
def own() -> Iterator[tuple[str, str]]:
    """The config of this checkout's amux and no other, running; nothing
    tells it what to do."""
    config = os.environ.get("AMUX_CONFIG")
    if not config:
        sys.exit("desk: AMUX_CONFIG names no amux: run this in a tree made by wt")
    amux = str(ROOT / ".wt/build/amux")
    quiet = {"stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    if os.name == "nt" and os.path.exists(amux):
        # Windows lets nobody write over a program that runs.
        subprocess.run([amux, "server", "stop"], check=False, **quiet)
    subprocess.run(["just", "build"], cwd=ROOT, check=True)
    if subprocess.run([amux, "status"], check=False, **quiet).returncode != 0:
        subprocess.run([amux, "server", "start"], check=True)
    yield config, ""


@contextlib.contextmanager
def first(home: Path) -> Iterator[None]:
    """A person's home, and the feed amux is installed from there. An amux
    that was started in it is stopped."""
    with tempfile.TemporaryDirectory() as folder:
        world = Path(folder) / "world.json"
        world.write_text('{"hosts": [{"name": "feed", "supervised": true}]}')
        with net(world, True) as (config, control):
            release = {"version": "9.9.9", "channel": "stable", "rollout": None, "broken": False}
            ask(control, {"Release": release})
            feed = next(
                line for line in Path(config).read_text().splitlines()
                if line.startswith("releases_url")
            )
            own = home / ".config/amux/config.toml"
            own.parent.mkdir(parents=True, exist_ok=True)
            # Its root is named, so that no command given this config can reach
            # the amux of whoever runs this. With no supervisor nothing starts
            # it again, or as they log in.
            root = json.dumps(str(home / "amux"))
            own.write_text(
                f"root = {root}\n{feed}\n"
                "supervisor = false\nkeep_awake = false\ntelemetry = false\n"
            )
            try:
                yield
            finally:
                amux = home / ".amux/bin" / ("amux.exe" if os.name == "nt" else "amux")
                if amux.exists():
                    stop = [str(amux), "--config", str(own), "server", "stop"]
                    env = dict(os.environ, HOME=str(home), USERPROFILE=str(home))
                    subprocess.run(stop, env=env, check=False)


def main() -> int:
    parser = argparse.ArgumentParser(
        prog="just desk", description=__doc__, formatter_class=argparse.RawTextHelpFormatter
    )
    parser.add_argument("how", choices=["run", "unseen"])
    on = parser.add_mutually_exclusive_group()
    on.add_argument("--net", action="store_true")
    on.add_argument("--here", action="store_true")
    on.add_argument("--first", type=Path, metavar="HOME")
    parser.add_argument("--world", type=Path, default=WORLD)
    parser.add_argument("--new", action="store_true")
    parser.add_argument("--fast", action="store_true")
    given, rest = parser.parse_known_args()
    if given.how == "unseen":
        app = built("//crates/desk-app:desk-unseen", *(FAST if given.fast else []))
    elif sys.platform == "darwin":
        app = built("//crates/desk-app:mac-app") / "Contents/MacOS/Amux"
    else:
        app = built("//crates/desk-app:desk-app-bin")
    if given.first:
        if given.how != "unseen":
            parser.error("--first is for the app nobody sees")
        home = given.first.resolve()
        if home == Path.home().resolve():
            parser.error("--first writes a config, and that is your own home")
        # Nobody nearby is to hear of it.
        env = dict(os.environ, AMUX_TEST_DISCOVERY_MODE="disabled")
        with first(home):
            command = [str(app), "--home", str(home), *rest]
            return subprocess.run(command, env=env, check=False).returncode
    made = given.net or (given.how == "unseen" and not given.here)
    with net(given.world, given.new) if made else own() as (config, control):
        env = dict(os.environ, AMUX_CONFIG=config)
        if control:
            env["AMUX_NET_CONTROL"] = control
        return subprocess.run([str(app), *rest], env=env, check=False).returncode


if __name__ == "__main__":
    sys.exit(main())

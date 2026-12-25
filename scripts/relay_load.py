#!/usr/bin/env python3
"""Loads a relay on this Linux machine and says what it cost (docs/PERFORMANCE.md,
"The relay under load").

The relay and the hosts that load it are processes of their own, pinned to
processors of their own, so the relay's cost is read apart from theirs. With
--line they are in network namespaces of their own too, joined by a link with
the round trip, speed, queue and loss asked for: a home's uplink, or a server's
full network card. That needs unprivileged user namespaces, not root.

Usage:
    scripts/relay_load.py --binary FILE CASE...
    scripts/relay_load.py --line delay=15,rate=20mbit,limit=850 [--rival] --binary FILE CASE...

Each CASE is one argument, the options of `relay-load drive`, such as
"--hosts 1000 --bulk" or "--hosts 2 --heavy 1 --rate 10000 --message 500".
A line's `delay` and `jitter` are milliseconds one way, `rate` is as tc takes
it, `limit` the queue in packets, `loss` a percentage one way; it applies to
each direction. --rival runs a TCP upload over the line beside each case.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import resource
import socket
import subprocess
import sys
import tempfile
import threading
import time

TICKS = os.sysconf("SC_CLK_TCK")
RELAY_AT = "10.9.0.1"
HOSTS_AT = "10.9.0.2"
RIVAL_PORT = 7000


def cost(pid: int) -> tuple[float, float]:
    """A process's processor seconds, and its resident MiB."""
    fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
    resident = next(
        (line.split()[1] for line in Path(f"/proc/{pid}/status").read_text().splitlines() if line.startswith("VmRSS")),
        "0",
    )
    return (int(fields[11]) + int(fields[12])) / TICKS, int(resident) / 1024


def dropped(pid: int, port: int) -> int:
    """Packets the kernel dropped at the relay's full receive buffer."""
    count = 0
    for table in ("udp", "udp6"):
        for line in Path(f"/proc/{pid}/net/{table}").read_text().splitlines()[1:]:
            fields = line.split()
            if int(fields[1].rsplit(":", 1)[1], 16) == port:
                count += int(fields[-1])
    return count


class Line:
    """The link between the hosts' namespace, which this runs in, and the relay's."""

    def __init__(self, options: dict[str, str]) -> None:
        self.holder = subprocess.Popen(["unshare", "-n", "sleep", "infinity"])
        ours = os.readlink("/proc/self/ns/net")
        while os.readlink(f"/proc/{self.holder.pid}/ns/net") == ours:
            time.sleep(0.02)
        self.there = ["nsenter", "-t", str(self.holder.pid), "-n"]
        run = lambda *command: subprocess.run(command, check=True)
        run("ip", "link", "add", "hosts0", "type", "veth", "peer", "name", "relay0", "netns", str(self.holder.pid))
        shape = ["limit", options.get("limit", "1000000"), "delay", options.get("delay", "0") + "ms"]
        if "jitter" in options:
            shape.append(options["jitter"] + "ms")
        if "loss" in options:
            shape += ["loss", options["loss"] + "%"]
        if "rate" in options:
            shape += ["rate", options["rate"]]
        for inside, device, address in (([], "hosts0", HOSTS_AT), (self.there, "relay0", RELAY_AT)):
            run(*inside, "ip", "addr", "add", f"{address}/16", "dev", device)
            run(*inside, "ip", "link", "set", "lo", "up")
            run(*inside, "ip", "link", "set", device, "up")
            # Packets on the line are the size they would be on a wire. With
            # receive offload the link has one queue; without it packets sent
            # from several processors overtake each other.
            offloads = ["tso", "off", "gso", "off", "tx-udp-segmentation", "off", "gro", "on"]
            subprocess.run([*inside, "ethtool", "-K", device, *offloads], check=True, capture_output=True)
            run(*inside, "tc", "qdisc", "add", "dev", device, "root", "netem", *shape)

    def close(self) -> None:
        self.holder.terminate()
        self.holder.wait()


def rival(line: Line, stop: threading.Event, said: dict[str, float]) -> None:
    """A TCP upload to the relay's end of the line until `stop`."""
    sink = (
        "import socket;s=socket.create_server(('0.0.0.0',%d));print(flush=True);c,_=s.accept()\n"
        "while c.recv(1<<20):pass" % RIVAL_PORT
    )
    server = subprocess.Popen([*line.there, sys.executable, "-c", sink], stdout=subprocess.PIPE)
    assert server.stdout is not None
    server.stdout.readline()
    sent, began = 0, time.time()
    with socket.create_connection((RELAY_AT, RIVAL_PORT)) as upload:
        while not stop.is_set():
            sent += upload.send(bytes(65536))
    said["rival_mib_s"] = round(sent / 2**20 / (time.time() - began), 1)
    server.kill()
    server.wait()


def run_case(binary: str, case: str, line: Line | None, with_rival: bool, scratch: Path) -> dict[str, object]:
    cores = os.cpu_count() or 2
    split = max(1, cores * 2 // 5)
    served = scratch / "served"
    served.unlink(missing_ok=True)
    inside, bind = (line.there, f"{RELAY_AT}:0") if line else ([], "127.0.0.1:0")
    relay = subprocess.Popen(["taskset", "-c", f"0-{split - 1}", *inside, binary, "serve", str(served), "--bind", bind])
    stop = threading.Event()
    said: dict[str, float] = {}
    found: dict[str, object] = {}
    upload = threading.Thread(target=rival, args=(line, stop, said)) if with_rival and line else None
    try:
        while not served.exists():
            if relay.poll() is not None:
                raise SystemExit("the relay ended before it served")
            time.sleep(0.02)
        port = int(json.loads(served.read_text())["udp"].rsplit(":", 1)[1])
        first, empty = cost(relay.pid)
        if upload:
            upload.start()
        hosts = subprocess.Popen(
            ["taskset", "-c", f"{split}-{cores - 1}", binary, "drive", str(served), *case.split()],
            stdout=subprocess.PIPE,
            text=True,
        )
        assert hosts.stdout is not None
        opened = (0.0, 0.0, 0)
        for said_line in hosts.stdout:
            word, _, rest = said_line.partition(" ")
            if word == "window" and rest.startswith("opens"):
                opened = (time.time(), cost(relay.pid)[0], dropped(relay.pid, port))
            elif word == "window":
                took = time.time() - opened[0]
                spent, resident = cost(relay.pid)
                found |= {
                    "relay_cores": round((spent - opened[1]) / took, 2),
                    "relay_mib": round(resident),
                    "relay_kib_a_link": round((resident - empty) * 1024 / int(case.split("--hosts ")[1].split()[0])),
                    "relay_drops_s": round((dropped(relay.pid, port) - opened[2]) / took),
                }
            elif word in ("seen", "arrived"):
                found |= json.loads(rest)
            if word == "arrived":
                found["relay_seconds"] = round(cost(relay.pid)[0] - first, 1)
        if hosts.wait():
            raise SystemExit(f"the hosts failed: {case}")
    finally:
        stop.set()
        if upload and upload.ident:
            upload.join()
        relay.terminate()
        relay.wait()
    found |= said
    return found | {key: round(value, 2) for key, value in found.items() if isinstance(value, float)}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--line")
    parser.add_argument("--rival", action="store_true", help="a TCP upload beside each case; needs --line")
    parser.add_argument("--binary", required=True, help="the relay-load binary")
    parser.add_argument("cases", nargs="+")
    options = parser.parse_args()
    if options.rival and not options.line:
        parser.error("--rival needs --line")
    os.environ["PATH"] += ":/usr/sbin"
    if options.line and "RELAY_LOAD_INSIDE" not in os.environ:
        os.environ["RELAY_LOAD_INSIDE"] = "1"
        os.execvp("unshare", ["unshare", "-Urn", sys.executable, *sys.argv])
    most = resource.getrlimit(resource.RLIMIT_NOFILE)[1]
    resource.setrlimit(resource.RLIMIT_NOFILE, (most, most))
    line = Line(dict(part.split("=", 1) for part in options.line.split(","))) if options.line else None
    try:
        with tempfile.TemporaryDirectory() as scratch:
            for case in options.cases:
                print(case)
                for key, value in run_case(options.binary, case, line, options.rival, Path(scratch)).items():
                    if value is not None:
                        print(f"  {key}: {value}")
                sys.stdout.flush()
    finally:
        if line:
            line.close()


if __name__ == "__main__":
    main()

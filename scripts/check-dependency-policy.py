#!/usr/bin/env python3
"""Enforce architectural dependency boundaries across the workspace.

Checks negative and structural invariants rather than mirroring every crate's
Cargo.toml dependency list:

- State-machine cores stay within their allowed local ceiling and never link
  the async runtime (`tokio*`), directly or transitively (nor does `core-ring`).
- UI crates never reach the daemon, store, interpreters, or provider protocols.
- Provider protocol crates depend only on `serde` and `serde_json`.
- Production crates never depend on test-support crates.
- Raw OS FFI crates (`libc`, `windows-sys`) stay confined to `os` and approved
  platform-home crates.
"""

import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]

# The state-machine cores: each decides everything in one step over typed
# inputs and outputs, so none may reach a runtime, a socket or a lock. Their
# edges are a ceiling (subset check), not an exact mirror.
CORES_ALLOWED_LOCAL = {
    "daemon-core": {
        "attachments", "core-ring", "journal", "sandbox-core", "store", "wire", "workspace-core",
    },
    "relay-core": {"core-ring", "wire"},
    "path-core": {"core-ring", "wire"},
    "socket-core": {"path-core"},
    "agent-core": {"core-ring", "interpret", "journal", "wire"},
    "supervisor-core": {"core-ring", "release"},
    "workspace-core": set(),
    "vm-core": set(),
    "sandbox-core": set(),
    # A request it judges is the one on an agent's row.
    "secret-core": {"wire"},
    "secret-lock": set(),
    "shared-values": set(),
    "sign-ins": {"wire"},
    # What every client app decides. It knows the wire and what reduces it,
    # and nothing that could fetch, wait or draw. Colouring a file is pure
    # work on its text, which a native calls off the core's lock. How much of
    # a server sandboxes may have is vm-core's rule, and what a sandbox's trouble
    # means is sandbox-core's: cores themselves, so an app offers what the
    # server will take, and waits for what the daemon waits for.
    "app-core": {
        "attachments", "highlight", "sandbox-core", "ui-code", "ui-format", "ui-state", "vm-core", "wire",
    },
    "app-desk": {"app-core"},
    "app-phone": {"app-core"},
    "app-term": {"app-core"},
    "terminal-core": {"ghostty-vt", "wire"},
}

# What no core may link, itself or through any crate it is built from: the
# async runtime and its own crates, so nothing a core calls can await or
# spawn for it. The ring the cores record their inputs in is held to it too.
RUNTIME = re.compile(r"^tokio(-[\w-]+)?$")
RUNTIME_FREE = [*CORES_ALLOWED_LOCAL, "core-ring"]

# The UI library and the clients built on it reach the daemon only through
# the client seam: none of them may link, directly or through another crate,
# the daemon, its store, the interpreters or a provider. The phone bridge
# (app-bridge, app-embedded) hosts the runtime in process
# and is not one of them.
UI_CRATES = {"app-core", "app-desk", "app-phone", "app-term", "app-driver", "client", "ui-state", "ui-format", "ui-code", "tui", "app-values"}
FORBIDDEN_FOR_UI = {
    "node", "store", "interpret", "agent", "acp-protocol", "claude-protocol", "codex-protocol",
}

# The protocol crates hold types and nothing else: no process, socket or
# async runtime code may come in through a dependency.
PURE_EXTERNAL = {
    "acp-protocol": {"serde", "serde_json"},
    "claude-protocol": {"serde", "serde_json"},
    "codex-protocol": {"serde", "serde_json"},
}

# Test-infrastructure and developer-tool crates: no production crate may
# depend on any of these (also consumed by build/checks/shipping.py).
TEST_SUPPORT = {
    "app-test",
    "app-world",
    "desk-stories",
    "phone-stories",
    "patience",
    "net-harness",
    "simnet",
    "testnet",
    "qualification",
    "provider-fakes",
    "provider-script",
    "sandbox-fakes",
    "fake-amux",
    "fake-website",
    "shot",
    "look",
    "models",
    "replay-support",
    "test-chats",
    "chat-bench",
}

# Fake providers must never reach the host/interpreter code they test, so a
# host bug cannot hide behind shared code.
FAKE_CRATES = {"provider-fakes", "provider-script"}
FORBIDDEN_FOR_FAKES = {"agent", "agent-core", "interpret", "node", "daemon-core"}

# Raw OS FFI crates (`libc`, `windows-sys`) belong in `os` and explicit
# platform homes, not scattered across arbitrary workspace crates.
OS_FFI_CRATES = {"libc", "windows-sys"}
OS_FFI_HOMES = {
    "agent-dir",
    "app-bridge",
    "dev-only",
    "gui-android",
    "gui-mac",
    "link-layer",
    "mac-vm",
    "node",
    "os",
    "page-proxy",
    "qualification",
    "tui",
    "vm-net",
}


def local_edges(package: dict[str, object]) -> set[str]:
    return {
        dependency["name"]
        for dependency in package["dependencies"]
        if dependency.get("path") is not None and dependency["kind"] != "dev"
    }


def runtime_under(core: str, packages: dict[str, dict], lock: dict[str, list[str]]) -> list[str]:
    """The runtime crates a build of `core` alone would link, each with the
    crate that brings it in.

    Workspace crates are followed with the features that build asks of
    them, so a crate that keeps the runtime behind a feature the core
    leaves off (wire's `grpc`) is not counted. Third-party crates are
    followed through Cargo.lock, which lists every dependency any feature
    could turn on: stricter than the build, never laxer.
    """
    asked: dict[str, set[str]] = {core: {"default"}}
    brought: dict[str, str] = {}
    frontier = [core]
    while frontier:
        name = frontier.pop()
        package = packages[name]
        # Close what was asked over the crate's feature table: its optional
        # dependencies that are on, and the features passed to each.
        on, optional, passed = set(), set(), {}
        items = list(asked[name])
        while items:
            item = items.pop()
            if item.startswith("dep:"):
                optional.add(item.removeprefix("dep:"))
            elif "/" in item:
                dependency, feature = item.split("/", 1)
                if not dependency.endswith("?"):
                    optional.add(dependency)
                passed.setdefault(dependency.rstrip("?"), set()).add(feature)
            elif item not in on:
                on.add(item)
                items.extend(package["features"].get(item, []))
        for dependency in package["dependencies"]:
            key = dependency.get("rename") or dependency["name"]
            if dependency["kind"] is not None or (dependency["optional"] and key not in optional):
                continue
            if dependency.get("path") is None:
                brought.setdefault(dependency["name"], name)
                continue
            want = set(dependency["features"]) | passed.get(key, set())
            if dependency["uses_default_features"]:
                want.add("default")
            local = dependency["name"]
            if local not in asked or not want <= asked[local]:
                asked.setdefault(local, set()).update(want)
                frontier.append(local)
    frontier = list(brought)
    while frontier:
        name = frontier.pop()
        for dependency in lock.get(name, []):
            if dependency not in brought:
                brought[dependency] = name
                frontier.append(dependency)
    return sorted(f"{name} (through {through})" for name, through in brought.items() if RUNTIME.match(name))


def main() -> int:
    # `--metadata FILE` reads Cargo's metadata from FILE, as the Buck2 check
    # (//:dependency-policy) does; without it, Cargo is asked.
    if sys.argv[1:2] == ["--metadata"]:
        metadata = json.loads(Path(sys.argv[2]).read_text())
    else:
        metadata = json.loads(
            subprocess.check_output(
                ["cargo", "metadata", "--locked", "--format-version", "1", "--no-deps"],
                cwd=ROOT,
                text=True,
            )
        )
    members = set(metadata["workspace_members"])
    packages = {
        package["name"]: package
        for package in metadata["packages"]
        if package["id"] in members
    }
    failures: list[str] = []

    for name, allowed in CORES_ALLOWED_LOCAL.items():
        package = packages.get(name)
        if package is None:
            failures.append(f"missing required workspace package {name}")
        elif extra := local_edges(package) - allowed:
            failures.append(f"{name}: a core depends on {sorted(extra)}, outside {sorted(allowed)}")

    # Cargo.lock by crate name, every version of a name taken together.
    lock: dict[str, list[str]] = {}
    for entry in tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]:
        lock.setdefault(entry["name"], []).extend(
            dependency.split(" ")[0] for dependency in entry.get("dependencies", [])
        )
    for name in RUNTIME_FREE:
        if name in packages and (runtime := runtime_under(name, packages, lock)):
            failures.append(f"{name}: a core would link {', '.join(runtime)}")

    for name, allowed in PURE_EXTERNAL.items():
        package = packages.get(name)
        if package is None:
            failures.append(f"missing required workspace package {name}")
            continue
        normal = {
            dependency["name"]
            for dependency in package["dependencies"]
            if dependency["kind"] is None
        }
        if extra := normal - allowed:
            failures.append(f"{name}: a protocol crate depends on {sorted(extra)}")

    for name, package in packages.items():
        if name not in TEST_SUPPORT and (edges := local_edges(package) & TEST_SUPPORT):
            failures.append(f"{name}: production edges reach test support: {sorted(edges)}")
        if name not in OS_FFI_HOMES:
            normal_external = {
                dependency["name"]
                for dependency in package["dependencies"]
                if dependency["kind"] is None and dependency.get("path") is None
            }
            if bad_os := normal_external & OS_FFI_CRATES:
                failures.append(
                    f"{name}: depends on {sorted(bad_os)} outside approved platform homes {sorted(OS_FFI_HOMES)}"
                )

    edges = {name: local_edges(package) for name, package in packages.items()}

    def reachable(start: str) -> set[str]:
        reached, frontier = set(), [start]
        while frontier:
            for edge in edges.get(frontier.pop(), set()):
                if edge not in reached:
                    reached.add(edge)
                    frontier.append(edge)
        return reached

    for name in sorted(UI_CRATES & edges.keys()):
        if forbidden := reachable(name) & FORBIDDEN_FOR_UI:
            failures.append(f"{name}: a UI crate reaches {sorted(forbidden)}")

    for name in sorted(FAKE_CRATES & edges.keys()):
        if forbidden := reachable(name) & FORBIDDEN_FOR_FAKES:
            failures.append(f"{name}: a fake-provider crate reaches host code {sorted(forbidden)}")

    if failures:
        print("dependency policy failed:", file=sys.stderr)
        for failure in failures:
            print(f"  - {failure}", file=sys.stderr)
        return 1
    print("dependency policy passed for architectural boundaries")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

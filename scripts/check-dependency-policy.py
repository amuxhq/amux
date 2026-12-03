#!/usr/bin/env python3
"""Enforce the local dependency edges that preserve workspace boundaries."""

import json
from pathlib import Path
import re
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
ALLOWED_LOCAL = {
    "wire": set(),
    # A host's name is wire's type, built where the configured one is read;
    # os for the home folder.
    "settings": {"os", "wire"},
    # The typed events a device may send and their uploader: a leaf, so the
    # daemon, the phone bridge and the CLI share one definition; os for the
    # system's version every request carries.
    "analytics": {"os"},
    "attachments": {"wire"},
    # The line a fleet row quotes from a reply: the interpreter writes it
    # onto the agent's record, and the views read it from a chat they hold.
    "preview": {"attachments", "wire"},
    "journal": {"wire"},
    "store": {"wire"},
    # os on Windows: the pipe name file's patient rename and the user's SID
    # a pipe is owned by.
    "agent-dir": {"os", "wire"},
    "redaction": {"wire"},
    # The capped log file every process writes and a dump reads the tail of;
    # os to move standard error onto it and to open it owner-only.
    "log-file": {"os"},
    # The operating-system primitives several crates share: a leaf, taking
    # only libc, windows-sys and (behind `async`) tokio. Cores, wire,
    # interpret, the UI library, client and browser-core never take it.
    "os": set(),
    # Reads an agent folder's branch and change totals by running git; the
    # agent process and the daemon share it. os for its private scratch
    # folders, their patient removal, and the one canonical path form a
    # checkout's root is reported in.
    "git-facts": {"os"},
    # Syntax highlighting over tree-sitter's grammars: a leaf, so the host
    # colouring a diff and every client colouring a chat share one engine.
    "highlight": set(),
    # The pure per-kind step, and the per-kind body redactor beside it;
    # core-ring for the check type its every-step checks report as, and for
    # reading the facts ring an agent's record is built from.
    "interpret": {
        "acp-protocol", "attachments", "claude-protocol", "codex-protocol", "core-ring", "preview",
        "redaction", "wire",
    },
    # The agent process: its lock, journal and sockets, the interpreter,
    # and the provider hosts, each in a module of its own (`acp`, `claude`, `codex`).
    "agent": {
        "acp-protocol", "agent-core", "agent-dir", "attachments", "claude-protocol", "codex-protocol", "core-ring",
        "git-facts", "interpret", "journal", "log-file", "os", "wire",
    },
    # Each provider's messages as types: pure, so the interpreter the phone
    # links can read them. PURE_EXTERNAL below bounds what they may pull in.
    "acp-protocol": set(),
    "claude-protocol": set(),
    "codex-protocol": set(),
    # The daemon reaches agent processes only through the directory contract,
    # never the agent or interpret crates, so the phone hosts a runtime with
    # no interpreter or provider-protocol crates in its graph. redaction walks
    # wire descriptors and redacts free text without touching interpret.
    # highlight for the language of each file an agent changed, named by the
    # same rule the clients colour it by. installer for fetching a release:
    # the supervisor's update downloads and checks a build as a client's
    # first install does, through the one implementation.
    "node": {"agent-dir", "analytics", "attachments", "core-ring", "daemon-core", "git-facts", "highlight", "installer", "journal", "link-layer", "log-file", "os", "redaction", "release", "settings", "store", "supervisor-core", "wire"},
    # How a host reaches its peers: links, what carries them, routing,
    # discovery and the device identity. It drives the forwarding and path
    # cores and tells the profile's core through a trait the daemon
    # implements, so it has no settings or agent in its graph, and a change
    # to node above it does not rebuild it. It speaks to that core in the
    # core's own types (its inputs, ids, payloads and the trust a pairing
    # changes), which live in daemon-core, so daemon-core is a dependency
    # and through it the store and journal crates are in its graph: a change
    # to any of the three rebuilds it. agent-dir for the clock and the local
    # socket; analytics to count a check that broke.
    "link-layer": {"agent-dir", "analytics", "core-ring", "daemon-core", "os", "path-core", "relay-core", "socket-core", "wire"},
    # exe-resource in the build script, for amux.exe's manifest and version.
    "amux": {"agent", "agent-dir", "analytics", "client", "exe-resource", "log-file", "node", "os", "settings", "tui", "wire"},
    # amux-launch, Windows' login item: it starts amux supervise and reads
    # the lineage's pipe, and shares nothing else with amux, so a running
    # launcher of one release works with any release's amux; exe-resource
    # in its build script, as amux's.
    "launch": {"exe-resource", "os"},
    # The manifest and version information each Windows program carries,
    # which its build script writes and Buck2's resource step too: a leaf
    # with no dependencies, built for the machine that builds.
    "exe-resource": set(),
    # The release manifest the tool signs and the daemon verifies, and the
    # version stamp a release tool can rewrite in a built binary; the xtask
    # shares both without building the daemon.
    "release": set(),
    # os for the release key's owner-only files.
    "xtask": {"os", "release", "source-tree"},
    # Where a crate's files in the checkout are when a test or a developer
    # tool reads them at run time, under Cargo and under Buck alike: a leaf,
    # and nothing shipped depends on it.
    "source-tree": set(),
    # Lists the third-party crates only tests use, so reindeer puts them in
    # Buck's build (third-party/rust/dev-only/Cargo.toml); nothing links it.
    "dev-only": set(),
    # What a client calls to find, install and start amux: the front door
    # from the settings, a download checked against the release manifest,
    # and the local socket it waits on, without linking the daemon.
    "installer": {"agent-dir", "os", "release", "settings"},
    # The Swift mirrors of the view values are generated from their
    # definitions, so the generator reads them.
    "ios-tools": {"app-runtime", "source-tree", "ui-state", "ui-view", "wire"},
    # The seam both clients call the local runtime through: the local socket
    # and the shared clock trait come from the agent directory contract.
    "client": {"agent-dir", "wire"},
    # The session and fleet model, with the plain values the views and the
    # phone bridge share, from which the Swift mirrors are generated. Those
    # hold the wire's own enums (a refusal reason) rather than copies.
    "ui-state": {"wire"},
    # The view values, code coloured by kind of token among them, with no
    # highlighter: tree-sitter's grammars are C, and a client that draws no
    # code (the browser extension) builds the views without a C compiler.
    "ui-view": {"attachments", "preview", "ui-state", "wire"},
    # The colouring of those values: each client colours the code it parses
    # out of a chat itself, and an edit card's hunks, through these
    # functions.
    "ui-code": {"highlight", "ui-view"},
    "ui-runtime": {"client", "ui-state", "ui-view", "wire"},
    # The browser extension's WebAssembly: the pure client crates, with no
    # runtime, socket or driver, since the extension does its own I/O.
    "browser-core": {"attachments", "ui-state", "ui-view", "wire"},
    # The phone's chats and fleet over the local runtime, with no node.
    "app-runtime": {"client", "ui-runtime", "ui-state", "ui-view", "wire"},
    # The daemon's profile runtime hosted in the phone's process; os for
    # the wake descriptor an app's run loop watches.
    "app-embedded": {"analytics", "app-runtime", "client", "log-file", "node", "os", "wire"},
    # The language-neutral bridge over both.
    # The installer only off the phone, for a desktop app's first call.
    "app-bridge": {
        "app-embedded", "app-runtime", "client", "installer", "node", "ui-code", "ui-state", "ui-view",
        "wire",
    },
    # The C ABI facade over the bridge.
    "app-ffi": {"app-bridge"},
    # The JNI facade over the bridge.
    "app-jni": {"app-bridge"},
    # The terminal client composes the views over the drivers' state; os
    # for the home folder a path is shown from.
    "tui": {"attachments", "client", "os", "settings", "ui-code", "ui-runtime", "ui-state", "ui-view", "wire"},
    # The bounded ring of a core's inputs since its last checkpoint, in
    # segments named as the journal's are.
    "core-ring": {"journal"},
}
# The state-machine cores: each decides everything in one step over typed
# inputs and outputs, so none may reach a runtime, a socket or a lock. Their
# edges are what each core may use, a ceiling rather than an exact list,
# since each core takes in its machines one at a time. The daemon's holds the
# store, reads journals, speaks the message types and records its inputs in
# the ring; the relay's and the path machine's name hosts and links and
# report dumps as the daemon's does, through the ring's crate, which holds
# what the cores share, and take the forwarding refusal from the message
# types, so a change to the daemon's core rebuilds neither;
# the agent's wraps the interpreter; the supervisor's reads release
# manifests and version stamps and shares the cores' step budget and dump
# reasons from the ring's crate; the link socket's routing core names links and
# paths as the path machine does; the workspace lifecycle needs nothing, so
# the daemon core composes it and its model drives it alone.
CORES_ALLOWED_LOCAL = {
    "daemon-core": {"core-ring", "journal", "store", "wire", "workspace-core"},
    "relay-core": {"core-ring", "wire"},
    "path-core": {"core-ring", "wire"},
    "socket-core": {"path-core"},
    "agent-core": {"core-ring", "interpret", "journal", "wire"},
    "supervisor-core": {"core-ring", "release"},
    "workspace-core": set(),
}
# What no core may link, itself or through any crate it is built from: the
# async runtime and its own crates, so nothing a core calls can await or
# spawn for it. The ring the cores record their inputs in is held to it too.
RUNTIME = re.compile(r"^tokio(-[\w-]+)?$")
RUNTIME_FREE = [*CORES_ALLOWED_LOCAL, "core-ring"]
# The UI library and the clients built on it reach the daemon only through
# the client seam: none of them may link, directly or through another crate,
# the daemon, its store, the interpreters or a provider. The phone bridge
# (app-bridge, app-ffi, app-jni, app-embedded) hosts the runtime in process and is not one of them.
UI_CRATES = {"client", "ui-state", "ui-view", "ui-code", "ui-runtime", "tui", "app-runtime"}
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
TEST_SUPPORT = {
    "patience",
    "net-harness",
    "simnet",
    "testnet",
    "qualification",
    "provider-fakes",
    "provider-script",
    "fake-amux",
    "shot",
    "models",
    "replay-support",
    "test-chats",
    "chat-bench",
}
SUPPORT_ALLOWED_LOCAL = {
    # The one wait and its failure, shared by every test crate; the harness
    # builds its stream and cursor waits on it.
    "patience": set(),
    # The many-daemons harness: real daemons in process, real agents on the
    # fake providers, synthetic journals, and the production boundaries.
    # It signs release manifests with the test key for its supervised
    # hosts. Each host's daemon starts from its own config file, read as
    # the amux binary reads it. It acts on hosts through the client
    # library, as a person's client and an agent's tools do, and plays the
    # benchmark chats into an agent as a person would. It is the
    # harness alone, so a test that only needs a net links no client and
    # no model: what drives a net from outside is the two crates below.
    "net-harness": {
        "agent-dir", "client", "daemon-core", "journal", "node", "os", "patience", "provider-fakes",
        "release", "settings", "store", "test-chats", "wire",
    },
    # The simulated net: every daemon and agent core of a topology in one
    # process, the agents on the test kind's interpreter, walked by seed
    # over the composed-net model, under the harness's verbs.
    "simnet": {
        "daemon-core", "interpret", "models", "net-harness", "node", "provider-fakes", "source-tree",
        "store", "wire",
    },
    # The testnet command: the control verbs and the client journeys, which
    # drive a served net from outside, the terminal client in tmux and its
    # screens drawn through shot (those two on Unix only: the terminal
    # client is not built for Windows).
    "testnet": {
        "agent-dir", "net-harness", "node", "os", "provider-fakes", "shot", "source-tree", "test-chats",
        "tui",
    },
    # Qualification owns environment-dependent provider and performance
    # checks while reusing the network harness rather than shipping it. Its
    # probes stand in for the providers in the live lane and sanitize what
    # they record before it joins a corpus.
    "qualification": {"net-harness", "node", "provider-fakes", "redaction", "source-tree", "wire"},
    # The fake providers speak each protocol from its recordings, and check
    # what they compose against the protocol crates' types. They never use
    # the host crates, so a host bug cannot hide behind shared host code.
    "provider-fakes": {"acp-protocol", "claude-protocol", "codex-protocol", "os", "provider-script"},
    # The script a fake plays, as types: below the fakes, so the models,
    # which only write scripts, are not rebuilt when a fake's engine changes.
    "provider-script": set(),
    # A stand-in amux binary that runs the real supervisor, so the
    # supervisor tests exec and roll back the shipped code; os for the
    # OS's stop, as amux hears it.
    "fake-amux": {"agent-dir", "node", "os"},
    # Renders the terminal client's named states to PNG for review, and
    # its storybook, whose chats are recorded sessions replayed through the
    # interpreters; os for the storybook's restart, an exec. Built for Unix
    # alone, as the terminal client is.
    "shot": {"interpret", "os", "settings", "source-tree", "tui", "ui-code", "ui-state", "ui-view", "wire"},
    # Replays a report's records with the models' properties judged at every
    # step: the daemon core from its checkpoint over its store, and each
    # chat's record through the session model. A debugging tool: nothing
    # links it. An agent's record, which carries no provider's words,
    # replays as a stream made up from it through the real interpreter, held
    # to the provider's own types through the fakes' conformance; on the
    # machine that wrote it, the facts ring replays through the interpreter
    # as it is. The relay's and the supervisor's reports replay through
    # their cores.
    "replay-support": {
        "core-ring", "daemon-core", "interpret", "journal", "models", "provider-fakes",
        "relay-core", "source-tree", "store", "supervisor-core", "ui-state", "wire",
    },
    # The protocol's properties, explored over the real code: the store, the
    # journal and the message types, each state-machine core, and the
    # clients' session state.
    # The seeded chats the benchmarks play into every client, as the script
    # a fake provider plays them from, and the report each benchmark writes.
    "test-chats": {"provider-script"},
    # The terminal client's and the wire's benchmarks: a served net driven
    # through the harness's door, the terminal client run in process
    # against it, the profile socket dialled as amux dials it, and the
    # machine named as the performance checks name it.
    "chat-bench": {
        "agent-dir", "client", "net-harness", "qualification", "test-chats", "tui",
        "ui-runtime", "wire",
    },
    "models": {"agent-core", "daemon-core", "interpret", "journal", "path-core", "provider-script", "relay-core", "release", "socket-core", "store", "supervisor-core", "ui-state", "wire", "workspace-core"},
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

    for name, allowed in (ALLOWED_LOCAL | SUPPORT_ALLOWED_LOCAL).items():
        package = packages.get(name)
        if package is None:
            failures.append(f"missing required workspace package {name}")
        elif (actual := local_edges(package)) != allowed:
            failures.append(
                f"{name}: local dependencies are {sorted(actual)}, expected {sorted(allowed)}"
            )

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

    edges = {name: local_edges(package) for name, package in packages.items()}
    for name in sorted(UI_CRATES & edges.keys()):
        reached, frontier = set(), [name]
        while frontier:
            for edge in edges.get(frontier.pop(), set()):
                if edge not in reached:
                    reached.add(edge)
                    frontier.append(edge)
        if forbidden := reached & FORBIDDEN_FOR_UI:
            failures.append(f"{name}: a UI crate reaches {sorted(forbidden)}")

    unlisted = packages.keys() - (ALLOWED_LOCAL | SUPPORT_ALLOWED_LOCAL | CORES_ALLOWED_LOCAL).keys()
    for name in sorted(unlisted):
        failures.append(f"{name}: a workspace package with no entry in the policy")

    if failures:
        print("dependency policy failed:", file=sys.stderr)
        for failure in failures:
            print(f"  - {failure}", file=sys.stderr)
        return 1
    print("dependency policy passed for production and support dependency edges")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

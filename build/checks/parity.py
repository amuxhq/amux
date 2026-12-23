#!/usr/bin/env python3
"""Keep Buck2's description of each crate with its Cargo.toml.

Cargo still builds the workspace (CI's checks, rust-analyzer, `cargo` by
hand) and reindeer reads the manifests for the third-party crates, so a
crate's Cargo.toml is where its version and dependencies are written.
Buck2 reads them from build/crates.bzl, which this writes from Cargo's
metadata: for each crate its version, its [dependencies] (those under a
`[target.'cfg(..)']` table by their condition, the optional ones by the
features that turn them on) and its [dev-dependencies]. build/rust.bzl
turns that into each library's `deps` and holds what a test or binary
names to it.

    parity.py --write    write build/crates.bzl (`just buckify`)
    parity.py            fail when it is not what the manifests say, when
                         a Cargo target (the library, a [[bin]], [[example]]
                         or [[test]]) has no Buck2 target, or when
                         third-party/rust/BUCK fetches a crate or a revision
                         Cargo.lock does not pin (scripts/third_party_lock.py)

    parity.py [--metadata cargo-metadata.json] [--buck buck-targets.json]

With neither file it asks Buck2 for both: //:cargo-metadata, Cargo's view
from a Linux worker (scripts/cargo_metadata.py, which asks this machine's
Cargo when no worker is in reach), and `buck2 uquery`.
"""

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# scripts/buck2 is a shell script, which Windows can't start itself.
BUCK2 = (["sh"] if os.name == "nt" else []) + [str(ROOT / "scripts/buck2")]


sys.path.insert(0, str(ROOT / "scripts"))
import cargo_metadata as cargo  # noqa: E402
import third_party_lock  # noqa: E402


def cargo_metadata(path: str | None) -> dict:
    if path:
        return cargo.read(Path(path))
    return cargo.load()


def buck_targets(path: str | None) -> dict:
    if path:
        return json.loads(Path(path).read_text())
    return json.loads(
        subprocess.check_output(
            [
                *BUCK2,
                "uquery",
                "kind('^rust_(library|binary)$', //crates/...)",
                "--output-attribute",
                "^(name|buck.type)$",
                "--json",
            ],
            cwd=ROOT,
            text=True,
            stderr=subprocess.DEVNULL,
        )
    )


GENERATED = ROOT / "build/crates.bzl"
HEADER = """\
# Generated from each crate's Cargo.toml by `just buckify`
# (build/checks/parity.py). Do not edit: change the manifest and run it
# again. `just parity`, in premerge, fails when this file is behind.
#
# For each crate: its version; `deps`, its [dependencies] on every
# platform; `when`, those under a `[target.'cfg(..)']` table, by the
# condition; `optional`, the optional ones each feature turns on; and
# `dev`, its [dev-dependencies]. build/rust.bzl's `cargo_deps` reads it.
"""


def label(dependency: dict) -> str:
    """The Buck2 target a Cargo dependency is."""
    if dependency.get("path"):
        return f"//crates/{Path(dependency['path']).name}:{dependency['name']}"
    return f"//third-party/rust:{dependency['name']}"


def crate_table(package: dict) -> dict:
    """What build/crates.bzl says of one crate."""
    normal = [d for d in package["dependencies"] if d["kind"] is None]
    optional = {d.get("rename") or d["name"]: label(d) for d in normal if d["optional"]}
    if targeted := [d["name"] for d in normal if d["optional"] and d["target"]]:
        raise SystemExit(f"{package['name']}: {targeted} are optional and platform-specific, which parity.py can't write")
    when: dict[str, list[str]] = {}
    for dependency in normal:
        if dependency["target"]:
            when.setdefault(dependency["target"], []).append(label(dependency))
    # Each feature closed over the crate's feature table: the optional
    # dependencies it turns on, itself or through a feature it names.
    turns_on: dict[str, list[str]] = {}
    for feature in package["features"]:
        seen, items, on = set(), [feature], set()
        while items:
            item = items.pop()
            name = item.removeprefix("dep:").split("/")[0].rstrip("?")
            if (item.startswith("dep:") or ("/" in item and "?/" not in item)) and name in optional:
                on.add(optional[name])
            elif "/" not in item and item not in seen:
                seen.add(item)
                items.extend(package["features"].get(item, []))
        if on:
            turns_on[feature] = sorted(on)
    return {
        "version": package["version"],
        "deps": sorted(label(d) for d in normal if not d["optional"] and not d["target"]),
        "when": {condition: sorted(labels) for condition, labels in sorted(when.items())},
        "optional": turns_on,
        "dev": sorted({label(d) for d in package["dependencies"] if d["kind"] == "dev"}),
    }


def generated(packages: dict[str, dict]) -> str:
    table = {name: crate_table(package) for name, package in sorted(packages.items())}
    return HEADER + "CRATES = " + json.dumps(table, indent=4, ensure_ascii=False) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--metadata")
    parser.add_argument("--buck")
    parser.add_argument("--write", action="store_true")
    args = parser.parse_args()

    metadata = cargo.load(here=True) if args.write else cargo_metadata(args.metadata)
    members = set(metadata["workspace_members"])
    # The workspace's own crates; a member elsewhere (third-party/rust/dev-only,
    # which only lists crates for reindeer) has no Buck target of its own.
    packages = {
        p["name"]: p
        for p in metadata["packages"]
        if p["id"] in members and Path(p["manifest_path"]).parent.parent == ROOT / "crates"
    }

    table = generated(packages)
    if args.write:
        if not GENERATED.exists() or GENERATED.read_text() != table:
            GENERATED.write_text(table)
            print(f"wrote {GENERATED.relative_to(ROOT)}")
        return 0

    rules: dict[str, dict[str, dict]] = {}
    for label, attributes in buck_targets(args.buck).items():
        target = label.split("//", 1)[-1]
        package, _, name = target.partition(":")
        crate = package.removeprefix("crates/")
        rules.setdefault(crate, {})[name] = attributes

    failures: list[str] = [
        f"third-party/rust/BUCK: {failure}; run `just buckify`"
        for failure in third_party_lock.disagreements(
            third_party_lock.LOCK.read_text(), third_party_lock.BUCK.read_text()
        )
    ]
    for name, package in sorted(packages.items()):
        crate_rules = rules.get(name)
        if crate_rules is None:
            failures.append(f"{name}: no BUCK targets (crates/{name}/BUCK)")
            continue

        for target in package["targets"]:
            kinds = set(target["kind"])
            if kinds & {"lib", "rlib", "staticlib", "cdylib", "proc-macro"}:
                wanted = name
            elif kinds & {"bin", "example"}:
                # A binary named after its crate's library takes `-bin`.
                has_library = any(
                    set(t["kind"]) & {"lib", "rlib", "staticlib", "cdylib", "proc-macro"}
                    for t in package["targets"]
                )
                wanted = target["name"] + ("-bin" if has_library and target["name"] == name else "")
            elif "test" in kinds:
                wanted = target["name"] + "-binary"
            else:
                continue
            if wanted not in crate_rules:
                failures.append(f"{name}: Cargo's {'/'.join(sorted(kinds))} target {target['name']} has no BUCK target :{wanted}")

    if not GENERATED.exists() or GENERATED.read_text() != table:
        failures.append("build/crates.bzl is not what the crates' Cargo.toml files say: run `just buckify`")

    if failures:
        print("BUCK and Cargo disagree:")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print(f"BUCK and Cargo agree on {len(packages)} crates and on what Cargo.lock pins")
    return 0


if __name__ == "__main__":
    sys.exit(main())

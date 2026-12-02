#!/usr/bin/env python3
"""Hold Buck2's third-party crates to Cargo.lock.

Buck2 builds the third-party crates (every release among them) from
third-party/rust/BUCK, which `just buckify` writes with reindeer from the
lockfile. Nothing else ties the two together: Cargo builds from Cargo.lock,
so a version or a git revision moved there while the BUCK file stays behind
leaves every Buck2-built binary on the old one with every Cargo check green.

This fails unless each archive the BUCK file fetches is a crates.io package
the lockfile pins, at that version and with that checksum, and each git
fetch is at a revision the lockfile pins for that repository.

    third_party_lock.py [--lock Cargo.lock] [--buck third-party/rust/BUCK]

`just parity`, which `just premerge` runs, runs it too.
"""

from __future__ import annotations

import argparse
import ast
import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LOCK = ROOT / "Cargo.lock"
BUCK = ROOT / "third-party/rust/BUCK"
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
ARCHIVE_URL = re.compile(r"^https://static\.crates\.io/crates/(?P<name>[^/]+)/(?P<version>[^/]+)/download$")
# reindeer writes each rule as `rule(` on a line of its own, one
# `key = value,` per line, and `)` on a line of its own.
RULE = re.compile(r"^(third_party_http_archive|third_party_git_fetch)\(\n(.*?)^\)", re.DOTALL | re.MULTILINE)
ATTRIBUTE = re.compile(r"^\s+(\w+) = (.*),$", re.MULTILINE)


def rules(buck: str) -> list[tuple[str, dict]]:
    """Each archive and git fetch in the generated BUCK file, by its kind,
    with its attributes as values."""
    found = []
    for match in RULE.finditer(buck):
        attributes = {key: ast.literal_eval(value) for key, value in ATTRIBUTE.findall(match.group(2))}
        found.append((match.group(1), attributes))
    return found


def git_source(source: str) -> tuple[str, str] | None:
    """The repository and the commit of a lockfile's `git+` source."""
    if not source.startswith("git+"):
        return None
    url, _, commit = source.removeprefix("git+").partition("#")
    return url.split("?", 1)[0], commit


def disagreements(lock: str, buck: str) -> list[str]:
    """What the generated BUCK file says that the lockfile does not."""
    packages = tomllib.loads(lock).get("package", [])
    registry = {
        (package["name"], package["version"]): package.get("checksum")
        for package in packages
        if package.get("source") == CRATES_IO
    }
    commits: dict[str, set[str]] = {}
    for package in packages:
        if git := git_source(package.get("source", "")):
            commits.setdefault(git[0], set()).add(git[1])

    found = rules(buck)
    failures = []
    if not found:
        failures.append("the BUCK file fetches nothing: it is not one reindeer wrote")
    for kind, attributes in found:
        rule = attributes.get("name", "?")
        if kind == "third_party_git_fetch":
            repo, rev = attributes.get("repo", ""), attributes.get("rev", "")
            pinned = commits.get(repo, set())
            if rev not in pinned:
                said = ", ".join(sorted(pinned)) or "nothing from it"
                failures.append(f"{rule}: fetches {repo} at {rev}; Cargo.lock pins {said}")
            continue
        urls = attributes.get("urls", [])
        url = ARCHIVE_URL.match(urls[0]) if len(urls) == 1 else None
        if url is None:
            failures.append(f"{rule}: fetches {urls}, not one crates.io download")
            continue
        name, version = url["name"], url["version"]
        if rule != f"{name}-{version}.crate" or attributes.get("strip_prefix") != f"{name}-{version}":
            failures.append(f"{rule}: names a crate other than the {name} {version} it fetches")
        if (name, version) not in registry:
            failures.append(f"{rule}: Cargo.lock pins no {name} {version} from crates.io")
        elif attributes.get("sha256") != registry[(name, version)]:
            failures.append(f"{rule}: its checksum is not the one Cargo.lock pins for {name} {version}")
    return failures


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--lock", type=Path, default=LOCK)
    parser.add_argument("--buck", type=Path, default=BUCK)
    args = parser.parse_args()
    failures = disagreements(args.lock.read_text(), args.buck.read_text())
    if failures:
        print("third-party/rust/BUCK and Cargo.lock disagree; run `just buckify`:")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print("third-party/rust/BUCK fetches what Cargo.lock pins")
    return 0


if __name__ == "__main__":
    sys.exit(main())

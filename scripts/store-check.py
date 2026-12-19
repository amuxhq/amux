#!/usr/bin/env python3
"""Holds the store's migrations to their two rules.

Every build opens every store, and a store is changed only by the ordered
migrations in schema.rs, so:

- A migration the newest release shipped is still there, unchanged, in the
  same place. A store that ran it is never given it again, so an edit would
  reach fresh stores only.
- The migrations added since only add. A table, column, index or trigger the
  release had is still there with the same type, primary key and nullability,
  a new table is STRICT, and a new column is one an existing file can take,
  nullable or with a default. A build from before them, which a rollback
  starts, then still reads and writes the file.

The baseline is the newest release tag behind HEAD, stable (`v<version>`)
or nightly (`nightly-v<version>`), or a ref named on the command line: a
machine on the nightly channel has run a nightly's migrations, and moving
to stable or rolling back must not change them under it. Releases before 0.11.0 predate the rules and are not checked
against: 0.11.0 starts the store afresh, as one migration.

    store-check.py [REF]
    store-check.py --baseline DIR

`--baseline` reads the release from DIR/ref and its schema.rs from DIR
instead of from git, which is how the check runs as a Buck2 test, with no
history (build/checks/inputs.py writes DIR).
"""

import contextlib
from pathlib import Path
import re
import sqlite3
import subprocess
import sys

SCHEMA_FILE = "crates/store/src/schema.rs"
FROZEN_SINCE = (0, 11, 0)
RELEASE_TAGS = ("v[0-9]*", "nightly-v[0-9]*")


def migrations(source):
    """The SQL text of each entry of the `MIGRATIONS` list in schema.rs.

    Every entry is a raw string, r#"..."#. Anything else in the list is
    refused rather than skipped: an entry this check cannot read is one it
    would pass without having looked at.
    """
    found = re.search(r"MIGRATIONS: &\[&str\] = &\[(.*?)\n\];", source, re.S)
    if found is None:
        raise SystemExit(f"{SCHEMA_FILE} holds no MIGRATIONS list")
    body = found.group(1)
    # Match line comments and raw strings in one pass so a comment mentioning
    # r#"..."# is ignored while // inside a SQL raw string is preserved.
    token = re.compile(r"//[^\n]*|(?<![\w#])r#\"(.*?)\"#(?!#)", re.S)
    entries = []
    pos = 0
    for match in token.finditer(body):
        gap = body[pos : match.start()].replace(",", "").strip()
        if gap:
            raise SystemExit(
                f'{SCHEMA_FILE}: every MIGRATIONS entry must be a raw string, r#"..."#; '
                f"this check cannot read {gap.splitlines()[0].strip()[:60]!r}"
            )
        if match.group(1) is not None:
            entries.append(match.group(1))
        pos = match.end()
    tail = body[pos:].replace(",", "").strip()
    if tail:
        raise SystemExit(
            f'{SCHEMA_FILE}: every MIGRATIONS entry must be a raw string, r#"..."#; '
            f"this check cannot read {tail.splitlines()[0].strip()[:60]!r}"
        )
    return entries


def edits(old, new):
    """Each released migration that `new` no longer holds as released."""
    found = []
    for index, text in enumerate(old):
        if index >= len(new):
            found.append(f"migration {index + 1} is gone")
        elif new[index] != text:
            found.append(
                f"migration {index + 1} changed after its release; "
                "append a new migration instead"
            )
    return found


def _open_migrated(entries):
    database = sqlite3.connect(":memory:")
    for index, sql in enumerate(entries):
        try:
            database.executescript(sql)
        except sqlite3.Error as error:
            database.close()
            raise SystemExit(f"migration {index + 1} does not run: {error}")
    return database


def tables(entries):
    """Each table's columns, name to (type, not null, default, pk), once the
    migrations have run in order."""
    with contextlib.closing(_open_migrated(entries)) as database:
        names = database.execute(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'"
        ).fetchall()
        return {
            table: {
                column: (kind, bool(required), default, pk)
                for _, column, kind, required, default, pk in database.execute(
                    f"SELECT * FROM pragma_table_info('{table}')"
                )
            }
            for (table,) in names
        }


def _normalize_sql(sql):
    return " ".join(sql.split())


def schema_objects(entries):
    """Non-table schema objects and table metadata that must not regress:
    explicit indexes (with table & definition), triggers (with definition),
    and whether each table is STRICT."""
    with contextlib.closing(_open_migrated(entries)) as database:
        indexes = {
            name: (tbl_name, _normalize_sql(sql))
            for name, tbl_name, sql in database.execute(
                "SELECT name, tbl_name, sql FROM sqlite_master "
                "WHERE type = 'index' AND sql IS NOT NULL AND name NOT LIKE 'sqlite_%'"
            )
        }
        triggers = {
            name: _normalize_sql(sql)
            for name, sql in database.execute(
                "SELECT name, sql FROM sqlite_master WHERE type = 'trigger' AND sql IS NOT NULL"
            )
        }
        strict = {
            name: bool(is_strict)
            for _, name, kind, _, _, is_strict in database.execute(
                "SELECT * FROM pragma_table_list"
            )
            if kind == "table" and not name.startswith("sqlite_")
        }
        return indexes, triggers, strict


def losses(old, new):
    """What `new` broke of `old`'s tables and columns, each in words."""
    found = []
    for table, columns in old.items():
        if table not in new:
            found.append(f"table {table} is gone")
            continue
        for column, info in columns.items():
            kind, old_required, old_default, old_pk = info
            if column not in new[table]:
                found.append(f"column {table}.{column} is gone")
                continue
            new_kind, new_required, new_default, new_pk = new[table][column]
            if new_kind != kind:
                found.append(
                    f"column {table}.{column} was {kind}, now {new_kind}"
                )
            if not old_required and new_required:
                found.append(
                    f"column {table}.{column} was nullable, now NOT NULL"
                )
            if old_required and not new_required:
                found.append(
                    f"column {table}.{column} was NOT NULL, now nullable"
                )
            if old_default is not None and new_default is None and new_required:
                found.append(
                    f"column {table}.{column} lost its DEFAULT while NOT NULL"
                )
            if old_pk != new_pk:
                found.append(
                    f"column {table}.{column} changed primary key position from {old_pk} to {new_pk}"
                )
        for column, info in new[table].items():
            _, required, default, _ = info
            if column not in columns and required and default is None:
                found.append(
                    f"column {table}.{column} is new, NOT NULL and has no default, "
                    "so an existing file cannot take it"
                )
    return found


def object_losses(old_entries, new_entries):
    """What `new_entries` broke of `old_entries`'s indexes, triggers and STRICT tables."""
    old_indexes, old_triggers, old_strict = schema_objects(old_entries)
    new_indexes, new_triggers, new_strict = schema_objects(new_entries)
    found = []
    for index in sorted(old_indexes.keys() - new_indexes.keys()):
        found.append(f"index {index} is gone")
    for index in sorted(old_indexes.keys() & new_indexes.keys()):
        if old_indexes[index] != new_indexes[index]:
            found.append(f"index {index} changed definition")
    for index in sorted(new_indexes.keys() - old_indexes.keys()):
        tbl_name, sql = new_indexes[index]
        if tbl_name in old_strict and sql.upper().startswith("CREATE UNIQUE INDEX "):
            found.append(
                f"index {index} adds a UNIQUE constraint to existing table {tbl_name}"
            )
    for trigger in sorted(old_triggers.keys() - new_triggers.keys()):
        found.append(f"trigger {trigger} is gone")
    for trigger in sorted(old_triggers.keys() & new_triggers.keys()):
        if old_triggers[trigger] != new_triggers[trigger]:
            found.append(f"trigger {trigger} changed definition")
    for table, is_strict in sorted(new_strict.items()):
        if not is_strict and (table not in old_strict or old_strict[table]):
            found.append(f"table {table} is not STRICT")
    return found


def git(*args):
    return subprocess.run(
        ["git", *args], check=True, capture_output=True, text=True
    ).stdout


def tag_version(tag):
    """The version a release tag names: `v1.2.3`, `nightly-v1.2.3`, or `v1.2.3-rc.1`."""
    raw = tag.removeprefix("nightly-").removeprefix("v")
    base = raw.split("-", 1)[0]
    return tuple(int(part) for part in base.split("."))


def under_rule(tag):
    raw = tag.removeprefix("nightly-").removeprefix("v")
    version = tag_version(tag)
    prerelease = "-" in raw
    if version < FROZEN_SINCE or (version == FROZEN_SINCE and prerelease):
        print(f"the newest release, {tag}, predates the rule from 0.11.0; nothing to check against")
        return False
    return True


def baseline(args):
    """The ref to compare with and its schema.rs, or None when no release is
    under the rule."""
    if args[:1] == ["--baseline"]:
        directory = Path(args[1])
        tag = (directory / "ref").read_text().strip()
        if not tag:
            raise SystemExit("store check: this clone has no release tag to compare with")
        if not under_rule(tag):
            return None
        return tag, (directory / "schema.rs").read_text(encoding="utf-8")
    if args:
        return args[0], git("show", f"{args[0]}:{SCHEMA_FILE}")
    matches = [word for pattern in RELEASE_TAGS for word in ("--match", pattern)]
    tag = git("describe", "--tags", "--abbrev=0", *matches).strip()
    if not under_rule(tag):
        return None
    return tag, git("show", f"{tag}:{SCHEMA_FILE}")


def main(args):
    found_baseline = baseline(args)
    if found_baseline is None:
        return 0
    ref, old_source = found_baseline
    with open(SCHEMA_FILE, encoding="utf-8") as file:
        new = migrations(file.read())
    old = migrations(old_source)
    found = edits(old, new) + losses(tables(old), tables(new)) + object_losses(old, new)
    for loss in found:
        print(loss, file=sys.stderr)
    if found:
        print(f"{len(found)} break(s) against {ref}; see docs/JOURNAL_AND_STORE.md", file=sys.stderr)
        return 1
    print(f"the store's migrations only added since {ref}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

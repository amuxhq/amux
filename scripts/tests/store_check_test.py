import contextlib
import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location(
    "store_check", ROOT / "scripts" / "store-check.py"
)
assert SPEC is not None and SPEC.loader is not None
check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check)

OLD = "CREATE TABLE agents (id BLOB NOT NULL, name TEXT NOT NULL) STRICT;"


class StoreCheckTest(unittest.TestCase):
    def losses(self, new):
        return check.losses(check.tables([OLD]), check.tables([new]))

    def test_the_checked_in_migrations_load(self):
        source = (ROOT / check.SCHEMA_FILE).read_text(encoding="utf-8")
        entries = check.migrations(source)
        self.assertGreaterEqual(len(entries), 1)
        tables = check.tables(entries)
        self.assertIn("agents", tables)
        self.assertEqual(check.edits(entries, entries), [])
        self.assertEqual(check.losses(tables, tables), [])
        self.assertEqual(check.object_losses(entries, entries), [])

    def test_a_comment_containing_a_raw_string_is_ignored(self):
        source = (
            "pub(crate) const MIGRATIONS: &[&str] = &[\n"
            '    // example r#"not a migration"#\n'
            '    r#"CREATE TABLE a (x INTEGER) STRICT;"#,\n'
            "];\n"
        )
        self.assertEqual(
            check.migrations(source),
            ["CREATE TABLE a (x INTEGER) STRICT;"],
        )

    def test_every_entry_of_the_list_is_read(self):
        source = (
            "pub(crate) const MIGRATIONS: &[&str] = &[\n"
            '    // 1\n    r#"CREATE TABLE a (x);"#,\n'
            '    // 2\n    r#"ALTER TABLE a ADD COLUMN y;\n"#,\n'
            "];\n"
        )
        self.assertEqual(
            check.migrations(source),
            ["CREATE TABLE a (x);", "ALTER TABLE a ADD COLUMN y;\n"],
        )

    def test_an_entry_the_check_cannot_read_is_refused_not_skipped(self):
        for entry in (
            '"ALTER TABLE a DROP COLUMN x;"',
            'r"ALTER TABLE a DROP COLUMN x;"',
            'r##"ALTER TABLE a DROP COLUMN x;"##',
            "SECOND",
        ):
            source = (
                "pub(crate) const MIGRATIONS: &[&str] = &[\n"
                '    // 1: the first.\n    r#"CREATE TABLE a (x);"#,\n'
                f"    {entry},\n"
                "];\n"
            )
            with self.assertRaises(SystemExit, msg=entry) as refused:
                check.migrations(source)
            self.assertIn("must be a raw string", str(refused.exception))

    def test_appending_a_migration_is_allowed(self):
        new = [OLD, "ALTER TABLE agents ADD COLUMN note TEXT;"]
        self.assertEqual(check.edits([OLD], new), [])
        self.assertEqual(check.losses(check.tables([OLD]), check.tables(new)), [])

    def test_editing_a_released_migration_is_a_break(self):
        self.assertEqual(
            check.edits([OLD], [OLD + " -- tidied"]),
            ["migration 1 changed after its release; append a new migration instead"],
        )

    def test_removing_a_released_migration_is_a_break(self):
        self.assertEqual(check.edits([OLD, "CREATE TABLE b (x);"], [OLD]), ["migration 2 is gone"])

    def test_a_migration_that_drops_is_a_break(self):
        new = [OLD, "ALTER TABLE agents DROP COLUMN name;"]
        self.assertEqual(
            check.losses(check.tables([OLD]), check.tables(new)),
            ["column agents.name is gone"],
        )

    def test_a_migration_that_cannot_run_is_named(self):
        with self.assertRaises(SystemExit) as refused:
            check.tables([OLD, "ALTER TABLE missing ADD COLUMN x TEXT;"])
        self.assertIn("migration 2 does not run", str(refused.exception))

    # SQLite takes this on the empty tables the check builds and refuses it
    # on a store that holds rows, so the check has to name it itself.
    def test_a_required_column_added_by_a_migration_is_a_break(self):
        new = [OLD, "ALTER TABLE agents ADD COLUMN must TEXT NOT NULL;"]
        self.assertEqual(
            check.losses(check.tables([OLD]), check.tables(new)),
            [
                "column agents.must is new, NOT NULL and has no default, "
                "so an existing file cannot take it"
            ],
        )

    def test_growing_is_allowed(self):
        self.assertEqual(
            self.losses(
                "CREATE TABLE agents (id BLOB NOT NULL, name TEXT NOT NULL,"
                " note TEXT, seen INTEGER NOT NULL DEFAULT 0) STRICT;"
                "CREATE TABLE more (id BLOB) STRICT;"
            ),
            [],
        )

    def test_a_table_gone_is_a_break(self):
        self.assertEqual(
            self.losses("CREATE TABLE others (id BLOB) STRICT;"),
            ["table agents is gone"],
        )

    def test_a_column_gone_is_a_break(self):
        self.assertEqual(
            self.losses("CREATE TABLE agents (id BLOB NOT NULL) STRICT;"),
            ["column agents.name is gone"],
        )

    def test_a_column_retyped_is_a_break(self):
        self.assertEqual(
            self.losses(
                "CREATE TABLE agents (id BLOB NOT NULL, name INTEGER NOT NULL) STRICT;"
            ),
            ["column agents.name was TEXT, now INTEGER"],
        )

    def test_a_required_new_column_is_a_break(self):
        self.assertEqual(
            self.losses(
                "CREATE TABLE agents (id BLOB NOT NULL, name TEXT NOT NULL,"
                " must TEXT NOT NULL) STRICT;"
            ),
            [
                "column agents.must is new, NOT NULL and has no default, "
                "so an existing file cannot take it"
            ],
        )

    def test_tightening_an_existing_column_to_not_null_is_a_break(self):
        old = "CREATE TABLE agents (id BLOB PRIMARY KEY, note TEXT) STRICT;"
        new = "CREATE TABLE agents (id BLOB PRIMARY KEY, note TEXT NOT NULL) STRICT;"
        self.assertEqual(
            check.losses(check.tables([old]), check.tables([new])),
            ["column agents.note was nullable, now NOT NULL"],
        )

    def test_dropping_an_index_or_trigger_or_adding_non_strict_table_is_a_break(self):
        old = [
            "CREATE TABLE a (id BLOB PRIMARY KEY, x INTEGER) STRICT;"
            "CREATE INDEX a_x ON a (x);"
            "CREATE TRIGGER a_ins AFTER INSERT ON a BEGIN SELECT 1; END;"
        ]
        dropped = [
            "CREATE TABLE a (id BLOB PRIMARY KEY, x INTEGER) STRICT;"
            "CREATE TABLE loose (x INTEGER);"
        ]
        self.assertEqual(
            check.object_losses(old, dropped),
            [
                "index a_x is gone",
                "trigger a_ins is gone",
                "table loose is not STRICT",
            ],
        )

    def test_relaxing_not_null_or_redefining_objects_or_adding_unique_index_is_a_break(self):
        old_table = "CREATE TABLE a (id BLOB PRIMARY KEY, x INTEGER NOT NULL) STRICT;"
        relaxed = "CREATE TABLE a (id BLOB PRIMARY KEY, x INTEGER) STRICT;"
        self.assertEqual(
            check.losses(check.tables([old_table]), check.tables([relaxed])),
            ["column a.x was NOT NULL, now nullable"],
        )
        old = [
            "CREATE TABLE a (id BLOB PRIMARY KEY, x INTEGER, y INTEGER) STRICT;"
            "CREATE INDEX a_x ON a (x);"
            "CREATE TRIGGER a_ins AFTER INSERT ON a BEGIN SELECT 1; END;"
        ]
        mutated = [
            "CREATE TABLE a (id BLOB PRIMARY KEY, x INTEGER, y INTEGER) STRICT;"
            "CREATE INDEX a_x ON a (y);"
            "CREATE UNIQUE INDEX a_u ON a (y);"
            "CREATE TRIGGER a_ins AFTER INSERT ON a BEGIN SELECT 2; END;"
        ]
        self.assertEqual(
            check.object_losses(old, mutated),
            [
                "index a_x changed definition",
                "index a_u adds a UNIQUE constraint to existing table a",
                "trigger a_ins changed definition",
            ],
        )


class BaselineTest(unittest.TestCase):
    def test_a_nightly_tag_names_its_version(self):
        self.assertEqual(check.tag_version("nightly-v0.11.2"), (0, 11, 2))
        self.assertEqual(check.tag_version("v0.11.0"), (0, 11, 0))
        self.assertEqual(check.tag_version("v0.11.0-rc.1"), (0, 11, 0))
        self.assertTrue(check.under_rule("nightly-v0.11.1"))
        self.assertTrue(check.under_rule("v0.10.44"))
        self.assertFalse(check.under_rule("v0.10.44-rc.1"))
        self.assertFalse(check.under_rule("nightly-v0.10.43"))

    def test_the_newest_release_behind_head_may_be_a_nightly(self):
        # A machine on the nightly channel has run the nightly's migrations,
        # so they are the ones a later build must keep.
        with tempfile.TemporaryDirectory() as directory:
            def git(*args):
                subprocess.run(
                    ["git", "-c", "user.name=t", "-c", "user.email=t@t",
                     "-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false",
                     "-c", "core.hooksPath=/dev/null", *args],
                    cwd=directory, check=True, capture_output=True)

            schema = Path(directory, check.SCHEMA_FILE)
            schema.parent.mkdir(parents=True)
            git("init", "-q")
            for tag, text in (("v0.11.0", "stable"), ("nightly-v0.11.1", "nightly")):
                schema.write_text(text)
                git("add", ".")
                git("commit", "-q", "-m", tag)
                git("tag", "-a", tag, "-m", tag)
            schema.write_text("since")
            git("commit", "-q", "-am", "since")
            with contextlib.chdir(directory):
                self.assertEqual(check.baseline([]), ("nightly-v0.11.1", "nightly"))


if __name__ == "__main__":
    unittest.main()

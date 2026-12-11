import importlib.util
from pathlib import Path
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("fast", ROOT / "scripts" / "fast.py")
assert SPEC is not None and SPEC.loader is not None
fast = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(fast)


class FastTest(unittest.TestCase):
    def test_affected_crates_maps_only_existing_crates(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "crates" / "core-ring").mkdir(parents=True)
            (root / "crates" / "core-ring" / "BUCK").write_text("")
            (root / "crates" / "link-layer").mkdir(parents=True)
            (root / "crates" / "link-layer" / "BUCK").write_text("")
            got = fast.affected_crates(
                [
                    "docs/README.md",
                    "crates/core-ring/src/lib.rs",
                    "crates/core-ring/Cargo.toml",
                    "crates/link-layer/src/trust.rs",
                    "crates/deleted-crate/src/lib.rs",
                ],
                root,
            )
            self.assertEqual(got, ["core-ring", "link-layer"])

    def test_normalize_packages_accepts_names_and_patterns(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "crates" / "xtask").mkdir(parents=True)
            (root / "crates" / "xtask" / "BUCK").write_text("")
            self.assertEqual(
                fast.normalize_packages(["xtask", "crates/xtask/", "//crates/xtask:"], root),
                ["//crates/xtask:", "//crates/xtask:", "//crates/xtask:"],
            )
            with self.assertRaises(SystemExit):
                fast.normalize_packages(["does-not-exist"], root)


    def test_parse_porcelain_z_keeps_both_sides_of_renames(self):
        raw = (
            b"R  crates/link-layer/src/new.rs\x00crates/daemon-core/src/old.rs\x00"
            b" M crates/core-ring/src/lib.rs\x00"
            b"?? crates/xtask/src/caf\xc3\xa9.rs\x00"
        )
        self.assertEqual(
            fast.parse_porcelain_z(raw),
            [
                "crates/link-layer/src/new.rs",
                "crates/daemon-core/src/old.rs",
                "crates/core-ring/src/lib.rs",
                "crates/xtask/src/café.rs",
            ],
        )

    def test_changed_files_fails_on_bad_base_ref(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(SystemExit):
                fast.changed_files(Path(tmp), "nonexistent-ref-12345")

    def test_affected_script_tests_maps_scripts_and_falls_back(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tests_dir = root / "scripts" / "tests"
            tests_dir.mkdir(parents=True)
            (tests_dir / "fast_test.py").write_text("")
            (tests_dir / "flake_log_test.py").write_text("")
            self.assertEqual(
                fast.affected_script_tests(["scripts/fast.py"], root),
                ["//:script-tests-fast"],
            )
            self.assertEqual(
                fast.affected_script_tests(["scripts/tests/flake_log_test.py"], root),
                ["//:script-tests-flake_log"],
            )
            self.assertEqual(
                fast.affected_script_tests(["scripts/flaky.sh"], root),
                ["//:script-tests-fast", "//:script-tests-flake_log"],
            )
            self.assertEqual(
                fast.affected_script_tests(["docs/README.md"], root),
                [],
            )


if __name__ == "__main__":
    unittest.main()

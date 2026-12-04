import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import textwrap
import unittest


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("quarantine", ROOT / "scripts" / "quarantine.py")
assert SPEC is not None and SPEC.loader is not None
q = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = q
SPEC.loader.exec_module(q)


VALID_RUST_BLOCK = textwrap.dedent(
    """\
    // quarantine:
    //   since: 2026-12-01
    //   main: a1b2c3d4
    //   platforms: linux, macos
    //   rate: 3/50 under --load
    //   repro: just flaky --load --ignored //crates/node:integration link_stories::reconnects 50
    //   symptom: timed out waiting for peer inventory after relaunch
    #[ignore = "quarantine: timed out waiting for peer inventory after relaunch"]
    #[test]
    fn reconnects() {}
    """
)


class QuarantineScanTest(unittest.TestCase):
    def test_rust_valid_quarantine_block(self):
        entries, violations = q.scan_rust("crates/node/tests/link_stories.rs", VALID_RUST_BLOCK)
        self.assertEqual(violations, [])
        self.assertEqual(len(entries), 1)
        e = entries[0]
        self.assertEqual(e.surface, "rust")
        self.assertEqual(e.target, "//crates/node:integration")
        self.assertEqual(e.name, "link_stories::reconnects")
        self.assertEqual(e.platforms, ("linux", "macos"))

    def test_rust_block_above_test_attribute(self):
        src = textwrap.dedent(
            """\
            // quarantine:
            //   since: 2026-12-01
            //   main: a1b2c3d4
            //   platforms: linux
            //   rate: 2/20
            //   repro: just flaky --load --ignored //crates/node:unit my_unit_test 20
            //   symptom: occasional timing race
            #[test]
            #[ignore = "quarantine: occasional timing race"]
            fn my_unit_test() {}
            """
        )
        entries, violations = q.scan_rust("crates/node/src/lib.rs", src)
        self.assertEqual(violations, [])
        self.assertEqual(len(entries), 1)
        self.assertEqual(entries[0].target, "//crates/node:unit")
        self.assertEqual(entries[0].name, "my_unit_test")

    def test_rust_rejects_bare_and_unclassified_ignore(self):
        src = textwrap.dedent(
            """\
            #[ignore]
            #[test]
            fn bare() {}

            #[ignore = "flaky on CI"]
            #[test]
            fn unclassified() {}

            #[cfg_attr(windows, ignore = "quarantine: slow")]
            #[test]
            fn windows_only_ignore() {}
            """
        )
        _, violations = q.scan_rust("crates/node/tests/foo.rs", src)
        self.assertEqual(len(violations), 3)

    def test_rust_allows_miri_and_models_nightly_and_ignores_comments(self):
        src = textwrap.dedent(
            """\
            // #[ignore] inside a comment should not match
            const EXAMPLE: &str = "#[ignore = \\"in string\\"]";

            #[cfg_attr(
                miri,
                ignore = "starts SQLite, which Miri cannot run"
            )]
            #[test]
            fn miri_ok() {}
            """
        )
        entries, violations = q.scan_rust("crates/app-ffi/src/tests.rs", src)
        self.assertEqual(entries, [])
        self.assertEqual(violations, [])

        models_src = '#[ignore = "nightly bounds: minutes on every core"]\n#[test]\nfn big() {}\n'
        entries, violations = q.scan_rust("crates/models/tests/family.rs", models_src)
        self.assertEqual(entries, [])
        self.assertEqual(violations, [])

    def test_rust_char_literal_quote_and_multiline_sibling_attrs(self):
        src = textwrap.dedent(
            """\
            fn quote_helper(ch: char, b: u8) -> bool {
                ch == '"' || ch == '\\'' || b == b'"'
            }

            fn lifetime<'a>(s: &'a str) -> &'a str { s }

            // quarantine:
            //   since: 2026-12-01
            //   main: a1b2c3d4
            //   platforms: linux
            //   rate: 1/20
            //   repro: just flaky --load --ignored //crates/node:unit multiline_attr_test 20
            //   symptom: timing race
            #[tokio::test(
                flavor = "multi_thread",
                worker_threads = 2
            )]
            #[ignore = "quarantine: timing race"]
            #[should_panic(expected = "[")]
            async fn multiline_attr_test() {}
            """
        )
        entries, violations = q.scan_rust("crates/node/src/lib.rs", src)
        self.assertEqual(violations, [])
        self.assertEqual(len(entries), 1)
        self.assertEqual(entries[0].name, "multiline_attr_test")

    def test_rust_rejects_bad_metadata_and_orphan_block(self):
        bad = textwrap.dedent(
            """\
            // quarantine:
            //   since: 2026-99-99
            //   main: notasha
            //   platforms: plan9
            //   rate: 1/10
            //   repro: just test
            //   symptom: boom
            #[ignore = "quarantine: boom"]
            #[test]
            fn broken_meta() {}

            // quarantine:
            //   since: 2026-12-01
            fn orphan_comment() {}
            """
        )
        _, violations = q.scan_rust("crates/node/tests/foo.rs", bad)
        self.assertGreaterEqual(len(violations), 4)
        self.assertTrue(any("orphan" in v.message for v in violations))

    def test_journeys_manifest_valid_and_invalid(self):
        valid = json.dumps(
            {
                "journeys": [
                    {
                        "id": "reach-host",
                        "clients": ["terminal"],
                        "quarantine": {
                            "since": "2026-12-01",
                            "main": "deadbeef",
                            "platforms": ["linux", "macos"],
                            "rate": "1/20",
                            "repro": "just journey terminal reach-host",
                            "symptom": "timed out waiting for peer",
                        },
                    }
                ]
            }
        )
        entries, violations = q.scan_journeys("journeys/manifest.json", valid)
        self.assertEqual(violations, [])
        self.assertEqual(len(entries), 1)
        self.assertEqual(entries[0].surface, "journey")
        self.assertEqual(entries[0].name, "reach-host")

        invalid = json.dumps({"journeys": [{"id": "reach-host", "quarantine": {"since": "2026-12-01"}}]})
        _, violations = q.scan_journeys("journeys/manifest.json", invalid)
        self.assertGreaterEqual(len(violations), 1)

    def test_apple_quarantine_and_swiftui_disabled_modifier(self):
        src = textwrap.dedent(
            """\
            import XCTest
            final class SampleTests: XCTestCase {
                func testFlaky() throws {
                    // quarantine:
                    //   since: 2026-12-01
                    //   main: abcdef12
                    //   platforms: macos
                    //   rate: 2/20
                    //   repro: just mac test
                    //   symptom: sheet focus race
                    if ProcessInfo.processInfo.environment["AMUX_RUN_QUARANTINED"] != "1" {
                        throw XCTSkip("quarantine: sheet focus race")
                    }
                }
                func helperView() {
                    Button("Go").disabled(true)
                }
            }
            """
        )
        entries, violations = q.scan_apple("apps/apple/Mac/Tests/SampleTests.swift", src)
        self.assertEqual(violations, [])
        self.assertEqual(len(entries), 1)
        self.assertEqual(entries[0].name, "testFlaky")

        bad = 'func testBad() throws { throw XCTSkip("flaky") }\n@Test(.disabled("flaky"))\nfunc t() {}\n'
        _, violations = q.scan_apple("apps/apple/Mac/Tests/SampleTests.swift", bad)
        self.assertEqual(len(violations), 2)

    def test_android_quarantine_and_ignore_ban(self):
        src = textwrap.dedent(
            """\
            import org.junit.Assume
            import org.junit.Test
            class SampleTest {
                @Test
                fun flakyCase() {
                    // quarantine:
                    //   since: 2026-12-01
                    //   main: abcdef12
                    //   platforms: linux
                    //   rate: 1/20
                    //   repro: just android unit
                    //   symptom: frame timing race
                    Assume.assumeTrue("quarantine: frame timing race", System.getenv("AMUX_RUN_QUARANTINED") == "1")
                }
            }
            """
        )
        entries, violations = q.scan_android("apps/android/features/src/test/kotlin/SampleTest.kt", src)
        self.assertEqual(violations, [])
        self.assertEqual(len(entries), 1)
        self.assertEqual(entries[0].name, "flakyCase")
        self.assertEqual(entries[0].target, "//apps/android/features:")

        bad = '@Ignore("flaky")\n@Test fun skipped() {}\n'
        _, violations = q.scan_android("apps/android/features/src/test/kotlin/SampleTest.kt", bad)
        self.assertEqual(len(violations), 1)

    def test_js_quarantine_and_unclassified_skip(self):
        src = textwrap.dedent(
            """\
            test("connects popup", async () => {
              // quarantine:
              //   since: 2026-12-01
              //   main: abcdef12
              //   platforms: linux
              //   rate: 1/20
              //   repro: just browser test
              //   symptom: popup connect race
              test.skip(!process.env.AMUX_RUN_QUARANTINED, "quarantine: popup connect race");
            });
            """
        )
        entries, violations = q.scan_js("js/extension/test/e2e/popup.spec.ts", src)
        self.assertEqual(violations, [])
        self.assertEqual(len(entries), 1)
        self.assertEqual(entries[0].target, "//js:e2e")
        self.assertEqual(entries[0].name, "connects popup")

        bad = 'test.skip("broken", () => {});\n'
        _, violations = q.scan_js("js/extension/test/e2e/popup.spec.ts", bad)
        self.assertEqual(len(violations), 1)


class QuarantineDiffCheckTest(unittest.TestCase):
    def setUp(self):
        self.room = tempfile.TemporaryDirectory()
        self.repo = Path(self.room.name)
        self._git("init", "-b", "main")
        self._git("config", "user.email", "test@example.com")
        self._git("config", "user.name", "Test")
        (self.repo / "crates/node/src").mkdir(parents=True)
        (self.repo / "crates/node/src/lib.rs").write_text(
            "pub fn answer() -> u32 { 42 }\n\n#[test]\nfn flaky_one() {}\n",
            encoding="utf-8",
        )
        (self.repo / "journeys").mkdir(parents=True)
        (self.repo / "journeys/manifest.json").write_text(
            json.dumps({"journeys": [{"id": "reach-host", "clients": ["terminal"]}]}, indent=2) + "\n",
            encoding="utf-8",
        )
        self._git("add", ".")
        self._git("commit", "-m", "base")
        self.base = self._git("rev-parse", "HEAD")

    def tearDown(self):
        self.room.cleanup()

    def _git(self, *args: str) -> str:
        return subprocess.run(
            ["git", *args], cwd=self.repo, check=True, text=True, capture_output=True
        ).stdout.strip()

    def test_standalone_rust_quarantine_in_src_passes(self):
        (self.repo / "crates/node/src/lib.rs").write_text(
            "pub fn answer() -> u32 { 42 }\n\n" + VALID_RUST_BLOCK.replace("fn reconnects()", "fn flaky_one()"),
            encoding="utf-8",
        )
        self._git("commit", "-am", "quarantine: flaky_one")
        self.assertEqual(q.check_diff(self.repo, self.base, "HEAD"), [])

    def test_mixed_quarantine_and_production_edit_fails(self):
        (self.repo / "crates/node/src/lib.rs").write_text(
            "pub fn answer() -> u32 { 99 }\n\n" + VALID_RUST_BLOCK.replace("fn reconnects()", "fn flaky_one()"),
            encoding="utf-8",
        )
        self._git("commit", "-am", "feature + snuck quarantine")
        errors = q.check_diff(self.repo, self.base, "HEAD")
        self.assertTrue(errors)

    def test_standalone_journey_quarantine_passes(self):
        (self.repo / "journeys/manifest.json").write_text(
            json.dumps(
                {
                    "journeys": [
                        {
                            "id": "reach-host",
                            "clients": ["terminal"],
                            "quarantine": {
                                "since": "2026-12-01",
                                "main": "a1b2c3d4",
                                "platforms": ["linux"],
                                "rate": "1/20",
                                "repro": "just journey terminal reach-host",
                                "symptom": "timeout",
                            },
                        }
                    ]
                },
                indent=2,
            )
            + "\n",
            encoding="utf-8",
        )
        self._git("commit", "-am", "quarantine: reach-host")
        self.assertEqual(q.check_diff(self.repo, self.base, "HEAD"), [])

    def test_standalone_rust_quarantine_multiline_rustfmt_passes(self):
        wrapped = textwrap.dedent(
            """\
            // quarantine:
            //   since: 2026-12-01
            //   main: a1b2c3d4
            //   platforms: linux, macos
            //   rate: 3/50 under --load
            //   repro: just flaky --load --ignored //crates/node:unit flaky_one 50
            //   symptom: timed out waiting for peer inventory after relaunch on busy runner
            #[ignore = "quarantine: [worker] timed out waiting for peer inventory \\
                after relaunch on busy runner"]
            #[test]
            fn flaky_one() {}
            """
        )
        (self.repo / "crates/node/src/lib.rs").write_text(
            "pub fn answer() -> u32 { 42 }\n\n" + wrapped,
            encoding="utf-8",
        )
        self._git("commit", "-am", "quarantine: wrapped flaky_one")
        self.assertEqual(q.check_diff(self.repo, self.base, "HEAD"), [])

    def test_removing_quarantine_alongside_fix_passes(self):
        # First land a quarantine on base.
        (self.repo / "crates/node/src/lib.rs").write_text(
            "pub fn answer() -> u32 { 42 }\n\n" + VALID_RUST_BLOCK.replace("fn reconnects()", "fn flaky_one()"),
            encoding="utf-8",
        )
        self._git("commit", "-am", "quarantine: flaky_one")
        quarantined_base = self._git("rev-parse", "HEAD")

        # Now fix production code and remove the quarantine in one commit.
        (self.repo / "crates/node/src/lib.rs").write_text(
            "pub fn answer() -> u32 { 43 }\n\n#[test]\nfn flaky_one() {}\n",
            encoding="utf-8",
        )
        self._git("commit", "-am", "fix: flaky_one")
        self.assertEqual(q.check_diff(self.repo, quarantined_base, "HEAD"), [])


class QuarantineProbeAndLockTest(unittest.TestCase):
    def test_probe_verdict_uses_passed_not_healed(self):
        self.assertEqual(q.probe_verdict(10, 10, probe=True), "PASSED")
        self.assertEqual(q.probe_verdict(7, 10, probe=True), "FLAKING")
        self.assertEqual(q.probe_verdict(0, 10, probe=True), "BROKEN")
        self.assertEqual(q.probe_verdict(1, 1, probe=False), "PASS")
        self.assertEqual(q.probe_verdict(0, 1, probe=False), "FAIL")

    def test_probe_rust_command_supports_load_mode(self):
        entry = q.Entry(
            surface="rust",
            path="crates/node/tests/link_stories.rs",
            line=10,
            name="link_stories::reconnects",
            target="//crates/node:integration",
            since="2026-12-01",
            main="a1b2c3d4",
            platforms=("linux",),
            rate="1/20",
            repro="just flaky --load --ignored //crates/node:integration link_stories::reconnects 20",
            symptom="timeout",
        )
        cmd_plain, env_plain = q.probe_rust_command(Path("/repo"), entry, rounds=10, load=False)
        self.assertEqual(cmd_plain[0], "/repo/scripts/buck2")
        self.assertEqual(env_plain["AMUX_TEST_IGNORED"], "only")
        self.assertEqual(env_plain["AMUX_TEST_REPEAT"], "10")
        self.assertEqual(env_plain["AMUX_TEST_PROBE"], "1")

        cmd_load, _ = q.probe_rust_command(Path("/repo"), entry, rounds=10, load=True)
        self.assertEqual(
            cmd_load,
            [
                "sh",
                "/repo/scripts/flaky.sh",
                "--load",
                "--ignored-only",
                "--probe",
                "//crates/node:integration",
                "link_stories::reconnects",
                "10",
            ],
        )

    def test_parse_runner_summary_uses_final_summary_line(self):
        out = (
            "PASS  my_test (0.10s)\n"
            "  inner output says 99 passed, 0 failed\n"
            "\n"
            "0 passed, 1 failed\n"
        )
        self.assertEqual(q.parse_runner_summary(out), (0, 1))
        self.assertIsNone(q.parse_runner_summary("error: could not compile `node`"))

    def test_classify_verify_result_never_fails_open_on_build_or_empty(self):
        # Build failure or bad target -> error, never reproduced.
        self.assertEqual(q.classify_verify_result(1, "Command failed: unknown target //crates/nope:unit"), ("error", 0, 0))
        # Filter matched 0 tests -> error, never not_reproduced or reproduced.
        self.assertEqual(q.classify_verify_result(0, "\n0 passed, 0 failed\n"), ("error", 0, 0))
        # Real test failure -> reproduced.
        self.assertEqual(q.classify_verify_result(1, "FAIL foo (0.2s)\n\n3 passed, 1 failed\n"), ("reproduced", 3, 1))
        # All tests passed -> not_reproduced.
        self.assertEqual(q.classify_verify_result(0, "PASS foo (0.2s)\n\n20 passed, 0 failed\n"), ("not_reproduced", 20, 0))
        # Non-zero exit despite 0 failed -> error.
        self.assertEqual(q.classify_verify_result(1, "PASS foo (0.2s)\n\n1 passed, 0 failed\n"), ("error", 1, 0))

    def test_non_rust_hermetic_surfaces_report_unsupported_not_passed(self):
        for surface, path, target in (
            ("apple", "apps/apple/Mac/Tests/SampleTests.swift", "//apps/apple:AmuxMacTests"),
            ("android", "apps/android/features/src/test/kotlin/SampleTest.kt", "//apps/android/features:"),
            ("js", "js/extension/test/e2e/popup.spec.ts", "//js:e2e"),
        ):
            entry = q.Entry(
                surface=surface,
                path=path,
                line=10,
                name="flaky",
                target=target,
                since="2026-12-01",
                main="a1b2c3d4",
                platforms=("linux",),
                rate="1/20",
                repro="manual",
                symptom="race",
            )
            passed, total, detail = q._run_entry_rounds(Path("/repo"), entry, rounds=10)
            self.assertIsNone(passed)
            self.assertEqual(total, 10)
            self.assertIn("unsupported", detail)
            self.assertEqual(q.probe_verdict(passed, total, probe=True), "UNSUPPORTED")

    def test_acquire_lock_serializes_concurrent_callers(self):
        import threading
        import time

        with tempfile.TemporaryDirectory() as tmp:
            lock_path = Path(tmp) / "lock"
            events: list[str] = []
            entered = threading.Event()
            release = threading.Event()
            waited = threading.Event()

            def holder():
                with q.acquire_lock(lock_path):
                    events.append("holder-in")
                    entered.set()
                    release.wait(5)
                    events.append("holder-out")

            def contender():
                entered.wait(5)
                with q.acquire_lock(lock_path, on_wait=lambda: waited.set()):
                    events.append("contender-in")

            t1 = threading.Thread(target=holder)
            t2 = threading.Thread(target=contender)
            t1.start()
            t2.start()
            self.assertTrue(waited.wait(5), "second caller should wait on the lock")
            time.sleep(0.05)
            release.set()
            t1.join(5)
            t2.join(5)
            self.assertEqual(events, ["holder-in", "holder-out", "contender-in"])


if __name__ == "__main__":
    unittest.main()

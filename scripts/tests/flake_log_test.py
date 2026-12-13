import datetime
import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("flake_log", ROOT / "scripts" / "flake_log.py")
assert SPEC is not None and SPEC.loader is not None
flake_log = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(flake_log)


class FlakeLogTest(unittest.TestCase):
    def test_parse_events_ignores_passing_test_runner_self_test_output(self):
        sample = """\
[2026-12-10T22:32:32+01:00] ✓ Pass: root//:script-tests-test_runner (0.4s)
[2026-12-10T22:32:32+01:00] ---- STDERR ----
[2026-12-10T22:32:32+01:00] CONFIRMED FAIL  fails (failed 2/2)
[2026-12-10T22:32:32+01:00] FLAKY SIGNAL  flaky-once (failed in 1.00s, PASSED retry in 0.05s; run still fails)
[2026-12-10T22:32:50+01:00] ✗ Fail: root//crates/os:unit (12.6s)
[2026-12-10T22:32:50+01:00] ---- STDOUT ----
[2026-12-10T22:32:50+01:00] FLAKY SIGNAL  process::unix::tether::tests::releasing_an_empty_group_is_prompt (failed in 2.70s, PASSED retry in 0.82s; run still fails)
[2026-12-10T22:33:10+01:00] ✗ Fail: root//crates/node:integration-3 (5.1s)
[2026-12-10T22:33:10+01:00] CONFIRMED FAIL  outside_chats::the_chats_a_person_had_are_listed_newest_first (failed 2/2)
Tests finished: Pass 164. Fail 2.
"""
        events = flake_log.parse_events(sample)
        self.assertEqual(
            events,
            [
                {
                    "kind": "flaky",
                    "target": "//crates/os:unit",
                    "test": "process::unix::tether::tests::releasing_an_empty_group_is_prompt",
                    "failed_s": 2.70,
                    "retry_s": 0.82,
                },
                {
                    "kind": "confirmed",
                    "target": "//crates/node:integration-3",
                    "test": "outside_chats::the_chats_a_person_had_are_listed_newest_first",
                },
            ],
        )

    def test_record_load_and_format_report(self):
        with tempfile.TemporaryDirectory() as tmp:
            log_path = Path(tmp) / "flakes.jsonl"
            sample = (
                "✗ Fail: root//crates/os:unit (4.2s)\n"
                "FLAKY SIGNAL  tether::prompt (failed in 2.20s, PASSED retry in 0.08s; run still fails)\n"
            )
            first = flake_log.record_from_text(sample, root=ROOT, log_path=log_path, source="premerge")
            second = flake_log.record_from_text(sample, root=ROOT, log_path=log_path, source="test")
            self.assertEqual(len(first), 1)
            self.assertEqual(len(second), 1)

            # Append an old entry outside the 14-day window to verify cutoff filtering.
            old = dict(first[0], ts="2020-01-01T00:00:00Z", test="old::flake")
            with log_path.open("a", encoding="utf-8") as handle:
                handle.write(json.dumps(old) + "\n")

            recent = flake_log.load_entries(
                log_path,
                days=14,
                now=datetime.datetime.now(datetime.timezone.utc),
            )
            self.assertEqual(len(recent), 2)
            report = flake_log.format_report(recent, log_path=log_path, days=14, include_confirmed=False)
            self.assertIn("2x  REPEAT //crates/os:unit :: tether::prompt", report)
            self.assertNotIn("old::flake", report)

    def test_a_test_that_flaked_in_two_shards_of_its_suite_is_one_repeat(self):
        def sample(shard: int) -> str:
            return (
                f"✗ Fail: root//crates/node:integration-{shard} (4.2s)\n"
                "FLAKY SIGNAL  daemon::ring (failed in 0.15s, PASSED retry in 0.10s; run still fails)\n"
            )

        with tempfile.TemporaryDirectory() as tmp:
            log_path = Path(tmp) / "flakes.jsonl"
            now = datetime.datetime.now(datetime.timezone.utc)
            flake_log.record_from_text(sample(2), root=ROOT, log_path=log_path)
            flake_log.record_landing(
                sample(3), at=now - datetime.timedelta(hours=1), branch="feature", sha="abc", log_path=log_path
            )
            entries = flake_log.load_entries(log_path)
            report = flake_log.format_report(entries, log_path=log_path, days=14, include_confirmed=False)

        self.assertEqual([row["source"] for row in entries], ["landing", "test"])
        self.assertIsNone(entries[0]["loadavg"])
        self.assertIn("2x  REPEAT //crates/node:integration :: daemon::ring", report)
        self.assertIn("(landing, feature)", report)


if __name__ == "__main__":
    unittest.main()

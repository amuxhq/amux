"""Whether CI passed a commit, and what its full run does (scripts/ci_green.py):
only `success` passes, every job a release relies on must pass in one run,
a scheduled run of a commit already judged runs nothing, and a nightly's
version is the patch after the highest release of either kind."""

import contextlib
import importlib.util
import io
import os
import re
import unittest
from pathlib import Path
from unittest import mock

SCRIPTS = Path(__file__).resolve().parent.parent
ROOT = SCRIPTS.parent


def load(name: str):
    spec = importlib.util.spec_from_file_location(name, SCRIPTS / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ci_green = load("ci_green")
AMUX = ["linux", "windows", "macos-tests", "macos-journeys", "mac-app"]


def full(conclusion: str = "success", **overrides: str) -> dict[str, str]:
    jobs = {name: conclusion for name in ci_green.JOBS.values()}
    jobs.update({ci_green.JOBS[key.replace("_", "-")]: value for key, value in overrides.items()})
    return jobs


class Green(unittest.TestCase):
    def test_every_job_passes_in_one_run(self):
        self.assertTrue(ci_green.green([("schedule", full())], AMUX))
        self.assertTrue(ci_green.green([("schedule", full(iphone="failure"))], AMUX), "the iPhone app is not amux's")
        self.assertFalse(ci_green.green([("schedule", full(iphone="failure"))], ["iphone"]))

    def test_skipped_and_cancelled_are_not_passes(self):
        for conclusion in ["skipped", "cancelled", "failure", "", "neutral"]:
            self.assertFalse(ci_green.green([("schedule", full(windows=conclusion))], AMUX), conclusion)

    def test_a_push_runs_only_the_linux_gate_so_it_covers_nothing_else(self):
        push = {"Linux gate": "success"}
        self.assertTrue(ci_green.green([("push", push)], ["linux"]))
        self.assertFalse(ci_green.green([("push", push)], AMUX))

    def test_two_half_runs_are_not_one_whole_one(self):
        first = full(windows="failure")
        second = full(mac_app="cancelled")
        self.assertFalse(ci_green.green([("schedule", first), ("workflow_dispatch", second)], AMUX))

    def test_events_narrow_the_runs(self):
        self.assertFalse(ci_green.green([("pull_request", full())], list(ci_green.JOBS), ci_green.FULL_EVENTS))
        self.assertTrue(ci_green.green([("workflow_dispatch", full())], list(ci_green.JOBS), ci_green.FULL_EVENTS))

    def test_a_shortfall_names_what_did_not_pass(self):
        said = ci_green.shortfall([("schedule", full(windows="cancelled"))], AMUX)
        self.assertIn("Windows (cancelled)", said)
        self.assertIn("no completed run", ci_green.shortfall([], AMUX))

    def test_the_job_names_are_the_workflows(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text()
        named = set(re.findall(r"^    name: (.+)$", workflow, re.MULTILINE))
        for name in [*ci_green.JOBS.values(), ci_green.PUBLISHED]:
            self.assertIn(name, named)

    def test_a_commit_is_judged_once_its_nightly_is_published(self):
        published = {**full(), ci_green.PUBLISHED: "success"}
        self.assertTrue(ci_green.judged([("schedule", published)]))
        self.assertFalse(ci_green.judged([("workflow_dispatch", full())]), "tested, never published")
        self.assertFalse(ci_green.judged([("schedule", {**full(), ci_green.PUBLISHED: "failure"})]))
        self.assertFalse(ci_green.judged([("push", published)]))
        self.assertFalse(ci_green.judged([("schedule", {**published, "Windows": "skipped"})]))


class Vouching(unittest.TestCase):
    def test_only_a_version_bump_is_vouched_for(self):
        self.assertTrue(ci_green.only_versions([]))
        self.assertTrue(ci_green.only_versions(["apps/apple/version.bzl", "apps/android/app/version.bzl"]))
        self.assertFalse(ci_green.only_versions(["apps/apple/version.bzl", "crates/node/src/lib.rs"]))


class Plan(unittest.TestCase):
    def test_a_scheduled_run_of_a_judged_commit_runs_nothing(self):
        outputs, why = ci_green.plan("schedule", {}, True, ["v0.10.7"])
        self.assertEqual({outputs[key] for key in ci_green.JOBS}, {"false"})
        self.assertEqual(outputs["publish"], "false")
        self.assertIn("already", why)

    def test_a_scheduled_run_otherwise_runs_everything_and_publishes(self):
        outputs, _ = ci_green.plan("schedule", {}, False, ["v0.10.7", "nightly-v0.10.9", "mac-v0.0.6", "ios-v1.0.44-b54"])
        self.assertEqual({outputs[key] for key in ci_green.JOBS}, {"true"})
        self.assertEqual(outputs["publish"], "true")
        self.assertEqual(outputs["version"], "0.10.10")

    def test_a_dispatch_runs_what_it_names(self):
        outputs, _ = ci_green.plan("workflow_dispatch", {"jobs": "windows, iphone"}, False, [])
        self.assertEqual([key for key in ci_green.JOBS if outputs[key] == "true"], ["windows", "iphone"])
        self.assertEqual(outputs["publish"], "false")
        self.assertEqual(outputs["version"], "0.0.1")
        with self.assertRaises(SystemExit):
            ci_green.plan("workflow_dispatch", {"jobs": "linux,phone"}, False, [])

    def test_a_dispatch_publishes_only_from_every_job_a_nightly_needs(self):
        outputs, _ = ci_green.plan("workflow_dispatch", {"publish_nightly": "true", "version": "v0.11.2"}, False, [])
        self.assertEqual((outputs["publish"], outputs["version"]), ("true", "0.11.2"))
        with self.assertRaises(SystemExit):
            ci_green.plan("workflow_dispatch", {"jobs": "linux,windows", "publish_nightly": "true"}, False, [])
        with self.assertRaises(SystemExit):
            ci_green.plan("workflow_dispatch", {"version": "0.11", "publish_nightly": "true"}, False, [])
        ci_green.plan("workflow_dispatch", {"version": "0.11"}, False, [])

    def test_a_run_started_as_scheduled_plans_as_the_schedule_does(self):
        env = {"GITHUB_EVENT_NAME": "workflow_dispatch", "INPUT_SCHEDULED": "true", "INPUT_JOBS": "all", "GITHUB_REF": "refs/heads/main"}
        judged = {**full(), ci_green.PUBLISHED: "success"}
        for runs, ran in [([("workflow_dispatch", judged)], "false"), ([], "true")]:
            said = io.StringIO()
            with (
                mock.patch.dict(os.environ, env, clear=True),
                mock.patch.object(ci_green, "git", return_value=""),
                mock.patch.object(ci_green, "runs_at", return_value=runs),
                contextlib.redirect_stdout(said),
            ):
                ci_green.plan_in_ci()
            self.assertIn(f"macos_tests={ran}", said.getvalue())
            self.assertIn(f"publish={ran}", said.getvalue())

    def test_a_push_has_no_full_run(self):
        with self.assertRaises(SystemExit):
            ci_green.plan("push", {}, False, [])


class Versions(unittest.TestCase):
    def test_the_next_version_is_above_both_kinds_of_release(self):
        self.assertEqual(ci_green.next_version(["v0.10.7", "v0.9.12"]), "0.10.8")
        self.assertEqual(ci_green.next_version(["v0.10.7", "nightly-v0.11.3"]), "0.11.4")
        self.assertEqual(ci_green.next_version(["v0.12.0", "nightly-v0.11.3"]), "0.12.1")
        self.assertEqual(ci_green.next_version(["mac-v0.0.6", "browser-v0.1.0"]), "0.0.1")


if __name__ == "__main__":
    unittest.main()

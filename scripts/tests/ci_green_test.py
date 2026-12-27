"""Whether CI passed a commit across ci.yml + verify.yml, and how nightly
releases are planned (scripts/ci_green.py)."""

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
AMUX = ["linux", "mac", "windows"]


def all_green(**overrides: str) -> dict[str, list[tuple[str, dict[str, str]]]]:
    by_wf: dict[str, dict[str, str]] = {}
    for key, (wf, name) in ci_green.JOBS.items():
        by_wf.setdefault(wf, {})[name] = overrides.get(key, "success")
    return {wf: [("schedule", jobs)] for wf, jobs in by_wf.items()}


class Green(unittest.TestCase):
    def test_every_job_passes_on_its_workflow(self):
        self.assertTrue(ci_green.green(all_green(), AMUX))
        self.assertTrue(ci_green.green(all_green(iphone="failure"), AMUX), "the iPhone lane is not amux's")
        self.assertFalse(ci_green.green(all_green(iphone="failure"), ["iphone"]))

    def test_skipped_and_cancelled_are_not_passes(self):
        for conclusion in ["skipped", "cancelled", "failure", "", "neutral"]:
            self.assertFalse(ci_green.green(all_green(windows=conclusion), AMUX), conclusion)

    def test_push_ci_covers_linux_alone(self):
        push_only = {"ci.yml": [("push", {"Linux gate": "success"})]}
        self.assertTrue(ci_green.green(push_only, ["linux"]))
        self.assertFalse(ci_green.green(push_only, AMUX))

    def test_targeted_verify_reruns_for_the_same_commit_combine(self):
        runs = {
            "ci.yml": [("push", {"Linux gate": "success"})],
            "verify.yml": [
                ("workflow_dispatch", {"macOS": "success", "Windows": "failure"}),
                ("workflow_dispatch", {"Windows": "success"}),
            ],
        }
        self.assertTrue(ci_green.green(runs, AMUX))

    def test_shortfall_names_what_did_not_pass(self):
        said = ci_green.shortfall(all_green(windows="cancelled"), AMUX)
        self.assertIn("Windows (cancelled)", said)
        self.assertIn("no completed run", ci_green.shortfall({}, AMUX))

    def test_job_names_match_workflows(self):
        for workflow, name in [*ci_green.JOBS.values(), (ci_green.NIGHTLY_WORKFLOW, ci_green.PUBLISHED)]:
            text = (ROOT / ".github/workflows" / workflow).read_text()
            named = set(re.findall(r"^    name: (.+)$", text, re.MULTILINE))
            self.assertIn(name, named, f"{name!r} missing from {workflow}")

    def test_published_detects_completed_nightly_publish(self):
        self.assertTrue(ci_green.published([("schedule", {ci_green.PUBLISHED: "success"})]))
        self.assertFalse(ci_green.published([("schedule", {ci_green.PUBLISHED: "failure"})]))
        self.assertFalse(ci_green.published([]))


class Vouching(unittest.TestCase):
    def test_only_a_version_bump_is_vouched_for(self):
        self.assertTrue(ci_green.only_versions([]))
        self.assertTrue(ci_green.only_versions(["apps/apple/version.bzl", "apps/android/app/version.bzl"]))
        self.assertFalse(ci_green.only_versions(["apps/apple/version.bzl", "crates/node/src/lib.rs"]))


class Covered(unittest.TestCase):
    def test_a_nightlys_missing_checks_are_run_at_its_own_commit(self):
        for rev, ref in [("nightly-v0.10.46", "nightly-v0.10.46"), ("HEAD", "main")]:
            said = io.StringIO()
            with (
                mock.patch.object(ci_green, "git", return_value="a" * 40),
                mock.patch.object(ci_green, "vouching", return_value=["a" * 40]),
                mock.patch.object(ci_green, "runs_at", return_value=[]),
                contextlib.redirect_stderr(said),
            ):
                self.assertEqual(ci_green.covered(rev, AMUX), 1)
            self.assertIn(f"--ref {ref} -f jobs=mac,windows", said.getvalue())


class PlanNightly(unittest.TestCase):
    def test_scheduled_run_of_published_commit_skips(self):
        outputs, why = ci_green.plan_nightly(True, "", True, ["v0.10.7"])
        self.assertEqual(outputs, {"run": "false", "version": ""})
        self.assertIn("already", why)

    def test_scheduled_run_of_new_commit_picks_next_patch(self):
        outputs, _ = ci_green.plan_nightly(True, "", False, ["v0.10.7", "nightly-v0.10.9", "mac-v0.0.6"])
        self.assertEqual(outputs, {"run": "true", "version": "0.10.10"})

    def test_manual_dispatch_accepts_explicit_version_and_runs_even_if_published(self):
        outputs, _ = ci_green.plan_nightly(False, "v0.11.2", True, ["v0.10.7"])
        self.assertEqual(outputs, {"run": "true", "version": "0.11.2"})
        with self.assertRaises(SystemExit):
            ci_green.plan_nightly(False, "0.11", False, [])

    def test_plan_nightly_in_ci_skips_when_already_published(self):
        env = {"GITHUB_EVENT_NAME": "schedule", "GITHUB_REF": "refs/heads/main"}
        for runs, expected_run in [([("schedule", {ci_green.PUBLISHED: "success"})], "false"), ([], "true")]:
            said = io.StringIO()
            with (
                mock.patch.dict(os.environ, env, clear=True),
                mock.patch.object(ci_green, "git", return_value=""),
                mock.patch.object(ci_green, "runs_at", return_value=runs),
                contextlib.redirect_stdout(said),
            ):
                ci_green.plan_nightly_in_ci()
            self.assertIn(f"run={expected_run}", said.getvalue())


class Versions(unittest.TestCase):
    def test_the_next_version_is_above_both_kinds_of_release(self):
        self.assertEqual(ci_green.next_version(["v0.10.7", "v0.9.12"]), "0.10.8")
        self.assertEqual(ci_green.next_version(["v0.10.7", "nightly-v0.11.3"]), "0.11.4")
        self.assertEqual(ci_green.next_version(["v0.12.0", "nightly-v0.11.3"]), "0.12.1")
        self.assertEqual(ci_green.next_version(["mac-v0.0.6", "browser-v0.1.0"]), "0.0.1")


if __name__ == "__main__":
    unittest.main()

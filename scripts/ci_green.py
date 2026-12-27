#!/usr/bin/env python3
"""Whether CI passed a commit, and what a nightly release run does.

    ci_green.py covered REV JOB...   exit 0 when completed runs of the owning
                                     workflows at REV's commit passed every JOB
                                     (linux, mac, windows, iphone); otherwise
                                     say why and exit 1
    ci_green.py plan-nightly         in `nightly-release.yml`'s `plan` job:
                                     whether to build and publish a nightly and
                                     at which version, as `key=value` lines in
                                     GITHUB_OUTPUT

A push or pull request runs the Linux gate (`ci.yml`); daily and on-demand
platform verification runs in `verify.yml` (`mac`, `windows`, `iphone`). A
stable release asks for every job it relies on to have concluded `success` on
its owning workflow at the commit (or an ancestor separated only by mobile
version-number bumps). Skipped, cancelled or failed jobs judge nothing.

A scheduled nightly run (`nightly-release.yml`) whose commit already has a
release tag (`v*` / `nightly-v*`) or a completed nightly publish run does
nothing, so an unchanged main does not spin up macOS runners twice a day.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys

# Each job key mapped to (workflow filename, job display name in that workflow).
JOBS: dict[str, tuple[str, str]] = {
    "linux": ("ci.yml", "Linux gate"),
    "mac": ("verify.yml", "macOS"),
    "windows": ("verify.yml", "Windows"),
    "iphone": ("verify.yml", "iPhone"),
}
NIGHTLY_WORKFLOW = "nightly-release.yml"
PUBLISHED = "Publish the nightly"
TAG_PATTERNS = ["v[0-9]*", "nightly-v[0-9]*"]
# What the phone apps' releases commit, their version numbers alone: a run
# that passed the commit before such a commit vouches for it too, so cutting
# one app doesn't hold up the next release.
VERSION_FILES = {"apps/apple/version.bzl", "apps/android/app/version.bzl"}
# How far back a release looks for that run.
ANCESTORS = 20


def git(*args: str) -> str:
    return subprocess.run(["git", *args], capture_output=True, text=True, check=True).stdout


def gh_json(path: str) -> list:
    """Every page of a GitHub API listing, as one list of pages."""
    out = subprocess.run(
        ["gh", "api", "--paginate", "--slurp", path], capture_output=True, text=True, check=True
    ).stdout
    return json.loads(out)


def runs_at(sha: str, workflow: str) -> list[tuple[str, dict[str, str]]]:
    """Every completed run of `workflow` at `sha`: its event and each job's
    conclusion by name, in the run's latest attempt."""
    pages = gh_json(
        f"repos/{{owner}}/{{repo}}/actions/workflows/{workflow}/runs?head_sha={sha}&status=completed&per_page=100"
    )
    runs = []
    for page in pages:
        for run in page.get("workflow_runs", []):
            jobs: dict[str, str] = {}
            for jobs_page in gh_json(f"repos/{{owner}}/{{repo}}/actions/runs/{run['id']}/jobs?per_page=100"):
                for job in jobs_page.get("jobs", []):
                    jobs[job["name"]] = job.get("conclusion") or ""
            runs.append((run.get("event", ""), jobs))
    return runs


def job_passed(runs: list[tuple[str, dict[str, str]]], job_name: str) -> bool:
    """Whether any completed run in `runs` passed `job_name`."""
    return any(jobs.get(job_name) == "success" for _, jobs in runs)


def green(runs_by_workflow: dict[str, list[tuple[str, dict[str, str]]]], wanted: list[str]) -> bool:
    """Whether every job in `wanted` passed on its owning workflow."""
    for key in wanted:
        workflow, name = JOBS[key]
        if not job_passed(runs_by_workflow.get(workflow, []), name):
            return False
    return True


def published(runs: list[tuple[str, dict[str, str]]]) -> bool:
    """Whether a completed nightly-release run at this commit already passed
    its publish job."""
    return job_passed(runs, PUBLISHED)


def shortfall(runs_by_workflow: dict[str, list[tuple[str, dict[str, str]]]], wanted: list[str]) -> str:
    """What is missing at this commit, as a person reads it."""
    missing = []
    for key in wanted:
        workflow, name = JOBS[key]
        wf_runs = runs_by_workflow.get(workflow, [])
        if job_passed(wf_runs, name):
            continue
        conclusions = [jobs.get(name) for _, jobs in wf_runs if jobs.get(name)]
        status = conclusions[0] if conclusions else "not run"
        missing.append(f"{name} ({status})")
    if not any(runs_by_workflow.get(JOBS[key][0]) for key in wanted):
        return "CI has no completed run at it"
    return "missing passing " + ", ".join(missing)


def only_versions(changed: list[str]) -> bool:
    return set(changed) <= VERSION_FILES


def vouching(sha: str) -> list[str]:
    """`sha` and the commits behind it, first parents first, for as long as
    every change since is a version number."""
    commits = git("rev-list", "--first-parent", f"--max-count={ANCESTORS}", sha).split()
    out = []
    for commit in commits:
        changed = git("diff", "--name-only", commit, sha).split()
        if not only_versions(changed):
            break
        out.append(commit)
    return out


def covered(rev: str, wanted: list[str]) -> int:
    unknown = [key for key in wanted if key not in JOBS]
    if unknown or not wanted:
        print(f"ci_green: name the jobs among {', '.join(JOBS)}", file=sys.stderr)
        return 2
    sha = git("rev-parse", f"{rev}^{{commit}}").strip()
    workflows = list(dict.fromkeys(JOBS[key][0] for key in wanted))
    names = ", ".join(JOBS[key][1] for key in wanted)
    verify_jobs = [key for key in wanted if JOBS[key][0] == "verify.yml"]
    # A nightly's commit is behind main's head, and a run is of the ref it names.
    ref = rev if version_of(rev) else "main"
    how = (
        f"Run `gh workflow run verify.yml --ref {ref} -f jobs={','.join(verify_jobs)}` (and wait for `ci.yml`), then try again."
        if verify_jobs
        else "Wait for `ci.yml` on main to pass, then try again."
    )
    head_runs: dict[str, list[tuple[str, dict[str, str]]]] = {}
    for commit in vouching(sha):
        try:
            at = {wf: runs_at(commit, wf) for wf in workflows}
        except (subprocess.CalledProcessError, OSError, ValueError) as error:
            print(f"ci_green: could not ask GitHub about CI's runs at {commit[:12]} ({error}). {how}", file=sys.stderr)
            return 1
        if green(at, wanted):
            since = "" if commit == sha else f", and only version numbers changed since, up to {sha[:12]}"
            print(f"ci_green: CI at {commit[:12]} passed {names}{since}")
            return 0
        if commit == sha:
            head_runs = at
    print(f"ci_green: CI at {sha[:12]} did not pass {names}: {shortfall(head_runs, wanted)}. {how}", file=sys.stderr)
    return 1


def version_of(tag: str):
    match = re.fullmatch(r"(?:nightly-)?v(\d+)\.(\d+)\.(\d+)", tag.strip())
    return tuple(int(part) for part in match.groups()) if match else None


def next_version(tags: list[str]) -> str:
    """The patch after the highest release, stable or nightly."""
    versions = [version for version in map(version_of, tags) if version]
    major, minor, patch = max(versions, default=(0, 0, 0))
    return f"{major}.{minor}.{patch + 1}"


def plan_nightly(
    scheduled: bool,
    version_input: str,
    already_published: bool,
    tags: list[str],
) -> tuple[dict[str, str], str]:
    """Whether `nightly-release.yml` builds and publishes, and at which version."""
    if scheduled and already_published:
        return (
            {"run": "false", "version": ""},
            "this commit already has a nightly or release, so this scheduled run does nothing",
        )
    version = version_input.strip().removeprefix("v") or next_version(tags)
    if not version_of(f"v{version}"):
        raise SystemExit(f"ci_green plan-nightly: {version!r} is not a plain version (MAJOR.MINOR.PATCH)")
    why = "scheduled nightly build of a commit not yet published" if scheduled else f"manual nightly build ({version})"
    return ({"run": "true", "version": version}, why)


def plan_nightly_in_ci() -> int:
    scheduled = (
        os.environ.get("GITHUB_EVENT_NAME") == "schedule"
        or os.environ.get("INPUT_SCHEDULED") == "true"
    )
    version_input = os.environ.get("INPUT_VERSION", "")
    sha = git("rev-parse", "HEAD").strip()
    already = False
    if scheduled:
        tagged = bool(git("tag", "--points-at", sha, *TAG_PATTERNS).split())
        already = tagged or published(runs_at(sha, NIGHTLY_WORKFLOW))
    tags = git("tag", "--list", *TAG_PATTERNS).split()
    outputs, why = plan_nightly(scheduled, version_input, already, tags)
    rehearse = os.environ.get("INPUT_REHEARSE") == "true"
    if outputs["run"] == "true" and not rehearse and os.environ.get("GITHUB_REF") != "refs/heads/main":
        raise SystemExit("ci_green plan-nightly: a nightly is published only from main")
    lines = [f"{key}={value}" for key, value in outputs.items()]
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a") as out:
            out.write("\n".join(lines) + "\n")
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        summary = [
            "### Nightly release plan",
            "",
            why + ".",
            "",
            f"Run: `{outputs['run']}`" + (f", version: `{outputs['version']}`" if outputs["version"] else ""),
        ]
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as out:
            out.write("\n".join(summary) + "\n")
    print(why)
    print("\n".join(lines))
    return 0


def main(argv: list[str]) -> int:
    match argv:
        case ["covered", rev, *jobs]:
            return covered(rev, jobs)
        case ["plan-nightly"]:
            return plan_nightly_in_ci()
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

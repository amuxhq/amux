#!/usr/bin/env python3
"""Whether CI passed a commit, and what CI's full run does.

    ci_green.py covered REV JOB...   exit 0 when one CI run at REV's commit
                                     passed every JOB (linux, windows,
                                     macos-tests, macos-journeys, mac-app,
                                     iphone); otherwise say why and exit 1
    ci_green.py plan                 in CI's `plan` job: which jobs the full
                                     run runs, whether it publishes a
                                     nightly and at which version, as
                                     `key=value` lines in GITHUB_OUTPUT

A push or pull request runs only the Linux gate; the other jobs run in the
full run, every six hours and when started by hand (docs/CI.md). So a
release asks for a run in which every job it relies on passed. Passed is
`success`: a job that was skipped, cancelled or never got a runner judged
nothing.

A scheduled run whose commit already has a full run that passed every job
runs nothing, so main judged once is not judged again every six hours. A
run started with the `scheduled` input is one: the build host's timer starts
them so, since GitHub starts a schedule many hours late.
"""

import json
import os
import re
import subprocess
import sys

# Each job by the key a release and the `jobs` input name it by, and by its
# name in .github/workflows/ci.yml, which is what GitHub's API answers.
JOBS = {
    "linux": "Linux gate",
    "windows": "Windows",
    "macos-tests": "macOS tests",
    "macos-journeys": "macOS journeys",
    "mac-app": "Mac app",
    "iphone": "iPhone app",
}
# What a nightly is published from: every job but the iPhone app's, which
# tests nothing a nightly ships.
PUBLISH_NEEDS = ["linux", "windows", "macos-tests", "macos-journeys", "mac-app"]
# The runs a scheduled run counts as having judged its commit already.
FULL_EVENTS = {"schedule", "workflow_dispatch"}
# The job that publishes a nightly, or finds nothing changed: a commit is
# judged only once it has passed, so a full run that published nothing (one
# started by hand without publishing, or whose nightly failed) leaves the
# commit for the next scheduled run.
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


def runs_at(sha: str) -> list[tuple[str, dict[str, str]]]:
    """Every completed CI run at `sha`: its event and each job's conclusion
    by name, in the run's latest attempt."""
    pages = gh_json(f"repos/{{owner}}/{{repo}}/actions/workflows/ci.yml/runs?head_sha={sha}&status=completed&per_page=100")
    runs = []
    for page in pages:
        for run in page.get("workflow_runs", []):
            jobs: dict[str, str] = {}
            for jobs_page in gh_json(f"repos/{{owner}}/{{repo}}/actions/runs/{run['id']}/jobs?per_page=100"):
                for job in jobs_page.get("jobs", []):
                    jobs[job["name"]] = job.get("conclusion") or ""
            runs.append((run.get("event", ""), jobs))
    return runs


def green(runs: list[tuple[str, dict[str, str]]], wanted: list[str], events: set[str] | None = None) -> bool:
    """Whether one of `runs` passed every job in `wanted`."""
    names = [JOBS[key] for key in wanted]
    return any(
        (events is None or event in events) and all(jobs.get(name) == "success" for name in names)
        for event, jobs in runs
    )


def judged(runs: list[tuple[str, dict[str, str]]]) -> bool:
    """Whether one full run passed every job and published its nightly."""
    return any(
        event in FULL_EVENTS
        and jobs.get(PUBLISHED) == "success"
        and all(jobs.get(name) == "success" for name in JOBS.values())
        for event, jobs in runs
    )


def shortfall(runs: list[tuple[str, dict[str, str]]], wanted: list[str]) -> str:
    """What the nearest run lacked, as a person reads it."""
    if not runs:
        return "CI has no completed run at it"
    best = max(runs, key=lambda run: sum(run[1].get(JOBS[key]) == "success" for key in wanted))
    missing = [f"{JOBS[key]} ({best[1].get(JOBS[key]) or 'not run'})" for key in wanted if best[1].get(JOBS[key]) != "success"]
    return "its nearest run did not pass " + ", ".join(missing)


def only_versions(changed: list[str]) -> bool:
    return set(changed) <= VERSION_FILES


def vouching(sha: str) -> list[str]:
    """`sha` and the commits behind it, first parents first, for as long as
    every change since is a version number."""
    commits = git("rev-list", "--first-parent", f"--max-count={ANCESTORS}", sha).split()
    vouching = []
    for commit in commits:
        changed = git("diff", "--name-only", commit, sha).split()
        if not only_versions(changed):
            break
        vouching.append(commit)
    return vouching


def covered(rev: str, wanted: list[str]) -> int:
    unknown = [key for key in wanted if key not in JOBS]
    if unknown or not wanted:
        print(f"ci_green: name the jobs among {', '.join(JOBS)}", file=sys.stderr)
        return 2
    sha = git("rev-parse", f"{rev}^{{commit}}").strip()
    names = ", ".join(JOBS[key] for key in wanted)
    how = "Run CI's full run on main (`gh workflow run ci.yml --ref main`), wait for it to pass, and try again."
    runs: list[tuple[str, dict[str, str]]] = []
    for commit in vouching(sha):
        try:
            at = runs_at(commit)
        except (subprocess.CalledProcessError, OSError, ValueError) as error:
            print(f"ci_green: could not ask GitHub about CI's runs at {commit[:12]} ({error}). {how}", file=sys.stderr)
            return 1
        if green(at, wanted):
            since = "" if commit == sha else f", and only version numbers changed since, up to {sha[:12]}"
            print(f"ci_green: one CI run at {commit[:12]} passed {names}{since}")
            return 0
        if commit == sha:
            runs = at
    print(f"ci_green: no CI run at {sha[:12]} passed every one of {names}: {shortfall(runs, wanted)}. {how}", file=sys.stderr)
    return 1


def version_of(tag: str):
    match = re.fullmatch(r"(?:nightly-)?v(\d+)\.(\d+)\.(\d+)", tag.strip())
    return tuple(int(part) for part in match.groups()) if match else None


def next_version(tags: list[str]) -> str:
    """The patch after the highest release, stable or nightly."""
    versions = [version for version in map(version_of, tags) if version]
    major, minor, patch = max(versions, default=(0, 0, 0))
    return f"{major}.{minor}.{patch + 1}"


def plan(event: str, inputs: dict[str, str], already_green: bool, tags: list[str]) -> tuple[dict[str, str], str]:
    """The jobs a full run runs, whether it publishes and at which version,
    and why, from its event, its inputs and whether its commit has passed
    a full run already."""
    run: list[str]
    if event == "schedule":
        if already_green:
            run, why = [], "this commit has passed a full run already, so this one runs nothing"
        else:
            run, why = list(JOBS), "a scheduled full run of a commit no full run has passed"
        publish = bool(run)
    elif event == "workflow_dispatch":
        asked = inputs.get("jobs", "").strip() or "all"
        run = list(JOBS) if asked == "all" else [key.strip() for key in asked.split(",") if key.strip()]
        unknown = [key for key in run if key not in JOBS]
        if unknown:
            raise SystemExit(f"ci_green plan: no job {', '.join(unknown)}; the jobs are {', '.join(JOBS)}, or all")
        publish = inputs.get("publish_nightly") == "true"
        if publish and not set(PUBLISH_NEEDS) <= set(run):
            raise SystemExit(f"ci_green plan: a nightly is published only from a run of {', '.join(PUBLISH_NEEDS)}")
        why = f"started by hand: {asked}"
    else:
        raise SystemExit(f"ci_green plan: the full run is the schedule's or a dispatch's, not {event!r}'s")
    version = inputs.get("version", "").strip().removeprefix("v") or next_version(tags)
    if publish and not version_of(f"v{version}"):
        raise SystemExit(f"ci_green plan: {version!r} is not a plain version (MAJOR.MINOR.PATCH)")
    outputs = {key: "true" if key in run else "false" for key in JOBS}
    outputs["publish"] = "true" if publish else "false"
    outputs["version"] = version
    return outputs, why


def plan_in_ci() -> int:
    event = "schedule" if os.environ.get("INPUT_SCHEDULED") == "true" else os.environ.get("GITHUB_EVENT_NAME", "")
    inputs = {
        "jobs": os.environ.get("INPUT_JOBS", ""),
        "publish_nightly": os.environ.get("INPUT_PUBLISH_NIGHTLY", ""),
        "version": os.environ.get("INPUT_VERSION", ""),
    }
    sha = git("rev-parse", "HEAD").strip()
    already = event == "schedule" and judged(runs_at(sha))
    tags = git("tag", "--list", *TAG_PATTERNS).split()
    outputs, why = plan(event, inputs, already, tags)
    # Only main's commits are published, whatever a run by hand asks.
    if outputs["publish"] == "true" and os.environ.get("GITHUB_REF") != "refs/heads/main":
        raise SystemExit("ci_green plan: a nightly is published only from main")
    # Step outputs are read as `needs.plan.outputs.macos_tests`.
    lines = [f"{key.replace('-', '_')}={value}" for key, value in outputs.items()]
    if os.environ.get("GITHUB_OUTPUT"):
        with open(os.environ["GITHUB_OUTPUT"], "a") as out:
            out.write("\n".join(lines) + "\n")
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        ran = [JOBS[key] for key in JOBS if outputs[key] == "true"]
        summary = [
            "### What this full run does",
            "",
            why + ".",
            "",
            f"Runs: {', '.join(ran) or 'nothing'}.",
            f"Publishes a nightly: {'yes, as ' + outputs['version'] if outputs['publish'] == 'true' else 'no'}.",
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
        case ["plan"]:
            return plan_in_ci()
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

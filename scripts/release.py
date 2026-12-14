#!/usr/bin/env python3
"""Take the iPhone app from a clean checkout to a signed, uploaded .ipa.

Everything a release needs is here and nothing beyond it: this script bumps
the two version numbers, builds the shipping app with Buck2, signs it for the
App Store, audits what the signed bundle ships, has Apple validate it, uploads
it, and only then commits the numbers, cuts the tag that records them and
pushes both. It never
submits anything for review. A rehearsal stops at the validation, which
spends no build number and shows the build to nobody, and is what makes it
free to run as often as anybody likes; `--no-upload` stops a real run there
too. docs/RELEASE.md explains why each rule is what it is; this is the rule
enforced.

Three ways to run it:

  --preflight   report every input a release needs and stop, reaching Apple
                for nothing.
  --rehearse    build, sign, audit and validate with the numbers the next
                release would use, writing nothing to the tree and cutting no
                tag, so it can be run as often as you like.
  (neither)     write the numbers, build, sign, audit, validate, upload, and
                only then commit the numbers, cut the tag and push both.
                --no-upload and --no-push each stop short of their step.

The Team ID comes from the untracked apps/apple/Signing.local.xcconfig and the App
Store Connect key from the operator's credential command
(scripts/credentials.py); neither is ever written to a file this repository
tracks.
"""

from pathlib import Path
import argparse
import datetime
import json
import os
import plistlib
import re
import shlex
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import credentials  # noqa: E402

SPEC = Path("apps/apple/version.bzl")
SIGNING_FILE = Path("apps/apple/Signing.local.xcconfig")
TEAM_SETTING = "DEVELOPMENT_TEAM"
# The App Store Connect key's credentials: two identifiers and the .p8.
CONNECT = "appstoreconnect"
# The profile each bundle is distributed under, by bundle id. Named rather
# than fetched: Xcode's cloud signing cannot mint or fetch a profile for this
# account from a script (it answers "Cloud signing permission error" and then
# claims none exists), so the profiles are made once by hand and installed
# where Xcode keeps them, and the preflight says when one is missing.
APP_STORE_PROFILES = {
    "sh.amux.app": "amux App Store",
    "sh.amux.app.notifications": "amux Notifications App Store",
}
# What each bundle asks to be granted, before the team's prefix is filled in.
ENTITLEMENTS = {
    "sh.amux.app": "apps/apple/Amux/Amux.entitlements",
    "sh.amux.app.notifications": "apps/apple/AmuxNotifications/AmuxNotifications.entitlements",
}
PROFILES = Path.home() / "Library/Developer/Xcode/UserData/Provisioning Profiles"
# The shipping app as Buck2 builds it for a phone: unsigned, because a
# signature names this Mac's certificate and an installed profile, which are
# not inputs a build can declare (build/apple/sign.py).
TARGET = "//apps/apple:Amux"
PLATFORM = "//build/platforms:ios-shipping-release"
SIGN = Path("build/apple/sign.py")
SCOPE_AUDIT = Path("apps/apple/Tools/ios-scope-audit.py")
# The certificate type an App Store build is signed with. A full identity name
# is "Apple Distribution: <person> (<Team ID>)".
DISTRIBUTION = "Apple Distribution"
RELEASE_DIRECTORY = Path("target/ios/release")
# The symbols' file on the tag's GitHub release, which `just crash` fetches.
SYMBOLS = "Amux-ios.dSYM.zip"
# The app's own tag namespace. Plain vX.Y.Z tags in this repository belong to
# the command-line release, which versions separately; and the build number
# rides in the name so `git tag` alone is the ledger of every number issued.
TAG = re.compile(r"^ios-v(\d+)\.(\d+)\.(\d+)-b(\d+)$")
MARKETING = re.compile(r"^(MARKETING_VERSION = )\"([^\"]*)\"", re.M)
BUILD = re.compile(r"^(BUILD_NUMBER = )\"([^\"]*)\"", re.M)


class Refusal(Exception):
    """Something a release must not do. Always says which piece and why."""


def project_numbers(spec: str) -> tuple[str, int]:
    """The marketing version and build number the project carries today."""
    version = MARKETING.search(spec)
    build = BUILD.search(spec)
    if not version or not build:
        raise Refusal(f"{SPEC} sets no MARKETING_VERSION or BUILD_NUMBER")
    return version.group(2), int(build.group(2))


def released(tags: list[str]) -> list[tuple[tuple[int, int, int], int]]:
    """Every version and build number this repository has ever issued."""
    found = []
    for name in tags:
        match = TAG.match(name.strip())
        if match:
            major, minor, patch, build = (int(part) for part in match.groups())
            found.append(((major, minor, patch), build))
    return found


def next_version(tags: list[str], current: str, override: str = "") -> str:
    """The version to release: the patch after the highest known one.

    The highest known one is the greater of what the project carries and what
    the tags record, so a version raised by hand in the project is honoured
    and a tag is never overtaken by accident.

    `--version` may name that highest version again rather than a higher one.
    A marketing version carries as many builds as it needs while it is
    unreleased — App Store Connect only refuses a version that is not above
    the last version the App Store actually released, and refuses a build
    number that has been used before. It is the build number, not the version,
    that is spent by every attempt. What is never allowed is going backwards,
    so a lower version is refused."""
    issued = [version for version, _ in released(tags)]
    here = tuple(int(part) for part in current.split("."))
    if len(here) != 3:
        raise Refusal(f"{current} is not a three-part version")
    if override:
        if not re.fullmatch(r"\d+\.\d+\.\d+", override):
            raise Refusal(f"--version {override} is not a three-part version")
        wanted = tuple(int(part) for part in override.split("."))
        highest = max(issued + [here])
        if wanted < highest:
            raise Refusal(
                f"--version {override} is below {'.'.join(str(p) for p in highest)}, "
                "which the project already carries or a tag already records. A "
                "version may take another build while it is unreleased, but it "
                "can never move backwards")
        return override
    major, minor, patch = max(issued + [here])
    return f"{major}.{minor}.{patch + 1}"


def next_build(tags: list[str], current: int, override: int = 0) -> int:
    """The build number to release: one above every number ever issued.

    A build number identifies one binary forever. App Store Connect keeps it
    even for a build that was rejected or deleted, so a number is spent the
    moment it is used and no number may ever be reused or lowered.

    The tags are the ledger, and an empty ledger is not the same as a ledger
    that starts at one. This app is the next version of a listing that already
    holds build numbers from its earlier Expo builds, which no tag here
    records, so with no tag to read the number is refused rather than derived
    from the project — a derived 2 against an App Store already holding 60 is
    an upload rejected, or worse, accepted at a number that then blocks every
    number below it. The first number is read out of App Store Connect and
    named with --build; from then on the tags are complete."""
    issued = [build for _, build in released(tags)]
    if not issued:
        if override:
            # Nothing to compare against: this is the seed, and only App Store
            # Connect knows whether it clears the numbers already up there.
            return override
        raise Refusal(
            "no ios-v* tag records a build number, so there is nothing to "
            "count from and a first number will not be guessed. Read the "
            "highest build App Store Connect holds for this app "
            "(xcrun altool --list-builds, or the TestFlight tab) and pass "
            "--build N above it; every later release counts from the tags")
    highest = max(issued + [current])
    if override:
        if override <= highest:
            raise Refusal(
                f"--build {override} is not above {highest}, the highest build "
                "number already issued. A build number is permanent: it can be "
                "raised, never reused and never lowered")
        return override
    return highest + 1


def tag_name(version: str, build: int) -> str:
    return f"ios-v{version}-b{build}"


def tags() -> list[str]:
    listed = subprocess.run(["git", "tag", "--list", "ios-v*"],
                            capture_output=True, text=True, timeout=60)
    return listed.stdout.splitlines()


def connect(field: str) -> str:
    """One of the App Store Connect key's credentials, or the empty string."""
    try:
        return credentials.read(f"{CONNECT}/{field}").strip()
    except credentials.Missing:
        return ""


def team() -> str:
    """The Team ID, from the untracked signing file.

    Read rather than sourced or handed to `xcodebuild -xcconfig`: an untracked
    file this recipe executed, or that could set any build setting it liked,
    would be a way to run anything. One assignment is taken and passed on the
    command line."""
    if not SIGNING_FILE.exists():
        return ""
    for line in SIGNING_FILE.read_text().splitlines():
        line = line.split("//")[0].strip()
        key, _, value = line.partition("=")
        if key.strip() == TEAM_SETTING:
            return value.strip()
    return ""


def identities() -> list[str]:
    """Every code-signing identity in this Mac's keychains, by name."""
    found = subprocess.run(["security", "find-identity", "-v", "-p", "codesigning"],
                           capture_output=True, text=True, timeout=60)
    return re.findall(r'"([^"]+)"', found.stdout)


def distribution_identity(names: list[str], identity: str) -> str:
    """The distribution certificate this team signs releases with.

    Matched on the Team ID in the name's parentheses, which is what tells two
    accounts' certificates apart when both are in one keychain."""
    for name in names:
        if name.startswith(f"{DISTRIBUTION}: ") and name.endswith(f"({identity})"):
            return name
    return ""


def wanted_profiles() -> dict:
    """The profiles a release signs with, keyed by bundle id."""
    return dict(APP_STORE_PROFILES)


def usable(profiles: list[dict], name: str) -> dict:
    """The profile with that name that has not expired.

    An expired profile is not a profile: an app signed with one is rejected
    the same way an absent one is, so it is reported as absent."""
    # plistlib decodes a plist date to a naive datetime that is UTC, so the
    # comparison is against UTC with the zone dropped again. Comparing it with
    # local time reads a profile as good for however many hours this Mac is
    # behind UTC after it has actually expired.
    now = datetime.datetime.now(datetime.timezone.utc).replace(tzinfo=None)
    for profile in profiles:
        expires = profile.get("ExpirationDate")
        if profile.get("Name") == name and expires and expires > now:
            return profile
    return {}


def installed_profiles() -> list[dict]:
    """Every provisioning profile on this Mac, decoded.

    A profile is a signed message wrapping a plist, so it is decoded rather
    than read; one that will not decode is not one Xcode could use either."""
    found = []
    if not PROFILES.is_dir():
        return found
    for path in sorted(PROFILES.glob("*.mobileprovision")):
        decoded = subprocess.run(["security", "cms", "-D", "-i", str(path)],
                                 capture_output=True, timeout=60)
        if decoded.returncode != 0:
            continue
        try:
            found.append(plistlib.loads(decoded.stdout))
        except Exception:
            continue
    return found


def ci_covered() -> tuple[bool, str]:
    """Whether CI's iPhone app job passed this commit: CI runs the phone's
    suites only in its full run, so a release asks for a run at HEAD in
    which that job passed (scripts/ci_green.py)."""
    here = Path(__file__).resolve().parent
    out = subprocess.run([str(here / "py"), str(here / "ci_green.py"), "covered", "HEAD", "iphone"],
                         capture_output=True, text=True, timeout=600)
    said = (out.stdout + out.stderr).strip().removeprefix("ci_green: ")
    return out.returncode == 0, said


class Check:
    def __init__(self, what: str, held: bool, detail: str) -> None:
        self.what, self.held, self.detail = what, held, detail

    def line(self) -> str:
        return f"  [{'present' if self.held else 'MISSING'}] {self.what}: {self.detail}"


def tree() -> str:
    """Every path git considers changed, as one block of text."""
    return subprocess.run(["git", "status", "--porcelain"],
                          capture_output=True, text=True, timeout=120).stdout


def tree_changes(before: str, after: str) -> list[str]:
    """The paths a run left changed that it did not find changed.

    Compared line by line rather than as whole text, so a tree that was
    already dirty before the run — which a rehearsal allows — does not read as
    a change the run made. A porcelain line begins with its status columns, so
    the lines are not stripped."""
    return sorted({line for line in after.splitlines() if line.strip()}
                  - {line for line in before.splitlines() if line.strip()})


def inputs() -> tuple[list[Check], dict]:
    """Everything the run needs, asked without doing any of it."""
    checks, facts = [], {}

    dirty = tree().strip()
    facts["clean"], facts["tree"] = not dirty, dirty
    # Reported rather than demanded: the tree's state changes minute to minute
    # and is not something a person has to produce once. A real release
    # refuses on it; a preflight or a rehearsal says so and carries on.
    checks.append(Check(
        "a clean tree", not dirty,
        "nothing uncommitted" if not dirty else
        f"{len(dirty.splitlines())} uncommitted paths. A release tags the "
        "commit it builds, so the build must be that commit"))

    identity = team()
    facts["team"] = identity
    checks.append(Check(
        "a Team ID", bool(identity),
        f"{SIGNING_FILE} sets {TEAM_SETTING}" if identity else
        f"{SIGNING_FILE} sets no {TEAM_SETTING}. Write it with that one "
        "assignment; .gitignore already covers the file, and docs/RELEASE.md "
        "holds its contract"))

    key, issuer = connect("key-id"), connect("issuer-id")
    facts["key"], facts["issuer"] = key, issuer
    checks.append(Check(
        "the App Store Connect key's identifiers", bool(key and issuer),
        f"{CONNECT}/key-id and {CONNECT}/issuer-id, from the credential command"
        if key and issuer else
        f"the credential command has no {CONNECT}/"
        f"{'key-id' if not key else 'issuer-id'}. docs/RELEASE.md has the "
        "one-time setup that puts it there"))

    private = bool(connect("private-key"))
    checks.append(Check(
        "the App Store Connect private key", private,
        f"{CONNECT}/private-key, from the credential command"
        if private else
        f"the credential command has no {CONNECT}/private-key. The .p8 "
        "downloads from App Store Connect exactly once and can never be "
        "fetched again"))

    # The release signs by hand, so the certificate and the profile are inputs
    # a person produces once, exactly like the key. Checking them here is what
    # turns "the signing failed somewhere" into one named missing
    # piece.
    signer = distribution_identity(identities(), identity) if identity else ""
    facts["certificate"] = signer
    checks.append(Check(
        f"an {DISTRIBUTION} certificate", bool(signer),
        "in this Mac's login keychain, with its private key" if signer else
        f"no {DISTRIBUTION} certificate for this Team ID has its private key "
        "in the login keychain. docs/RELEASE.md has the one-time setup that "
        "creates one and imports it"))

    here = installed_profiles()
    for bundle, name in sorted(wanted_profiles().items()):
        held = bool(usable(here, name))
        checks.append(Check(
            f"the {name!r} provisioning profile", held,
            f"installed for {bundle} and unexpired" if held else
            f"no unexpired profile named {name!r} in {PROFILES}. The release "
            f"signs {bundle} with it, so it has to be there first; "
            "docs/RELEASE.md says how it is made"))
    return checks, facts


def numbers(wanted_version: str, wanted_build: int) -> tuple[str, int]:
    """The version and build number the next release would carry."""
    version, build = project_numbers(SPEC.read_text())
    listed = tags()
    return (next_version(listed, version, wanted_version),
            next_build(listed, build, wanted_build))


def notes(version: str, notes_file: str) -> str:
    """What the release says about itself.

    The tag's message, drafted from the commits since the last release. The
    upload does not carry it, so it lives in the tag and beside the signed
    app; TestFlight's What to Test is filled in by hand."""
    if notes_file:
        return Path(notes_file).read_text().strip()
    issued = sorted(released(tags()), key=lambda pair: pair)
    previous = tag_name(".".join(str(part) for part in issued[-1][0]),
                        issued[-1][1]) if issued else ""
    span = [f"{previous}..HEAD"] if previous else ["-n", "20"]
    subjects = subprocess.run(["git", "log", "--format=%s", *span],
                              capture_output=True, text=True, timeout=120)
    lines = [f"- {line}" for line in subjects.stdout.splitlines() if line]
    return f"amux {version}\n\n" + "\n".join(lines)


def write_numbers(version: str, build: int) -> None:
    """Put both numbers into the spec, or refuse to have written nothing.

    Two substitutions against a file this script does not own: a spec that
    renamed or restructured either setting would leave the text untouched and
    the release would then tag numbers the built app does not carry. So a
    substitution that matched nothing is a refusal, not a silent no-op."""
    spec = SPEC.read_text()
    spec, marketing = MARKETING.subn(rf'\g<1>"{version}"', spec, count=1)
    spec, current = BUILD.subn(rf'\g<1>"{build}"', spec, count=1)
    if not marketing or not current:
        missing = " and ".join(
            name for name, wrote in (("MARKETING_VERSION", marketing),
                                     ("BUILD_NUMBER", current))
            if not wrote)
        raise Refusal(f"{SPEC} has no {missing} line this script can write; "
                      "the numbers would not have reached the built app")
    SPEC.write_text(spec)


def build_app(version: str, build_number: int) -> tuple[Path, Path]:
    """The shipping app, built by Buck2 for a phone with these numbers.

    Passed as configuration rather than read from the tree for a rehearsal's
    sake: it builds the would-be release with the tree untouched. A real run
    has written the same numbers into the tree already, so the two agree."""
    print(f"building {version} ({build_number})", flush=True)
    # scripts/buck2 is a shell script, which Windows can't start itself.
    built = subprocess.run([
        *(["sh"] if os.name == "nt" else []), "scripts/buck2", "build", TARGET, f"{TARGET}[dsyms]", "--target-platforms", PLATFORM,
        "-c", f"apple.marketing_version={version}",
        "-c", f"apple.build_number={build_number}",
        "--show-full-json-output",
    ], check=True, timeout=3600, stdout=subprocess.PIPE, text=True)
    app, symbols = outputs(built.stdout)
    if not (app / "Info.plist").is_file():
        raise Refusal(f"Buck2 named {app} as the app, and it has no Info.plist")
    return app, symbols


def outputs(listing: str) -> tuple[Path, Path]:
    """The app and the directory of its dSYMs, out of Buck2's
    `--show-full-json-output`."""
    named = json.loads(listing)
    app = next((Path(path) for label, path in named.items() if not label.endswith("[dsyms]") and path), None)
    symbols = next((Path(path) for label, path in named.items() if label.endswith("[dsyms]") and path), None)
    if app is None or symbols is None:
        raise Refusal(f"Buck2 named no app or no dSYMs: {listing}")
    return app, symbols


def revision() -> str:
    return subprocess.run(["git", "rev-parse", "--verify", "HEAD"], check=True,
                          capture_output=True, text=True, timeout=60).stdout.strip()


def sign(app: Path, symbols: Path, version: str, build_number: int, facts: dict) -> Path:
    """The app signed for the App Store, and packaged as the .ipa uploaded.

    Every bundle is signed inside out with the distribution certificate and
    the profile it ships under, as an export used to sign an archive, and
    the .ipa carries the symbols of each, so crash reports are readable."""
    destination = RELEASE_DIRECTORY / tag_name(version, build_number)
    print("signing for the App Store", flush=True)
    package = destination / "Amux.ipa"
    command = [sys.executable, "-B", str(SIGN), str(app), str(destination),
               "--identity", DISTRIBUTION, "--team", facts["team"],
               "--revision", revision(), "--ipa", str(package), "--symbols", str(symbols)]
    for bundle, name in sorted(wanted_profiles().items()):
        command += ["--profile", f"{bundle}={name}"]
    for bundle, path in sorted(ENTITLEMENTS.items()):
        command += ["--entitlements", f"{bundle}={path}"]
    subprocess.run(command, check=True, timeout=1800)
    if not package.is_file():
        raise Refusal(f"no .ipa was written to {destination}")
    return package


def audit(package: Path) -> None:
    """What the signed bundle ships, checked before Apple sees it: no driving
    code, the reporting path present, the entitlements the profile granted."""
    print("auditing the signed bundle's scope", flush=True)
    subprocess.run([sys.executable, "-B", str(SCOPE_AUDIT),
                    "--app", str(package.parent / "Amux.app")], check=True, timeout=1200)


def validate(package: Path, facts: dict) -> None:
    """Apple's own answer on the build, which is where this recipe stops.

    Validation is the whole check an upload performs — the signature, the
    entitlements, the icon, the identifiers, the deployment target — run
    against Apple's real servers. What it does not do is deliver: no build
    number is spent and nothing becomes visible to the team. That boundary is
    why it is safe as the last step of every run, including a rehearsal that
    happens as often as anybody likes.

    The private key is on disk only while altool runs."""
    print("validating with Apple", flush=True)
    with credentials.file(f"{CONNECT}/private-key", f"AuthKey_{facts['key']}.p8") as p8:
        subprocess.run([
            "xcrun", "altool", "--validate-app",
            "-f", str(package), "-t", "ios",
            "--api-key", facts["key"], "--api-issuer", facts["issuer"],
            "--p8-file-path", str(p8),
        ], check=True, timeout=1800)


def upload(package: Path, facts: dict) -> None:
    """Deliver the validated build to App Store Connect.

    Runs only after validation has answered on this exact package, so a build
    Apple would refuse never reaches the upload. It is the one step here that
    cannot be taken back: the build number is spent permanently whether or not
    anything is ever submitted, and the build becomes visible to everyone on
    the team as soon as processing finishes. Everything before it is local and
    undone with one `git checkout`.

    It runs before the commit and the tag for the same reason validation does:
    the tree should record a build that reached Apple, not one that failed on
    the way."""
    print("uploading to App Store Connect", flush=True)
    with credentials.file(f"{CONNECT}/private-key", f"AuthKey_{facts['key']}.p8") as p8:
        subprocess.run([
            "xcrun", "altool", "--upload-app",
            "-f", str(package), "-t", "ios",
            "--api-key", facts["key"], "--api-issuer", facts["issuer"],
            "--p8-file-path", str(p8),
        ], check=True, timeout=3600)
    print("uploaded; TestFlight shows it once Apple has processed it", flush=True)


def commit_and_tag(version: str, build: int, message: str) -> None:
    """The permanent half, run only after Apple has accepted the build.

    The numbers reach the tree before the build, so the binary carries them
    and the commit records exactly the tree that was built. Nothing is
    recorded until validation has answered: a run that dies in the build, the
    signing, the audit or the validation leaves modified tracked files, which one
    `git checkout` undoes, where a commit and an annotated tag naming a build
    Apple rejected would have to be unpicked by hand. docs/RELEASE.md holds
    the recovery for each place a run can stop."""
    subprocess.run(["git", "add", str(SPEC)], check=True, timeout=120)
    subprocess.run(["git", "commit", "-m", f"Version {version} (build {build})"],
                   check=True, timeout=120)
    subprocess.run(["git", "tag", "-a", tag_name(version, build), "-m", message],
                   check=True, timeout=120)
    print(f"tagged {tag_name(version, build)}", flush=True)


def pack_symbols(symbols: Path, package: Path) -> Path:
    """The app's and its extension's dSYMs, zipped beside the .ipa."""
    packed = package.parent / SYMBOLS
    subprocess.run(["ditto", "-c", "-k", "--norsrc", "--noextattr", "--keepParent",
                    str(symbols), str(packed)], check=True, timeout=600)
    return packed


def keep_symbols(version: str, build: int, packed: Path) -> None:
    """Publish the symbols on the release's tag, for `just crash`.

    The .ipa takes a copy to Apple, which reads back only the crashes Apple
    collects. One a person sends to amux names addresses alone, and is worth
    nothing without this build's symbols. A pre-release, and never the
    latest: the page's newest release stays amux itself.

    The build is out by now, so a failure here is said and not raised."""
    tag = tag_name(version, build)
    command = ["gh", "release", "create", tag, str(packed), "--verify-tag",
               "--prerelease", "--latest=false",
               "--title", f"Amux for iPhone {version} ({build})",
               "--notes", "The symbols that read this build's crash reports. "
                          "The app itself is on TestFlight and the App Store."]
    try:
        subprocess.run(command, check=True, timeout=1200)
        print(f"published the symbols on {tag}", flush=True)
    except (OSError, subprocess.CalledProcessError, subprocess.TimeoutExpired) as failed:
        print(f"the symbols are not published ({failed}); this build's crashes "
              f"cannot be read until they are:\n  {shlex.join(command)}",
              file=sys.stderr)


def publish(version: str, build: int) -> None:
    """Send the commit and the tag where everything else can read them.

    The tag is the ledger. A build number is spent permanently the moment the
    upload lands, and the next release derives the number after it from the
    tags — so a tag that exists only in the tree that cut it is a record of a
    spent number that can be lost with that tree, leaving the release after
    this one refusing to guess and sending somebody back to App Store Connect
    to look up what this run already knew.

    The commit goes with it because the tag names it: a tag pointing at a
    commit nobody else has is a tag nobody else can check out."""
    tag = tag_name(version, build)
    print("pushing the release commit and its tag", flush=True)
    subprocess.run(["git", "push", "origin", "HEAD:main"], check=True, timeout=300)
    subprocess.run(["git", "push", "origin", tag], check=True, timeout=300)
    print(f"pushed the release commit and {tag}", flush=True)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--preflight", action="store_true",
                        help="report every input and stop")
    parser.add_argument("--rehearse", action="store_true",
                        help="build, sign and validate the would-be release, "
                             "writing nothing and tagging nothing")
    parser.add_argument("--version", default="",
                        help="the marketing version, instead of the next patch")
    parser.add_argument("--build", type=int, default=0,
                        help="the build number, which may only be raised")
    parser.add_argument("--notes-file", default="",
                        help="release notes, instead of the drafted ones")
    parser.add_argument("--no-push", action="store_true",
                        help="commit and tag without sending either anywhere; "
                             "the tag is the build-number ledger, so a tag "
                             "left unpushed is a spent number nobody else "
                             "can read")
    parser.add_argument("--no-upload", action="store_true",
                        help="stop at validation, as every run did before "
                             "uploading was part of a release")
    arguments = parser.parse_args()
    if arguments.preflight and arguments.rehearse:
        parser.error("--preflight and --rehearse are different runs")

    checks, facts = inputs()
    try:
        version, build = numbers(arguments.version, arguments.build)
        numbering = Check("the next version and build number", True,
                          f"{version} ({build})")
    except Refusal as refused:
        version, build = "", 0
        numbering = Check("the next version and build number", False, str(refused))
    if not numbering.held and arguments.rehearse:
        # A rehearsal issues nothing: it never commits, never tags and never
        # uploads, so a build number it builds under is spent nowhere. It
        # may therefore stand in the project's own number and go on proving
        # the signing path while the first real number is still unread. A
        # release and a preflight keep the refusal.
        here, build = project_numbers(SPEC.read_text())
        version = next_version(tags(), here, arguments.version)
        numbering = Check(
            "the next version and build number", True,
            f"{version} ({build}) — the build number is the project's own, "
            "because no tag records one yet and a rehearsal issues none. A "
            "release refuses here until --build seeds the ledger")
    checks.append(numbering)
    # A rehearsal ships nothing, so it may build what CI has not judged.
    if not arguments.rehearse:
        covered, said = ci_covered()
        checks.append(Check("CI's iPhone app job on this commit", covered, said))

    print("just ios release, on this Mac:")
    for check in checks:
        print(check.line())
    # The tree's state is not an input a person produces, so it does not stop
    # a preflight or a rehearsal; it does stop a release.
    missing = [check for check in checks
               if not check.held and check.what != "a clean tree"]
    if missing:
        print(f"{len(missing)} of {len(checks)} not satisfied: "
              + "; ".join(check.what for check in missing))
    elif arguments.preflight:
        print("everything a release needs is here")
    if arguments.preflight:
        return 1 if missing else 0
    if missing:
        return 1

    if not arguments.rehearse and not facts["clean"]:
        print("the tree is not clean; a release tags the commit it builds",
              file=sys.stderr)
        return 1

    message = notes(version, arguments.notes_file)
    # The numbers first, because the commit that records them has to be the
    # tree that was built; the commit and the tag themselves come last.
    if not arguments.rehearse:
        write_numbers(version, build)
    try:
        step = "build"
        app, symbols = build_app(version, build)
        step = "sign"
        exported = sign(app, symbols, version, build, facts)
        packed = pack_symbols(symbols, exported)
        written = exported.parent / "ReleaseNotes.txt"
        written.write_text(message + "\n")
        print(f"signed {exported}")
        print(f"release notes beside it in {written}")
        step = "audit"
        audit(exported)
        step = "validate"
        validate(exported, facts)
        # A rehearsal never delivers: that is what lets it run as often as
        # anybody likes, since validation spends no build number.
        if not arguments.rehearse and not arguments.no_upload:
            step = "upload"
            upload(exported, facts)
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as failed:
        reason = "timed out" if isinstance(failed, subprocess.TimeoutExpired) else "failed"
        if arguments.rehearse:
            print(f"{step} {reason}; the rehearsal wrote nothing", file=sys.stderr)
        else:
            print(f"{step} {reason}, so nothing was committed and no tag was "
                  f"cut. {version} ({build}) is written into the tree and "
                  "nowhere else; docs/RELEASE.md says how to undo that",
                  file=sys.stderr)
        return 1
    if not arguments.rehearse:
        commit_and_tag(version, build, message)
        if not arguments.no_push:
            publish(version, build)
            keep_symbols(version, build, packed)
    if arguments.rehearse:
        # The claim is measured, not asserted: a rehearsal builds, signs and
        # audits, any of which could leave a tracked file changed, and a promise nobody checked is how that goes unnoticed.
        changed = tree_changes(facts["tree"], tree())
        if changed:
            print("rehearsal changed the tree, which it must not: "
                  + "; ".join(changed), file=sys.stderr)
            return 1
        print("rehearsal: git status --porcelain is what it was before the "
              "run, so nothing was written to the tree, and no tag was cut")
    if arguments.rehearse:
        print("nothing was uploaded and nothing was pushed")
    elif arguments.no_upload:
        print("nothing was uploaded"
              + ("" if arguments.no_push else "; the commit and tag were pushed"))
    else:
        print("uploaded to App Store Connect"
              + ("" if arguments.no_push else ", and the commit and tag pushed")
              + f"; nothing was submitted for review (`just ios deploy {version}` does that)")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Refusal as refused:
        print(f"refused: {refused}", file=sys.stderr)
        sys.exit(1)

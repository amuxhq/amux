#!/usr/bin/env python3
"""The phone apps' nightlies, as CI builds them for testers
(docs/RELEASE.md, "Phone nightlies").

    phone_nightly.py android-build BUILD DIR    build and audit the bundle, unsigned, into DIR
    phone_nightly.py android-upload BUILD DIR   sign what is in DIR and give it to Play's internal testers
    phone_nightly.py iphone-build BUILD         build the app, unsigned
    phone_nightly.py iphone-upload BUILD DIR    sign, audit and validate that app, give it to
                                                TestFlight, and leave its symbols in DIR

A build and its signature are separate runs, so that nothing the build runs is
ever beside a signing key. Each is the release's own step (release.py,
android-release.py); a nightly differs in its numbers, which come from the
workflow's run and are written nowhere, and in ending with the testers.
"""

import importlib.util
import os
from pathlib import Path
import shutil
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import release as iphone  # noqa: E402


def load_android():
    path = ROOT / "apps/android/tools/android-release.py"
    spec = importlib.util.spec_from_file_location("android_release", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def next_patch(version: str) -> str:
    """What the next release is called: a store takes no build of a version
    it has already released."""
    major, minor, patch = version.split(".")
    return f"{major}.{minor}.{int(patch) + 1}"


def held(checks: list) -> None:
    missing = [check for check in checks if not check.held and check.what != "a clean tree"]
    if missing:
        sys.exit("\n".join(check.line() for check in missing))


def android_build(build: int, out: Path) -> None:
    android = load_android()
    version = next_patch(android.project_numbers((ROOT / android.VERSION_FILE).read_text())[0])
    out.mkdir(parents=True, exist_ok=True)
    with android.firebase_config(ROOT / android.GOOGLE_SERVICES_FILE) as no_firebase:
        if no_firebase and os.environ.get("REHEARSE") != "true":
            sys.exit(f"a build with no pushes: {no_firebase}")
        android.run_scope_audit(version, build)
        shutil.copyfile(android.built(android.BUNDLE_TARGET, version, build), out / "unsigned.aab")
        mapping = android.built(android.BUNDLE_TARGET + "[proguard_text_output]", version, build)
        shutil.copyfile(mapping / "mapping.txt", out / "mapping.txt")
    print(f"built Android {version} ({build})")


def android_upload(build: int, out: Path) -> None:
    android = load_android()
    version = next_patch(android.project_numbers((ROOT / android.VERSION_FILE).read_text())[0])
    with android.upload_keystore() as store:
        checks, facts = android.inputs(store)
        held(checks)
        signed = android.signed(out / "unsigned.aab", facts)
    android.verify_signature(signed, facts["jarsigner"])
    android.upload_to_play(signed, version, build, None, facts)


def iphone_build(build: int) -> tuple[Path, Path, str]:
    version = next_patch(iphone.project_numbers(iphone.SPEC.read_text())[0])
    return *iphone.build_app(version, build), version


def iphone_upload(build: int, out: Path) -> None:
    checks, facts = iphone.inputs()
    held(checks)
    app, symbols, version = iphone_build(build)
    package = iphone.sign(app, symbols, version, build, facts)
    out.mkdir(parents=True, exist_ok=True)
    shutil.copy(iphone.pack_symbols(symbols, package), out)
    iphone.audit(package)
    iphone.validate(package, facts)
    iphone.upload(package, facts)


def main() -> None:
    match sys.argv[1:]:
        case ["android-build", build, out]:
            android_build(int(build), Path(out))
        case ["android-upload", build, out]:
            android_upload(int(build), Path(out))
        case ["iphone-build", build]:
            iphone_build(int(build))
        case ["iphone-upload", build, out]:
            iphone_upload(int(build), Path(out))
        case _:
            sys.exit(__doc__)


if __name__ == "__main__":
    main()

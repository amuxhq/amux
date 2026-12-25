#!/usr/bin/env python3
"""The phone apps' nightlies, as CI builds them for testers
(docs/RELEASE.md, "Phone nightlies").

    phone_nightly.py android-build VERSION BUILD DIR    build and audit the bundle, unsigned, into DIR
    phone_nightly.py android-upload VERSION BUILD DIR   sign what is in DIR and give it to Play's
                                                        internal testers
    phone_nightly.py iphone-build VERSION BUILD DIR     build the app and its symbols, unsigned, into DIR
    phone_nightly.py iphone-upload VERSION BUILD DIR    sign, audit and validate what is in DIR, give it
                                                        to TestFlight, and leave its symbols zipped there

A build and its signature are separate runs, so that nothing the build runs is
ever beside a signing key. Each is the release's own step (release.py,
android-release.py); a nightly differs in its numbers, amux's own VERSION and a
BUILD from the workflow's run, which are written nowhere, and in ending with
the testers.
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


def on_the_app_store(version: str) -> str:
    """amux's 0.x.y is the iPhone's 1.x.y: the app was 1.0 in the App Store
    before it shared amux's numbers, and a version there only goes up."""
    major, rest = version.split(".", 1)
    return f"1.{rest}" if major == "0" else version


def held(checks: list) -> None:
    missing = [check for check in checks if not check.held and check.what != "a clean tree"]
    if missing:
        sys.exit("\n".join(check.line() for check in missing))


def android_build(version: str, build: int, out: Path) -> None:
    android = load_android()
    out.mkdir(parents=True, exist_ok=True)
    with android.firebase_config(ROOT / android.GOOGLE_SERVICES_FILE) as no_firebase:
        if no_firebase and os.environ.get("REHEARSE") != "true":
            sys.exit(f"a build with no pushes: {no_firebase}")
        android.run_scope_audit(version, build)
        shutil.copyfile(android.built(android.BUNDLE_TARGET, version, build), out / "unsigned.aab")
        mapping = android.built(android.BUNDLE_TARGET + "[proguard_text_output]", version, build)
        shutil.copyfile(mapping / "mapping.txt", out / "mapping.txt")
    print(f"built Android {version} ({build})")


def android_upload(version: str, build: int, out: Path) -> None:
    android = load_android()
    with android.upload_keystore() as store:
        checks, facts = android.inputs(store)
        held(checks)
        signed = android.signed(out / "unsigned.aab", facts)
    android.verify_signature(signed, facts["jarsigner"])
    android.upload_to_play(signed, version, build, None, facts)


def iphone_build(version: str, build: int, out: Path) -> None:
    app, symbols = iphone.build_app(version, build)
    shutil.copytree(app, out / "Amux.app", symlinks=True)
    shutil.copytree(symbols, out / "dSYMs", symlinks=True)


def iphone_upload(version: str, build: int, out: Path) -> None:
    checks, facts = iphone.inputs()
    held(checks)
    package = iphone.sign(out / "Amux.app", out / "dSYMs", version, build, facts)
    shutil.copy(iphone.pack_symbols(out / "dSYMs", package), out)
    iphone.audit(package)
    iphone.validate(package, facts)
    iphone.upload(package, facts)


def main() -> None:
    match sys.argv[1:]:
        case ["android-build", version, build, out]:
            android_build(version, int(build), Path(out))
        case ["android-upload", version, build, out]:
            android_upload(version, int(build), Path(out))
        case ["iphone-build", version, build, out]:
            iphone_build(on_the_app_store(version), int(build), Path(out))
        case ["iphone-upload", version, build, out]:
            iphone_upload(on_the_app_store(version), int(build), Path(out))
        case _:
            sys.exit(__doc__)


if __name__ == "__main__":
    main()

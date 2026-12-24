#!/usr/bin/env python3
"""Build the iPhone app with Buck2 and put it where the recipes look.

    ios-build.py [--configuration debug|measured|release] [--device] [--tests]

Buck2 builds the app (apps/apple/BUCK); this copies it out of buck-out to
target/ios/<Configuration>-<sdk>/Amux.app, the one path every recipe and
tool that installs it reads, since a buck-out path changes with the
configuration's hash. The default is the Debug app every other recipe
drives; `measured` is the optimised app the performance suite drives.

`--tests` also builds every iPhone test target without running one, so a
later `buck2 test` only runs them, and puts the UI tests the accessibility
journey runs, with their runner, in target/ios/AmuxUITests.

`--device` builds for a phone instead and signs the copy for development
with the local signing file's Team ID and the team's development profiles
(build/apple/sign.py): Buck2's phone builds come out unsigned, since a
signature names a certificate in this Mac's keychain.
"""

from pathlib import Path
import argparse
import os
import plistlib
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).parent))
import ios_phone

TARGET = "//apps/apple:Amux"
PLATFORMS = {
    ("Debug", False): "//build/platforms:ios-sim-shipping-phone-dev",
    ("Measured", False): "//build/platforms:ios-sim-shipping-measured",
    ("Release", False): "//build/platforms:ios-sim-shipping-release",
    ("Debug", True): "//build/platforms:ios-shipping-phone-dev",
    ("Measured", True): "//build/platforms:ios-shipping-measured",
    ("Release", True): "//build/platforms:ios-shipping-release",
}
# Every iPhone test target: the package suites and the hosted app tests
# `just ios unit` runs, and the UI tests the accessibility journey runs.
TESTS = [
    "//apps/apple/Packages/AmuxCore:AmuxCoreTests",
    "//apps/apple/Packages/AmuxDesign:AmuxDesignTests",
    "//apps/apple/Packages/AmuxFeatures:AmuxFeaturesTests",
    "//apps/apple/Packages/AmuxMirror:AmuxMirrorTests",
    "//apps/apple/Packages/AmuxPush:AmuxPushTests",
    "//apps/apple/Packages/AmuxShell:AmuxShellTests",
    "//apps/apple/Packages/AmuxTestSupport:AmuxTestSupportTests",
    "//apps/apple:AmuxAppTests",
]
UI_TEST_TARGET = "//apps/apple:AmuxUITests"
UI_TESTS = Path("target/ios/AmuxUITests")
# The profiles Xcode's automatic signing makes for a development build on a
# registered phone: the app's own, and the wildcard the extension takes.
DEVELOPMENT_PROFILES = {
    "sh.amux.app": "iOS Team Provisioning Profile: sh.amux.app",
    "sh.amux.app.notifications": "iOS Team Provisioning Profile: *",
}
ENTITLEMENTS = {
    "sh.amux.app": "apps/apple/Amux/Amux.entitlements",
    "sh.amux.app.notifications": "apps/apple/AmuxNotifications/AmuxNotifications.entitlements",
}


def custom_bundle_id(device: bool) -> str | None:
    if not device:
        return None
    value = os.environ.get("AMUX_IOS_BUNDLE_ID", "").strip()
    return value if value and value != "sh.amux.app" else None


def application(configuration: str, device: bool = False) -> Path:
    sdk = "iphoneos" if device else "iphonesimulator"
    name = "AmuxPerf.app" if custom_bundle_id(device) else "Amux.app"
    return Path("target/ios") / f"{configuration}-{sdk}" / name


def buck_build(targets: list[str], platform: str) -> list[Path]:
    built = subprocess.run(
        ["scripts/buck2", "build", *targets, "--target-platforms", platform,
         "--show-full-simple-output"],
        check=True, stdout=subprocess.PIPE, text=True, timeout=3600)
    return [Path(line) for line in built.stdout.split()]


def place(built: Path, destination: Path) -> None:
    if destination.exists():
        shutil.rmtree(destination)
    destination.parent.mkdir(parents=True, exist_ok=True)
    shutil.copytree(built, destination, symlinks=True)
    # Buck2's outputs are read-only; a copy is reinstalled and re-signed.
    subprocess.run(["chmod", "-R", "u+w", str(destination)], check=True, timeout=120)


def revision() -> str:
    return subprocess.run(["git", "rev-parse", "HEAD"], check=True, capture_output=True,
                          text=True, timeout=60).stdout.strip()


def rewrite_bundle_for_override(app: Path, bundle_id: str, team: str) -> None:
    info_path = app / "Info.plist"
    info = plistlib.loads(info_path.read_bytes())
    info["CFBundleIdentifier"] = bundle_id
    info["CFBundleDisplayName"] = os.environ.get("AMUX_IOS_APP_NAME", "Amux Perf")
    if os.environ.get("AMUX_IOS_DRAWN_PAGES") == "1":
        info["DrawnPages"] = True
    if "AmuxPushKeychainGroup" in info:
        info["AmuxPushKeychainGroup"] = f"{team}.{bundle_id}.push"
    for url_type in info.get("CFBundleURLTypes", []):
        if url_type.get("CFBundleURLName") == "sh.amux.app":
            url_type["CFBundleURLName"] = bundle_id
            url_type["CFBundleURLSchemes"] = ["amux-perf"]
    info_path.write_bytes(plistlib.dumps(info))
    for appex in sorted((app / "PlugIns").glob("*.appex")) if (app / "PlugIns").is_dir() else []:
        ext_info_path = appex / "Info.plist"
        ext_info = plistlib.loads(ext_info_path.read_bytes())
        if ext_info.get("CFBundleIdentifier") == "sh.amux.app.notifications":
            ext_info["CFBundleIdentifier"] = f"{bundle_id}.notifications"
        if "AmuxPushKeychainGroup" in ext_info:
            ext_info["AmuxPushKeychainGroup"] = f"{team}.{bundle_id}.push"
        ext_info_path.write_bytes(plistlib.dumps(ext_info))


def sign_for_development(app: Path) -> None:
    team = ios_phone.development_team()
    override = custom_bundle_id(device=True)
    signed = app.parent / "signed"
    command = [sys.executable, "-B", "build/apple/sign.py", str(app), str(signed),
               "--identity", "Apple Development", "--team", team,
               "--revision", revision()]
    with tempfile.TemporaryDirectory() as scratch:
        if override:
            rewrite_bundle_for_override(app, override, team)
            minimal = Path(scratch) / "minimal.entitlements"
            minimal.write_bytes(plistlib.dumps({}))
            for bundle in (override, f"{override}.notifications"):
                command += ["--profile", f"{bundle}=iOS Team Provisioning Profile: *"]
                command += ["--entitlements", f"{bundle}={minimal}"]
        else:
            for bundle, name in DEVELOPMENT_PROFILES.items():
                command += ["--profile", f"{bundle}={name}"]
            for bundle, path in ENTITLEMENTS.items():
                command += ["--entitlements", f"{bundle}={path}"]
        subprocess.run(command, check=True, timeout=600)
    shutil.rmtree(app)
    (signed / app.name).rename(app)
    shutil.rmtree(signed)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--configuration", type=str.capitalize,
                        choices=["Debug", "Measured", "Release"], default="Debug")
    parser.add_argument("--tests", action="store_true")
    parser.add_argument("--device", action="store_true")
    arguments = parser.parse_args()
    if arguments.tests and (arguments.configuration != "Debug" or arguments.device):
        parser.error("--tests builds the simulator's Debug suites only")
    if arguments.device:
        # Refused before building: a build for a phone nobody plugged in is
        # minutes spent on nothing.
        ios_phone.connected()
    platform = PLATFORMS[(arguments.configuration, arguments.device)]
    [built] = buck_build([TARGET], platform)
    destination = application(arguments.configuration, arguments.device)
    place(built, destination)
    if arguments.device:
        sign_for_development(destination)
    print(f"built {destination}", flush=True)
    if arguments.tests:
        buck_build(TESTS, platform)
        [ui_tests] = buck_build([UI_TEST_TARGET], platform)
        place(ui_tests, UI_TESTS)
        # xcodebuild installs the app a UI test drives before running it,
        # and refuses a plan that does not say where it is: the app just
        # copied out, the one the journeys install.
        plan = UI_TESTS / "AmuxUITests.xctestrun"
        run = plistlib.loads(plan.read_bytes())
        run["AmuxUITests"]["UITargetAppPath"] = str(destination.resolve())
        plan.write_bytes(plistlib.dumps(run))
        print(f"built every iPhone test target, and the UI tests in {UI_TESTS}", flush=True)


if __name__ == "__main__":
    main()

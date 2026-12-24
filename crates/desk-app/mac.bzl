"""The Mac app's bundle: crates/desk-app's program, with its icon, Info.plist
and the licences of the fonts and icons it carries, signed ad hoc."""

load("//build:apple.bzl", "apple_bundle")

def _build(release, dev):
    """What differs between the app's builds. Only a release is Amux. Any
    other is an app of its own, "amux dev", with its own icon, window places
    and settings, so it runs beside the installed Amux and is never mistaken
    for it."""
    return select({
        "DEFAULT": dev,
        "root//build/constraints:release": release,
    })

def _values(app_name):
    """The app's name and numbers, as mac/Info.plist names them. Every build
    is 0.0.0: a release writes its version into a copy before signing
    (crates/xtask/src/mac.rs), so the build never depends on one."""
    return {"APP_NAME": app_name, "MARKETING_VERSION": "0.0.0", "CURRENT_PROJECT_VERSION": "0.0.0"}

def mac_app(name):
    # Only a Mac has the tools that make a bundle.
    if not host_info().os.is_macos:
        return
    assets = native.glob(["mac/Assets.xcassets/**"])
    apple_bundle(
        name = name,
        product_name = "Amux",
        # An installed app's windows, files, permissions and updates go by
        # the released identifier.
        identifier = _build("sh.amux.desktop", "sh.amux.desktop.dev"),
        binary = _build(":desk-app-macos-release", ":desk-app-bin"),
        info_plist = "mac/Info.plist",
        values = _build(_values("Amux"), _values("amux dev")),
        resources = {path.removeprefix("mac/"): path for path in assets} | {
            "Licenses/Lucide-LICENSE.txt": "//crates/desk-ui:Lucide-LICENSE.txt",
            "Licenses/OFL-Geist.txt": "//crates/gui:OFL-Geist.txt",
            "Licenses/OFL-JetBrainsMono.txt": "//crates/gui:OFL-JetBrainsMono.txt",
            "Licenses/Provider-marks-NOTICE.txt": "//crates/desk-ui:Provider-marks-NOTICE.txt",
        },
        app_icon = _build("AppIcon", "AppIconDev"),
        default_target_platform = "root//build/platforms:macos-shipping-phone-dev",
        target_compatible_with = ["prelude//os:macos"],
        visibility = ["PUBLIC"],
    )

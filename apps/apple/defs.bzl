"""The Apple apps' targets in their own terms (build/apple.bzl has the rules).

A Swift package target is a `package_library`, and its test target a
`package_tests`: the library compiled as SwiftPM would compile it, and the
tests as a bundle run on a leased simulator, or on this Mac for a Mac
package. Every target builds for the simulator's development configuration
unless a platform is named (`--target-platforms`), and the apps pick theirs
(apps/apple/BUCK).
"""

load("//apps/apple:version.bzl", "BUILD_NUMBER", "MARKETING_VERSION")
load("//build:apple.bzl", "apple_binary", "apple_bundle", "apple_xctest", "swift_library")

# The configurations the apps are built in (build/platforms/BUCK).
SIMULATOR = "root//build/platforms:ios-sim-shipping-phone-dev"
MAC = "root//build/platforms:macos-shipping-phone-dev"

def bridge(what):
    """`what`, a target of the Rust bridge, configured as the app it is
    linked into needs it: for that app's platform, in the bridge's mode."""
    return select({
        "prelude//os:macos": select({
            "DEFAULT": (what, "//build/platforms:macos-shipping-phone-dev"),
            "root//build/constraints:release": (what, "//build/platforms:macos-shipping-release"),
            # CI's Mac app job (--target-platforms macos-testing-dev): the
            # bridge unoptimised and with test features, which is how the
            # amux the app's tests start is built, so the Rust under both
            # compiles once.
            "root//build/constraints:dev": (what, "//build/platforms:macos-testing-dev"),
        }),
        "prelude//os:iphoneos": select({
            "DEFAULT": select({
                "DEFAULT": (what, "//build/platforms:ios-shipping-phone-dev"),
                "root//build/constraints:release": (what, "//build/platforms:ios-shipping-release"),
            }),
            "root//build/constraints:simulator": select({
                "DEFAULT": (what, "//build/platforms:ios-sim-shipping-phone-dev"),
                "root//build/constraints:release": (what, "//build/platforms:ios-sim-shipping-release"),
                "root//build/constraints:dev": (what, "//build/platforms:ios-sim-shipping-dev"),
            }),
        }),
    })

def copied(base, name):
    """SwiftPM's `.copy(name)` of a target in `base`: every file under
    base/name, at its path from `base` in the resource bundle."""
    return {path.removeprefix(base + "/"): path for path in native.glob([base + "/" + name + "/**"])}

def package_library(name, package, srcs, deps = [], resources = {}, mac = False, **kwargs):
    swift_library(
        name = name,
        package = package,
        srcs = srcs,
        deps = deps,
        resources = resources,
        default_target_platform = MAC if mac else SIMULATOR,
        visibility = ["PUBLIC"],
        **kwargs
    )

def package_tests(name, package, srcs, deps, resources = {}, mac = False, test_srcs = [], test_deps = [], env = {}, bundle_loader = None, host = None):
    """A package's test target: the module, the test bundle around it, and
    `name` the test that runs it."""
    platform = MAC if mac else SIMULATOR
    swift_library(
        name = name + "-module",
        module_name = name,
        package = package,
        srcs = srcs,
        deps = deps,
        resources = resources,
        xctest = True,
        default_target_platform = platform,
    )
    apple_binary(
        name = name + "-binary",
        product_name = name,
        kind = "bundle",
        deps = [":" + name + "-module"],
        bundle_loader = bundle_loader,
        xctest = True,
        default_target_platform = platform,
    )
    apple_bundle(
        name = name + "-bundle",
        product_name = name,
        extension = "xctest",
        identifier = "sh.amux." + name,
        binary = ":" + name + "-binary",
        info = {"CFBundlePackageType": "BNDL", "CFBundleExecutable": name, "CFBundleName": name, "CFBundleIdentifier": "sh.amux." + name, "CFBundleInfoDictionaryVersion": "6.0", "CFBundleDevelopmentRegion": "en"},
        default_target_platform = platform,
        visibility = ["//apps/apple:"] if host else [],
    )
    apple_xctest(
        name = name,
        bundle = ":" + name + "-bundle",
        host = host,
        srcs = test_srcs,
        deps = test_deps,
        env = env,
        labels = ["mac"] if mac else ["simulator"],
        default_target_platform = platform,
    )

def ios_versions():
    """The iPhone app's two numbers, as its Info.plist names them
    (apps/apple/version.bzl)."""
    return {
        "MARKETING_VERSION": read_root_config("apple", "marketing_version", MARKETING_VERSION),
        "CURRENT_PROJECT_VERSION": read_root_config("apple", "build_number", BUILD_NUMBER),
    }

def mac_build(release, dev):
    """What differs between the Mac app's builds. Only a release is Amux. Any
    other is an app of its own, "amux dev", with its own icon, window places
    and settings, so it runs beside the installed Amux and is never mistaken
    for it."""
    return select({
        "DEFAULT": dev,
        "root//build/constraints:release": release,
    })

def mac_values(app_name):
    """The Mac app's name and numbers, as its Info.plist names them. Every
    build is 0.0.0: a release writes its version into a copy before signing
    (crates/xtask/src/mac.rs), so the build never depends on one."""
    return {"APP_NAME": app_name, "MARKETING_VERSION": "0.0.0", "CURRENT_PROJECT_VERSION": "0.0.0"}

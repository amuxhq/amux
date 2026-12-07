#!/usr/bin/env python3
"""Check that nothing built only for tests reaches what ships.

Buck2 builds a crate for tests with its test features on, and builds the
crates only tests and tools use (docs/BUILD.md, "Configurations"); the
shipping configuration is meant to carry neither. This builds nothing: it
asks Buck2 for the configured graph of each product as it ships, the code
linked into it (not the build scripts and proc macros that run while
building it), and fails when that graph holds

- a crate that exists for tests and tools,
- a workspace crate with one of its test features on, or
- for a phone's bridge, a crate that hosts agents or reads a provider's
  messages, or the schema generator: the phone hosts a runtime and draws
  what it is told, and none of that belongs in an app.

A phone's bridge is checked twice: as the app ships, and as the builds
that are driven carry it, where the in-app debug tools are the one test
feature allowed. The Android bundle is asked one thing more, of its Kotlin:
that it depends on none of the debug or test-support libraries.

    shipping.py
"""

import importlib.util
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# scripts/buck2 is a shell script, which Windows can't start itself.
BUCK2 = (["sh"] if os.name == "nt" else []) + [str(ROOT / "scripts/buck2")]


def _policy():
    spec = importlib.util.spec_from_file_location("dependency_policy", ROOT / "scripts/check-dependency-policy.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


# The crates only tests and tools use: the dependency policy's test support,
# which no production crate may depend on, and source-tree, how tests and
# the repository's own tools find the checkout, which nothing shipped needs.
TEST_CRATES = _policy().TEST_SUPPORT | {"source-tree"}

# Each workspace crate's features that exist for tests and tools.
TEST_FEATURES = {
    "debug-tools",
    "explore",
    "fixtures",
    "golden",
    "schema",
    "synthetic",
    "test-key",
    "testing",
    "testkind",
}

# What no phone's bridge links: the agent's process, the interpreters, the
# providers' message types, and the desktop supervisor/updater.
OFF_THE_PHONE = {
    "acp-protocol",
    "agent",
    "claude-protocol",
    "codex-protocol",
    "installer",
    "interpret",
    "supervisor-core",
}
# Third-party crates the same holds for: host-only bindgen tools.
OFF_THE_PHONE_THIRD_PARTY = ("uniffi_bindgen",)


class Product:
    """One thing that ships, or a phone's bridge as a driven build carries
    it: its root target, its configuration, and what it is held to beyond
    carrying no test crate."""

    def __init__(self, root, platform, phone=False, allowed=frozenset(), without=(), exclude_deps=()):
        self.root = root
        self.platform = platform
        # A phone's bridge: nothing of OFF_THE_PHONE.
        self.phone = phone
        # The test features this build has on by design.
        self.allowed = allowed
        # Targets, by the start of their labels, that must not be in the
        # graph at all.
        self.without = without
        # Build-time codegen targets whose own target_deps (such as the host
        # `.so` inspected by UniFFI bindgen) never link into the shipped output.
        self.exclude_deps = exclude_deps


PRODUCTS = {
    "the desktop binary": Product("//crates/amux:amux", "macos-shipping-release"),
    "the iPhone app's bridge": Product("//crates/app-bridge:app-bridge", "ios-shipping-release", phone=True),
    "the iPhone app's bridge in a driven build": Product(
        "//crates/app-bridge:app-bridge", "ios-sim-shipping-phone-dev", phone=True, allowed={"debug-tools"}
    ),
    "the Android app's bridge": Product("//crates/app-bridge:app-bridge", "android-arm64-shipping-release", phone=True),
    "the Android app's bridge in a driven build": Product(
        "//crates/app-bridge:app-bridge", "android-arm64-shipping-phone-dev", phone=True, allowed={"debug-tools"}
    ),
    # The Kotlin the Play bundle is made of: the release library and the
    # release bridge, never the door, the storybook or the scripted doubles.
    # `uniffi-kotlin` runs on Linux at build time to emit `.kt` files; its host
    # `.so` never enters the bundle.
    "the Android bundle": Product(
        "//apps/android/app:bundle",
        "linux-shipping-dev",
        without=("apps/android/test-support", "apps/android/app:debug", "apps/android/app:jni-debug"),
        exclude_deps=("//apps/android/core/values:uniffi-kotlin",),
    ),
}


def graph(product: Product) -> dict:
    expr = f"deps({product.root}, 100000, target_deps())"
    for excluded in product.exclude_deps:
        expr = f"({expr} - deps({excluded}, 100000, target_deps()))"
    out = subprocess.run(
        [
            *BUCK2,
            "cquery",
            expr,
            "--target-platforms",
            f"root//build/platforms:{product.platform}",
            "--output-attribute",
            "^features$",
            "--json",
        ],
        cwd=ROOT,
        check=True,
        text=True,
        capture_output=True,
    ).stdout
    return json.loads(out)


def main() -> int:
    failures = []
    for name, product in PRODUCTS.items():
        for label, attributes in graph(product).items():
            target = label.split(" ")[0].split("//", 1)[-1]
            package, _, rule = target.partition(":")
            if any(target.startswith(prefix) for prefix in product.without):
                failures.append(f"{name} depends on {target}")
            if product.phone and package == "third-party/rust" and rule.startswith(OFF_THE_PHONE_THIRD_PARTY):
                failures.append(f"{name} links {rule}, which no phone carries")
            if not package.startswith("crates/"):
                continue
            crate = package.removeprefix("crates/")
            if crate in TEST_CRATES:
                failures.append(f"{name} links {crate}, which exists for tests ({target})")
            if product.phone and crate in OFF_THE_PHONE:
                failures.append(f"{name} links {crate}, which no phone carries ({target})")
            if on := (TEST_FEATURES - product.allowed) & set(attributes.get("features", [])):
                failures.append(f"{name} builds {crate} with test features {sorted(on)}")
    if failures:
        print("Test code reaches what ships:")
        for failure in sorted(set(failures)):
            print(f"  - {failure}")
        return 1
    print(f"nothing built for tests reaches {', '.join(PRODUCTS)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

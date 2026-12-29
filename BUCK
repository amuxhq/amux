# Files outside the crates that the crates' builds and tests read.
load("//build:rust.bzl", "amux_files")
load("@toolchains//:nix.bzl", "nix_toolchain")

# Compiled in with include_str! by a crate's code or tests; each is one
# file, named by its path in the checkout in the crate's `include`.
[
    export_file(
        name = path,
        src = path,
        mode = "reference",
        visibility = ["PUBLIC"],
    )
    for path in [
        "clippy.toml",
        "journeys/manifest.json",
        "justfile",
        "sandbox/image.txt",
        "sandbox/install.sh",
        "sandbox/mac-image.txt",
        "sandbox/machine/amux-run",
        "sandbox/machine/amux-run.socket",
        "sandbox/machine/amux-run@.service",
        "sandbox/machine/fit-out.sh",
        "tests/stories.json",
    ]
]

# Read at run time by tests, as their `resources`.
amux_files(
    name = "qa-finding",
    srcs = ["qa/FINDING.md"],
)

amux_files(
    name = "journeys",
    srcs = glob(["journeys/**"]),
)

# The scripts the apps' recipe scripts run or import from here (their
# tests are checks in apps/apple/Tools/BUCK and apps/android/tools/BUCK).
amux_files(
    name = "app-script-helpers",
    srcs = ["scripts/credentials.py", "scripts/py"],
)

amux_files(
    name = "environments",
    srcs = glob(["environments/**"]),
)

amux_files(
    name = "scripts",
    srcs = glob(["scripts/**"]),
)

# What https://amux.sh/install hands a machine, for a test that runs it
# with the binaries under test.
amux_files(
    name = "install-scripts",
    srcs = glob(["scripts/install/**"]),
)

amux_files(
    name = "guide",
    srcs = glob(["docs/guide/**"]),
)

# The budgets page, which testnet's perf tests hold to the runner's budgets.
amux_files(
    name = "performance",
    srcs = ["docs/PERFORMANCE.md"],
)

# The protobuf schemas, as one directory, for //crates/wire:protobuf.
export_file(
    name = "proto",
    src = "proto",
    visibility = ["PUBLIC"],
)

# The Linux toolchain every Linux action runs with (build/toolchains/nix.bzl):
# realized on the Linux worker from these files, so a branch that changes
# them is checked with the toolchain it brings, from any machine.
nix_toolchain(
    name = "nix-linux",
    srcs = ["flake.lock", "flake.nix", "nix/build-tools.nix", "nix/toolchain.nix", "rust-toolchain.toml"],
    output = "packages.x86_64-linux.actions",
    exec_compatible_with = ["prelude//os:linux"],
    target_compatible_with = ["prelude//os:linux"],
    visibility = ["PUBLIC"],
)

# The Windows toolchain (nix/windows.nix): the pinned Rust, LLVM's
# MSVC-compatible compiler and linker, and Microsoft's CRT and SDK, with
# which a Linux worker compiles and links everything built for Windows.
# Apart from the Linux toolchain, so an SDK bump rekeys only Windows work.
nix_toolchain(
    name = "nix-windows",
    srcs = ["flake.lock", "flake.nix", "nix/windows.nix", "rust-toolchain.toml"],
    output = "packages.x86_64-linux.windows",
    exec_compatible_with = ["prelude//os:linux"],
    target_compatible_with = ["prelude//os:linux"],
    visibility = ["PUBLIC"],
)

# What Rust and C for Apple's systems compile with on a Linux worker
# (nix/apple.nix).
nix_toolchain(
    name = "nix-apple",
    srcs = ["flake.lock", "flake.nix", "nix/apple.nix", "rust-toolchain.toml"],
    output = "packages.x86_64-linux.apple",
    exec_compatible_with = ["prelude//os:linux"],
    target_compatible_with = ["prelude//os:linux"],
    visibility = ["PUBLIC"],
)

# The portable Linux release toolchain (nix/linux-release.nix): pinned Rust
# and Zig's Clang/LLD targeting glibc 2.31, apart from `nix-linux` so dev/test
# builds keep their keys.
nix_toolchain(
    name = "nix-linux-release",
    srcs = ["flake.lock", "flake.nix", "nix/linux-release.nix", "rust-toolchain.toml"],
    output = "packages.x86_64-linux.linux-release",
    exec_compatible_with = ["prelude//os:linux"],
    target_compatible_with = ["prelude//os:linux"],
    visibility = ["PUBLIC"],
)

# The workspace as Cargo reads it (build/cargo.bzl), for the checks that
# run Cargo: Cargo.toml's members, each crate's manifest and Rust files.
# The members are build/crates.bzl's crates, which `just buckify` writes
# from Cargo.toml and `just parity` holds to it, so a new member needs no
# edit here; every check below that reads all the crates takes them from
# the same list.
load("//build:cargo.bzl", "cargo_output", "cargo_workspace")
load("//build:crates.bzl", "CRATES")

_CARGO_PACKAGES = ["//crates/{}:cargo-package".format(name) for name in sorted(CRATES)] + ["//third-party/rust/dev-only:cargo-package"]

# Every member's manifest, and its Rust files' paths only: enough for
# Cargo's graph, which changes when a manifest or the lockfile does or a
# file comes or goes.
cargo_workspace(
    name = "cargo-layout",
    srcs = ["Cargo.lock", "Cargo.toml"],
    packages = _CARGO_PACKAGES,
    sources = False,
)

# The same with every Rust file: what formatting and cargo-shear read.
cargo_workspace(
    name = "cargo-sources",
    srcs = ["Cargo.lock", "Cargo.toml", "rustfmt.toml"],
    packages = _CARGO_PACKAGES,
    sources = True,
)

# Every dependency the lockfile names, for every platform, as a Cargo home:
# the registry's crates and index entries, and the git dependencies. Fetched
# again each day as well, since crates.io's index says which releases have
# been yanked (`deny`).
cargo_output(
    name = "cargo-registry",
    command = ["sh", "$(location //build:checks/cargo.sh)", "fetch", "$(location :cargo-layout)"],
    deps = [":cargo-layout", "//build:checks/cargo.sh", "//build:day"],
    out = "cargo-home",
    directory = True,
)

# `cargo metadata --no-deps`: each member's targets, features and
# dependencies as Cargo sees them, with `@ROOT@` for the checkout's root.
# The dependency policy reads it here, and the parity check, which stays a
# script, reads it built.
cargo_output(
    name = "cargo-metadata",
    command = ["sh", "$(location //build:checks/cargo.sh)", "metadata", "$(location :cargo-layout)"],
    deps = [":cargo-layout", "//build:checks/cargo.sh"],
    out = "cargo-metadata.json",
    visibility = ["PUBLIC"],
)

# The repository checks, each a test over exactly the files it reads
# (build/checks.bzl), so a passing one is cached until those change. `just
# checks` writes what they read from outside the checkout first
# (build/checks/inputs.py) and runs them all; each recipe of the same name
# (`just docs-check`) still runs its script in the checkout, as CI does.
load("//build:checks.bzl", "amux_check", "amux_script_tests")

amux_check(
    name = "docs-check",
    command = ["python3", "scripts/docs-check.py", "--tracked", "build/checks/inputs/tracked"],
    # Links are resolved against the list of tracked files; the pages, and
    # the files whose content a page shows, are read.
    srcs = glob(["docs/**"]) + ["scripts/docs-check.py"],
    deps = ["//build:tracked", "//crates/client:examples/fleet.rs"],
)

amux_check(
    name = "store-check",
    command = ["python3", "scripts/store-check.py", "--baseline", "build/checks/inputs/store-baseline"],
    srcs = ["scripts/store-check.py"],
    deps = ["//build:store-baseline", "//crates/store:src/schema.rs"],
)

amux_check(
    name = "proto-compat",
    command = ["sh", "scripts/proto-compat.sh", "--baseline", "build/checks/inputs/proto-baseline"],
    srcs = glob(["proto/**"]) + ["buf.yaml", "scripts/proto-compat.sh"],
    deps = ["//build:proto-baseline"],
    env = select({
        "DEFAULT": {"BUF": "$(exe //build:buf)"},
        "prelude//os:linux": {},
    }),
)

# Every dependency against deny.toml: no open advisory or yanked release,
# only the licences and sources it lists. On Cargo's graph over the day's
# registry, and the advisory database as build/checks/inputs.py snapshots
# it, so it reruns when the lockfile, a manifest, deny.toml or the day's
# registry or database changes. cargo-deny is the Linux toolchain's.
amux_check(
    name = "deny",
    command = [
        "sh", "$(location //build:checks/cargo.sh)", "run", "$(location :cargo-layout)", "$(location :cargo-registry)",
        "sh", "build/checks/deny.sh",
    ],
    srcs = ["deny.toml"],
    deps = [":cargo-layout", ":cargo-registry", "//build:checks/cargo.sh", "//build:deny"],
    linux_only = True,
)

# The cores' sources: no lock, spawn or await. Which crates are cores is
# the dependency policy's (scripts/check-dependency-policy.py), so the
# check is given every crate's Rust files and picks the cores' out.
amux_check(
    name = "cores-check",
    command = ["python3", "scripts/cores-check.py"],
    srcs = ["scripts/cores-check.py", "scripts/check-dependency-policy.py"],
    deps = ["//crates/{}:rust-files".format(crate) for crate in sorted(CRATES)],
)

# Desktop-platform code only in its homes, and no test ignored on Windows,
# over every crate's Rust files (its tests' too). A tracked Rust file the
# check wasn't given fails it.
amux_check(
    name = "platform-check",
    command = ["$(location //crates/xtask:xtask)", "platform-check", "--tracked", "build/checks/inputs/tracked"],
    deps = ["//build:tracked"] + ["//crates/{}:rust-files".format(crate) for crate in sorted(CRATES)],
)

_ANDROID_MODULES = [
    "app", "core/mirror", "core/runtime", "core/values", "design", "drawn", "features", "push", "shell", "test-support",
]

_APPLE_SWIFT = [
    "//apps/apple:swift",
    "//apps/apple/Packages/AmuxCore:swift",
    "//apps/apple/Packages/AmuxDesign:swift",
    "//apps/apple/Packages/AmuxFeatures:swift",
    "//apps/apple/Packages/AmuxMirror:swift",
    "//apps/apple/Packages/AmuxPush:swift",
    "//apps/apple/Packages/AmuxShell:swift",
    "//apps/apple/Packages/AmuxTestSupport:swift",
]

# Every quarantined test carries valid structured metadata and no test is
# silently ignored or skipped outside the quarantine format and allowlist
# (scripts/quarantine.py).
amux_check(
    name = "quarantine-check",
    command = ["python3", "scripts/quarantine.py", "check", "--tracked", "build/checks/inputs/tracked"],
    srcs = ["scripts/quarantine.py", "journeys/manifest.json"],
    deps = (
        ["//build:tracked", "//js:sources"]
        + ["//crates/{}:rust-files".format(crate) for crate in sorted(CRATES)]
        + _APPLE_SWIFT
        + ["//apps/android/{}:sources".format(module) for module in _ANDROID_MODULES]
    ),
)

# rustfmt over every member's Rust files, with the dated nightly
# (nix/toolchain.nix's `cargo-nightly`).
amux_check(
    name = "fmt-check",
    command = ["sh", "$(location //build:checks/cargo.sh)", "run", "$(location :cargo-sources)", "cargo-nightly", "fmt", "--all", "--", "--check"],
    deps = [":cargo-sources", "//build:checks/cargo.sh"],
    linux_only = True,
)

# Which crate may depend on which, from Cargo's metadata, and that no
# state-machine core links the async runtime, from it and the lockfile.
amux_check(
    name = "dependency-policy",
    command = ["python3", "scripts/check-dependency-policy.py", "--metadata", "$(location :cargo-metadata)"],
    srcs = ["scripts/check-dependency-policy.py", "Cargo.lock"],
    deps = [":cargo-metadata"],
    linux_only = True,
)

# cargo-shear: no dependency that no crate's code uses.
amux_check(
    name = "shear",
    command = [
        "sh", "$(location //build:checks/cargo.sh)", "run", "$(location :cargo-sources)", "$(location :cargo-registry)",
        "cargo", "shear", "--locked", "--deny-warnings",
    ],
    deps = [":cargo-sources", ":cargo-registry", "//build:checks/cargo.sh"],
    linux_only = True,
)

amux_check(
    name = "typed-provider-check",
    command = ["python3", "scripts/typed-provider-check.py"],
    srcs = ["scripts/typed-provider-check.py"],
    deps = ["//crates/agent:files", "//crates/interpret:files"],
)

_CLIENT_KIND_SOURCES = [
    "//apps/apple:swift",
        "//apps/apple/Packages/AmuxCore:swift",
        "//apps/apple/Packages/AmuxDesign:swift",
        "//apps/apple/Packages/AmuxFeatures:swift",
        "//apps/apple/Packages/AmuxMirror:swift",
        "//apps/apple/Packages/AmuxPush:swift",
        "//apps/apple/Packages/AmuxShell:swift",
        "//apps/apple/Packages/AmuxTestSupport:swift",
        "//crates/app-core:files",
        "//crates/app-desk:files",
        "//crates/app-driver:files",
        "//crates/app-phone:files",
        "//crates/app-term:files",
        "//crates/tui:files",
        "//crates/ui-state:files",
        "//crates/ui-format:files",
    "//crates/wire:files",
]

amux_check(
    name = "client-kind-check",
    command = ["python3", "scripts/client-kind-check.py"],
    srcs = ["scripts/client-kind-check.py"],
    deps = _CLIENT_KIND_SOURCES,
)

# The apps draw only their own icons (docs/ICONS.md): the code generated
# from apps/icons is current, and no app reaches for an SF Symbol or a
# Material icon.
amux_check(
    name = "icons-check",
    command = ["python3", "apps/icons/icons.py", "check"],
    deps = _CLIENT_KIND_SOURCES + [
        "//apps/icons:files",
        "//crates/desk-ui:icons",
        "//crates/ui-parts:icons",
        "//apps/android/app:kotlin",
        "//apps/android/design:kotlin",
        "//apps/android/drawn:kotlin",
        "//apps/android/features:kotlin",
        "//apps/android/push:kotlin",
        "//apps/android/shell:kotlin",
        "//apps/android/design:licenses",
        "//apps/apple/Packages/AmuxDesign:licenses",
    ],
)

# The committed protobuf bindings against what the schemas generate now.
amux_check(
    name = "codegen-check",
    command = [
        "sh",
        "-c",
        "diff -ru crates/wire/src/generated \"$1\" | head -200; diff -r crates/wire/src/generated \"$1\" >/dev/null || { echo \"committed wire output is stale; run 'just protobuf' and commit it\" >&2; exit 1; }",
        "sh",
        "$(location //crates/wire:protobuf)",
    ],
    deps = ["//crates/wire:files", "//crates/wire:protobuf"],
)

# The Chromium the browser extension's end-to-end test drives (js/BUCK).
nix_toolchain(
    name = "nix-browser",
    srcs = ["flake.lock", "flake.nix", "nix/build-tools.nix", "nix/toolchain.nix", "rust-toolchain.toml"],
    output = "packages.x86_64-linux.browser",
    exec_compatible_with = ["prelude//os:linux"],
    target_compatible_with = ["prelude//os:linux"],
    visibility = ["PUBLIC"],
)

# The Android toolchain (nix/android.nix): the JDK and Google's Android SDK,
# realized on the Linux worker like the toolchain above, apart from it so a
# Rust toolchain change doesn't rekey Kotlin compiles and an SDK bump
# doesn't rekey Rust ones.
nix_toolchain(
    name = "nix-android",
    srcs = ["flake.lock", "flake.nix", "nix/android.nix"],
    output = "packages.x86_64-linux.android",
    exec_compatible_with = ["prelude//os:linux"],
    target_compatible_with = ["prelude//os:linux"],
    visibility = ["PUBLIC"],
)

# The unit tests of the repository's scripts, one check per file
# (`:script-tests-land_queue`), each over every script, so a change to one
# reruns them all, side by side; `extra` is what a test reads elsewhere.
amux_script_tests(
    prefix = "script-tests",
    tests = glob(["scripts/tests/*_test.py"]),
    srcs = glob(["scripts/**"], exclude = ["**/__pycache__/**"]),
    extra = {
        "client_kind_check": {"deps": _CLIENT_KIND_SOURCES},
        "bootstrap_guard": {"deps": ["toolchains//:bootstrap-guard.py"]},
        "check_inputs": {"deps": ["//build:check-inputs"]},
        "ci_green": {
            "srcs": [
                ".github/workflows/ci.yml",
                ".github/workflows/verify.yml",
                ".github/workflows/nightly-release.yml",
            ],
        },
        "env": {"deps": [":environments"]},
        "icon": {"deps": ["//apps/apple:release-files"]},
        "qa_sandbox_purchase": {"srcs": [".gitignore"], "deps": ["//apps/apple:release-files"]},
        "release": {"srcs": [".gitignore"], "deps": ["//apps/apple:release-files"]},
        "store_check": {"deps": ["//crates/store:src/schema.rs"]},
        "test_runner": {"deps": ["//build:test-runner"]},
        "timing": {"deps": ["//build:timing"]},
        "typed_provider_check": {"deps": ["//crates/agent:files", "//crates/interpret:files"]},
    },
)

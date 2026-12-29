"""Macros for the workspace's own Rust crates (docs/BUILD.md, "Rust").

Each crate's BUCK file sits beside its Cargo.toml and names its targets in
Buck's terms: its library, binaries and tests, and their features. The
crate's version and dependencies are written once, in the Cargo.toml:
`just buckify` writes them to build/crates.bzl, `cargo_deps()` here reads
a crate's [dependencies] from it, and what a test or binary adds by hand
must be in the manifest too, or the BUCK file fails to load. The parity
check (build/checks/parity.py) fails when build/crates.bzl is behind the
manifests or a Cargo target has no Buck2 target.

Naming: a crate's library target has the crate's own name
(`//crates/wire:wire`), its unit tests are `:unit`, each integration test
binary is named after its `[[test]]`, and each binary after its `[[bin]]`.

Sources are laid out as they sit in the checkout. Cargo compiles a crate in
place, so a relative `include_str!("../../../justfile")` reaches the
checkout's root; Buck compiles in a sandbox holding only what the target
declares. Each target's sources are therefore a directory shaped like the
checkout: the crate's files under `crates/<name>/`, and any file of another
package it includes at compile time (`include`, a map from that file's
target to its path in the checkout) at its own path.

At run time a test finds its files and the crate's binaries through the
source-tree crate (`crate_dir!()`, `bin!()`), which reads what these macros
set: `AMUX_CRATE_DIR` when it compiles, `CARGO_BIN_EXE_<name>` when it runs.
A test's `resources` are the crate's own files plus any `test_resources`
(targets such as `//crates/interpret:fixtures`), present at their paths in
the checkout when it runs.

A test binary is built as a binary compiled with `--test` and run by
build/test-runner.py, which gives each of its tests a process of its own as
cargo-nextest does: `buck2 test` reports one result per binary, and its
output names each test that failed.
"""

load("@prelude//decls:re_test_common.bzl", "re_test_common")
load("@prelude//rust:sources.bzl", "RustSources")
load("@prelude//tests:re_utils.bzl", "get_re_executors_from_props")
load("//build/platforms:defs.bzl", "EXEC_RUNS_TARGET", "MODES", "TARGETS", "host_platform")
load("@toolchains//:nix.bzl", "NixToolchainInfo")
load(":cargo.bzl", "amux_cargo_package")
load(":crates.bzl", "CRATES")

# Cargo.toml's [profile.dev.package.*]: crates the model checker runs
# through, optimised in every build (`rustc_flags = OPTIMISED`).
OPTIMISED = ["-Copt-level=3"]

TESTING = "root//build/constraints:testing"

# The phone bridges' in-app debug tools: in every build but a release.
DEBUG_TOOLS = select({
    "DEFAULT": ["debug-tools"],
    "root//build/constraints:release": [],
})

def _srcs_impl(ctx: AnalysisContext) -> list[Provider]:
    tree = ctx.actions.symlinked_dir("srcs", {path: src for src, path in ctx.attrs.srcs.items()})
    return [
        DefaultInfo(default_output = tree),
        RustSources(srcs = tree),
    ]

# A target's sources at their paths in the checkout (the module docstring).
_rust_srcs = rule(
    impl = _srcs_impl,
    attrs = {"srcs": attrs.dict(key = attrs.source(), value = attrs.string(), sorted = False)},
)

def _files_impl(ctx: AnalysisContext) -> list[Provider]:
    # Named by its package too: a test's resources are keyed by name, and
    # many packages have a `files` target.
    listing = ctx.actions.write(
        "/".join([p for p in [ctx.label.package, ctx.label.name + ".files"] if p]),
        [src.short_path for src in ctx.attrs.srcs],
    )
    return [DefaultInfo(default_output = listing, other_outputs = ctx.attrs.srcs)]

_files = rule(
    impl = _files_impl,
    attrs = {"srcs": attrs.list(attrs.source())},
)

def amux_files(name, srcs, visibility = ["PUBLIC"]):
    """Files of this package a test of another reads at run time, as one
    target for its `test_resources`. They are present at their paths in the
    checkout when the test runs."""
    _files(name = name, srcs = srcs, visibility = visibility)

def _rust_files():
    """Every Rust file of the crate, its tests', examples' and build
    script's among them, as `:rust-files`, for a check that reads them all
    (`//:platform-check`). Once per crate, by whichever macro comes first."""
    if not native.rule_exists("rust-files"):
        amux_files(name = "rust-files", srcs = native.glob(["**/*.rs"]))

def _binaries_impl(ctx: AnalysisContext) -> list[Provider]:
    # Each under its name with the binary's own extension, `.exe` for
    # Windows, as Cargo leaves them: provider_fakes::binaries adds it, and
    # Windows finds a program named without one only by adding it too.
    binaries = {
        path + dep[DefaultInfo].default_outputs[0].extension: dep[DefaultInfo].default_outputs[0]
        for path, dep in ctx.attrs.binaries.items()
    }
    # Copies on Windows: a worker there materializes the links as Windows
    # symbolic links with the forward-slashed relative targets Buck2 writes,
    # which Windows doesn't resolve, so a test can't start a program
    # through one.
    tree = (ctx.actions.copied_dir if ctx.attrs._windows else ctx.actions.symlinked_dir)("binaries", binaries)
    return [DefaultInfo(default_output = tree)]

_PLATFORMS = "root//build/platforms:"

# The binaries a test starts are a development build with test features,
# for the system the test runs on. That is exactly the configuration of a
# test (`macos-testing-dev`), so they take that configuration's name, and a
# crate both a test and the binaries link compiles once. As execution
# dependencies they had the execution platform's (`exec-macos`), whose
# constraints are the same but whose output paths are not, so the whole
# workspace compiled twice for every test run.
#
# A release build of them stays release (`macos-testing-release`): the chat
# benchmarks time the daemon they start, and a development daemon reads its
# store several times slower than the one people run.
_TEST_BINARIES_PLATFORM = {
    _PLATFORMS + "{}-{}-{}".format(target, purpose, mode): _PLATFORMS + "{}-testing-{}".format(
        target,
        "release" if mode == "release" else "dev",
    )
    for target in TARGETS
    for purpose in ["shipping", "testing"]
    for mode in MODES
}

def _test_binaries_platform_impl(platform: PlatformInfo, refs: struct) -> PlatformInfo:
    constraints = dict(platform.configuration.constraints)
    mode = refs.dev[ConstraintValueInfo].setting.label
    release = refs.release[ConstraintValueInfo]
    current = constraints.get(mode)
    keep = current != None and current.label == release.label
    for value in [refs.testing[ConstraintValueInfo]] + ([] if keep else [refs.dev[ConstraintValueInfo]]):
        constraints[value.setting.label] = value
    if constraints == platform.configuration.constraints:
        return platform
    return PlatformInfo(
        label = _TEST_BINARIES_PLATFORM.get(platform.label, platform.label + "-testing-dev"),
        configuration = ConfigurationInfo(constraints = constraints, values = platform.configuration.values),
    )

_test_binaries_platform = transition(
    impl = _test_binaries_platform_impl,
    refs = {
        "dev": "root//build/constraints:dev",
        "release": "root//build/constraints:release",
        "testing": TESTING,
    },
)

# The binaries the integration suites start, in one directory, as
# scripts/test-binaries.sh builds them for nextest: provider-fakes'
# `binaries` module finds them through TESTNET_BINARIES. They are built for
# the system the test runs on, with test features,
# whatever the test itself builds as:
# for a Linux test, Linux, and for a Windows test, Windows, wherever the
# build was started.
_amux_binaries = rule(
    impl = _binaries_impl,
    attrs = {
        "binaries": attrs.dict(key = attrs.string(), value = attrs.transition_dep(cfg = _test_binaries_platform), sorted = False),
        "_windows": attrs.bool(default = select({"DEFAULT": False, "prelude//os:windows": True})),
    },
)

def amux_binaries(**kwargs):
    _amux_binaries(exec_compatible_with = EXEC_RUNS_TARGET, **kwargs)

# The binaries in that directory (//crates/provider-fakes:binaries), by the
# name provider_fakes::binaries finds each under.
TEST_BINARIES = {
    "amux": "//crates/amux:amux",
    "amux-launch": "//crates/launch:amux-launch",
    "examples/amux_stand_in": "//crates/agent:amux_stand_in",
    "fake-acp": "//crates/provider-fakes:fake-acp",
    "fake-amux": "//crates/fake-amux:fake-amux",
    "fake-claude": "//crates/provider-fakes:fake-claude",
    "fake-codex": "//crates/provider-fakes:fake-codex",
    "fake-provider": "//crates/provider-fakes:fake-provider",
}

# A test's inputs are the binaries it starts, so a test that starts only
# some of them names a smaller directory and is not run again when the
# others change: the fake providers alone (`binaries = "fakes"`), which are
# built from the protocol crates and none of the product, or those and the
# agent's stand-in for the amux binary at the install path
# (`binaries = "agent"`). A test given a smaller directory than it needs
# fails on the missing binary's path.
FAKE_BINARIES = {name: target for name, target in TEST_BINARIES.items() if target.startswith("//crates/provider-fakes:")}
AGENT_BINARIES = FAKE_BINARIES | {"examples/amux_stand_in": TEST_BINARIES["examples/amux_stand_in"]}

_BINARIES_TARGETS = {
    True: "binaries",
    "agent": "agent-binaries",
    "fakes": "fake-binaries",
}

def _binaries_env(binaries) -> dict:
    """What a test that starts those binaries runs with: the directory of
    all of them (`binaries = True`) or of the group it names."""
    if not binaries:
        return {}
    return {"TESTNET_BINARIES": "$(location //crates/provider-fakes:{})".format(_BINARIES_TARGETS[binaries])}

# `env KEY=VALUE... COMMAND...` in Python: the leading words with an `=` in
# them set the environment, and the rest is the command, whose exit status
# is this one's.
_SET_ENV = "; ".join([
    "import os, subprocess, sys",
    "n = next(i for i, a in enumerate(sys.argv[1:] + [''], 1) if '=' not in a)",
    "os.environ.update(a.split('=', 1) for a in sys.argv[1:n])",
    "sys.exit(subprocess.call(sys.argv[n:]))",
])

def _test_impl(ctx: AnalysisContext) -> list[Provider]:
    # A test with a `main` of its own (Cargo's `harness = false`) is a
    # program, run as it is.
    #
    # A Linux test runs under the Linux toolchain (build/toolchains/nix.bzl):
    # its Python runs the runner, and its bin directory is first on the
    # PATH the test and what it starts (tmux, git) see.
    nix = ctx.attrs._nix[NixToolchainInfo].run if ctx.attrs._nix else None
    command = cmd_args(nix or [], "--" if nix else [], ctx.attrs.binary[RunInfo]) if not ctx.attrs.harness else cmd_args(
        nix or [],
        "bin/python3" if nix else ctx.attrs._python,
        ctx.attrs._runner,
        "--threads",
        str(ctx.attrs.threads),
        "--slow",
        str(ctx.attrs.slow),
        "--terminate-after",
        str(ctx.attrs.terminate_after),
        ["--shard", ctx.attrs.shard] if ctx.attrs.shard else [],
        ["--together"] if ctx.attrs.together else [],
        "--",
        ctx.attrs.binary[RunInfo],
        ctx.attrs.filters,
    )
    executors = get_re_executors_from_props(ctx)
    # `buck2 run` (how `just goldens` re-records) runs the runner here, in
    # the checkout, so its environment rides on the command line, as the
    # KEY=VALUE words `env` takes (`_set_env`).
    run = cmd_args(
        ctx.attrs._set_env,
        [cmd_args(key, "=", value, delimiter = "") for key, value in ctx.attrs.env.items()],
        command,
    )
    return [
        DefaultInfo(default_output = ctx.attrs.binary[DefaultInfo].default_outputs[0]),
        RunInfo(args = run),
        ExternalRunnerTestInfo(
            type = "custom",
            command = [command],
            env = ctx.attrs.env,
            labels = ctx.attrs.labels,
            default_executor = executors.default_executor,
            executor_overrides = executors.executor_overrides,
            run_from_project_root = True,
            use_project_relative_paths = True,
            # A passing result is kept in forge's action cache, so the
            # same test on the same inputs isn't run again, in this tree or
            # another. Failures aren't kept. The live lanes check the world
            # outside the repository, which no input describes, so they
            # always run.
            supports_test_execution_caching = "live" not in ctx.attrs.labels,
        ),
    ]

_amux_test = rule(
    impl = _test_impl,
    attrs = {
        "binary": attrs.dep(providers = [RunInfo]),
        "env": attrs.dict(key = attrs.string(), value = attrs.arg(), sorted = False, default = {}),
        # The test runner's name filters: only the tests they select run.
        "filters": attrs.list(attrs.string(), default = []),
        # Optional `INDEX/TOTAL` shard specification for build/test-runner.py.
        "shard": attrs.string(default = ""),
        "harness": attrs.bool(default = True),
        "labels": attrs.list(attrs.string(), default = []),
        # .config/nextest.toml's bounds: slow after a minute, ended at three.
        "slow": attrs.int(default = 60),
        "terminate_after": attrs.int(default = 3),
        # Many tests to a process, for a binary whose tests share nothing.
        "together": attrs.bool(default = False),
        # Four cases at a time; two on Windows, where the worker runs one
        # test binary per core (build/toolchains/BUCK).
        "threads": attrs.int(default = select({
            "DEFAULT": 4,
            "prelude//os:windows": 2,
        })),
        "_runner": attrs.source(default = "root//build:test-runner.py"),
        # What sets a `buck2 run`'s environment and starts its command:
        # `env`, or on Windows, which has none, the runner's Python doing
        # what `env` does.
        "_set_env": attrs.list(attrs.string(), default = select({
            "DEFAULT": ["/usr/bin/env"],
            "prelude//os:windows": ["python", "-c", _SET_ENV],
        })),
        # The Python the runner runs under, by the name the worker's PATH
        # has it: Windows' installers make no python3.
        "_python": attrs.string(default = select({
            "DEFAULT": "python3",
            "prelude//os:windows": "python",
        })),
        "_nix": attrs.option(attrs.exec_dep(providers = [NixToolchainInfo]), default = select({
            "DEFAULT": None,
            "prelude//os:linux": "root//:nix-linux",
        })),
    } | re_test_common.test_args(),
)

def _test(name, env, run_env, labels, timeouts, whole_worker = False, harness = True, linux_only = False, runs = {}, shards = 1, target_compatible_with = [], **binary):
    """A test binary `name` built from `binary` (rust_binary's attributes),
    run by the test runner with `run_env` and the compile-time `env`, as
    the prelude's rust_test runs with both. Each of `runs` is another test
    target running the same binary: its name to a dict of the `env` it adds
    and the `filters` that select its tests. When `shards > 1`, `name-0` ..
    `name-(shards-1)` split the test cases across parallel Buck2 actions
    sharing the same binary, and `name` itself carries the `unsharded` label
    so wildcard test runs execute the shards while `buck2 run` and explicit
    target invocations still run the whole binary. `target_compatible_with`
    says which platforms build it at all."""
    rustc_flags = (["--test"] if harness else []) + binary.pop("rustc_flags", [])
    platform = host_platform(purpose = "testing")
    compatible = target_compatible_with
    if linux_only:
        # Built and run for Linux from any machine, so a Mac sends it to
        # the build host's worker; skipped when no Linux worker is in reach.
        platform = "root//build/platforms:linux-testing-dev"
        compatible = ["root//build/constraints:linux-workers"] + compatible
        labels = labels + ["linux-only"]
    native.rust_binary(
        name = name + "-binary",
        env = env,
        rustc_flags = rustc_flags,
        default_target_platform = platform,
        target_compatible_with = compatible,
        visibility = [],
        **binary
    )
    _amux_test(
        name = name,
        binary = ":" + name + "-binary",
        env = env | run_env,
        harness = harness,
        # Shards carry any `platform` label; keep the unsharded parent off
        # `--include platform` so CI runs the parallel shards alone rather than
        # running the whole binary a second time sequentially.
        labels = ([l for l in labels if l != "platform"] + ["unsharded"]) if shards > 1 else labels,
        remote_execution = "whole-worker" if whole_worker else None,
        default_target_platform = platform,
        target_compatible_with = compatible,
        **timeouts
    )
    if shards > 1:
        for i in range(shards):
            _amux_test(
                name = "{}-{}".format(name, i),
                binary = ":" + name + "-binary",
                env = env | run_env,
                shard = "{}/{}".format(i, shards),
                harness = harness,
                labels = labels,
                remote_execution = "whole-worker" if whole_worker else None,
                default_target_platform = platform,
                target_compatible_with = compatible,
                **timeouts
            )
    for run, how in runs.items():
        _amux_test(
            name = run,
            binary = ":" + name + "-binary",
            env = env | run_env | how.get("env", {}),
            filters = how.get("filters", []),
            harness = harness,
            labels = labels + how.get("labels", []),
            remote_execution = "whole-worker" if whole_worker else None,
            default_target_platform = platform,
            target_compatible_with = compatible,
            **timeouts
        )

def _crate_name() -> str:
    return native.package_name().split("/")[-1]

def _cargo() -> dict:
    """What this package's Cargo.toml says (build/crates.bzl)."""
    crate = _crate_name()
    if crate not in CRATES:
        fail("build/crates.bzl has no crate {}: run `just buckify`".format(crate))
    return CRATES[crate]

# Cargo's target conditions (`[target.'cfg(..)'.dependencies]`) in Buck2's
# terms: whether most platforms meet the condition, and the ones that are
# the exception. A manifest that writes a condition not listed here fails
# to load until it is added.
_NOT_UNIX = ["prelude//os:windows"]
_PHONES = ["prelude//os:iphoneos", "prelude//os:android"]
_WHEN = {
    "cfg(unix)": (True, _NOT_UNIX),
    "cfg(windows)": (False, ["prelude//os:windows"]),
    'cfg(target_os = "macos")': (False, ["prelude//os:macos"]),
    'cfg(target_os = "linux")': (False, ["prelude//os:linux"]),
    'cfg(target_os = "ios")': (False, ["prelude//os:iphoneos"]),
    'cfg(target_os = "android")': (False, ["prelude//os:android"]),
    'cfg(any(target_os = "ios", target_os = "android"))': (False, _PHONES),
    'cfg(target_vendor = "apple")': (False, ["prelude//os:macos", "prelude//os:iphoneos"]),
    'cfg(not(any(target_os = "ios", target_os = "android")))': (True, _PHONES),
    'cfg(all(unix, not(any(target_os = "ios", target_os = "android"))))': (True, _NOT_UNIX + _PHONES),
}

def _mapped(value, function):
    """`function` over a list, or over every branch of a `select`."""
    return function(value) if type(value) == type([]) else select_map(value, function)

def cargo_deps(features = None):
    """This crate's [dependencies], as its Cargo.toml gives them
    (build/crates.bzl): the ones every platform takes, each
    `[target.'cfg(..)']` table's for the platforms that meet its
    condition, and each optional one for the `features` that turn it on.
    A crate with optional dependencies passes the features it is built
    with, a list or a `select`."""
    crate = _cargo()
    deps = list(crate["deps"])
    for condition, labels in crate["when"].items():
        if condition not in _WHEN:
            fail("{}: build/rust.bzl's _WHEN has no entry for Cargo's {}".format(_crate_name(), condition))
        met, exceptions = _WHEN[condition]
        deps = deps + select({"DEFAULT": labels if met else []} | {platform: [] if met else labels for platform in exceptions})
    optional = crate["optional"]
    if optional:
        if features == None:
            fail("{} has optional dependencies: cargo_deps(FEATURES) says which are on".format(_crate_name()))

        def on(names):
            labels = []
            for name in names:
                for label in optional.get(name, []):
                    if label not in labels:
                        labels.append(label)
            return labels

        deps = deps + _mapped(features, on)
    return deps

def cargo_dev_deps():
    """This crate's [dev-dependencies], as its Cargo.toml gives them
    (build/crates.bzl), for crates whose tests share one dev-dependency list."""
    return list(_cargo()["dev"])

def _in_manifest(deps):
    """Fails the load when `deps`, what a BUCK file gives a target, names a
    crate the Cargo.toml beside it doesn't: Cargo builds the same target
    from the manifest alone."""
    name = _crate_name()
    crate = _cargo()
    known = {label: True for label in crate["deps"] + crate["dev"]}
    for labels in list(crate["when"].values()) + list(crate["optional"].values()):
        known.update({label: True for label in labels})
    own = "//crates/{}:".format(name)

    def check(labels):
        for label in labels:
            if (label.startswith("//crates/") or label.startswith("//third-party/rust:")) and label not in known and not label.startswith(own):
                fail("crates/{}/BUCK names {}, which its Cargo.toml lacks: add it there and run `just buckify`".format(name, label))
        return labels

    _mapped(deps, check)

def _tree(name, files, include):
    """The `srcs_filegroup` of target `name` (a crate's library and binary
    may share a name, so it carries the kind too): `files` of this package,
    by their paths in it, and `include`, cross-package files by their paths
    in the checkout."""
    package = native.package_name()
    mapped = {f: package + "/" + f for f in files}
    mapped.update(include)
    _rust_srcs(name = name + "-srcs", srcs = mapped)
    return ":" + name + "-srcs"

def _env(crate: str, version: str, extra: dict) -> dict:
    package = native.package_name()
    env = {
        "AMUX_CRATE_DIR": package,
        "CARGO_CRATE_NAME": crate.replace("-", "_"),
        # Within the target's sources, which are laid out as in the checkout.
        "CARGO_MANIFEST_DIR": package,
        "CARGO_PKG_NAME": crate,
        "CARGO_PKG_VERSION": version,
    }
    env.update(extra)
    return env

def _package_files():
    return native.glob(["**"], exclude = ["BUCK"])

def amux_rust_library(
        deps = [],
        features = [],
        srcs = None,
        include = {},
        crate_root = "src/lib.rs",
        proc_macro = False,
        env = {},
        rustc_flags = [],
        test_deps = [],
        test_srcs = [],
        test_include = {},
        test_env = {},
        test_run_env = {},
        test_labels = [],
        test_resources = [],
        binaries = False,
        unit_tests = True,
        tool = False,
        visibility = ["PUBLIC"],
        target_compatible_with = [],
        **kwargs):
    """A crate's library, and its unit tests unless `unit_tests = False`.

    `deps` are Cargo's [dependencies] (`cargo_deps()`); `test_deps` the
    [dev-dependencies] the unit tests use (integration tests list their
    own). The version is the manifest's.
    `binaries = True` when the unit tests start amux, `"fakes"` when only
    the fake providers and `"agent"` when those and the agent's stand-in
    for amux (the groups above). `srcs`
    defaults to everything under src/; `test_srcs` adds this package's files
    the unit tests include at compile time, `test_env` what they compile
    with and `test_run_env` what they run with.
    `tool = True` for a test harness's or build tool's library, which
    builds with test features on, as its binaries do.
    `target_compatible_with` says which platforms build the library and its
    unit tests at all.
    """
    amux_cargo_package()
    crate = _crate_name()
    version = _cargo()["version"]
    _in_manifest(deps + test_deps)
    package = native.package_name()
    files = srcs if srcs != None else native.glob(["src/**"])
    common = dict(
        crate = crate.replace("-", "_"),
        crate_root = package + "/" + crate_root,
        edition = "2024",
        features = features,
        rustc_flags = rustc_flags,
    )
    # The sources, for another crate's test that reads them.
    amux_files(name = "files", srcs = files)
    _rust_files()
    native.rust_library(
        name = crate,
        srcs_filegroup = _tree(crate + ".lib", files, include),
        deps = deps,
        proc_macro = proc_macro,
        env = _env(crate, version, env),
        default_target_platform = host_platform(purpose = "testing" if tool else "shipping"),
        visibility = visibility,
        target_compatible_with = target_compatible_with,
        **(common | kwargs)
    )
    if unit_tests and not proc_macro:
        _test(
            name = "unit",
            env = _env(crate, version, env | test_env),
            run_env = test_run_env | _binaries_env(binaries),
            labels = test_labels,
            timeouts = {},
            srcs_filegroup = _tree("unit.test", files + test_srcs, include | test_include),
            deps = deps + test_deps,
            resources = _package_files() + test_resources,
            crate = common["crate"],
            crate_root = common["crate_root"],
            edition = common["edition"],
            features = common["features"],
            rustc_flags = rustc_flags,
            target_compatible_with = target_compatible_with,
        )

def amux_rust_test(
        name,
        crate_root = None,
        srcs = None,
        include = {},
        deps = [],
        features = [],
        env = {},
        run_env = {},
        resources = [],
        labels = [],
        link_library = True,
        binaries = False,
        timeouts = {},
        whole_worker = False,
        harness = True,
        linux_only = False,
        runs = {},
        shards = 1,
        **kwargs):
    """One integration-test binary: Cargo's `[[test]] name = ...`, which
    `autotests = false` crates keep to one per crate, built from
    tests/<name>.rs and the modules beside it. `run_env` is set when it
    runs (`CARGO_BIN_EXE_<bin>` for each of the crate's binaries);
    `resources` adds other packages' files to the crate's own.
    `link_library = False` in a crate with no library; `binaries` as a
    library's, for the binaries it starts. `timeouts` overrides the
    runner's `slow`, `terminate_after`, `threads` and `together`; `whole_worker = True`
    reserves every core of the worker for a test that uses them all.
    `harness = False` for Cargo's `harness = false`: a test with its own
    `main`, run as a program rather than by the test runner. `linux_only =
    True` for a test too heavy for a laptop's worker: it is always built and
    run for Linux, on the build host's worker, and is skipped when that
    host is out of reach (label `linux-only`). `runs` names other test
    targets that run the same binary differently: a name to the `env` each
    adds, the `filters` that select its tests (build/test-runner.py's) and
    its `labels`."""
    crate = _crate_name()
    version = _cargo()["version"]
    _in_manifest(deps)
    package = native.package_name()
    _rust_files()
    _test(
        name = name,
        harness = harness,
        env = _env(crate, version, env),
        run_env = run_env | _binaries_env(binaries),
        labels = labels,
        timeouts = timeouts,
        whole_worker = whole_worker,
        linux_only = linux_only,
        runs = runs,
        shards = shards,
        crate = name.replace("-", "_"),
        crate_root = package + "/" + (crate_root or "tests/{}.rs".format(name)),
        srcs_filegroup = _tree(name + ".test", srcs if srcs != None else native.glob(["tests/**"]), include),
        edition = "2024",
        deps = ([":" + crate] if link_library else []) + deps,
        features = features,
        resources = _package_files() + resources,
        **kwargs
    )

def amux_rust_binary(
        name,
        crate_root,
        srcs = None,
        include = {},
        deps = [],
        features = [],
        env = {},
        tool = False,
        link_library = True,
        unit_tests = False,
        test_deps = [],
        test_labels = [],
        test_resources = [],
        binaries = False,
        windows_resource = False,
        visibility = ["PUBLIC"],
        **kwargs):
    """A crate's `[[bin]]` (or `[[example]]`). `windows_resource = True`
    for a program amux ships for Windows: built for Windows, it is linked
    with the application manifest and version information
    crates/exe-resource writes for it (`:<name>-resource`), as its build
    script links them under Cargo. `tool = True` for test
    harnesses and build tools, which build with test features on; the
    binaries amux ships build as they ship. `link_library = False` for a
    binary in a crate with no library. A binary named after its crate's
    library is the target `<name>-bin`, since the library has the name.
    `unit_tests = True` for a binary with tests of its own, which Cargo
    runs as the binary's tests: they are the target `<name>-unit`, with
    `test_deps`, `test_resources` and `binaries` as a library's."""
    amux_cargo_package()
    crate = _crate_name()
    version = _cargo()["version"]
    _in_manifest(deps + test_deps)
    package = native.package_name()
    _rust_files()
    if srcs == None:
        top = crate_root.split("/")[0]
        srcs = native.glob([top + "/**"])
    if windows_resource:
        # The linker takes the .res file as an input, MSVC's and lld-link
        # alike, so no resource compiler runs.
        native.genrule(
            name = name + "-resource",
            out = name + ".res",
            cmd = "$(exe //crates/exe-resource:exe-resource-bin) {} {} $OUT".format(name, version),
        )
        kwargs["linker_flags"] = kwargs.pop("linker_flags", []) + select({
            "DEFAULT": [],
            "prelude//os:windows": ["$(location :{}-resource)".format(name)],
        })
    native.rust_binary(
        name = name + "-bin" if link_library and name == crate else name,
        crate = name.replace("-", "_"),
        crate_root = package + "/" + crate_root,
        srcs_filegroup = _tree(name + ".bin", srcs, include),
        edition = "2024",
        deps = ([":" + crate] if link_library else []) + deps,
        features = features,
        env = _env(crate, version, env),
        default_target_platform = host_platform(purpose = "testing" if tool else "shipping"),
        visibility = visibility,
        **kwargs
    )
    if unit_tests:
        _test(
            name = name + "-unit",
            env = _env(crate, version, env),
            run_env = _binaries_env(binaries),
            labels = test_labels,
            timeouts = {},
            crate = name.replace("-", "_"),
            crate_root = package + "/" + crate_root,
            srcs_filegroup = _tree(name + ".unit", srcs, include),
            edition = "2024",
            deps = ([":" + crate] if link_library else []) + deps + test_deps,
            features = features,
            resources = _package_files() + test_resources,
        )

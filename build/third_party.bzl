"""The macro reindeer's generated third-party/rust/BUCK builds each crate
library with (reindeer.toml, `rust_library`).

It is the prelude's `cargo.rust_library` with two differences. A crate is
configured once per target and mode, whatever purpose reaches it
(the transition below). And a dependent's compile does not carry this
crate's sources. The prelude adds the sources of every transitive Rust
library dependency to each rustc and clippy action as inputs (`RustCrate.srcs`
on each crate's node of `RustLinkInfo.graph`), so a crate near the top of the
graph staged 11,000 files of extracted crates.io archives on the worker for
every compile, though rustc reads only the dependencies' rmeta and rlib
files. Each library here is built under an inner name and published under
its own through a rule that forwards its providers with the crate's node
rebuilt around an empty directory in place of its sources. The node's
children are its dependencies' nodes as they publish them, so no
third-party crate's sources reach a compile. The workspace's own crates
(build/rust.bzl) still pass theirs on: a few hundred symlinks, not worth
renaming every first-party target over.

What it costs: a diagnostic that points into a dependency still names the
file and line, but cannot quote the line. The prelude carries the sources
for one more reason (rust-lang/rust#153898): a crate's hash depends on
whether its dependencies' sources are present when it compiles, so a crate
compiled once with them and once without would not match. Every action runs
on NativeLink in a sandbox holding only its declared inputs, with no local
fallback (build/platforms), so they are absent from every compile alike.
"""

load("@prelude//rust:cargo_buildscript.bzl", "buildscript_run")
load("@prelude//rust:cargo_package.bzl", "cargo")
load("//build/platforms:defs.bzl", "EXEC_LIKE_TARGET", "MODES", "TARGETS", "on_linux_for_apple")
load(
    "@prelude//rust:link_info.bzl",
    "RustCrate",
    "RustGraph",
    "RustGraphNode",
    "RustLinkInfo",
    "RustProcMacroPlugin",
)

# The purpose (build/constraints) decides the features of the workspace's
# own crates only: reindeer resolves a third-party crate's features once for
# the whole workspace, and nothing in third-party/rust selects on it. Left
# alone, a crate would still be configured once per purpose that reaches it
# (and once more as a build tool, on an execution platform), and each
# configuration has its own output paths, so the same compile ran and was
# cached several times over. So a third-party crate is always configured as
# it ships, keeping the target, SDK and mode: `macos-testing-dev` and the
# `exec-macos` execution platform both become `macos-shipping-dev`.
#
# A release for this Mac's own tools (`macos-testing-release`, what the
# benchmarks start) stays as it is: what ships compiles on Linux
# (`on_linux_for_apple`) and those tools on the Mac, and neither compiler
# reads the other's libraries.
#
# The new configuration takes the name of the target platform it equals,
# so it is that platform's configuration, not one that only looks like it.
_PLATFORMS = "root//build/platforms:"

_COMPILED_ON_MAC = _PLATFORMS + "macos-testing-release"

_THIRD_PARTY_PLATFORM = {
    _PLATFORMS + "{}-{}-{}".format(target, purpose, mode): _PLATFORMS + "{}-shipping-{}".format(target, mode)
    for target in TARGETS
    for purpose in ["shipping", "testing"]
    for mode in MODES
}

# The execution platforms (build/platforms/BUCK) carry the tools'
# constraints: testing, dev.
_THIRD_PARTY_PLATFORM.update({
    _PLATFORMS + "exec-macos": _PLATFORMS + "macos-shipping-dev",
    _PLATFORMS + "exec-linux": _PLATFORMS + "linux-shipping-dev",
    _PLATFORMS + "exec-windows": _PLATFORMS + "windows-shipping-dev",
    _PLATFORMS + "exec-windows-arm64": _PLATFORMS + "windows-arm64-shipping-dev",
})

def _third_party_platform_impl(platform: PlatformInfo, refs: struct) -> PlatformInfo:
    constraints = dict(platform.configuration.constraints)
    value = refs.shipping[ConstraintValueInfo]
    if platform.label != _COMPILED_ON_MAC:
        constraints[value.setting.label] = value

    # The prelude marks the configuration of a crate's build script with
    # the platform the script is building for, which the script's own
    # platform-specific features select on. The mark then rides along to
    # every library the script depends on, none of which reads it, and would
    # configure `cc` once more for each platform a build script runs for.
    constraints.pop(refs.buildscript_for_platform[ConstraintSettingInfo].label, None)
    if constraints == platform.configuration.constraints:
        # Already there: every crate's dependencies pass through this again.
        return platform
    return PlatformInfo(
        # A platform not named above (one made by another transition) gets
        # a name of its own; once transitioned it is left as it is, so the
        # name doesn't grow along a chain of crates.
        label = platform.label if platform.label == _COMPILED_ON_MAC else _THIRD_PARTY_PLATFORM.get(platform.label, platform.label + "-shipping"),
        configuration = ConfigurationInfo(constraints = constraints, values = platform.configuration.values),
    )

_third_party_platform = transition(
    impl = _third_party_platform_impl,
    refs = {
        "shipping": "root//build/constraints:shipping",
        "buildscript_for_platform": "prelude//rust/buildscript:buildscript_for_platform",
    },
)

def _without_sources_impl(ctx: AnalysisContext) -> list[Provider]:
    providers = []
    for p in ctx.attrs.actual.providers:
        node = p.graph.value if isinstance(p, RustLinkInfo) else None
        if node and node.crate:
            crate = node.crate
            node = RustGraphNode(
                crate = RustCrate(
                    metadata = crate.metadata,
                    label = crate.label,
                    crate = crate.crate,
                    outputs = crate.outputs,
                    srcs = ctx.actions.symlinked_dir("no-srcs", {}),
                    proc_macro_deps = crate.proc_macro_deps,
                ),
                merged_link_infos = node.merged_link_infos,
                linkable_graphs = node.linkable_graphs,
                exported_deps = node.exported_deps,
            )
            p = RustLinkInfo(
                crate = p.crate,
                strategies = p.strategies,
                graph = ctx.actions.tset(RustGraph, value = node, children = p.graph.children),
                shared_libs = p.shared_libs,
                third_party_build_info = p.third_party_build_info,
            )
        providers.append(p)
    return providers

_without_sources = rule(
    impl = _without_sources_impl,
    # Every third-party library is reached through this rule (its public
    # name, or a proc macro's plugin), so this is where its configuration
    # changes; what it builds from (the inner library, its build script
    # run, its C code and download) follows.
    cfg = _third_party_platform,
    # Proc macros reach a crate's dependents as plugins, which pass through
    # a dependency only where it says so, as the prelude's `deps` do.
    attrs = {"actual": attrs.dep(pulls_and_pushes_plugins = [RustProcMacroPlugin])},
)

# Third-party crates drop debug info in release builds, matching Cargo.toml's
# `[profile.release.package."*"] debug = 0`: line tables stay on workspace
# crates while symbol bundles and link memory shrink dramatically.
_NO_RELEASE_DEBUG = select({
    "DEFAULT": [],
    "root//build/constraints:release": ["-Cdebuginfo=0"],
})

def third_party_rust_library(name, visibility = None, **kwargs):
    kwargs["rustc_flags"] = kwargs.get("rustc_flags", []) + _NO_RELEASE_DEBUG
    if kwargs.get("proc_macro"):
        # The prelude publishes a proc macro as an alias (`name`) whose
        # plugin is the library itself (`_name`); a dependent compiles
        # against the plugin's providers, so the forwarding rule stands in
        # as the plugin.
        _without_sources(name = name + "@plugin", actual = ":_" + name)
        cargo.rust_library(
            name = name,
            proc_macro_alias_actual = ":" + name + "@plugin",
            visibility = visibility,
            **kwargs
        )
    else:
        cargo.rust_library(name = name + "@library", **kwargs)
        _without_sources(name = name, actual = ":" + name + "@library", visibility = visibility)

# A crate's download and unpacking (reindeer.toml, `http_archive` and
# `git_fetch`) run where the crate's compile does: on a Linux worker for a
# Linux target (build/platforms/defs.bzl, EXEC_LIKE_TARGET), so the
# unpacked sources have one key whichever machine started the build.
def third_party_http_archive(**kwargs):
    native.http_archive(exec_compatible_with = EXEC_LIKE_TARGET, **kwargs)

def _remote_git_fetch_impl(ctx: AnalysisContext) -> list[Provider]:
    git_dir = ctx.actions.declare_output(".git", dir = True, has_content_based_path = False)
    short_path = ctx.attrs.name.removesuffix(".git") or "work-tree"
    work_tree = ctx.actions.declare_output(short_path, dir = True, has_content_based_path = False)
    cmd = [
        "python3",
        ctx.attrs._script,
        cmd_args("--git-dir=", git_dir.as_output(), delimiter = ""),
        cmd_args("--work-tree=", work_tree.as_output(), delimiter = ""),
        cmd_args("--repo=", ctx.attrs.repo, delimiter = ""),
        cmd_args("--rev=", ctx.attrs.rev, delimiter = ""),
    ]
    # Run remotely (not `local_only = True`) on the target's build worker so
    # git dependencies are cached in forge / S3 and cross-compiled Windows
    # builds on windows-latest get 100% cache hits without Windows NTFS mode
    # or symlink drift.
    ctx.actions.run(cmd, category = "git_fetch")
    return [
        DefaultInfo(
            default_output = work_tree,
            sub_targets = {".git": [DefaultInfo(default_output = git_dir)]},
        ),
    ]

_remote_git_fetch = rule(
    impl = _remote_git_fetch_impl,
    attrs = {
        "repo": attrs.string(),
        "rev": attrs.string(),
        "_script": attrs.default_only(attrs.source(default = "//build:git_fetch.py")),
    },
)

def third_party_git_fetch(**kwargs):
    _remote_git_fetch(exec_compatible_with = EXEC_LIKE_TARGET, **kwargs)

# A crate's C and assembly (reindeer.toml, `cxx_library`, from a crate's
# fixups: ring's, zstd-sys's, blake3's). Where Buck2 runs actions itself
# (CI's macOS runners, build/platforms/defs.bzl), it uploads one's result
# only if the action allows it. A Rust action leaves that to
# `buck2.default_allow_cache_upload`, which scripts/buck-config.py turns on
# there; the prelude's C compiles and archives say no unless their library
# says yes, so they ran again on every run. They say yes where Rust's do.
_UPLOAD_LOCAL = read_root_config("buck2", "default_allow_cache_upload", "false") == "true"

def third_party_cxx_library(**kwargs):
    native.cxx_library(allow_cache_upload = _UPLOAD_LOCAL, archive_allow_cache_upload = _UPLOAD_LOCAL, **kwargs)

def third_party_buildscript_run(**kwargs):
    # The `cc` crate asks Xcode where Apple's SDK is and which system to compile
    # for unless it is told, and a Linux worker has no Xcode. It takes any
    # folder that is there, and nix/apple.nix's compiler ignores it.
    env = kwargs.pop("env", {})
    on_linux = env | {"SDKROOT": "/usr", "IPHONEOS_DEPLOYMENT_TARGET": "26.0", "MACOSX_DEPLOYMENT_TARGET": "11.0"}
    env = select({"DEFAULT": env} | on_linux_for_apple(on_linux, env))
    buildscript_run(env = env, **kwargs)

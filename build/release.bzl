"""Release build constants and symbol-splitting rules (docs/RELEASE.md).

The fingerprints of the release signing key, its offline backup and the
nightly key live here so every shipping release build (amux, Mac app, iOS,
Android) embeds them automatically and shares one Buck2 cache key, and
`xtask` reads them from the tagged commit. The website lists them again, to
check what amux.sh serves (docs/RELEASE.md, "What amux.sh serves").
"""

load("@toolchains//:nix.bzl", "NixToolchainInfo", "nix_tool")

# The SHA-256 of the public halves of the release signing key and its offline
# backup.
# The signing seed lives only in the release Mac's credential store and the
# backup's offline (docs/RELEASE.md, "The release key").
RELEASE_KEY_FINGERPRINTS = [
    "bcd3ae3a452607ebed650bb3b45414bcd443db8bdf1171d18c40641445187ad9",
    "2d8ac8a7c90fa113db79521362a0248b5dc9ec8057fc4e76bd5897ec04dfbf34",
]

# The SHA-256 of the public half of the key CI signs nightly manifests with.
# Its seed is a secret of the repository's `nightly` environment, which only
# main's runs reach, so a build trusts it for the nightly channel alone and
# never for stable (docs/RELEASE.md, "The nightly key").
NIGHTLY_KEY_FINGERPRINTS = [
    "70c6095e84c0bcb2bd6296aa3b2d85b58f45973cc2a010218eb443370bfa0b0a",
]

def _linux_release_impl(ctx: AnalysisContext) -> list[Provider]:
    raw = ctx.attrs.binary[DefaultInfo].default_outputs[0]
    binary = ctx.actions.declare_output(ctx.attrs.published)
    debug = ctx.actions.declare_output(ctx.attrs.published + ".debug")
    objcopy = nix_tool(ctx.attrs._nix, "bin/objcopy")
    # Split debug info on the Linux worker where llvm-objcopy lives, and link
    # them by GNU debuglink (CRC of the .debug file, which post-build version
    # restamping of the binary leaves untouched).
    script = "\n".join([
        "set -eu",
        'raw=$1; bin=$2; dbg=$3; shift 3',
        '"$@" --only-keep-debug "$raw" "$dbg"',
        'cp "$raw" "$bin"',
        'chmod u+w "$bin"',
        # Keep cwd at project root so relative tool paths in "$@" resolve,
        # and stage a local copy under its basename so .gnu_debuglink records
        # only the name it is published under.
        'name=$(basename "$dbg")',
        'cp "$dbg" "$name"',
        '"$@" --strip-all --add-gnu-debuglink="$name" "$bin"',
        'rm -f "$name"',
        'chmod +x "$bin"',
    ])
    ctx.actions.run(
        cmd_args("/bin/sh", "-c", script, "split-linux-symbols", raw, binary.as_output(), debug.as_output(), objcopy),
        category = "split_symbols",
        identifier = "linux-release",
    )
    return [
        DefaultInfo(
            default_output = binary,
            other_outputs = [debug],
            sub_targets = {
                "binary": [DefaultInfo(default_output = binary)],
                "debug": [DefaultInfo(default_output = debug)],
            },
        ),
    ]

_amux_linux_release = rule(
    impl = _linux_release_impl,
    attrs = {
        "binary": attrs.dep(providers = [DefaultInfo]),
        # What a release calls it.
        "published": attrs.string(),
        "_nix": attrs.exec_dep(providers = [NixToolchainInfo], default = "root//:nix-linux-release"),
    },
)

def amux_linux_release(name: str, binary: str):
    """Stripped Linux release binary (`[binary]`) and its `.debug` file (`[debug]`),
    split on a Linux worker and cached in NativeLink."""
    _amux_linux_release(
        name = name,
        binary = binary,
        published = select({
            "prelude//cpu:arm64": "amux-linux-arm64",
            "prelude//cpu:x86_64": "amux-linux-x86_64",
        }),
        exec_compatible_with = ["prelude//os:linux"],
        target_compatible_with = ["prelude//os:linux", "root//build/constraints:release"],
        visibility = ["PUBLIC"],
    )

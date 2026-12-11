# The pinned libghostty-vt release and the Zig that builds it, for the two
# machines that build it (BUCK): the Mac for macOS, a Linux x86_64 worker for
# Linux and Windows. nix/linux-release.nix fetches the same Linux Zig.
#
# libghostty-vt names the exact Zig minor it needs (`minimum_zig_version`
# in its build.zig.zon); bump both together. The source and dependency
# tarballs are the release's own (signed with minisign; checked when the pin
# was written), not GitHub's tag archive, which builds the Ghostty app.
PINS = {
    "version": "1.0.2",
    "source": {
        "url": "https://release.files.ghostty.org/libghostty-vt/1.0.2/libghostty-vt-1.0.2.tar.gz",
        "sha256": "1dcafa8a3357f3a6bbf4f2696e61de611400c5469518716793dfffd35f008b3e",
        "strip_prefix": "libghostty-vt-1.0.2",
    },
    "deps": {
        "url": "https://release.files.ghostty.org/libghostty-vt/1.0.2/libghostty-vt-1.0.2-deps.tar.gz",
        "sha256": "c56156dbea82fdf71f13bf0d704cdf4393b6a04208d7f9691e0d7f60c7f9ca4d",
        "strip_prefix": "libghostty-vt-1.0.2-deps",
    },
    "zig": {
        "version": "0.17.1",
        "aarch64-macos": {
            "url": "https://ziglang.org/download/0.17.1/zig-aarch64-macos-0.17.1.tar.xz",
            "sha256": "75f1bc7a1e9852f17ec9a0c1895f767c4ec56d46bc8a834920eece1d0359dd8d",
            "strip_prefix": "zig-aarch64-macos-0.17.1",
        },
        "x86_64-linux": {
            "url": "https://ziglang.org/download/0.17.1/zig-x86_64-linux-0.17.1.tar.xz",
            "sha256": "3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a",
            "strip_prefix": "zig-x86_64-linux-0.17.1",
        },
    },
}

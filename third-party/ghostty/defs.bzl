"""Helpers for this package's BUCK, which may not define functions."""

load("//build/platforms:defs.bzl", "EXEC_LIKE_TARGET")

def ghostty_archive(name, pin):
    native.http_archive(
        name = name,
        urls = [pin["url"]],
        sha256 = pin["sha256"],
        strip_prefix = pin["strip_prefix"],
        exec_compatible_with = EXEC_LIKE_TARGET,
    )

def ghostty_build_cmd(target):
    return "/bin/sh $SRCDIR/build.sh $SRCDIR/zig $SRCDIR/source $SRCDIR/deps {} $OUT".format(target)

#!/bin/sh
# Builds libghostty-vt's static library for one target, offline, as Buck2's
# genrule in this package runs it. Cargo gets the same archive from Buck2
# (crates/ghostty-vt/build.rs).
#
#   build.sh ZIG_DIR SOURCE_DIR DEPS_DIR ZIG_TARGET OUT
#
# ZIG_DIR is an unpacked Zig release, SOURCE_DIR and DEPS_DIR the unpacked
# libghostty-vt source and dependency tarballs, ZIG_TARGET a Zig triple and
# OUT where the archive goes.
#
# Kitty graphics is off everywhere: amux draws no inline images, and its
# PNG decoder is C that needs a C library's headers. For the MSVC targets
# SIMD is off as well: simdutf and highway are C++ that need Microsoft's
# headers, which Zig does not carry, and Zig's `--libc` file would apply to
# the build's own host tools too. Without them the library is Zig alone.
# It still names kernel32 and ntdll, which Zig looks up even for a static
# archive; stand-in import libraries satisfy that, and the real ones come
# from the Windows SDK when amux itself is linked.
set -eu

abs() { (cd "$1" && pwd -P); }
here=$(abs "$(dirname "$0")")
zig="$(abs "$1")/zig"
src=$(abs "$2")
deps=$(abs "$3")
target="$4"
case "$5" in /*) out="$5" ;; *) out="$PWD/$5" ;; esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/src"
cp -R "$src/." "$work/src/"
chmod -R u+w "$work/src"

export ZIG_GLOBAL_CACHE_DIR="$work/global-cache"
export ZIG_LOCAL_CACHE_DIR="$work/local-cache"

set -- -Doptimize=ReleaseFast -Dstrip=true -Dvt-features=-kitty_graphics
case "$target" in
  *-windows-msvc*)
    case "$target" in
      aarch64-*) machine=arm64 ;;
      *) machine=i386:x86-64 ;;
    esac
    mkdir -p "$work/prefix/lib"
    for dll in kernel32 ntdll; do
      printf 'LIBRARY %s.dll\nEXPORTS\n' "$dll" > "$work/$dll.def"
      "$zig" dlltool -d "$work/$dll.def" -l "$work/prefix/lib/$dll.lib" -m "$machine"
    done
    # Zig asks the host's C compiler where libc is first (cc.sh).
    mkdir -p "$work/bin" "$work/libc/include/sys" "$work/libc/lib"
    touch "$work/libc/include/stdlib.h" "$work/libc/include/sys/errno.h"
    cp "$here/cc.sh" "$work/bin/cc"
    chmod +x "$work/bin/cc"
    export AMUX_STUB_LIBC="$work/libc"
    PATH="$work/bin:$PATH"
    set -- "$@" -Dsimd=false --search-prefix "$work/prefix"
    archive=ghostty-vt-static.lib
    ;;
  *)
    archive=libghostty-vt.a
    ;;
esac

(cd "$work/src" && "$zig" build --prefix "$work/install" --system "$deps" -Dtarget="$target" "$@")
cp "$work/install/lib/$archive" "$out"
chmod u+w "$out"

case "$target" in
  *-windows-msvc*)
    # The archive carries Zig's compiler runtime, whose symbols Rust's
    # compiler_builtins defines too. Archives on Linux and macOS resolve the
    # overlap; the MSVC linker reports duplicate symbols instead. Rust's copy
    # serves both.
    member=$("$zig" ar t "$out" | grep '/compiler_rt\.obj$')
    "$zig" ar d "$out" "$member"
    "$zig" ar s "$out"
    ;;
esac

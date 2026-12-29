# Portable Linux release toolchain (flake.nix's
# `packages.x86_64-linux.linux-release`, realized by //:nix-linux-release):
# the pinned Rust, Zig's Clang/LLD driver targeting glibc 2.31 (portable across
# Ubuntu 20.04+, Debian 11+, RHEL 8+ with /lib64/ld-linux-x86-64.so.2 and no
# Nix store runtime paths), and LLVM's binary utilities.
#
# Apart from `packages.actions` so development/test Linux actions keep their
# keys and run directly against Nix's glibc on the worker.
{ pkgs }:
let
  rust = pkgs.rust-bin.fromRustupToolchainFile ../rust-toolchain.toml;
  llvm = pkgs.llvmPackages.llvm;
  zig = pkgs.zig;
  python = pkgs.python3;
  wrapper = target: name: mode: ''
    cat > $out/${name} <<'EOF'
    #!${python}/bin/python3
    import os, shlex, subprocess, sys, tempfile

    def expand(args):
        out = []
        i = 0
        while i < len(args):
            arg = args[i]
            if arg.startswith("@") and os.path.isfile(arg[1:]):
                with open(arg[1:], "r", encoding="utf-8", errors="surrogateescape") as f:
                    out.extend(expand(shlex.split(f.read())))
            elif arg.startswith("--target="):
                # cc-rs passes 4-part Rust triples like --target=x86_64-unknown-linux-gnu,
                # which Zig rejects; this wrapper already pins -target ${target}.
                pass
            elif arg == "-Wl,--fix-cortex-a53-843419":
                # rustc asks every ARM linker to work around a fault of an old
                # processor's, and Zig's knows no such option. What this
                # builds runs on Macs and on servers newer than that.
                pass
            elif arg == "-target" or arg == "--target":
                i += 1
            else:
                out.append(arg)
            i += 1
        return out

    cache = os.path.join(os.environ.get("TMPDIR") or "/tmp", "amux-zig-cache")
    os.environ["ZIG_GLOBAL_CACHE_DIR"] = cache
    os.environ["ZIG_LOCAL_CACHE_DIR"] = cache
    flat = expand(sys.argv[1:])
    cmd = ["${zig}/bin/zig", "${mode}", "-target", "${target}", "-fno-sanitize=undefined"]
    # Pass expanded args directly when small; otherwise write one flat response file
    # (Zig rejects nested @file references, which Buck2 emits).
    if sum(len(a) + 1 for a in flat) < 65536:
        os.execv(cmd[0], cmd + flat)
    fd, rsp = tempfile.mkstemp(prefix="amux-zig-", suffix=".rsp")
    try:
        with os.fdopen(fd, "w", encoding="utf-8", errors="surrogateescape") as f:
            for a in flat:
                f.write(shlex.quote(a) + "\n")
        sys.exit(subprocess.call(cmd + ["@" + rsp]))
    finally:
        try:
            os.unlink(rsp)
        except OSError:
            pass
    EOF
    chmod +x $out/${name}
  '';
in
pkgs.runCommand "amux-linux-release" { } ''
  mkdir -p $out/bin $out/arm64/bin
  for tool in rustc rustdoc clippy-driver; do
    ln -s ${rust}/bin/$tool $out/bin/$tool
  done
  ${wrapper "x86_64-linux-gnu.2.31" "bin/cc" "cc"}
  ${wrapper "x86_64-linux-gnu.2.31" "bin/c++" "c++"}
  ${wrapper "aarch64-linux-gnu.2.31" "arm64/bin/cc" "cc"}
  ${wrapper "aarch64-linux-gnu.2.31" "arm64/bin/c++" "c++"}
  for tool in ar nm objcopy objdump ranlib strip; do
    ln -s ${llvm}/bin/llvm-$tool $out/bin/$tool
  done
''

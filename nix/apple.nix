# What Buck2 compiles for Apple's systems with on a Linux worker (flake.nix's
# `packages.x86_64-linux.apple`, realized by //:nix-apple): the pinned Rust,
# and Clang for the C a few crates carry.
#
# Apple's SDK may only be used on Apple's computers, so none of it is here.
# The C library's headers are the ones Zig ships, which Apple publishes as
# open source. They have no frameworks: nothing compiled here may use one from
# C. What links against the SDK links on a Mac (docs/BUILD.md, "Apple builds").
#
# Apart from `packages.actions`, so that an update here changes only Apple's
# keys.
{ pkgs }:
let
  rust = (pkgs.rust-bin.fromRustupToolchainFile ../rust-toolchain.toml).override {
    targets = [ "aarch64-apple-darwin" "aarch64-apple-ios" "aarch64-apple-ios-sim" ];
  };
  llvm = pkgs.llvmPackages;
  headers = "${pkgs.zig}/lib/zig/libc/include/any-darwin-any";
  # AWS-LC's clock asks for all of CoreServices to read the machine's time,
  # which is in the C library.
  stand-ins = pkgs.writeTextDir "CoreServices/CoreServices.h" "#include <mach/mach_time.h>\n";
  # Drops the SDK a caller names: `cc` in a build script always names one.
  compiler = name: ''
    cat > $out/bin/${name} <<'EOF'
    #!${pkgs.bash}/bin/bash
    given=()
    while [ $# -gt 0 ]; do
      if [ "$1" = -isysroot ]; then shift; else given+=("$1"); fi
      shift
    done
    exec ${llvm.clang-unwrapped}/bin/${if name == "cc" then "clang" else "clang++"} \
      -resource-dir ${llvm.clang-unwrapped.lib}/lib/clang/${pkgs.lib.versions.major llvm.clang-unwrapped.version} \
      -nostdlibinc -isystem ${headers} -isystem ${stand-ins} "''${given[@]}"
    EOF
    chmod +x $out/bin/${name}
  '';
in
pkgs.runCommand "amux-apple" { } ''
  mkdir -p $out/bin
  test -f ${headers}/stdio.h
  for tool in rustc rustdoc clippy-driver; do
    ln -s ${rust}/bin/$tool $out/bin/$tool
  done
  ${compiler "cc"}
  ${compiler "c++"}
  for tool in ar nm objcopy objdump ranlib strip; do
    ln -s ${llvm.llvm}/bin/llvm-$tool $out/bin/$tool
  done
  ln -s ${pkgs.python3}/bin/python3 $out/bin/python3
''

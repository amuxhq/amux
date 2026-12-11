// Under Cargo, links the static libghostty-vt Buck2 builds from the pinned
// release (third-party/ghostty), so both build systems link the same archive
// and only one of them knows how to make it. Buck2 ignores this file: its
// target depends on //third-party/ghostty:ghostty-vt directly.
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../third-party/ghostty");
    println!("cargo:rerun-if-env-changed=AMUX_GHOSTTY_VT_LIB");
    let target = std::env::var("TARGET").expect("cargo sets TARGET");
    let archive = match std::env::var_os("AMUX_GHOSTTY_VT_LIB") {
        Some(path) => PathBuf::from(path),
        None => buck_archive(&target),
    };
    let dir = archive.parent().expect("an archive path has a directory");
    // The archive alone in a directory: rustc prefers a dynamic library of
    // the same name when one sits beside it.
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let name = archive.file_name().expect("an archive path has a name");
    let copy = out.join(name);
    if dir != out {
        std::fs::copy(&archive, &copy).expect("copy libghostty-vt into OUT_DIR");
    }
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=ghostty-vt");
    if target.contains("apple") {
        // Zig's standard library on macOS links libc++ through libSystem only.
        println!("cargo:rustc-link-lib=dylib=c++");
    }
}

fn buck_archive(target: &str) -> PathBuf {
    let platform = match target {
        t if t.contains("apple-darwin") => "macos",
        t if t.contains("linux") => "linux",
        t if t.starts_with("aarch64") && t.contains("windows") => "windows-arm64",
        t if t.contains("windows") => "windows",
        other => panic!("no libghostty-vt build for {other}"),
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(root.join("scripts/buck2"))
        .current_dir(&root)
        .args([
            "build",
            "--target-platforms",
            &format!("root//build/platforms:{platform}-shipping-dev"),
            "//third-party/ghostty:archive",
            "--show-full-simple-output",
        ])
        .output()
        .expect("run scripts/buck2 to build libghostty-vt");
    if !output.status.success() {
        panic!(
            "scripts/buck2 failed to build libghostty-vt for {target}:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let path = String::from_utf8(output.stdout).expect("buck2 prints a UTF-8 path");
    PathBuf::from(path.trim())
}

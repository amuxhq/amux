// The desktop app's icon, application manifest and version information on
// Windows (crates/exe-resource); Buck2 links the same file (build/rust.bzl's
// `windows_resource`).
fn main() {
    exe_resource::build_script("desk-app");
}

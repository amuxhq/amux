//! What a machine is before anything of its person's is on it, on the
//! providers that have no such machine of their own.

/// The image it starts as, by digest.
pub fn image() -> &'static str {
    include_str!("../../../sandbox/image.txt").trim()
}

/// Runs the script `$1` with the file `$2` as its input. The file is gone
/// before the script starts: what it holds is secret.
pub const WITH_INPUT: &str = r#"exec < "$2" && rm -f "$2" && exec sh -c "$1""#;

/// A file for one run's input, in a folder only root reads.
pub fn input_file() -> String {
    format!("/root/.amux-input-{}", uuid::Uuid::new_v4().simple())
}

//! What a machine is before anything of its person's is on it, on the
//! providers that have no such machine of their own.

/// The image it starts as, by digest. Empty until that is published; until
/// then a provider's plain Ubuntu is made the same by [`INSTALL`].
pub fn image() -> Option<&'static str> {
    let image = include_str!("../../../sandbox/image.txt").trim();
    (!image.is_empty()).then_some(image)
}

pub const INSTALL: &str = include_str!("../../../sandbox/install.sh");

/// Runs the script `$1` with the file `$2` as its input. The file is gone
/// before the script starts: what it holds is secret.
pub const WITH_INPUT: &str = r#"exec < "$2" && rm -f "$2" && exec sh -c "$1""#;

/// A file for one run's input, in a folder only root reads.
pub fn input_file() -> String {
    format!("/root/.amux-input-{}", uuid::Uuid::new_v4().simple())
}

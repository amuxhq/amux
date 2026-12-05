pub mod ios_verify;
pub mod markdown_fixtures;

/// The repository's wall-clock bound wrapper (`scripts/bounded`), addressed
/// from this crate so the tools work from any working directory. It defers to
/// `timeout` when one is on the path.
pub fn bounded() -> std::path::PathBuf {
    source_tree::crate_dir!().join("../../scripts/bounded")
}

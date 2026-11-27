//! Where a core that has no checkpoint of its own leaves its window
//! ([`core_ring::Window`]) when it asks for a dump: one JSON file in the
//! installation's reports.

use std::io;
use std::path::{Path, PathBuf};

/// Writes `text` to `<dir>/<stem>-<unix ms>-<id>.json` and returns the path.
pub(crate) fn write(dir: &Path, stem: &str, text: &str) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    let id = uuid::Uuid::new_v4().simple().to_string();
    let path = dir.join(format!("{stem}-{now_ms}-{}.json", &id[..8]));
    std::fs::write(&path, text)?;
    if let Err(error) = crate::install::prune_reports(dir) {
        tracing::warn!(%error, "cannot prune the reports");
    }
    Ok(path)
}

/// Where a relay core running in this build leaves its dumps: files in
/// `dir`, each broken check counted on `analytics`.
pub(crate) fn relay_reports(
    dir: PathBuf,
    analytics: analytics::Analytics,
) -> link_layer::link::relaying::Reports {
    link_layer::link::relaying::Reports {
        analytics,
        build: crate::version(),
        write: Box::new(move |text| write(&dir, "relay", text)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_written_as_a_json_file_named_for_its_core() {
        let dir = tempfile::tempdir().unwrap();
        let file = write(dir.path(), "relay", "{}").unwrap();
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("relay-") && name.ends_with(".json"),
            "{name}"
        );
        assert_eq!(std::fs::read_to_string(file).unwrap(), "{}");
    }
}

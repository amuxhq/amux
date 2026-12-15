//! Opening an attachment in the app the system picks for it.
//!
//! The bytes live with the agent, possibly on another host, so they are
//! written to a fresh private folder under the attachment's own name, whose
//! ending is what the system chooses the app by.

use std::io;
use std::path::{Path, PathBuf};

/// Kinds that only ever show their content. `open` runs a `.command` file
/// and launches a `.app`, and an agent chooses an attachment's name, so
/// anything not listed here is revealed in its folder for the person to
/// decide.
const SHOWN_DIRECTLY: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "heic", "bmp", "tif", "tiff", "pdf", "txt", "md", "log",
    "json", "csv", "tsv", "diff", "patch", "mp4", "m4v", "mov", "webm", "mkv",
];

/// What to do with a saved attachment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    /// Hand it to the app the system picks.
    Open,
    /// Show it in its folder, for files that could run.
    Reveal,
}

pub fn opening(name: &str) -> Opening {
    let shown = Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|extension| SHOWN_DIRECTLY.contains(&extension.as_str()));
    if shown {
        Opening::Open
    } else {
        Opening::Reveal
    }
}

/// Writes the bytes as `name`, a [`ui_format::saved_file_name`], into a new
/// private folder, answering the file's path.
/// The folder outlives this call, since the app reading it starts later;
/// the system clears its temporary folders in time.
pub fn save(name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let folder = tempfile::Builder::new()
        .prefix("amux-attachment-")
        .tempdir()?
        .keep();
    let path = folder.join(name);
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// Saves a file of the chat's, already named as it is saved, and hands it
/// to the system: straight to its app when it only shows its content,
/// otherwise into view in its folder.
pub fn show(name: &str, bytes: &[u8]) -> io::Result<()> {
    let path = save(name, bytes)?;
    match opening(name) {
        Opening::Open => crate::platform::system_open(&path.to_string_lossy()),
        Opening::Reveal => crate::platform::reveal(&path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_videos_and_documents_open_and_anything_that_could_run_is_revealed() {
        assert_eq!(opening("shot.PNG"), Opening::Open);
        assert_eq!(opening("report.pdf"), Opening::Open);
        assert_eq!(opening("demo.mp4"), Opening::Open);
        for name in ["run.command", "Thing.app", "setup.sh", "page.html", "plain"] {
            assert_eq!(opening(name), Opening::Reveal, "{name}");
        }
    }

    #[test]
    fn saving_writes_the_bytes_under_the_name() {
        let path = save("shot.png", b"bytes").unwrap();
        assert_eq!(path.file_name().unwrap(), "shot.png");
        assert_eq!(std::fs::read(&path).unwrap(), b"bytes");
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}

//! Restarting into a newer amux once the person has left the client idle.
//!
//! An update installs the new amux binary in place of the old one and then
//! starts this machine's daemon from it, so a daemon reporting another
//! version than this client's means the binary is new and runs. After
//! [`SelfUpdate::idle`] with no input, the client ends as a quit does,
//! keeping drafts, and its caller starts the new binary open on the same
//! chat. Only the composer's draft is kept across that; anything else half
//! typed (a rename, a filter) is let go, as the person has been away.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// The binary this client was started from, to start again once a newer
/// one has replaced it.
#[derive(Clone, Debug)]
pub struct SelfUpdate {
    binary: PathBuf,
    /// The file at `binary` when this client started: none when it could
    /// not be read, and then the client never restarts.
    started_from: Option<FileId>,
    /// How long without input before the client restarts.
    pub idle: Duration,
}

impl SelfUpdate {
    /// `binary` as it is now, read before anything could replace it.
    pub fn new(binary: PathBuf, idle: Duration) -> SelfUpdate {
        SelfUpdate {
            started_from: FileId::of(&binary),
            binary,
            idle,
        }
    }

    pub fn binary(&self) -> &Path {
        &self.binary
    }

    /// Whether another file now stands at the binary's path. A daemon of
    /// another version alone is not enough: this client may have been
    /// started from a binary no update touches (a development build), and
    /// starting that again would change nothing, every time it fell idle.
    pub fn replaced(&self) -> bool {
        match (self.started_from, FileId::of(&self.binary)) {
            (Some(before), Some(now)) => before != now,
            _ => false,
        }
    }
}

/// Which file a path names, by device and inode: an update renames a new
/// file into place, so the path keeps its name and changes its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileId(u64, u64);

impl FileId {
    fn of(path: &Path) -> Option<FileId> {
        let (device, inode) = crate::platform::file_identity(path)?;
        Some(FileId(device, inode))
    }
}

/// How the client ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// The person quit.
    Quit,
    /// The client fell idle with a newer amux installed: its caller starts
    /// it, open on `chat` (by agent id), or home when none was open.
    Restart { chat: Option<Vec<u8>> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_binary_renamed_over_is_replaced_and_one_left_alone_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("amux");
        std::fs::write(&binary, b"old").unwrap();
        let update = SelfUpdate::new(binary.clone(), Duration::from_secs(1));
        assert!(!update.replaced());
        // Written over in place, as nothing that installs amux does, the file
        // is the same one.
        std::fs::write(&binary, b"old, again").unwrap();
        assert!(!update.replaced());
        let staged = dir.path().join("amux.staged");
        std::fs::write(&staged, b"new").unwrap();
        std::fs::rename(&staged, &binary).unwrap();
        assert!(update.replaced());
    }

    #[test]
    fn a_binary_that_could_not_be_read_at_the_start_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("amux");
        let update = SelfUpdate::new(binary.clone(), Duration::from_secs(1));
        std::fs::write(&binary, b"new").unwrap();
        assert!(!update.replaced());
    }
}

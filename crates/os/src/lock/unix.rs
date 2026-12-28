//! `os::lock` on Unix: std's `flock` over the whole file.

use std::fs::{File, TryLockError};
use std::io;

/// Takes the lock, or `false` when another holds it.
pub(super) fn try_lock(file: &File) -> io::Result<bool> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(TryLockError::WouldBlock) => Ok(false),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

pub(super) fn unlock(file: &File) {
    let _ = file.unlock();
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use crate::lock::FileLock;

    /// It is locked where whoever follows the link finds it, whatever folder
    /// this process is in.
    #[test]
    fn a_relative_link_is_followed_from_its_own_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lock");
        crate::fs::create_symlink(Path::new("held/lock"), &path).unwrap();
        let _lock = FileLock::try_acquire(&path).unwrap().expect("free");
        assert!(FileLock::held(&dir.path().join("held/lock")).unwrap());
        assert!(FileLock::held(&path).unwrap());
    }
}

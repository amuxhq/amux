//! Taking a person's things off a disk that is to be kept for later
//! sandboxes: no agent ever ran on it, so nothing of theirs is there but what
//! amux put.
//!
//! The daemon has stopped for good by now: all this has to go on is what the
//! sandbox was told, which is moved aside first, so that a machine that stops
//! halfway is no sandbox any more and is cleaned on from there.

use std::io::{Error, ErrorKind};
use std::path::Path;

use crate::checkout::{checkout, work_folder};
use crate::disk::{blank_machine_id, places};
use crate::scripts::IS_SET_UP;
use crate::told::{self, SANDBOX};
use crate::{files, sign_ins};

/// What the sandbox was told, in the root, while it is taken off the disk.
const CLEANING: &str = "cleaning";
/// Written last: the disk has nothing on it of who set it up.
const CLEANED: &str = "cleaned";

/// Whether the disk at `root` is being cleaned, and is no sandbox's to be.
pub fn is_cleaning(root: &Path) -> bool {
    root.join(CLEANING).exists()
}

/// Has the sandbox at `root` be none any more, before its daemon stops.
pub fn begin(root: &Path) -> std::io::Result<()> {
    if is_cleaning(root) || root.join(CLEANED).exists() {
        return Ok(());
    }
    match std::fs::rename(root.join(SANDBOX), root.join(CLEANING)) {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            Err(Error::other("no sandbox was made on this machine"))
        }
        moved => moved,
    }
}

/// Takes everything off the disk that amux put there of a person's.
pub fn clean(root: &Path) -> std::io::Result<()> {
    let kept = root.join(CLEANING);
    // An earlier try may have been cut off just before it removed that, which
    // has all that the sandbox was told.
    if !root.join(CLEANED).exists() {
        let config = told::read(&std::fs::read(&kept)?)?;
        let repository = config.repository.unwrap_or_default();
        let folder = checkout(&work_folder(), &repository).map_err(Error::other)?;
        let places = places(root);
        files::apply(&places, &[], &repository.address, &folder, false)?;
        sign_ins::apply(&places, &[])?;
        forget_but(root, &["bin", IS_SET_UP, CLEANING])?;
        blank_machine_id()?;
        os::fs::write_durably(&root.join(CLEANED), b"")?;
    }
    remove(&kept)
}

/// The disk at `root` is a new sandbox's, and has to be cleaned again before
/// it may be kept for others.
pub fn is_used(root: &Path) -> std::io::Result<()> {
    remove(&root.join(CLEANED))
}

/// Clears `root` of everything not in `keep`.
fn forget_but(root: &Path, keep: &[&str]) -> std::io::Result<()> {
    for entry in std::fs::read_dir(root)? {
        let entry = entry?;
        if keep.iter().any(|kept| entry.file_name() == *kept) {
            continue;
        }
        match entry.file_type()?.is_dir() {
            true => std::fs::remove_dir_all(entry.path())?,
            false => std::fs::remove_file(entry.path())?,
        }
    }
    Ok(())
}

fn remove(file: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_cut_off_at_its_end_leaves_nothing_of_what_the_sandbox_was_told() {
        let root = tempfile::tempdir().unwrap();
        for left in [CLEANING, CLEANED] {
            std::fs::write(root.path().join(left), "").unwrap();
        }
        for _ in 0..2 {
            clean(root.path()).unwrap();
            assert!(!is_cleaning(root.path()));
        }
    }
}

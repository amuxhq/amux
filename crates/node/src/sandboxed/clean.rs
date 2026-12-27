//! Taking a person's things off a disk that is to be kept for later
//! sandboxes.
//!
//! The daemon has stopped for good by now: all this has to go on is what the
//! sandbox was told, which is moved aside first, so that a machine that stops
//! halfway is no sandbox any more and is cleaned on from there.

use std::path::Path;

use prost::Message as _;
use sandbox_guest::disk::{Secret, search};
use sandbox_guest::{files, sign_ins};
use wire::SandboxConfig;

use super::setup::{DEFAULT_BRANCH, IS_SET_UP, secrets, was_left};
use super::work::{checkout, work_folder};
use super::{SANDBOX, blank_machine_id, disk, forget_but, places};
use crate::HostId;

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
    let mut config = super::kept(root)?
        .ok_or_else(|| std::io::Error::other("no sandbox was made on this machine"))?;
    if let Ok(id) = HostId::from_slice(&config.sandbox_id) {
        let key = link_layer::identity::device_key_path(&crate::profiles::profile_dir(root, id));
        config.identity = std::fs::read(key)?;
    }
    // From here on Git is asked for none of it, and what was put where is not
    // known any more: every file still among these is looked for.
    if let Some(repository) = &config.repository {
        let folder = checkout(&work_folder(), repository).map_err(std::io::Error::other)?;
        let of_its_own = files::file_name(&repository.address, "");
        config.values.retain(|value| {
            let path = value.name.strip_prefix(&of_its_own);
            !path.is_some_and(|path| was_left(root, &folder, path))
        });
    }
    os::fs::write_durably(&root.join(CLEANING), &config.encode_to_vec())?;
    std::fs::remove_file(root.join(SANDBOX))
}

/// Takes everything off the disk that amux put there of a person's, and
/// looks through all of it for what their repository's setup wrote of that
/// somewhere else. Answers where that is, in words; the disk may be kept
/// only when it is nowhere.
pub fn clean(root: &Path) -> std::io::Result<Vec<String>> {
    if root.join(CLEANED).exists() {
        // An earlier try may have been cut off just before it removed this,
        // which has all that the sandbox was told.
        return match std::fs::remove_file(root.join(CLEANING)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(Vec::new()),
        };
    }
    let kept = root.join(CLEANING).canonicalize()?;
    let config = SandboxConfig::decode(&*std::fs::read(&kept)?).map_err(std::io::Error::other)?;
    let repository = config.repository.clone().unwrap_or_default();
    let folder = checkout(&work_folder(), &repository).map_err(std::io::Error::other)?;
    // Setting up may have committed one, which is nobody's to read for that.
    let mut secrets = secrets(&config, &folder, DEFAULT_BRANCH, |_| false);
    secrets.push(Secret {
        name: "the sandbox's own key".into(),
        value: config.identity.clone(),
    });

    let places = places(root);
    files::apply(&places, &[], &repository.address, &folder)?;
    sign_ins::apply(&places, &[])?;
    forget_but(root, &["bin", IS_SET_UP, CLEANING])?;
    blank_machine_id()?;

    let found = search(&disk(), &secrets, std::slice::from_ref(&kept))?;
    if found.is_empty() {
        os::fs::write_durably(&root.join(CLEANED), b"")?;
        std::fs::remove_file(kept)?;
    }
    let told = found.into_iter();
    Ok(told
        .map(|found| format!("{} is in {}", found.name, found.at.display()))
        .collect())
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
            assert_eq!(clean(root.path()).unwrap(), Vec::<String>::new());
            assert!(!is_cleaning(root.path()));
        }
    }
}

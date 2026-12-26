//! Putting a repository's `.env` files where its programs look.
//!
//! The agent works in the same folder and may change one. So each is put
//! there when what its person keeps changes, and not again after every wake,
//! which would undo the agent's work. What was put, by hash, is kept in the
//! daemon's private folder.

use std::collections::BTreeMap;
use std::io;
use std::path::{Component, Path, PathBuf};

use prost::Message as _;
use sha2::{Digest as _, Sha256};
use wire::{SharedFile, SharedValue};

use crate::sign_ins::Places;

fn record(places: &Places) -> PathBuf {
    places.private.join("files")
}

/// Where a repository's files are in the list its person's devices share.
pub const FILE: &str = "file/";

/// The name `path`, in the repository at `repository`, is kept under. The
/// `//` is where the repository ends: `host/a/b` and `host/a/b/c` may both be
/// one, and neither gets the other's files.
pub fn file_name(repository: &str, path: &str) -> String {
    format!("{FILE}{repository}//{path}")
}

/// The paths `values` holds files for in `repository`, each inside it.
pub fn file_paths<'a>(
    values: &'a [SharedValue],
    repository: &str,
) -> impl Iterator<Item = &'a str> + use<'a> {
    let prefix = file_name(repository, "");
    values
        .iter()
        .filter(|value| value.value.is_some())
        .filter_map(move |value| value.name.strip_prefix(&prefix))
        .filter(|path| {
            let inside = |part| matches!(part, Component::Normal(_));
            Path::new(path).components().all(inside)
        })
}

/// Puts in `project`, the checkout of `repository`, the files `values` holds
/// for it, where they changed, and takes away those it no longer does. With
/// no values, none that was put is left. One that `is_tracked` says the
/// branch has in Git is the branch's: over it, a person's own values would go
/// out with the next commit.
pub fn apply(
    places: &Places,
    values: &[SharedValue],
    repository: &str,
    project: &Path,
    is_tracked: impl Fn(&str) -> bool,
) -> io::Result<()> {
    let record = record(places);
    let put: BTreeMap<String, String> = match std::fs::read(&record) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
        Err(error) => return Err(error),
    };
    let prefix = file_name(repository, "");
    let mut now = BTreeMap::new();
    for value in values {
        let (Some(path), Some(file)) = (value.name.strip_prefix(&prefix), value.value.as_deref())
        else {
            continue;
        };
        let inside = |part| matches!(part, Component::Normal(_));
        if !Path::new(path).components().all(inside) || is_tracked(path) {
            continue;
        }
        let contents = SharedFile::decode(file).map_err(io::Error::other)?.contents;
        let hash: String = Sha256::digest(&contents)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if put.get(path) != Some(&hash) {
            let at = project.join(path);
            if let Some(dir) = at.parent() {
                std::fs::create_dir_all(dir)?;
            }
            os::fs::write_durably(&at, &contents)?;
        }
        now.insert(path.to_owned(), hash);
    }
    let gone = |path: &&String| !now.contains_key(*path) && !is_tracked(path);
    for path in put.keys().filter(gone) {
        match std::fs::remove_file(project.join(path)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    os::fs::create_private_dir(&places.private)?;
    let now = serde_json::to_vec(&now).map_err(io::Error::other)?;
    os::fs::write_durably(&record, &now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wake_keeps_an_agents_change_and_a_new_value_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let places = Places {
            home: dir.path().join("home"),
            private: dir.path().join("private"),
            git_settings: dir.path().join("gitconfig"),
        };
        let project = dir.path().join("shop");
        std::fs::create_dir_all(&project).unwrap();
        let file = |path: &str, text: &str| SharedValue {
            name: format!("file/github.com/acme/shop//{path}"),
            stamp: None,
            value: Some(
                SharedFile {
                    contents: text.as_bytes().to_vec(),
                }
                .encode_to_vec(),
            ),
        };
        let apply = |values: &[SharedValue]| {
            let is_tracked = |path: &str| path == "committed/.env";
            apply(
                &places,
                values,
                "github.com/acme/shop",
                &project,
                is_tracked,
            )
            .unwrap();
        };
        let read = |path: &str| std::fs::read_to_string(project.join(path)).ok();

        let first = [file("web/.env", "A=1"), file("../out", "A=1")];
        apply(&first);
        assert_eq!(read("web/.env").as_deref(), Some("A=1"));
        assert!(!dir.path().join("out").exists());
        std::fs::write(project.join("web/.env"), "A=agent").unwrap();
        apply(&first);
        assert_eq!(read("web/.env").as_deref(), Some("A=agent"));
        apply(&[file("web/.env", "A=2")]);
        assert_eq!(read("web/.env").as_deref(), Some("A=2"));
        std::fs::write(project.join(".env"), "its own").unwrap();
        std::fs::create_dir(project.join("committed")).unwrap();
        std::fs::write(project.join("committed/.env"), "the branch's").unwrap();
        apply(&[file("committed/.env", "KEY=a person's")]);
        assert_eq!(read("committed/.env").as_deref(), Some("the branch's"));
        apply(&[]);
        assert_eq!(read("committed/.env").as_deref(), Some("the branch's"));
        assert_eq!(read("web/.env"), None);
        assert_eq!(read(".env").as_deref(), Some("its own"));
    }
}

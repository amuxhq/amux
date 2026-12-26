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
use wire::{SharedEnvFile, SharedValue};

use crate::sign_ins::Places;

fn record(places: &Places) -> PathBuf {
    places.private.join("env-files")
}

/// The paths `values` holds files for in `repository`, each inside it.
pub fn env_paths<'a>(
    values: &'a [SharedValue],
    repository: &str,
) -> impl Iterator<Item = &'a str> + use<'a> {
    let prefix = format!("env/{repository}/");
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
/// no values, none that was put is left.
pub fn apply(
    places: &Places,
    values: &[SharedValue],
    repository: &str,
    project: &Path,
) -> io::Result<()> {
    let record = record(places);
    let put: BTreeMap<String, String> = match std::fs::read(&record) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
        Err(error) => return Err(error),
    };
    let prefix = format!("env/{repository}/");
    let mut now = BTreeMap::new();
    for value in values {
        let (Some(path), Some(file)) = (value.name.strip_prefix(&prefix), value.value.as_deref())
        else {
            continue;
        };
        let inside = |part| matches!(part, Component::Normal(_));
        if !Path::new(path).components().all(inside) {
            continue;
        }
        let contents = SharedEnvFile::decode(file)
            .map_err(io::Error::other)?
            .contents;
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
    for path in put.keys().filter(|path| !now.contains_key(*path)) {
        match std::fs::remove_file(project.join(path)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    os::fs::create_private_dir(&places.private)?;
    let now = serde_json::to_vec(&now).map_err(io::Error::other)?;
    os::fs::write_durably(&record, &now)
}

/// Has the next [`apply`] put every file there as its person has it, whatever
/// became of it here.
pub fn forget(places: &Places) -> io::Result<()> {
    match std::fs::remove_file(record(places)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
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
            name: format!("env/github.com/acme/shop/{path}"),
            stamp: None,
            value: Some(
                SharedEnvFile {
                    contents: text.as_bytes().to_vec(),
                }
                .encode_to_vec(),
            ),
        };
        let apply = |values: &[SharedValue]| {
            apply(&places, values, "github.com/acme/shop", &project).unwrap();
        };
        let read = |path: &str| std::fs::read_to_string(project.join(path)).ok();

        let first = [file("web/.env", "A=1"), file("../out", "A=1")];
        apply(&first);
        assert_eq!(read("web/.env").as_deref(), Some("A=1"));
        assert!(!dir.path().join("out").exists());
        std::fs::write(project.join("web/.env"), "A=agent").unwrap();
        apply(&first);
        assert_eq!(read("web/.env").as_deref(), Some("A=agent"));
        forget(&places).unwrap();
        apply(&first);
        assert_eq!(read("web/.env").as_deref(), Some("A=1"));
        apply(&[file("web/.env", "A=2")]);
        assert_eq!(read("web/.env").as_deref(), Some("A=2"));
        std::fs::write(project.join(".env"), "its own").unwrap();
        apply(&[]);
        assert_eq!(read("web/.env"), None);
        assert_eq!(read(".env").as_deref(), Some("its own"));
    }
}

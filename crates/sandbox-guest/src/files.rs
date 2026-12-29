//! Putting a repository's `.env` files where its programs look.
//!
//! The agent works in the same folder and may change one. So each is put
//! there when what its person keeps changes, and not again after every wake,
//! which would undo the agent's work. What was put, by hash, is kept in the
//! daemon's private folder.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use prost::Message as _;
use sha2::{Digest as _, Sha256};
use wire::{SharedFile, SharedValue};

use crate::scripts;
use crate::sign_ins::Places;

fn record(places: &Places) -> PathBuf {
    places.private.join("files")
}

/// Where a repository's files are in the list its person's devices share.
pub const FILE: &str = "file/";

/// Where what a person tells every agent is.
pub const INSTRUCTIONS: &str = "instructions";
/// Where each file of a person's skills is, by the skill's name, `//` and its
/// path inside it.
pub const SKILL: &str = "skill/";

/// The name `path`, in the repository at `repository`, is kept under. The
/// `//` is where the repository ends: `host/a/b` and `host/a/b/c` may both be
/// one, and neither gets the other's files.
pub fn file_name(repository: &str, path: &str) -> String {
    format!("{FILE}{repository}//{path}")
}

/// What was put in the checkout, each with the hash of what it had, or none
/// for one that Git has since.
fn put(places: &Places) -> io::Result<BTreeMap<String, String>> {
    match std::fs::read(record(places)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(error),
    }
}

/// Whether `path` names a file inside a repository or a skill, in the one way
/// it is written, so that no file has two names. Git's own are none of them: a
/// hook there runs with the next commit.
pub fn is_inside(path: &str) -> bool {
    let is_name =
        |part: &str| !matches!(part, "" | "." | "..") && !part.eq_ignore_ascii_case(".git");
    !path.contains('\\') && path.split('/').all(is_name)
}

/// Whether the file at `path` was put in the checkout, and may still be there
/// or have been copied from there.
pub fn was_put(places: &Places, path: &str) -> io::Result<bool> {
    Ok(put(places)?.contains_key(path))
}

/// Puts in `project`, the checkout of `repository`, the files `values` holds
/// for it, where they changed, and takes away those it no longer does. With
/// no values, none that was put is left. Answers those that are the branch's,
/// which are left as it has them: over one, a person's own values would go
/// out with the next commit.
pub fn apply(
    places: &Places,
    values: &[SharedValue],
    repository: &str,
    project: &Path,
) -> io::Result<Vec<String>> {
    let put = put(places)?;
    let prefix = file_name(repository, "");
    let mut now = BTreeMap::new();
    let mut left = Vec::new();
    for value in values {
        let (Some(path), Some(file)) = (value.name.strip_prefix(&prefix), value.value.as_deref())
        else {
            continue;
        };
        if !is_inside(path) {
            continue;
        }
        if scripts::is_the_branchs(project, path)? {
            // Git may have it only since it was put here. What it had is not
            // to be forgotten, and it is put again once Git has it no more.
            if put.contains_key(path) {
                now.insert(path.to_owned(), String::new());
            }
            left.push(path.to_owned());
            continue;
        }
        let file = SharedFile::decode(file).map_err(io::Error::other)?;
        let mut hash: String = Sha256::digest(&file.contents)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if file.executable {
            hash.push_str(" may be run");
        }
        if put.get(path) != Some(&hash) {
            scripts::keep_out(project, path)?;
            let at = project.join(path);
            if let Some(dir) = at.parent() {
                std::fs::create_dir_all(dir)?;
            }
            os::fs::write_durably(&at, &file.contents)?;
            if file.executable {
                os::fs::make_executable(&at)?;
            }
        }
        now.insert(path.to_owned(), hash);
    }
    for path in put.keys().filter(|path| !now.contains_key(*path)) {
        if scripts::is_the_branchs(project, path)? {
            continue;
        }
        match std::fs::remove_file(project.join(path)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    os::fs::create_private_dir(&places.private)?;
    let now = serde_json::to_vec(&now).map_err(io::Error::other)?;
    os::fs::write_durably(&record(places), &now)?;
    Ok(left)
}

#[cfg(all(test, unix))] // out of scope on Windows: holding sandboxes
mod tests {
    use super::*;
    use crate::scripts::tests::{commit, repository};

    const SHOP: &str = "github.com/acme/shop";

    struct Shop {
        dir: tempfile::TempDir,
        places: Places,
        project: PathBuf,
    }

    impl Shop {
        fn new(files: &[(&str, &str)]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let places = Places {
                home: dir.path().join("home"),
                private: dir.path().join("private"),
                git_settings: dir.path().join("gitconfig"),
            };
            let project = dir.path().join("shop");
            std::fs::create_dir_all(&project).unwrap();
            repository(&project, files);
            Self {
                dir,
                places,
                project,
            }
        }

        fn apply(&self, values: &[SharedValue]) -> Vec<String> {
            apply(&self.places, values, SHOP, &self.project).unwrap()
        }

        fn read(&self, path: &str) -> Option<String> {
            std::fs::read_to_string(self.project.join(path)).ok()
        }

        fn git(&self, args: &[&str]) -> String {
            let mut git = std::process::Command::new("git");
            let ran = git.args(args).current_dir(&self.project).output().unwrap();
            assert!(ran.status.success(), "git {args:?}: {ran:?}");
            String::from_utf8(ran.stdout).unwrap()
        }
    }

    fn file(path: &str, text: &str) -> SharedValue {
        value(
            path,
            SharedFile {
                contents: text.as_bytes().to_vec(),
                ..SharedFile::default()
            },
        )
    }

    fn value(path: &str, file: SharedFile) -> SharedValue {
        SharedValue {
            name: file_name(SHOP, path),
            stamp: None,
            value: Some(file.encode_to_vec()),
        }
    }

    /// One turned into a script, with nothing else of it changed.
    #[test]
    fn a_script_can_be_run() {
        let shop = Shop::new(&[("README.md", "Shop")]);
        let runs = |executable| {
            let contents = b"#!/bin/sh".to_vec();
            let file = SharedFile {
                contents,
                executable,
                ..SharedFile::default()
            };
            shop.apply(&[value("bin/check", file)]);
            let at = shop.project.join("bin/check").metadata().unwrap();
            os::fs::has_execute_bit(&at)
        };
        assert_eq!([runs(false), runs(true), runs(false)], [false, true, false]);
    }

    #[test]
    fn a_wake_keeps_an_agents_change_and_a_new_value_replaces_it() {
        let shop = Shop::new(&[("committed/.env", "the branch's")]);
        let first = [file("web/.env", "A=1"), file("../out", "A=1")];
        shop.apply(&first);
        assert_eq!(shop.read("web/.env").as_deref(), Some("A=1"));
        assert!(!shop.dir.path().join("out").exists());
        assert_eq!(shop.git(&["status", "--porcelain"]), "");
        std::fs::write(shop.project.join("web/.env"), "A=agent").unwrap();
        shop.apply(&first);
        assert_eq!(shop.read("web/.env").as_deref(), Some("A=agent"));
        shop.apply(&[file("web/.env", "A=2")]);
        assert_eq!(shop.read("web/.env").as_deref(), Some("A=2"));
        std::fs::write(shop.project.join(".env"), "its own").unwrap();
        let left = shop.apply(&[file("committed/.env", "KEY=a person's")]);
        assert_eq!(left, ["committed/.env"]);
        let theirs = Some("the branch's");
        assert_eq!(shop.read("committed/.env").as_deref(), theirs);
        shop.apply(&[]);
        assert_eq!(shop.read("committed/.env").as_deref(), theirs);
        assert_eq!(shop.read("web/.env"), None);
        assert_eq!(shop.read(".env").as_deref(), Some("its own"));
    }

    /// A folder that is a link on this branch leads to files Git has: what a
    /// person shared goes in none of them, and none of them is taken away.
    #[test]
    fn a_link_on_the_way_leads_to_no_file_of_the_branch() {
        let shop = Shop::new(&[("settings/key.json", "the branch's")]);
        let shared = [file("config/key.json", "a person's")];
        assert_eq!(shop.apply(&shared), Vec::<String>::new());
        assert_eq!(shop.read("config/key.json").as_deref(), Some("a person's"));

        std::fs::remove_dir_all(shop.project.join("config")).unwrap();
        std::os::unix::fs::symlink("settings", shop.project.join("config")).unwrap();
        commit(&shop.project);
        let theirs = Some("the branch's");
        for changed in [&[file("config/key.json", "another")][..], &[]] {
            shop.apply(changed);
            assert_eq!(shop.read("settings/key.json").as_deref(), theirs);
            assert_eq!(shop.git(&["status", "--porcelain"]), "");
        }
    }

    /// One Git would offer whatever it is told is not written at all.
    #[test]
    fn a_file_git_cannot_be_kept_from_is_not_put() {
        let shop = Shop::new(&[(".gitignore", "!keys.json\n")]);
        let shared = [file("keys.json", "a person's")];
        apply(&shop.places, &shared, SHOP, &shop.project).unwrap_err();
        assert_eq!(shop.read("keys.json"), None);
    }

    /// What was put is remembered though Git has it since, and is put again
    /// once it has it no more.
    #[test]
    fn a_file_git_has_only_since_it_was_put_is_not_forgotten() {
        let shop = Shop::new(&[("shop.js", "1"), ("theirs", "the branch's")]);
        let shared = [file("key", "a person's"), file("theirs", "a person's")];
        shop.apply(&shared);
        shop.git(&["add", "--force", "key"]);
        assert_eq!(shop.apply(&shared), ["key", "theirs"]);
        assert!(was_put(&shop.places, "key").unwrap());
        assert!(!was_put(&shop.places, "theirs").unwrap());
        shop.git(&["rm", "--quiet", "--force", "key"]);
        assert_eq!(shop.apply(&shared), ["theirs"]);
        assert_eq!(shop.read("key").as_deref(), Some("a person's"));
    }
}

//! A repository's `.env` files: found in this computer's checkout of it,
//! offered to its person, and those they pick kept for its sandboxes.
//!
//! Only names are offered. What is in a file is read when its person has
//! picked it.

use std::path::{Component, Path, PathBuf};

use prost::Message as _;
use sandbox_guest::files::file_name;
use shared_values::List;
use wire::{ErrorCode, FindFilesResponse, FoundFile, SharedFile};

use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;

/// The most offered: a repository with more is asking for something else.
const MOST: usize = 50;

/// Names that hold no values: they are in Git already, or belong there.
const TEMPLATES: [&str; 5] = ["example", "sample", "template", "tpl", "dist"];

/// Whether `path` is a `.env` file worth offering, and whether it is picked
/// until its person says otherwise. One for production is not: an agent
/// reads all its sandbox holds, and a mistake there reaches real people.
fn offered(path: &str) -> Option<bool> {
    let name = path.rsplit('/').next()?;
    let kinds = match name.strip_prefix(".env")? {
        "" => "",
        kinds => kinds.strip_prefix('.')?,
    };
    let is = |names: &[&str]| kinds.split('.').any(|kind| names.contains(&kind));
    (!is(&TEMPLATES)).then(|| !is(&["production", "prod"]))
}

/// The paths of the `.env` files kept for the repository at `repository`.
pub fn file_paths(list: &List, repository: &str) -> Vec<String> {
    list.under(&file_name(repository, ""))
        .map(|(path, ..)| path.to_owned())
        .collect()
}

/// `path` when it names a file inside a repository.
fn inside(path: &str) -> Result<&str, wire::Error> {
    let plain = !path.is_empty()
        && !path.contains('\\')
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)));
    plain.then_some(path).ok_or_else(|| {
        wire_error(
            ErrorCode::InvalidArgument,
            "a .env file is named by its path inside the repository",
        )
    })
}

/// The `.env` files under `root` that Git does not have. Looks into no
/// folder Git ignores: those are full of other people's packages.
fn find(root: &Path) -> Vec<FoundFile> {
    let listed = |args: &[&str]| {
        let mut git = std::process::Command::new(git_facts::program());
        git.arg("-C").arg(root).args(["ls-files", "-z", "--others"]);
        let output = git.args(args).stdin(std::process::Stdio::null()).output();
        let output = output.map(|output| output.stdout).unwrap_or_default();
        String::from_utf8_lossy(&output).into_owned()
    };
    let ignored = listed(&["--ignored", "--exclude-standard", "--directory"]);
    let untracked = listed(&["--exclude-standard"]);
    let mut found: Vec<FoundFile> = [ignored, untracked]
        .iter()
        .flat_map(|paths| paths.split_terminator('\0'))
        .filter_map(|path| Some((path, offered(path)?)))
        .filter(|(path, _)| root.join(path).is_file())
        .map(|(path, picked)| FoundFile {
            path: path.to_owned(),
            picked,
        })
        .collect();
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found.dedup();
    found.truncate(MOST);
    found
}

/// Refuses a repository no file can be kept for: `//` in a name is where the
/// repository ends, so one with it in its own address would be taken for a
/// shorter one's.
fn can_keep_for(repository: &str) -> Result<(), wire::Error> {
    let said = match repository {
        "" => "of which repository",
        address if address.contains("//") => {
            "a repository with // in its address can’t be shared for"
        }
        _ => return Ok(()),
    };
    Err(wire_error(ErrorCode::InvalidArgument, said))
}

impl ProfileRuntime {
    /// The checkout of `repository` here that was used last.
    pub(crate) fn checkout_of(&self, repository: &str) -> Option<PathBuf> {
        let folders = self.folders();
        let of = folders.iter().filter_map(|folder| {
            let checkout = folder.checkout.as_ref()?;
            let root = checkout.main.as_ref().unwrap_or(&checkout.root);
            (checkout.remote.as_deref() == Some(repository)).then_some((folder.last_used_ms, root))
        });
        of.max_by_key(|(used, _)| *used)
            .map(|(_, root)| PathBuf::from(root))
    }

    /// What this computer's checkout of `repository` has that its sandboxes
    /// could start with; nothing where it has no checkout.
    pub(crate) async fn find_files(
        &self,
        repository: &str,
    ) -> Result<FindFilesResponse, wire::Error> {
        can_keep_for(repository)?;
        let Some(root) = self.checkout_of(repository) else {
            return Ok(FindFilesResponse::default());
        };
        let found = os::task::aside(move || FindFilesResponse {
            files: find(&root),
            has_script: root.join(".agents/setup").is_file(),
        });
        Ok(found.await.unwrap_or_default())
    }

    /// Keeps `paths` of this computer's checkout for the sandboxes of
    /// `repository`: all of them, or none when one cannot be.
    pub(crate) async fn share_files(
        &self,
        repository: &str,
        paths: Vec<String>,
    ) -> Result<(), wire::Error> {
        can_keep_for(repository)?;
        let root = self.checkout_of(repository).ok_or_else(|| {
            wire_error(
                ErrorCode::FailedPrecondition,
                "this device has no checkout of that repository",
            )
        })?;
        for path in &paths {
            inside(path)?;
        }
        let read = os::task::aside(move || {
            let read = |path: String| match std::fs::read(root.join(&path)) {
                Ok(contents) => {
                    let file = SharedFile { contents };
                    match file.encoded_len() <= shared_values::MAX_VALUE {
                        true => Ok((path, file.contents)),
                        false => Err(wire_error(
                            ErrorCode::InvalidArgument,
                            format!("{path} is too large to share"),
                        )),
                    }
                }
                Err(error) => Err(wire_error(ErrorCode::NotFound, format!("{path}: {error}"))),
            };
            paths.into_iter().map(read).collect::<Result<Vec<_>, _>>()
        });
        let read = read
            .await
            .map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))??;
        for (path, contents) in read {
            self.set_file(repository, &path, Some(contents))?;
        }
        Ok(())
    }

    /// Keeps `contents` as the file at `path` for the sandboxes of
    /// `repository`, or keeps none.
    pub(crate) fn set_file(
        &self,
        repository: &str,
        path: &str,
        contents: Option<Vec<u8>>,
    ) -> Result<(), wire::Error> {
        can_keep_for(repository)?;
        let name = file_name(repository, inside(path)?);
        let kept = match contents {
            Some(contents) => self
                .shared()
                .set(&name, SharedFile { contents }.encode_to_vec()),
            None => self.shared().delete(&name),
        };
        kept.map(|_| ()).map_err(|error| error.to_wire())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_is_left_out_and_templates_are_not_offered() {
        for (path, expected) in [
            (".env", Some(true)),
            ("apps/web/.env.local", Some(true)),
            (".env.development.local", Some(true)),
            (".env.production", Some(false)),
            ("api/.env.prod.local", Some(false)),
            (".env.example", None),
            (".env.local.sample", None),
            (".envrc", None),
            ("env", None),
            (".environment", None),
        ] {
            assert_eq!(offered(path), expected, "{path}");
        }
        for path in ["", "/etc/passwd", "../.env", "a/../../.env", "a\\.env"] {
            assert!(inside(path).is_err(), "{path}");
        }
    }
}

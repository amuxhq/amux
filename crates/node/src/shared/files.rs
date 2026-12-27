//! The files a repository needs and Git does not have: found in this
//! computer's checkout of it, offered to its person, and those they pick kept
//! for its sandboxes.
//!
//! Only names are offered. What is in a file is read when its person has
//! picked it.

use std::path::{Component, Path, PathBuf};

use prost::Message as _;
use sandbox_guest::files::file_name;
use sandbox_guest::scripts::{asked_for, is_tracked, submodule_of};
use shared_values::List;
use wire::{ErrorCode, FindFilesResponse, FoundFile, SharedFile};

use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;

/// The most offered: a repository with more is asking for something else.
const MOST: usize = 50;

/// The files offered, in any folder of a checkout, and why one starts
/// unpicked. An agent reads all its sandbox holds, and a mistake with what
/// opens production reaches real people. `.env.local` and `.env.test.local`
/// are kinds of `.env`, and so for each name.
const OFFERED: [(&str, &str); 3] = [
    (".env", ""),
    (".dev.vars", ""),
    ("config/master.key", "Can open production credentials"),
];

/// Kinds that hold no values: they are in Git already, or belong there.
const TEMPLATES: [&str; 5] = ["example", "sample", "template", "tpl", "dist"];
const PRODUCTION: [&str; 2] = ["production", "prod"];
const LOOKS_LIKE_PRODUCTION: &str = "Looks like production";

/// Whether the file at `path` is worth offering, and why it starts unpicked.
fn offered(path: &str) -> Option<&'static str> {
    OFFERED.into_iter().find_map(|(name, because)| {
        let (folders, kinds) = path.rsplit_once(name)?;
        let named = folders.is_empty() || folders.ends_with('/');
        let kinds = match kinds {
            "" => "",
            kinds => kinds.strip_prefix('.').filter(|it| !it.contains('/'))?,
        };
        let is = |names: &[&str]| kinds.split('.').any(|kind| names.contains(&kind));
        (named && !is(&TEMPLATES)).then(|| match is(&PRODUCTION) {
            true => LOOKS_LIKE_PRODUCTION,
            false => because,
        })
    })
}

/// The paths of the files kept for the repository at `repository`.
pub fn file_paths(list: &List, repository: &str) -> Vec<String> {
    list.under(&file_name(repository, ""))
        .map(|(path, ..)| path.to_owned())
        .collect()
}

/// `path` when it names a file inside a repository that is not Git's own.
fn inside(path: &str) -> Result<&str, wire::Error> {
    let plain = !path.is_empty()
        && !path.contains('\\')
        && Path::new(path).components().all(
            |part| matches!(part, Component::Normal(name) if !name.eq_ignore_ascii_case(".git")),
        );
    plain.then_some(path).ok_or_else(|| {
        wire_error(
            ErrorCode::InvalidArgument,
            "a file is named by its path inside the repository",
        )
    })
}

/// Why the file at `path` of the checkout at `root` is none to share. One a
/// sandbox could not use would hold up every sandbox of the repository, on
/// whichever device starts it.
fn refuses(root: &Path, path: &str) -> std::io::Result<Option<String>> {
    if is_tracked(root, path)? {
        let said = format!("Git has {path}, so sandboxes have it already");
        return Ok(Some(said));
    }
    if let Some(submodule) = submodule_of(root, path)? {
        return Ok(Some(format!(
            "{path} is in the submodule {submodule}, and sandboxes don't fetch submodules"
        )));
    }
    let asked = asked_for(root, path)?;
    Ok(asked.map(|(line, from)| {
        format!(
            "Git takes {path}, because {from} says `{line}`. An agent's next commit would \
             publish it"
        )
    }))
}

/// What is in the file at `path` of the checkout at `root`, when it may be
/// shared.
fn read(root: &Path, path: &str) -> Result<Vec<u8>, wire::Error> {
    let refused = refuses(root, path);
    let refused = refused.map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))?;
    if let Some(said) = refused {
        return Err(wire_error(ErrorCode::FailedPrecondition, said));
    }
    let contents = std::fs::read(root.join(path))
        .map_err(|error| wire_error(ErrorCode::NotFound, format!("{path}: {error}")))?;
    let file = SharedFile { contents };
    if file.encoded_len() > shared_values::MAX_VALUE {
        let said = format!("{path} is too large to share: 64 KB is the most");
        return Err(wire_error(ErrorCode::InvalidArgument, said));
    }
    Ok(file.contents)
}

/// The file a person picked at `path`, which may be anywhere on this
/// computer, as one of the checkout at `root`.
fn picked(root: &Path, path: &str) -> Result<FoundFile, wire::Error> {
    let at = root.join(path);
    // Only its folder: a file that is a link is wanted by its own name.
    let folder = at.parent().and_then(|folder| folder.canonicalize().ok());
    let name = at.file_name().filter(|_| at.is_file());
    let within = || {
        let folder = folder?;
        let folder = folder.strip_prefix(root.canonicalize().ok()?).ok()?;
        let within = folder.join(name?);
        let parts = within.iter().map(|part| part.to_str());
        Some(parts.collect::<Option<Vec<_>>>()?.join("/"))
    };
    let path = within().ok_or_else(|| {
        let said = format!("there is no file at {path} in {}", root.display());
        wire_error(ErrorCode::NotFound, said)
    })?;
    read(root, inside(&path)?)?;
    Ok(FoundFile {
        path,
        unpicked_because: String::new(),
    })
}

/// The files under `root` worth offering that Git does not have. Looks into no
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
        // One picked from the start would have all the others refused with it.
        .filter(|(path, _)| matches!(refuses(root, path), Ok(None)))
        .map(|(path, because)| FoundFile {
            path: path.to_owned(),
            unpicked_because: because.to_owned(),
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
            root: root.to_string_lossy().into_owned(),
        });
        Ok(found.await.unwrap_or_default())
    }

    fn checkout_here(&self, repository: &str) -> Result<PathBuf, wire::Error> {
        self.checkout_of(repository).ok_or_else(|| {
            wire_error(
                ErrorCode::FailedPrecondition,
                "this device has no checkout of that repository",
            )
        })
    }

    /// The file at `path` its person picked from this computer's checkout of
    /// `repository`, under the name its sandboxes would have it by.
    pub(crate) async fn find_file(
        &self,
        repository: &str,
        path: String,
    ) -> Result<FoundFile, wire::Error> {
        can_keep_for(repository)?;
        let root = self.checkout_here(repository)?;
        os::task::aside(move || picked(&root, &path))
            .await
            .map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))?
    }

    /// Keeps `paths` of this computer's checkout for the sandboxes of
    /// `repository`: all of them, or none when one cannot be.
    pub(crate) async fn share_files(
        &self,
        repository: &str,
        paths: Vec<String>,
    ) -> Result<(), wire::Error> {
        can_keep_for(repository)?;
        let root = self.checkout_here(repository)?;
        for path in &paths {
            inside(path)?;
        }
        let read = os::task::aside(move || {
            let read = |path: String| read(&root, &path).map(|contents| (path, contents));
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
    fn production_starts_unpicked_and_templates_are_not_offered() {
        let opens = Some("Can open production credentials");
        for (path, expected) in [
            (".env", Some("")),
            ("apps/web/.env.local", Some("")),
            (".env.development.local", Some("")),
            (".env.production", Some(LOOKS_LIKE_PRODUCTION)),
            ("api/.env.prod.local", Some(LOOKS_LIKE_PRODUCTION)),
            (".dev.vars", Some("")),
            ("worker/.dev.vars.staging", Some("")),
            (".dev.vars.production", Some(LOOKS_LIKE_PRODUCTION)),
            ("config/master.key", opens),
            ("shop/config/master.key", opens),
            ("master.key", None),
            ("myconfig/master.key", None),
            (".env.example", None),
            (".env.local.sample", None),
            (".envrc", None),
            ("env", None),
            (".environment", None),
            (".env/settings", None),
        ] {
            assert_eq!(offered(path), expected, "{path}");
        }
        for path in [
            "",
            "/etc/passwd",
            "../.env",
            "a/../../.env",
            "a\\.env",
            ".git/config",
            "vendor/dep/.GIT/config",
        ] {
            assert!(inside(path).is_err(), "{path}");
        }
    }
}

//! Gets a new worktree ready to work in: the files its project needs and Git
//! ignores are copied from the main checkout of this machine, by the rule of
//! [`daemon_core::workspaces::needs`]. On a sandbox that is the sandbox's checkout,
//! which has the files its person shares.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use daemon_core::workspaces::needs::{LIST, Need, Needs};
use git_facts::configured::git;
use wire::NotCopied;

const NOT_IGNORED: &str = "Git doesn’t ignore it on this branch, so a commit would publish it";

/// The main checkout of the repository the worktree at `path` is of; none
/// where the repository has no working tree of its own.
fn main_checkout(path: &Path) -> Option<PathBuf> {
    let look = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    let common = PathBuf::from(git(path, &look).ok()?);
    let main = common.parent().filter(|_| common.ends_with(".git"))?;
    Some(main.to_owned())
}

fn listed(root: &Path, args: &[&str]) -> Result<Vec<String>, String> {
    let look = [&["ls-files", "-z", "--others", "--exclude-standard"], args].concat();
    let listed = git(root, &look)?;
    Ok(listed.split_terminator('\0').map(str::to_owned).collect())
}

/// What the project checked out at `root` needs of what Git ignores there,
/// from its root and with a `/` at the end of a folder that is needed whole.
pub(crate) fn needed(root: &Path) -> Result<Vec<String>, String> {
    let list = match std::fs::read_to_string(root.join(LIST)) {
        Ok(list) => Some(list),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("reading {LIST}: {error}")),
    };
    let needs = Needs::new(list.as_deref());
    let mut needed = BTreeSet::new();
    for path in listed(root, &["--ignored", "--directory"])? {
        match needs.of(&path) {
            Need::Whole => drop(needed.insert(path)),
            Need::Within => {
                let within = listed(root, &["--ignored", "--", &format!(":(literal){path}")])?;
                needed.extend(
                    within
                        .into_iter()
                        .filter(|path| needs.of(path) == Need::Whole),
                );
            }
            Need::No => {}
        }
    }
    let folders: Vec<String> = needed
        .iter()
        .filter(|it| it.ends_with('/'))
        .cloned()
        .collect();
    let in_one = |path: &String| folders.iter().any(|it| path != it && path.starts_with(it));
    Ok(needed.into_iter().filter(|path| !in_one(path)).collect())
}

/// The most files named of those copied, and of those that could not be: a
/// list may name thousands, and every device is told.
const NAMED: usize = 20;

/// Copies what the project needs into the new worktree at `worktree`.
pub(crate) fn bring(worktree: &Path) -> wire::MadeWorktree {
    let mut made = wire::MadeWorktree::default();
    let Some(main) = main_checkout(worktree) else {
        return made;
    };
    let needed = match needed(&main) {
        Ok(needed) => needed,
        Err(why) => {
            made.not_copied.push(NotCopied {
                path: LIST.to_owned(),
                why,
            });
            return made;
        }
    };
    let mut not_copied = Vec::new();
    let mut copied = Vec::new();
    for path in needed {
        match copy(&main, worktree, &path) {
            Ok(true) => copied.push(path),
            Ok(false) => {}
            // The system's own reason, less its number.
            Err(error) => not_copied.push((
                path,
                match error.raw_os_error() {
                    Some(_) => error.kind().to_string(),
                    None => error.to_string(),
                },
            )),
        }
    }
    // What the main checkout ignores another branch may not, and a key must
    // not be one `git add` away from being published.
    let taken = match copied.is_empty() {
        true => Vec::new(),
        false => listed(worktree, &[]).unwrap_or_default(),
    };
    let covers = |copied: &String, path: &String| {
        copied == path || (copied.ends_with('/') && path.starts_with(copied))
    };
    let of_ours = |path: &String| copied.iter().any(|copied| covers(copied, path));
    let taken: Vec<String> = taken.into_iter().filter(of_ours).collect();
    for path in taken {
        if let Err(error) = std::fs::remove_file(worktree.join(&path)) {
            tracing::warn!(path, %error, "taking back a copied file failed");
        }
        copied.retain(|copied| !covers(copied, &path));
        not_copied.push((path, NOT_IGNORED.to_owned()));
    }
    made.more_copied = copied.len().saturating_sub(NAMED) as u32;
    made.more_not_copied = not_copied.len().saturating_sub(NAMED) as u32;
    made.copied = copied.into_iter().take(NAMED).collect();
    let named = not_copied.into_iter().take(NAMED);
    made.not_copied = named.map(|(path, why)| NotCopied { path, why }).collect();
    made
}

/// Copies `path` of the checkout at `main` to the one at `worktree`, and says
/// whether anything was. What is there already stays. No link is followed, on
/// the way there either: one may lead back to the very file.
fn copy(main: &Path, worktree: &Path, path: &str) -> io::Result<bool> {
    let path = path.trim_end_matches('/');
    let (from, to) = (main.join(path), worktree.join(path));
    if std::fs::symlink_metadata(&from)?.is_symlink() {
        return Err(io::Error::other("it’s a link"));
    }
    for folder in to.ancestors().skip(1).take_while(|at| *at != worktree) {
        if std::fs::symlink_metadata(folder).is_ok_and(|there| !there.is_dir()) {
            return Err(io::Error::other("its folder isn’t one on this branch"));
        }
    }
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    os::fs::copy_new(&from, &to)
}

/// The files copied into the worktree at `worktree` that are no longer what
/// the main checkout has. A folder that was copied is not looked into: an
/// install changes most of one.
pub(crate) fn changed(worktree: &Path) -> Vec<String> {
    let Some(main) = main_checkout(worktree) else {
        return Vec::new();
    };
    let is_file = |at: &Path| std::fs::symlink_metadata(at).ok().filter(|it| it.is_file());
    let differs = |path: &String| {
        let (theirs, its) = (main.join(path), worktree.join(path));
        let (Some(held), Some(holds)) = (is_file(&theirs), is_file(&its)) else {
            return false;
        };
        held.len() != holds.len() || std::fs::read(theirs).ok() != std::fs::read(its).ok()
    };
    let needed = needed(&main).unwrap_or_default();
    let mut changed: Vec<String> = needed.into_iter().filter(differs).collect();
    if !changed.is_empty() {
        // One this branch has in Git was not copied, and is not lost.
        let look = ["ls-files", "-z", "--"].into_iter();
        let look: Vec<&str> = look.chain(changed.iter().map(String::as_str)).collect();
        let held = git(worktree, &look).unwrap_or_default();
        changed.retain(|path| held.split_terminator('\0').all(|held| held != path));
    }
    changed
}

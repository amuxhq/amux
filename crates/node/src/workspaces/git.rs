//! Git worktrees amux makes without wt, under the installation's folder by
//! repository then name, each on a branch named after it.
//!
//! Each worktree carries `amux-owner` in its private git directory
//! (`<repository>/.git/worktrees/<name>/amux-owner`), holding the id of the
//! host that made it: git removes the marker with the worktree, it is never
//! part of the working tree, and it tells this host's worktrees apart from
//! those another profile of the installation made in the same folder. A
//! worktree has no hooks and nothing holds it but amux, so claiming,
//! starting and stopping one do nothing.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use daemon_core::workspaces::{
    Key, Kind, Plan, PlanRefusal, Planned, Removal, Resolved, StartFrom,
};
use store::TidiedWorktree;
use uuid::Uuid;

use super::{
    Environment, Holder, Maker, Tidy, branch_of, broken, canonical_beyond, clean, commit,
    delete_if_empty, git, inspect, main_of, marked_at, refused, restore_branch, start_commit,
};

/// Where the installation keeps the worktrees it makes, by repository then
/// agent name.
pub const WORKTREES: &str = "worktrees";

/// The marker in a worktree's private git directory naming the host that
/// made it. Written last, and once: its time is when the worktree was ready.
pub const OWNER_MARKER: &str = "amux-owner";

/// The worktrees of one host, under the installation's folder.
pub struct GitBackend {
    host: String,
    root: PathBuf,
}

impl GitBackend {
    /// The worktrees of `host` under `root`, which git is handed plain:
    /// git cannot make a worktree under Windows' verbatim form
    /// (`\\?\C:\…`), which it reads as `//?/C:/…`.
    pub fn new(host: Uuid, root: PathBuf) -> Self {
        Self {
            host: host.to_string(),
            root: crate::plain_paths::plain(root),
        }
    }

    /// Whether `path` (canonical) is under the folder these worktrees are
    /// made in: so made by amux, marked or not, since nothing else puts a
    /// checkout there.
    pub fn holds(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
            || crate::plain_paths::canonical(&self.root).is_ok_and(|root| path.starts_with(root))
    }

    /// Where the worktree named `name` of the repository whose main working
    /// tree is `main` lives.
    fn destination(&self, main: &Path, name: &str) -> PathBuf {
        let folder = main
            .file_name()
            .map_or_else(|| "repository".into(), |name| name.to_os_string());
        self.root.join(folder).join(name)
    }

    /// The private git directory of the worktree at `path`.
    fn git_dir(path: &Path) -> Option<PathBuf> {
        git(path, &["rev-parse", "--absolute-git-dir"])
            .ok()
            .map(PathBuf::from)
    }

    /// Whether the worktree whose private git directory is `git_dir` says
    /// this host made it.
    fn ours(&self, git_dir: &Path) -> bool {
        std::fs::read_to_string(git_dir.join(OWNER_MARKER))
            .is_ok_and(|owner| owner.trim() == self.host)
    }

    /// Adds a worktree of `repository` at `path`, marked this host's: on the
    /// new branch `branch` starting at `from`, or on the branch `from`.
    fn add(
        &self,
        repository: &Path,
        path: &Path,
        branch: Option<&str>,
        from: &str,
    ) -> Result<(), String> {
        if path.exists() {
            return Err(format!("{} already exists", path.display()));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let path_text = path.to_string_lossy();
        // Long paths on, so a deep repository's files fit under the
        // installation's folder on Windows; nothing elsewhere.
        let mut add = vec!["-c", "core.longpaths=true", "worktree", "add", "--quiet"];
        if let Some(branch) = branch {
            add.extend(["-b", branch]);
        }
        add.extend([&*path_text, from]);
        git(repository, &add)?;
        let marked = Self::git_dir(path)
            .ok_or_else(|| format!("{} has no git directory", path.display()))
            .and_then(|git_dir| {
                std::fs::write(git_dir.join(OWNER_MARKER), &self.host)
                    .map_err(|error| format!("marking it this host's: {error}"))
            });
        if marked.is_err() {
            // Unmarked, nothing would ever remove it: the worktree and the
            // branch this just added are undone, losing nothing anyone has
            // written.
            let mut undone = git(repository, &["worktree", "remove", "--force", &path_text]);
            if let Some(branch) = branch {
                undone = undone.and_then(|_| git(repository, &["branch", "-D", branch]));
            }
            if let Err(error) = undone {
                tracing::warn!(path = %path_text, %error, "undoing an unmarked worktree failed");
            }
        }
        marked
    }

    /// Removes a worktree this host made, and its branch when that has no
    /// commits of its own, unless `keeps` says something in it is not to be
    /// lost.
    fn remove(&self, workspace: &Key, keeps: &dyn Fn(&Path) -> bool) -> Took {
        let path = Path::new(&workspace.id);
        if !path.is_dir() {
            return Took::Gone;
        }
        let (Some(git_dir), Ok(main)) = (Self::git_dir(path), main_of(path)) else {
            return Took::Failed;
        };
        if !self.ours(&git_dir) {
            return Took::Failed;
        }
        let branch = branch_of(path);
        if keeps(path) {
            return Took::Unsaved(git_dir);
        }
        let path_text = path.to_string_lossy();
        // Whoever asked has agreed to lose what is there: forcing loses
        // nothing else.
        let remove = || git(&main, &["worktree", "remove", "--force", &path_text]);
        let mut removed = remove();
        // Windows will not remove a file some process still has open, as a
        // process that has just been killed can for a moment, or a git
        // still reading there. Held in the worktree's own git directory,
        // what git reads to find the worktree, git removes nothing and
        // fails with both left: it is asked again while both are there,
        // pausing longer each time, for as long as a removal waits. Each
        // try first looks again for what is not to be lost: a
        // change saved meanwhile keeps the worktree, as one saved before
        // would have. Held in the checkout, git removes what it can and the
        // git directory, and fails with the folder left: what is left is
        // removed patiently, so the tree does not stay on disk for good.
        // Still held after that, it is left with a warning.
        let patience = crate::install::REMOVAL_PATIENCE;
        let started = std::time::Instant::now();
        let mut pause = std::time::Duration::from_millis(50);
        while removed.is_err() && path.is_dir() && git_dir.is_dir() && started.elapsed() < patience
        {
            std::thread::sleep(pause.min(patience.saturating_sub(started.elapsed())));
            pause = (pause * 2).min(std::time::Duration::from_millis(500));
            if keeps(path) {
                return Took::Unsaved(git_dir);
            }
            removed = remove();
        }
        if removed.is_err() && !git_dir.is_dir() {
            removed = match os::fs::remove_patiently(path, crate::install::REMOVAL_PATIENCE) {
                Ok(os::fs::Removed::Gone) => Ok(String::new()),
                Ok(os::fs::Removed::Later) => Err(format!("{} is still in use", path.display())),
                Err(error) => Err(format!("removing {}: {error}", path.display())),
            };
        }
        if let Err(error) = removed {
            tracing::warn!(id = %workspace.id, %error, "removing a worktree failed");
            return if broken(path) {
                Took::Part
            } else {
                Took::Failed
            };
        }
        if let Some(branch) = branch
            && let Err(error) = delete_if_empty(&main, &branch)
        {
            tracing::warn!(id = %workspace.id, %error, "deleting a worktree's empty branch failed");
        }
        Took::Gone
    }
}

/// What removing a worktree came to.
enum Took {
    /// It is gone.
    Gone,
    /// It has changes nobody agreed to lose; its private git directory.
    Unsaved(PathBuf),
    /// It is not this host's, or could not be removed.
    Failed,
    /// Some of it was removed and the rest could not be.
    Part,
}

impl Maker for GitBackend {
    fn plan(
        &self,
        folder: &Path,
        name: &str,
        from: &StartFrom,
    ) -> Result<Option<Planned>, PlanRefusal> {
        let main =
            main_of(folder).map_err(|error| refused(wire::ErrorCode::FailedPrecondition, error))?;
        let base_branch = match from {
            StartFrom::Checkout => {
                let branch = branch_of(folder).ok_or_else(|| {
                    refused(
                        wire::ErrorCode::FailedPrecondition,
                        format!(
                            "{} has no branch checked out to start a new one from",
                            folder.display()
                        ),
                    )
                })?;
                if commit(folder, "HEAD").is_none() {
                    return Err(refused(
                        wire::ErrorCode::FailedPrecondition,
                        format!(
                            "{} has no commits yet to start a new workspace from",
                            folder.display()
                        ),
                    ));
                }
                Some(branch)
            }
            StartFrom::Branch(name) => Some(name.clone()),
            StartFrom::DefaultBranch | StartFrom::PullRequest(_) => None,
        };
        if git(folder, &["check-ref-format", "--branch", name]).is_err() {
            return Err(refused(
                wire::ErrorCode::FailedPrecondition,
                format!("{name:?} cannot be a branch name"),
            ));
        }
        let named = format!("refs/heads/{name}");
        if git(folder, &["rev-parse", "--verify", "--quiet", &named]).is_ok() {
            return Err(PlanRefusal::Taken(format!(
                "the repository already has a branch named {name}"
            )));
        }
        let path = self.destination(&main, name);
        if path.exists() {
            return Err(PlanRefusal::Taken(format!(
                "{} already exists",
                path.display()
            )));
        }
        Ok(Some(Planned {
            workspace: Key {
                kind: Kind::Git,
                id: canonical_beyond(&path).to_string_lossy().into_owned(),
            },
            plan: Plan {
                repository: folder.to_string_lossy().into_owned(),
                name: name.to_owned(),
                branch: name.to_owned(),
                from: from.clone(),
            },
            base_branch,
        }))
    }

    fn make(&self, workspace: &Key, plan: &Plan) -> Result<(), String> {
        let path = Path::new(&workspace.id);
        let repository = Path::new(&plan.repository);
        let made = start_commit(repository, &plan.from)
            .and_then(|start| self.add(repository, path, Some(&plan.branch), &start));
        made.map_err(|error| format!("making the worktree: {error}"))
    }

    fn start(&self, _: &Key) -> Result<(), String> {
        Ok(())
    }

    fn delete(&self, workspace: &Key, discard: bool) -> Removal {
        match self.remove(workspace, &|path| !discard && !clean(path)) {
            Took::Gone => Removal::Removed,
            Took::Unsaved(git_dir) => {
                // Left on disk for the person, and no longer this host's.
                if let Err(error) = std::fs::remove_file(git_dir.join(OWNER_MARKER)) {
                    tracing::warn!(id = %workspace.id, %error, "disowning a worktree failed");
                }
                Removal::Kept
            }
            Took::Failed | Took::Part => Removal::Kept,
        }
    }

    fn inspect(&self, workspace: &Key) -> Option<TidiedWorktree> {
        let path = Path::new(&workspace.id);
        if !self.ours(&Self::git_dir(path)?) {
            return None;
        }
        inspect(path, false, self.set_up(workspace))
    }

    fn tidy(&self, workspace: &Key) -> Tidy {
        match self.remove(workspace, &|_| self.inspect(workspace).is_none()) {
            Took::Gone => Tidy::Gone,
            Took::Unsaved(_) | Took::Failed => Tidy::Kept,
            Took::Part => Tidy::Part,
        }
    }

    fn set_up(&self, workspace: &Key) -> Option<SystemTime> {
        let path = Path::new(&workspace.id);
        self.ours(&git_facts::private_dir(path)?)
            .then(|| marked_at(path, OWNER_MARKER))?
    }

    fn remake(&self, workspace: &Key, tidied: &TidiedWorktree) -> Result<(), String> {
        let repository = Path::new(&tidied.repository);
        restore_branch(repository, tidied)?;
        self.add(repository, Path::new(&workspace.id), None, &tidied.branch)
    }

    fn owned(&self) -> Vec<Key> {
        let mut owned = Vec::new();
        let Ok(repositories) = std::fs::read_dir(&self.root) else {
            return owned;
        };
        for repository in repositories.flatten() {
            let Ok(worktrees) = std::fs::read_dir(repository.path()) else {
                continue;
            };
            for worktree in worktrees.flatten() {
                let path = worktree.path();
                // A worktree's `.git` is a file naming its private git
                // directory.
                let Ok(pointer) = std::fs::read_to_string(path.join(".git")) else {
                    continue;
                };
                let Some(git_dir) = pointer.trim().strip_prefix("gitdir:") else {
                    continue;
                };
                if self.ours(Path::new(git_dir.trim()))
                    && let Ok(canonical) = crate::plain_paths::canonical(&path)
                {
                    owned.push(Key {
                        kind: Kind::Git,
                        id: canonical.to_string_lossy().into_owned(),
                    });
                }
            }
        }
        owned
    }
}

impl Holder for GitBackend {
    fn resolve(&self, folder: &Path) -> Option<Resolved> {
        // Read from the disk rather than asked of git: folders are resolved
        // each time the host's own entry is worked out.
        let (root, _) = git_facts::working_tree(folder)?;
        if !self.ours(&git_facts::private_dir(&root)?) {
            return None;
        }
        Some(Resolved {
            workspace: Key {
                kind: Kind::Git,
                id: root.to_string_lossy().into_owned(),
            },
            made_here: true,
        })
    }

    fn try_claim(&self, _: &Key) -> Result<bool, String> {
        Ok(true)
    }

    fn claim(&self, _: &Key) -> Result<(), String> {
        Ok(())
    }

    fn release(&self, _: &Key) {}

    fn stop_when_unheld(&self, _: &Key) -> Result<(), String> {
        Ok(())
    }

    fn environment(&self, _: &Key) -> Result<Option<Environment>, String> {
        Ok(None)
    }
}

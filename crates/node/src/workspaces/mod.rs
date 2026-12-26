//! The workspaces agents run in, and the backends behind them.
//!
//! A workspace is where an agent runs: a plain folder, a git worktree this
//! host made, or a wt tree. Which one a folder is in is read from the disk
//! each time ([`Workspaces::resolve`]), never stored: a folder inside a wt
//! tree is in that tree; otherwise one inside a git worktree this host made
//! (its owner marker says so) is in that worktree; otherwise one inside a
//! repository is in a `folder` workspace at the repository's working tree;
//! otherwise it is a `folder` workspace of its own. A folder that no longer
//! exists is a `folder` workspace at its path as written; the daemon core
//! knows which of those it tidied away.
//!
//! Each kind with a backend has two halves: its [`Maker`] plans, makes,
//! starts and removes it, and makes one tidied away again, and its
//! [`Holder`] counts amux's claim beside the holds from outside amux, stops
//! it once nothing holds it and gives the environment agents run in. A
//! `folder` workspace has neither: it is never made, started, stopped or
//! removed.
//!
//! "Made by this host" lives with the workspace, so it survives store
//! resets: a git worktree
//! carries `amux-owner` in its private git directory, holding the host's
//! id, and a wt tree's owner is `amux:<host id>`. A workspace another host
//! made is hand-made to this one.
//!
//! Everything here blocks on git, the file system and wt's locks: the
//! driver calls it off the core's thread.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use daemon_core::workspaces::{
    Key, Kind, Plan, PlanRefusal, Planned, Removal, Resolved, StartFrom, WorkspaceDone,
    WorkspaceJob,
};
use store::TidiedWorktree;
use uuid::Uuid;

use crate::plain_paths::canonical;

pub(crate) mod git;
mod ignored;
// out of scope on Windows: wt
#[cfg(all(unix, not(any(target_os = "ios", target_os = "android"))))]
pub(crate) mod wt;

pub use git::WORKTREES;

/// The environment a workspace gives the agents in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Environment {
    pub vars: BTreeMap<String, String>,
    /// Folders ahead of the `PATH` the agent is launched with.
    pub path_prefix: Vec<PathBuf>,
}

impl Environment {
    /// Joins this environment to a provider's, its `PATH` in front of the
    /// one `env` sets, or else the daemon's own.
    pub fn apply(&self, env: &mut BTreeMap<String, String>) {
        env.extend(self.vars.clone());
        if self.path_prefix.is_empty() {
            return;
        }
        let inherited = env
            .get("PATH")
            .cloned()
            .or_else(|| std::env::var("PATH").ok());
        let mut path: Vec<String> = self
            .path_prefix
            .iter()
            .map(|folder| folder.to_string_lossy().into_owned())
            .collect();
        path.extend(inherited.filter(|inherited| !inherited.is_empty()));
        env.insert("PATH".to_owned(), path.join(":"));
    }
}

/// What tidying a workspace away came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tidy {
    /// It is as it was.
    Kept,
    Gone,
    /// It is a workspace no more, but some of it would not go.
    Part,
}

/// What makes, starts and removes the workspaces of one kind.
pub(crate) trait Maker: Send + Sync {
    /// A new workspace named `name` of the repository `folder` is in, its
    /// branch starting at `from`, checked against what is on this machine without the network; none
    /// when this kind makes no workspace for that repository.
    fn plan(
        &self,
        folder: &Path,
        name: &str,
        from: &StartFrom,
    ) -> Result<Option<Planned>, PlanRefusal>;
    /// Makes the workspace by its plan, owned by this host. A setup it
    /// starts may go on after it returns.
    fn make(&self, workspace: &Key, plan: &Plan) -> Result<(), String>;
    /// Runs its start hook.
    fn start(&self, workspace: &Key) -> Result<(), String>;
    /// Removes it without waiting for anyone: one held, or with changes and
    /// no `discard`, is kept and no longer this host's.
    fn delete(&self, workspace: &Key, discard: bool) -> Removal;
    /// What would make it again, when nothing in it would be lost by its
    /// going; none for one that must stay, or is not this host's.
    fn inspect(&self, workspace: &Key) -> Option<TidiedWorktree>;
    /// Removes it if [`Maker::inspect`] would still let it go; one that is
    /// kept stays this host's.
    fn tidy(&self, workspace: &Key) -> Tidy;
    /// When setting it up ended, which says too that it did; none for one
    /// that is not this host's or was never finished.
    fn set_up(&self, workspace: &Key) -> Option<SystemTime>;
    /// Makes it again where it was, on its branch. Nothing is there.
    fn remake(&self, workspace: &Key, tidied: &TidiedWorktree) -> Result<(), String>;
    /// The workspaces of this kind this host made, as they say on disk.
    fn owned(&self) -> Vec<Key>;
}

/// What holds the workspaces of one kind on amux's behalf, beside the holds
/// from outside amux it cannot see.
pub(crate) trait Holder: Send + Sync {
    /// The workspace containing `folder` (canonical), if it is of this
    /// kind, and whether this host made it.
    fn resolve(&self, folder: &Path) -> Option<Resolved>;
    /// Takes amux's claim without waiting: false when the claim must wait,
    /// for a stop hook that runs, through [`Holder::claim`].
    fn try_claim(&self, workspace: &Key) -> Result<bool, String>;
    /// Takes amux's claim, waiting for a stop hook that runs.
    fn claim(&self, workspace: &Key) -> Result<(), String>;
    /// Releases amux's claim.
    fn release(&self, workspace: &Key);
    /// Waits until nothing else holds the workspace, then stops it unless a
    /// person pinned it.
    fn stop_when_unheld(&self, workspace: &Key) -> Result<(), String>;
    /// What its agents run with; none when it gives nothing.
    fn environment(&self, workspace: &Key) -> Result<Option<Environment>, String>;
}

/// One profile's backends.
pub struct Workspaces {
    git: git::GitBackend,
    // out of scope on Windows: wt
    #[cfg(all(unix, not(any(target_os = "ios", target_os = "android"))))]
    wt: wt::WtBackend,
    /// On a sandbox, what makes the checkout it is for.
    checkout: Option<Arc<dyn Maker>>,
    tidying: Mutex<()>,
}

impl Workspaces {
    /// The backends of the host `host`: git worktrees under `worktrees`, by
    /// repository then name, and wt trees from wt's home at `wt_home`, or
    /// wt's own default (`$WT_HOME`, else `~/.wt`).
    pub fn new(host: Uuid, worktrees: PathBuf, wt_home: Option<PathBuf>) -> Self {
        // Read only where there is a wt backend to give it to.
        let _ = &wt_home;
        Self {
            git: git::GitBackend::new(host, worktrees),
            // out of scope on Windows: wt
            #[cfg(all(unix, not(any(target_os = "ios", target_os = "android"))))]
            wt: wt::WtBackend::new(host, wt_home),
            checkout: None,
            tidying: Mutex::new(()),
        }
    }

    /// The same backends, on a sandbox that `checkout` makes the checkout of.
    pub(crate) fn of_a_sandbox(self, checkout: Arc<dyn Maker>) -> Self {
        Self {
            checkout: Some(checkout),
            ..self
        }
    }

    fn maker(&self, kind: Kind) -> Option<&dyn Maker> {
        // out of scope on Windows: wt
        #[cfg(all(unix, not(any(target_os = "ios", target_os = "android"))))]
        if kind == Kind::Wt {
            return Some(&self.wt);
        }
        match kind {
            Kind::Folder | Kind::Wt => None,
            Kind::Git => Some(&self.git),
            Kind::Checkout => self.checkout.as_deref(),
        }
    }

    fn holder(&self, kind: Kind) -> Option<&dyn Holder> {
        // out of scope on Windows: wt
        #[cfg(all(unix, not(any(target_os = "ios", target_os = "android"))))]
        if kind == Kind::Wt {
            return Some(&self.wt);
        }
        match kind {
            Kind::Folder | Kind::Wt | Kind::Checkout => None,
            Kind::Git => Some(&self.git),
        }
    }

    /// Plans a new workspace named `name` of the repository `folder` is in:
    /// a wt tree when wt is configured for it, else a git worktree. Its
    /// branch starts at `from`, which is fetched as it is made.
    pub fn plan(
        &self,
        folder: &Path,
        name: &str,
        from: &StartFrom,
    ) -> Result<Planned, PlanRefusal> {
        if let Some(checkout) = &self.checkout
            && let Some(planned) = checkout.plan(folder, name, from)?
        {
            return Ok(planned);
        }
        if toplevel(folder).is_none() {
            return Err(refused(
                wire::ErrorCode::FailedPrecondition,
                format!("{} is not in a git repository", folder.display()),
            ));
        }
        if let StartFrom::Branch(branch) = from
            && git(folder, &["check-ref-format", "--branch", branch]).is_err()
        {
            return Err(refused(
                wire::ErrorCode::FailedPrecondition,
                format!("{branch:?} cannot be a branch name"),
            ));
        }
        // out of scope on Windows: wt
        #[cfg(all(unix, not(any(target_os = "ios", target_os = "android"))))]
        if let Some(planned) = self.wt.plan(folder, name, from)? {
            return Ok(planned);
        }
        self.git
            .plan(folder, name, from)?
            .ok_or_else(|| refused(wire::ErrorCode::Internal, "no backend makes it".into()))
    }

    /// The workspace `folder` is in.
    pub fn resolve(&self, folder: &str) -> Resolved {
        let Ok(canonical) = canonical(Path::new(folder)) else {
            return Resolved {
                workspace: Key {
                    kind: Kind::Folder,
                    id: folder.to_owned(),
                },
                made_here: false,
            };
        };
        // Where the folder's working tree is, read from the disk: a folder
        // in no repository is in no worktree either, and this runs for
        // every folder each time the host's own entry is worked out.
        let Some((root, _)) = git_facts::working_tree(&canonical) else {
            return Resolved {
                workspace: Key {
                    kind: Kind::Folder,
                    id: canonical.to_string_lossy().into_owned(),
                },
                made_here: false,
            };
        };
        // out of scope on Windows: wt
        #[cfg(all(unix, not(any(target_os = "ios", target_os = "android"))))]
        if let Some(resolved) = self.wt.resolve(&canonical) {
            return resolved;
        }
        if let Some(resolved) = self.git.resolve(&canonical) {
            return resolved;
        }
        Resolved {
            workspace: Key {
                kind: Kind::Folder,
                id: root.to_string_lossy().into_owned(),
            },
            made_here: false,
        }
    }

    /// Whether `folder` (canonical) is in a workspace amux made for an
    /// agent: one this host made, by either backend, or any under the
    /// installation's worktrees, the old path's included, which mark none.
    pub fn made_by_amux(&self, folder: &Path) -> bool {
        self.git.holds(folder)
            || folder
                .to_str()
                .is_some_and(|text| self.resolve(text).made_here)
    }

    /// Every workspace this host made, of every kind.
    pub fn owned(&self) -> Vec<Key> {
        let owned = self.git.owned();
        // out of scope on Windows: wt
        #[cfg(all(unix, not(any(target_os = "ios", target_os = "android"))))]
        let owned = owned.into_iter().chain(self.wt.owned()).collect();
        owned
    }

    pub fn make(&self, workspace: &Key, plan: &Plan) -> Result<(), String> {
        match self.maker(workspace.kind) {
            Some(maker) => maker.make(workspace, plan),
            None => Err(format!("this host makes no {:?} workspace", workspace.kind)),
        }
    }

    pub fn start(&self, workspace: &Key) -> Result<(), String> {
        self.maker(workspace.kind)
            .map_or(Ok(()), |maker| maker.start(workspace))
    }

    pub fn delete(&self, workspace: &Key, discard: bool) -> Removal {
        self.maker(workspace.kind)
            .map_or(Removal::Kept, |maker| maker.delete(workspace, discard))
    }

    pub fn inspect(&self, workspace: &Key) -> Option<TidiedWorktree> {
        self.maker(workspace.kind)?.inspect(workspace)
    }

    /// One at a time: many may be due at once, and removals in one
    /// repository would fail on each other's locks.
    pub fn tidy(&self, workspace: &Key) -> Tidy {
        let _one = self.tidying.lock().unwrap();
        self.maker(workspace.kind)
            .map_or(Tidy::Kept, |maker| maker.tidy(workspace))
    }

    /// Makes a workspace tidied away again, over whatever a removal or a
    /// remaking that was cut short left there.
    pub fn remake(&self, workspace: &Key, tidied: &TidiedWorktree) -> Result<(), String> {
        let maker = self
            .maker(workspace.kind)
            .ok_or_else(|| format!("this host makes no {:?} workspace", workspace.kind))?;
        let made = clear_rest(tidied).and_then(|()| {
            maker.remake(workspace, tidied).inspect_err(|_| {
                let rest = TidiedWorktree {
                    interrupted: true,
                    ..tidied.clone()
                };
                if let Err(error) = clear_rest(&rest) {
                    tracing::warn!(id = %workspace.id, %error, "clearing a half-made worktree failed");
                }
            })
        });
        made.map_err(|error| format!("making its worktree again: {error}"))
    }

    /// Whether the workspace `folder` is in is one this host made and all
    /// there, rather than what a removal or a remaking cut short left.
    fn whole(&self, folder: &str) -> bool {
        let workspace = self.resolve(folder).workspace;
        self.maker(workspace.kind)
            .is_some_and(|maker| maker.set_up(&workspace).is_some())
            && !broken(Path::new(&workspace.id))
    }

    pub fn try_claim(&self, workspace: &Key) -> Result<bool, String> {
        self.holder(workspace.kind)
            .map_or(Ok(true), |holder| holder.try_claim(workspace))
    }

    pub fn claim(&self, workspace: &Key) -> Result<(), String> {
        self.holder(workspace.kind)
            .map_or(Ok(()), |holder| holder.claim(workspace))
    }

    pub fn release(&self, workspace: &Key) {
        if let Some(holder) = self.holder(workspace.kind) {
            holder.release(workspace);
        }
    }

    pub fn stop_when_unheld(&self, workspace: &Key) -> Result<(), String> {
        self.holder(workspace.kind)
            .map_or(Ok(()), |holder| holder.stop_when_unheld(workspace))
    }

    pub(crate) fn environment(&self, workspace: &Key) -> Result<Option<Environment>, String> {
        self.holder(workspace.kind)
            .map_or(Ok(None), |holder| holder.environment(workspace))
    }
}

/// Runs one of the core's workspace jobs, blocking, and says what it came
/// to. A claim taken here is one that waited for a stop hook.
pub fn run(backends: &Workspaces, job: WorkspaceJob) -> WorkspaceDone {
    match job {
        WorkspaceJob::Plan { folder, name, from } => {
            WorkspaceDone::Planned(backends.plan(Path::new(&folder), &name, &from))
        }
        WorkspaceJob::Resolve {
            folder,
            interrupted,
        } => WorkspaceDone::Resolved {
            resolved: backends.resolve(&folder),
            exists: Path::new(&folder).is_dir() && (!interrupted || backends.whole(&folder)),
            folder,
        },
        WorkspaceJob::Inspect { workspace } => WorkspaceDone::Inspected {
            tidied: backends.inspect(&workspace),
            workspace,
        },
        WorkspaceJob::Tidy { workspace } => {
            let tidy = backends.tidy(&workspace);
            WorkspaceDone::Tidied {
                workspace,
                removed: tidy != Tidy::Kept,
                rest: tidy == Tidy::Part,
            }
        }
        WorkspaceJob::Remake { workspace, tidied } => WorkspaceDone::Made {
            result: backends.remake(&workspace, &tidied),
            workspace,
        },
        WorkspaceJob::Owned => WorkspaceDone::Owned(backends.owned()),
        WorkspaceJob::Make { workspace, plan } => WorkspaceDone::Made {
            result: backends.make(&workspace, &plan),
            workspace,
        },
        WorkspaceJob::TakeClaim { workspace } => WorkspaceDone::Claimed {
            result: backends.claim(&workspace),
            workspace,
        },
        WorkspaceJob::ReleaseClaim { workspace } => {
            backends.release(&workspace);
            WorkspaceDone::Claimed {
                workspace,
                result: Ok(()),
            }
        }
        WorkspaceJob::Start { workspace } => WorkspaceDone::Started {
            result: backends.start(&workspace),
            workspace,
        },
        WorkspaceJob::StopWhenUnheld { workspace } => WorkspaceDone::Stopped {
            result: backends.stop_when_unheld(&workspace),
            workspace,
        },
        WorkspaceJob::Delete { workspace, discard } => WorkspaceDone::Deleted {
            removal: backends.delete(&workspace, discard),
            workspace,
        },
    }
}

/// A refusal the caller of a create reads.
pub(crate) fn refused(code: wire::ErrorCode, message: String) -> PlanRefusal {
    PlanRefusal::Refused(wire::Error {
        code: code as i32,
        message: format!("starting in a new workspace: {message}"),
        details: Vec::new(),
    })
}

/// Runs git in `cwd`, its output trimmed, or what it said on failure.
pub(crate) fn git(cwd: &Path, args: &[&str]) -> Result<String, String> {
    git_with(cwd, &[], args)
}

fn git_with(cwd: &Path, env: &[(&str, &Path)], args: &[&str]) -> Result<String, String> {
    let output = Command::new(git_facts::program())
        .args(args)
        .envs(env.iter().copied())
        .current_dir(cwd)
        .stdin(Stdio::null())
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .map_err(|error| format!("running git: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    } else {
        let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(format!("git {}: {said}", args.join(" ")))
    }
}

/// The working tree `folder` is in, when it is in one.
pub(crate) fn toplevel(folder: &Path) -> Option<PathBuf> {
    git(folder, &["rev-parse", "--show-toplevel"])
        .ok()
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)
}

/// The main checkout of the repository `folder` is in, or the repository
/// itself when that is bare. A worktree is removed from there: git will not
/// remove the one it runs in.
pub(crate) fn main_of(folder: &Path) -> Result<PathBuf, String> {
    let common = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    let common = PathBuf::from(git(folder, &common)?);
    Ok(match (common.file_name(), common.parent()) {
        (Some(name), Some(main)) if name == ".git" => main.to_owned(),
        _ => common,
    })
}

/// The branch checked out in `path`, if one is.
pub(crate) fn branch_of(path: &Path) -> Option<String> {
    git(path, &["symbolic-ref", "--quiet", "--short", "HEAD"]).ok()
}

/// Whether nothing in the working tree at `path` is changed or untracked.
/// Explicit flags, as wt's own check has, since a repository's
/// `status.showUntrackedFiles=no` would hide files a forced removal then
/// deletes. Ignored files are not changes; [`ignored`] says which of them
/// are work.
pub(crate) fn clean(path: &Path) -> bool {
    let status = [
        "status",
        "--porcelain",
        "--untracked-files=normal",
        "--ignore-submodules=none",
    ];
    git(path, &status).is_ok_and(|status| status.is_empty())
}

/// What would make the worktree at `path`, set up by `set_up`, again, when
/// its going would lose nothing. Besides changes and ignored files that are
/// work, two things have no other home than the worktree: commits on no
/// branch, as in the middle of a rebase, and a submodule's own repository.
pub(crate) fn inspect(
    path: &Path,
    by_wt: bool,
    set_up: Option<SystemTime>,
) -> Option<TidiedWorktree> {
    let branch = branch_of(path)?;
    let git_dir = git(path, &["rev-parse", "--absolute-git-dir"]).ok()?;
    let main = main_of(path).ok()?;
    if !clean(path)
        || Path::new(&git_dir).join("modules").exists()
        || ignored::holds_work(git(path, &ignored::LIST), path, &main, set_up)
    {
        return None;
    }
    Some(TidiedWorktree {
        path: path.to_string_lossy().into_owned(),
        by_wt,
        repository: main.to_string_lossy().into_owned(),
        branch,
        head: commit(path, "HEAD")?,
        interrupted: true,
    })
}

/// When the file `mark` in the private git directory of the worktree at
/// `path` was written.
pub(crate) fn marked_at(path: &Path, mark: &str) -> Option<SystemTime> {
    let mark = git_facts::private_dir(path)?.join(mark);
    mark.metadata().ok()?.modified().ok()
}

/// Whether part of the worktree at `path` is gone, as when removing it
/// stopped halfway. When git cannot say, it is not.
pub(crate) fn broken(path: &Path) -> bool {
    git_facts::private_dir(path).is_none()
        || git(path, &["ls-files", "--deleted"]).is_ok_and(|gone| !gone.is_empty())
}

/// Clears the way for a worktree to be made again. What an interrupted
/// removal or remaking left at its path goes if there is nothing in it but
/// what will be there again, and is otherwise moved aside, whole, for its
/// person to look through. Anything else there was put there by a person:
/// it stays, and is an error.
fn clear_rest(tidied: &TidiedWorktree) -> Result<(), String> {
    let (path, repository) = (Path::new(&tidied.path), Path::new(&tidied.repository));
    if path.symlink_metadata().is_ok() {
        if !tidied.interrupted {
            return Err(format!("{} already exists", path.display()));
        }
        if only_rest(repository, tidied)
            && let Err(error) = os::fs::remove_patiently(path, crate::install::REMOVAL_PATIENCE)
        {
            tracing::warn!(path = %path.display(), %error, "removing half a worktree failed");
        }
        if path.symlink_metadata().is_ok() {
            let aside = (1..100)
                .map(|count| PathBuf::from(format!("{}.interrupted-{count}", tidied.path)))
                .find(|aside| aside.symlink_metadata().is_err())
                .ok_or_else(|| format!("{} is in the way", path.display()))?;
            std::fs::rename(path, &aside)
                .map_err(|error| format!("moving {} aside: {error}", path.display()))?;
            tracing::warn!(from = %path.display(), to = %aside.display(), "moved half a worktree aside");
        }
    }
    // Git may still count the worktree as there, and hold its branch for it.
    // Twice forced, as one git had not finished adding is locked. There is
    // nothing to remove when it was not interrupted, which is an error.
    let _ = git(
        repository,
        &["worktree", "remove", "--force", "--force", &tidied.path],
    );
    Ok(())
}

/// Whether what is at an interrupted worktree's path is only part of its
/// commit, and ignored files that are not work. Read through the
/// repository, since the worktree's own git directory and index may be gone
/// or not there yet.
fn only_rest(repository: &Path, tidied: &TidiedWorktree) -> bool {
    let path = Path::new(&tidied.path);
    let common = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    let Ok(common) = git(repository, &common) else {
        return false;
    };
    let index = std::env::temp_dir().join(format!("amux-index-{}", Uuid::new_v4()));
    let env = [
        ("GIT_DIR", Path::new(&common)),
        ("GIT_WORK_TREE", path),
        ("GIT_INDEX_FILE", &index),
    ];
    let git = |args: &[&str]| git_with(path, &env, args);
    let head = commit(repository, &format!("refs/heads/{}", tidied.branch))
        .unwrap_or_else(|| tidied.head.clone());
    let nothing = |args: &[&str]| git(args).is_ok_and(|said| said.is_empty());
    let only = git(&["read-tree", &head]).is_ok()
        && nothing(&[
            "diff",
            "--name-only",
            "--diff-filter=d",
            "--ignore-submodules=none",
        ])
        && nothing(&["ls-files", "--others", "--exclude-standard"])
        && !ignored::holds_work(git(&ignored::LIST), path, repository, None);
    let _ = std::fs::remove_file(&index);
    only
}

/// Puts back the branch of a worktree about to be made again, if it went
/// with it, having no commits of its own.
pub(crate) fn restore_branch(repository: &Path, tidied: &TidiedWorktree) -> Result<(), String> {
    if commit(repository, &format!("refs/heads/{}", tidied.branch)).is_none() {
        git(repository, &["branch", &tidied.branch, &tidied.head])?;
    }
    Ok(())
}

/// `path` with its longest existing ancestor made canonical, so a folder
/// about to be made is named as it will be once it exists.
pub(crate) fn canonical_beyond(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut ancestor = path;
    loop {
        if let Ok(canonical) = canonical(ancestor) {
            return rest
                .iter()
                .rev()
                .fold(canonical, |path, part| path.join(part));
        }
        match (ancestor.parent(), ancestor.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                ancestor = parent;
            }
            _ => return path.to_owned(),
        }
    }
}

/// How long a fetch may take before what was fetched last is used instead.
const FETCH_PATIENCE: Duration = Duration::from_secs(60);

/// Fetches `from` of the repository's `origin` into the ref `to`. It asks
/// nobody for a password: there is nobody at the daemon's terminal.
fn fetch(repository: &Path, from: &str, to: &str) -> Result<(), String> {
    let refspec = format!("+{from}:{to}");
    let mut fetching = Command::new(git_facts::program())
        .args(["fetch", "--quiet", "--no-tags", "--no-write-fetch-head"])
        .args(["origin", &refspec])
        .current_dir(repository)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .spawn()
        .map_err(|error| format!("running git: {error}"))?;
    let started = Instant::now();
    let status = loop {
        match fetching.try_wait().map_err(|error| error.to_string())? {
            Some(status) => break status,
            None if started.elapsed() > FETCH_PATIENCE => {
                let _ = fetching.kill();
                let _ = fetching.wait();
                return Err(format!("fetching {from} from origin took too long"));
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    if status.success() {
        return Ok(());
    }
    let mut said = String::new();
    if let Some(mut stderr) = fetching.stderr.take() {
        let _ = stderr.read_to_string(&mut said);
    }
    Err(format!("fetching {from} from origin: {}", said.trim()))
}

/// The commit `name` names, when there is one.
fn commit(repository: &Path, name: &str) -> Option<String> {
    let name = format!("{name}^{{commit}}");
    git(repository, &["rev-parse", "--verify", "--quiet", &name]).ok()
}

/// The commit a new branch of the repository `folder` is in starts from,
/// fetched first when `origin` is where it is. Offline, what was fetched
/// last serves for a branch.
pub(crate) fn start_commit(folder: &Path, from: &StartFrom) -> Result<String, String> {
    match from {
        StartFrom::Checkout => {
            commit(folder, "HEAD").ok_or_else(|| "nothing is checked out to start from".to_owned())
        }
        StartFrom::DefaultBranch => {
            let name = default_branch(folder)
                .ok_or_else(|| "the repository has no default branch".to_owned())?;
            let fetched = fetch_branch(folder, &name);
            commit(folder, &format!("refs/remotes/origin/{name}"))
                .or_else(|| commit(folder, &format!("refs/heads/{name}")))
                .ok_or_else(|| no_branch(&name, fetched))
        }
        StartFrom::Branch(name) => {
            let fetched = fetch_branch(folder, name);
            let theirs = commit(folder, &format!("refs/remotes/origin/{name}"));
            let own = commit(folder, &format!("refs/heads/{name}"));
            match (own, theirs) {
                // Ahead of origin's: it has commits not pushed yet.
                (Some(own), Some(theirs))
                    if git(folder, &["merge-base", "--is-ancestor", &theirs, &own]).is_ok() =>
                {
                    Ok(own)
                }
                (own, theirs) => theirs.or(own).ok_or_else(|| no_branch(name, fetched)),
            }
        }
        StartFrom::PullRequest(number) => {
            // Under a ref of amux's own, so its commits count as kept
            // elsewhere and a branch nobody added to goes with its worktree.
            let kept = format!("refs/amux/pull/{number}");
            fetch(folder, &format!("refs/pull/{number}/head"), &kept)?;
            commit(folder, &kept).ok_or_else(|| format!("pull request {number} has no commits"))
        }
    }
}

fn fetch_branch(repository: &Path, name: &str) -> Result<(), String> {
    git(repository, &["remote", "get-url", "origin"])?;
    fetch(
        repository,
        &format!("refs/heads/{name}"),
        &format!("refs/remotes/origin/{name}"),
    )
}

fn no_branch(name: &str, fetched: Result<(), String>) -> String {
    let why = fetched.err().map(|why| format!(": {why}"));
    format!("there is no branch {name}{}", why.unwrap_or_default())
}

/// The repository's default branch: `origin`'s, else `main` or `master`,
/// whichever there is.
fn default_branch(repository: &Path) -> Option<String> {
    let origin = [
        "symbolic-ref",
        "--quiet",
        "--short",
        "refs/remotes/origin/HEAD",
    ];
    if let Ok(named) = git(repository, &origin) {
        return named.strip_prefix("origin/").map(str::to_owned);
    }
    ["main", "master"]
        .into_iter()
        .find(|name| {
            commit(repository, &format!("refs/heads/{name}")).is_some()
                || commit(repository, &format!("refs/remotes/origin/{name}")).is_some()
        })
        .map(str::to_owned)
}

/// What `folder` has checked out, and where a branch made from it starts:
/// the branch it is on, and the commit a new branch starts from when that
/// is not the repository's default branch, which a new branch instead
/// takes as freshly fetched. A repository with no `origin` has no default
/// to fetch, so a new branch starts from the folder's commit.
// out of scope on Windows: wt
#[cfg(all(unix, not(any(target_os = "ios", target_os = "android"))))]
pub(crate) fn branch_start(folder: &Path) -> (Option<String>, Option<String>) {
    let branch = git(folder, &["symbolic-ref", "--quiet", "--short", "HEAD"]).ok();
    let default = git(
        folder,
        &[
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ],
    )
    .ok()
    .and_then(|origin| origin.strip_prefix("origin/").map(str::to_owned));
    if branch.is_some() && branch == default {
        return (branch, None);
    }
    let head = git(
        folder,
        &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
    )
    .ok();
    (branch, head)
}

/// Deletes `branch` from the repository at `main` when it has no commits of
/// its own, by the rule a delete's warning also counts with
/// ([`git_facts::branch_own_commits`]): its tip is reachable from another
/// ref. Neither git nor wt records where a branch started, and the base
/// moves, so reachability is the only test that works.
pub(crate) fn delete_if_empty(main: &Path, branch: &str) -> Result<bool, String> {
    let own = git_facts::branch_own_commits(main, branch).map_err(|error| error.to_string())?;
    if !git_facts::branch_goes(own) {
        return Ok(false);
    }
    git(main, &["branch", "-D", branch])?;
    Ok(true)
}

#[cfg(test)]
mod tests;

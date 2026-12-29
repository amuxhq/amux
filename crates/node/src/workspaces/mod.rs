//! The workspaces agents run in, and the backends behind them.
//!
//! A workspace is where an agent runs: a plain folder, or a git worktree
//! this host made. Which one a folder is in is read from the disk each time
//! ([`Workspaces::resolve`]), never stored: one inside a git worktree this
//! host made (its owner marker says so) is in that worktree; otherwise one
//! inside a repository is in a `folder` workspace at the repository's working
//! tree; otherwise it is a `folder` workspace of its own. A folder that no
//! longer exists is a `folder` workspace at its path as written.
//!
//! A [`Maker`] plans, makes and removes the workspaces of one kind. A
//! `folder` workspace has none: it is never made or removed.
//!
//! "Made by this host" lives with the workspace, so it survives store
//! resets: a git worktree carries `amux-owner` in its private git directory,
//! holding the host's id. A workspace another host made is hand-made to this
//! one.
//!
//! Everything here blocks on git and the file system: the driver calls it
//! off the core's thread.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use daemon_core::workspaces::{
    Key, Kind, Plan, PlanRefusal, Planned, Removal, Resolved, StartFrom, WorkspaceDone,
    WorkspaceJob,
};
use uuid::Uuid;

use crate::plain_paths::canonical;

mod clear;
pub(crate) mod git;
pub(crate) mod needs;

pub use git::WORKTREES;

/// What makes and removes the workspaces of one kind.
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
    /// Makes the workspace by its plan, owned by this host, and says what a
    /// worktree got.
    fn make(&self, workspace: &Key, plan: &Plan) -> Result<wire::MadeWorktree, String>;
    /// Removes it: one with changes and no `discard` is kept and no longer
    /// this host's.
    fn delete(&self, workspace: &Key, discard: bool) -> Removal;
    /// The workspaces of this kind this host made, as they say on disk.
    fn owned(&self) -> Vec<Key>;
}

/// One profile's backends.
pub struct Workspaces {
    git: git::GitBackend,
    /// On a sandbox, what makes the checkout it is for.
    checkout: Option<Arc<dyn Maker>>,
    /// Held while cleared folders are deleted, so the disk does one
    /// worktree's at a time.
    deleting: Mutex<()>,
}

impl Workspaces {
    /// The backends of the host `host`: git worktrees under `worktrees`, by
    /// repository then name.
    pub fn new(host: Uuid, worktrees: PathBuf) -> Self {
        Self {
            git: git::GitBackend::new(host, worktrees),
            checkout: None,
            deleting: Mutex::default(),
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
        match kind {
            Kind::Folder => None,
            Kind::Git => Some(&self.git),
            Kind::Checkout => self.checkout.as_deref(),
        }
    }

    /// Plans a new worktree named `name` of the repository `folder` is in.
    /// Its branch starts at `from`, which is fetched as it is made.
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
    /// agent: one this host made, or any under the
    /// installation's worktrees, the old path's included, which mark none.
    pub fn made_by_amux(&self, folder: &Path) -> bool {
        self.git.holds(folder)
            || folder
                .to_str()
                .is_some_and(|text| self.resolve(text).made_here)
    }

    /// Every workspace this host made, of every kind.
    pub fn owned(&self) -> Vec<Key> {
        self.git.owned()
    }

    pub fn make(&self, workspace: &Key, plan: &Plan) -> Result<wire::MadeWorktree, String> {
        match self.maker(workspace.kind) {
            Some(maker) => maker.make(workspace, plan),
            None => Err(format!("this host makes no {:?} workspace", workspace.kind)),
        }
    }

    pub fn delete(&self, workspace: &Key, discard: bool) -> Removal {
        self.maker(workspace.kind)
            .map_or(Removal::Kept, |maker| maker.delete(workspace, discard))
    }

    /// Moves the heavy build folders out of a worktree this host made, for
    /// [`Workspaces::delete_cleared`] to delete.
    pub fn clear(&self, workspace: &Key) -> Result<(), String> {
        let resolved = self.resolve(&workspace.id);
        if resolved.workspace != *workspace || !resolved.made_here {
            return Err("it is not this host's any more".to_owned());
        }
        let home = os::paths::home_dir().unwrap_or_default();
        clear::set_aside(Path::new(&workspace.id), &home)
    }

    /// Deletes what was cleared from the worktree, now or by a daemon that
    /// ended before it could.
    pub fn delete_cleared(&self, workspace: &Key) {
        let _one = self.deleting.lock().unwrap();
        clear::delete(Path::new(&workspace.id));
    }
}

/// Runs one of the core's workspace jobs, blocking, and says what it came
/// to.
pub fn run(backends: &Workspaces, job: WorkspaceJob) -> WorkspaceDone {
    match job {
        WorkspaceJob::Plan { folder, name, from } => {
            WorkspaceDone::Planned(backends.plan(Path::new(&folder), &name, &from))
        }
        WorkspaceJob::Resolve { folder } => WorkspaceDone::Resolved {
            resolved: backends.resolve(&folder),
            folder,
        },
        WorkspaceJob::Owned => WorkspaceDone::Owned(backends.owned()),
        WorkspaceJob::Make { workspace, plan } => {
            let made = backends.make(&workspace, &plan);
            WorkspaceDone::Made {
                workspace,
                worktree: made.clone().unwrap_or_default(),
                result: made.map(drop),
            }
        }
        WorkspaceJob::Delete { workspace, discard } => WorkspaceDone::Deleted {
            removal: backends.delete(&workspace, discard),
            workspace,
        },
        WorkspaceJob::Clear { workspace } => WorkspaceDone::Cleared {
            result: backends.clear(&workspace),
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
    let output = Command::new(git_facts::program())
        .args(args)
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
pub(crate) fn default_branch(repository: &Path) -> Option<String> {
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

/// The branch `folder` has checked out.
fn checked_out(folder: &Path) -> Option<String> {
    git(folder, &["symbolic-ref", "--quiet", "--short", "HEAD"]).ok()
}

/// Deletes `branch` from the repository at `main` when it has no commits of
/// its own, by the rule a delete's warning also counts with
/// ([`git_facts::branch_own_commits`]): its tip is reachable from another
/// ref. Git does not record where a branch started, and the base moves, so
/// reachability is the only test that works.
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

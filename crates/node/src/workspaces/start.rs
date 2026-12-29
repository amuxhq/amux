//! The commit a new branch starts from, and the fetches that bring it from
//! `origin`. How long a start from the default
//! branch waits for one is [`daemon_core::workspaces::latest`]'s to say.
//!
//! A fetch moves only refs of `origin`'s and of amux's own, never a branch or
//! a file of anybody's working tree, so one that ends after its agent has
//! begun changes nothing under it.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_dir::Clock;
use daemon_core::workspaces::StartFrom;
use daemon_core::workspaces::latest::waits;

use super::{commit, default_branch, git};

/// When the last fetch of the repository's default branch ended, in its
/// common git directory: every profile here, and every worktree, starts from
/// what it brought.
const FETCHED: &str = "amux-fetched";

/// How long a fetch may take. A branch or pull request that was named is what
/// the work is about, so that is waited for as long.
const FETCH_ENDS: Duration = Duration::from_secs(60);

/// The commit a new branch of the repository `folder` is in starts from.
/// Where `origin` is slow or cannot be reached, what was fetched last serves
/// for a branch.
pub(crate) fn start_commit(
    folder: &Path,
    from: &StartFrom,
    clock: &Arc<dyn Clock>,
) -> Result<String, String> {
    match from {
        StartFrom::Checkout => {
            commit(folder, "HEAD").ok_or_else(|| "nothing is checked out to start from".to_owned())
        }
        StartFrom::DefaultBranch => {
            let name = default_branch(folder)
                .ok_or_else(|| "the repository has no default branch".to_owned())?;
            let there = || {
                commit(folder, &format!("refs/remotes/origin/{name}"))
                    .or_else(|| commit(folder, &format!("refs/heads/{name}")))
            };
            let mut fetched = Ok(());
            if let Some(patience) = waits(fetched_ms(folder), clock.now_ms()) {
                let fetching = fetches_default(folder, &name, clock);
                match within(fetching, patience, clock) {
                    Ok(ended) => fetched = ended,
                    Err(fetching) if there().is_none() => {
                        fetched = fetching.blocking_recv().unwrap_or(Ok(()));
                    }
                    Err(_) => {}
                }
            }
            there().ok_or_else(|| no_branch(&name, fetched))
        }
        StartFrom::Branch(name) => latest_of(folder, name),
        StartFrom::PullRequest(number) => {
            // Under a ref of amux's own, so its commits count as kept
            // elsewhere and a branch nobody added to goes with its worktree.
            let kept = format!("refs/amux/pull/{number}");
            fetch(folder, &format!("refs/pull/{number}/head"), &kept)?;
            commit(folder, &kept).ok_or_else(|| format!("pull request {number} has no commits"))
        }
    }
}

/// The newest commit of the branch `name`, waiting for `origin`'s as long as
/// a fetch may take.
pub(crate) fn latest_of(folder: &Path, name: &str) -> Result<String, String> {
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

type Fetching = tokio::sync::oneshot::Receiver<Result<(), String>>;

/// Fetches the default branch on a thread of its own, which finishes whether
/// or not it is still waited for.
fn fetches_default(folder: &Path, name: &str, clock: &Arc<dyn Clock>) -> Fetching {
    let (ends, fetching) = tokio::sync::oneshot::channel();
    let (folder, name, clock) = (folder.to_owned(), name.to_owned(), clock.clone());
    std::thread::spawn(move || {
        let fetched = fetch_branch(&folder, &name);
        match &fetched {
            Ok(()) => just_fetched(&folder, &*clock),
            Err(why) => tracing::info!(why, "a new branch may not start from the latest"),
        }
        let _ = ends.send(fetched);
    });
    fetching
}

/// What the fetch came to if it ends `within` that long, else itself.
fn within(
    mut fetching: Fetching,
    patience: Duration,
    clock: &Arc<dyn Clock>,
) -> Result<Result<(), String>, Fetching> {
    let until = clock.now_ms() + patience.as_millis() as i64;
    let waiting = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build();
    let ended = match waiting {
        Ok(waiting) => waiting.block_on(async {
            tokio::select! {
                biased;
                ended = &mut fetching => Some(ended),
                () = clock.sleep_until(until) => None,
            }
        }),
        Err(_) => None,
    };
    match ended {
        Some(ended) => Ok(ended.unwrap_or_else(|_| Err("the fetch was cut short".to_owned()))),
        None => Err(fetching),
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
            None if started.elapsed() > FETCH_ENDS => {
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

fn fetched_at(folder: &Path) -> Option<PathBuf> {
    let look = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    Some(Path::new(&git(folder, &look).ok()?).join(FETCHED))
}

fn fetched_ms(folder: &Path) -> Option<i64> {
    let held = std::fs::read_to_string(fetched_at(folder)?).ok()?;
    held.trim().parse().ok()
}

/// The repository at `folder` has what `origin` has now, by a fetch or
/// because it was just cloned.
pub(crate) fn just_fetched(folder: &Path, clock: &dyn Clock) {
    let kept = fetched_at(folder).map(|at| std::fs::write(at, clock.now_ms().to_string()));
    if let Some(Err(error)) = kept {
        tracing::warn!(%error, "keeping when a fetch ended failed, so the next start fetches again");
    }
}

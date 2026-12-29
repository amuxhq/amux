//! Git as the person set it up, run on the calling thread: for what is done to
//! a repository for them, such as a clone, a fetch or a new worktree. Their
//! filters and sign-ins have to work there, so nothing of what the rest of
//! this crate pins is.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::program;

/// Runs git in `cwd`, its output trimmed, or what it said on failure.
pub fn git(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program())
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
pub fn toplevel(folder: &Path) -> Option<PathBuf> {
    git(folder, &["rev-parse", "--show-toplevel"])
        .ok()
        .filter(|root| !root.is_empty())
        .map(PathBuf::from)
}

/// The commit `name` names, when there is one.
pub fn commit(repository: &Path, name: &str) -> Option<String> {
    let name = format!("{name}^{{commit}}");
    git(repository, &["rev-parse", "--verify", "--quiet", &name]).ok()
}

/// The repository's default branch: `origin`'s, else `main` or `master`,
/// whichever there is.
pub fn default_branch(repository: &Path) -> Option<String> {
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

//! How one file compares with the main branch where the repository came from,
//! as that is now: an agent can commit to its own branch, and to its own
//! `main`.

use std::path::Path;
use std::time::Duration;

use crate::{GitError, answer, command, finished, working_tree};

/// The longest asking the remote takes. Whoever waits is about to ask a person
/// something, who can read the file for themselves.
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgainstMain {
    /// As it is there, or as it was where this branch left it.
    Same,
    /// This branch, or the person's own folder, has it otherwise.
    Changed,
    /// Nothing that was committed here has it.
    NotInGit,
    /// The remote was not reached, or there is none.
    Unknown,
}

/// Compares the file at `path`, which is under `folder`, a working tree's or
/// one in no repository. Neither is resolved: a link is compared as the link
/// Git keeps.
pub async fn against_main(folder: &Path, path: &Path) -> AgainstMain {
    let Some((root, _)) = working_tree(folder) else {
        return AgainstMain::NotInGit;
    };
    let Some(name) = path.strip_prefix(&root).ok().and_then(Path::to_str) else {
        return AgainstMain::Unknown;
    };
    let name = name.replace('\\', "/");
    match blob(&root, "HEAD", &name).await {
        Ok(Some(_)) => {}
        Ok(None) => return AgainstMain::NotInGit,
        Err(_) => return AgainstMain::Unknown,
    }
    let main = tokio::time::timeout(PATIENCE, fetched_main(&root)).await;
    let Some(main) = main.ok().flatten() else {
        return AgainstMain::Unknown;
    };
    let Some(here) = here(path) else {
        return AgainstMain::Unknown;
    };
    let is_as_in = async |commit: &str| {
        let there = blob(&root, commit, &name).await.ok().flatten();
        there.is_some_and(|there| lines(&there) == lines(&here))
    };
    if is_as_in(&main).await {
        return AgainstMain::Same;
    }
    // Main went on without this branch, which left the file alone.
    let left = answer(&root, &["merge-base", "HEAD", &main]).await;
    match left.ok().flatten() {
        Some(left) if is_as_in(&left).await => AgainstMain::Same,
        _ => AgainstMain::Changed,
    }
}

/// What Git would keep of it: a file's bytes, or where a link leads.
fn here(path: &Path) -> Option<Vec<u8>> {
    if std::fs::symlink_metadata(path).ok()?.is_symlink() {
        let leads = std::fs::read_link(path).ok()?;
        return Some(leads.to_str()?.replace('\\', "/").into_bytes());
    }
    std::fs::read(path).ok()
}

/// Without the ends of lines that a checkout on Windows gives them.
fn lines(bytes: &[u8]) -> Vec<&[u8]> {
    let text = bytes.split(|byte| *byte == b'\n');
    text.map(|line| line.strip_suffix(b"\r").unwrap_or(line))
        .collect()
}

async fn blob(root: &Path, commit: &str, name: &str) -> Result<Option<Vec<u8>>, GitError> {
    let mut reads = command(
        root,
        None,
        &["cat-file", "blob", &format!("{commit}:{name}")],
    );
    // An agent could have another put in its place.
    reads.env("GIT_NO_REPLACE_OBJECTS", "1");
    let read = finished(reads, None).await?;
    Ok(read.status.success().then_some(read.stdout))
}

/// The commit the remote's main branch is at now, there to be read.
async fn fetched_main(root: &Path) -> Option<String> {
    let there = at_the_remote(root, &["ls-remote", "origin", "HEAD"]).await?;
    let commit = there.split_whitespace().next()?.to_owned();
    let kept = format!("{commit}^{{commit}}");
    if let Ok(Some(_)) = answer(root, &["rev-parse", "--verify", "--quiet", &kept]).await {
        return Some(commit);
    }
    // Only what it is made of: no branch of the person's moves.
    let fetch = [
        "fetch",
        "--quiet",
        "--no-tags",
        "--no-write-fetch-head",
        "--refmap=",
        "origin",
        "HEAD",
    ];
    at_the_remote(root, &fetch).await?;
    Some(commit)
}

/// What git says to `args`, which reach the remote. It asks nobody for a
/// password.
async fn at_the_remote(root: &Path, args: &[&str]) -> Option<String> {
    let mut asks = command(root, None, args);
    asks.env("GIT_TERMINAL_PROMPT", "0");
    let said = finished(asks, None).await.ok()?;
    let said = said.status.success().then_some(said.stdout)?;
    Some(String::from_utf8_lossy(&said).into_owned())
}

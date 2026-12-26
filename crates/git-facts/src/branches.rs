//! The branches a repository has, here and as its origin was last seen.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use super::{GitError, blocking, text};

/// The most commits looked through for those that were never pushed.
const MOST_UNPUSHED: &str = "--max-count=10000";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Branch {
    /// Its newest commit's time, in seconds: the newer of here and origin.
    pub worked_at: i64,
    /// Its commit here, where it is a branch here.
    pub here: Option<String>,
    /// Its commit on origin, as last fetched.
    pub origin: Option<String>,
    /// Commits it has here that no branch of origin does.
    pub unpushed: u32,
    pub checked_out: bool,
}

/// Every branch of the repository `cwd` is in, by name. `checked_out` is of
/// the working tree at `cwd`. It blocks and reads no network.
pub fn branches(cwd: &Path) -> Result<BTreeMap<String, Branch>, GitError> {
    const HERE: &str = "refs/heads/";
    const ORIGIN: &str = "refs/remotes/origin/";
    let format =
        "--format=%(refname)%09%(HEAD)%09%(objectname)%09%(committerdate:unix)%09%(symref)";
    let listed = blocking::checked(cwd, &["for-each-ref", format, HERE, ORIGIN], None)?;
    let mut branches: BTreeMap<String, Branch> = BTreeMap::new();
    for line in String::from_utf8_lossy(&listed).lines() {
        let mut parts = line.split('\t');
        let mut next = || parts.next().unwrap_or_default();
        let (name, head, commit, at, points_to) = (next(), next(), next(), next(), next());
        // `origin/HEAD` only names another.
        if !points_to.is_empty() {
            continue;
        }
        let commit = Some(commit.to_owned());
        let branch = if let Some(name) = name.strip_prefix(HERE) {
            let branch = branches.entry(name.to_owned()).or_default();
            branch.here = commit;
            branch.checked_out = head == "*";
            branch
        } else if let Some(name) = name.strip_prefix(ORIGIN) {
            let branch = branches.entry(name.to_owned()).or_default();
            branch.origin = commit;
            branch
        } else {
            continue;
        };
        branch.worked_at = branch.worked_at.max(at.parse().unwrap_or_default());
    }
    count_unpushed(cwd, &mut branches)?;
    Ok(branches)
}

fn count_unpushed(cwd: &Path, branches: &mut BTreeMap<String, Branch>) -> Result<(), GitError> {
    // With nothing known of origin, nothing is known not to be there.
    let any_there = branches.values().any(|branch| branch.origin.is_some());
    let differs = |branch: &Branch| branch.here.is_some() && branch.here != branch.origin;
    if !any_there || !branches.values().any(differs) {
        return Ok(());
    }
    // All of them in one walk: a repository may have hundreds of branches.
    let args = [
        "rev-list",
        "--parents",
        MOST_UNPUSHED,
        "--branches",
        "--not",
        "--remotes=origin",
    ];
    let walked = text(&blocking::checked(cwd, &args, None)?);
    let parents: HashMap<&str, Vec<&str>> = walked
        .lines()
        .filter_map(|line| {
            let mut commits = line.split(' ');
            Some((commits.next()?, commits.collect()))
        })
        .collect();
    for branch in branches.values_mut() {
        let Some(tip) = &branch.here else { continue };
        let mut seen = HashSet::new();
        let mut next = vec![tip.as_str()];
        while let Some(commit) = next.pop() {
            if let Some(parents) = parents.get(commit)
                && seen.insert(commit)
            {
                next.extend(parents);
            }
        }
        branch.unpushed = seen.len().try_into().unwrap_or(u32::MAX);
    }
    Ok(())
}

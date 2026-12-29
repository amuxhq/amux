//! The repository on a machine that is only a sandbox: checking it out for the
//! task, and finding what of the work there no remote has.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agent_dir::Clock;
use git_facts::configured::{default_branch, git};
use git_facts::start;
use sha2::{Digest as _, Sha256};
use wire::{SandboxRepository, UnpushedWork};
use workspace_core::StartFrom;

use crate::disk::disk;
use crate::scripts::hex;

/// Where a machine that is only a sandbox keeps the repository. One place
/// for every sandbox of a repository: Claude Code files its conversations
/// by folder.
pub fn work_folder() -> PathBuf {
    disk().join("work")
}

/// Where the repository goes in `work`.
pub fn checkout(work: &Path, repository: &SandboxRepository) -> Result<PathBuf, String> {
    let address = &repository.address;
    let name = address
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty() && !name.starts_with('.'));
    let name = name.ok_or_else(|| format!("{address} is no repository's address"))?;
    Ok(work.join(name))
}

/// The repository's default branch as it is now, on no branch of its own.
pub fn check_out_alone(
    work: &Path,
    repository: &SandboxRepository,
    clock: &dyn Clock,
) -> Result<PathBuf, String> {
    let folder = clone(work, repository, clock)?;
    let main = default_branch(&folder).ok_or("the repository has no default branch")?;
    // Many sandboxes are to start from what comes of this, so it waits.
    let commit = start::latest_of(&folder, &main)?;
    let switch = [
        "switch",
        "--quiet",
        "--detach",
        "--discard-changes",
        &commit,
    ];
    git(&folder, &switch)?;
    Ok(folder)
}

/// Git's own reason among what it `said`, which names its command and every
/// step before the one that failed.
fn gits_line(said: &str) -> &str {
    let fatal = |line| str::find(line, "fatal: ").map(|at| &line[at..]);
    let last = || said.lines().last().unwrap_or_default();
    said.lines().rev().find_map(fatal).unwrap_or_else(last)
}

/// A repository that cannot be cloned. GitHub answers for one that is not
/// there as it does for one that is nobody's business.
fn not_cloned(address: &str, said: &str) -> String {
    const NOT_THERE: [&str; 3] = [
        "not found",
        "could not read Username",
        "Authentication failed",
    ];
    match NOT_THERE.iter().any(|it| said.contains(it)) {
        true => format!(
            "There is no repository {address}, or the GitHub sign-in shared with sandboxes \
             can’t see it."
        ),
        false => format!("{address} couldn’t be cloned.\n{}", gits_line(said)),
    }
}

/// Why nothing starts `from` there.
fn not_started_from(address: &str, from: &StartFrom, said: &str) -> String {
    let named = match from {
        StartFrom::Branch(name) => format!("branch {name}"),
        StartFrom::PullRequest(number) => format!("pull request {number}"),
        StartFrom::Checkout | StartFrom::DefaultBranch => return said.to_owned(),
    };
    match said.contains("couldn't find remote ref") {
        true => format!("There is no {named} in {address}."),
        false => format!(
            "The {named} of {address} couldn’t be fetched.\n{}",
            gits_line(said)
        ),
    }
}

/// The repository, cloned if it is not there.
fn clone(
    work: &Path,
    repository: &SandboxRepository,
    clock: &dyn Clock,
) -> Result<PathBuf, String> {
    let address = &repository.address;
    let folder = checkout(work, repository)?;
    if !folder.join(".git").exists() {
        std::fs::create_dir_all(work)
            .map_err(|error| format!("making {}: {error}", work.display()))?;
        // Cloned aside, so half a clone is never taken for one.
        let partial = work.join(".partial");
        let _ = std::fs::remove_dir_all(&partial);
        let url = format!("https://{address}.git");
        let into = partial.display().to_string();
        // All of its history, but of large files only what is checked out.
        let filter = "--filter=blob:limit=1m";
        git(
            work,
            &["clone", "--quiet", "--no-checkout", filter, &url, &into],
        )
        .map_err(|said| not_cloned(address, &said))?;
        std::fs::rename(&partial, &folder)
            .map_err(|error| format!("putting the clone in place: {error}"))?;
        start::just_fetched(&folder, clock);
    }
    Ok(folder)
}

/// What the clone's own Git settings keep the task's branch under, once it is
/// checked out.
const CHECKED_OUT: &str = "amux.checked-out";

/// The repository, cloned if it is not there, on a branch of its own.
pub fn check_out(
    work: &Path,
    repository: &SandboxRepository,
    branch: &str,
    from: &StartFrom,
    clock: &Arc<dyn Clock>,
) -> Result<PathBuf, String> {
    let folder = clone(work, repository, &**clock)?;
    for (key, value) in [
        ("user.name", &repository.git_name),
        ("user.email", &repository.git_email),
    ] {
        if !value.is_empty() {
            git(&folder, &["config", key, value])?;
        }
    }
    if git(&folder, &["config", "--get", CHECKED_OUT]).as_deref() == Ok(branch) {
        // By an earlier try: whatever was done since stays as it is.
        return Ok(folder);
    }
    let commit = start::start_commit(&folder, from, clock)
        .map_err(|said| not_started_from(&repository.address, from, &said))?;
    // What setting it up changed on a disk that was copied is nobody's work,
    // and a branch of that name is the clone's own.
    let switch = [
        "switch",
        "--quiet",
        "--discard-changes",
        "--force-create",
        branch,
        &commit,
    ];
    git(&folder, &switch)?;
    // The clone's own follows origin's, where nobody means this one to go.
    let _ = git(&folder, &["branch", "--quiet", "--unset-upstream", branch]);
    git(&folder, &["config", CHECKED_OUT, branch])?;
    Ok(folder)
}

/// The working tree `folder` is in, or was in where it is gone.
fn tree_of(folder: &Path) -> Option<PathBuf> {
    let tree = folder.ancestors().find(|at| at.join(".git").exists())?;
    os::fs::canonical(tree).ok()
}

/// Whether what is at `path` is programs', which can be had again: they keep
/// what they install and download there, clones among it.
fn is_programs(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default();
    let is_gos = || name == "go" && path.join("pkg/mod").is_dir();
    name.to_string_lossy().starts_with('.') || name == "node_modules" || is_gos()
}

/// Finds the repositories in `folder`, down to `depth` folders below it, and
/// what lies beside them in none. A folder with no repository in it is one
/// such thing, whatever it has. One in another's checkout is that one's
/// business. Answers whether there was any.
fn look_through(folder: &Path, depth: usize, found: &mut Looked) -> bool {
    if let Some(tree) = tree_of(folder) {
        found.trees.insert(tree);
        return true;
    }
    let Some(below) = depth.checked_sub(1) else {
        return false;
    };
    let mut any = false;
    let mut beside = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let (path, of) = (entry.path(), entry.file_type());
        // What a link leads to is not lost by losing the link.
        if is_programs(&path) || of.as_ref().is_ok_and(|of| of.is_symlink()) {
            continue;
        }
        if of.is_ok_and(|of| of.is_dir()) {
            if look_through(&path, below, found) {
                any = true;
                continue;
            }
            if std::fs::read_dir(&path).is_ok_and(|mut inside| inside.next().is_none()) {
                continue;
            }
        }
        beside.push(path);
    }
    if any || depth == DEPTH {
        found.outside_git.extend(beside);
    }
    any
}

/// How far down a person's or an agent's own clone is looked for.
const DEPTH: usize = 3;
/// How many of the files outside Git are named.
const NAMED: usize = 3;

/// Where on the machine there may be work.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Looked {
    pub trees: BTreeSet<PathBuf>,
    /// Files and folders in no working tree.
    pub outside_git: BTreeSet<PathBuf>,
}

/// Where things are put: where the repository is, and the home folder.
fn kept_in() -> impl Iterator<Item = PathBuf> {
    std::iter::once(work_folder()).chain(std::env::home_dir())
}

/// Everything on the machine that may hold work: the working trees of
/// `folders`, where its chats work, and of `known`, where earlier ones did,
/// and whatever is where the repository is or in the home folder.
pub fn look_for_work(folders: &[PathBuf], known: &BTreeSet<PathBuf>) -> Looked {
    let at_work = folders.iter().chain(known);
    let mut found = Looked {
        trees: at_work.filter_map(|folder| tree_of(folder)).collect(),
        ..Looked::default()
    };
    for folder in kept_in() {
        look_through(&folder, DEPTH, &mut found);
    }
    found
}

/// What was on the machine before there was an agent: it came with it, or
/// setting the repository up made it. It is nobody's work.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Before {
    outside_git: BTreeSet<PathBuf>,
    /// Each file that wasn't as Git has it, and what it was like.
    changed: BTreeMap<PathBuf, String>,
}

impl Before {
    /// What is there now.
    pub fn now() -> Before {
        let found = look_for_work(&[], &BTreeSet::new());
        let trees = found.trees.iter();
        // What Git can't say here counts as the agent's.
        let changed = trees.flat_map(|tree| changed(tree).unwrap_or_default());
        Before {
            outside_git: found.outside_git,
            changed: changed
                .filter_map(|(path, git_says)| Some((path.clone(), like(&path, &git_says)?)))
                .collect(),
        }
    }

    pub fn read(kept: &[u8]) -> serde_json::Result<Before> {
        let (outside_git, changed) = serde_json::from_slice(kept)?;
        Ok(Before {
            outside_git,
            changed,
        })
    }

    pub fn kept(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(&(&self.outside_git, &self.changed))
    }

    /// Whether the file at `path`, of which Git says `git_says`, is still as it
    /// was.
    fn has(&self, path: &Path, git_says: &str) -> bool {
        let was = self.changed.get(path);
        was.is_some_and(|was| like(path, git_says).as_ref() == Some(was))
    }
}

/// The files of `tree` that aren't as Git has them, with what it says of each.
fn changed(tree: &Path) -> Result<Vec<(PathBuf, String)>, String> {
    let listed = git(
        tree,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--no-renames",
            "--untracked-files=all",
        ],
    )?;
    let files = listed.split('\0').filter(|line| !line.is_empty());
    let file = |line: &str| {
        // How many words come before a path, which may have spaces in it.
        let before = match line.split(' ').next() {
            Some("1") => 8,
            Some("u") => 10,
            _ => 1,
        };
        let path = line.splitn(before + 1, ' ').last().unwrap_or(line);
        (tree.join(path), line.to_owned())
    };
    Ok(files.map(file).collect())
}

/// All there is to tell a file by, of which Git says `git_says`. None for one
/// that can't be read, and for a repository in this one: what is in that isn't
/// said here.
fn like(path: &Path, git_says: &str) -> Option<String> {
    let holds = match std::fs::symlink_metadata(path) {
        Ok(it) if it.is_symlink() => std::fs::read_link(path).ok()?.display().to_string(),
        Ok(it) if it.is_file() => hex(Sha256::digest(std::fs::read(path).ok()?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        _ => return None,
    };
    Some(format!("{git_says} {holds}"))
}

/// `outside_git` but for what was there `before`.
pub fn outside_git(outside_git: &BTreeSet<PathBuf>, before: &Before) -> Vec<UnpushedWork> {
    let of = |folder: PathBuf| {
        let mut names = outside_git
            .difference(&before.outside_git)
            .filter_map(|path| Some(path.strip_prefix(&folder).ok()?.display().to_string()));
        let first: Vec<String> = names.by_ref().take(NAMED).collect();
        (!first.is_empty()).then(|| UnpushedWork {
            folder: folder.display().to_string(),
            outside_git: (first.len() + names.count()) as u32,
            first_outside_git: first,
            ..UnpushedWork::default()
        })
    };
    kept_in().filter_map(of).collect()
}

/// What `trees`, and the working trees Git made beside them, have that no
/// remote does, but for the files that are as they were `before`. What Git could
/// not say is never taken for nothing.
pub fn unpushed(trees: &BTreeSet<PathBuf>, before: &Before) -> Vec<UnpushedWork> {
    let mut looked = BTreeSet::new();
    let mut found = Vec::new();
    for tree in trees {
        if looked.contains(tree) {
            continue;
        }
        let beside = beside(tree);
        let others = beside.iter().flatten().filter(|at| *at != tree);
        let mut counted = Vec::new();
        for at in std::iter::once(tree).chain(others) {
            looked.insert(at.clone());
            let mut work = UnpushedWork {
                folder: at.display().to_string(),
                ..UnpushedWork::default()
            };
            let nothing = work.clone();
            // They share their branches and stashes, which are said once.
            let said = match &beside {
                Ok(_) => look(at, at == tree, before, &mut counted, &mut work),
                Err(why) => Err(why.clone()),
            };
            if let Err(why) = said {
                work.unknown = why;
            }
            if work != nothing {
                found.push(work);
            }
        }
    }
    found
}

/// The working trees of the repository `tree` is one of. One whose folder is
/// gone has nothing left in it.
fn beside(tree: &Path) -> Result<Vec<PathBuf>, String> {
    let listed = git(tree, &["worktree", "list", "--porcelain"])?;
    let trees = listed.lines().filter_map(|line| {
        let tree = Path::new(line.strip_prefix("worktree ")?);
        let is_there = tree.join(".git").exists();
        is_there.then(|| os::fs::canonical(tree).ok())?
    });
    Ok(trees.collect())
}

/// Looks in `tree`, and where `shared` for what it shares with those beside
/// it. The commits below `counted` were counted already: each is said once, so
/// that a person who adds the branches up has what would be lost.
fn look(
    tree: &Path,
    shared: bool,
    before: &Before,
    counted: &mut Vec<String>,
    work: &mut UnpushedWork,
) -> Result<(), String> {
    let count = |args: &[&str]| git(tree, args).map(|said| said.lines().count() as u32);
    // What was fetched of a pull request is on no branch of a remote's.
    let ahead = |of: &str, besides: &[String]| -> Result<u32, String> {
        let mut args = vec!["rev-list", "--count", of, "--not", "--remotes"];
        args.push("--glob=refs/amux/pull/*");
        args.extend(besides.iter().map(String::as_str));
        let said = git(tree, &args)?;
        said.parse().map_err(|_| format!("git rev-list: {said}"))
    };
    let changed = changed(tree)?.into_iter();
    let since = changed.filter(|(path, git_says)| !before.has(path, git_says));
    work.changed_files = since.count() as u32;
    let mut keep = |name: &str, tip: String| {
        let commits = ahead(&tip, counted)?;
        if commits > 0 {
            let name = name.to_owned();
            work.branches.push(wire::UnpushedBranch { name, commits });
            counted.push(tip);
        }
        Ok::<_, String>(())
    };
    if shared {
        let all = ["for-each-ref", "--format=%(refname:short)", "refs/heads"];
        let mut branches = Vec::new();
        for name in git(tree, &all)?.lines() {
            let tip = format!("refs/heads/{name}");
            branches.push((ahead(&tip, &[])?, name.to_owned(), tip));
        }
        // A branch has more than any that was merged into it, so those come
        // after it and have nothing left of their own.
        branches.sort_by_key(|(commits, ..)| std::cmp::Reverse(*commits));
        for (_, name, tip) in branches.into_iter().filter(|(commits, ..)| *commits > 0) {
            keep(&name, tip)?;
        }
        work.stashes = count(&["stash", "list"])?;
    }
    if git(tree, &["symbolic-ref", "--quiet", "HEAD"]).is_err() {
        // By its id: another tree's HEAD is another commit.
        keep("", git(tree, &["rev-parse", "HEAD"])?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `origin` with one commit on `main`, reached by the address a sandbox
    /// is given, and what is made in the test's own folder.
    fn origin(home: &Path) -> PathBuf {
        let origin = home.join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        for args in [
            &["init", "--quiet", "--initial-branch=main"][..],
            &["config", "user.name", "Test"],
            &["config", "user.email", "test@example.com"],
            &["commit", "--quiet", "--allow-empty", "-m", "First"],
        ] {
            git(&origin, args).unwrap();
        }
        std::fs::write(origin.join("shop.js"), "1").unwrap();
        git(&origin, &["add", "."]).unwrap();
        git(&origin, &["commit", "--quiet", "-m", "A shop"]).unwrap();
        origin
    }

    #[test]
    fn work_that_no_remote_has_is_found_wherever_git_keeps_it() {
        let home = tempfile::tempdir().unwrap();
        let origin = origin(home.path());
        let clone = home.path().join("clone");
        let (from, to) = (origin.display().to_string(), clone.display().to_string());
        git(home.path(), &["clone", "--quiet", &from, &to]).unwrap();
        git(&clone, &["config", "user.name", "Test"]).unwrap();
        git(&clone, &["config", "user.email", "test@example.com"]).unwrap();
        let in_clone = || unpushed(&BTreeSet::from([clone.clone()]), &Before::default()).pop();
        assert_eq!(in_clone(), None);

        std::fs::write(clone.join("shop.js"), "2").unwrap();
        git(&clone, &["stash", "--quiet"]).unwrap();
        git(&clone, &["switch", "--quiet", "--create", "sale"]).unwrap();
        git(
            &clone,
            &["commit", "--quiet", "--allow-empty", "-m", "Sale"],
        )
        .unwrap();
        git(&clone, &["switch", "--quiet", "main"]).unwrap();
        std::fs::create_dir(clone.join("new")).unwrap();
        for file in ["shop.js", "new/a", "new/b"] {
            std::fs::write(clone.join(file), "3").unwrap();
        }
        let found = in_clone().unwrap();
        assert_eq!((found.changed_files, found.stashes), (3, 1));
        let sale = wire::UnpushedBranch {
            name: "sale".into(),
            commits: 1,
        };
        assert_eq!(found.branches, [sale]);
    }

    fn before(tree: &Path) -> Before {
        let files = changed(tree).unwrap().into_iter();
        let like =
            |(path, git_says): (PathBuf, String)| Some((path.clone(), like(&path, &git_says)?));
        let before = Before {
            changed: files.filter_map(like).collect(),
            ..Before::default()
        };
        Before::read(&before.kept().unwrap()).unwrap()
    }

    /// What setting the repository up changed is nobody's work for as long as it
    /// stays so, written again or not.
    #[test]
    fn what_was_changed_before_there_was_an_agent_counts_once_it_is_changed_again() {
        let home = tempfile::tempdir().unwrap();
        let shop = os::fs::canonical(&origin(home.path())).unwrap();
        let (tracked, own) = (shop.join("shop.js"), shop.join("pnpm workspace.yaml"));
        for file in [&tracked, &own] {
            std::fs::write(file, "set up").unwrap();
        }
        let before = before(&shop);
        let count = || {
            let found = unpushed(&BTreeSet::from([shop.clone()]), &before);
            found.iter().map(|work| work.changed_files).sum::<u32>()
        };
        std::fs::write(&own, "set up").unwrap();
        assert_eq!(count(), 0);
        std::fs::write(&own, "mine").unwrap();
        assert_eq!(count(), 1);
        std::fs::write(shop.join("new"), "mine").unwrap();
        std::fs::remove_file(&tracked).unwrap();
        assert_eq!(count(), 3);
    }

    /// Git says that every file of a clone is gone where none was checked out,
    /// as there was no such branch.
    #[test]
    fn a_clone_nothing_was_checked_out_of_holds_no_work() {
        let home = tempfile::tempdir().unwrap();
        let from = origin(home.path()).display().to_string();
        let clone = home.path().join("clone");
        let to = clone.display().to_string();
        git(
            home.path(),
            &["clone", "--quiet", "--no-checkout", &from, &to],
        )
        .unwrap();
        assert!(!changed(&clone).unwrap().is_empty());
        let trees = BTreeSet::from([clone.clone()]);
        assert_eq!(unpushed(&trees, &before(&clone)), []);
    }

    /// Every tree of a repository is looked in from any one of them, and what
    /// they share is said once. A clone is found below a folder of nobody's.
    #[test]
    fn a_worktree_and_a_clone_no_chat_is_in_are_looked_in() {
        let home = tempfile::tempdir().unwrap();
        let home = os::fs::canonical(home.path()).unwrap();
        let shop = origin(&home.join("code"));
        let aside = home.join("aside");
        let to = aside.display().to_string();
        git(&shop, &["worktree", "add", "--quiet", "-b", "sale", &to]).unwrap();
        for tree in [&shop, &aside] {
            std::fs::write(tree.join("till.txt"), "12.40").unwrap();
        }
        let found = unpushed(&BTreeSet::from([aside.clone()]), &Before::default());
        let of = |work: &UnpushedWork| (PathBuf::from(&work.folder), work.changed_files);
        assert_eq!(
            found.iter().map(of).collect::<Vec<_>>(),
            [(aside.clone(), 1), (shop.clone(), 1)]
        );
        let branches: Vec<usize> = found.iter().map(|work| work.branches.len()).collect();
        assert_eq!(branches, [1, 0]);

        let mut there = Looked::default();
        look_through(&home, DEPTH, &mut there);
        assert_eq!(there.trees, BTreeSet::from([aside, shop.clone()]));
        assert_eq!(there.outside_git, BTreeSet::new());
        // Its folder went, and the rest of the checkout is there.
        assert_eq!(tree_of(&shop.join("gone/too")), Some(shop));
    }

    /// What nobody can have again is named, by the folder it came in where
    /// that has nothing of Git's. Links, empty folders and what programs keep
    /// are not work.
    #[test]
    fn what_lies_outside_every_repository_is_found() {
        let home = tempfile::tempdir().unwrap();
        let home = os::fs::canonical(home.path()).unwrap();
        origin(&home.join("code"));
        for file in [
            "report.md",
            "code/notes.md",
            "site/pages/index.html",
            "secret/.env",
            ".cache/x",
            "node_modules/x",
            "go/pkg/mod/x",
        ] {
            let file = home.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "x").unwrap();
        }
        std::fs::create_dir(home.join("empty")).unwrap();
        #[cfg(unix)] // out of scope on Windows: holding sandboxes
        std::os::unix::fs::symlink(home.join("report.md"), home.join("link")).unwrap();
        let mut found = Looked::default();
        look_through(&home, DEPTH, &mut found);
        let there = ["code/notes.md", "report.md", "secret", "site"].map(|name| home.join(name));
        assert_eq!(found.outside_git, BTreeSet::from(there));
        assert_eq!(found.trees, BTreeSet::from([home.join("code/origin")]));
    }

    /// A commit made on no branch is as lost with the machine as any, and
    /// counted once. A folder Git cannot read may hold anything.
    #[test]
    fn a_commit_on_no_branch_and_a_git_that_fails_are_not_taken_for_nothing() {
        let home = tempfile::tempdir().unwrap();
        let origin = origin(home.path());
        let clone = home.path().join("clone");
        let (from, to) = (origin.display().to_string(), clone.display().to_string());
        git(home.path(), &["clone", "--quiet", &from, &to]).unwrap();
        git(&clone, &["config", "user.name", "Test"]).unwrap();
        git(&clone, &["config", "user.email", "test@example.com"]).unwrap();
        let in_clone = || unpushed(&BTreeSet::from([clone.clone()]), &Before::default()).pop();
        git(&clone, &["switch", "--quiet", "--detach"]).unwrap();
        assert_eq!(in_clone(), None);
        let commit = ["commit", "--quiet", "--allow-empty", "-m", "Sale"];
        git(&clone, &commit).unwrap();
        let on = |name: &str, commits| wire::UnpushedBranch {
            name: name.into(),
            commits,
        };
        assert_eq!(in_clone().unwrap().branches, [on("", 1)]);
        git(&clone, &["branch", "sale"]).unwrap();
        git(&clone, &commit).unwrap();
        assert_eq!(in_clone().unwrap().branches, [on("sale", 1), on("", 1)]);

        std::fs::write(clone.join(".git/index"), "torn").unwrap();
        let found = in_clone().unwrap();
        assert!(found.unknown.contains("git status"), "{found:?}");
    }

    /// As when an agent merges what its helpers did, each on a branch of its
    /// own. Adding the branches up gives what would be lost.
    #[test]
    fn a_commit_on_several_branches_is_counted_once() {
        let home = tempfile::tempdir().unwrap();
        let home = os::fs::canonical(home.path()).unwrap();
        let origin = origin(&home);
        let clone = home.join("clone");
        let (from, to) = (origin.display().to_string(), clone.display().to_string());
        git(&home, &["clone", "--quiet", &from, &to]).unwrap();
        git(&clone, &["config", "user.name", "Test"]).unwrap();
        git(&clone, &["config", "user.email", "test@example.com"]).unwrap();
        let commit = |says: &str, on: &[&str]| {
            git(&clone, &[&["switch", "--quiet"], on].concat()).unwrap();
            let made = ["commit", "--quiet", "--allow-empty", "-m", says];
            git(&clone, &made).unwrap();
        };
        let said = || {
            let found = unpushed(&BTreeSet::from([clone.clone()]), &Before::default());
            let branches = found.into_iter().flat_map(|work| work.branches);
            let said = branches.map(|branch| (branch.name, branch.commits));
            said.collect::<Vec<_>>()
        };
        let on = |name: &str, commits| (name.to_owned(), commits);

        commit("Left", &["--create", "left", "main"]);
        commit("Right", &["--create", "right", "main"]);
        git(&clone, &["switch", "--quiet", "--create", "both", "left"]).unwrap();
        let merge = ["merge", "--quiet", "--no-ff", "-m", "Both", "right"];
        git(&clone, &merge).unwrap();
        git(&clone, &["branch", "same", "both"]).unwrap();
        assert_eq!(said(), [on("both", 3)]);

        // One that went on has only what the other lacks.
        commit("More", &["right"]);
        assert_eq!(said(), [on("both", 3), on("right", 1)]);

        // Two worktrees on one commit that no branch has.
        commit("Aside", &["--detach", "both"]);
        let aside = home.join("aside").display().to_string();
        git(&clone, &["worktree", "add", "--quiet", "--detach", &aside]).unwrap();
        assert_eq!(said(), [on("both", 3), on("right", 1), on("", 1)]);
    }

    fn clock() -> Arc<dyn Clock> {
        Arc::new(agent_dir::SystemClock)
    }

    /// A daemon that stopped halfway checks out again over what is there,
    /// and an agent's own work on it is left alone.
    #[test]
    fn checking_out_again_changes_nothing() {
        let home = tempfile::tempdir().unwrap();
        let work = home.path().join("work");
        let folder = work.join("shop");
        std::fs::create_dir_all(&work).unwrap();
        let from = origin(home.path()).display().to_string();
        let to = folder.display().to_string();
        git(&work, &["clone", "--quiet", "--no-checkout", &from, &to]).unwrap();
        let repository = SandboxRepository {
            address: "example.com/acme/shop".into(),
            start_from: None,
            git_name: "Ada".into(),
            git_email: "ada@example.com".into(),
        };
        let again = || {
            let from = StartFrom::Branch("main".into());
            check_out(&work, &repository, "fix-cart", &from, &clock()).unwrap()
        };
        assert_eq!(again(), folder);
        assert_eq!(
            std::fs::read_to_string(folder.join("shop.js")).unwrap(),
            "1"
        );
        std::fs::write(folder.join("shop.js"), "mine").unwrap();
        git(&folder, &["commit", "--quiet", "--all", "-m", "Mine"]).unwrap();
        std::fs::write(folder.join("shop.js"), "not yet").unwrap();
        again();
        let author = git(&folder, &["log", "-1", "--format=%an %s"]).unwrap();
        assert_eq!(author, "Ada Mine");
        assert_eq!(
            git(&folder, &["branch", "--show-current"]).unwrap(),
            "fix-cart"
        );
        let text = std::fs::read_to_string(folder.join("shop.js")).unwrap();
        assert_eq!(text, "not yet");
    }

    /// What is not there is said in words of our own alone. Of anything else
    /// Git's reason is under them, and not the command that failed.
    #[test]
    fn what_is_not_there_is_said_without_gits_own_line() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("work/shop");
        std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
        let from = origin(home.path()).display().to_string();
        let to = folder.display().to_string();
        git(home.path(), &["clone", "--quiet", &from, &to]).unwrap();
        let repository = SandboxRepository {
            address: "github.com/acme/shop".into(),
            ..SandboxRepository::default()
        };
        let work = home.path().join("work");
        let missing = |from| check_out(&work, &repository, "fix", &from, &clock());
        assert_eq!(
            missing(StartFrom::Branch("sale".into())).unwrap_err(),
            "There is no branch sale in github.com/acme/shop."
        );
        assert_eq!(
            missing(StartFrom::PullRequest(12)).unwrap_err(),
            "There is no pull request 12 in github.com/acme/shop."
        );

        let cloned = "git clone --quiet https://github.com/acme/none.git .partial: remote: \
                      Repository not found.\n\
                      fatal: repository 'https://github.com/acme/none.git/' not found";
        assert_eq!(
            not_cloned("github.com/acme/none", cloned),
            "There is no repository github.com/acme/none, or the GitHub sign-in shared with \
             sandboxes can’t see it."
        );
        let offline = "git clone --quiet x .partial: fatal: unable to access 'x': Could not \
                       resolve host: github.com";
        assert_eq!(
            not_cloned("github.com/acme/shop", offline),
            "github.com/acme/shop couldn’t be cloned.\n\
             fatal: unable to access 'x': Could not resolve host: github.com"
        );
    }

    /// A clone comes with the default branch, which a task may be named as.
    /// It starts where it was asked to all the same, on a new disk and on one
    /// where the repository was set up before.
    #[test]
    fn a_task_named_as_the_default_branch_starts_where_it_was_asked_to() {
        let home = tempfile::tempdir().unwrap();
        let origin = origin(home.path());
        git(&origin, &["switch", "--quiet", "--create", "theirs"]).unwrap();
        std::fs::write(origin.join("shop.js"), "theirs").unwrap();
        git(&origin, &["commit", "--quiet", "--all", "-m", "Theirs"]).unwrap();
        git(&origin, &["update-ref", "refs/pull/7/head", "theirs"]).unwrap();
        git(&origin, &["switch", "--quiet", "main"]).unwrap();
        let from = origin.display().to_string();
        let repository = SandboxRepository {
            address: "example.com/acme/shop".into(),
            git_name: "Ada".into(),
            git_email: "ada@example.com".into(),
            ..SandboxRepository::default()
        };
        for was_set_up in [false, true] {
            let work = home.path().join(format!("work-{was_set_up}"));
            let folder = work.join("shop");
            std::fs::create_dir_all(&work).unwrap();
            let to = folder.display().to_string();
            git(&work, &["clone", "--quiet", "--no-checkout", &from, &to]).unwrap();
            if was_set_up {
                check_out_alone(&work, &repository, &*clock()).unwrap();
            }
            let from = StartFrom::PullRequest(7);
            check_out(&work, &repository, "main", &from, &clock()).unwrap();
            let text = std::fs::read_to_string(folder.join("shop.js")).unwrap();
            assert_eq!(text, "theirs", "set up before: {was_set_up}");
            let branch = git(&folder, &["branch", "--show-current"]).unwrap();
            assert_eq!(branch, "main");
            // An ordinary push of it is not one to origin's `main`.
            git(&folder, &["rev-parse", "--verify", "main@{upstream}"]).unwrap_err();
        }
    }
}

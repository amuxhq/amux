//! The work a sandbox was made for: the agent on it started, its repository
//! checked out and set up. Each part is done once for a disk and is nothing
//! to do again, so a device that says it twice changes nothing.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agent_dir::Clock;
use daemon_core::workspaces::{Key, Kind, Plan, PlanRefusal, Planned, Removal, StartFrom};
use git_facts::configured::{default_branch, git};
use git_facts::start;
use sandbox_guest::{files, programs, scripts, sign_ins};
use wire::sandbox_config::Work;
use wire::start_from::At as From;
use wire::{
    CreateAgentRequest, SandboxConfig, SandboxRepository, SandboxStarter, SandboxStep,
    UnpushedWork, permissions,
};

use super::{Sandboxed, keep, places};
use crate::api::{At, Caller, Surface};
use crate::create::Starts as _;
use crate::runtime::ProfileRuntime;
use crate::workspaces::Maker;

impl Sandboxed {
    /// Starts the agent the sandbox is for, unless it was. Its chat is there
    /// from then on, and what is written to it waits while the repository is
    /// checked out and set up, as for any agent whose workspace is made for
    /// it (the [`Maker`] here).
    pub(super) async fn do_work(
        self: &Arc<Self>,
        runtime: &Arc<ProfileRuntime>,
    ) -> Result<(), String> {
        let _one = self.starting.lock().await;
        // Not while its chat is being deleted, which would make another.
        let _begins = self.chats.read().await;
        if self.state.borrow().over {
            return Ok(());
        }
        let config = self.config.lock().unwrap().clone();
        let mut task = match config.work.clone() {
            Some(Work::Task(task)) => task,
            Some(Work::MakeCopy(copy)) => {
                self.makes_copy(copy.script);
                return Ok(());
            }
            None => {
                self.at_step(SandboxStep::Ready, String::new());
                return Ok(());
            }
        };
        let agent = task.agent_id.clone();
        let made = runtime
            .read_store(move |store| store.agent_by_id(&agent))
            .await
            .map_err(|_| "the daemon is stopping")?
            .map_err(|error| error.to_string())?;
        if made.is_some() {
            return Ok(());
        }
        if let Some(repository) = &config.repository {
            let folder = checkout(&work_folder(), repository)?;
            std::fs::create_dir_all(&folder)
                .map_err(|error| format!("making {}: {error}", folder.display()))?;
            task.folder = folder.display().to_string();
            task.new_worktree = Some(wire::NewWorktree {
                start_from: Some(repository.start_from.clone().unwrap_or(wire::StartFrom {
                    at: Some(From::DefaultBranch(wire::Empty {})),
                })),
            });
        } else if task.folder.is_empty() {
            task.folder = "~".to_owned();
        }
        settle_permission(runtime, &mut task).await;
        let made = match config.starter.as_ref().and_then(starter) {
            Some(starter) => crate::create::create_settled(&**runtime, &starter, task).await,
            None => {
                // The person who started it did so on the device that made
                // the sandbox, whose own analytics count it.
                let person = Caller::Person {
                    at: At::Here,
                    surface: Surface::Terminal,
                };
                crate::create::create(&**runtime, &person, task).await
            }
        };
        made.map_err(|error| error.message)?;
        if config.repository.is_none() {
            self.is_done()?;
            let ready = os::task::aside(move || programs::ready_for_agent(&config)).await;
            if let Ok(Err(why)) = ready {
                self.at_step(SandboxStep::Failed, why);
            }
        }
        Ok(())
    }

    /// The work it was made for needs nothing more of the daemon.
    fn is_done(&self) -> Result<(), String> {
        let mut held = self.config.lock().unwrap();
        held.work = None;
        keep(&self.root, &held).map_err(|error| format!("keeping that it is done: {error}"))?;
        drop(held);
        self.at_step(SandboxStep::Ready, String::new());
        Ok(())
    }

    fn check_out_and_set_up(&self, named: &str, from: &StartFrom) -> Result<(), String> {
        let config = self.config.lock().unwrap().clone();
        let repository = config.repository.as_ref().ok_or("it has no repository")?;
        self.at_step(SandboxStep::Cloning, String::new());
        self.prepare(repository)?;
        let folder = check_out(&work_folder(), repository, named, from, &self.clock)?;
        self.put_files(&config)?;
        // Written by a setup, and in nobody's changes until its person wants it
        // in Git.
        for path in [scripts::SET_UP, scripts::RESUME] {
            scripts::leave_out(&folder, path)
                .map_err(|error| format!("keeping {path} out of Git: {error}"))?;
        }
        self.instructs()?;
        let set_up = self.brings_up_to_date(&folder, from);
        self.is_done()?;
        // Its agent starts all the same: it may need none of what failed, and
        // can see to the rest.
        if let Err(why) = set_up {
            tracing::warn!(why, "the repository could not be set up");
            self.at_step(SandboxStep::Failed, why);
        }
        Ok(())
    }

    /// Sets the machine's programs up for the repository. Before it is
    /// cloned: Git signs in with what this gives it.
    pub(super) fn prepare(&self, repository: &SandboxRepository) -> Result<(), String> {
        let folder = checkout(&work_folder(), repository)?;
        sign_ins::prepare(&places(&self.root), &folder)
            .map_err(|error| format!("setting its programs up: {error}"))
    }
}

/// Where the person picked no permission their agent works unattended: they
/// may have every device off, and what it can reach is the sandbox's.
async fn settle_permission(runtime: &Arc<ProfileRuntime>, task: &mut CreateAgentRequest) {
    let named = |arg: &String| {
        arg.starts_with("--permission-mode") || arg == "--dangerously-skip-permissions"
    };
    let settings = task.settings.get_or_insert_default();
    if settings.permission.is_some() || task.args.iter().any(named) {
        return;
    }
    let offered = runtime.ask_offered(&task.provider).await;
    settings.permission = match offered.filter(|offered| !offered.permissions.is_empty()) {
        Some(offered) => permissions::unattended(&offered, settings.model.as_deref()),
        None => permissions::unattended_unasked(&task.provider).map(str::to_owned),
    };
}

impl Maker for Sandboxed {
    fn plan(
        &self,
        folder: &Path,
        name: &str,
        from: &StartFrom,
    ) -> Result<Option<Planned>, PlanRefusal> {
        let config = self.config.lock().unwrap();
        // Only for the agent the sandbox is for: once that is started, one
        // that asks for a new worktree gets an ordinary one.
        let (Some(repository), Some(_)) = (&config.repository, &config.work) else {
            return Ok(None);
        };
        let ours = checkout(&work_folder(), repository).ok();
        if !ours.is_some_and(|ours| {
            crate::plain_paths::canonical(&ours).is_ok_and(|ours| ours == folder)
        }) {
            return Ok(None);
        }
        let base_branch = match from {
            StartFrom::Branch(branch) => Some(branch.clone()),
            StartFrom::Checkout | StartFrom::DefaultBranch | StartFrom::PullRequest(_) => None,
        };
        Ok(Some(Planned {
            workspace: Key {
                kind: Kind::Checkout,
                id: folder.display().to_string(),
            },
            plan: Plan {
                repository: repository.address.clone(),
                branch: name.to_owned(),
                from: from.clone(),
            },
            base_branch,
        }))
    }

    fn make(&self, _: &Key, plan: &Plan) -> Result<wire::MadeWorktree, String> {
        let config = self.config.lock().unwrap().clone();
        let made = programs::ready_for_agent(&config)
            .and_then(|()| self.check_out_and_set_up(&plan.branch, &plan.from));
        if let Err(why) = &made {
            tracing::warn!(why, "the sandbox could not get ready");
            // Its agent ends with why, which its chat then says.
            self.at_step(SandboxStep::Ready, String::new());
        }
        made.map(|()| wire::MadeWorktree::default())
    }

    /// It goes with its machine.
    fn delete(&self, _: &Key, _: bool) -> Removal {
        Removal::Kept
    }

    fn owned(&self) -> Vec<Key> {
        Vec::new()
    }
}

/// The agent that started the one here, on one of the devices that control
/// the sandbox, as who asks for it.
fn starter(starter: &SandboxStarter) -> Option<Caller> {
    let host = uuid::Uuid::from_slice(&starter.host_id).ok()?;
    let agent = starter.agent.clone()?;
    Some(Caller::agent_of(
        host,
        uuid::Uuid::from_slice(&agent.agent_id).ok()?,
        agent.name,
        agent.incarnation,
        agent.provider,
        agent.permission,
    ))
}

/// That agent as this sandbox lists it.
pub(super) fn listed(starter: &SandboxStarter) -> Option<wire::Agent> {
    let agent = starter.agent.clone()?;
    Some(wire::Agent {
        agent_id: agent.agent_id,
        host_id: starter.host_id.clone(),
        kind: wire::agents::kind_of(&agent.provider) as i32,
        provider: agent.provider,
        name: agent.name,
        lifecycle: wire::Lifecycle::Live as i32,
        incarnation: agent.incarnation,
        filing: wire::Filing::Open as i32,
        ..wire::Agent::default()
    })
}

/// Where a machine that is only a sandbox keeps the repository. One place
/// for every sandbox of a repository: Claude Code files its conversations
/// by folder.
pub(super) fn work_folder() -> PathBuf {
    super::disk().join("work")
}

/// Where the repository goes in `work`.
pub(super) fn checkout(work: &Path, repository: &SandboxRepository) -> Result<PathBuf, String> {
    let address = &repository.address;
    let name = address
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty() && !name.starts_with('.'));
    let name = name.ok_or_else(|| format!("{address} is no repository's address"))?;
    Ok(work.join(name))
}

/// The repository's default branch as it is now, on no branch of its own.
pub(super) fn check_out_alone(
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
fn check_out(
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

impl Sandboxed {
    /// Puts the files shared for the repository in its checkout, once there is
    /// one, where Git does not offer them: a repository may have forgotten to
    /// say so. Those its branch has in Git stay, and are said.
    ///
    /// Answers whether something a script of the repository's had added to one
    /// went with it, and is to be added again by [`Self::resumes`].
    pub(super) fn put_files(&self, config: &SandboxConfig) -> Result<bool, String> {
        let Some(repository) = &config.repository else {
            return Ok(false);
        };
        let folder = checkout(&work_folder(), repository)?;
        if !folder.join(".git").exists() {
            return Ok(false);
        }
        let (places, address) = (places(&self.root), &repository.address);
        let begun = config.work.is_none();
        let applied = files::apply(&places, &config.values, address, &folder, begun)
            .map_err(|error| format!("putting its files in place: {error}"))?;
        if applied.undid_a_script {
            self.resumes_again()?;
        }
        let in_git = applied.in_git;
        self.state.send_if_modified(|state| {
            let changed = state.files_in_git != in_git;
            state.files_in_git = in_git;
            changed
        });
        Ok(applied.undid_a_script)
    }
}

/// The working tree `folder` is in, or was in where it is gone.
fn tree_of(folder: &Path) -> Option<PathBuf> {
    let tree = folder.ancestors().find(|at| at.join(".git").exists())?;
    crate::plain_paths::canonical(tree).ok()
}

/// The repositories in `folder`, down to `depth` folders below it. One in
/// another's checkout is that one's business.
fn clones(folder: &Path, depth: usize, found: &mut BTreeSet<PathBuf>) {
    if let Some(tree) = tree_of(folder) {
        found.insert(tree);
        return;
    }
    let Some(below) = depth.checked_sub(1) else {
        return;
    };
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        // Programs keep clones of what they install in their own folders.
        let hidden = name.to_string_lossy().starts_with('.') || name == "node_modules";
        if !hidden && entry.file_type().is_ok_and(|of| of.is_dir()) {
            clones(&entry.path(), below, found);
        }
    }
}

/// How far down a person's or an agent's own clone is looked for.
const DEPTH: usize = 3;

/// Every working tree on the machine that may hold work: those of `folders`,
/// where its chats work, of `known`, where earlier ones did, and whatever was
/// cloned where the repository is or in the home folder.
pub(super) fn trees(folders: &[PathBuf], known: &BTreeSet<PathBuf>) -> BTreeSet<PathBuf> {
    let at_work = folders.iter().chain(known);
    let mut trees: BTreeSet<PathBuf> = at_work.filter_map(|folder| tree_of(folder)).collect();
    for folder in std::iter::once(work_folder()).chain(std::env::home_dir()) {
        clones(&folder, DEPTH, &mut trees);
    }
    trees
}

/// What `trees`, and the working trees Git made beside them, have that no
/// remote does. What Git could not say is never taken for nothing.
pub(super) fn unpushed(trees: &BTreeSet<PathBuf>) -> Vec<UnpushedWork> {
    let mut looked = BTreeSet::new();
    let mut found = Vec::new();
    for tree in trees {
        if looked.contains(tree) {
            continue;
        }
        let beside = beside(tree);
        let others = beside.iter().flatten().filter(|at| *at != tree);
        for at in std::iter::once(tree).chain(others) {
            looked.insert(at.clone());
            let mut work = UnpushedWork {
                folder: at.display().to_string(),
                ..UnpushedWork::default()
            };
            let nothing = work.clone();
            // They share their branches and stashes, which are said once.
            let said = match &beside {
                Ok(_) => look(at, at == tree, &mut work),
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
        is_there.then(|| crate::plain_paths::canonical(tree).ok())?
    });
    Ok(trees.collect())
}

fn look(tree: &Path, shared: bool, work: &mut UnpushedWork) -> Result<(), String> {
    let count = |args: &[&str]| git(tree, args).map(|said| said.lines().count() as u32);
    // What was fetched of a pull request is on no branch of a remote's.
    let ahead = |of: &str, besides: &[&str]| -> Result<u32, String> {
        let ahead = ["rev-list", "--count", of, "--not", "--remotes"];
        let pulls = "--glob=refs/amux/pull/*";
        let said = git(tree, &[&ahead[..], &[pulls], besides].concat())?;
        said.parse().map_err(|_| format!("git rev-list: {said}"))
    };
    work.changed_files = count(&["status", "--porcelain", "--untracked-files=all"])?;
    let mut keep = |name: &str, commits| {
        if commits > 0 {
            let name = name.to_owned();
            work.branches.push(wire::UnpushedBranch { name, commits });
        }
    };
    if shared {
        let all = ["for-each-ref", "--format=%(refname:short)", "refs/heads"];
        for name in git(tree, &all)?.lines() {
            keep(name, ahead(&format!("refs/heads/{name}"), &[])?);
        }
        work.stashes = count(&["stash", "list"])?;
    }
    if git(tree, &["symbolic-ref", "--quiet", "HEAD"]).is_err() {
        keep("", ahead("HEAD", &["--branches"])?);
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
        let in_clone = || unpushed(&BTreeSet::from([clone.clone()])).pop();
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

    /// Every tree of a repository is looked in from any one of them, and what
    /// they share is said once. A clone is found below a folder of nobody's.
    #[test]
    fn a_worktree_and_a_clone_no_chat_is_in_are_looked_in() {
        let home = tempfile::tempdir().unwrap();
        let home = crate::plain_paths::canonical(home.path()).unwrap();
        let shop = origin(&home.join("code"));
        let aside = home.join("aside");
        let to = aside.display().to_string();
        git(&shop, &["worktree", "add", "--quiet", "-b", "sale", &to]).unwrap();
        for tree in [&shop, &aside] {
            std::fs::write(tree.join("till.txt"), "12.40").unwrap();
        }
        let found = unpushed(&BTreeSet::from([aside.clone()]));
        let of = |work: &UnpushedWork| (PathBuf::from(&work.folder), work.changed_files);
        assert_eq!(
            found.iter().map(of).collect::<Vec<_>>(),
            [(aside.clone(), 1), (shop.clone(), 1)]
        );
        let branches: Vec<usize> = found.iter().map(|work| work.branches.len()).collect();
        assert_eq!(branches, [2, 0]);

        let mut there = BTreeSet::new();
        clones(&home, DEPTH, &mut there);
        assert_eq!(there, BTreeSet::from([aside, shop.clone()]));
        // Its folder went, and the rest of the checkout is there.
        assert_eq!(tree_of(&shop.join("gone/too")), Some(shop));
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
        let in_clone = || unpushed(&BTreeSet::from([clone.clone()])).pop();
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

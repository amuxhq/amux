//! The work a sandbox was made for: the agent on it started, its repository
//! checked out and set up. Each part is done once for a disk and is nothing
//! to do again, so a device that says it twice changes nothing.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use daemon_core::workspaces::{Key, Kind, Plan, PlanRefusal, Planned, Removal, StartFrom};
use sandbox_guest::{env_files, programs, scripts, sign_ins};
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
use crate::workspaces::{Maker, git};

/// Where a machine that is only a sandbox keeps the repository. One place
/// for every sandbox of a repository: Claude Code files its conversations
/// by folder.
const WORK: &str = "/work";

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
        let folder = check_out(&work_folder(), repository, named, from)?;
        put_env_files(&self.root, &config)?;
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
                name: name.to_owned(),
                branch: name.to_owned(),
                from: from.clone(),
            },
            base_branch,
        }))
    }

    fn make(&self, _: &Key, plan: &Plan) -> Result<(), String> {
        let config = self.config.lock().unwrap().clone();
        let made = programs::ready_for_agent(&config)
            .and_then(|()| self.check_out_and_set_up(&plan.branch, &plan.from));
        if let Err(why) = &made {
            tracing::warn!(why, "the sandbox could not get ready");
            self.at_step(SandboxStep::Failed, why.clone());
        }
        made
    }

    fn start(&self, _: &Key) -> Result<(), String> {
        Ok(())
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

/// `/work`, or a folder in the home of a user who may not make that.
pub(super) fn work_folder() -> PathBuf {
    let work = PathBuf::from(WORK);
    match std::fs::create_dir_all(&work) {
        Ok(()) => work,
        Err(_) => std::env::home_dir().unwrap_or_default().join("work"),
    }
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
) -> Result<PathBuf, String> {
    let folder = clone(work, repository)?;
    let commit = crate::workspaces::start_commit(&folder, &StartFrom::DefaultBranch)?;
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

/// The repository, cloned if it is not there.
fn clone(work: &Path, repository: &SandboxRepository) -> Result<PathBuf, String> {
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
        )?;
        std::fs::rename(&partial, &folder)
            .map_err(|error| format!("putting the clone in place: {error}"))?;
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
) -> Result<PathBuf, String> {
    let folder = clone(work, repository)?;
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
    let commit = crate::workspaces::start_commit(&folder, from)?;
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

/// Puts the repository's `.env` files in its checkout, once there is one,
/// and has Git not offer them: a repository may have forgotten to say so.
pub(super) fn put_env_files(root: &Path, config: &SandboxConfig) -> Result<(), String> {
    let Some(repository) = &config.repository else {
        return Ok(());
    };
    let folder = checkout(&work_folder(), repository)?;
    if !folder.join(".git").exists() {
        return Ok(());
    }
    let is_tracked = |path: &str| scripts::is_tracked(&folder, path);
    let (places, address) = (places(root), &repository.address);
    env_files::apply(&places, &config.values, address, &folder, is_tracked)
        .map_err(|error| format!("putting its .env files in place: {error}"))?;
    for path in env_files::env_paths(&config.values, &repository.address) {
        scripts::leave_out(&folder, path)
            .map_err(|error| format!("keeping its .env files out of Git: {error}"))?;
    }
    Ok(())
}

/// What the working tree at `tree` has that no remote does; none when that
/// is nothing.
pub(super) fn unpushed(tree: &Path) -> Option<UnpushedWork> {
    let lines = |args: &[&str]| -> Vec<String> {
        git(tree, args)
            .map(|said| said.lines().map(str::to_owned).collect())
            .unwrap_or_default()
    };
    let branches = lines(&["for-each-ref", "--format=%(refname:short)", "refs/heads"])
        .into_iter()
        .filter_map(|name| {
            let branch = format!("refs/heads/{name}");
            let ahead = [
                "rev-list",
                "--count",
                &branch,
                "--not",
                "--remotes",
                "--glob=refs/amux/pull/*",
            ];
            let commits = git(tree, &ahead).ok()?.parse().ok()?;
            (commits > 0).then_some(wire::UnpushedBranch { name, commits })
        })
        .collect();
    let work = UnpushedWork {
        folder: tree.display().to_string(),
        changed_files: lines(&["status", "--porcelain", "--untracked-files=all"]).len() as u32,
        stashes: lines(&["stash", "list"]).len() as u32,
        branches,
    };
    let nothing = work.changed_files == 0 && work.stashes == 0 && work.branches.is_empty();
    (!nothing).then_some(work)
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
        assert_eq!(unpushed(&clone), None);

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
        let found = unpushed(&clone).unwrap();
        assert_eq!((found.changed_files, found.stashes), (3, 1));
        let sale = wire::UnpushedBranch {
            name: "sale".into(),
            commits: 1,
        };
        assert_eq!(found.branches, [sale]);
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
            check_out(&work, &repository, "fix-cart", &from).unwrap()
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
                check_out_alone(&work, &repository).unwrap();
            }
            check_out(&work, &repository, "main", &StartFrom::PullRequest(7)).unwrap();
            let text = std::fs::read_to_string(folder.join("shop.js")).unwrap();
            assert_eq!(text, "theirs", "set up before: {was_set_up}");
            let branch = git(&folder, &["branch", "--show-current"]).unwrap();
            assert_eq!(branch, "main");
            // An ordinary push of it is not one to origin's `main`.
            git(&folder, &["rev-parse", "--verify", "main@{upstream}"]).unwrap_err();
        }
    }
}

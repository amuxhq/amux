//! The work a sandbox was made for: the agent on it started, its repository
//! checked out and set up. Each part is done once for a disk and is nothing
//! to do again, so a device that says it twice changes nothing.

use std::path::Path;
use std::sync::Arc;

use daemon_core::workspaces::{Key, Kind, Plan, PlanRefusal, Planned, Removal, StartFrom};
use sandbox_guest::checkout::{check_out, checkout, work_folder};
use sandbox_guest::disk::places;
use sandbox_guest::told::keep;
use sandbox_guest::{files, programs, scripts, sign_ins};
use wire::sandbox_config::Work;
use wire::start_from::At as From;
use wire::{
    CreateAgentRequest, SandboxConfig, SandboxRepository, SandboxStarter, SandboxStep, permissions,
};

use super::Sandboxed;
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
        } else {
            if task.folder.is_empty() {
                task.folder = "~".to_owned();
            }
            let sandboxed = self.clone();
            os::task::aside(move || sandboxed.notes_what_is_there())
                .await
                .map_err(|_| "the daemon is stopping")?;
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
        self.notes_what_is_there();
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
            // A clone that nothing was checked out of has all its files gone,
            // and one on a copied disk is as setting it up left it.
            self.notes_what_is_there();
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

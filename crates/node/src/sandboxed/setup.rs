//! A sandbox's part in how its repository is set up.
//!
//! An agent proposes what it wrote, which its person's devices hear and
//! answer. A clean machine runs what a person said yes to, and says what came
//! of it. A task's sandbox sets up again only what has changed since the copy
//! its disk comes from was made. What each has said so far is on its disk
//! ([`SetUpKept`]), so its devices hear it whenever they come.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use daemon_core::payload::{Push, SetUpProposed};
use daemon_core::workspaces::StartFrom;
use prost::Message as _;
use sandbox_guest::disk::{self, Secret};
use sandbox_guest::files;
use sandbox_guest::scripts::{self, RESUME, Runs, SET_UP};
use sha2::{Digest as _, Sha256};
use wire::set_up_outcome::Of as Came;
use wire::{
    AgentRef, AgentSender, Envelope, ErrorCode, MessageBody, SandboxConfig, SandboxState,
    SandboxStep, Sender, SetUpKept, SetUpOutcome, SetUpProposal, SetUpScript, SharedSetUpScript,
    TellSetUpRequest,
};

use super::instructions::{self, Stands};
use super::work::{self, checkout, work_folder};
use super::{Sandboxed, memory};
use crate::runtime::ProfileRuntime;
use crate::shared::sandboxes::{has_no, said_no, script};

/// The file, in the installation's root.
pub(super) const KEPT: &str = "set-up-part";
/// In the root, once the repository was set up on this disk: a hash of the
/// packages that installed.
pub const IS_SET_UP: &str = "set-up";
/// What the scripts print, in the root.
const LOG: &str = "set-up.log";
/// The longest setting up may take.
const WITHIN: Duration = Duration::from_secs(30 * 60);
/// Who a message in the chat is from that no person or agent wrote.
const FROM: &str = "amux";

/// What this sandbox kept of its part; nothing for one that has none.
pub(super) fn kept(root: &Path) -> std::io::Result<SetUpKept> {
    match std::fs::read(root.join(KEPT)) {
        Ok(bytes) => SetUpKept::decode(&*bytes).map_err(std::io::Error::other),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(SetUpKept::default()),
        Err(error) => Err(error),
    }
}

/// What `kept` has for the devices to hear.
pub(super) fn says(kept: &SetUpKept, state: &mut SandboxState) {
    state.proposal = kept.proposal.clone();
    state.outcome = kept.outcome.clone();
    state.copy_is_old = kept.copy_is_old;
}

fn cannot(said: impl Into<String>) -> wire::Error {
    wire::Error::new(ErrorCode::FailedPrecondition, said)
}

/// Whether the file at `path` was left as the branch has it, so that nothing
/// of the person's was put there. One that was put is another matter whatever
/// Git says of it now: what sets the repository up may have added it.
pub(super) fn was_left(root: &Path, folder: &Path, path: &str) -> bool {
    files::was_put(&super::places(root), path).is_ok_and(|was_put| !was_put)
        && scripts::is_the_branchs(folder, path).unwrap_or(false)
}

/// Every secret this sandbox was given, but for the files `was_left` says
/// were never put here, and for what its repository has in it at `revision`
/// for anybody to read.
pub(super) fn secrets(
    config: &SandboxConfig,
    folder: &Path,
    revision: &str,
    was_left: impl Fn(&str) -> bool,
) -> Vec<Secret> {
    let repository = config.repository.as_ref();
    let address = repository.map_or("", |repository| &repository.address);
    let mut secrets = disk::secrets(&config.values, address, was_left, |value| {
        scripts::has(folder, revision, value)
    });
    if let Some(cloud) = &config.cloud {
        secrets.push(Secret {
            name: "the sandbox's own sign-in".into(),
            value: cloud.token.clone().into_bytes(),
        });
    }
    secrets
}

impl Sandboxed {
    /// What of its person's may not leave this machine.
    fn secrets(&self, config: &SandboxConfig, folder: &Path) -> Vec<Secret> {
        secrets(config, folder, "HEAD", |path| {
            was_left(&self.root, folder, path)
        })
    }

    fn keep_part(&self, change: impl FnOnce(&mut SetUpKept)) -> Result<(), String> {
        let mut part = self.part.lock().unwrap();
        let mut changed = part.clone();
        change(&mut changed);
        os::fs::write_durably(&self.root.join(KEPT), &changed.encode_to_vec())
            .map_err(|error| format!("keeping how far its setup is: {error}"))?;
        *part = changed;
        self.state.send_modify(|state| says(&part, state));
        Ok(())
    }

    fn runs(&self, folder: &Path) -> Runs {
        Runs {
            folder: folder.to_owned(),
            log: self.root.join(LOG),
            until: Instant::now() + WITHIN,
        }
    }

    /// `said` as it may leave this machine.
    fn told(&self, folder: &Path, said: &str) -> String {
        let config = self.config.lock().unwrap().clone();
        let mut told = disk::without(said, &self.secrets(&config, folder));
        if memory::ran_out() {
            told.push_str("\n\nThis machine ran out of memory, and what used most was ended.");
        }
        told
    }

    /// Sets the repository up on this clean machine and keeps what came of it,
    /// unless it did or is at it.
    pub(super) fn makes_copy(self: &Arc<Self>, known: Option<SetUpScript>) {
        let done = self.part.lock().unwrap().outcome.is_some();
        if done || self.trying.swap(true, Ordering::Relaxed) {
            if done {
                self.at_step(SandboxStep::Ready, String::new());
            }
            return;
        }
        let Ok(held) = self.enter() else {
            self.trying.store(false, Ordering::Relaxed);
            return;
        };
        let sandboxed = self.clone();
        // A thread of its own: it may take half an hour, and the daemon does
        // not wait for it to stop.
        std::thread::spawn(move || {
            let ran = sandboxed
                .has_repository()
                .and_then(|folder| sandboxed.runs_once(&folder, known));
            let outcome = SetUpOutcome {
                of: Some(ran.map_or_else(Came::Failed, Came::Ran)),
            };
            if let Err(why) = sandboxed.keep_part(|part| part.outcome = Some(outcome.clone())) {
                tracing::error!(why, "what came of the script would not be kept");
                sandboxed
                    .state
                    .send_modify(|state| state.outcome = Some(outcome));
            }
            sandboxed.at_step(SandboxStep::Ready, String::new());
            drop(held);
        });
    }

    /// The default branch, checked out with the files shared for it.
    fn has_repository(&self) -> Result<PathBuf, String> {
        self.at_step(SandboxStep::Cloning, String::new());
        let config = self.config.lock().unwrap().clone();
        let repository = config.repository.as_ref().ok_or("it has no repository")?;
        self.prepare(repository)?;
        let folder = work::check_out_alone(&work_folder(), repository)
            .map_err(|said| disk::without(&said, &self.secrets(&config, &self.root)))?;
        self.put_files(&config)?;
        Ok(folder)
    }

    /// Runs what sets the project up: its own script, else `known`. Answers
    /// the hash of its packages.
    fn runs_once(&self, folder: &Path, known: Option<SetUpScript>) -> Result<String, String> {
        self.at_step(SandboxStep::SettingUp, String::new());
        let io = |error: std::io::Error| format!("setting it up: {error}");
        let ran = || {
            let own = scripts::own(folder, "HEAD").map_err(io)?;
            let script = own.or(known).ok_or("nothing says how it is set up")?;
            let changed = scripts::put(folder, &script).map_err(io)?;
            self.runs(folder).script(SET_UP)?;
            scripts::put_back(folder, &changed).map_err(io)?;
            let packages = scripts::packages(folder, &script).map_err(io)?;
            os::fs::write_durably(&self.root.join(IS_SET_UP), packages.as_bytes()).map_err(io)?;
            Ok(packages)
        };
        ran().map_err(|said: String| self.told(folder, &said))
    }

    /// The script a person said yes to for the repository, as this sandbox
    /// was last told.
    fn saved(&self) -> Option<SharedSetUpScript> {
        let config = self.config.lock().unwrap();
        script(&super::list(&config), &config.repository.as_ref()?.address)
    }

    /// Sets up what has changed in a task's checkout since the copy its disk
    /// comes from was made, and starts what the project needs running.
    pub(super) fn brings_up_to_date(&self, folder: &Path, from: &StartFrom) -> Result<(), String> {
        let own = scripts::own(folder, "HEAD")
            .map_err(|error| format!("reading how it is set up: {error}"))?;
        let Some(script) = own.or_else(|| self.saved()?.script) else {
            return Ok(());
        };
        self.updates(folder, &script, from)
            .map_err(|said| self.told(folder, &said))
    }

    fn updates(&self, folder: &Path, script: &SetUpScript, from: &StartFrom) -> Result<(), String> {
        let io = |error: std::io::Error| format!("setting it up: {error}");
        let done = self.root.join(IS_SET_UP);
        let packages = scripts::packages(folder, script).map_err(io)?;
        let had = std::fs::read_to_string(&done).ok();
        let runs = self.runs(folder);
        let changed = scripts::put(folder, script).map_err(io)?;
        if had.as_ref() != Some(&packages) {
            self.at_step(
                match had {
                    Some(_) => SandboxStep::Updating,
                    None => SandboxStep::SettingUp,
                },
                String::new(),
            );
            runs.script(SET_UP)?;
            os::fs::write_durably(&done, packages.as_bytes()).map_err(io)?;
            if *from == StartFrom::DefaultBranch {
                self.keep_part(|part| part.copy_is_old = true)?;
            }
        }
        if folder.join(RESUME).is_file() {
            runs.script(RESUME)?;
            self.has_resumed()?;
        }
        scripts::put_back(folder, &changed).map_err(io)
    }

    fn has_resumed(&self) -> Result<(), String> {
        let boot = crate::generation::boot_id().unwrap_or_default();
        self.keep_part(|part| part.resumed_on = boot)
    }

    /// Starts what the project needs running again, on a machine that has
    /// started afresh since it did.
    pub(super) fn resumes(self: &Arc<Self>) {
        let config = self.config.lock().unwrap().clone();
        // Until its work has begun, checking the repository out does this.
        let (Some(repository), None) = (&config.repository, &config.work) else {
            return;
        };
        let boot = crate::generation::boot_id().unwrap_or_default();
        let (has_run, proposed) = {
            let part = self.part.lock().unwrap();
            (part.resumed_on == boot, part.proposal.is_some())
        };
        let is_set_up = self.root.join(IS_SET_UP).exists() || proposed;
        let folder = checkout(&work_folder(), repository).ok();
        let folder = folder.filter(|folder| folder.join(RESUME).is_file());
        let (Some(folder), true, false) = (folder, is_set_up, has_run) else {
            return;
        };
        let Ok(held) = self.enter() else { return };
        let sandboxed = self.clone();
        std::thread::spawn(move || {
            let ran = sandboxed.runs(&folder).script(RESUME);
            if let Err(said) = ran.and_then(|()| sandboxed.has_resumed()) {
                let said = sandboxed.told(&folder, &said);
                tracing::warn!(said, "what the project needs running did not start");
                sandboxed.at_step(SandboxStep::Failed, said);
            }
            drop(held);
        });
    }

    /// Has the agents that start here from now on read how the repository
    /// stands, once it is checked out.
    pub(super) fn instructs(&self) -> Result<(), String> {
        let config = self.config.lock().unwrap().clone();
        let stands = config.repository.as_ref().map(|repository| {
            let list = super::list(&config);
            let proposed = self.part.lock().unwrap().proposal.is_some();
            let folder = checkout(&work_folder(), repository).unwrap_or_default();
            match () {
                () if own_in_git(&folder) => Stands::SaysItself,
                () if script(&list, &repository.address).is_some() => Stands::Saved,
                () if config.sets_up_first && !proposed && !has_no(&list, &repository.address) => {
                    Stands::First
                }
                () => Stands::NotSetUp,
            }
        });
        instructions::write(&super::places(&self.root).home, stands)
    }

    /// Proposes what the agent `agent` wrote to its person, and answers what
    /// it is told of that.
    pub(crate) async fn propose_set_up(
        self: &Arc<Self>,
        runtime: &ProfileRuntime,
        agent: Vec<u8>,
        summary: String,
    ) -> Result<String, wire::Error> {
        if summary.trim().is_empty() {
            let said = "say in the summary what the setup does and what will not work";
            return Err(wire::Error::new(ErrorCode::InvalidArgument, said));
        }
        let config = self.config.lock().unwrap().clone();
        let repository = config.repository.clone();
        let address = repository
            .ok_or_else(|| cannot("it has no repository"))?
            .address;
        let id = agent.clone();
        let row = runtime.read_store(move |store| store.agent_by_id(&id));
        let row = row.await.map_err(super::failed("reading the agent"))?;
        let row = row.map_err(super::failed("reading the agent"))?;
        let row = row.ok_or_else(|| cannot("there is no such agent here"))?;
        let started_in = PathBuf::from(row.folder);
        let sandboxed = self.clone();
        let wrote = super::blocking(move || {
            let folder = crate::workspaces::toplevel(&started_in).unwrap_or(started_in);
            let read = |path: &str| match std::fs::read_to_string(folder.join(path)) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
                read => read,
            };
            let script = SetUpScript {
                setup: read(SET_UP)?,
                resume: read(RESUME)?,
            };
            let secrets = sandboxed.secrets(&config, &folder);
            Ok((own_in_git(&folder), secrets, script))
        });
        let (has_own, secrets, wrote) = wrote
            .await
            .map_err(|error| cannot(format!("reading {SET_UP}: {error}")))?;
        if has_own {
            return Err(cannot(format!(
                "this repository has its own `{SET_UP}` in Git: change it there, with your work"
            )));
        }
        let texts = [&wrote.setup, &wrote.resume, &summary];
        let holds = |secret: &&Secret| {
            let value = String::from_utf8_lossy(&secret.value);
            texts.iter().any(|text| text.contains(&*value))
        };
        if let Some(secret) = secrets.iter().find(holds) {
            return Err(cannot(format!(
                "{} is written in it. Read it where it is needed, each time, and propose again",
                secret.name
            )));
        }
        let saved = self.saved();
        let list = super::list(&self.config.lock().unwrap());
        let script = (!wrote.setup.trim().is_empty()).then_some(wrote);
        match &script {
            Some(script) if saved.as_ref().and_then(|it| it.script.as_ref()) == Some(script) => {
                return Ok(
                    "Nothing changed: new sandboxes already start from exactly this.".into(),
                );
            }
            Some(script) if said_no(&list, &address, script) => {
                return Ok(
                    "Your person already said no to exactly this. Carry on without it.".into(),
                );
            }
            _ => {}
        }
        let is_script = script.is_some();
        self.keep_part(|part| {
            let number = part.proposal.as_ref().map_or(0, |last| last.number) + 1;
            part.proposal = Some(SetUpProposal {
                number,
                agent_id: agent.clone(),
                script,
                summary,
            });
        })
        .map_err(cannot)?;
        if let Err(why) = self.instructs() {
            tracing::warn!(why, "later agents here are told what no longer holds");
        }
        if !is_script {
            return Ok(format!(
                "There is no `{SET_UP}`, so your person sees that the repository could not be set \
                 up, and why. Carry on with the task."
            ));
        }
        let name = address.rsplit('/').next().unwrap_or(&address).to_owned();
        let push = Push {
            host_id: runtime.host().as_bytes().to_vec(),
            agent_id: agent,
            revision: self.now_ms(),
            name: row.name,
            notice: Vec::new(),
            terminal: None,
            set_up: Some(SetUpProposed {
                repository: name,
                changes: saved.is_some(),
            }),
            key: None,
            recipients: crate::terminals::phones(runtime).await,
        };
        crate::terminals::send_push(runtime, push);
        Ok("Your person has it and answers when they like. Carry on without waiting.".into())
    }

    /// Tells the agent that proposed a setup that it did not work. The sandbox
    /// is held up meanwhile, or it could go to sleep on the turn this begins.
    pub(crate) async fn tell_set_up(
        self: &Arc<Self>,
        runtime: &ProfileRuntime,
        told: TellSetUpRequest,
    ) -> Result<(), wire::Error> {
        let _awake = self.enter()?;
        let mut id = Sha256::new();
        id.update(told.began_at_ms.to_be_bytes());
        id.update(&told.failed);
        let message = Envelope {
            // Told twice, the agent has it once.
            id: id.finalize()[..16].to_vec(),
            from: Some(Sender {
                value: Some(wire::sender::Value::Agent(AgentSender {
                    agent: None,
                    name: FROM.into(),
                })),
            }),
            to: Some(AgentRef {
                host_id: runtime.host().as_bytes().to_vec(),
                agent_id: told.agent_id,
            }),
            body: Some(wire::envelope::Body::Message(MessageBody {
                text: format!(
                    "Your person said yes to the setup you proposed, but it did not work on a \
                     clean machine, with nothing on it but a clone of the default branch:\n\n{}\n\n\
                     New sandboxes don't use it. Find out why, change `{SET_UP}` or `{RESUME}`, \
                     and call propose_setup again.",
                    told.failed
                ),
                attachments: Vec::new(),
            })),
        };
        let sent = runtime.send_envelope(message).await;
        sent.map(drop).map_err(|error| error.to_wire())
    }
}

/// The repository's default branch as it was fetched.
pub(super) const DEFAULT_BRANCH: &str = "refs/remotes/origin/HEAD";

/// Whether the repository in `folder` has a script on its default branch, and
/// so changes it through Git. Not what is checked out: an agent whose person
/// asked for a pull request has its own there.
fn own_in_git(folder: &Path) -> bool {
    scripts::own(folder, DEFAULT_BRANCH).is_ok_and(|own| own.is_some())
}

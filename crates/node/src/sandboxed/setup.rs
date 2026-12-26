//! A sandbox's part in how its repository is set up.
//!
//! One that tries a script runs it and says what came of it. One whose chat
//! works a script out offers what its agent wrote, and tells the agent what
//! came of that. One made from a copy of a disk sets up again only what has
//! changed since. What each has said so far is on its disk ([`SetUpKept`]),
//! so its devices hear it whenever they come.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use daemon_core::payload::{Push, PushRecipient};
use daemon_core::workspaces::StartFrom;
use prost::Message as _;
use sandbox_guest::disk::{self, Secret};
use sandbox_guest::scripts::{self, RESUME, Runs, SET_UP};
use sha2::{Digest as _, Sha256};
use wire::sandbox_config::Work;
use wire::set_up_news::Of as News;
use wire::set_up_outcome::Of as Came;
use wire::{
    AgentRef, AgentSender, CheckSetUpRequest, Envelope, ErrorCode, MessageBody, Phase,
    SandboxConfig, SandboxState, SandboxStep, Sender, SetUpKept, SetUpOffer, SetUpOutcome,
    SetUpScript, SetUpUse, TellSetUpRequest,
};

use super::work::{self, checkout, work_folder};
use super::{Sandboxed, memory};
use crate::HostId;
use crate::runtime::ProfileRuntime;

/// The file, in the installation's root.
pub(super) const KEPT: &str = "set-up-part";
/// In the root, once the repository was set up on this disk: a hash of the
/// packages that installed.
pub const IS_SET_UP: &str = "set-up";
/// What the scripts print, in the root.
const LOG: &str = "set-up.log";
/// The longest setting up and its checks may take together.
const WITHIN: Duration = Duration::from_secs(30 * 60);
/// How long an agent has had nothing to do before it is taken to have
/// stopped: between its messages it has nothing either.
const STOPPED: i64 = 5_000;
/// How long the device that carries a setup is away before it gets a
/// notification. One coming back is linked again sooner.
const AWAY: u64 = 10_000;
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
    state.offer = kept.offer.clone();
    state.outcome = kept.outcome.clone();
    state.copy_is_old = kept.copy_is_old;
}

fn cannot(said: impl Into<String>) -> wire::Error {
    wire::Error::new(ErrorCode::FailedPrecondition, said)
}

/// Every secret this sandbox was given, but for what its repository has in it
/// for anybody to read.
pub(super) fn secrets(config: &SandboxConfig, folder: &Path) -> Vec<Secret> {
    let repository = config.repository.as_ref();
    let address = repository.map_or("", |repository| &repository.address);
    let mut secrets = disk::secrets(&config.values, address, |value| scripts::has(folder, value));
    if let Some(cloud) = &config.cloud {
        secrets.push(Secret {
            name: "the sandbox's own sign-in".into(),
            value: cloud.token.clone().into_bytes(),
        });
    }
    secrets
}

impl Sandboxed {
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

    /// Whether the chat here works a setup out.
    pub(crate) fn sets_up(&self) -> bool {
        let made_for = matches!(self.config.lock().unwrap().work, Some(Work::SetUpWork(_)));
        made_for || !self.part.lock().unwrap().chat_agent_id.is_empty()
    }

    /// The chat of the agent `agent` is the setup's.
    pub(super) fn is_set_up_by(&self, agent: &[u8]) -> Result<(), String> {
        if self.part.lock().unwrap().chat_agent_id == agent {
            return Ok(());
        }
        self.keep_part(|part| part.chat_agent_id = agent.to_vec())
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
        let mut told = disk::without(said, &secrets(&config, folder));
        if memory::ran_out() {
            told.push_str("\n\nThis machine ran out of memory, and what used most was ended.");
        }
        told
    }

    /// Tries the script on this fresh machine and keeps what came of it,
    /// unless it did or is at it.
    pub(super) fn try_script(self: &Arc<Self>) {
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
            let outcome = sandboxed.tries_script();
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

    fn tries_script(&self) -> SetUpOutcome {
        let mut tried = None;
        let of = self
            .has_repository()
            .map_err(Came::NoRepository)
            .and_then(|folder| {
                let failed = |said: String| Came::Failed(self.told(&folder, &said));
                let script = self.script(&folder).map_err(&failed)?;
                let script = script.ok_or(Came::NoScript(wire::Empty {}))?;
                tried = Some(script.clone());
                self.at_step(SandboxStep::SettingUp, String::new());
                self.proves(&folder, &script).map_err(failed)
            })
            .map_or_else(|of| of, Came::Passed);
        SetUpOutcome {
            script: tried,
            of: Some(of),
        }
    }

    /// The default branch, checked out with its `.env` files in it.
    fn has_repository(&self) -> Result<std::path::PathBuf, String> {
        self.at_step(SandboxStep::Cloning, String::new());
        let config = self.config.lock().unwrap().clone();
        let repository = config.repository.as_ref().ok_or("it has no repository")?;
        self.prepare(repository)?;
        let folder = work::check_out_alone(&work_folder(), repository)
            .map_err(|said| disk::without(&said, &secrets(&config, &self.root)))?;
        work::put_env_files(&self.root, &config)?;
        Ok(folder)
    }

    /// Which script sets the checkout at `folder` up.
    fn script(&self, folder: &Path) -> Result<Option<SetUpScript>, String> {
        let known = self.config.lock().unwrap().set_up.clone();
        let own = scripts::own(folder, "HEAD")
            .map_err(|error| format!("reading how it is set up: {error}"))?;
        Ok(scripts::choose(own, known.as_ref()))
    }

    /// Shows that `script` sets the project up, and that doing so again does
    /// no harm, as a task whose packages have changed does. Answers the hash
    /// of its packages.
    fn proves(&self, folder: &Path, script: &SetUpScript) -> Result<String, String> {
        let io = |error: std::io::Error| format!("setting it up: {error}");
        let runs = self.runs(folder);
        let changed = scripts::put(folder, script).map_err(io)?;
        runs.script(SET_UP)?;
        runs.script(SET_UP).map_err(|said| {
            format!("Run a second time on the same disk, as a changed lockfile has it, {said}")
        })?;
        let config = self.config.lock().unwrap().clone();
        let changed_env = work::put_env_files_again(&self.root, &config)?;
        let hint = |said: String| match &changed_env[..] {
            [] => said,
            paths => format!(
                "{said}\n\nSetup writes in {}, which a later sandbox gets as its person has it: \
                 it was put back before this. Have .agents/resume add what is missing there.",
                paths.join(" and ")
            ),
        };
        if folder.join(RESUME).is_file() {
            runs.script(RESUME).map_err(hint)?;
        }
        for check in &script.checks {
            runs.line(check).map_err(hint)?;
        }
        scripts::put_back(folder, &changed).map_err(io)?;
        let packages = scripts::packages(folder, script).map_err(io)?;
        os::fs::write_durably(&self.root.join(IS_SET_UP), packages.as_bytes()).map_err(io)?;
        Ok(packages)
    }

    /// Sets up what has changed in a task's checkout since the copy its disk
    /// comes from was made, and starts what the project needs running.
    pub(super) fn brings_up_to_date(&self, folder: &Path, from: &StartFrom) -> Result<(), String> {
        let config = self.config.lock().unwrap().clone();
        if config.set_up_use() != SetUpUse::Unspecified {
            return Ok(());
        }
        let Some(script) = self.script(folder)? else {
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
            if had.is_some() && *from == StartFrom::DefaultBranch {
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
        let has_run = self.part.lock().unwrap().resumed_on == boot;
        let is_set_up = self.root.join(IS_SET_UP).exists() || self.sets_up();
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

    /// Offers what the setup's agent wrote for a trial.
    pub(crate) async fn check_set_up(&self, asked: CheckSetUpRequest) -> Result<(), wire::Error> {
        if !self.sets_up() {
            return Err(cannot(
                "this chat does not work out how a repository is set up",
            ));
        }
        if !asked.checks.iter().any(|check| !check.trim().is_empty()) {
            let said = "name at least one command that shows that the project works";
            return Err(wire::Error::new(ErrorCode::InvalidArgument, said));
        }
        let repository = self.config.lock().unwrap().repository.clone();
        let repository = repository.ok_or_else(|| cannot("it has no repository"))?;
        let script = super::blocking(move || {
            let folder = checkout(&work_folder(), &repository).map_err(std::io::Error::other)?;
            let read = |path: &str| std::fs::read_to_string(folder.join(path));
            let default = crate::workspaces::start_commit(&folder, &StartFrom::DefaultBranch)
                .map_err(std::io::Error::other)?;
            let own = scripts::own(&folder, &default)?;
            Ok(SetUpScript {
                setup: read(SET_UP)?,
                resume: read(RESUME).unwrap_or_default(),
                checks: asked.checks,
                inputs: asked.inputs,
                stand_ins: asked.stand_ins,
                instead_of: own.map(|(_, hash)| hash).unwrap_or_default(),
            })
        });
        let script = script.await.map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => cannot(format!("write `{SET_UP}` first")),
            _ => cannot(error.to_string()),
        })?;
        self.keep_part(|part| {
            let number = part.offer.as_ref().map_or(0, |offer| offer.number) + 1;
            part.offer = Some(SetUpOffer {
                number,
                script: Some(script),
            });
        })
        .map_err(cannot)
    }

    /// Tells the setup's agent what came of what it offered.
    pub(crate) async fn tell_set_up(
        &self,
        runtime: &ProfileRuntime,
        told: TellSetUpRequest,
    ) -> Result<(), wire::Error> {
        let agent_id = self.part.lock().unwrap().chat_agent_id.clone();
        let news = told.news.and_then(|news| news.of);
        let news = news.ok_or_else(|| cannot("there is nothing to tell it"))?;
        let mut id = Sha256::new();
        id.update(told.began_at_ms.to_be_bytes());
        id.update(told.of.to_be_bytes());
        id.update(format!("{news:?}"));
        // Before it is sent: what the agent does of it comes after.
        let at = runtime.clock_now();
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
                agent_id,
            }),
            body: Some(wire::envelope::Body::Message(MessageBody {
                text: words(&news, told.tries_left),
                attachments: Vec::new(),
            })),
        };
        let sent = runtime.send_envelope(message).await;
        sent.map_err(|error| error.to_wire())?;
        self.keep_part(|part| {
            part.told_at_ms = at;
            part.answered = part.answered.max(told.of);
        })
        .map_err(cannot)
    }

    /// Whether the setup's agent, one of `agents`, has stopped with nothing
    /// offered and nothing asked.
    pub(super) fn has_stopped(&self, agents: &[store::AgentRow], now: i64) -> bool {
        let part = self.part.lock().unwrap();
        let offered = part.offer.as_ref().map_or(0, |offer| offer.number);
        if part.chat_agent_id.is_empty() || offered > part.answered {
            return false;
        }
        let its = |row: &&store::AgentRow| row.agent.agent == part.chat_agent_id;
        agents.iter().find(its).is_some_and(|row| {
            let since = row.status.phase_since_ms;
            let rests = row.status.phase() == Phase::Idle && row.status.background_jobs == 0;
            let ended = row.lifecycle != wire::Lifecycle::Live as i32;
            (rests || ended) && since > part.told_at_ms && since + STOPPED <= now
        })
    }

    /// Sends the device that carries the setup a notification, where
    /// something here waits for it and it is away: a phone in a pocket does
    /// nothing until it is opened. Whether it is yet to be seen that it is.
    pub(super) async fn calls_for_carrier(&self, runtime: &ProfileRuntime) -> bool {
        let waits = {
            let part = self.part.lock().unwrap();
            let offered = part.offer.as_ref().map_or(0, |offer| offer.number);
            match part.outcome {
                Some(_) => u32::MAX,
                None if offered > part.answered => offered,
                None => return false,
            }
        };
        let config = self.config.lock().unwrap().clone();
        let Ok(carrier) = HostId::from_slice(&config.carried_by_host_id) else {
            return false;
        };
        let is_here = runtime
            .host_entry_of(carrier)
            .is_some_and(|entry| matches!(entry.reach(), Some(wire::trusted::Reach::Online(_))));
        {
            let mut call = self.call.lock().unwrap();
            if is_here || call.made_for >= waits {
                call.away_since = None;
                return false;
            }
            let now = self.now_ms();
            if now < *call.away_since.get_or_insert(now) + AWAY {
                return true;
            }
            call.made_for = waits;
        }
        let phones = crate::terminals::phones(runtime).await;
        let recipients: Vec<PushRecipient> = phones
            .into_iter()
            .filter(|phone| phone.host_id == carrier.as_bytes())
            .collect();
        let address = config.repository.unwrap_or_default().address;
        let name = address.rsplit('/').next().unwrap_or(&address).to_owned();
        let opens = config.notice_opens.unwrap_or_default();
        let push = Push {
            host_id: opens.host_id,
            agent_id: opens.agent_id,
            revision: self.now_ms(),
            name: name.clone(),
            notice: Vec::new(),
            terminal: None,
            set_up_waits: Some(name),
            recipients,
        };
        crate::terminals::send_push(runtime, push);
        false
    }
}

/// The notification of what waits for the device that carries the setup.
#[derive(Default)]
pub(super) struct Call {
    away_since: Option<u64>,
    /// What it was last sent about.
    made_for: u32,
}

fn words(news: &News, tries_left: u32) -> String {
    match news {
        News::Passed(_) => "Your setup works: it was run twice on a fresh machine, and every \
             check passed there. That machine is now what new sandboxes of this repository start \
             from, so there is nothing more to do. Say in a few sentences what the setup does and \
             what it stands in for, and that the person may ask you to put `.agents/setup` and \
             `.agents/resume` in a pull request, so that everybody's sandboxes start this way."
            .to_owned(),
        News::Failed(said) => format!(
            "The setup did not work on a fresh machine, with nothing on it but a clone of the \
             default branch:\n\n{said}\n\nFind out why, change `.agents/setup` or \
             `.agents/resume`, and call check_setup again. {}",
            match tries_left {
                0 | 1 => "This is the last try: after it, work starts without the setup.".into(),
                left => format!("{left} tries are left."),
            }
        ),
        News::Stopped(_) => "You stopped, and nothing is being checked. If the setup is ready, \
             call check_setup. If you need something of the person, ask them with your tool for \
             questions, so that they are told. If you now stop without either, the setup is given \
             up, and work starts without it."
            .to_owned(),
    }
}

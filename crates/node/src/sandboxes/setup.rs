//! Setting a repository up, once for all of a person's devices: what
//! [`sandbox_core::setup`] says to do, done.
//!
//! One device carries a setup from its first step to its last. It writes
//! each in the shared list before it does it, so it goes on from there after
//! a restart, and the others see how far it is.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use sandbox_core::provider::{CopyName, CopyRef, MachineName, Power, ProviderError, Size};
use sandbox_core::setup::{
    self, CLEAN, Ended, Id, News, Next, OfChat, OfTrial, Outcome, Run, Seen, Start, TRIES, Trial,
};
use shared_values::List;
use wire::sandbox_config::Work;
use wire::set_up_news::Of as WireNews;
use wire::set_up_outcome::Of as Came;
use wire::{
    AgentRef, AgentSettings, CheckWork, CreateAgentRequest, ErrorCode, PreparedCopy, PromptInput,
    PromptSubmission, SandboxConfig, SandboxSize, SandboxTrouble, SetUpNews, SetUpPart, SetUpRun,
    SetUpScript, SetUpStanding, SetUpTrial, SetUpUse, SetUpWork, SharedSandbox, SharedSetUp,
    TellSetUpRequest,
};

use super::status::wire_size;
use super::task::starter_of;
use super::{Runtime, Want, awake};
use crate::HostId;
use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;
use crate::sandboxed::GAVE_UP;
use crate::shared::devices::devices;
use crate::shared::sandboxes::{entries, sandboxes, set_up, set_ups};

/// What an agent hears of its repository's setup as it starts another there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Before {
    /// The task starts once the repository is set up.
    Waits,
    /// That was given up, for this reason.
    GaveUp(String),
}

impl std::fmt::Display for Before {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Before::Waits => f.write_str(
                "The repository is being set up first, once for all the person's sandboxes, which \
                 can take half an hour. It starts by itself after that.",
            ),
            Before::GaveUp(said) => {
                write!(f, "It starts on a plain clone. {GAVE_UP}")?;
                match said.is_empty() {
                    true => Ok(()),
                    false => write!(f, "\n\n```\n{said}\n```"),
                }
            }
        }
    }
}

/// How long before what failed is tried again.
const AGAIN: Duration = Duration::from_secs(3);
/// How long the disk of a trial that passed has to be cleaned and kept.
const KEPT_WITHIN: Duration = Duration::from_secs(15 * 60);
/// The longest one call for that may take: a provider may let the search
/// through the whole disk run for ten minutes.
const ANSWERS_WITHIN: Duration = Duration::from_secs(11 * 60);

fn failed(said: impl Into<String>) -> ProviderError {
    ProviderError::Busy {
        retry_after: None,
        said: said.into(),
    }
}

fn id_of(bytes: &[u8]) -> Option<Id> {
    bytes.try_into().ok()
}

/// The setup in the list, as what decides reads it.
fn read(run: &SetUpRun) -> Run {
    let news = run.news.as_ref().and_then(|news| news.of.clone());
    Run {
        chat: id_of(&run.chat_sandbox_id),
        trial: run.trial.as_ref().and_then(|trial| {
            Some(Trial {
                sandbox: id_of(&trial.sandbox_id)?,
                of: trial.of,
                passed: trial.passed,
            })
        }),
        looked: run.looked,
        tried: run.tried,
        failures: run.failures,
        losses: run.losses,
        news: news.map(|news| match news {
            WireNews::Passed(_) => News::Passed,
            WireNews::Failed(said) => News::Failed(said),
            WireNews::Stopped(_) => News::Stopped,
        }),
        nudged: run.nudged,
        refreshes: run.refreshes,
        ended: match run.standing() {
            SetUpStanding::Ready => Some(Ended::Ready),
            SetUpStanding::Failed => Some(Ended::GaveUp),
            SetUpStanding::Working | SetUpStanding::Unspecified => None,
        },
        said: run.said.clone(),
    }
}

fn wire_news(news: News) -> SetUpNews {
    SetUpNews {
        of: Some(match news {
            News::Passed => WireNews::Passed(wire::Empty {}),
            News::Failed(said) => WireNews::Failed(said),
            News::Stopped => WireNews::Stopped(wire::Empty {}),
        }),
    }
}

/// `held` as `run` changes it. `script` is what a new trial tries.
fn written(held: &SetUpRun, run: &Run, script: Option<SetUpScript>) -> SetUpRun {
    let was = held.trial.clone().unwrap_or_default();
    SetUpRun {
        chat_sandbox_id: run.chat.map(Vec::from).unwrap_or_default(),
        trial: run.trial.as_ref().map(|trial| SetUpTrial {
            of: trial.of,
            passed: trial.passed,
            ..match was.sandbox_id == trial.sandbox {
                true => was,
                false => SetUpTrial {
                    sandbox_id: trial.sandbox.to_vec(),
                    script,
                    ..SetUpTrial::default()
                },
            }
        }),
        looked: run.looked,
        tried: run.tried,
        failures: run.failures,
        losses: run.losses,
        news: run.news.clone().map(wire_news),
        nudged: run.nudged,
        refreshes: run.refreshes,
        standing: match run.ended {
            Some(Ended::Ready) => SetUpStanding::Ready,
            Some(Ended::GaveUp) => SetUpStanding::Failed,
            None => SetUpStanding::Working,
        } as i32,
        said: run.said.clone(),
        ..held.clone()
    }
}

/// The setup of the repository at `address`, unless the device that carried
/// it is the person's no more, which nobody goes on with.
fn run_of(list: &List, me: HostId, known: Option<&SharedSetUp>) -> Option<SetUpRun> {
    let run = known?.run.clone()?;
    let carrier = HostId::from_slice(&run.carried_by_host_id).ok()?;
    let is_there = carrier == me || devices(list).iter().any(|(host, _)| *host == carrier);
    is_there.then_some(run)
}

/// The copy a new sandbox of `size` at the provider `provider_id` starts
/// from. Where a machine keeps its size for good only one of that size does.
fn copy_for<'a>(
    known: Option<&'a SharedSetUp>,
    provider_id: &[u8],
    resizes: bool,
    size: Size,
) -> Option<&'a PreparedCopy> {
    let fits = |copy: &&PreparedCopy| {
        copy.provider_id == provider_id && (resizes || copy.size == Some(wire_size(size)))
    };
    known?.copies.iter().find(fits)
}

/// Carries the setup of `address` for as long as it is this device's.
pub(super) async fn carry(runtime: Runtime, address: String) {
    let mut held: Option<(Id, Want)> = None;
    loop {
        let Some(me) = runtime.upgrade() else { return };
        let mut changes = me.shared().changes();
        let mut moved = me.sandboxes.moved.subscribe();
        changes.mark_unchanged();
        moved.mark_unchanged();
        let run = me.carried_by_me(&address);
        me.sweep_trials(&address, run.as_ref());
        let Some(run) = run else {
            me.sandboxes.carried.lock().unwrap().remove(&address);
            // One begun just before that is not missed.
            if me.carried_by_me(&address).is_none() || !me.takes_up(&address) {
                return;
            }
            continue;
        };
        let now = read(&run);
        let seen = me.seen_of(&now);
        let next = now.next(&seen, *uuid::Uuid::new_v4().as_bytes());
        tracing::debug!(address, ?next, "a repository's setup");
        // Held from one look to the next, and let go as soon as nothing waits
        // for it.
        let wants = match &next {
            Next::Hear(id) | Next::Tell(id, _) => Some(*id),
            _ => None,
        };
        if held.as_ref().map(|(id, _)| *id) != wants {
            held =
                wants.and_then(|id| Some((id, me.sandboxes.get(HostId::from_bytes(id))?.want())));
        }
        let done = match next {
            Next::Keep(next) => me.keeps(&address, &run, &seen, &next),
            Next::MakeTrial(trial) => me.makes_trial(&address, &run, &trial).await,
            Next::MakeChat(id, news) => match me.makes_chat(&address, &run, id, news).await {
                Ok(()) => me.keep_run(&address, &run, &now.told(), None),
                Err(error) => Err(error),
            },
            Next::Save(id) => {
                let saved = me.saves(&run, id).await;
                me.is_saved(&address, &run, &now, saved)
            }
            Next::Tell(id, news) => {
                let me = Arc::downgrade(&me);
                match tells(&me, &run, id, news).await {
                    Ok(()) => match me.upgrade() {
                        Some(me) => me.keep_run(&address, &run, &now.told(), None),
                        None => return,
                    },
                    Err(error) => Err(error),
                }
            }
            Next::Hear(_) | Next::Rest => {
                // Its unit may be looked after only in a moment.
                let is_held = wants.is_none() || held.is_some();
                drop(me);
                tokio::select! {
                    _ = changes.changed() => {}
                    _ = moved.changed() => {}
                    () = tokio::time::sleep(AGAIN), if !is_held => {}
                }
                continue;
            }
        };
        drop(me);
        if let Err(error) = done {
            tracing::warn!(error = %error.message, address, "a repository's setup is held up");
            tokio::time::sleep(AGAIN).await;
        }
    }
}

/// Tells the chat `id` what came of what it offered, once it is up.
async fn tells(runtime: &Runtime, run: &SetUpRun, id: Id, news: News) -> Result<(), wire::Error> {
    let chat = HostId::from_bytes(id);
    let _awake = awake(runtime, chat).await?;
    let stops = || wire_error(ErrorCode::Unavailable, "amux is stopping");
    let me = runtime.upgrade().ok_or_else(stops)?;
    let channel = me.reach(chat).await;
    let channel = channel.map_err(|why| why.error(&me.host_name(chat)))?;
    drop(me);
    let told = TellSetUpRequest {
        of: run.tried,
        news: Some(wire_news(news)),
        tries_left: TRIES.saturating_sub(run.failures),
        began_at_ms: run.began_at_ms,
    };
    let mut client = wire::sandbox_control_service_client(channel);
    let answered = client.tell_set_up(told).await;
    answered
        .map(drop)
        .map_err(|status| super::asked::said_by(&status))
}

impl ProfileRuntime {
    pub(super) fn set_up_of(&self, address: &str) -> Option<SharedSetUp> {
        self.shared().read(|list| set_up(list, address))
    }

    fn carried_by_me(&self, address: &str) -> Option<SetUpRun> {
        let run = self.set_up_of(address)?.run?;
        (run.carried_by_host_id == self.host().as_bytes()).then_some(run)
    }

    /// The repositories whose setup is this device's to carry and nobody
    /// carries yet.
    pub(super) fn find_set_ups(&self) -> Vec<String> {
        let me = self.host();
        let carried: Vec<String> = self.shared().read(|list| {
            let mine = set_ups(list).filter(|(_, known)| {
                let run = known.run.as_ref();
                run.is_some_and(|run| run.carried_by_host_id == me.as_bytes())
            });
            mine.map(|(address, _)| address.to_owned()).collect()
        });
        let new = |address: &String| self.takes_up(address);
        carried.into_iter().filter(new).collect()
    }

    fn takes_up(&self, address: &str) -> bool {
        let mut carried = self.sandboxes.carried.lock().unwrap();
        carried.insert(address.to_owned())
    }

    /// Deletes the trials this device started for `address` that no setup
    /// goes by: one that was taken over, or left as this device stopped.
    fn sweep_trials(&self, address: &str, run: Option<&SetUpRun>) {
        let me = self.host();
        let current = run.and_then(|run| run.trial.as_ref());
        let left: Vec<HostId> = self.shared().read(|list| {
            sandboxes(list)
                .filter(|(id, sandbox)| {
                    sandbox.part() == SetUpPart::Trial
                        && sandbox.repository == address
                        && sandbox.started_by_host_id == me.as_bytes()
                        && current.is_none_or(|trial| trial.sandbox_id != id.as_bytes())
                })
                .map(|(id, _)| id)
                .collect()
        });
        for id in left {
            if let Err(error) = self.delete_sandbox(id) {
                tracing::warn!(error = %error.message, sandbox = %id, "a trial's sandbox stays");
            }
        }
    }

    fn seen_of(&self, run: &Run) -> Seen {
        let trial = run.trial.as_ref().map(|trial| trial.sandbox);
        Seen {
            trial: trial.map(|id| self.of_trial(id)).unwrap_or_default(),
            chat: run.chat.map(|id| self.of_chat(id)).unwrap_or_default(),
        }
    }

    /// Why the sandbox `id` never says any more, if it does not.
    fn lost(&self, id: HostId) -> Option<String> {
        if self.is_deleted(id) {
            return Some("its sandbox was deleted".into());
        }
        let unit = self.sandboxes.get(id)?;
        let stands = unit.standing.borrow().clone();
        let lost = [SandboxTrouble::Gone, SandboxTrouble::NeverAnswered];
        lost.contains(&stands.trouble).then_some(stands.said)
    }

    fn of_trial(&self, id: Id) -> OfTrial {
        let id = HostId::from_bytes(id);
        if let Some(said) = self.lost(id) {
            return OfTrial::Lost(said);
        }
        if self.shared_sandbox(id).is_none() {
            return OfTrial::Unmade;
        }
        let unit = self.sandboxes.get(id);
        let heard = unit.and_then(|unit| unit.heard.lock().unwrap().clone());
        match heard.and_then(|heard| heard.outcome).and_then(|it| it.of) {
            None => OfTrial::Unheard,
            Some(came) => OfTrial::Said(match came {
                Came::Passed(_) => Outcome::Passed,
                Came::Failed(said) => Outcome::Failed(said),
                Came::NoScript(_) => Outcome::NoScript,
                Came::NoRepository(said) => Outcome::NoRepository(said),
            }),
        }
    }

    fn of_chat(&self, id: Id) -> OfChat {
        let id = HostId::from_bytes(id);
        let gone = |trouble| trouble == SandboxTrouble::Gone;
        let unit = self.sandboxes.get(id);
        if self.is_deleted(id)
            || unit
                .as_ref()
                .is_some_and(|it| gone(it.standing.borrow().trouble))
        {
            return OfChat::Gone;
        }
        if self.shared_sandbox(id).is_none() {
            return OfChat::Unmade;
        }
        match unit.and_then(|unit| unit.heard.lock().unwrap().clone()) {
            None => OfChat::Unheard,
            // It has no repository to work in.
            Some(heard) if heard.step() == wire::SandboxStep::Failed => OfChat::Gone,
            Some(heard) => OfChat::Said {
                offered: heard.offer.map_or(0, |offer| offer.number),
                stopped: heard.set_up_stopped,
            },
        }
    }

    /// Writes `next` in the place of `run`, unless something else is there by
    /// now. `copy` is one that was just kept.
    fn keep_run(
        &self,
        address: &str,
        run: &SetUpRun,
        next: &Run,
        copy: Option<PreparedCopy>,
    ) -> Result<(), wire::Error> {
        let Some(mut known) = self.set_up_of(address) else {
            return Ok(());
        };
        if known.run.as_ref() != Some(run) {
            return Ok(());
        }
        // What the chat offered, for a trial of that; else what is known.
        let script = match next.trial.as_ref().map(|trial| trial.of) {
            Some(1..) => next.chat.and_then(|chat| {
                let unit = self.sandboxes.get(HostId::from_bytes(chat))?;
                let heard = unit.heard.lock().unwrap().clone();
                heard?.offer?.script
            }),
            _ => known.script.clone(),
        };
        let tried = run.trial.clone().unwrap_or_default();
        known.run = Some(written(run, next, script));
        if let Some(copy) = copy {
            known.script = tried.script;
            let provider = copy.provider_id.clone();
            known.copies.retain(|old| old.provider_id != provider);
            known.copies.push(copy);
        }
        self.keep_set_up(address, &known)
    }

    fn keep_set_up(&self, address: &str, known: &SharedSetUp) -> Result<(), wire::Error> {
        let name = format!("{}{address}", crate::shared::sandboxes::SET_UP);
        let kept = self
            .shared()
            .set(&name, prost::Message::encode_to_vec(known));
        kept.map(drop).map_err(|error| error.to_wire())
    }

    /// Writes the next step. A trial that passes says what it ran and what
    /// that installed only while its daemon is there, so that is written too.
    fn keeps(
        &self,
        address: &str,
        run: &SetUpRun,
        seen: &Seen,
        next: &Run,
    ) -> Result<(), wire::Error> {
        let mut run = run.clone();
        if seen.trial == OfTrial::Said(Outcome::Passed)
            && let Some(trial) = &mut run.trial
            && let Some(unit) =
                id_of(&trial.sandbox_id).and_then(|id| self.sandboxes.get(HostId::from_bytes(id)))
            && let Some(outcome) = unit.heard.lock().unwrap().clone().and_then(|it| it.outcome)
        {
            trial.script = outcome.script;
            if let Some(Came::Passed(packages)) = outcome.of {
                trial.inputs_hash = packages;
            }
            let Some(mut known) = self.set_up_of(address) else {
                return Ok(());
            };
            known.run = Some(run.clone());
            self.keep_set_up(address, &known)?;
        }
        self.keep_run(address, &run, next, None)
    }

    async fn makes_trial(
        &self,
        address: &str,
        run: &SetUpRun,
        trial: &Trial,
    ) -> Result<(), wire::Error> {
        let sandbox = self.part_of(address, run, SetUpPart::Trial);
        let script = run.trial.as_ref().and_then(|trial| trial.script.clone());
        let task = SandboxConfig {
            work: Some(Work::Check(CheckWork {})),
            set_up: script,
            ..self.for_carrier(address, run)
        };
        let id = HostId::from_bytes(trial.sandbox);
        self.make_sandbox(id, sandbox, task).await.map(drop)
    }

    async fn makes_chat(
        &self,
        address: &str,
        run: &SetUpRun,
        id: Id,
        news: Option<News>,
    ) -> Result<(), wire::Error> {
        let repository = address.rsplit('/').next().unwrap_or(address);
        let plain = |c: char| match c.is_ascii_alphanumeric() {
            true => c.to_ascii_lowercase(),
            false => '-',
        };
        let plain: String = repository.chars().map(plain).take(40).collect();
        // The same for the same sandbox, so that making it again lists one.
        let agent_id = uuid::Uuid::from_bytes(id.map(|byte| byte ^ 0x5a));
        let known = self.set_up_of(address).and_then(|known| known.script);
        let first = first_message(address, known.as_ref(), news.as_ref());
        let agent = CreateAgentRequest {
            agent_id: agent_id.as_bytes().to_vec(),
            name: Some(format!("set-up-{}", plain.trim_matches('-'))),
            provider: run.agent_provider.clone(),
            settings: run.agent_settings.clone(),
            initial_prompt: Some(PromptSubmission {
                input_id: id.to_vec(),
                prompt: Some(PromptInput {
                    text: first,
                    ..PromptInput::default()
                }),
                ..PromptSubmission::default()
            }),
            ..CreateAgentRequest::default()
        };
        let sandbox = self.part_of(address, run, SetUpPart::Chat);
        let task = SandboxConfig {
            work: Some(Work::SetUpWork(SetUpWork { agent: Some(agent) })),
            ..self.for_carrier(address, run)
        };
        self.make_sandbox(HostId::from_bytes(id), sandbox, task)
            .await
            .map(drop)
    }

    fn part_of(&self, address: &str, run: &SetUpRun, part: SetUpPart) -> SharedSandbox {
        SharedSandbox {
            repository: address.to_owned(),
            provider_id: run.provider_id.clone(),
            part: part as i32,
            ..SharedSandbox::default()
        }
    }

    /// What has a sandbox send this device a notification while it is away:
    /// it opens a chat that waits.
    fn for_carrier(&self, address: &str, run: &SetUpRun) -> SandboxConfig {
        let waiting = self.shared().read(|list| {
            sandboxes(list)
                .find(|(_, sandbox)| waits_for(sandbox, address))
                .and_then(|(id, sandbox)| {
                    Some(AgentRef {
                        host_id: id.as_bytes().to_vec(),
                        agent_id: sandbox.chat?.agent_id,
                    })
                })
        });
        SandboxConfig {
            carried_by_host_id: run.carried_by_host_id.clone(),
            notice_opens: waiting,
            ..SandboxConfig::default()
        }
    }

    /// Takes the person's things off the disk of the trial that passed, and
    /// keeps it. Its machine is up, or is started again for it.
    async fn saves(self: &Arc<Self>, run: &SetUpRun, id: Id) -> Result<PreparedCopy, OfTrial> {
        let until = tokio::time::Instant::now() + KEPT_WITHIN;
        loop {
            let tried = tokio::time::timeout(ANSWERS_WITHIN, self.saves_once(run, id)).await;
            let error = match tried {
                Ok(Ok(kept)) => return kept,
                Ok(Err(ProviderError::Gone)) => {
                    return Err(OfTrial::Lost(ProviderError::Gone.to_string()));
                }
                Ok(Err(error)) => error,
                Err(_) => failed("it did not answer"),
            };
            tracing::info!(%error, "a set-up disk is not kept yet");
            if tokio::time::Instant::now() >= until {
                return Err(OfTrial::Lost(format!(
                    "its disk could not be kept: {error}"
                )));
            }
            tokio::time::sleep(AGAIN).await;
        }
    }

    async fn saves_once(
        self: &Arc<Self>,
        run: &SetUpRun,
        id: Id,
    ) -> Result<Result<PreparedCopy, OfTrial>, ProviderError> {
        let account = self.account_of(&run.provider_id);
        let (provider, mark) = account.ok_or_else(|| failed("its account is not connected"))?;
        let sandbox = self.shared_sandbox(HostId::from_bytes(id));
        let machine = sandbox.and_then(|sandbox| sandbox.machine);
        let machine = machine.ok_or(ProviderError::Gone)?;
        let size = machine.size.unwrap_or_default();
        let name = CopyName::new(&mark, &id);
        let listing = provider.list().await?;
        let saved = match listing.copies.iter().find(|copy| copy.name == name) {
            // The answer was lost, or this device stopped before it wrote so.
            Some(copy) => copy.clone(),
            None => {
                let there = listing.machine(&MachineName(machine.name));
                let there = there.ok_or(ProviderError::Gone)?;
                if there.power != Power::Running {
                    let size = Size {
                        cpus: size.cpus,
                        memory_gb: size.memory_gb,
                    };
                    provider.start(&there.id, size).await?;
                    return Err(failed("its machine is starting"));
                }
                let ran = provider.run(&there.id, CLEAN, b"").await?;
                if let Some(said) = setup::cleaned(&ran)? {
                    return Ok(Err(OfTrial::Unclean(said)));
                }
                provider.save_copy(&there.id, &name).await?
            }
        };
        let trial = run.trial.clone().unwrap_or_default();
        Ok(Ok(PreparedCopy {
            provider_id: run.provider_id.clone(),
            id: saved.id.0,
            inputs_hash: trial.inputs_hash,
            made_at_ms: self.clock_now(),
            size: Some(size),
        }))
    }

    fn is_saved(
        &self,
        address: &str,
        run: &SetUpRun,
        now: &Run,
        saved: Result<PreparedCopy, OfTrial>,
    ) -> Result<(), wire::Error> {
        let (trial, copy) = match saved {
            Ok(copy) => (OfTrial::Kept, Some(copy)),
            Err(OfTrial::Unclean(said)) => (OfTrial::Unclean(left_behind(&said)), None),
            Err(other) => (other, None),
        };
        let seen = Seen {
            trial,
            ..Seen::default()
        };
        match now.next(&seen, *uuid::Uuid::new_v4().as_bytes()) {
            Next::Keep(next) => self.keep_run(address, run, &next, copy),
            other => unreachable!("a disk that was kept or was not is written: {other:?}"),
        }
    }

    /// The machine of the sandbox `id` is being made into a copy, and is
    /// nobody's to start, stop or tell anything.
    pub(super) fn is_being_kept(&self, id: HostId, sandbox: &SharedSandbox) -> bool {
        let run = || self.set_up_of(&sandbox.repository)?.run?.trial;
        sandbox.part() == SetUpPart::Trial
            && run().is_some_and(|trial| trial.passed && trial.sandbox_id == id.as_bytes())
    }

    /// The size new sandboxes of the repository get at `provider_id`, and
    /// whether that can be changed later.
    fn size_at(self: &Arc<Self>, provider_id: &[u8], address: &str) -> Option<(Size, bool)> {
        let facts = self.account_of(provider_id)?.0.facts();
        let size = self.size_for(address).map(|size| {
            facts.nearest(Size {
                cpus: size.cpus,
                memory_gb: size.memory_gb,
            })
        });
        Some((size.unwrap_or(facts.default_size), facts.resizes))
    }

    /// What stands between a new task and its repository set up, for the agent
    /// that starts it. None for a task that starts with everything in place,
    /// or has no repository.
    pub(super) fn set_up_before(self: &Arc<Self>, sandbox: &SharedSandbox) -> Option<Before> {
        if sandbox.repository.is_empty() {
            return None;
        }
        match self.starts(sandbox) {
            Start::Begin | Start::Wait => Some(Before::Waits),
            Start::Regardless => {
                let run = self.set_up_of(&sandbox.repository)?.run?;
                Some(Before::GaveUp(run.said))
            }
            Start::FromCopy | Start::Bare => None,
        }
    }

    /// Whether the task of `sandbox` is to start yet. Begins the setup it
    /// waits for, where nobody has.
    pub(super) async fn waits_for_set_up(self: &Arc<Self>, sandbox: &SharedSandbox) -> bool {
        if !waits_for(sandbox, &sandbox.repository) {
            return false;
        }
        match self.starts(sandbox) {
            Start::Begin => {
                let task = |id| self.task_for(id)?.work;
                let ours = self.shared().read(|list| {
                    let chat = |other: &SharedSandbox| other.chat == sandbox.chat;
                    entries(list)
                        .find(|(_, other)| chat(other))
                        .map(|(id, _)| id)
                });
                let settings = match ours.and_then(task) {
                    Some(Work::Task(agent)) => agent.settings,
                    _ => None,
                };
                // It is the person's, for every sandbox after it: what an
                // agent picked is for its one subagent.
                let settings = match (starter_of(sandbox), &sandbox.chat) {
                    (Some(_), Some(chat)) => self.usual_settings(&chat.provider).await,
                    _ => settings,
                };
                if let Err(error) = self.begin_set_up(sandbox, settings, false) {
                    tracing::warn!(error = %error.message, "a repository's setup does not begin");
                }
                true
            }
            Start::Wait => true,
            Start::FromCopy | Start::Regardless | Start::Bare => false,
        }
    }

    /// The model and effort a new agent of `provider` gets here when nobody
    /// says.
    async fn usual_settings(&self, provider: &str) -> Option<AgentSettings> {
        let mut nothing_said = CreateAgentRequest {
            provider: provider.to_owned(),
            ..CreateAgentRequest::default()
        };
        let usual = crate::delegation::in_sandbox(self, &mut nothing_said).await;
        usual.ok()
    }

    fn starts(self: &Arc<Self>, sandbox: &SharedSandbox) -> Start {
        let copy = self.copy_to_start_from(sandbox);
        let known = self.set_up_of(&sandbox.repository);
        let me = self.host();
        let run = self.shared().read(|list| run_of(list, me, known.as_ref()));
        let run = run.as_ref().map(read);
        setup::start(run.as_ref(), copy.is_some(), sandbox.without_set_up)
    }

    /// The copy a new machine of the sandbox starts from; none for one that
    /// starts bare.
    pub(super) fn copy_to_start_from(
        self: &Arc<Self>,
        sandbox: &SharedSandbox,
    ) -> Option<PreparedCopy> {
        if sandbox.part() != SetUpPart::Unspecified
            || sandbox.without_set_up
            || sandbox.repository.is_empty()
        {
            return None;
        }
        let (size, resizes) = self.size_at(&sandbox.provider_id, &sandbox.repository)?;
        let known = self.set_up_of(&sandbox.repository);
        copy_for(known.as_ref(), &sandbox.provider_id, resizes, size).cloned()
    }

    /// The provider does not have `copy` any more.
    pub(super) fn copy_is_gone(&self, address: &str, copy: &CopyRef) -> Result<(), wire::Error> {
        let Some(mut known) = self.set_up_of(address) else {
            return Ok(());
        };
        known.copies.retain(|held| held.id != copy.0);
        self.keep_set_up(address, &known)
    }

    /// Every copy new sandboxes start from.
    pub(super) fn copies_in_use(&self) -> BTreeSet<CopyRef> {
        self.shared().read(|list| {
            let copies = set_ups(list).flat_map(|(_, known)| known.copies);
            copies.map(|copy| CopyRef(copy.id)).collect()
        })
    }

    /// Begins a setup of the sandbox's repository, carried by this device,
    /// with an agent like the sandbox's own.
    fn begin_set_up(
        &self,
        sandbox: &SharedSandbox,
        settings: Option<AgentSettings>,
        refreshes: bool,
    ) -> Result<(), wire::Error> {
        let settings = settings.unwrap_or_default();
        let provider = sandbox.chat.as_ref().map(|chat| chat.provider.clone());
        let begun = SetUpRun {
            carried_by_host_id: self.host().as_bytes().to_vec(),
            provider_id: sandbox.provider_id.clone(),
            agent_provider: provider.unwrap_or_default(),
            // Its permission is the sandbox's to settle: nobody watches.
            agent_settings: Some(AgentSettings {
                model: settings.model,
                effort: settings.effort,
                ..AgentSettings::default()
            }),
            ..SetUpRun::default()
        };
        self.begin(&sandbox.repository, begun, refreshes)
    }

    fn begin(&self, address: &str, begun: SetUpRun, refreshes: bool) -> Result<(), wire::Error> {
        let mut known = self.set_up_of(address).unwrap_or_default();
        let last = known.run.take().map(|run| read(&run)).unwrap_or_default();
        // The chat that worked it out before knows most about it.
        let chat = last.chat.filter(|chat| {
            !self.is_deleted(HostId::from_bytes(*chat)) && self.of_chat(*chat) != OfChat::Gone
        });
        let run = Run::begin(chat, last.tried, refreshes);
        let begun = SetUpRun {
            began_at_ms: self.clock_now(),
            ..begun
        };
        known.run = Some(written(&begun, &run, None));
        self.keep_set_up(address, &known)
    }

    /// Has a new copy made, where the packages of the repository's default
    /// branch have changed since the one the sandbox came from. The device
    /// that started the sandbox does, and at most once a day.
    pub(super) fn refresh_copy(self: &Arc<Self>, sandbox: &SharedSandbox) {
        let Some(copy) = self.copy_to_start_from(sandbox) else {
            return;
        };
        let known = self.set_up_of(&sandbox.repository);
        let run = known.and_then(|known| known.run);
        let ms = |at: i64| at.max(0) as u64;
        let began = run.as_ref().map_or(0, |run| ms(run.began_at_ms));
        let now = ms(self.clock_now());
        let run = run.as_ref().map(read);
        if sandbox.started_by_host_id != self.host().as_bytes()
            || !setup::is_refresh_due(run.as_ref(), ms(copy.made_at_ms), began, now)
        {
            return;
        }
        if let Err(error) = self.begin_set_up(sandbox, None, true) {
            tracing::warn!(error = %error.message, "a repository's copy is not made afresh");
        }
    }

    /// Works out how the repository is set up afresh, because its person says
    /// so.
    pub(crate) fn set_up_repository(
        &self,
        address: &str,
        provider_id: Vec<u8>,
    ) -> Result<(), wire::Error> {
        let provider_id = self.provider_for(provider_id, address)?;
        let known = self.set_up_of(address).unwrap_or_default();
        if known
            .run
            .as_ref()
            .is_some_and(|run| read(run).is_under_way())
        {
            return Ok(());
        }
        let last = known.run.unwrap_or_default();
        // With the agent the last one had, or that of any chat there is.
        let provider = Some(last.agent_provider).filter(|it| !it.is_empty());
        let provider = provider.or_else(|| {
            self.shared().read(|list| {
                let of = |(_, sandbox): (_, SharedSandbox)| Some(sandbox.chat?.provider);
                sandboxes(list).find_map(of)
            })
        });
        let begun = SetUpRun {
            carried_by_host_id: self.host().as_bytes().to_vec(),
            provider_id,
            agent_provider: provider.unwrap_or_else(|| wire::agents::claude().id.to_owned()),
            agent_settings: last.agent_settings,
            ..SetUpRun::default()
        };
        self.begin(address, begun, false)
    }

    /// Has the task of the sandbox `id` start on a bare machine.
    pub(crate) fn start_without_set_up(&self, id: HostId) -> Result<(), wire::Error> {
        let unit = self.sandbox_unit(id)?;
        let changed = self.change_sandbox(&unit, |sandbox| sandbox.without_set_up = true);
        changed.map_err(|error| wire_error(ErrorCode::Internal, error.to_string()))
    }

    /// What a task is told of its repository's setup as it starts.
    pub(super) fn set_up_for(&self, sandbox: &SharedSandbox, task: SandboxConfig) -> SandboxConfig {
        if sandbox.part() != SetUpPart::Unspecified {
            return task;
        }
        let known = self.set_up_of(&sandbox.repository).unwrap_or_default();
        let from_copy = sandbox
            .machine
            .as_ref()
            .is_some_and(|it| !it.copy.is_empty());
        let used = match () {
            () if from_copy => SetUpUse::Unspecified,
            () if sandbox.without_set_up => SetUpUse::None,
            () => SetUpUse::GaveUp,
        };
        let run = known.run.unwrap_or_default();
        SandboxConfig {
            set_up: known.script,
            set_up_use: used as i32,
            set_up_said: match used {
                SetUpUse::GaveUp => run.said,
                _ => String::new(),
            },
            ..task
        }
    }

    /// The sandbox that does what `sandbox` waits for, if it waits: its
    /// setup's chat, else the trial there is.
    pub(super) fn waited_for(&self, sandbox: &SharedSandbox) -> Option<Vec<u8>> {
        if !waits_for(sandbox, &sandbox.repository) {
            return None;
        }
        let run = self.set_up_of(&sandbox.repository)?.run?;
        if !read(&run).is_under_way() {
            return None;
        }
        let chat = Some(run.chat_sandbox_id).filter(|chat| !chat.is_empty());
        chat.or_else(|| Some(run.trial?.sandbox_id))
    }

    pub(super) fn wire_size_at(
        self: &Arc<Self>,
        sandbox: &SharedSandbox,
        copy: Option<&PreparedCopy>,
    ) -> Option<SandboxSize> {
        let (size, resizes) = self.size_at(&sandbox.provider_id, &sandbox.repository)?;
        let copied = copy.and_then(|copy| copy.size).filter(|_| !resizes);
        Some(copied.unwrap_or_else(|| wire_size(size)))
    }
}

/// Whether `sandbox` is a task of the repository's that starts from its
/// setup, and has no machine yet.
fn waits_for(sandbox: &SharedSandbox, address: &str) -> bool {
    sandbox.part() == SetUpPart::Unspecified
        && sandbox.machine.is_none()
        && !sandbox.told
        && !sandbox.repository.is_empty()
        && sandbox.repository == address
}

fn left_behind(said: &str) -> String {
    format!(
        "It worked, but it left something secret of the person's on the disk, which every later \
         sandbox would start with:\n{said}\nRead a secret from the environment or the `.env` file \
         where it is needed, each time, and have the setup write none of it anywhere else."
    )
}

/// What the setup's chat begins with. A person reads it too.
fn first_message(address: &str, known: Option<&SetUpScript>, news: Option<&News>) -> String {
    let mut text = format!(
        "Work out how to set up {address} on a fresh machine like this one, so that every later \
         sandbox of it starts ready to work: its packages installed, what it needs running \
         running, and its tests passing. The repository is in the folder you are in. You may do \
         anything on this machine.

Write two files:

- `.agents/setup`: a shell script that takes a fresh clone of the default branch to there. It is \
run once on a machine whose disk is then kept, and again by later work whose packages have \
changed, so running it twice must do no harm.
- `.agents/resume`: starts what the project needs running, such as a database. It is run after \
every start of a machine, when nothing is. Leave it out if there is nothing to start.

What to know:

- The machine is Ubuntu with Docker and the common languages, and you are root. The `.env` files \
the person gave are in place.
- Every later sandbox gets those `.env` files as the person has them. What setup adds to one is \
gone there, so have `.agents/resume` add what is missing, each time.
- Only those two files leave this machine. Whatever you install or change by hand has to be in \
them, and so has a file the repository lacks.
- Neither may wait for something it starts: leave servers running in the background, and wait \
only until they answer.
- A container keeps the environment it was made with, so do not make one with a secret in it that \
is to be kept. No secret of the person's may be written anywhere on the disk but the `.env` files \
and the sign-ins that are here already. The disk is searched for them, and not kept if one is \
found.
- If the project needs something you cannot have here, such as a paid service, stand something in \
for it that makes the project work, and say so when you have the setup checked. Ask the person, \
with your tool for questions, only for what nobody could stand in for or find out.

Somebody is waiting for this, and it is there once it was checked, so do not run everything the \
project has. Once it runs here and a few of its tests pass, one file of each kind it has, such as \
those that need the database or a browser, that is enough. Give whatever could hang a time limit.

Then call the tool `check_setup` with commands that show the same within a few minutes: its build \
where it has one, and those few tests. A fresh machine then runs setup twice, puts the `.env` \
files back as they were given, and runs resume and your checks. End your turn after calling it: \
what came of that arrives as a message."
    );
    if let Some(known) = known.filter(|known| !known.setup.is_empty()) {
        text.push_str(&format!(
            "\n\nThis script did it until now:\n\n```\n{}\n```",
            known.setup.trim_end()
        ));
    }
    if let Some(News::Failed(said)) = news {
        text.push_str(&format!(
            "\n\nWhat is there now, the repository's own or what was worked out before, was just \
             tried on a fresh machine and does not work:\n\n{said}"
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is decided is decided from what the list has, so nothing of it
    /// may be lost on the way there and back.
    #[test]
    fn a_setup_is_the_same_after_it_was_in_the_list() {
        let trial = |passed| Trial {
            sandbox: [2; 16],
            of: 2,
            passed,
        };
        let begun = Run::begin(None, 0, true);
        let runs = [
            begun.clone(),
            Run {
                chat: Some([1; 16]),
                trial: Some(trial(false)),
                looked: true,
                tried: 1,
                failures: 1,
                losses: 2,
                news: Some(News::Failed("no psql".into())),
                nudged: true,
                refreshes: false,
                ended: None,
                said: "no psql".into(),
            },
            Run {
                trial: Some(trial(true)),
                news: Some(News::Stopped),
                ended: Some(Ended::GaveUp),
                ..begun.clone()
            },
            Run {
                news: Some(News::Passed),
                ended: Some(Ended::Ready),
                ..begun
            },
        ];
        for run in runs {
            assert_eq!(read(&written(&SetUpRun::default(), &run, None)), run);
        }
    }

    /// Two devices, one of which was the person's old laptop.
    #[test]
    fn a_setup_whose_device_is_gone_is_nobodys() {
        let (me, other) = (HostId::from_u128(1), HostId::from_u128(2));
        let known = |carrier: HostId| SharedSetUp {
            run: Some(SetUpRun {
                carried_by_host_id: carrier.as_bytes().to_vec(),
                ..SetUpRun::default()
            }),
            ..SharedSetUp::default()
        };
        let list = List::default();
        assert!(run_of(&list, me, Some(&known(me))).is_some());
        assert!(run_of(&list, me, Some(&known(other))).is_none());
    }
}

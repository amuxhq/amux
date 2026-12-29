//! Making the disk a repository's new sandboxes start from, once at each
//! provider for all of a person's devices: what [`sandbox_core::setup`] says to
//! do, done. And what comes before it: hearing what an agent proposes, and its
//! person's answer.
//!
//! One device carries a run from step to step. It writes each in the shared
//! list before it does it, so it goes on from there after a restart, and any
//! other does once this one is away.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use prost::Message as _;
use sandbox_core::device::{Ms, Trouble};
use sandbox_core::provider::{CopyName, CopyRef, MachineName, Power, ProviderError, Size};
use sandbox_core::settings;
use sandbox_core::setup::{AWAY, Begun, CLEAN, Clean, Copy, Ended, Id, Next, Run, Seen, is_due};
use sandbox_guest::files::{file_name, is_of_a_setup, names, with_added};
use sandbox_guest::scripts;
use shared_values::List;
use wire::sandbox_config::Work;
use wire::set_up_outcome::Of as Came;
use wire::{
    AddedToFile, AgentRef, ErrorCode, MakeCopyWork, PreparedCopy, SandboxConfig, SandboxPurpose,
    SandboxState, SandboxStep, SetUpAnswer, SetUpProposal, SetUpRun, SetUpScript, SetUpStanding,
    SharedFile, SharedSandbox, SharedSetUp, SharedSetUpAnswered, SharedSetUpNo,
    SharedSetUpProposal, SharedSetUpScript, TellSetUpRequest,
};

use super::status::wire_size;
use super::{Runtime, Want, awake};
use crate::HostId;
use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;
use crate::shared::SharedError;
use crate::shared::files::inside;
use crate::shared::sandboxes::{
    ANSWERED, PROPOSAL, SCRIPT, SetUpAt, answered, has_no, is_older, no_name, no_to_name, proposal,
    proposals, sandboxes, script, set_up, set_ups, set_ups_of, taken_away_at,
};

/// How long before what failed is tried again.
const AGAIN: Duration = Duration::from_secs(3);
/// How long the disk of a clean machine that was set up has to be cleaned and kept.
const KEPT_WITHIN: Duration = Duration::from_secs(15 * 60);
/// The longest one try at that may take. A provider may let the cleaning run
/// for ten minutes.
const ANSWERS_WITHIN: Duration = Duration::from_secs(11 * 60);
const DELETED_WITHIN: Duration = Duration::from_secs(60);

fn failed(said: impl Into<String>) -> ProviderError {
    ProviderError::busy(said)
}

fn id_of(bytes: &[u8]) -> Option<Id> {
    bytes.try_into().ok()
}

/// The making of a copy in the list, as what decides reads it.
fn read(run: &SetUpRun) -> Run {
    Run {
        machine: id_of(&run.sandbox_id).map(|sandbox| Clean {
            sandbox,
            ran: run.ran,
        }),
        losses: run.losses,
        ended: match run.standing() {
            SetUpStanding::Ready => Some(Ended::Ready),
            SetUpStanding::Failed => Some(Ended::Failed),
            SetUpStanding::Lost => Some(Ended::Lost),
            SetUpStanding::Working | SetUpStanding::Unspecified => None,
        },
        said: run.said.clone(),
        tells: run.tells.is_some(),
    }
}

/// `held` as `run` changes it.
fn written(held: &SetUpRun, run: &Run) -> SetUpRun {
    let machine = run.machine.as_ref();
    SetUpRun {
        sandbox_id: machine.map_or_else(Vec::new, |machine| machine.sandbox.to_vec()),
        ran: machine.is_some_and(|machine| machine.ran),
        losses: run.losses,
        standing: match run.ended {
            Some(Ended::Ready) => SetUpStanding::Ready,
            Some(Ended::Failed) => SetUpStanding::Failed,
            Some(Ended::Lost) => SetUpStanding::Lost,
            None => SetUpStanding::Working,
        } as i32,
        said: run.said.clone(),
        tells: held.tells.clone().filter(|_| run.tells),
        ..held.clone()
    }
}

/// Whether the next sandbox of the repository at `address` sets it up: nobody
/// did, or said no, or has yet to answer, and it is not known not to work.
pub(super) fn sets_up_first(list: &List, address: &str) -> bool {
    let of_it = |(_, held): (HostId, SharedSetUpProposal)| {
        held.repository == address && held.proposal.as_ref().is_none_or(is_of_a_setup)
    };
    let ran = set_ups_of(list, address).any(|(_, known)| known.run.is_some());
    !address.is_empty()
        && script(list, address).is_none()
        && !has_no(list, address)
        && !ran
        && !proposals(list).any(of_it)
}

/// Why the repository at `address` is not set up, where that was tried, and
/// the chat that says more.
pub(super) fn not_set_up(list: &List, address: &str) -> Option<(String, AgentRef)> {
    if script(list, address).is_some() {
        return None;
    }
    let cannot = proposals(list).find_map(|(sandbox, held)| {
        let proposal = held.proposal?;
        let cannot = proposal.script.is_none() && is_of_a_setup(&proposal);
        let of_it = held.repository == address && cannot;
        of_it.then(|| (proposal.summary.clone(), chat_of(sandbox, &proposal)))
    });
    cannot.or_else(|| {
        set_ups_of(list, address).find_map(|(_, known)| {
            let run = known.run?;
            let failed = run.standing() == SetUpStanding::Failed;
            let chat = run.script?.chat?;
            failed.then(|| ("Its setup did not work on a clean machine.".into(), chat))
        })
    })
}

/// What a clean machine that says `said` has come to.
fn came_of(said: SandboxState) -> Seen {
    let failed = said.step() == SandboxStep::Failed;
    match said.outcome.and_then(|outcome| outcome.of) {
        Some(Came::Ran(_)) => Seen::Ran,
        Some(Came::Failed(said)) => Seen::Failed(said),
        // Before its script began: GitHub was down, say.
        None if failed => Seen::Lost(said.said),
        None => Seen::Unheard,
    }
}

/// What changes on the list as the setup of the repository at `address` is
/// forgotten. What was proposed counts as answered, or an agent that proposed
/// once would stand in the way of the next one's trying for good.
fn forgotten(list: &List, address: &str) -> Vec<(String, Option<Vec<u8>>)> {
    let nos = no_name(address, "");
    let said_no = list.under(&nos).map(|(hash, ..)| format!("{nos}{hash}"));
    let made = set_ups_of(list, address).map(|(at, _)| at.name());
    let used = std::iter::once(format!("{SCRIPT}{address}")).chain(made);
    let gone = used.chain(said_no).map(|name| (name, None));
    let of_it = proposals(list).filter(|(_, held)| held.repository == address);
    let asked = of_it.flat_map(|(id, held)| {
        let mut came = answered(list, id);
        came.number = came.number.max(held.proposal.unwrap_or_default().number);
        [
            (format!("{ANSWERED}{id}"), Some(came.encode_to_vec())),
            (format!("{PROPOSAL}{id}"), None),
        ]
    });
    gone.chain(asked).collect()
}

/// Whether the list lacks the proposal with `number` of the sandbox `id`, and
/// nobody has answered it.
fn is_unheard(list: &List, id: HostId, number: u32) -> bool {
    let held = proposal(list, id).and_then(|held| held.proposal);
    held.is_none_or(|held| held.number < number) && answered(list, id).number < number
}

/// Whether a sandbox may offer `added` for the later ones of the repository at
/// `address`: it says lines and nothing else, for a file they get or a `.env`.
fn may_add(list: &List, address: &str, added: &AddedToFile) -> bool {
    let is_shared = list.get(&file_name(address, &added.path)).is_some();
    names(added).is_some()
        && inside(&added.path).is_ok()
        && settings::takes_lines(&added.path, is_shared)
}

fn chat_of(sandbox: HostId, proposal: &SetUpProposal) -> AgentRef {
    AgentRef {
        host_id: sandbox.as_bytes().to_vec(),
        agent_id: proposal.agent_id.clone(),
    }
}

/// The copy a new sandbox of `size` starts from. Where a machine keeps its size
/// for good only one of that size does.
fn copy_for(known: SharedSetUp, resizes: bool, size: Size) -> Option<PreparedCopy> {
    known
        .copy
        .filter(|copy| resizes || copy.size == Some(wire_size(size)))
}

fn read_copy(copy: &PreparedCopy) -> Copy {
    Copy {
        script: copy.script_hash.clone(),
        clean_at: ms(copy.clean_at_ms),
        updates: copy.updates,
        base: Some(copy.base.clone()).filter(|base| !base.is_empty()),
    }
}

fn ms(at: i64) -> Ms {
    at.max(0) as Ms
}

/// Carries the making of the copy at `at` for as long as it is this device's,
/// and takes it over from one that is away.
pub(super) async fn carry(runtime: Runtime, at: SetUpAt) {
    let mut held: Option<(Id, Want)> = None;
    // Since when the device that carries it is out of reach.
    let mut away_since: Option<i64> = None;
    loop {
        let Some(me) = runtime.upgrade() else { return };
        let mut changes = me.shared().changes();
        let mut moved = me.sandboxes.moved.subscribe();
        let mut hosts = me.subscribe_hosts();
        changes.mark_unchanged();
        moved.mark_unchanged();
        hosts.mark_unchanged();
        let Some(run) = me.set_up_of(&at).and_then(|known| known.run) else {
            // It was forgotten in the middle of it.
            me.sweep_machines(&at, None);
            me.sandboxes.carried.lock().unwrap().remove(&at);
            // One begun just before that is not missed.
            let begun = me.set_up_of(&at).is_some_and(|known| known.run.is_some());
            if !begun || !me.takes_up(&at) {
                return;
            }
            continue;
        };
        if run.carried_by_host_id != me.host().as_bytes() {
            held = None;
            let is_over = read(&run).next(&Seen::Unmade, [0; 16]) == Next::Rest;
            let carrier = HostId::from_slice(&run.carried_by_host_id);
            if is_over || carrier.is_ok_and(|carrier| me.is_linked(carrier)) {
                away_since = None;
            } else if away_since.is_none() {
                away_since = Some(me.clock_now());
            }
            let takes_over_at = away_since.map_or(i64::MAX, |since| since + AWAY as i64);
            let clock = me.clock().clone();
            if clock.now_ms() >= takes_over_at {
                away_since = None;
                if let Err(error) = me.takes_over(&at, &run) {
                    tracing::warn!(error = %error.message, ?at, "a copy is not taken over");
                }
            }
            drop(me);
            tokio::select! {
                _ = changes.changed() => {}
                _ = hosts.changed() => {}
                () = clock.sleep_until(takes_over_at) => {}
            }
            continue;
        }
        away_since = None;
        me.sweep_machines(&at, Some(&run));
        let now = read(&run);
        let next = now.next(&me.seen_of(&now), *uuid::Uuid::new_v4().as_bytes());
        tracing::debug!(?at, ?next, "a repository's copy");
        // Held from one look to the next, and let go as soon as nothing waits
        // for it.
        let wants = match &next {
            Next::Hear(id) => Some(*id),
            _ => None,
        };
        if held.as_ref().map(|(id, _)| *id) != wants {
            held =
                wants.and_then(|id| Some((id, me.sandboxes.get(HostId::from_bytes(id))?.want())));
        }
        let done = match next {
            Next::Keep(next) => me.keep_run(&at, &run, &next, None),
            Next::Make(id) => me.makes_machine(&at, &run, id).await,
            Next::Save(id) => {
                let last = me.set_up_of(&at).and_then(|known| known.copy);
                let saved = me.saves(&at, &run, id).await;
                let done = me.is_saved(&at, &run, &now, saved);
                if let Some(last) = last {
                    me.lets_go(&at, &CopyRef(last.id)).await;
                }
                done
            }
            Next::Tell(said) => {
                let me = Arc::downgrade(&me);
                match tells(&me, &run, said).await {
                    Ok(()) => match me.upgrade() {
                        Some(me) => me.keep_run(&at, &run, &now.told(), None),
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
            tracing::warn!(error = %error.message, ?at, "a repository's copy is held up");
            tokio::time::sleep(AGAIN).await;
        }
    }
}

/// Tells the chat `run` says that what it ran does not work, waking its sandbox.
/// One that is gone is told nothing.
async fn tells(runtime: &Runtime, run: &SetUpRun, failed: String) -> Result<(), wire::Error> {
    let stops = || wire_error(ErrorCode::Unavailable, "amux is stopping");
    let chat = run
        .tells
        .clone()
        .and_then(|chat| Some((HostId::from_slice(&chat.host_id).ok()?, chat.agent_id)));
    let Some((sandbox, agent_id)) = chat else {
        return Ok(());
    };
    let is_gone = |me: &ProfileRuntime| {
        let unit = me.sandboxes.get(sandbox);
        let is_lost = |trouble| trouble == Some(Trouble::Gone);
        me.is_deleted(sandbox) || unit.is_none_or(|unit| is_lost(unit.standing.borrow().trouble))
    };
    if is_gone(&*runtime.upgrade().ok_or_else(stops)?) {
        return Ok(());
    }
    let _awake = awake(runtime, sandbox).await?;
    let me = runtime.upgrade().ok_or_else(stops)?;
    let channel = me.reach(sandbox).await;
    let channel = channel.map_err(|why| why.error(&me.host_name(sandbox)))?;
    drop(me);
    let told = TellSetUpRequest {
        agent_id,
        failed,
        began_at_ms: run.began_at_ms,
        is_in_use: run.script == run.before,
    };
    let mut client = wire::sandbox_control_service_client(channel);
    let answered = client.tell_set_up(told).await;
    answered
        .map(drop)
        .map_err(|status| super::asked::said_by(&status))
}

impl ProfileRuntime {
    fn set_up_of(&self, at: &SetUpAt) -> Option<SharedSetUp> {
        self.shared().read(|list| set_up(list, at))
    }

    /// Those whose making nobody follows here yet.
    pub(super) fn find_set_ups(&self) -> Vec<SetUpAt> {
        let all: Vec<SetUpAt> = self.shared().read(|list| {
            let run = set_ups(list).filter(|(_, known)| known.run.is_some());
            run.map(|(at, _)| at).collect()
        });
        let new = |at: &SetUpAt| self.takes_up(at);
        all.into_iter().filter(new).collect()
    }

    fn takes_up(&self, at: &SetUpAt) -> bool {
        self.sandboxes.carried.lock().unwrap().insert(at.clone())
    }

    /// Goes on with `run`, whose device is away. Should that be at it all the
    /// same, each step finds what the other did.
    fn takes_over(&self, at: &SetUpAt, run: &SetUpRun) -> Result<(), wire::Error> {
        let Some(mut known) = self.set_up_of(at) else {
            return Ok(());
        };
        if known.run.as_ref() != Some(run) {
            return Ok(());
        }
        known.run = Some(SetUpRun {
            carried_by_host_id: self.host().as_bytes().to_vec(),
            ..run.clone()
        });
        self.keep_set_up(at, &known)
    }

    /// Deletes the machines for a copy at `at` that no run goes by: one of a run
    /// that another took the place of, or left as a device stopped. Those of a
    /// device that is on are its own to delete.
    fn sweep_machines(&self, at: &SetUpAt, run: Option<&SetUpRun>) {
        let me = self.host();
        let is_mine = |sandbox: &SharedSandbox| {
            let starter = HostId::from_slice(&sandbox.started_by_host_id);
            starter.is_ok_and(|starter| starter == me || !self.is_linked(starter))
        };
        let mut left: Vec<(HostId, SharedSandbox)> =
            self.shared().read(|list| sandboxes(list).collect());
        left.retain(|(id, sandbox)| {
            sandbox.purpose() == SandboxPurpose::Copy
                && SetUpAt::of(sandbox) == *at
                && run.is_none_or(|run| run.sandbox_id != id.as_bytes())
                && is_mine(sandbox)
        });
        for (id, _) in left {
            if let Err(error) = self.delete_sandbox(id) {
                tracing::warn!(error = %error.message, sandbox = %id, "a copy's machine stays");
            }
        }
    }

    /// Deletes the copy `last` once new sandboxes at `at` start from another.
    /// One that can't go yet goes with an hourly round.
    async fn lets_go(self: &Arc<Self>, at: &SetUpAt, last: &CopyRef) {
        if self.copies_in_use().contains(last) {
            return;
        }
        let Some((provider, _)) = self.account_of(&at.sandbox_provider_id) else {
            return;
        };
        let deleted = tokio::time::timeout(DELETED_WITHIN, provider.delete_copy(last)).await;
        if !matches!(deleted, Ok(Ok(()))) {
            tracing::info!(
                ?deleted,
                copy = last.0,
                "the copy before is not deleted yet"
            );
        }
    }

    fn seen_of(&self, run: &Run) -> Seen {
        let Some(machine) = &run.machine else {
            return Seen::Unmade;
        };
        let id = HostId::from_bytes(machine.sandbox);
        if self.is_deleted(id) {
            return Seen::Lost("its sandbox was deleted".into());
        }
        let unit = self.sandboxes.get(id);
        if let Some(unit) = &unit {
            let stands = unit.standing.borrow().clone();
            let lost = |trouble: Trouble| trouble.is_hopeless() && !trouble.is_the_accounts();
            if stands.trouble.is_some_and(lost) {
                return Seen::Lost(stands.said);
            }
        }
        if self.shared_sandbox(id).is_none() {
            return Seen::Unmade;
        }
        let heard = unit.and_then(|unit| unit.heard.lock().unwrap().clone());
        came_of(heard.unwrap_or_default())
    }

    fn outcome_of(&self, id: HostId) -> Option<Came> {
        let heard = self.sandboxes.get(id)?.heard.lock().unwrap().clone();
        heard?.outcome?.of
    }

    /// Writes `next` in the place of `run`, unless something else is there by
    /// now. `copy` is one that was just kept.
    fn keep_run(
        &self,
        at: &SetUpAt,
        run: &SetUpRun,
        next: &Run,
        copy: Option<PreparedCopy>,
    ) -> Result<(), wire::Error> {
        let Some(mut known) = self.set_up_of(at) else {
            return Ok(());
        };
        if known.run.as_ref() != Some(run) {
            return Ok(());
        }
        let mut wrote = written(run, next);
        // It says which script that was only while its daemon is there.
        if wrote.ran
            && !run.ran
            && let Some(Came::Ran(script)) =
                id_of(&run.sandbox_id).and_then(|id| self.outcome_of(HostId::from_bytes(id)))
        {
            wrote.script_hash = script;
        }
        if next.ended.is_some() && read(run).is_under_way() {
            self.is_over(&at.address, run, next)?;
        }
        known.run = Some(wrote);
        if copy.is_some() {
            known.copy = copy;
        }
        self.keep_set_up(at, &known)
    }

    /// Before it is written that `run` ended as `next` says: of a script a
    /// person said yes to, its chat says that it is ready, or what was used
    /// before is used again.
    fn is_over(&self, address: &str, run: &SetUpRun, next: &Run) -> Result<(), wire::Error> {
        // It was in use already, or is the repository's own. That it does not
        // work here says nothing of where it does.
        if run.script == run.before {
            return Ok(());
        }
        let failed = |error: SharedError| error.to_wire();
        match next.ended {
            Some(Ended::Failed) => {
                let name = format!("{SCRIPT}{address}");
                let is_used = self.shared().read(|list| script(list, address)) == run.script;
                match &run.before {
                    _ if !is_used => {}
                    Some(before) => {
                        self.shared()
                            .set(&name, before.encode_to_vec())
                            .map_err(failed)?;
                    }
                    None => {
                        self.shared().delete(&name).map_err(failed)?;
                    }
                }
            }
            Some(Ended::Ready) => {
                let chat = run.script.as_ref().and_then(|script| script.chat.as_ref());
                let sandbox = chat.and_then(|chat| HostId::from_slice(&chat.host_id).ok());
                if let Some(sandbox) = sandbox.filter(|id| !self.is_deleted(*id)) {
                    let mut came = self.shared().read(|list| answered(list, sandbox));
                    came.ready_at_ms = Some(self.clock_now());
                    let name = format!("{ANSWERED}{sandbox}");
                    self.shared()
                        .set(&name, came.encode_to_vec())
                        .map_err(failed)?;
                }
            }
            Some(Ended::Lost) | None => {}
        }
        Ok(())
    }

    fn keep_set_up(&self, at: &SetUpAt, known: &SharedSetUp) -> Result<(), wire::Error> {
        let kept = self.shared().set(&at.name(), known.encode_to_vec());
        kept.map(drop).map_err(|error| error.to_wire())
    }

    async fn makes_machine(&self, at: &SetUpAt, run: &SetUpRun, id: Id) -> Result<(), wire::Error> {
        let sandbox = SharedSandbox {
            repository: at.address.clone(),
            sandbox_provider_id: at.sandbox_provider_id.clone(),
            purpose: SandboxPurpose::Copy as i32,
            ..SharedSandbox::default()
        };
        let script = run.script.as_ref().and_then(|saved| saved.script.clone());
        let task = SandboxConfig {
            work: Some(Work::MakeCopy(MakeCopyWork { script })),
            ..SandboxConfig::default()
        };
        self.make_sandbox(HostId::from_bytes(id), sandbox, task, None)
            .await
            .map(drop)
    }

    /// Takes the person's things off the disk of the machine that was set up,
    /// and keeps it. It is up, or is started again for it.
    async fn saves(
        self: &Arc<Self>,
        at: &SetUpAt,
        run: &SetUpRun,
        id: Id,
    ) -> Result<PreparedCopy, Seen> {
        let until = tokio::time::Instant::now() + KEPT_WITHIN;
        loop {
            let tried = tokio::time::timeout(ANSWERS_WITHIN, self.saves_once(at, run, id)).await;
            let error = match tried {
                Ok(Ok(kept)) => return kept,
                Ok(Err(ProviderError::Gone)) => {
                    return Err(Seen::Lost(ProviderError::Gone.to_string()));
                }
                Ok(Err(error @ (ProviderError::Refused { .. } | ProviderError::Plan { .. }))) => {
                    return Err(Seen::Unkept(error.to_string()));
                }
                Ok(Err(error)) => error,
                Err(_) => failed("it did not answer"),
            };
            tracing::info!(%error, "a set-up disk is not kept yet");
            if tokio::time::Instant::now() >= until {
                return Err(Seen::Unkept(error.to_string()));
            }
            tokio::time::sleep(AGAIN).await;
        }
    }

    async fn saves_once(
        self: &Arc<Self>,
        at: &SetUpAt,
        run: &SetUpRun,
        id: Id,
    ) -> Result<Result<PreparedCopy, Seen>, ProviderError> {
        // Whether it is there is the listing's to say, which has the copy too:
        // another device may have kept it just now, and the machine goes then.
        let looks_again = |error| match error {
            ProviderError::Gone => failed("its machine is there no more"),
            error => error,
        };
        let account = self.account_of(&at.sandbox_provider_id);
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
                    provider.start(&there.id, size).await.map_err(looks_again)?;
                    return Err(failed("its machine is starting"));
                }
                let ran = provider.run(&there.id, CLEAN, b"").await;
                let ran = ran.map_err(looks_again)?;
                ran.worked("it was not cleaned")?;
                let saved = provider.save_copy(&there.id, &name).await;
                saved.map_err(looks_again)?
            }
        };
        let last = self.set_up_of(at).and_then(|known| known.copy);
        let last = last.filter(|last| last.id == run.from_copy);
        let of_a_new_machine = || PreparedCopy {
            clean_at_ms: run.began_at_ms,
            base: provider.facts().base.unwrap_or_default(),
            ..PreparedCopy::default()
        };
        Ok(Ok(PreparedCopy {
            id: saved.id.0,
            size: Some(size),
            script_hash: run.script_hash.clone(),
            made_at_ms: self.clock_now(),
            updates: last.as_ref().map_or(0, |last| last.updates + 1),
            disk_bytes: saved.disk_bytes,
            ..last.unwrap_or_else(of_a_new_machine)
        }))
    }

    fn is_saved(
        &self,
        at: &SetUpAt,
        run: &SetUpRun,
        now: &Run,
        saved: Result<PreparedCopy, Seen>,
    ) -> Result<(), wire::Error> {
        let (seen, copy) = match saved {
            Ok(copy) => (Seen::Kept, Some(copy)),
            Err(other) => (other, None),
        };
        match now.next(&seen, *uuid::Uuid::new_v4().as_bytes()) {
            Next::Keep(next) => self.keep_run(at, run, &next, copy),
            other => unreachable!("a disk that was kept or was not is written: {other:?}"),
        }
    }

    /// The machine of the sandbox `id` is being made into a copy, and is
    /// nobody's to start, stop or tell anything.
    pub(super) fn is_being_kept(&self, id: HostId, sandbox: &SharedSandbox) -> bool {
        let run = || self.set_up_of(&SetUpAt::of(sandbox))?.run;
        sandbox.purpose() == SandboxPurpose::Copy
            && run().is_some_and(|run| run.ran && run.sandbox_id == id.as_bytes())
    }

    /// The size new sandboxes of the repository get at `sandbox_provider_id`, and
    /// whether that can be changed later.
    fn size_at(
        self: &Arc<Self>,
        sandbox_provider_id: &[u8],
        address: &str,
    ) -> Option<(Size, bool)> {
        let facts = self.account_of(sandbox_provider_id)?.0.facts();
        let size = self.size_for(address).map(|size| {
            facts.nearest(Size {
                cpus: size.cpus,
                memory_gb: size.memory_gb,
            })
        });
        Some((size.unwrap_or(facts.default_size), facts.resizes))
    }

    /// The copy a new machine of the sandbox starts from; none for one that
    /// starts bare.
    pub(super) fn copy_to_start_from(
        self: &Arc<Self>,
        sandbox: &SharedSandbox,
    ) -> Option<PreparedCopy> {
        if sandbox.repository.is_empty() {
            return None;
        }
        let known = self.set_up_of(&SetUpAt::of(sandbox))?;
        if sandbox.purpose() == SandboxPurpose::Copy {
            let from = known.run?.from_copy;
            return known.copy.filter(|copy| copy.id == from);
        }
        let (size, resizes) = self.size_at(&sandbox.sandbox_provider_id, &sandbox.repository)?;
        copy_for(known, resizes, size)
    }

    /// The provider does not have `copy` any more: nothing starts from it.
    pub(super) fn copy_is_gone(&self, at: &SetUpAt, copy: &CopyRef) -> Result<(), wire::Error> {
        let Some(mut known) = self.set_up_of(at) else {
            return Ok(());
        };
        known.copy = known.copy.filter(|held| held.id != copy.0);
        if let Some(run) = &mut known.run
            && run.from_copy == copy.0
        {
            run.from_copy.clear();
        }
        self.keep_set_up(at, &known)
    }

    /// Every copy new sandboxes start from.
    pub(super) fn copies_in_use(&self) -> BTreeSet<CopyRef> {
        self.shared().read(|list| {
            let copies = set_ups(list).filter_map(|(_, known)| known.copy);
            copies.map(|copy| CopyRef(copy.id)).collect()
        })
    }

    /// Begins to make a copy as `run` says, carried by this device.
    fn begin(&self, at: &SetUpAt, run: SetUpRun) -> Result<(), wire::Error> {
        let mut known = self.set_up_of(at).unwrap_or_default();
        known.run = Some(SetUpRun {
            carried_by_host_id: self.host().as_bytes().to_vec(),
            began_at_ms: self.clock_now(),
            standing: SetUpStanding::Working as i32,
            ..run
        });
        self.keep_set_up(at, &known)
    }

    /// Has the next copy made, where the sandbox `id` started from one that is
    /// behind the default branch, or from none, and that is set up now by the
    /// script that hashes to `script`. The device that started the sandbox does,
    /// or where that is away another.
    pub(super) fn refresh_copy(
        self: &Arc<Self>,
        id: HostId,
        sandbox: &SharedSandbox,
        script_hash: &str,
    ) {
        let copy = self.copy_to_start_from(sandbox);
        let machine = sandbox.machine.clone().unwrap_or_default();
        // What it says is of the copy it came from itself.
        let is_newest = copy.as_ref().map_or("", |copy| &copy.id) == machine.copy;
        let starter = HostId::from_slice(&sandbox.started_by_host_id);
        let is_anothers =
            starter.is_ok_and(|starter| starter != self.host() && self.is_linked(starter));
        let Some((provider, _)) = self.account_of(&sandbox.sandbox_provider_id) else {
            return;
        };
        if !is_newest || is_anothers {
            return;
        }
        let at = SetUpAt::of(sandbox);
        let last = self.set_up_of(&at).and_then(|known| known.run);
        let began = last.as_ref().map_or(0, |run| ms(run.began_at_ms));
        let last = last.as_ref().map(read);
        let now = ms(self.clock_now());
        if !is_due(last.as_ref(), began, copy.is_none(), now) {
            return;
        }
        let (saved, taken_away_at) = self.shared().read(|list| {
            (
                script(list, &at.address),
                taken_away_at(list, &at.address).map(ms),
            )
        });
        let facts = provider.facts();
        let begun = Begun {
            script: script_hash,
            has_failed: last.is_some_and(|last| last.ended != Some(Ended::Ready)),
            base: facts.base.as_deref(),
            updates: facts.updates,
            taken_away_at,
            now,
        };
        let copy = copy.filter(|copy| read_copy(copy).is_brought_on(&begun));
        // An update that fails says little: the next one is clean, and says
        // whether the script still works.
        let chat = sandbox.chat.as_ref().filter(|_| copy.is_none());
        let begun = self.begin(
            &at,
            SetUpRun {
                script: saved.clone(),
                before: saved,
                from_copy: copy.map(|copy| copy.id).unwrap_or_default(),
                tells: chat.map(|chat| AgentRef {
                    host_id: id.as_bytes().to_vec(),
                    agent_id: chat.agent_id.clone(),
                }),
                ..SetUpRun::default()
            },
        );
        if let Err(error) = begun {
            tracing::warn!(error = %error.message, "a repository's copy is not made afresh");
        }
    }

    /// Has a clean copy made, as a person asked.
    pub(crate) fn build_clean_copy(
        self: &Arc<Self>,
        address: &str,
        sandbox_provider_id: &[u8],
    ) -> Result<(), wire::Error> {
        let cannot = |said: &str| wire_error(ErrorCode::FailedPrecondition, said);
        if self.account_of(sandbox_provider_id).is_none() {
            return Err(cannot("its account is no longer connected"));
        }
        let at = SetUpAt {
            address: address.to_owned(),
            sandbox_provider_id: sandbox_provider_id.to_vec(),
        };
        let (saved, was_set_up) = self.shared().read(|list| {
            (
                script(list, address),
                set_ups_of(list, address).next().is_some(),
            )
        });
        if saved.is_none() && !was_set_up {
            return Err(cannot("nothing says yet how that repository is set up"));
        }
        let run = self.set_up_of(&at).and_then(|known| known.run);
        if run.is_some_and(|run| read(&run).is_under_way() && run.from_copy.is_empty()) {
            return Ok(());
        }
        self.begin(
            &at,
            SetUpRun {
                script: saved.clone(),
                before: saved,
                ..SetUpRun::default()
            },
        )
    }

    /// Keeps the newest proposal of the sandbox `id` in the list, so that it
    /// can be answered while the sandbox sleeps.
    pub(super) fn hears_proposal(
        &self,
        id: HostId,
        sandbox: &SharedSandbox,
        heard: &SetUpProposal,
    ) -> Result<(), wire::Error> {
        let is_new = |list: &List| is_unheard(list, id, heard.number);
        if !self.shared().read(is_new) {
            return Ok(());
        }
        let mut heard = heard.clone();
        let offers = !heard.adds.is_empty();
        self.shared().read(|list| {
            heard
                .adds
                .retain(|added| may_add(list, &sandbox.repository, added));
        });
        if offers && heard.adds.is_empty() && heard.script.is_none() {
            // It would say that the repository can't be set up.
            return Ok(());
        }
        let proposed = SharedSetUpProposal {
            repository: sandbox.repository.clone(),
            proposal: Some(heard),
        };
        self.shared()
            .set(&format!("{PROPOSAL}{id}"), proposed.encode_to_vec())
            .map(drop)
            .map_err(|error| error.to_wire())
    }

    /// Has the next sandbox of the repository at `address` work out again how
    /// it is set up. The copies made of it are deleted as any that is not in
    /// use, and so is a machine one is being made on.
    pub(crate) fn forget_set_up(&self, address: &str) -> Result<(), wire::Error> {
        let changes = self.shared().read(|list| forgotten(list, address));
        for (name, value) in changes {
            let kept = match value {
                Some(value) => self.shared().set(&name, value).map(drop),
                None => self.shared().delete(&name).map(drop),
            };
            kept.map_err(|error| error.to_wire())?;
        }
        Ok(())
    }

    /// A person answers the proposal with `number` of the sandbox `id`.
    pub(crate) fn answer_set_up(
        &self,
        id: HostId,
        number: u32,
        answer: SetUpAnswer,
    ) -> Result<(), wire::Error> {
        let sandbox = self.shared_sandbox(id).filter(|_| !self.is_deleted(id));
        let (held, mut came) = self
            .shared()
            .read(|list| (proposal(list, id), answered(list, id)));
        let held = held.and_then(|held| Some((held.repository, held.proposal?)));
        let (Some(sandbox), Some((address, mut proposal))) = (sandbox, held) else {
            return Err(wire_error(ErrorCode::NotFound, "there is no such proposal"));
        };
        let proposed = proposal.script.clone();
        let asks = proposed.is_some() || !proposal.adds.is_empty();
        if !asks || proposal.number != number || came.number >= number {
            return Err(wire_error(
                ErrorCode::FailedPrecondition,
                "it was answered, or its agent has proposed another since",
            ));
        };
        if self.shared().read(|list| is_older(list, id)) {
            return Err(wire_error(
                ErrorCode::FailedPrecondition,
                "a newer setup is in use since it was proposed",
            ));
        }
        let failed = |error: SharedError| error.to_wire();
        let at = self.clock_now();
        match answer {
            SetUpAnswer::Unspecified => {
                return Err(wire_error(
                    ErrorCode::InvalidArgument,
                    "an answer says whether to use it",
                ));
            }
            SetUpAnswer::Use => {
                // First: what is made with the script is given these too.
                for added in &proposal.adds {
                    let name = file_name(&address, &added.path);
                    if !self.shared().read(|list| may_add(list, &address, added)) {
                        continue;
                    }
                    let revised = self.shared().revise(&name, |held| {
                        let file = held.and_then(|held| SharedFile::decode(held).ok());
                        with_added(file.unwrap_or_default(), added).encode_to_vec()
                    });
                    revised.map_err(failed)?;
                }
                if let Some(proposed) = proposed {
                    self.uses(
                        &address,
                        &SetUpAt::of(&sandbox),
                        proposed,
                        chat_of(id, &proposal),
                    )?;
                }
            }
            SetUpAnswer::DontUse => {
                if let Some(proposed) = proposed {
                    let name = no_name(&address, &scripts::hash(&proposed));
                    let no = SharedSetUpNo { at_ms: at };
                    self.shared()
                        .set(&name, no.encode_to_vec())
                        .map_err(failed)?;
                }
                for added in &proposal.adds {
                    for setting in names(added).unwrap_or_default() {
                        let name = no_to_name(&address, &added.path, &setting);
                        let no = SharedSetUpNo { at_ms: at };
                        self.shared()
                            .set(&name, no.encode_to_vec())
                            .map_err(failed)?;
                    }
                }
            }
            SetUpAnswer::Replied => {}
        }
        came.number = number;
        let came: SharedSetUpAnswered = came;
        self.shared()
            .set(&format!("{ANSWERED}{id}"), came.encode_to_vec())
            .map_err(failed)?;
        // What it adds is kept no longer than it takes to answer.
        if !proposal.adds.is_empty() {
            let name = format!("{PROPOSAL}{id}");
            proposal.adds.clear();
            let kept = match proposal.script {
                None => self.shared().delete(&name).map(drop),
                Some(_) => {
                    let held = SharedSetUpProposal {
                        repository: address,
                        proposal: Some(proposal),
                    };
                    self.shared().set(&name, held.encode_to_vec()).map(drop)
                }
            };
            kept.map_err(failed)?;
        }
        Ok(())
    }

    /// Has new sandboxes of the repository at `address` start from `script`,
    /// which was proposed in `chat`, and tries it at `at`.
    fn uses(
        &self,
        address: &str,
        at: &SetUpAt,
        script: SetUpScript,
        chat: AgentRef,
    ) -> Result<(), wire::Error> {
        let before = self.shared().read(|list| self::script(list, address));
        let saved = SharedSetUpScript {
            script: Some(script),
            chat: Some(chat),
            saved_at_ms: self.clock_now(),
            changed: before.is_some(),
        };
        // Nothing has shown yet that what is being tried works.
        let tried = self.shared().read(|list| {
            let mut runs = set_ups_of(list, address).filter_map(|(_, known)| known.run);
            runs.find(|run| {
                read(run).is_under_way() && run.script == before && run.before != before
            })
        });
        let before = tried.map_or(before, |run| run.before);
        let kept = self
            .shared()
            .set(&format!("{SCRIPT}{address}"), saved.encode_to_vec());
        kept.map_err(|error| error.to_wire())?;
        self.begin(
            at,
            SetUpRun {
                tells: saved.chat.clone(),
                script: Some(saved),
                before,
                ..SetUpRun::default()
            },
        )
    }

    /// How big a machine for `sandbox` would be, were it made now.
    pub(super) fn size_now(self: &Arc<Self>, sandbox: &SharedSandbox) -> Option<Size> {
        let (size, resizes) = self.size_at(&sandbox.sandbox_provider_id, &sandbox.repository)?;
        let copied = match resizes {
            true => None,
            false => self.copy_to_start_from(sandbox).and_then(|copy| copy.size),
        };
        Some(copied.map_or(size, |size| Size {
            cpus: size.cpus,
            memory_gb: size.memory_gb,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is decided is decided from what the list has, so nothing of it
    /// may be lost on the way there and back.
    #[test]
    fn a_run_is_the_same_after_it_was_in_the_list() {
        let machine = |ran| {
            Some(Clean {
                sandbox: [2; 16],
                ran,
            })
        };
        let ended = |how| Run {
            ended: Some(how),
            said: "no psql".into(),
            ..Run::default()
        };
        let runs = [
            Run {
                machine: machine(false),
                losses: 2,
                tells: true,
                ..Run::default()
            },
            Run {
                machine: machine(true),
                ..Run::default()
            },
            ended(Ended::Ready),
            ended(Ended::Failed),
            ended(Ended::Lost),
        ];
        let held = SetUpRun {
            tells: Some(AgentRef::default()),
            ..SetUpRun::default()
        };
        for run in runs {
            assert_eq!(read(&written(&held, &run)), run);
        }
    }

    /// One agent's script was said no to, and another found that it cannot be
    /// set up. Neither is asked about again, and the next one tries.
    #[test]
    fn a_setup_that_is_forgotten_is_worked_out_by_the_next_agent() {
        const SHOP: &str = "github.com/acme/shop";
        let (first, second) = (HostId::from_u128(1), HostId::from_u128(2));
        let mut list = List::default();
        let mut now = 0;
        let mut change = |list: &mut List, name: String, value: Option<Vec<u8>>| {
            now += 1;
            if let Some(entry) = list.change(&name, value, now, [1; 16]).unwrap() {
                list.take(name, entry);
            }
        };
        let proposed = |number, script| {
            let proposal = SetUpProposal {
                number,
                script,
                ..SetUpProposal::default()
            };
            SharedSetUpProposal {
                repository: SHOP.into(),
                proposal: Some(proposal),
            }
        };
        let known = SharedSetUp {
            run: Some(SetUpRun::default()),
            ..SharedSetUp::default()
        };
        let other = no_name("github.com/acme/shop/web", "5e1f");
        for (id, held) in [
            (first, proposed(2, Some(Default::default()))),
            (second, proposed(1, None)),
        ] {
            change(
                &mut list,
                format!("{PROPOSAL}{id}"),
                Some(held.encode_to_vec()),
            );
        }
        change(&mut list, no_name(SHOP, "5e1f"), Some(b"no".to_vec()));
        change(&mut list, other.clone(), Some(b"no".to_vec()));
        change(&mut list, format!("{SCRIPT}{SHOP}"), Some(Vec::new()));
        for account in 1..=2 {
            let at = SetUpAt {
                address: SHOP.into(),
                sandbox_provider_id: vec![account; 16],
            };
            change(&mut list, at.name(), Some(known.encode_to_vec()));
        }
        assert!(!sets_up_first(&list, SHOP));

        for (name, value) in forgotten(&list, SHOP) {
            change(&mut list, name, value);
        }
        assert!(sets_up_first(&list, SHOP));
        assert_eq!(not_set_up(&list, SHOP), None);
        assert!(list.get(&other).is_some(), "of a repository inside it");

        // A no to a key is about no script.
        let no = no_to_name(SHOP, ".env", "STRIPE_KEY");
        change(&mut list, no, Some(b"no".to_vec()));
        assert!(sets_up_first(&list, SHOP));
        let unheard = [(first, 2), (first, 3), (second, 1)];
        let unheard = unheard.map(|(id, number)| is_unheard(&list, id, number));
        assert_eq!(unheard, [false, true, false]);
    }
}

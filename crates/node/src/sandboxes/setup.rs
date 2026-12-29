//! Making the disk a repository's new sandboxes start from, once for all of a
//! person's devices: what [`sandbox_core::setup`] says to do, done. And what
//! comes before it: hearing what an agent proposes, and its person's answer.
//!
//! The device a person says yes on carries that from its first step to its
//! last. It writes each in the shared list before it does it, so it goes on
//! from there after a restart, and the others see how far it is.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use prost::Message as _;
use sandbox_core::provider::{CopyName, CopyRef, MachineName, Power, ProviderError, Size};
use sandbox_core::settings;
use sandbox_core::setup::{self, CLEAN, Clean, Ended, Id, Next, Run, Seen};
use sandbox_guest::files::{file_name, is_of_a_setup, names, with_added};
use sandbox_guest::scripts;
use shared_values::List;
use wire::sandbox_config::Work;
use wire::set_up_outcome::Of as Came;
use wire::{
    AddedToFile, AgentRef, ErrorCode, MakeCopyWork, PreparedCopy, SandboxConfig, SandboxState,
    SandboxStep, SandboxTrouble, SetUpAnswer, SetUpProposal, SetUpRun, SetUpScript, SetUpStanding,
    SharedFile, SharedSandbox, SharedSetUp, SharedSetUpAnswered, SharedSetUpNo,
    SharedSetUpProposal, SharedSetUpScript, TellSetUpRequest,
};

use super::status::wire_size;
use super::{Runtime, Want, awake};
use crate::HostId;
use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;
use crate::shared::SharedError;
use crate::shared::devices::devices;
use crate::shared::files::inside;
use crate::shared::sandboxes::{
    ANSWERED, PROPOSAL, SCRIPT, SET_UP, answered, has_no, is_older, no_name, proposal, proposals,
    sandboxes, script, set_up, set_ups,
};

/// How long before what failed is tried again.
const AGAIN: Duration = Duration::from_secs(3);
/// How long the disk of a clean machine that was set up has to be cleaned and kept.
const KEPT_WITHIN: Duration = Duration::from_secs(15 * 60);
/// The longest one try at that may take. A provider may let the cleaning run
/// for ten minutes.
const ANSWERS_WITHIN: Duration = Duration::from_secs(11 * 60);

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
        tells: run.tells,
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
        tells: run.tells,
        ..held.clone()
    }
}

/// Whether the next sandbox of the repository at `address` sets it up: nobody
/// did, or said no, or has yet to answer, and it is not known not to work.
pub(super) fn sets_up_first(list: &List, address: &str) -> bool {
    let of_it = |(_, held): (HostId, SharedSetUpProposal)| {
        held.repository == address && held.proposal.as_ref().is_none_or(is_of_a_setup)
    };
    let ran = set_up(list, address).is_some_and(|known| known.run.is_some());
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
        let run = set_up(list, address)?.run?;
        let failed = run.standing() == SetUpStanding::Failed;
        let chat = run.script?.chat?;
        failed.then(|| ("Its setup did not work on a clean machine.".into(), chat))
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
    let used = [format!("{SCRIPT}{address}"), format!("{SET_UP}{address}")];
    let gone = used.into_iter().chain(said_no).map(|name| (name, None));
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

/// Carries the making of the copy of `address` for as long as it is this
/// device's.
pub(super) async fn carry(runtime: Runtime, address: String) {
    let mut held: Option<(Id, Want)> = None;
    loop {
        let Some(me) = runtime.upgrade() else { return };
        let mut changes = me.shared().changes();
        let mut moved = me.sandboxes.moved.subscribe();
        changes.mark_unchanged();
        moved.mark_unchanged();
        let run = me.carried_by_me(&address);
        me.sweep_clean_machines(&address, run.as_ref());
        let Some(run) = run else {
            me.sandboxes.carried.lock().unwrap().remove(&address);
            // One begun just before that is not missed.
            if me.carried_by_me(&address).is_none() || !me.takes_up(&address) {
                return;
            }
            continue;
        };
        let now = read(&run);
        let next = now.next(&me.seen_of(&now), *uuid::Uuid::new_v4().as_bytes());
        tracing::debug!(address, ?next, "a repository's copy");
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
            Next::Keep(next) => me.keep_run(&address, &run, &next, None),
            Next::Make(id) => me.makes_clean_machine(&address, &run, id).await,
            Next::Save(id) => {
                let saved = me.saves(&run, id).await;
                me.is_saved(&address, &run, &now, saved)
            }
            Next::Tell(said) => {
                let me = Arc::downgrade(&me);
                match tells(&me, &run, said).await {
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
            tracing::warn!(error = %error.message, address, "a repository's copy is held up");
            tokio::time::sleep(AGAIN).await;
        }
    }
}

/// Tells the chat that proposed what `run` ran that it does not work, waking
/// its sandbox. One that is gone is told nothing.
async fn tells(runtime: &Runtime, run: &SetUpRun, failed: String) -> Result<(), wire::Error> {
    let stops = || wire_error(ErrorCode::Unavailable, "amux is stopping");
    let chat = run.script.as_ref().and_then(|script| script.chat.clone());
    let chat = chat.and_then(|chat| Some((HostId::from_slice(&chat.host_id).ok()?, chat.agent_id)));
    let Some((sandbox, agent_id)) = chat else {
        return Ok(());
    };
    let is_gone = |me: &ProfileRuntime| {
        let unit = me.sandboxes.get(sandbox);
        let is_lost = |trouble| trouble == SandboxTrouble::Gone;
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
    };
    let mut client = wire::sandbox_control_service_client(channel);
    let answered = client.tell_set_up(told).await;
    answered
        .map(drop)
        .map_err(|status| super::asked::said_by(&status))
}

impl ProfileRuntime {
    fn set_up_of(&self, address: &str) -> Option<SharedSetUp> {
        self.shared().read(|list| set_up(list, address))
    }

    fn carried_by_me(&self, address: &str) -> Option<SetUpRun> {
        let run = self.set_up_of(address)?.run?;
        (run.carried_by_host_id == self.host().as_bytes()).then_some(run)
    }

    /// The repositories whose copy is this device's to make and nobody makes
    /// yet.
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

    /// Deletes the clean machines this device started for `address` that no
    /// run goes by: one of a run that another took the place of, or left as
    /// this device stopped.
    fn sweep_clean_machines(&self, address: &str, run: Option<&SetUpRun>) {
        let me = self.host();
        let left: Vec<HostId> = self.shared().read(|list| {
            sandboxes(list)
                .filter(|(id, sandbox)| {
                    sandbox.for_copy
                        && sandbox.repository == address
                        && sandbox.started_by_host_id == me.as_bytes()
                        && run.is_none_or(|run| run.sandbox_id != id.as_bytes())
                })
                .map(|(id, _)| id)
                .collect()
        });
        for id in left {
            if let Err(error) = self.delete_sandbox(id) {
                tracing::warn!(error = %error.message, sandbox = %id, "a clean machine stays");
            }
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
            let lost = [
                SandboxTrouble::Gone,
                SandboxTrouble::NeverAnswered,
                SandboxTrouble::Refused,
            ];
            if lost.contains(&stands.trouble) {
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
        let mut wrote = written(run, next);
        // It says what that installed only while its daemon is there.
        if wrote.ran
            && !run.ran
            && let Some(Came::Ran(packages)) =
                id_of(&run.sandbox_id).and_then(|id| self.outcome_of(HostId::from_bytes(id)))
        {
            wrote.inputs_hash = packages;
        }
        if next.ended.is_some() && read(run).is_under_way() {
            wrote.ended_at_ms = self.clock_now();
            self.is_over(address, run, next)?;
        }
        known.run = Some(wrote);
        if let Some(copy) = copy {
            let provider = copy.provider_id.clone();
            known.copies.retain(|old| old.provider_id != provider);
            known.copies.push(copy);
        }
        self.keep_set_up(address, &known)
    }

    /// Before it is written that `run` ended as `next` says: of a script a
    /// person said yes to, its chat says that it is ready, or what was used
    /// before is used again.
    fn is_over(&self, address: &str, run: &SetUpRun, next: &Run) -> Result<(), wire::Error> {
        // Made afresh, or the repository's own.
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

    fn keep_set_up(&self, address: &str, known: &SharedSetUp) -> Result<(), wire::Error> {
        let name = format!("{}{address}", crate::shared::sandboxes::SET_UP);
        let kept = self.shared().set(&name, known.encode_to_vec());
        kept.map(drop).map_err(|error| error.to_wire())
    }

    async fn makes_clean_machine(
        &self,
        address: &str,
        run: &SetUpRun,
        id: Id,
    ) -> Result<(), wire::Error> {
        let sandbox = SharedSandbox {
            repository: address.to_owned(),
            provider_id: run.provider_id.clone(),
            for_copy: true,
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

    /// Takes the person's things off the disk of the clean machine that
    /// was set up, and keeps it. It is up, or is started again for it.
    async fn saves(self: &Arc<Self>, run: &SetUpRun, id: Id) -> Result<PreparedCopy, Seen> {
        let until = tokio::time::Instant::now() + KEPT_WITHIN;
        loop {
            let tried = tokio::time::timeout(ANSWERS_WITHIN, self.saves_once(run, id)).await;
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
        run: &SetUpRun,
        id: Id,
    ) -> Result<Result<PreparedCopy, Seen>, ProviderError> {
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
                ran.worked("it was not cleaned")?;
                provider.save_copy(&there.id, &name).await?
            }
        };
        Ok(Ok(PreparedCopy {
            provider_id: run.provider_id.clone(),
            id: saved.id.0,
            inputs_hash: run.inputs_hash.clone(),
            made_at_ms: self.clock_now(),
            size: Some(size),
        }))
    }

    fn is_saved(
        &self,
        address: &str,
        run: &SetUpRun,
        now: &Run,
        saved: Result<PreparedCopy, Seen>,
    ) -> Result<(), wire::Error> {
        let (seen, copy) = match saved {
            Ok(copy) => (Seen::Kept, Some(copy)),
            Err(other) => (other, None),
        };
        match now.next(&seen, *uuid::Uuid::new_v4().as_bytes()) {
            Next::Keep(next) => self.keep_run(address, run, &next, copy),
            other => unreachable!("a disk that was kept or was not is written: {other:?}"),
        }
    }

    /// The machine of the sandbox `id` is being made into a copy, and is
    /// nobody's to start, stop or tell anything.
    pub(super) fn is_being_kept(&self, id: HostId, sandbox: &SharedSandbox) -> bool {
        let run = || self.set_up_of(&sandbox.repository)?.run;
        sandbox.for_copy && run().is_some_and(|run| run.ran && run.sandbox_id == id.as_bytes())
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

    /// The copy a new machine of the sandbox starts from; none for one that
    /// starts bare.
    pub(super) fn copy_to_start_from(
        self: &Arc<Self>,
        sandbox: &SharedSandbox,
    ) -> Option<PreparedCopy> {
        if sandbox.for_copy || sandbox.repository.is_empty() {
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

    /// Begins to make a copy with `script`, carried by this device.
    fn begin(
        &self,
        address: &str,
        provider_id: Vec<u8>,
        script: Option<SharedSetUpScript>,
        before: Option<SharedSetUpScript>,
    ) -> Result<(), wire::Error> {
        let mut known = self.set_up_of(address).unwrap_or_default();
        known.run = Some(SetUpRun {
            carried_by_host_id: self.host().as_bytes().to_vec(),
            provider_id,
            began_at_ms: self.clock_now(),
            standing: SetUpStanding::Working as i32,
            tells: script != before,
            script,
            before,
            ..SetUpRun::default()
        });
        self.keep_set_up(address, &known)
    }

    /// Has a new copy made, where the sandbox had to run setup itself. The
    /// device that started the sandbox does, and at most once a day.
    pub(super) fn refresh_copy(self: &Arc<Self>, sandbox: &SharedSandbox) {
        let machine = sandbox.machine.clone().unwrap_or_default();
        let copy = self.copy_to_start_from(sandbox).map(|copy| copy.id);
        // What it says is of the copy it came from itself.
        let is_newest = copy.unwrap_or_default() == machine.copy;
        if !is_newest || sandbox.started_by_host_id != self.host().as_bytes() {
            return;
        }
        let address = &sandbox.repository;
        let known = self.set_up_of(address);
        let me = self.host();
        let (run, saved) = self
            .shared()
            .read(|list| (run_of(list, me, known.as_ref()), script(list, address)));
        let ms = |at: i64| at.max(0) as u64;
        let began = run.as_ref().map_or(0, |run| ms(run.began_at_ms));
        let run = run.as_ref().map(read);
        if !setup::is_refresh_due(run.as_ref(), began, ms(self.clock_now())) {
            return;
        }
        let begun = self.begin(address, sandbox.provider_id.clone(), saved.clone(), saved);
        if let Err(error) = begun {
            tracing::warn!(error = %error.message, "a repository's copy is not made afresh");
        }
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
                        sandbox.provider_id,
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
    /// which was proposed in `chat`, and tries it.
    fn uses(
        &self,
        address: &str,
        provider_id: Vec<u8>,
        script: SetUpScript,
        chat: AgentRef,
    ) -> Result<(), wire::Error> {
        let before = self.shared().read(|list| self::script(list, address));
        let run = self.set_up_of(address).and_then(|known| known.run);
        let saved = SharedSetUpScript {
            script: Some(script),
            chat: Some(chat),
            saved_at_ms: self.clock_now(),
            changed: before.is_some(),
        };
        // Nothing has shown yet that what is being tried works.
        let before = match run {
            Some(run) if read(&run).is_under_way() && run.script == before => run.before,
            _ => before,
        };
        let kept = self
            .shared()
            .set(&format!("{SCRIPT}{address}"), saved.encode_to_vec());
        kept.map_err(|error| error.to_wire())?;
        self.begin(address, provider_id, Some(saved), before)
    }

    /// How big a machine for `sandbox` would be, were it made now.
    pub(super) fn size_now(self: &Arc<Self>, sandbox: &SharedSandbox) -> Option<Size> {
        let (size, resizes) = self.size_at(&sandbox.provider_id, &sandbox.repository)?;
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
        for run in runs {
            assert_eq!(read(&written(&SetUpRun::default(), &run)), run);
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
        change(
            &mut list,
            format!("{SET_UP}{SHOP}"),
            Some(known.encode_to_vec()),
        );
        assert!(!sets_up_first(&list, SHOP));

        for (name, value) in forgotten(&list, SHOP) {
            change(&mut list, name, value);
        }
        assert!(sets_up_first(&list, SHOP));
        assert_eq!(not_set_up(&list, SHOP), None);
        assert!(list.get(&other).is_some(), "of a repository inside it");
        let unheard = [(first, 2), (first, 3), (second, 1)];
        let unheard = unheard.map(|(id, number)| is_unheard(&list, id, number));
        assert_eq!(unheard, [false, true, false]);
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

//! Looking after one sandbox: what [`Device`] says to do, done.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use link_layer::routing::core_host;
use sandbox_core::device::{
    APPLY, Asked, At, CONFIG_FORM, Device, Do, Done, Entry, InLine, Next, NoToken, Seen, Stands,
    TOO_OLD, UPDATE,
};
use sandbox_core::provider::{From, MachineName, ProviderError, Size};
use sandbox_core::slots::Slots;
use sandbox_core::tell::Tell;
use sandbox_providers::SandboxProvider;
use wire::{
    CloudToken, FollowActivityRequest, HoldAwakeRequest, SandboxConfig, SandboxLine,
    SandboxMachine, SandboxPower, SandboxPurpose, SandboxSize, SandboxState, SharedSandbox,
    SharedSandboxMachine, WatchSandboxRequest,
};

use super::status::wire_size;
use super::unmade::is_settled;
use super::{Runtime, Standing, Unit};
use crate::account_service::SandboxTokenError;
use crate::runtime::ProfileRuntime;
use crate::shared::providers::computer;
use crate::shared::sandboxes::{LISTED, MACHINE, Sandbox, SetUpAt, sandbox_values, size_of};
use crate::shared::sign_ins::SIGN_IN;

/// The longest one call to a provider may take. What it was asked may still
/// be done after it, which looking again finds.
const ANSWERS_WITHIN: Duration = Duration::from_secs(150);
/// How long before a call to the sandbox that failed is made again.
const AGAIN: Duration = Duration::from_secs(2);

/// Why something was not done.
enum Failed {
    Provider(ProviderError),
    Token(SandboxTokenError),
}

impl std::convert::From<ProviderError> for Failed {
    fn from(error: ProviderError) -> Self {
        Self::Provider(error)
    }
}

/// Does what is next for `unit` until it is deleted and forgotten.
pub(super) async fn look_after(runtime: Runtime, unit: Arc<Unit>) {
    let mut device = Device::default();
    let mut values = None;
    let mut account_id: Option<Vec<u8>> = None;
    loop {
        let Some(me) = runtime.upgrade() else { return };
        let is_deleted = me.is_deleted(unit.id);
        let Some(sandbox) = me.shared_sandbox(unit.id) else {
            // Deleted, and its machine too.
            me.sandboxes.units.lock().unwrap().remove(&unit.id);
            if let Some(account) = &account_id {
                me.sandboxes.in_line(account, |line| line.leaves(unit.id));
            }
            unit.is_over();
            return;
        };
        let line = &me.sandboxes;
        let at = &sandbox.started.sandbox_provider_id;
        let line = |does: &dyn Fn(&mut Slots<_>)| line.in_line(at, does);
        if let Some(was) = account_id.replace(at.clone()).filter(|was| was != at) {
            // It is to run elsewhere, where nothing is known against it.
            me.sandboxes.in_line(&was, |line| line.leaves(unit.id));
            device = Device::default();
        }
        let given = (me.given_to(&sandbox.started), me.may_have_a_token(&sandbox));
        // The first look too: what changed just before this device was last
        // stopped, a removed phone say, may not have been passed on.
        if values.as_ref() != Some(&given) {
            device.has_news();
            let before = values.replace(given.clone());
            if before.is_some_and(|before| sign_ins(&before.0).ne(sign_ins(&given.0))) {
                tokio::spawn(super::wakes_waiting(runtime.clone(), unit.clone()));
            }
        }
        if !is_deleted && me.is_linked(unit.id) {
            let told = match sandbox.filing_is_unheard() {
                true => {
                    let told = me.says_how_it_is_filed(unit.id, &sandbox).await;
                    told.map(|()| true)
                }
                false => me.passes_on(&unit, &sandbox).await,
            };
            match told {
                Ok(true) => continue,
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(error = %error.message, sandbox = %unit.id, "it and the list do not say the same of its chat")
                }
            }
        }
        let account = me.account_of(&sandbox.started.sandbox_provider_id);
        let asked = unit.asked.load(Ordering::Relaxed);
        if device.is_asked_again(asked) {
            line(&|line| line.pressed(unit.id));
        }
        let mut seen = unit.seen(&me, &sandbox, asked).await;
        // Later than all that was seen: a want that came meanwhile would else
        // be answered as of before it was there.
        let now = me.clock_now().max(0) as u64;
        seen.turn = me
            .sandboxes
            .in_line(&sandbox.started.sandbox_provider_id, |line| {
                line.turn(unit.id, now)
            });
        let facts = account.as_ref().map(|(provider, _)| provider.facts());
        let its = entry(&sandbox, is_deleted);
        let next = device.next(&its, &seen, facts.as_ref(), now);
        match device.in_line(&its, &seen, facts.as_ref(), now) {
            InLine::Stays => {}
            InLine::Joins => line(&|line| line.joins(unit.id)),
            InLine::Leaves => line(&|line| line.leaves(unit.id)),
        }
        let standing = match is_deleted {
            true => Standing::deleted(),
            false => Standing {
                is_to_hear: facts.is_some() && device.is_to_hear(),
                ..device.stands(&seen, facts.is_some(), now).into()
            },
        };
        // One with no chat makes a copy or signs a program in, whose own page
        // says what stops it.
        let is_open = !is_deleted && sandbox.said.chat.is_some() && !is_settled(&sandbox);
        let trouble = standing.trouble.filter(|_| is_open);
        // Its first message waits for it as any other does.
        let wanted = device.wants(&seen) || seen.has_task;
        let wait = me.launch().core.notify_delay_ms.max(0) as u64;
        let tell = me
            .sandboxes
            .of_tells(&sandbox.started.sandbox_provider_id, |tells| {
                tells.account_is_of(seen.account_at);
                if standing.up {
                    tells.is_up(unit.id);
                }
                tells.stands(unit.id, trouble, wanted, wait, now)
            });
        if let (Tell::Now, Some(trouble)) = (tell, trouble) {
            me.tell_stopped(unit.id, sandbox.clone(), trouble).await;
        }
        let moved = unit.standing.send_if_modified(|held| {
            let moved = *held != standing;
            *held = standing;
            moved
        });
        if moved {
            unit.moved.send_replace(());
            let stands = unit.standing.borrow().clone();
            if !is_deleted && stands.is_hopeless() {
                let telling = super::family::will_not_report(runtime.clone(), unit.id, stands);
                tokio::spawn(telling);
            }
        }
        unit.heard_asking.send_replace(asked);
        let clock = me.clock().clone();
        let tells_at = match tell {
            Tell::At(at) => at.min(i64::MAX as u64) as i64,
            Tell::Now | Tell::Nothing => i64::MAX,
        };
        match (next, account) {
            (Next::Do(Do::Forget), _) => {
                me.has_its_task(unit.id);
                if let Err(error) = me.forget_sandbox(unit.id) {
                    tracing::warn!(%error, sandbox = %unit.id, "a deleted sandbox stays listed");
                    clock.sleep_until(me.clock_now() + 60_000).await;
                }
                if let Some(edge) = me.edge()
                    && let Err(error) = edge.end_sandbox_tokens(unit.id).await
                {
                    tracing::warn!(%error, sandbox = %unit.id, "a deleted sandbox's token goes on");
                }
                device = Device::default();
            }
            (Next::Do(what), Some((provider, mark))) => {
                tracing::debug!(sandbox = %unit.id, ?what, "doing");
                let starts = matches!(what, Do::Create(_) | Do::Start(..));
                let fresh = device.needs_fresh_token();
                let does = me.does(&unit, &*provider, &mark, &sandbox, what, fresh);
                let done = match tokio::time::timeout(ANSWERS_WITHIN, does).await {
                    Ok(done) => done,
                    Err(_) => Err(Failed::Provider(ProviderError::busy("it did not answer"))),
                };
                let now = me.clock_now().max(0) as u64;
                line(&|line| match &done {
                    Ok(Done::Listed(listing)) => line.listed(listing, now),
                    Ok(Done::Done) if starts => line.started(unit.id, now),
                    Err(Failed::Provider(ProviderError::TooManyAwake { said })) if starts => {
                        line.refused(unit.id, said.clone(), &provider.facts(), now);
                    }
                    // Told when to ask again, it is still the first to.
                    Err(Failed::Provider(
                        ProviderError::StartsUsed { .. }
                        | ProviderError::Busy {
                            retry_after: Some(_),
                            ..
                        },
                    )) => {}
                    Err(_) if starts => line.steps_back(unit.id),
                    _ => {}
                });
                if starts && matches!(done, Ok(Done::Done)) {
                    me.sandboxes
                        .of_tells(&sandbox.started.sandbox_provider_id, |tells| {
                            tells.started()
                        });
                }
                let kept = me.shared_sandbox(unit.id).unwrap_or(sandbox);
                match done {
                    Ok(done) => {
                        device.did(&entry(&kept, is_deleted), &provider.facts(), done, now);
                    }
                    Err(Failed::Provider(error)) => {
                        tracing::info!(sandbox = %unit.id, ?error, "a provider refused");
                        device.failed(error, now);
                    }
                    Err(Failed::Token(error)) => {
                        let said = error.to_string();
                        match error {
                            SandboxTokenError::NeedsPro => {
                                device.refused(NoToken::NeedsPro, said, now);
                            }
                            SandboxTokenError::SignedOut => {
                                device.refused(NoToken::SignedOut, said, now);
                            }
                            SandboxTokenError::Unreachable(_) => {
                                device.failed(ProviderError::busy(said), now);
                            }
                        }
                    }
                }
            }
            (Next::Do(_), None) => unreachable!("nothing is decided with no account"),
            (Next::Wait(until), _) => {
                drop(me);
                tokio::select! {
                    () = unit.ring.notified() => {}
                    () = clock.sleep_until(tells_at.min(until.min(i64::MAX as u64) as i64)) => {}
                }
            }
            (Next::Rest, _) => {
                drop(me);
                tokio::select! {
                    () = unit.ring.notified() => {}
                    () = clock.sleep_until(tells_at) => {}
                }
            }
        }
    }
}

fn sign_ins(given: &[wire::SharedValue]) -> impl Iterator<Item = &wire::SharedValue> {
    given.iter().filter(|value| value.name.starts_with(SIGN_IN))
}

fn entry(sandbox: &Sandbox, deleted: bool) -> Entry {
    Entry {
        asked: sandbox.machine.machine.as_ref().map(asked),
        told: sandbox.machine.told,
        deleted,
    }
}

fn asked(machine: &SandboxMachine) -> Asked {
    let size = machine.size.unwrap_or_default();
    Asked {
        name: MachineName(machine.name.clone()),
        from: match machine.copy.is_empty() {
            true => From::Base,
            false => From::Copy(sandbox_core::provider::CopyRef(machine.copy.clone())),
        },
        size: Size {
            cpus: size.cpus,
            memory_gb: size.memory_gb,
        },
        seen: machine.seen,
    }
}

impl Unit {
    async fn seen(&self, me: &Arc<ProfileRuntime>, sandbox: &Sandbox, asked: u64) -> Seen {
        let linked = me.is_linked(self.id);
        let said = self.said.lock().unwrap().clone().unwrap_or_default();
        let at_work = match linked {
            true => None,
            // Its person is done with what it was at.
            false if is_settled(sandbox) => None,
            false => me.heard_at_work(self.id).await,
        };
        let wanted = *self.wants.borrow() > 0;
        Seen {
            wanted,
            asked,
            at_work,
            has_task: !sandbox.machine.told
                && me.has_task_for(self.id)
                && (wanted || !is_settled(sandbox)),
            linked,
            resting: linked && said.resting,
            busy: linked && said.busy,
            paid: me.edge().is_some_and(|edge| edge.pays()),
            account_at: me.account_changed_at(&sandbox.started.sandbox_provider_id),
            being_kept: me.is_being_kept(self.id, &sandbox.started),
            computer: me.held_with(&sandbox.started),
            size: me.size_now(&sandbox.started),
            ..Seen::default()
        }
    }
}

impl std::convert::From<Stands> for Standing {
    fn from(stands: Stands) -> Self {
        Self {
            power: match stands.at {
                At::Awake => SandboxPower::Awake,
                At::Starting => SandboxPower::Starting,
                At::Asleep => SandboxPower::Asleep,
                At::Gone => SandboxPower::Gone,
            },
            trouble: stands.trouble,
            said: stands.said,
            quoted: stands.quoted,
            starts_from: stands.starts_from.map(|at| at as i64),
            plan: stands.plan,
            starting_since: stands.starting_since.map(|since| since as i64),
            ran_out: stands.ran_out,
            up: stands.at == At::Awake,
            is_to_hear: false,
        }
    }
}

/// The time zone a person is in, by the one their device is in. A computer left
/// in the one they come with says nothing of its person, whose laptop may have
/// told the sandbox before.
fn persons_time_zone(device: Option<&str>) -> String {
    let is_nobodys = |zone: &&str| ["UTC", "Etc/UTC", "Etc/Unknown"].contains(zone);
    let zone = device.filter(|zone| !is_nobodys(zone));
    zone.unwrap_or_default().to_owned()
}

impl ProfileRuntime {
    /// Whether there is a link to `host`, and this device's copy of its chats
    /// is current.
    pub(super) fn is_linked(&self, host: crate::HostId) -> bool {
        self.host_entry_of(host).is_some_and(|entry| {
            entry.current() && matches!(entry.reach(), Some(wire::trusted::Reach::Online(_)))
        })
    }

    /// What of the list a sandbox is given.
    fn given_to(&self, sandbox: &SharedSandbox) -> Vec<wire::SharedValue> {
        let purpose = sandbox.purpose();
        let mut values = self.shared().read(|list| {
            sandbox_values(list, &sandbox.repository, purpose == SandboxPurpose::Copy)
        });
        if !matches!(purpose, SandboxPurpose::Chat | SandboxPurpose::Copy) {
            let agents = [SIGN_IN, LISTED];
            values.retain(|value| !agents.iter().any(|of| value.name.starts_with(of)));
        }
        values
    }

    async fn does(
        self: &Arc<Self>,
        unit: &Unit,
        provider: &dyn SandboxProvider,
        mark: &str,
        whole: &Sandbox,
        what: Do,
        refused: bool,
    ) -> Result<Done, Failed> {
        let sandbox = &whole.started;
        // Before it costs anything: with no token nothing would reach it.
        if matches!(what, Do::Create(_) | Do::Start(..)) {
            self.token_for(unit, whole, provider, refused).await?;
        }
        match what {
            Do::Name => {
                let size = self.size_now(sandbox);
                let size = wire_size(size.unwrap_or(provider.facts().default_size));
                let named = |machine: &SandboxMachine| machine.name.clone();
                let machine = match &whole.machine.machine {
                    Some(machine) if machine.seen => SandboxMachine {
                        size: Some(size),
                        ..machine.clone()
                    },
                    // One that was asked for and not heard of keeps its name:
                    // should it be there all the same, it is found by it.
                    asked => SandboxMachine {
                        name: asked.as_ref().map(named).unwrap_or_else(|| {
                            let random = uuid::Uuid::new_v4().as_fields().0;
                            MachineName::new(mark, unit.id.as_bytes(), random).0
                        }),
                        size: Some(size),
                        copy: self
                            .copy_to_start_from(sandbox)
                            .map(|copy| copy.id)
                            .unwrap_or_default(),
                        seen: false,
                    },
                };
                self.change_machine(unit, |held| held.machine = Some(machine))?;
            }
            Do::KeepSeen => self.change_machine(unit, |held| {
                if let Some(machine) = &mut held.machine {
                    machine.seen = true;
                }
            })?,
            Do::List => return Ok(Done::Listed(provider.list().await?)),
            Do::Create(asked) => {
                let of = &sandbox.repository;
                let made = provider.create(&asked.name, &asked.from, asked.size, of);
                match (made.await, &asked.from) {
                    // It starts from another then, or waits for one.
                    (Err(ProviderError::Gone), From::Copy(copy)) => {
                        let busy = |said: String| ProviderError::busy(said);
                        self.copy_is_gone(&SetUpAt::of(sandbox), copy)
                            .map_err(|error| busy(error.message))?;
                        self.change_machine(unit, |held| held.machine = None)?;
                        let said = "what its repository's sandboxes start from is gone";
                        return Err(busy(said.into()).into());
                    }
                    (made, _) => made?,
                };
            }
            Do::Start(id, size) => provider.start(&id, size).await?,
            Do::Stop(id) => provider.stop(&id).await?,
            Do::Delete(id) => provider.delete(&id).await?,
            Do::SetDeadline(id, ahead) => provider.set_deadline(&id, ahead).await?,
            Do::Tell { id, fresh_token } => {
                let config = self.config_for(unit, provider, fresh_token).await?;
                let config = prost::Message::encode_to_vec(&config);
                let mut ran = provider.run(&id, APPLY, &config).await?;
                // Once: a release that is too old as well stays so.
                if ran.exit_code == TOO_OLD && !unit.is_updated.load(Ordering::Relaxed) {
                    let updated = provider.run(&id, UPDATE, b"").await?;
                    updated.worked("the amux in the sandbox could not be brought up to date")?;
                    unit.is_updated.store(true, Ordering::Relaxed);
                    ran = provider.run(&id, APPLY, &config).await?;
                }
                ran.worked("it could not be set up")?;
                self.change_machine(unit, |held| held.told = true)?;
                self.has_its_task(unit.id);
            }
            Do::Forget => {}
        }
        Ok(Done::Done)
    }

    fn change_machine(
        &self,
        unit: &Unit,
        change: impl FnOnce(&mut SharedSandboxMachine),
    ) -> Result<(), ProviderError> {
        self.revise_sandbox(MACHINE, unit.id, change)
            .map_err(|error| ProviderError::busy(error.message))
    }

    /// How the sandbox should be now.
    async fn config_for(
        &self,
        unit: &Unit,
        provider: &dyn SandboxProvider,
        fresh_token: bool,
    ) -> Result<SandboxConfig, Failed> {
        let Some(whole) = self.shared_sandbox(unit.id) else {
            return Err(ProviderError::Gone.into());
        };
        let (sandbox, runs_on) = (&whole.started, &whole.machine);
        let facts = provider.facts();
        let device = self.line_of(sandbox, provider);
        let cloud = self.token_for(unit, &whole, provider, fresh_token).await?;
        // Its work, and the key it is to answer under, until it has them. One
        // that answers a link has both, though the device that handed them
        // over may have gone before it wrote so.
        let mut task = match runs_on.told || self.is_linked(unit.id) {
            true => SandboxConfig::default(),
            false => self.task_for(unit.id).ok_or_else(|| {
                ProviderError::busy("the device that started it has not finished doing so")
            })?,
        };
        if let Some(repository) = &mut task.repository {
            self.say_who_commits(repository).await;
        }
        Ok(SandboxConfig {
            sandbox_id: unit.id.as_bytes().to_vec(),
            values: self.given_to(sandbox),
            cloud,
            device,
            sleep_with: facts.sleeps_itself,
            stay_awake_with: facts.stays_awake,
            forgets: facts.memory.is_some(),
            idle_seconds: facts.idle.as_secs() as u32,
            sent_at_ms: self.clock_now(),
            time_zone: persons_time_zone(jiff::tz::TimeZone::system().iana_name()),
            pubkey: sandbox.pubkey.clone(),
            needs: CONFIG_FORM,
            ..task
        })
    }

    /// How `sandbox` links to the computer it runs on; none for one on a
    /// provider's.
    fn line_of(
        &self,
        sandbox: &SharedSandbox,
        provider: &dyn SandboxProvider,
    ) -> Option<SandboxLine> {
        let line = provider.facts().links_with?;
        let host_id = self.computer_of(sandbox)?;
        Some(SandboxLine { host_id, line })
    }

    /// What `sandbox` is on the relay with: what it has, or with `fresh`
    /// another. None where it is reached without.
    async fn token_for(
        &self,
        unit: &Unit,
        sandbox: &Sandbox,
        provider: &dyn SandboxProvider,
        fresh: bool,
    ) -> Result<Option<CloudToken>, Failed> {
        let held = sandbox.machine.cloud.clone();
        if held.is_some() && !fresh {
            return Ok(held);
        }
        // Its devices reach it through the computer it runs on. The relay is
        // one more way there, for an account that has it.
        let has_line = self.line_of(&sandbox.started, provider).is_some();
        if has_line && !self.edge().is_some_and(|edge| edge.pays()) {
            return Ok(held);
        }
        let edge = self
            .edge()
            .ok_or_else(|| ProviderError::busy("amux is only just starting"))?;
        match edge.new_sandbox_token(unit.id).await {
            Ok(token) => {
                self.change_machine(unit, |held| held.cloud = Some(token.clone()))?;
                Ok(Some(token))
            }
            Err(error) if has_line => {
                tracing::info!(%error, sandbox = %unit.id, "goes on without the relay");
                Ok(held)
            }
            Err(error) => Err(Failed::Token(error)),
        }
    }

    /// The paired device `sandbox` runs on, by its id; none for one on a
    /// provider's.
    fn computer_of(&self, sandbox: &SharedSandbox) -> Option<Vec<u8>> {
        let (id, account) = self.connected_as(&sandbox.sandbox_provider_id)?;
        computer(id, &account).map(|computer| computer.as_bytes().to_vec())
    }

    /// Whether a sandbox on the person's own computer that has no token could
    /// get one now: the account pays since.
    fn may_have_a_token(&self, sandbox: &Sandbox) -> bool {
        sandbox.machine.cloud.is_none()
            && self.computer_of(&sandbox.started).is_some()
            && self.edge().is_some_and(|edge| edge.pays())
    }

    /// The size a repository's new sandboxes get, where its person chose one.
    pub(super) fn size_for(&self, repository: &str) -> Option<SandboxSize> {
        self.shared().read(|list| size_of(list, repository))
    }
}

/// Follows what the sandbox says of itself, whenever there is a link to it.
pub(super) async fn listen(runtime: Runtime, unit: Arc<Unit>) {
    loop {
        let Some(channel) = linked_to(&runtime, &unit).await else {
            return;
        };
        let mut client = wire::sandbox_control_service_client(channel);
        if let Ok(states) = client.watch_sandbox(WatchSandboxRequest {}).await {
            let mut states = states.into_inner();
            while let Ok(Some(said)) = states.message().await {
                let Some(me) = runtime.upgrade() else { return };
                if let Some(said) = &said.state {
                    me.hears(unit.id, said);
                }
                unit.says(said.state);
            }
        }
        unit.says(None);
        if !waits(&runtime, &unit).await {
            return;
        }
    }
}

impl ProfileRuntime {
    /// Does what the sandbox `id` says is to be done of it, as it says so.
    /// Whatever looks after it may be waiting for its provider for longer than
    /// it stays up.
    fn hears(self: &Arc<Self>, id: crate::HostId, said: &SandboxState) {
        let Some(sandbox) = self.shared_sandbox(id).filter(|_| !self.is_deleted(id)) else {
            return;
        };
        if let Err(error) = self.passes_on_unpushed(id, said.unpushed.clone()) {
            tracing::warn!(error = %error.message, sandbox = %id, "what isn't pushed is not in the list");
        }
        if let Some(script) = &said.copy_is_old_for {
            self.refresh_copy(id, &sandbox, script);
        }
        if let Some(proposal) = &said.proposal
            && let Err(error) = self.hears_proposal(id, &sandbox.started, proposal)
        {
            tracing::warn!(error = %error.message, sandbox = %id, "a proposal is not kept");
        }
        // Its last chat was deleted there, by whoever may.
        if said.over
            && let Err(error) = self.delete_sandbox(id)
        {
            tracing::warn!(error = %error.message, sandbox = %id, "a sandbox with no chat stays");
        }
    }
}

/// Keeps what the sandbox's agents used, whenever there is a link to it: it
/// says nothing while it sleeps, and nothing any more once it is deleted.
pub(super) async fn count(runtime: Runtime, unit: Arc<Unit>) {
    let id = unit.id.as_bytes().to_vec();
    loop {
        let Some(channel) = linked_to(&runtime, &unit).await else {
            return;
        };
        let Some(me) = runtime.upgrade() else { return };
        let held = id.clone();
        let held = me.read_rows(move |store| store.heard_of_sandbox(&held));
        let since_ms = held.await.ok().flatten().unwrap_or(0);
        drop(me);
        let mut client = wire::sandbox_control_service_client(channel);
        let asked = client.follow_activity(FollowActivityRequest { since_ms });
        if let Ok(used) = asked.await {
            let mut used = used.into_inner();
            while let Ok(Some(said)) = used.message().await {
                let Some(me) = runtime.upgrade() else { return };
                me.driver().report(daemon_core::Input::SandboxActivity {
                    sandbox: core_host(unit.id),
                    said: Box::new(said),
                });
            }
        }
        if !waits(&runtime, &unit).await {
            return;
        }
    }
}

/// Holds the sandbox up for as long as somebody here wants it, whenever it
/// can be held.
pub(super) async fn hold(runtime: Runtime, unit: Arc<Unit>) {
    let mut wants = unit.wants.subscribe();
    loop {
        if wants.wait_for(|wants| *wants > 0).await.is_err() {
            return;
        }
        let Some(channel) = linked_to(&runtime, &unit).await else {
            return;
        };
        let mut client = wire::sandbox_control_service_client(channel);
        let holding = async {
            if let Ok(held) = client.hold_awake(HoldAwakeRequest {}).await {
                let mut held = held.into_inner();
                while let Ok(Some(_)) = held.message().await {}
            }
        };
        let let_go = tokio::select! {
            () = holding => false,
            _ = wants.wait_for(|wants| *wants == 0) => true,
        };
        if !let_go && !waits(&runtime, &unit).await {
            return;
        }
    }
}

/// Says to whatever holds the sandbox's machine that somebody here looks at
/// it, for as long as they do, whether or not it is up.
pub(super) async fn watch(runtime: Runtime, unit: Arc<Unit>) {
    let mut looks = unit.looks.subscribe();
    loop {
        if looks.wait_for(|looks| *looks > 0).await.is_err() {
            return;
        }
        let Some(me) = runtime.upgrade() else { return };
        let machine = me.shared_sandbox(unit.id).and_then(|sandbox| {
            let (provider, _) = me.account_of(&sandbox.started.sandbox_provider_id)?;
            Some((provider, MachineName(sandbox.machine.machine?.name)))
        });
        drop(me);
        let watching = async {
            // One that is not made yet is looked for again.
            if let Some((provider, machine)) = machine {
                provider.watch(&machine).await;
            }
        };
        let let_go = tokio::select! {
            () = watching => false,
            _ = looks.wait_for(|looks| *looks == 0) => true,
        };
        if !let_go && !waits(&runtime, &unit).await {
            return;
        }
    }
}

/// A channel to the sandbox once there is a link to it; none once it is
/// looked after no more.
async fn linked_to(runtime: &Runtime, unit: &Unit) -> Option<tonic::transport::Channel> {
    let mut hosts = runtime.upgrade()?.subscribe_hosts();
    loop {
        let me = runtime.upgrade()?;
        me.sandboxes.get(unit.id)?;
        hosts.borrow_and_update();
        if me.is_linked(unit.id)
            && let Ok(channel) = me.reach(unit.id).await
        {
            return Some(channel);
        }
        drop(me);
        hosts.changed().await.ok()?;
    }
}

/// Waits a moment; whether the sandbox is still looked after.
pub(super) async fn waits(runtime: &Runtime, unit: &Unit) -> bool {
    tokio::time::sleep(AGAIN).await;
    runtime
        .upgrade()
        .is_some_and(|me| me.sandboxes.get(unit.id).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_in_no_zone_of_its_own_moves_no_sandbox() {
        assert_eq!(persons_time_zone(Some("Europe/Oslo")), "Europe/Oslo");
        for nobodys in [Some("UTC"), Some("Etc/UTC"), None] {
            assert_eq!(persons_time_zone(nobodys), "");
        }
    }
}

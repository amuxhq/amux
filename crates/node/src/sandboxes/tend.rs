//! Looking after one sandbox: what [`Device`] says to do, done.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use sandbox_core::device::{APPLY, Asked, Device, Do, Done, Entry, Next, Seen, told};
use sandbox_core::places::{Places, Turn};
use sandbox_core::provider::{From, MachineName, Power, ProviderError, Size};
use sandbox_core::tell::Tell;
use sandbox_providers::SandboxProvider;
use wire::{
    CloudToken, Filing, HoldAwakeRequest, SandboxConfig, SandboxLine, SandboxMachine, SandboxPower,
    SandboxSize, SandboxState, SandboxTrouble, SharedSandbox, WatchSandboxRequest,
};

use super::status::wire_size;
use super::{Runtime, Standing, Unit, tells};
use crate::account_service::SandboxTokenError;
use crate::runtime::ProfileRuntime;
use crate::shared::providers::connected;
use crate::shared::sandboxes::{LISTED, SANDBOX, sandbox_values};
use crate::shared::sign_ins::SIGN_IN;

/// The longest one call to a provider may take. What it was asked may still
/// be done after it, which looking again finds.
const ANSWERS_WITHIN: Duration = Duration::from_secs(150);
/// How long a machine that runs, by its provider's last answer, has to link
/// and say how its work ended before it is looked at again. It may have gone
/// to sleep before it linked, and a provider may say for a moment that one it
/// has just stopped still runs.
const LOOKS_AGAIN: i64 = 10_000;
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
    let mut needs_pro = false;
    // Its token was refused, for as long as nothing changed about that.
    let mut refused = false;
    let mut paid = false;
    let mut values = None;
    let mut asked = 0;
    let mut unready = false;
    let mut account_id: Option<Vec<u8>> = None;
    let mut starting: Option<i64> = None;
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
        let line = |does: &dyn Fn(&mut Places<_>)| line.in_line(&sandbox.provider_id, does);
        account_id.get_or_insert_with(|| sandbox.provider_id.clone());
        let given = (me.given_to(&sandbox), me.may_have_a_token(&sandbox));
        // The first look too: what changed just before this device was last
        // stopped, a removed phone say, may not have been passed on.
        if values.as_ref() != Some(&given) {
            device.has_news();
            values = Some(given);
        }
        let before = std::mem::replace(&mut asked, unit.asked.load(Ordering::Relaxed));
        if asked > before {
            device.try_now();
            line(&|line| line.pressed(unit.id));
        }
        let pays = me.edge().is_some_and(|edge| edge.pays());
        if refused && pays && !paid {
            device.try_now();
        }
        paid = pays;
        let mut seen = unit.seen(&me, &sandbox, &device).await;
        let said = unit.said.lock().unwrap().clone().unwrap_or_default();
        if said.copy_is_old && !is_deleted {
            me.refresh_copy(&sandbox);
        }
        if let Some(proposal) = said.proposal.filter(|_| !is_deleted)
            && let Err(error) = me.hears_proposal(unit.id, &sandbox, &proposal)
        {
            tracing::warn!(error = %error.message, sandbox = %unit.id, "a proposal is not kept");
        }
        let over = |said: &Option<SandboxState>| said.as_ref().is_some_and(|said| said.over);
        if !is_deleted && over(&unit.said.lock().unwrap()) {
            // Its last chat was deleted there, by whoever may.
            match me.delete_sandbox(unit.id) {
                Ok(()) => continue,
                Err(error) => {
                    tracing::warn!(error = %error.message, sandbox = %unit.id, "a sandbox with no chat stays")
                }
            }
        }
        if seen.linked
            && !is_deleted
            && let Some(chat) = me.chat_to_tell(unit.id, &sandbox).await
        {
            match me.change_sandbox(&unit, |sandbox| sandbox.chat = Some(chat)) {
                Ok(()) => continue,
                Err(error) => {
                    tracing::warn!(%error, sandbox = %unit.id, "the others are not told of its chat")
                }
            }
        }
        let account = me.account_of(&sandbox.provider_id);
        let waited_for = me.server_waited_for(&sandbox).filter(|_| !is_deleted);
        let was_unready = std::mem::replace(
            &mut unready,
            waited_for == Some(SandboxTrouble::ServerGettingReady),
        );
        if was_unready && !unready {
            device.try_now();
        }
        let now = me.clock_now().max(0) as u64;
        let next = match &account {
            // A change of the server's entry looks again.
            Some(_) if unready => Next::Rest,
            Some(_) if !is_deleted && me.is_being_kept(unit.id, &sandbox) => Next::Rest,
            Some((provider, _)) => {
                let turn = |line: &mut Places<_>| line.turn(unit.id, now);
                seen.turn = me.sandboxes.in_line(&sandbox.provider_id, turn);
                let (entry, facts) = (entry(&sandbox, is_deleted), provider.facts());
                let next = device.next(&entry, seen, &facts, now);
                match device.is_to_start(&entry, seen, &facts, now) {
                    Some(true) if seen.turn != Turn::Ask => {
                        line(&|line| line.joins(unit.id));
                        let why = |line: &mut Places<_>| line.why();
                        device.waits_behind(me.sandboxes.in_line(&sandbox.provider_id, why));
                    }
                    Some(false) => line(&|line| line.leaves(unit.id)),
                    _ => {}
                }
                next
            }
            None => {
                line(&|line| line.leaves(unit.id));
                Next::Rest
            }
        };
        let standing = match is_deleted {
            true => Standing::deleted(),
            false => {
                let mut stands = unit.stands(&device, seen, needs_pro, account.is_some(), now);
                let is_busy = matches!(device.trouble(), Some(ProviderError::Busy { .. }));
                match waited_for {
                    Some(offline @ SandboxTrouble::ServerOffline)
                        if is_busy && !stands.up && !stands.never_answered() =>
                    {
                        let why = "the server it is on is offline".to_owned();
                        (stands.trouble, stands.said, stands.quoted) = (offline, why, false);
                    }
                    Some(waits @ SandboxTrouble::ServerGettingReady)
                        if stands.power == SandboxPower::Starting =>
                    {
                        let why = "the server it is on is still getting ready".to_owned();
                        (stands.trouble, stands.said, stands.quoted) = (waits, why, false);
                    }
                    _ => {}
                }
                let is_starting = stands.power == SandboxPower::Starting
                    && stands.trouble == SandboxTrouble::Unspecified;
                starting = is_starting.then(|| starting.unwrap_or(now as i64));
                stands.starting_since = starting;
                stands
            }
        };
        // One with no chat yet is still being started, where its person looks.
        let chat = sandbox.chat.as_ref().filter(|_| !is_deleted);
        let is_open = chat.is_some_and(|chat| chat.filing() != Filing::Closed);
        let stop = tells::stop(standing.trouble).filter(|_| is_open);
        let wanted = device.wants(&seen);
        let changed_at = me.account_changed_at(&sandbox.provider_id);
        let wait = me.launch().core.notify_delay_ms.max(0) as u64;
        let tell = me.sandboxes.of_tells(&sandbox.provider_id, |tells| {
            tells.account_is_of(changed_at);
            if standing.up {
                tells.is_up(unit.id);
            }
            tells.stands(unit.id, stop, wanted, wait, now)
        });
        if let (Tell::Now, Some(stop)) = (tell, stop) {
            me.tell_stopped(unit.id, sandbox.clone(), stop).await;
        }
        let moved = unit.standing.send_if_modified(|held| {
            let moved = *held != standing;
            *held = standing;
            moved
        });
        if moved {
            unit.moved.send_replace(());
            let stands = unit.standing.borrow().clone();
            if !is_deleted && (stands.hopeless() || stands.never_answered()) {
                let telling = super::family::will_not_report(runtime.clone(), unit.id, stands);
                tokio::spawn(telling);
            }
        }
        unit.heard_asking.send_replace(asked);
        let clock = me.clock().clone();
        let tells_at = device.tells_at().filter(|at| *at > now);
        let tells_at = match tell {
            Tell::At(at) => at.min(tells_at.unwrap_or(at)),
            Tell::Now | Tell::Nothing => tells_at.unwrap_or(u64::MAX),
        };
        let tells_at = tells_at.min(i64::MAX as u64) as i64;
        match (next, account) {
            (Next::Do(Do::Forget), _) => {
                me.has_its_task(unit.id);
                if let Err(error) = me.shared().delete(&format!("{SANDBOX}{}", unit.id)) {
                    tracing::warn!(%error, sandbox = %unit.id, "a deleted sandbox stays listed");
                    clock.sleep_until(me.clock_now() + 60_000).await;
                }
                if let Some(edge) = me.edge()
                    && let Err(error) = edge.end_sandbox_tokens(unit.id).await
                {
                    tracing::warn!(%error, sandbox = %unit.id, "a deleted sandbox's token goes on");
                }
                device.did(&Entry::default(), &no_facts(), Done::Done, now);
            }
            (Next::Do(what), Some((provider, mark))) => {
                tracing::debug!(sandbox = %unit.id, ?what, "doing");
                let telling = matches!(what, Do::Tell { .. });
                let starts = matches!(what, Do::Create(_) | Do::Start(..));
                let has_token = telling || starts;
                let does = me.does(&unit, &*provider, &mark, &sandbox, what, refused);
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
                        .of_tells(&sandbox.provider_id, |tells| tells.started());
                }
                let kept = me.shared_sandbox(unit.id).unwrap_or(sandbox);
                match done {
                    Ok(done) => {
                        needs_pro &= !telling;
                        refused &= !has_token;
                        device.did(&entry(&kept, is_deleted), &provider.facts(), done, now);
                    }
                    Err(Failed::Provider(error)) => {
                        tracing::info!(sandbox = %unit.id, ?error, "a provider refused");
                        needs_pro &= !matches!(error, ProviderError::Plan { .. });
                        refused &= !has_token;
                        device.failed(error, now);
                    }
                    Err(Failed::Token(error)) => {
                        let said = error.to_string();
                        needs_pro = matches!(error, SandboxTokenError::NeedsPro);
                        refused = true;
                        match error {
                            SandboxTokenError::NeedsPro => {
                                device.refused(ProviderError::Plan { said }, now);
                            }
                            SandboxTokenError::SignedOut => {
                                device.refused(ProviderError::SignIn { said }, now);
                            }
                            SandboxTokenError::Unreachable(_) => {
                                refused = false;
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
                let unheard = !seen.linked
                    && device.power() == Some(Power::Running)
                    && me.heard_at_work(unit.id).await.is_some();
                let again = me.clock_now() + LOOKS_AGAIN;
                drop(me);
                tokio::select! {
                    () = unit.ring.notified() => {}
                    () = clock.sleep_until(tells_at) => {}
                    () = clock.sleep_until(again), if unheard => device.look_again(),
                }
            }
        }
    }
}

/// A sandbox that is forgotten has no provider to have facts of.
fn no_facts() -> sandbox_core::provider::Facts {
    let size = Size {
        cpus: 0,
        memory_gb: 0,
    };
    sandbox_core::provider::Facts {
        deadline: None,
        sleeps_itself: None,
        stays_awake: None,
        links_with: None,
        idle: Duration::ZERO,
        memory: None,
        touch_every: None,
        counts_refused: false,
        default_size: size,
        sizes: Vec::new(),
        resizes: false,
    }
}

fn entry(sandbox: &SharedSandbox, deleted: bool) -> Entry {
    Entry {
        asked: sandbox.machine.as_ref().map(asked),
        told: sandbox.told,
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
    async fn seen(&self, me: &ProfileRuntime, sandbox: &SharedSandbox, device: &Device) -> Seen {
        let linked = me.is_linked(self.id);
        let said = self.said.lock().unwrap().clone().unwrap_or_default();
        // It was cut off by its provider, or has gone to sleep since this
        // device last heard of it.
        let behind = match !linked && device.power() != Some(Power::Running) {
            true => me.heard_at_work(self.id).await,
            false => None,
        };
        Seen {
            wanted: *self.wants.borrow() > 0,
            behind,
            has_task: !sandbox.told && me.has_task_for(self.id),
            linked,
            resting: linked && said.resting,
            busy: linked && said.busy,
            turn: Turn::Ask,
        }
    }

    /// How it stands, from what the provider and the sandbox last said.
    fn stands(
        &self,
        device: &Device,
        seen: Seen,
        needs_pro: bool,
        connected: bool,
        now: u64,
    ) -> Standing {
        let up = seen.linked && !seen.resting;
        let trouble = device.trouble_to_tell(now);
        let gone = matches!(trouble, Some(ProviderError::Gone));
        // With nothing to do when it was last heard of, it is on its way to
        // sleep, or nobody could say.
        let at_work = self.said.lock().unwrap().as_ref().is_some_and(|it| it.busy);
        let left = device.is_cut_off() && !at_work;
        let power = match () {
            () if gone => SandboxPower::Gone,
            () if up => SandboxPower::Awake,
            () if device.given_up() => SandboxPower::Asleep,
            () if device.wants(&seen)
                || seen.has_task
                || device.power() == Some(Power::Running) && !left =>
            {
                SandboxPower::Starting
            }
            () => SandboxPower::Asleep,
        };
        // What only has to be waited out is nobody's trouble while nobody
        // waits for it.
        let waits = matches!(
            trouble,
            Some(
                ProviderError::Busy { .. }
                    | ProviderError::StartsUsed { .. }
                    | ProviderError::TooManyAwake { .. }
            )
        );
        let trouble =
            trouble.filter(|_| !waits || device.given_up() || power == SandboxPower::Starting);
        let quoted = trouble.is_some_and(|error| error.quote().is_some());
        let (trouble, said) = match trouble {
            _ if up => (SandboxTrouble::Unspecified, String::new()),
            _ if !connected => {
                let said = "its account is no longer connected".to_owned();
                (SandboxTrouble::SignIn, said)
            }
            None => (SandboxTrouble::Unspecified, String::new()),
            Some(error) => {
                let trouble = match error {
                    ProviderError::Plan { .. } if needs_pro => SandboxTrouble::NeedsPro,
                    ProviderError::SignIn { .. } => SandboxTrouble::SignIn,
                    ProviderError::Plan { .. } | ProviderError::Refused { .. } => {
                        SandboxTrouble::Plan
                    }
                    ProviderError::Gone => SandboxTrouble::Gone,
                    _ if device.given_up() => SandboxTrouble::NeverAnswered,
                    ProviderError::TooManyAwake { .. } => SandboxTrouble::TooManyAwake,
                    ProviderError::StartsUsed { .. } => SandboxTrouble::StartsUsed,
                    ProviderError::Busy { .. } => SandboxTrouble::Busy,
                };
                (trouble, error.to_string())
            }
        };
        Standing {
            power,
            trouble,
            said,
            quoted: quoted && connected && !up,
            starts_from: match trouble {
                SandboxTrouble::StartsUsed => device.starts_from().map(|at| at as i64),
                _ => None,
            },
            starting_since: None,
            up,
        }
    }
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
        let mut values = self
            .shared()
            .read(|list| sandbox_values(list, &sandbox.repository, sandbox.for_copy));
        if sandbox.for_sign_in {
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
        sandbox: &SharedSandbox,
        what: Do,
        refused: bool,
    ) -> Result<Done, Failed> {
        // Before it costs anything: with no token nothing would reach it.
        if matches!(what, Do::Create(_) | Do::Start(..)) {
            self.token_for(unit, sandbox, provider, refused).await?;
        }
        match what {
            Do::Name => {
                let random = uuid::Uuid::new_v4().as_fields().0;
                let name = MachineName::new(mark, unit.id.as_bytes(), random);
                let copy = self.copy_to_start_from(sandbox);
                let size = self.wire_size_at(sandbox, copy.as_ref());
                let default = || wire_size(provider.facts().default_size);
                let machine = SandboxMachine {
                    name: name.0,
                    size: Some(size.unwrap_or_else(default)),
                    copy: copy.map(|copy| copy.id).unwrap_or_default(),
                    seen: false,
                };
                self.change_sandbox(unit, |sandbox| sandbox.machine = Some(machine))?;
            }
            Do::KeepSeen => self.change_sandbox(unit, |sandbox| {
                if let Some(machine) = &mut sandbox.machine {
                    machine.seen = true;
                }
            })?,
            Do::List => return Ok(Done::Listed(provider.list().await?)),
            Do::Create(asked) => {
                let made = provider.create(&asked.name, &asked.from, asked.size);
                match (made.await, &asked.from) {
                    // It starts from another then, or waits for one.
                    (Err(ProviderError::Gone), From::Copy(copy)) => {
                        let busy = |said: String| ProviderError::busy(said);
                        self.copy_is_gone(&sandbox.repository, copy)
                            .map_err(|error| busy(error.message))?;
                        self.change_sandbox(unit, |sandbox| sandbox.machine = None)?;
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
                told(&provider.run(&id, APPLY, &config).await?)?;
                self.change_sandbox(unit, |sandbox| sandbox.told = true)?;
                self.has_its_task(unit.id);
            }
            Do::Forget => {}
        }
        Ok(Done::Done)
    }

    /// Changes the sandbox's entry in the list, unless it was deleted.
    pub(super) fn change_sandbox(
        &self,
        unit: &Unit,
        change: impl FnOnce(&mut SharedSandbox),
    ) -> Result<(), ProviderError> {
        let Some(mut sandbox) = self.shared_sandbox(unit.id) else {
            return Ok(());
        };
        if self.is_deleted(unit.id) {
            return Ok(());
        }
        change(&mut sandbox);
        self.keep_sandbox(unit.id, &sandbox)
            .map_err(|error| ProviderError::busy(error.message))
    }

    /// How the sandbox should be now.
    async fn config_for(
        &self,
        unit: &Unit,
        provider: &dyn SandboxProvider,
        fresh_token: bool,
    ) -> Result<SandboxConfig, Failed> {
        let Some(sandbox) = self.shared_sandbox(unit.id) else {
            return Err(ProviderError::Gone.into());
        };
        let facts = provider.facts();
        let server = self.line_of(&sandbox, provider);
        let cloud = self
            .token_for(unit, &sandbox, provider, fresh_token)
            .await?;
        // Its work, and the key it is to answer under, until it has them. One
        // that answers a link has both, though the device that handed them
        // over may have gone before it wrote so.
        let mut task = match sandbox.told || self.is_linked(unit.id) {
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
            machine: sandbox
                .machine
                .as_ref()
                .map(|machine| machine.name.clone())
                .unwrap_or_default(),
            values: self.given_to(&sandbox),
            cloud,
            server,
            sleep_with: facts.sleeps_itself,
            stay_awake_with: facts.stays_awake,
            forgets: facts.memory.is_some(),
            idle_seconds: facts.idle.as_secs() as u32,
            sent_at_ms: self.clock_now(),
            pubkey: sandbox.pubkey.clone(),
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
        let host_id = self.server_of(sandbox)?;
        Some(SandboxLine { host_id, line })
    }

    /// What `sandbox` is on the relay with: what it has, or with `fresh`
    /// another. None where it is reached without.
    async fn token_for(
        &self,
        unit: &Unit,
        sandbox: &SharedSandbox,
        provider: &dyn SandboxProvider,
        fresh: bool,
    ) -> Result<Option<CloudToken>, Failed> {
        let held = sandbox.cloud.clone();
        if held.is_some() && !fresh {
            return Ok(held);
        }
        // Its devices reach it through the computer it runs on. The relay is
        // one more way there, for an account that has it.
        let has_line = self.line_of(sandbox, provider).is_some();
        if has_line && !self.edge().is_some_and(|edge| edge.pays()) {
            return Ok(held);
        }
        let edge = self
            .edge()
            .ok_or_else(|| ProviderError::busy("amux is only just starting"))?;
        match edge.new_sandbox_token(unit.id).await {
            Ok(token) => {
                self.change_sandbox(unit, |sandbox| sandbox.cloud = Some(token.clone()))?;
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
    fn server_of(&self, sandbox: &SharedSandbox) -> Option<Vec<u8>> {
        let account = self
            .shared()
            .read(|list| connected(list).find(|(id, _)| id.as_bytes() == &*sandbox.provider_id));
        let server = account?.1.server_host_id;
        (!server.is_empty()).then_some(server)
    }

    /// Whether a sandbox on the person's own server that has no token could
    /// get one now: the account pays since.
    fn may_have_a_token(&self, sandbox: &SharedSandbox) -> bool {
        sandbox.cloud.is_none()
            && self.server_of(sandbox).is_some()
            && self.edge().is_some_and(|edge| edge.pays())
    }

    /// The size a repository's new sandboxes get, where its person chose one.
    pub(super) fn size_for(&self, repository: &str) -> Option<SandboxSize> {
        self.shared()
            .read(|list| crate::shared::sandboxes::repository(list, repository))?
            .size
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
                unit.says(said.state);
            }
        }
        unit.says(None);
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
async fn waits(runtime: &Runtime, unit: &Unit) -> bool {
    tokio::time::sleep(AGAIN).await;
    runtime
        .upgrade()
        .is_some_and(|me| me.sandboxes.get(unit.id).is_some())
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use sandbox_core::provider::{Listing, Machine, MachineRef};
    use tokio::sync::{Notify, watch};

    use super::*;

    /// It takes what it is told each time, never links, and goes to sleep. It
    /// is on its way all along, so whoever counts from its first start does
    /// not begin again at each.
    #[test]
    fn a_machine_that_falls_asleep_over_and_over_is_starting_all_along() {
        let (unit, entry, mut machine) = one_of_ours();
        machine.power = Power::Asleep;
        let seen = Seen {
            wanted: true,
            ..Seen::default()
        };
        let facts = no_facts();
        let mut device = Device::default();
        let (mut now, mut up_at, mut starts) = (1_000, 0, 0);
        for _ in 0..2_000 {
            if machine.power == Power::Running && now >= up_at + 15_000 {
                machine.power = Power::Asleep;
            }
            match device.next(&entry, seen, &facts, now) {
                Next::Do(what) => {
                    if let Do::Start(..) = what {
                        (machine.power, up_at) = (Power::Running, now);
                        starts += 1;
                    }
                    let done = match what {
                        Do::List => Done::Listed(Listing {
                            machines: vec![machine.clone()],
                            ..Listing::default()
                        }),
                        _ => Done::Done,
                    };
                    device.did(&entry, &facts, done, now);
                }
                Next::Wait(until) => now = until,
                Next::Rest => panic!("it is wanted"),
            }
            let stands = unit.stands(&device, seen, false, true, now);
            assert_eq!(
                (stands.power, stands.trouble),
                (SandboxPower::Starting, SandboxTrouble::Unspecified),
                "after {now} ms"
            );
            if now > 4 * 60_000 {
                break;
            }
        }
        assert!(
            now > 4 * 60_000 && starts > 5,
            "{starts} starts in {now} ms"
        );
    }

    /// A sandbox that was there before, its entry in the list, and its machine.
    fn one_of_ours() -> (Unit, Entry, Machine) {
        let unit = Unit {
            id: uuid::Uuid::from_u128(7),
            said: Mutex::default(),
            heard: Mutex::default(),
            wants: watch::Sender::default(),
            asked: Default::default(),
            heard_asking: watch::Sender::default(),
            ring: Notify::new(),
            standing: watch::Sender::default(),
            resizing: Default::default(),
            moved: watch::Sender::default(),
        };
        let entry = Entry {
            asked: Some(asked(&SandboxMachine {
                name: "amux-7".into(),
                seen: true,
                ..SandboxMachine::default()
            })),
            told: true,
            deleted: false,
        };
        let machine = Machine {
            id: MachineRef("7".into()),
            name: entry.asked.as_ref().unwrap().name.clone(),
            power: Power::Running,
            said: String::new(),
            made_at: None,
            asleep_since: None,
        };
        (unit, entry, machine)
    }

    /// It is up, and refuses what it is told: for a while that is the
    /// provider being slow, and then the sandbox that never answered.
    #[test]
    fn a_machine_that_was_let_go_is_said_never_to_have_answered() {
        let (unit, entry, mut machine) = one_of_ours();
        let seen = Seen {
            wanted: true,
            ..Seen::default()
        };
        let facts = no_facts();
        let mut device = Device::default();
        let mut now = 0;
        let mut said = Vec::new();
        for _ in 0..2_000 {
            match device.next(&entry, seen, &facts, now) {
                Next::Do(Do::Tell { .. }) => {
                    let error = ProviderError::busy("its disk is empty");
                    device.failed(error, now);
                }
                Next::Do(what) => {
                    if let Do::Stop(_) = what {
                        machine.power = Power::Asleep;
                    }
                    let done = match what {
                        Do::List => Done::Listed(Listing {
                            machines: vec![machine.clone()],
                            ..Listing::default()
                        }),
                        _ => Done::Done,
                    };
                    device.did(&entry, &facts, done, now);
                }
                Next::Wait(until) => now = until,
                Next::Rest => break,
            }
            let stands = unit.stands(&device, seen, false, true, now);
            if said.last() != Some(&stands.trouble) {
                said.push(stands.trouble);
            }
        }
        let troubles = [
            SandboxTrouble::Unspecified,
            SandboxTrouble::Busy,
            SandboxTrouble::NeverAnswered,
        ];
        assert_eq!(said, troubles);
        let stands = unit.stands(&device, seen, false, true, now);
        assert_eq!(stands.power, SandboxPower::Asleep);
        assert!(stands.said.contains("its disk is empty"), "{}", stands.said);
        assert!(!stands.hopeless(), "asked again, it is tried again");
    }
}

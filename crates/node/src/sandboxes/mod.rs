//! The sandboxes of this device's person, looked after from here: made,
//! woken, told what they are, and deleted, on whichever provider each is.
//!
//! Every one of the person's devices does this, with nobody in charge. What
//! they have to agree on is in the shared list ([`shared::sandboxes`]), and
//! what each does next is decided by [`sandbox_core::device`] from that and
//! from what the provider says, so two that act at once do the same thing.
//! [`tend`] runs that for one sandbox; what is here knows which there are,
//! who wants each awake, and how each stands.
//!
//! Whoever needs a sandbox holds a [`Want`], and it is awake, or on its way,
//! until the last is dropped. Then it is left alone: it decides itself when
//! to sleep.
//!
//! [`shared::sandboxes`]: crate::shared::sandboxes

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};

use link_layer::trust::Role;
use sandbox_core::device::{Heard, Trouble};
use sandbox_core::provider::Plan;
use sandbox_core::slots::Slots;
use sandbox_core::tell::Tells;
use sandbox_providers::SandboxProvider;
use shared_values::List;
use tokio::sync::{Notify, watch};
use tokio::task::{JoinHandle, JoinSet};
use wire::{
    ErrorCode, SandboxPower, SandboxProviderKind, SandboxState, SandboxTrouble, SharedDevice,
};

use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;
use crate::shared::SharedError;
use crate::shared::devices::devices;
use crate::shared::providers::connected;
use crate::shared::sandboxes::{
    FILED, MACHINE, SAID, SANDBOX, Sandbox, SetUpAt, entries, is_deleted, sandbox, sandboxes,
};
use crate::{HostId, pairing};

mod asked;
mod by_agent;
mod charges;
mod chat;
mod chores;
mod family;
mod setup;
mod sign_in;
mod size;
mod status;
mod takes;
mod task;
mod tells;
mod tend;
mod unmade;

pub(crate) use asked::preview_delete;
pub(crate) use chat::fetch;
pub(crate) use unmade::{answer, went};

/// How one stands, as whoever waits for it is told.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Standing {
    pub power: SandboxPower,
    pub trouble: Option<Trouble>,
    /// What there is to say of the trouble.
    pub said: String,
    /// Those are the provider's or the sandbox's own words, and not amux's.
    pub quoted: bool,
    /// When a start is to be had again, where the account's are used up.
    pub starts_from: Option<i64>,
    /// The plan that has no machine of its size, where that is the trouble.
    pub plan: Option<Plan>,
    /// Since when it has been starting with nothing known to be in its way.
    pub starting_since: Option<i64>,
    /// It is up again, or on its way, after its computer ended it for want of
    /// memory.
    pub ran_out: bool,
    /// It takes calls.
    pub up: bool,
    /// It has yet to hear what changed of what it is given.
    pub is_to_hear: bool,
}

impl Standing {
    fn deleted() -> Self {
        Self {
            power: SandboxPower::Gone,
            trouble: Some(Trouble::Gone),
            said: "it was deleted".into(),
            ..Self::default()
        }
    }

    fn is_hopeless(&self) -> bool {
        self.trouble.is_some_and(Trouble::is_hopeless)
    }

    /// What is in its way, as clients are told it.
    pub(crate) fn wire_trouble(&self) -> SandboxTrouble {
        match self.trouble {
            None => SandboxTrouble::Unspecified,
            Some(Trouble::Gone) => SandboxTrouble::Gone,
            Some(Trouble::SignIn) => SandboxTrouble::SignIn,
            Some(Trouble::Plan) => SandboxTrouble::Plan,
            Some(Trouble::NeedsPro) => SandboxTrouble::NeedsPro,
            Some(Trouble::Refused) => SandboxTrouble::Refused,
            Some(Trouble::NeverAnswered) => SandboxTrouble::NeverAnswered,
            Some(Trouble::TooManyAwake) => SandboxTrouble::TooManyAwake,
            Some(Trouble::Paused) => SandboxTrouble::Paused,
            Some(Trouble::StartsUsed) => SandboxTrouble::StartsUsed,
            Some(Trouble::Busy) => SandboxTrouble::Busy,
            Some(Trouble::DeviceOffline) => SandboxTrouble::DeviceOffline,
            Some(Trouble::DeviceGettingReady) => SandboxTrouble::DeviceGettingReady,
        }
    }
}

/// One sandbox, on this device.
pub(crate) struct Unit {
    id: HostId,
    /// What it last said of itself, while there is a link to it.
    said: Mutex<Option<SandboxState>>,
    /// The same, and still there once the link is not: it says nothing new
    /// while it sleeps.
    heard: Mutex<Option<SandboxState>>,
    /// How many here want it awake.
    wants: watch::Sender<usize>,
    /// How many here look at it, whoever wants it awake among them.
    looks: watch::Sender<usize>,
    /// How often it was wanted, by whoever wants it no more too, and how many
    /// of those how it stands takes into account.
    asked: AtomicU64,
    heard_asking: watch::Sender<u64>,
    /// Something it depends on changed.
    ring: Notify,
    standing: watch::Sender<Standing>,
    /// It is being restarted on a bigger machine.
    resizing: AtomicBool,
    /// The amux in it was too old for what it is told, and the newest is there
    /// since.
    is_updated: AtomicBool,
    /// Told whenever what it says or how it stands changes ([`Sandboxes`]).
    moved: watch::Sender<()>,
}

/// Keeps a sandbox awake, or on its way, while it is held.
pub(crate) struct Want {
    unit: Arc<Unit>,
    _look: Look,
    /// Which asking for it this is.
    nth: u64,
}

impl Want {
    /// Returns once how it stands takes this asking into account. Until then
    /// it is what an earlier one came to.
    pub(crate) async fn heard(&self) {
        let mut standing = self.unit.standing();
        let mut heard = self.unit.heard_asking.subscribe();
        tokio::select! {
            _ = standing.wait_for(|standing| standing.up) => {}
            _ = heard.wait_for(|heard| *heard >= self.nth) => {}
        }
    }
}

impl Drop for Want {
    fn drop(&mut self) {
        self.unit.wants.send_modify(|wants| *wants -= 1);
        self.unit.ring.notify_one();
    }
}

/// Somebody here has its chat open, while it is held. That has it neither
/// woken nor kept awake, but not stopped to make room for others either.
pub(crate) struct Look(Arc<Unit>);

impl Drop for Look {
    fn drop(&mut self) {
        self.0.looks.send_modify(|looks| *looks -= 1);
    }
}

impl Unit {
    pub(crate) fn look(self: &Arc<Self>) -> Look {
        self.looks.send_modify(|looks| *looks += 1);
        Look(self.clone())
    }

    pub(crate) fn want(self: &Arc<Self>) -> Want {
        self.wants.send_modify(|wants| *wants += 1);
        let nth = self.asked.fetch_add(1, Ordering::Relaxed) + 1;
        self.ring.notify_one();
        Want {
            unit: self.clone(),
            _look: self.look(),
            nth,
        }
    }

    pub(crate) fn standing(&self) -> watch::Receiver<Standing> {
        self.standing.subscribe()
    }

    /// Nothing looks after it from here on, and whoever waits for it, or comes
    /// to, is told that it was deleted. Another device may have had it deleted
    /// and forgotten before this one heard of either.
    fn is_over(&self) {
        self.standing.send_replace(Standing::deleted());
        self.heard_asking.send_replace(u64::MAX);
        self.moved.send_replace(());
    }

    fn says(&self, said: Option<SandboxState>) {
        if said.is_some() {
            self.heard.lock().unwrap().clone_from(&said);
        }
        *self.said.lock().unwrap() = said;
        self.moved.send_replace(());
        self.ring.notify_one();
    }
}

/// Every sandbox this device knows.
pub(crate) struct Sandboxes {
    units: Mutex<BTreeMap<HostId, Arc<Unit>>>,
    /// Those that wait for a place, by the account that has none.
    slots: Mutex<BTreeMap<Vec<u8>, Slots<HostId>>>,
    /// What the person's phones are told of them, by account.
    tells: Mutex<BTreeMap<Vec<u8>, Tells<HostId>>>,
    /// What each account charged and has, by account.
    charges: Mutex<BTreeMap<Vec<u8>, charges::Charges>>,
    strangers: watch::Sender<chores::Strangers>,
    /// When each that may go was last asked here, and said nothing.
    was_silent: Mutex<BTreeMap<HostId, i64>>,
    /// What those on each of the person's own computers take there.
    takes: Mutex<BTreeMap<Vec<u8>, takes::OnComputer>>,
    /// The copies whose making is followed from step to step here.
    carried: Mutex<BTreeSet<SetUpAt>>,
    /// Held by an agent's start, or a message of one's that wakes a sandbox,
    /// from counting how many are awake until its own counts too.
    one_at_a_time: tokio::sync::Mutex<()>,
    /// Told whenever another is looked after.
    known: watch::Sender<()>,
    /// Told whenever one of them says something or stands otherwise.
    moved: watch::Sender<()>,
}

impl Sandboxes {
    pub(crate) fn new() -> Self {
        Self {
            units: Mutex::default(),
            slots: Mutex::default(),
            tells: Mutex::default(),
            charges: Mutex::default(),
            strangers: watch::Sender::default(),
            was_silent: Mutex::default(),
            takes: Mutex::default(),
            carried: Mutex::default(),
            one_at_a_time: tokio::sync::Mutex::default(),
            known: watch::Sender::default(),
            moved: watch::Sender::default(),
        }
    }

    pub(crate) fn get(&self, id: HostId) -> Option<Arc<Unit>> {
        self.units.lock().unwrap().get(&id).cloned()
    }

    /// What `does` comes to with the line for the account `sandbox_provider_id`. The
    /// first in it looks again what it may do.
    fn in_line<T>(
        &self,
        sandbox_provider_id: &[u8],
        does: impl FnOnce(&mut Slots<HostId>) -> T,
    ) -> T {
        let mut all = self.slots.lock().unwrap();
        let slots = all.entry(sandbox_provider_id.to_vec()).or_default();
        let before = slots.clone();
        let answer = does(slots);
        let first = slots.first().filter(|_| *slots != before);
        drop(all);
        if let Some(first) = first.and_then(|first| self.get(first)) {
            first.ring.notify_one();
        }
        answer
    }

    /// What `does` comes to with what is told of the account `sandbox_provider_id`.
    fn of_tells<T>(
        &self,
        sandbox_provider_id: &[u8],
        does: impl FnOnce(&mut Tells<HostId>) -> T,
    ) -> T {
        let mut all = self.tells.lock().unwrap();
        does(all.entry(sandbox_provider_id.to_vec()).or_default())
    }

    /// What `does` comes to with what is known the account `sandbox_provider_id`
    /// charges.
    fn of_charges<T>(
        &self,
        sandbox_provider_id: &[u8],
        does: impl FnOnce(&mut charges::Charges) -> T,
    ) -> T {
        let mut all = self.charges.lock().unwrap();
        does(all.entry(sandbox_provider_id.to_vec()).or_default())
    }

    fn all(&self) -> Vec<Arc<Unit>> {
        self.units.lock().unwrap().values().cloned().collect()
    }
}

impl ProfileRuntime {
    /// Looks after the person's sandboxes until the task is aborted.
    pub(crate) fn start_sandboxes(&self) -> JoinHandle<()> {
        let runtime = self.me();
        let mut hosts = self.subscribe_hosts();
        let mut changes = self.shared().changes();
        // Where the account begins to pay. The edge starts after this, and is
        // told of as a change to the hosts.
        let mut relay = None;
        // At once, so no call is served before: one to a sandbox not taken on
        // yet is refused, where it is to wait until that is awake.
        self.drop_left_tasks();
        let mut new = self.find_sandboxes();
        tokio::spawn(async move {
            // Dropped with this one, which is aborted as the profile stops.
            let mut tasks = JoinSet::new();
            tasks.spawn(chat::follow(runtime.clone()));
            tasks.spawn(chores::keep_up(runtime.clone()));
            tasks.spawn(family::follow(runtime.clone()));
            loop {
                let Some(me) = runtime.upgrade() else { return };
                hosts.borrow_and_update();
                changes.borrow_and_update();
                if relay.is_none() {
                    relay = me.edge().map(|edge| edge.subscribe_relay());
                }
                me.trust_sandboxes().await;
                me.list_chats().await;
                new.extend(me.find_sandboxes());
                for unit in new.drain(..) {
                    tasks.spawn(tend::look_after(runtime.clone(), unit.clone()));
                    tasks.spawn(tend::listen(runtime.clone(), unit.clone()));
                    tasks.spawn(tend::count(runtime.clone(), unit.clone()));
                    tasks.spawn(tend::hold(runtime.clone(), unit.clone()));
                    tasks.spawn(tend::watch(runtime.clone(), unit));
                }
                for at in me.find_set_ups() {
                    tasks.spawn(setup::carry(runtime.clone(), at));
                }
                for unit in me.sandboxes.all() {
                    unit.ring.notify_one();
                }
                drop(me);
                while tasks.try_join_next().is_some() {}
                let more = tokio::select! {
                    more = hosts.changed() => more,
                    more = changes.changed() => more,
                    more = async {
                        match &mut relay {
                            Some(relay) => relay.changed().await,
                            None => std::future::pending().await,
                        }
                    } => more,
                };
                if more.is_err() {
                    return;
                }
            }
        })
    }

    /// Takes on each sandbox in the list that this device does not look
    /// after yet, and answers those.
    fn find_sandboxes(&self) -> Vec<Arc<Unit>> {
        let listed: Vec<HostId> = self
            .shared()
            .read(|list| entries(list).map(|(id, _)| id).collect());
        let mut units = self.sandboxes.units.lock().unwrap();
        let mut new = Vec::new();
        for id in listed {
            units.entry(id).or_insert_with(|| {
                let unit = Arc::new(Unit {
                    id,
                    said: Mutex::default(),
                    heard: Mutex::default(),
                    wants: watch::Sender::default(),
                    looks: watch::Sender::default(),
                    asked: AtomicU64::new(0),
                    heard_asking: watch::Sender::default(),
                    ring: Notify::new(),
                    standing: watch::Sender::default(),
                    resizing: AtomicBool::new(false),
                    is_updated: AtomicBool::new(false),
                    moved: self.sandboxes.moved.clone(),
                });
                new.push(unit.clone());
                unit
            });
        }
        drop(units);
        if !new.is_empty() {
            self.sandboxes.known.send_replace(());
        }
        new
    }

    /// Trusts the sandboxes in the list, and none that was deleted.
    async fn trust_sandboxes(&self) {
        let Some(edge) = self.edge() else { return };
        let listed: BTreeMap<HostId, Sandbox> =
            self.shared().read(|list| sandboxes(list).collect());
        for (
            id,
            Sandbox {
                started: sandbox, ..
            },
        ) in &listed
        {
            let device = SharedDevice {
                platform: wire::Platform::Linux as i32,
                name: self.runs_on(&sandbox.sandbox_provider_id),
                pubkey: sandbox.pubkey.clone(),
                ..SharedDevice::default()
            };
            // As the device it was started on says: that one has it in its
            // own record before the list has the sandbox.
            let started_for = task::starter_of(sandbox);
            let role = Role::Sandbox { started_for };
            if sandbox.pubkey.is_empty() || self.driver().role(*id) == Some(role) {
                continue;
            }
            if let Err(error) = edge.assign(*id, device, role).await {
                tracing::warn!(%error, sandbox = %id, "a sandbox could not be trusted");
            }
        }
        for (id, ..) in edge.trusted() {
            let ours = matches!(self.driver().role(id), Some(Role::Sandbox { .. }));
            if !ours || !self.is_deleted(id) {
                continue;
            }
            let gone = wire::UnpairRequest {
                host_id: id.as_bytes().to_vec(),
                others_too: false,
            };
            if let Err(error) = pairing::unpair(&*edge, gone).await {
                tracing::warn!(error = %error.message, sandbox = %id, "a deleted sandbox could not be let go");
            }
        }
    }

    fn is_deleted(&self, id: HostId) -> bool {
        self.shared().read(|list| is_deleted(list, id))
    }

    /// The sandbox `id`, from the list.
    pub(crate) fn shared_sandbox(&self, id: HostId) -> Option<Sandbox> {
        self.shared().read(|list| sandbox(list, id))
    }

    /// Changes what the name under `of` has of the sandbox `id`, unless that
    /// was deleted.
    fn revise_sandbox<M>(
        &self,
        of: &str,
        id: HostId,
        change: impl FnOnce(&mut M),
    ) -> Result<(), wire::Error>
    where
        M: prost::Message + Default + Clone + PartialEq,
    {
        let is_there = |list: &List| sandbox(list, id).is_some() && !is_deleted(list, id);
        self.shared()
            .revise(&format!("{of}{id}"), |held, list| {
                if is_there(list) {
                    change(held);
                }
            })
            .map(drop)
            .map_err(|error| error.to_wire())
    }

    /// Takes the sandbox `id` off the list, once its machine is gone.
    pub(crate) fn forget_sandbox(&self, id: HostId) -> Result<(), SharedError> {
        let of = [MACHINE, FILED, SAID, SANDBOX];
        let gone = of.map(|of| (format!("{of}{id}"), None));
        self.shared().change_all(|_| gone.into()).map(drop)
    }

    /// What opens the account a sandbox is on, and how its machines are
    /// marked there; none once the account was disconnected.
    fn account_of(
        self: &Arc<Self>,
        sandbox_provider_id: &[u8],
    ) -> Option<(Arc<dyn SandboxProvider>, String)> {
        let (id, account) = self.connected_as(sandbox_provider_id)?;
        Some((self.open_account(id, &account)?, account.mark))
    }

    fn connected_as(
        &self,
        sandbox_provider_id: &[u8],
    ) -> Option<(uuid::Uuid, wire::SharedSandboxProvider)> {
        self.shared()
            .read(|list| connected(list).find(|(id, _)| id.as_bytes() == sandbox_provider_id))
    }

    /// What a sandbox runs on, as a person says it, which is the name its host
    /// goes by: its chats have names of their own.
    fn runs_on(&self, sandbox_provider_id: &[u8]) -> String {
        let account = self.connected_as(sandbox_provider_id);
        match account.map(|(id, account)| (id, account.kind())) {
            Some((id, SandboxProviderKind::Device)) if id == self.host() => {
                self.edge().map(|edge| edge.host_name()).unwrap_or_default()
            }
            Some((id, SandboxProviderKind::Device)) => self.shared().read(|list| {
                let device = devices(list).into_iter().find(|(host, _)| *host == id);
                device.map_or_else(|| self.host_name(id), |(_, device)| device.name)
            }),
            account => {
                let cloud = account.and_then(|(_, kind)| wire::clouds::cloud(kind));
                cloud.map_or("Sandbox", |cloud| cloud.name).to_owned()
            }
        }
    }

    /// How far this device has heard the chats of the sandbox that were at
    /// work the last it heard of them; none where none was.
    async fn heard_at_work(&self, sandbox: HostId) -> Option<Heard> {
        let of = sandbox.as_bytes().to_vec();
        let rows = self.read_store(move |store| store.agents()).await;
        let at_work = [wire::Phase::Starting as i32, wire::Phase::Working as i32];
        let rows = rows.ok()?.ok()?;
        rows.iter()
            .filter(|row| {
                row.agent.host == of
                    && row.lifecycle == wire::Lifecycle::Live as i32
                    && at_work.contains(&row.status.phase)
            })
            .map(|row| (row.source_generation, row.source_cursor))
            .reduce(|all, one| (all.0.max(one.0), all.1 + one.1))
    }
}

/// Has the sandbox `host` up and taking calls, however long that takes, and
/// keeps it so while what this answers is held. None for a host that is no
/// sandbox. The runtime is not held meanwhile: it may be waited for all day.
pub(crate) async fn awake(runtime: &Runtime, host: HostId) -> Result<Option<Want>, wire::Error> {
    match runtime.upgrade().and_then(|me| me.sandboxes.get(host)) {
        Some(unit) => {
            let want = held_awake(unit.want(), unit.clone()).await?;
            has_its_sign_in(runtime, &unit).await;
            Ok(want)
        }
        None => Ok(None),
    }
}

/// Waits until a sandbox whose agent is signed out has the sign-ins there are:
/// a person who has just signed in sends their message at once.
async fn has_its_sign_in(runtime: &Runtime, unit: &Arc<Unit>) {
    if signed_out(runtime, unit).await.is_empty() {
        return;
    }
    // How it stands may be as of before the sign-in.
    let nth = unit.want().nth;
    let mut heard = unit.heard_asking.subscribe();
    let _ = heard.wait_for(|heard| *heard >= nth).await;
    let mut standing = unit.standing();
    let _ = standing.wait_for(|now| !now.up || !now.is_to_hear).await;
}

/// Wakes a sandbox whose agent has said nothing yet for want of the sign-in
/// there is now: its first message waits there.
async fn wakes_waiting(runtime: Runtime, unit: Arc<Unit>) {
    let rows = signed_out(&runtime, &unit).await;
    if rows.iter().any(|row| row.status.line.is_none()) {
        drop(awake(&runtime, unit.id).await);
    }
}

/// The sandbox's agents whose last turn was stopped by their having no
/// sign-in, or that opened no session for want of one.
async fn signed_out(runtime: &Runtime, unit: &Unit) -> Vec<store::AgentRow> {
    let Some(me) = runtime.upgrade() else {
        return Vec::new();
    };
    let of = unit.id.as_bytes().to_vec();
    let rows = me.read_store(|store| store.agents()).await;
    let mut rows = rows.ok().and_then(Result::ok).unwrap_or_default();
    rows.retain(|row| row.agent.host == of && is_signed_out(&row.status));
    rows
}

fn is_signed_out(status: &wire::AgentStatus) -> bool {
    let of = status.notice.as_ref().and_then(|notice| notice.of.as_ref());
    matches!(of, Some(wire::notice::Of::Blocked(blocked))
        if matches!(blocked.why, Some(wire::blocked_notice::Why::SignedOut(_))))
}

/// [`awake`], for a message of an agent's: refused where that would have too
/// many awake for the agent the sandbox was started for.
pub(crate) async fn awake_for_an_agent(
    runtime: &Runtime,
    host: HostId,
) -> Result<Option<Want>, wire::Error> {
    let Some(me) = runtime.upgrade() else {
        return Ok(None);
    };
    let Some(unit) = me.sandboxes.get(host) else {
        return Ok(None);
    };
    let one = me.sandboxes.one_at_a_time.lock().await;
    if let Some(starter) = me.started_here(host)
        && me.sleeps(&unit)
    {
        me.make_room(starter, true).await?;
    }
    let want = unit.want();
    drop(one);
    drop(me);
    held_awake(want, unit).await
}

async fn held_awake(want: Want, unit: Arc<Unit>) -> Result<Option<Want>, wire::Error> {
    let mut standing = unit.standing();
    want.heard().await;
    let stands = standing
        .wait_for(|standing| standing.up || standing.is_hopeless())
        .await
        .map(|standing| standing.clone())
        .unwrap_or_default();
    if stands.up {
        return Ok(Some(want));
    }
    Err(wire_error(
        ErrorCode::FailedPrecondition,
        format!("the sandbox cannot be woken: {}", stands.said),
    ))
}

/// A weak runtime, or nothing more to do.
pub(crate) type Runtime = Weak<ProfileRuntime>;

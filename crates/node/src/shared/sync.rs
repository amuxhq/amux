//! Keeping the list the same on the person's devices.
//!
//! While two of them are linked each follows the other: it says what it
//! holds and is sent what is newer, then every change as it is made
//! (`PeerService.SyncShared`). So a change reaches a device from whichever
//! other it meets first, and one that comes back to a device that has it is
//! not news there.
//!
//! A device that is not known to be the person's is not followed, and one
//! that follows this one is sent nothing, its call left open, until it is
//! known to be.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Weak};

use link_layer::routing::Route;
use shared_values::{Entry, Stamp};
use tokio::sync::watch;
use tokio::task::{AbortHandle, JoinHandle, JoinSet};
use tonic::Status;
use wire::sync_shared_response::News;
use wire::{
    DeviceStanding as Standing, HostEntry, SharedDevice, SharedStamp, SharedValue,
    SyncSharedRequest, SyncSharedResponse,
};

use super::devices::{
    Sharing, device_name, devices, said_yours, sharing, standing, standing_name, standing_value,
    still_to_replace,
};
use super::{Shared, SharedError};
use crate::grpc::EventStream;
use crate::runtime::ProfileRuntime;
use crate::serve::ServeError;
use crate::{HostId, pairing};

/// How long before a device that is linked and refused, or broke off, is
/// followed again, doubling to the most while it does.
const AGAIN_MS: i64 = 1_000;
const AGAIN_AT_MOST_MS: i64 = 60_000;

fn wire_stamp(stamp: Stamp) -> wire::Stamp {
    wire::Stamp {
        at_ms: stamp.at_ms,
        host_id: stamp.host.to_vec(),
    }
}

fn read_stamp(stamp: Option<wire::Stamp>) -> Option<Stamp> {
    let stamp = stamp?;
    Some(Stamp {
        at_ms: stamp.at_ms,
        host: stamp.host_id.try_into().ok()?,
    })
}

pub(crate) fn shared_value(name: String, entry: Entry) -> SharedValue {
    SharedValue {
        name,
        stamp: Some(wire_stamp(entry.stamp)),
        value: entry.value,
    }
}

pub(crate) fn read_entry(entry: SharedValue) -> Option<(String, Entry)> {
    let stamp = read_stamp(entry.stamp)?;
    let value = entry.value;
    Some((entry.name, Entry { stamp, value }))
}

fn stamps(shared: &Shared) -> Vec<SharedStamp> {
    shared.read(|list| {
        list.entries()
            .map(|(name, entry)| SharedStamp {
                name: name.to_owned(),
                stamp: Some(wire_stamp(entry.stamp)),
            })
            .collect()
    })
}

impl ProfileRuntime {
    /// The list this profile's devices share.
    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// Whether the paired `host` is given the list. Never a sandbox, or a
    /// device that controls this one as a sandbox, whatever was said of it.
    pub fn sharing_with(&self, host: HostId) -> Sharing {
        let paired = self.edge().and_then(|edge| edge.on_account(host));
        let Some((on_account, platform)) = paired else {
            return Sharing::NotShared;
        };
        let said = self.shared.read(|list| standing(list, host));
        sharing(said, on_account, platform)
    }

    /// The person said whether `host` is theirs.
    pub fn say_yours(&self, host: HostId, yours: bool) -> Result<(), SharedError> {
        let said = match yours {
            true => Standing::Yours,
            false => Standing::NotYours,
        };
        self.shared
            .set(&standing_name(host), standing_value(said))?;
        Ok(())
    }

    /// Unpairs a host ([`pairing::unpair`]). With `others_too` one that was
    /// given the list is removed from it as well: every device of the
    /// person's forgets it as it hears, one this device never paired with
    /// included, and no sandbox lists it any more.
    pub async fn unpair(
        &self,
        request: wire::UnpairRequest,
    ) -> Result<wire::UnpairResponse, wire::Error> {
        let edge = self.edge().ok_or_else(|| ServeError::Stopped.to_wire())?;
        let host = pairing::named_host(&request.host_id)?;
        let described = self.shared.read(|list| {
            devices(list)
                .into_iter()
                .find_map(|(id, device)| (id == host).then_some(device))
        });
        let shared = described.is_some() || self.sharing_with(host) == Sharing::Shared;
        let removing = request.others_too && shared;
        let mut unpaired = match described {
            Some(device) if removing && !edge.is_trusted(host) => wire::UnpairResponse {
                peer: Some(wire::Peer {
                    host_id: request.host_id,
                    name: device.name,
                    pubkey: device.pubkey,
                    ssh_target: None,
                }),
                ..Default::default()
            },
            _ => pairing::unpair(&*edge, request).await?,
        };
        if removing {
            self.shared
                .set(&standing_name(host), standing_value(Standing::Removed))
                .map_err(|error| error.to_wire())?;
            unpaired.to_replace = self.shared.read(|list| still_to_replace(list, host));
        }
        Ok(unpaired)
    }

    /// `host` was paired here: a device removed before and found again is
    /// judged as any other. Before anything else hears of the pairing, or
    /// the removal would undo it.
    pub(crate) fn device_paired(&self, host: HostId) {
        let removed = self.shared.read(|list| standing(list, host)) == Some(Standing::Removed);
        if removed && let Err(error) = self.shared.delete(&standing_name(host)) {
            tracing::warn!(%error, %host, "a device paired again still counts as removed");
        }
    }

    /// Keeps this profile's list and its other devices' the same while it
    /// runs.
    pub(crate) fn start_sharing(&self) -> JoinHandle<()> {
        let (runtime, shared) = (self.me(), self.shared.clone());
        let (mut hosts, mut changes) = (self.subscribe_hosts(), shared.changes());
        tokio::spawn(async move {
            let mut following: HashMap<HostId, AbortHandle> = HashMap::new();
            let mut tasks = JoinSet::new();
            let mut told = None;
            loop {
                hosts.borrow_and_update();
                changes.borrow_and_update();
                let Some(me) = runtime.upgrade() else { return };
                let said = me.shared.read(said_yours);
                if told.as_ref() != Some(&said) {
                    told = Some(said.clone());
                    let said = daemon_core::Input::SaidYours { devices: said };
                    me.driver().report(said);
                }
                me.describe_own_device();
                me.forget_removed_devices().await;
                let linked = me.linked_devices();
                drop(me);
                following.retain(|host, task| {
                    let keep = linked.contains(host);
                    if !keep {
                        task.abort();
                    }
                    keep
                });
                while tasks.try_join_next().is_some() {}
                for host in linked {
                    following
                        .entry(host)
                        .or_insert_with(|| tasks.spawn(follow(runtime.clone(), host)));
                }
                let more = tokio::select! {
                    more = hosts.changed() => more,
                    more = changes.changed() => more,
                };
                if more.is_err() {
                    return;
                }
            }
        })
    }

    /// The person's devices a channel is open to.
    fn linked_devices(&self) -> Vec<HostId> {
        self.published_hosts()
            .iter()
            .filter(|entry| {
                let reach = entry.trusted().and_then(|trusted| trusted.reach.as_ref());
                matches!(reach, Some(wire::trusted::Reach::Online(_)))
            })
            .filter_map(|entry| HostId::from_slice(entry.host_id()).ok())
            .filter(|host| self.sharing_with(*host) == Sharing::Shared)
            .collect()
    }

    /// Writes what this device is, for the sandboxes the others start to
    /// know it by, whenever that moved.
    pub(super) fn describe_own_device(&self) {
        let (
            Some(edge),
            Some(HostEntry {
                host: Some(own), ..
            }),
        ) = (self.edge(), self.host_entry_of(self.host()))
        else {
            return;
        };
        let written = self.describe(|device| {
            device.platform = own.platform;
            device.name = own.name;
            device.pubkey = edge.public_key().to_vec();
        });
        not_kept(written);
    }

    /// Whether this device wants pushes, and the key they are sealed to.
    pub(crate) fn describe_push_key(&self, push_key: Option<Vec<u8>>) {
        not_kept(self.describe(|device| device.push_key = push_key));
    }

    /// Changes this device's own entry. What it is, its push key and what it
    /// guards are written as each is known, and none may lose another.
    pub(super) fn describe(
        &self,
        change: impl FnOnce(&mut SharedDevice),
    ) -> Result<bool, SharedError> {
        let own = device_name(self.host());
        self.shared.revise(&own, |device, _| change(device))
    }

    /// Unpairs every device the person removed, on whichever device they
    /// did.
    async fn forget_removed_devices(&self) {
        let Some(edge) = self.edge() else { return };
        for (host, name, _) in edge.trusted() {
            if self.shared.read(|list| standing(list, host)) != Some(Standing::Removed) {
                continue;
            }
            match edge.unpair(host.as_bytes(), false).await {
                Ok(()) => tracing::info!(%host, name, "unpaired a device its person removed"),
                Err(error) => tracing::warn!(%error, %host, "a removed device is still paired"),
            }
        }
    }

    /// What the paired `from` follows of this list.
    pub(crate) fn sync_shared(
        self: &Arc<Self>,
        from: HostId,
        request: SyncSharedRequest,
    ) -> EventStream<SyncSharedResponse> {
        self.take_word_of(from);
        let held = request
            .held
            .into_iter()
            .filter_map(|held| Some((held.name, read_stamp(held.stamp)?)))
            .collect();
        let sending = Sending {
            runtime: Arc::downgrade(self),
            shared: self.shared.clone(),
            hosts: self.subscribe_hosts(),
            changes: self.shared.changes(),
            opened: self.vaults.changes(),
            to: from,
            held,
            next: VecDeque::new(),
            can_be_let_in: false,
        };
        Box::pin(futures_util::stream::unfold(
            sending,
            |mut sending| async move {
                let news = Some(sending.next().await?);
                let response = SyncSharedResponse { news };
                Some((Ok(response), sending))
            },
        ))
    }

    /// A server signed in to no account has nobody at it to say whose it is,
    /// so a paired device that follows its list, which it does only once its
    /// person said the server is theirs, is believed. Any other device has a
    /// person at it, and believes only them and the account.
    fn take_word_of(&self, from: HostId) {
        let unattended = self.edge().is_some_and(|edge| edge.unattended());
        if unattended
            && self.sharing_with(from) == Sharing::Ask
            && let Err(error) = self.say_yours(from, true)
        {
            tracing::warn!(%error, %from, "a device's word was not kept");
        }
    }
}

/// What a device that follows this list has still to be sent.
struct Sending {
    runtime: Weak<ProfileRuntime>,
    shared: Arc<Shared>,
    hosts: watch::Receiver<Vec<HostEntry>>,
    changes: watch::Receiver<u64>,
    /// Rings as amux opens or closes here.
    opened: watch::Receiver<u64>,
    to: HostId,
    /// What it holds, and has been sent.
    held: BTreeMap<String, Stamp>,
    next: VecDeque<(String, Entry)>,
    /// What it was told last of whether this device can be let in.
    can_be_let_in: bool,
}

impl Sending {
    /// The next thing to send; none once there is nobody to send from.
    async fn next(&mut self) -> Option<News> {
        loop {
            self.hosts.borrow_and_update();
            self.changes.borrow_and_update();
            self.opened.borrow_and_update();
            // Asked before every entry: a device just removed is sent no
            // more of the list, however much of it was waiting.
            let runtime = self.runtime.upgrade()?;
            if runtime.sharing_with(self.to) == Sharing::Shared {
                let can_be_let_in = runtime.vaults.is_open_here();
                if self.can_be_let_in != can_be_let_in {
                    self.can_be_let_in = can_be_let_in;
                    return Some(News::CanBeLetIn(can_be_let_in));
                }
                if self.next.is_empty() {
                    let mut next = self.shared.read(|list| list.newer_than(&self.held));
                    // Values first. A secret is replaced by writing another
                    // and then deleting it, and a device cut off between the
                    // two is to have both, not neither.
                    next.sort_by_key(|(_, entry)| entry.value.is_none());
                    self.next = next.into();
                }
                if let Some((name, entry)) = self.next.pop_front() {
                    self.held.insert(name.clone(), entry.stamp);
                    return Some(News::Value(shared_value(name, entry)));
                }
            }
            drop(runtime);
            tokio::select! {
                more = self.hosts.changed() => more.ok()?,
                more = self.changes.changed() => more.ok()?,
                more = self.opened.changed() => more.ok()?,
            }
        }
    }
}

fn not_kept(written: Result<bool, SharedError>) {
    if let Err(error) = written {
        tracing::warn!(%error, "this device's own description was not kept");
    }
}

/// Follows `host`'s list, and whether it can be let in, until aborted: again
/// whenever its stream ends, and at once when that was its link ending and
/// another is up.
async fn follow(runtime: Weak<ProfileRuntime>, host: HostId) {
    let mut wait = AGAIN_MS;
    loop {
        let route = route_to(&runtime, host).await;
        match follow_once(&runtime, host).await {
            Ok(true) => wait = AGAIN_MS,
            Ok(false) => {}
            Err(status) => {
                tracing::debug!(%host, %status, "what a device shares is not followed")
            }
        }
        let Some(me) = runtime.upgrade() else { return };
        let clock = me.clock().clone();
        let hosts = me.subscribe_hosts();
        drop(me);
        tokio::select! {
            () = clock.sleep_until(clock.now_ms() + wait) => {
                wait = (wait * 2).min(AGAIN_AT_MOST_MS);
            }
            () = another_route(&runtime, host, route, hosts) => wait = AGAIN_MS,
        }
    }
}

/// The route a call to `host` takes now.
async fn route_to(runtime: &Weak<ProfileRuntime>, host: HostId) -> Option<Route> {
    let edge = runtime.upgrade()?.edge()?;
    edge.connections().routes_to(host).await.first().copied()
}

/// Until a call to `host` takes a route other than `last`, or there is
/// nobody left to call from. A link that takes another's place is up before
/// that one ends, and leaves the host reading online. One that is not up yet
/// is announced with the host coming online.
async fn another_route(
    runtime: &Weak<ProfileRuntime>,
    host: HostId,
    last: Option<Route>,
    mut hosts: watch::Receiver<Vec<HostEntry>>,
) {
    loop {
        hosts.borrow_and_update();
        let now = route_to(runtime, host).await;
        if now.is_some() && now != last {
            return;
        }
        if hosts.changed().await.is_err() {
            return;
        }
    }
}

/// Follows `host`'s list to the end of one stream; whether it sent
/// anything.
async fn follow_once(runtime: &Weak<ProfileRuntime>, host: HostId) -> Result<bool, Status> {
    let gone = || Status::unavailable("no channel to it");
    let (shared, vaults, edge) = {
        let me = runtime.upgrade().ok_or_else(gone)?;
        let edge = me.edge().ok_or_else(gone)?;
        (me.shared.clone(), me.vaults.clone(), edge)
    };
    let mut client = edge.peer(host).await.map_err(|_| gone())?;
    drop(edge);
    let request = SyncSharedRequest {
        held: stamps(&shared),
    };
    let mut stream = client.peer.sync_shared(request).await?.into_inner();
    // What it said is so for as long as it can still say otherwise.
    let opened = vaults.open_on(host);
    let mut heard = false;
    while let Some(response) = stream.message().await? {
        heard = true;
        match response.news {
            Some(News::Value(value)) => {
                if let Some(change) = read_entry(value) {
                    shared
                        .take(vec![change])
                        .map_err(|error| Status::internal(error.to_string()))?;
                }
            }
            Some(News::CanBeLetIn(can)) => opened.says(can),
            None => {}
        }
    }
    Ok(heard)
}

//! The secrets a person saved for their agents, and which of their devices
//! can open them.
//!
//! A secret's key is locked to a vault: a key pair whose public half is its
//! name, and whose private half an app on each device let in guards in its
//! own way. No daemon ever has that half. This one keeps secrets their
//! clients locked, and carries a vault between two apps, sealed for the one
//! that takes it.
//!
//! Which vault a device saves to is decided by what it can open itself, or
//! else by what its person's devices told it on a link. The shared list says
//! who opens what as well, but any device can write there, so a name found
//! only in the list is never saved to.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use futures_util::StreamExt as _;
use prost::Message as _;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, watch};
use tonic::Status;
use uuid::Uuid;
use wire::guard_vaults_request::Step;
use wire::guard_vaults_response::{Asked, Event, HandedOver};
use wire::take_vaults_response::{Event as Taking, Taken};
use wire::{
    DeviceStanding as Standing, ErrorCode, FollowVaultsRequest, FollowVaultsResponse,
    GuardVaultsRequest, GuardVaultsResponse, LostSecrets, SavedSecret, SealedVault, SecretDevice,
    SharedDevice, SharedSecret, SubscribeSecretsResponse, TakeVaultsRequest, TakeVaultsResponse,
    shared_secret,
};

use super::devices::{DEVICE, SECRET, Sharing, devices, standing, still_to_replace};
use crate::HostId;
use crate::grpc::{EventStream, status, wire_error};
use crate::reach::ANSWER_PATIENCE;
use crate::runtime::ProfileRuntime;

/// The file, in the profile's directory.
const VAULTS: &str = "vaults.json";

/// A vault's public half, which is its name.
type Vault = [u8; 32];

/// What this device knows of vaults by itself, and no other can change.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Known {
    /// An app that can guard a vault has been open here. It saves only to one
    /// it can open.
    guards: bool,
    /// Those it guards, the one it had first first.
    opens: Vec<Vault>,
    /// Those the person's other devices said on a link that they open, in the
    /// order this one heard of them.
    told_of: Vec<Vault>,
}

/// The app that guards vaults here, while it is open.
struct App {
    id: Uuid,
    says: mpsc::UnboundedSender<Event>,
}

/// A hand-over under way: what waits for the app's opener, and then for it to
/// guard what it was handed.
struct Ask {
    app: Uuid,
    opener: Option<oneshot::Sender<Vec<u8>>>,
    handed: Option<(Vec<Vault>, oneshot::Sender<()>)>,
}

pub(crate) struct Vaults {
    path: PathBuf,
    known: Mutex<Known>,
    app: Mutex<Option<App>>,
    asks: Mutex<HashMap<Uuid, Ask>>,
    /// What the devices linked now say.
    linked: Mutex<HashMap<HostId, FollowVaultsResponse>>,
    changes: watch::Sender<u64>,
}

impl Vaults {
    pub(crate) fn open(profile: &Path) -> Self {
        let path = profile.join(VAULTS);
        let known = match std::fs::read(&path) {
            Ok(held) => serde_json::from_slice(&held).unwrap_or_else(|error| {
                tracing::warn!(%error, "what is known of vaults doesn't read");
                Known::default()
            }),
            Err(_) => Known::default(),
        };
        Self {
            path,
            known: Mutex::new(known),
            app: Mutex::default(),
            asks: Mutex::default(),
            linked: Mutex::default(),
            changes: watch::Sender::new(0),
        }
    }

    fn learn(&self, change: impl FnOnce(&mut Known)) -> std::io::Result<()> {
        let mut known = self.known.lock().unwrap();
        let mut now = known.clone();
        change(&mut now);
        os::fs::write_durably(&self.path, &serde_json::to_vec(&now)?)?;
        *known = now;
        drop(known);
        self.changed();
        Ok(())
    }

    fn changed(&self) {
        self.changes.send_modify(|changes| *changes += 1);
    }

    /// The vaults this device opens.
    pub(super) fn opens(&self) -> Vec<Vec<u8>> {
        let known = self.known.lock().unwrap();
        known.opens.iter().map(|vault| vault.to_vec()).collect()
    }

    fn says(&self) -> FollowVaultsResponse {
        FollowVaultsResponse {
            opens: self.opens(),
            can_be_let_in: self.app.lock().unwrap().is_some(),
        }
    }

    /// Takes word of what this device's app guards now.
    fn guards(&self, vaults: &[Vault]) -> std::io::Result<()> {
        self.learn(|known| {
            known.guards = true;
            known.opens.retain(|held| vaults.contains(held));
            for vault in vaults {
                if !known.opens.contains(vault) {
                    known.opens.push(*vault);
                }
            }
        })
    }

    /// The app of `id` is gone, and with it whatever it was in the middle of.
    fn app_closed(&self, id: Uuid) {
        self.app.lock().unwrap().take_if(|app| app.id == id);
        self.asks.lock().unwrap().retain(|_, ask| ask.app != id);
        self.changed();
    }
}

/// Ends an ask that nobody waits for any more.
struct Asking<'a>(&'a Vaults, Uuid);

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        self.0.asks.lock().unwrap().remove(&self.1);
    }
}

fn read_names(vaults: &[Vec<u8>]) -> Result<Vec<Vault>, wire::Error> {
    let read = |vault: &Vec<u8>| Vault::try_from(&vault[..]);
    let read = vaults.iter().map(read).collect::<Result<_, _>>();
    read.map_err(|_| invalid("a vault's name is thirty-two bytes"))
}

fn invalid(why: &str) -> wire::Error {
    wire_error(ErrorCode::InvalidArgument, why)
}

fn secret_name(id: &[u8]) -> Result<String, wire::Error> {
    let id = Uuid::from_slice(id).map_err(|_| invalid("a secret's id is sixteen bytes"))?;
    Ok(format!("{SECRET}{id}"))
}

fn internal(error: impl std::fmt::Display) -> wire::Error {
    wire_error(ErrorCode::Internal, error.to_string())
}

impl ProfileRuntime {
    /// The vault this device saves a new secret to: the first it could open;
    /// where nothing here can guard one, the first it was told of that a
    /// device still says it opens.
    fn save_to(&self) -> Option<Vault> {
        let known = self.vaults.known.lock().unwrap().clone();
        if known.guards {
            return known.opens.first().copied();
        }
        let said = self.shared().read(devices);
        let still = |vault: &&Vault| {
            let opens = |device: &SharedDevice| device.opens_vaults.iter().any(|one| one == *vault);
            said.iter().any(|(_, device)| opens(device))
        };
        known.told_of.iter().find(still).copied()
    }

    /// Everything about the person's secrets, as it is now.
    fn secrets(&self) -> SubscribeSecretsResponse {
        let own = self.vaults.says();
        let linked = self.vaults.linked.lock().unwrap().clone();
        let save_to = self.save_to().map(|vault| vault.to_vec());
        self.shared().read(|list| {
            let secrets = list.under(SECRET).filter_map(|(id, _, value)| {
                Some(SavedSecret {
                    id: id.parse::<Uuid>().ok()?.as_bytes().to_vec(),
                    secret: Some(SharedSecret::decode(value).ok()?),
                })
            });
            let theirs = devices(list).into_iter().map(|(host, device)| {
                // What it says on a link is newer than what the list has.
                let said = match host == self.host() {
                    true => Some(&own),
                    false => linked.get(&host),
                };
                SecretDevice {
                    host_id: host.as_bytes().to_vec(),
                    name: device.name,
                    platform: device.platform,
                    can_be_let_in: said.is_some_and(|said| said.can_be_let_in),
                    opens_vaults: said.map_or(device.opens_vaults, |said| said.opens.clone()),
                }
            });
            let lost = list.under(DEVICE).filter_map(|(id, _, value)| {
                let host: HostId = id.parse().ok()?;
                if standing(list, host) != Some(Standing::Removed) {
                    return None;
                }
                let had = still_to_replace(list, host);
                let ids = had.iter().filter_map(|name| name.strip_prefix(SECRET));
                let secret_ids: Vec<_> = ids
                    .filter_map(|id| Some(id.parse::<Uuid>().ok()?.as_bytes().to_vec()))
                    .collect();
                (!secret_ids.is_empty()).then_some(LostSecrets {
                    host_id: host.as_bytes().to_vec(),
                    name: SharedDevice::decode(value).ok()?.name,
                    secret_ids,
                })
            });
            SubscribeSecretsResponse {
                secrets: secrets.collect(),
                devices: theirs.collect(),
                save_to,
                lost: lost.collect(),
            }
        })
    }

    pub(crate) fn follow_secrets(self: &Arc<Self>) -> EventStream<SubscribeSecretsResponse> {
        let changes = (self.shared().changes(), self.vaults.changes.subscribe());
        let following = (Arc::downgrade(self), changes, None);
        futures_util::stream::unfold(following, async |(runtime, mut changes, mut last)| {
            loop {
                changes.0.borrow_and_update();
                changes.1.borrow_and_update();
                let now = runtime.upgrade()?.secrets();
                if last.as_ref() != Some(&now) {
                    last = Some(now.clone());
                    return Some((Ok(now), (runtime, changes, last)));
                }
                tokio::select! {
                    more = changes.0.changed() => more.ok()?,
                    more = changes.1.changed() => more.ok()?,
                }
            }
        })
        .boxed()
    }

    /// Keeps a secret its client locked, and then lets go of the one it is in
    /// place of. A name is used once: a deleted secret can't come back by it.
    pub(crate) fn save_secret(&self, asked: wire::SaveSecretRequest) -> Result<(), wire::Error> {
        let name = secret_name(&asked.secret_id)?;
        let replaced = asked.replaces.as_deref().map(secret_name).transpose()?;
        let secret = asked.secret.unwrap_or_default();
        let about = shared_secret::About::decode(&*secret.about)
            .map_err(|_| invalid("what is said of the secret doesn't read"))?;
        if about.name.trim().is_empty() || secret.locked.is_empty() {
            return Err(invalid("a secret has a name and a key"));
        }
        let vault = read_names(std::slice::from_ref(&secret.vault))?[0];
        let opens = self.vaults.known.lock().unwrap().opens.contains(&vault);
        if !opens && self.save_to() != Some(vault) {
            return Err(wire_error(
                ErrorCode::FailedPrecondition,
                "this device doesn't save to that vault",
            ));
        }
        let secret = secret.encode_to_vec();
        let (used, same) = self.shared().read(|list| {
            let same = list.get(&name) == Some(&secret[..]);
            (list.entry(&name).is_some(), same)
        });
        if used && !same {
            return Err(wire_error(ErrorCode::AlreadyExists, "that id was used"));
        }
        let kept = self.shared().set(&name, secret);
        kept.map_err(|error| error.to_wire())?;
        if let Some(replaced) = replaced.filter(|replaced| *replaced != name) {
            let gone = self.shared().delete(&replaced);
            gone.map_err(|error| error.to_wire())?;
        }
        Ok(())
    }

    pub(crate) fn delete_secret(&self, id: &[u8]) -> Result<(), wire::Error> {
        let name = secret_name(id)?;
        match self.shared().delete(&name) {
            Ok(true) => Ok(()),
            Ok(false) => Err(wire_error(ErrorCode::NotFound, "no such secret")),
            Err(error) => Err(error.to_wire()),
        }
    }

    /// An app that can guard vaults is open, for as long as `steps` is.
    pub(crate) async fn guard_vaults(
        self: &Arc<Self>,
        mut steps: tonic::Streaming<GuardVaultsRequest>,
    ) -> Result<EventStream<GuardVaultsResponse>, Status> {
        let Some(Step::Guards(guards)) = steps.message().await?.and_then(|first| first.step) else {
            return Err(status(invalid("the first step says what it guards")));
        };
        self.app_guards(&guards.vaults).map_err(status)?;
        let id = Uuid::new_v4();
        let (says, heard) = mpsc::unbounded_channel();
        *self.vaults.app.lock().unwrap() = Some(App { id, says });
        self.vaults.changed();
        let runtime = Arc::downgrade(self);
        tokio::spawn(async move {
            while let Ok(Some(GuardVaultsRequest { step: Some(step) })) = steps.message().await {
                let Some(me) = runtime.upgrade() else { return };
                if let Err(error) = me.app_says(id, step) {
                    // It has to begin again, and say anew what it guards. A
                    // device that handed it a vault would else wait for word
                    // that never comes.
                    tracing::warn!(error = %error.message, "the app's word of its vaults is lost");
                    break;
                }
            }
            if let Some(me) = runtime.upgrade() {
                me.vaults.app_closed(id);
            }
        });
        let heard = futures_util::stream::unfold(heard, async |mut heard| {
            let event = Some(heard.recv().await?);
            Some((Ok(GuardVaultsResponse { event }), heard))
        });
        Ok(heard.boxed())
    }

    fn app_guards(&self, vaults: &[Vec<u8>]) -> Result<Vec<Vault>, wire::Error> {
        let vaults = read_names(vaults)?;
        self.vaults.guards(&vaults).map_err(internal)?;
        self.describe_own_device();
        Ok(vaults)
    }

    fn app_says(&self, app: Uuid, step: Step) -> Result<(), wire::Error> {
        let ask_of = |id: &[u8]| Uuid::from_slice(id).map_err(|_| invalid("no such ask"));
        match step {
            Step::Guards(guards) => {
                let guards = self.app_guards(&guards.vaults)?;
                for ask in self.vaults.asks.lock().unwrap().values_mut() {
                    let has_all = |(handed, _): &mut (Vec<Vault>, _)| {
                        ask.app == app && handed.iter().all(|vault| guards.contains(vault))
                    };
                    if let Some((_, taken)) = ask.handed.take_if(has_all) {
                        // Nobody waits for it where the other device left.
                        let _ = taken.send(());
                    }
                }
            }
            Step::Opener(opener) => {
                let mut asks = self.vaults.asks.lock().unwrap();
                let ask = asks.get_mut(&ask_of(&opener.ask_id)?);
                if let Some(waits) = ask.and_then(|ask| ask.opener.take()) {
                    let _ = waits.send(opener.public_key);
                }
            }
            Step::DeclinedAskId(id) => {
                self.vaults.asks.lock().unwrap().remove(&ask_of(&id)?);
            }
        }
        Ok(())
    }

    /// The person at `from` lets this device in: passes what they hand it to
    /// the app here.
    pub(crate) fn take_vaults(
        self: &Arc<Self>,
        from: HostId,
        said: tonic::Streaming<TakeVaultsRequest>,
    ) -> Result<EventStream<TakeVaultsResponse>, wire::Error> {
        if self.sharing_with(from) != Sharing::Shared {
            return Err(wire_error(
                ErrorCode::PermissionDenied,
                "only a person's own devices let one another in",
            ));
        }
        let (tells, told) = mpsc::channel(1);
        let runtime = self.clone();
        tokio::spawn(async move {
            let taken = tokio::select! {
                taken = runtime.taken_from(from, said, &tells) => taken,
                () = tells.closed() => return,
            };
            if let Err(error) = taken {
                let _ = tells.send(Err(error)).await;
            }
        });
        let told = futures_util::stream::unfold(told, async |mut told| {
            let event: Result<Taking, Status> = told.recv().await?;
            let event = event.map(|event| TakeVaultsResponse { event: Some(event) });
            Some((event, told))
        });
        Ok(told.boxed())
    }

    async fn taken_from(
        &self,
        from: HostId,
        mut said: tonic::Streaming<TakeVaultsRequest>,
        tells: &mpsc::Sender<Result<Taking, Status>>,
    ) -> Result<(), Status> {
        let vaults = &*self.vaults;
        let closed = |why: &str| status(wire_error(ErrorCode::FailedPrecondition, why));
        let app = {
            let app = vaults.app.lock().unwrap();
            app.as_ref().map(|app| (app.id, app.says.clone()))
        };
        let (app, says) = app.ok_or_else(|| closed("amux isn't open on that device"))?;
        let id = Uuid::new_v4();
        let ask_id = id.as_bytes().to_vec();
        let (opener, opened) = oneshot::channel();
        let ask = Ask {
            app,
            opener: Some(opener),
            handed: None,
        };
        vaults.asks.lock().unwrap().insert(id, ask);
        let _asking = Asking(vaults, id);
        let not_taken = || closed("that device didn't take it");
        let asked = Asked {
            ask_id: ask_id.clone(),
            from_host_id: from.as_bytes().to_vec(),
        };
        says.send(Event::Asked(asked)).map_err(|_| not_taken())?;
        let opener = tokio::time::timeout(ANSWER_PATIENCE, opened).await;
        let opener = opener.ok().and_then(Result::ok).ok_or_else(not_taken)?;
        let _ = tells.send(Ok(Taking::Opener(opener))).await;

        let handed = loop {
            let said = said.message().await?;
            let handed = said
                .ok_or_else(|| closed("nothing was handed over"))?
                .vaults;
            if !handed.is_empty() {
                break handed;
            }
        };
        let of = |sealed: &SealedVault| sealed.vault.clone();
        let named = read_names(&handed.iter().map(of).collect::<Vec<_>>()).map_err(status)?;
        let (taken, guarded) = oneshot::channel();
        match vaults.asks.lock().unwrap().get_mut(&id) {
            Some(ask) => ask.handed = Some((named, taken)),
            None => return Err(not_taken()),
        }
        let vaults = handed;
        let handed_over = Event::HandedOver(HandedOver { ask_id, vaults });
        says.send(handed_over).map_err(|_| not_taken())?;
        // However long the person there takes to say yes.
        guarded.await.map_err(|_| not_taken())?;
        let _ = tells.send(Ok(Taking::Taken(Taken {}))).await;
        Ok(())
    }

    /// What the paired `from` hears of the vaults here, while it is one of
    /// the person's own devices.
    pub(crate) fn vaults_for(self: &Arc<Self>, from: HostId) -> EventStream<FollowVaultsResponse> {
        let changes = (
            self.subscribe_hosts(),
            self.shared().changes(),
            self.vaults.changes.subscribe(),
        );
        let following = (Arc::downgrade(self), changes, None);
        futures_util::stream::unfold(
            following,
            move |(runtime, mut changes, mut last)| async move {
                loop {
                    changes.0.borrow_and_update();
                    changes.1.borrow_and_update();
                    changes.2.borrow_and_update();
                    let me = runtime.upgrade()?;
                    if me.sharing_with(from) == Sharing::Shared {
                        let now = me.vaults.says();
                        if last.as_ref() != Some(&now) {
                            last = Some(now.clone());
                            return Some((Ok(now), (runtime, changes, last)));
                        }
                    }
                    drop(me);
                    tokio::select! {
                        more = changes.0.changed() => more.ok()?,
                        more = changes.1.changed() => more.ok()?,
                        more = changes.2.changed() => more.ok()?,
                    }
                }
            },
        )
        .boxed()
    }
}

/// Follows which vaults `host` opens to the end of one stream; whether it
/// said anything.
pub(super) async fn follow_once(
    runtime: &Weak<ProfileRuntime>,
    host: HostId,
) -> Result<bool, Status> {
    let gone = || Status::unavailable("no channel to it");
    let (vaults, edge) = {
        let me = runtime.upgrade().ok_or_else(gone)?;
        (me.vaults.clone(), me.edge().ok_or_else(gone)?)
    };
    let mut client = edge.peer(host).await.map_err(|_| gone())?;
    drop(edge);
    let said = client.peer.follow_vaults(FollowVaultsRequest {}).await?;
    let mut said = said.into_inner();
    // What it said is so for as long as it can still say otherwise.
    let _linked = Linked(&vaults, host);
    let mut heard = false;
    while let Some(now) = said.message().await? {
        heard = true;
        let opens = read_names(&now.opens).map_err(status)?;
        vaults.linked.lock().unwrap().insert(host, now);
        let known = vaults.known.lock().unwrap().told_of.clone();
        let new = opens.into_iter().filter(|vault| !known.contains(vault));
        let new: Vec<_> = new.collect();
        match new.is_empty() {
            true => vaults.changed(),
            false => vaults
                .learn(|known| known.told_of.extend(new))
                .map_err(|error| Status::internal(error.to_string()))?,
        }
    }
    Ok(heard)
}

struct Linked<'a>(&'a Vaults, HostId);

impl Drop for Linked<'_> {
    fn drop(&mut self) {
        self.0.linked.lock().unwrap().remove(&self.1);
        self.0.changed();
    }
}

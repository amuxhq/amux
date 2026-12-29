//! The secrets a person saved for their agents, and which of their devices
//! can open them.
//!
//! A secret's key is locked to a vault: a key pair whose public half is its
//! name, and whose private half an app on each device let in guards in its
//! own way. No daemon ever has that half. This one keeps secrets their
//! clients locked, and carries a vault between two apps, sealed for the one
//! that takes it.
//!
//! Which device opens which vault is in the shared list, as each says it of
//! itself, and is believed: the list goes to nobody but the person's own
//! devices, and those trust each other with every sign-in already.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, Weak};

use futures_util::StreamExt as _;
use prost::Message as _;
use shared_values::List;
use tokio::sync::{mpsc, oneshot, watch};
use tonic::Status;
use uuid::Uuid;
use wire::guard_vaults_request::{Guards, Step};
use wire::guard_vaults_response::{Asked, Event, HandedOver};
use wire::take_vaults_response::{Event as Taking, Taken};
use wire::{
    DeviceStanding as Standing, ErrorCode, FollowCanBeLetInRequest, FollowCanBeLetInResponse,
    GuardVaultsRequest, GuardVaultsResponse, GuardedVaults, LostSecrets, SavedSecret, SealedVault,
    SecretDevice, SharedDevice, SharedSecret, SubscribeSecretsResponse, TakeVaultsRequest,
    TakeVaultsResponse, shared_secret,
};

use super::devices::{DEVICE, SECRET, Sharing, devices, standing, still_to_replace};
use crate::HostId;
use crate::grpc::{EventStream, status, wire_error};
use crate::reach::ANSWER_PATIENCE;
use crate::runtime::ProfileRuntime;

/// A vault's public half, which is its name.
type Vault = [u8; 32];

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

#[derive(Default)]
pub(crate) struct Vaults {
    app: Mutex<Option<App>>,
    asks: Mutex<HashMap<Uuid, Ask>>,
    /// The linked devices that can be let in now.
    can_be_let_in: Mutex<HashSet<HostId>>,
    changes: watch::Sender<u64>,
}

impl Vaults {
    fn changed(&self) {
        self.changes.send_modify(|changes| *changes += 1);
    }

    fn is_open_here(&self) -> bool {
        self.app.lock().unwrap().is_some()
    }

    /// The app of `id` is gone, and with it whatever it was in the middle of.
    fn app_closed(&self, id: Uuid) {
        self.app.lock().unwrap().take_if(|app| app.id == id);
        self.asks.lock().unwrap().retain(|_, ask| ask.app != id);
        self.changed();
    }
}

/// The vault the device `own` saves a new secret to. One that can guard a
/// vault saves to its first, and to none where it has none. Any other saves
/// where most of the devices can open it, and all of them to the same one:
/// between equals it is the smaller name.
fn save_to(list: &List, own: HostId) -> Option<Vec<u8>> {
    let devices = devices(list);
    let guards = |device: &SharedDevice| device.guards.clone();
    let here = devices.iter().find(|(host, _)| *host == own);
    if let Some(here) = here.and_then(|(_, device)| guards(device)) {
        return here.vaults.into_iter().next();
    }
    let mut opened_by = BTreeMap::<Vec<u8>, usize>::new();
    for vault in devices.iter().filter_map(|(_, device)| guards(device)) {
        for vault in vault.vaults {
            *opened_by.entry(vault).or_default() += 1;
        }
    }
    let most = opened_by.into_iter().min_by_key(|(_, by)| Reverse(*by));
    most.map(|(vault, _)| vault)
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

impl ProfileRuntime {
    /// Everything about the person's secrets, as it is now.
    fn secrets(&self) -> SubscribeSecretsResponse {
        let is_open_here = self.vaults.is_open_here();
        let open_on = self.vaults.can_be_let_in.lock().unwrap().clone();
        let listed = match self.sandboxed() {
            Some(_) => self.listed_secrets(),
            None => Vec::new(),
        };
        let not_shared = self.is_left_out();
        self.shared().read(|list| {
            let secrets = list.under(SECRET).filter_map(|(id, _, value)| {
                Some(SavedSecret {
                    id: id.parse::<Uuid>().ok()?.as_bytes().to_vec(),
                    secret: Some(SharedSecret::decode(value).ok()?),
                })
            });
            let theirs = devices(list).into_iter().map(|(host, device)| {
                let guards = device.guards.unwrap_or_default();
                SecretDevice {
                    host_id: host.as_bytes().to_vec(),
                    name: device.name,
                    platform: device.platform,
                    can_be_let_in: match host == self.host() {
                        true => is_open_here,
                        false => open_on.contains(&host),
                    },
                    opens_vaults: guards.vaults,
                    person_shows: guards.person_shows,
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
                save_to: save_to(list, self.host()),
                lost: lost.collect(),
                listed,
                not_shared,
            }
        })
    }

    pub(crate) fn follow_secrets(self: &Arc<Self>) -> EventStream<SubscribeSecretsResponse> {
        let changes = (
            self.shared().changes(),
            self.vaults.changes.subscribe(),
            self.subscribe_hosts(),
        );
        let following = (Arc::downgrade(self), changes, None);
        futures_util::stream::unfold(following, async |(runtime, mut changes, mut last)| {
            loop {
                changes.0.borrow_and_update();
                changes.1.borrow_and_update();
                changes.2.borrow_and_update();
                let now = runtime.upgrade()?.secrets();
                if last.as_ref() != Some(&now) {
                    last = Some(now.clone());
                    return Some((Ok(now), (runtime, changes, last)));
                }
                tokio::select! {
                    more = changes.0.changed() => more.ok()?,
                    more = changes.1.changed() => more.ok()?,
                    more = changes.2.changed() => more.ok()?,
                }
            }
        })
        .boxed()
    }

    /// Keeps a secret its client locked, and then lets go of the one it is in
    /// place of. A name is used once: a deleted secret can't come back by it,
    /// and one there is only changes its description.
    pub(crate) fn save_secret(&self, asked: wire::SaveSecretRequest) -> Result<(), wire::Error> {
        let name = secret_name(&asked.secret_id)?;
        let replaced = asked.replaces.as_deref().map(secret_name).transpose()?;
        let secret = asked.secret.unwrap_or_default();
        let about = shared_secret::About::decode(&*secret.about)
            .map_err(|_| invalid("what is said of the secret doesn't read"))?;
        if about.name.trim().is_empty() || secret.locked.is_empty() {
            return Err(invalid("a secret has a name and a key"));
        }
        read_names(std::slice::from_ref(&secret.vault))?;
        let (used, same) = self.shared().read(|list| {
            let held = list.get(&name).and_then(|it| SharedSecret::decode(it).ok());
            // It may be said to be something else, which its lock isn't bound
            // to.
            let same = held.is_some_and(|held| {
                let description = secret.description.clone();
                SharedSecret {
                    description,
                    ..held
                } == secret
            });
            (list.entry(&name).is_some(), same)
        });
        let secret = secret.encode_to_vec();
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
        self.app_guards(guards).map_err(status)?;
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

    fn app_guards(&self, guards: Guards) -> Result<Vec<Vault>, wire::Error> {
        let vaults = read_names(&guards.vaults)?;
        let written = self.describe(|device| {
            device.guards = Some(GuardedVaults {
                vaults: guards.vaults,
                person_shows: guards.person_shows,
            });
        });
        written.map_err(|error| error.to_wire())?;
        Ok(vaults)
    }

    fn app_says(&self, app: Uuid, step: Step) -> Result<(), wire::Error> {
        let ask_of = |id: &[u8]| Uuid::from_slice(id).map_err(|_| invalid("no such ask"));
        match step {
            Step::Guards(guards) => {
                let guards = self.app_guards(guards)?;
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

        // The first only opened the call.
        said.message().await?;
        let handed = said.message().await?.map(|handed| handed.vaults);
        let handed = handed
            .filter(|handed| !handed.is_empty())
            .ok_or_else(|| closed("nothing was handed over"))?;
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

    /// Tells the paired `from` whether this device can be let in, while it is
    /// one of the person's own devices.
    pub(crate) fn tell_can_be_let_in(
        self: &Arc<Self>,
        from: HostId,
    ) -> EventStream<FollowCanBeLetInResponse> {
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
                        let can_be_let_in = me.vaults.is_open_here();
                        if last != Some(can_be_let_in) {
                            last = Some(can_be_let_in);
                            let now = FollowCanBeLetInResponse { can_be_let_in };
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

/// Follows whether `host` can be let in to the end of one stream; whether it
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
    let request = FollowCanBeLetInRequest {};
    let said = client.peer.follow_can_be_let_in(request).await?;
    let mut said = said.into_inner();
    // What it said is so for as long as it can still say otherwise.
    let _linked = Linked(&vaults, host);
    let mut heard = false;
    while let Some(now) = said.message().await? {
        heard = true;
        let mut can = vaults.can_be_let_in.lock().unwrap();
        match now.can_be_let_in {
            true => can.insert(host),
            false => can.remove(&host),
        };
        drop(can);
        vaults.changed();
    }
    Ok(heard)
}

struct Linked<'a>(&'a Vaults, HostId);

impl Drop for Linked<'_> {
    fn drop(&mut self) {
        self.0.can_be_let_in.lock().unwrap().remove(&self.1);
        self.0.changed();
    }
}

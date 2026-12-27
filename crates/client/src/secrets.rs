//! The secrets a person saved for their agents, and letting another of their
//! devices open them.
//!
//! Everything that opens or locks one happens here, in the client, for every
//! app and command alike: the node is given keys already locked, and vaults
//! sealed for the device they are for. How a device guards its vaults is the
//! app's own ([`Guard`]).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use futures_util::StreamExt as _;
use prost::Message as _;
use secret_lock::{Id, Opener};
pub use secret_lock::{Key, Vault, VaultName};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use wire::guard_vaults_request::{self as step, Step};
use wire::guard_vaults_response::Event;
use wire::secret_service_client::SecretServiceClient;
pub use wire::shared_secret::About;
use wire::take_vaults_response::Event as Taking;
use wire::{
    GuardVaultsRequest, SavedSecret, SealedVault, SharedSecret, SubscribeSecretsResponse,
    TakeVaultsRequest,
};

use crate::{Client, Conn, RpcError, stub};

/// Why a guard did not do what it was asked.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum GuardFailed {
    /// Nothing went wrong, so nothing is said of it.
    #[error("the person said no")]
    SaidNo,
    #[error("{0}")]
    Failed(String),
}

/// How this device keeps the vaults it can open.
pub trait Guard: Send + Sync + 'static {
    /// Those it has a copy of that still works. It fails where it can't tell
    /// for now, which is never taken for none: the person's only copy may be
    /// here.
    fn vaults(&self) -> Result<Vec<VaultName>, GuardFailed>;
    /// Opens its copies of `vaults`, having asked the person, once for all of
    /// them where the device can. `why` is what they are asked to allow, as
    /// in "let iPhone use your secrets".
    fn open(
        &self,
        vaults: &[VaultName],
        why: &str,
    ) -> impl Future<Output = Result<Vec<Vault>, GuardFailed>> + Send;
    /// Keeps copies of `vaults`. One it had already goes on working until the
    /// new one is kept.
    fn keep(&self, vaults: Vec<Vault>) -> impl Future<Output = Result<(), GuardFailed>> + Send;
}

/// Why something about a secret was not done.
#[derive(Debug, thiserror::Error)]
pub enum NotDone {
    #[error(transparent)]
    Rpc(#[from] RpcError),
    #[error(transparent)]
    Guard(#[from] GuardFailed),
    #[error(transparent)]
    Lock(#[from] secret_lock::Refused),
    /// The other device left before it was let in.
    #[error("the other device didn't take them")]
    NotTaken,
    /// Nothing here can open the vault this secret is locked to.
    #[error("no key to open that secret is on this device")]
    CannotOpen,
}

impl From<tonic::Status> for NotDone {
    fn from(status: tonic::Status) -> Self {
        Self::Rpc(status.into())
    }
}

/// What a person says of a secret, beside its key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub name: String,
    pub description: String,
    pub websites: Vec<String>,
}

#[derive(Clone)]
pub struct Secrets {
    conn: Conn,
}

fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as i64)
}

fn id_of(bytes: &[u8]) -> Result<Id, NotDone> {
    bytes.try_into().map_err(|_| NotDone::CannotOpen)
}

/// What the node is given to keep `key`, for a client that makes its calls
/// itself: locked to `vault`, and in place of the secret of the id `replaces`
/// where one is given.
pub fn lock(
    vault: VaultName,
    said: Said,
    key: Key,
    replaces: Option<Vec<u8>>,
) -> Result<wire::SaveSecretRequest, NotDone> {
    locked(Uuid::new_v4(), vault, said, &key, now_ms(), replaces)
}

/// A saved secret, with its key.
pub struct Opened {
    pub id: Vec<u8>,
    pub about: About,
    pub key: Key,
    vault: VaultName,
}

impl Opened {
    /// What the node is given to say `said` of it from now on, with the key it
    /// has: locked again, in place of what it was.
    fn say(&self, said: Said) -> Result<wire::SaveSecretRequest, NotDone> {
        let (id, saved_at) = (Uuid::new_v4(), self.about.key_saved_at_ms);
        locked(
            id,
            self.vault,
            said,
            &self.key,
            saved_at,
            Some(self.id.clone()),
        )
    }
}

/// Opens each of `secrets`, in order, having asked the person once with `why`
/// for all of them where the device can. The vaults are let go of before this
/// returns.
pub async fn open(
    guard: &impl Guard,
    secrets: &[&SavedSecret],
    why: &str,
) -> Result<Vec<Opened>, NotDone> {
    let mut vaults = Vec::new();
    for one in secrets {
        let held = one.secret.as_ref().ok_or(NotDone::CannotOpen)?;
        let vault = VaultName::read(&held.vault)?;
        if !vaults.contains(&vault) {
            vaults.push(vault);
        }
    }
    let vaults = guard.open(&vaults, why).await?;
    let open = |one: &&SavedSecret| {
        let held = one.secret.as_ref().ok_or(NotDone::CannotOpen)?;
        let mut its = vaults
            .iter()
            .filter(|vault| vault.name().as_bytes()[..] == held.vault[..]);
        let vault = its.next().ok_or(NotDone::CannotOpen)?;
        Ok(Opened {
            id: one.id.clone(),
            about: About::decode(&*held.about).map_err(|_| NotDone::CannotOpen)?,
            key: vault.open(&id_of(&one.id)?, &held.about, &held.locked)?,
            vault: vault.name(),
        })
    };
    secrets.iter().map(open).collect()
}

fn locked(
    id: Uuid,
    vault: VaultName,
    said: Said,
    key: &Key,
    key_saved_at_ms: i64,
    replaces: Option<Vec<u8>>,
) -> Result<wire::SaveSecretRequest, NotDone> {
    let about = About {
        name: said.name,
        description: said.description,
        websites: said.websites,
        key_saved_at_ms,
    };
    let about = about.encode_to_vec();
    let locked = vault.lock(id.as_bytes(), &about, key)?;
    Ok(wire::SaveSecretRequest {
        secret_id: id.as_bytes().to_vec(),
        secret: Some(SharedSecret {
            vault: vault.as_bytes().to_vec(),
            about,
            locked,
        }),
        replaces,
    })
}

impl Secrets {
    pub(crate) fn new(conn: Conn) -> Secrets {
        Secrets { conn }
    }

    fn stub(&self) -> SecretServiceClient<Conn> {
        stub!(
            SecretServiceClient<Conn>,
            (self.conn.clone(), self.conn.origin())
        )
    }

    /// Every secret and who opens it, whole each time any of it changes.
    pub async fn follow(&self) -> Result<tonic::Streaming<SubscribeSecretsResponse>, RpcError> {
        let request = wire::SubscribeSecretsRequest {};
        Ok(self.stub().subscribe_secrets(request).await?.into_inner())
    }

    pub async fn now(&self) -> Result<SubscribeSecretsResponse, RpcError> {
        let now = self.follow().await?.message().await?;
        now.ok_or_else(|| RpcError::Transport("the answer held nothing".to_owned()))
    }

    /// Locks `key` to `vault` and keeps it. Answers its id.
    pub async fn save(&self, vault: VaultName, said: Said, key: Key) -> Result<Uuid, NotDone> {
        self.keep(vault, said, key, None).await
    }

    /// Puts another in place of `old`: with another key, or, given none, with
    /// the same one, which its vault is opened for, asking with `why`.
    pub async fn change(
        &self,
        guard: &impl Guard,
        old: &SavedSecret,
        said: Said,
        key: Option<Key>,
        why: &str,
    ) -> Result<Uuid, NotDone> {
        let Some(key) = key else {
            let opened = open(guard, &[old], why).await?.pop();
            return self.say(&opened.ok_or(NotDone::CannotOpen)?, said).await;
        };
        let held = old.secret.as_ref().ok_or(NotDone::CannotOpen)?;
        let vault = VaultName::read(&held.vault)?;
        self.keep(vault, said, key, Some(old.id.clone())).await
    }

    /// Says something else of a secret that was opened, which keeps its key.
    pub async fn say(&self, opened: &Opened, said: Said) -> Result<Uuid, NotDone> {
        self.put(opened.say(said)?).await
    }

    async fn keep(
        &self,
        vault: VaultName,
        said: Said,
        key: Key,
        replaces: Option<Vec<u8>>,
    ) -> Result<Uuid, NotDone> {
        self.put(lock(vault, said, key, replaces)?).await
    }

    async fn put(&self, request: wire::SaveSecretRequest) -> Result<Uuid, NotDone> {
        let id = Uuid::from_slice(&request.secret_id).map_err(|_| NotDone::CannotOpen)?;
        self.stub().save_secret(request).await?;
        Ok(id)
    }

    pub async fn delete(&self, id: &[u8]) -> Result<(), RpcError> {
        let secret_id = id.to_vec();
        let request = wire::DeleteSecretRequest { secret_id };
        self.stub().delete_secret(request).await?;
        Ok(())
    }

    /// Says what `guard` guards on this device, `own`, and takes what the
    /// person's other devices hand it, until what this answers is let go of.
    /// Nothing is said where the guard can't tell.
    pub async fn guard<G: Guard>(&self, own: Id, guard: Arc<G>) -> Result<Guarding<G>, NotDone> {
        let (says, said) = mpsc::unbounded_channel();
        let guarding = Guarding {
            secrets: self.clone(),
            guard: guard.clone(),
            says,
            ended: CancellationToken::new(),
        };
        guarding.say_what_it_guards()?;
        let said = steps(said).map(|step| GuardVaultsRequest { step: Some(step) });
        let events = self.stub().guard_vaults(said).await?.into_inner();
        let taking = Takes {
            own,
            guard,
            says: guarding.says.clone(),
            openers: HashMap::new(),
        };
        let ended = guarding.ended.clone();
        tokio::spawn(async move {
            // Ended either way, so that whoever holds it sees it.
            let _ended = ended.clone().drop_guard();
            ended.run_until_cancelled(taking.all(events)).await;
        });
        Ok(guarding)
    }
}

/// This device can be let in to vaults, for as long as this is held.
pub struct Guarding<G> {
    secrets: Secrets,
    guard: Arc<G>,
    says: mpsc::UnboundedSender<Step>,
    ended: CancellationToken,
}

impl<G> Drop for Guarding<G> {
    fn drop(&mut self) {
        self.ended.cancel();
    }
}

fn guards(guard: &impl Guard) -> Result<Step, GuardFailed> {
    let vaults = guard.vaults()?;
    let vaults = vaults.iter().map(|vault| vault.as_bytes().to_vec());
    Ok(Step::Guards(step::Guards {
        vaults: vaults.collect(),
    }))
}

impl<G: Guard> Guarding<G> {
    /// Says what it guards again, after a copy came or stopped working.
    pub fn say_what_it_guards(&self) -> Result<(), GuardFailed> {
        // One that has ended is heard of by `ended`.
        let _ = self.says.send(guards(&*self.guard)?);
        Ok(())
    }

    /// Until the node ends it, as when it restarts: it is begun again then.
    pub async fn ended(&self) {
        self.ended.cancelled().await;
    }

    pub fn has_ended(&self) -> bool {
        self.ended.is_cancelled()
    }

    /// The vault to save a new secret to, made and guarded first where this
    /// device opens none.
    pub async fn vault_to_save_to(&self) -> Result<VaultName, NotDone> {
        if self.guard.vaults()?.is_empty() {
            let made = vec![Vault::new()];
            self.guard.keep(made).await?;
            self.say_what_it_guards()?;
        }
        let guarded = self.guard.vaults()?;
        // Once this has ended the node hears of none, though it goes on
        // saying the rest.
        let told = self
            .ended
            .run_until_cancelled(self.saves_to_one_of(&guarded));
        let gone = || RpcError::Transport("the node went away".to_owned()).into();
        told.await.unwrap_or(Ok(None))?.ok_or_else(gone)
    }

    /// The vault the node says to save to, once it is one of these: it may
    /// not have heard of them yet. None when it stops saying.
    async fn saves_to_one_of(&self, guarded: &[VaultName]) -> Result<Option<VaultName>, NotDone> {
        let mut following = self.secrets.follow().await?;
        while let Some(now) = following.message().await? {
            if let Some(vault) = now.save_to {
                let vault = VaultName::read(&vault)?;
                if guarded.contains(&vault) {
                    return Ok(Some(vault));
                }
            }
        }
        Ok(None)
    }
}

/// Takes what other devices hand this one.
struct Takes<G> {
    own: Id,
    guard: Arc<G>,
    says: mpsc::UnboundedSender<Step>,
    /// What each device asking now is to seal for, and which device that is.
    openers: HashMap<Vec<u8>, (Opener, Vec<u8>)>,
}

impl<G: Guard> Takes<G> {
    async fn all(mut self, mut events: tonic::Streaming<wire::GuardVaultsResponse>) {
        while let Ok(Some(said)) = events.message().await {
            let step = match said.event {
                Some(Event::Asked(asked)) => {
                    let opener = Opener::new();
                    let public_key = opener.public().to_vec();
                    let ask_id = asked.ask_id;
                    self.openers
                        .insert(ask_id.clone(), (opener, asked.from_host_id));
                    Step::Opener(step::Opener { ask_id, public_key })
                }
                Some(Event::HandedOver(handed)) => {
                    let taken = self.take(&handed.ask_id, &handed.vaults).await;
                    let guards = taken.and_then(|()| Ok(guards(&*self.guard)?));
                    guards.unwrap_or(Step::DeclinedAskId(handed.ask_id))
                }
                None => continue,
            };
            if self.says.send(step).is_err() {
                return;
            }
        }
    }

    async fn take(&mut self, ask: &[u8], handed: &[SealedVault]) -> Result<(), NotDone> {
        let (opener, from) = self.openers.remove(ask).ok_or(NotDone::NotTaken)?;
        let from = id_of(&from)?;
        let mut vaults = Vec::new();
        for handed in handed {
            let name = VaultName::read(&handed.vault)?;
            vaults.push(opener.open(name, &from, &self.own, &handed.sealed)?);
        }
        Ok(self.guard.keep(vaults).await?)
    }
}

impl Client {
    /// Lets the person's device `to` open every vault this one, `own`, can,
    /// once the person said yes to `guard`, which asks with `why`. Done when
    /// that device guards them.
    pub async fn let_in(
        &self,
        own: Id,
        to: Id,
        guard: &impl Guard,
        why: &str,
    ) -> Result<(), NotDone> {
        let (says, said) = mpsc::unbounded_channel();
        // It answers this with what to seal them for.
        let _ = says.send(TakeVaultsRequest::default());
        let mut answers = self.host(&to).take_vaults(steps(said)).await?;
        let mut next = async || match answers.message().await? {
            Some(answer) => Ok(answer.event),
            None => Err(NotDone::NotTaken),
        };
        let Some(Taking::Opener(opener)) = next().await? else {
            return Err(NotDone::NotTaken);
        };
        let vaults = guard.vaults()?;
        let opened = guard.open(&vaults, why).await?;
        let seal = |vault: &Vault| {
            Ok(SealedVault {
                vault: vault.name().as_bytes().to_vec(),
                sealed: vault.hand_over(&opener, &own, &to)?,
            })
        };
        let vaults = opened.iter().map(seal).collect::<Result<_, NotDone>>()?;
        drop(opened);
        let _ = says.send(TakeVaultsRequest { vaults });
        match next().await? {
            Some(Taking::Taken(_)) => Ok(()),
            _ => Err(NotDone::NotTaken),
        }
    }
}

/// What is said on `said`, to the end of a call.
fn steps<T: Send + 'static>(
    said: mpsc::UnboundedReceiver<T>,
) -> impl futures_util::Stream<Item = T> + Send + 'static {
    futures_util::stream::unfold(said, async |mut said| Some((said.recv().await?, said)))
}

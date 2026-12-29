//! What sandboxes run on: the accounts a person connects with a key they made
//! there, and forgetting one; and their own computers, which nobody connects.
//!
//! A computer puts itself on the list while sandboxes are on there and takes
//! itself off when they are not. It alone writes that, so however many
//! devices see it come there is one of it, and one nobody has said is this
//! person's has no list of theirs to be on.

use std::convert::Infallible;
use std::fmt;
use std::sync::{Arc, Weak};
use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::future::BoxFuture;
use futures_util::{Stream, StreamExt as _};
use prost::Message as _;
use sandbox_providers::{Boat, Device, E2b, SandboxProvider, Sprites};
use shared_values::List;
use tonic::Status;
use tonic::body::Body;
use tonic::codegen::http;
use tower::ServiceExt as _;
use wire::connect_sandbox_provider_response::Event;
use wire::sandboxes_on_host::Standing as Holds;
use wire::{
    DeviceStanding as Standing, ErrorCode, SandboxProviderKind as Kind, SharedSandboxProvider,
};

use super::devices::standing;
use super::sign_ins::Answers;
use super::{Shared, SharedError};
use crate::HostId;
use crate::grpc::wire_error;
use crate::reach::Unreached;
use crate::runtime::ProfileRuntime;

/// Where each is kept: an account by an id picked as it is connected, a
/// computer by its own.
pub const PROVIDER: &str = "sandbox-provider/";

/// How an account is opened with its key; none for a kind that has none. A
/// test opens pretend ones, and has sandboxes on a computer be idle sooner.
#[derive(Clone)]
pub struct Accounts {
    open: Arc<Open>,
    idle_on_computers: Option<Duration>,
}

type Open = dyn Fn(Kind, &str) -> Option<Arc<dyn SandboxProvider>> + Send + Sync;

impl Accounts {
    pub fn new(
        open: impl Fn(Kind, &str) -> Option<Arc<dyn SandboxProvider>> + Send + Sync + 'static,
    ) -> Self {
        Self {
            open: Arc::new(open),
            idle_on_computers: None,
        }
    }

    pub fn idle_on_computers(self, after: Duration) -> Self {
        Self {
            idle_on_computers: Some(after),
            ..self
        }
    }

    pub fn open(&self, kind: Kind, key: &str) -> Option<Arc<dyn SandboxProvider>> {
        (self.open)(kind, key)
    }
}

impl Default for Accounts {
    fn default() -> Self {
        Self::new(|kind, key| match kind {
            Kind::Boat => Some(Arc::new(Boat::new(key))),
            Kind::Sprites => Some(Arc::new(Sprites::new(key))),
            Kind::E2b => Some(Arc::new(E2b::new(key))),
            Kind::Device | Kind::Unspecified => None,
        })
    }
}

impl fmt::Debug for Accounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Accounts")
    }
}

/// The page a person makes a key on; none for what is not opened with one.
/// boat's narrowest kind of key, "ci", is enough: it deletes only what it
/// made.
pub fn key_page(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Boat => Some("https://boat.dev/dashboard?tab=api-keys"),
        Kind::Sprites => Some("https://fly.io/dashboard/personal/sprites/tokens"),
        Kind::E2b => Some("https://console.e2b.dev/?tab=keys"),
        Kind::Device | Kind::Unspecified => None,
    }
}

/// What sandboxes can run on, by id. A computer its person took off their
/// devices is none, though it still holds what is on it: it is one again once
/// it is theirs again.
pub fn connected(list: &List) -> impl Iterator<Item = (uuid::Uuid, SharedSandboxProvider)> {
    known(list).filter(|(_, held)| {
        if is_disconnected(held) {
            return false;
        }
        let said =
            HostId::from_slice(&held.server_host_id).map(|computer| standing(list, computer));
        !matches!(said, Ok(Some(Standing::Removed | Standing::NotYours)))
    })
}

/// Those, and what else sandboxes ran on that the person may connect again.
fn known(list: &List) -> impl Iterator<Item = (uuid::Uuid, SharedSandboxProvider)> {
    list.under(PROVIDER).filter_map(|(id, _, value)| {
        Some((id.parse().ok()?, SharedSandboxProvider::decode(value).ok()?))
    })
}

/// Its sandboxes are still there, and nothing here opens it.
pub(super) fn is_disconnected(account: &SharedSandboxProvider) -> bool {
    account.kind() != Kind::Device && account.key.is_empty()
}

/// A mark for a person's machines at a provider, as in
/// [`SharedSandboxProvider::mark`].
fn mark() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..6].to_owned()
}

impl ProfileRuntime {
    /// Connects an account of `kind`: says where its person makes a key, then
    /// takes keys until the provider knows one.
    pub(crate) fn connect_account(
        self: &Arc<Self>,
        kind: Kind,
        keys: Answers,
    ) -> Result<impl Stream<Item = Event> + Send + use<>, wire::Error> {
        let page = key_page(kind).ok_or_else(|| {
            wire_error(
                ErrorCode::InvalidArgument,
                "that is not an account opened with a key",
            )
        })?;
        let (accounts, shared) = (self.launch().accounts, self.shared().clone());
        let answers = futures_util::stream::unfold(Some(keys), move |keys| {
            let (accounts, shared) = (accounts.clone(), shared.clone());
            async move {
                let mut keys = keys?;
                let key = keys.next().await?.trim().to_owned();
                match checked(&accounts, &shared, kind, key).await {
                    Ok(id) => Some((Event::SandboxProviderId(id.as_bytes().to_vec()), None)),
                    Err(said) => Some((Event::Refused(said), Some(keys))),
                }
            }
        });
        let page = Event::KeyPage(page.to_owned());
        Ok(futures_util::stream::iter([page]).chain(answers))
    }

    /// Puts this computer on the list by the name it goes by now, or takes it
    /// off, as sandboxes are on here or not.
    pub(crate) fn is_provider(&self, on: bool) {
        let name = format!("{PROVIDER}{}", self.host());
        let written = if on {
            // One with no edge yet has no name either, and is asked again.
            let Some(edge) = self.edge() else { return };
            let label = edge.host_name();
            self.shared().revise(&name, |held| {
                let held = held.and_then(|held| SharedSandboxProvider::decode(held).ok());
                let computer = SharedSandboxProvider {
                    kind: Kind::Device as i32,
                    label,
                    server_host_id: self.host().as_bytes().to_vec(),
                    mark: held.map_or_else(mark, |held| held.mark),
                    ..Default::default()
                };
                computer.encode_to_vec()
            })
        } else if self.shared().read(|list| list.get(&name).is_some()) {
            self.shared().delete(&name)
        } else {
            return;
        };
        if let Err(error) = written {
            tracing::warn!(%error, "the list doesn't say whether sandboxes run here");
        }
    }

    /// The provider behind a connected account; none for a kind this build
    /// cannot use.
    pub fn open_account(
        self: &Arc<Self>,
        account: &SharedSandboxProvider,
    ) -> Option<Arc<dyn SandboxProvider>> {
        if account.kind() == Kind::Device {
            let host = HostId::from_slice(&account.server_host_id).ok()?;
            return Some(self.machines_on(host));
        }
        self.launch().accounts.open(account.kind(), &account.key)
    }

    /// The machines `host` holds, asked for over the link to it, or here
    /// when it is this host.
    fn machines_on(self: &Arc<Self>, host: HostId) -> Arc<dyn SandboxProvider> {
        let said = self.host_entry_of(host).and_then(|entry| entry.sandboxes);
        let most_mib = said
            .as_ref()
            .map_or(0, |said| u64::from(said.most_memory_gb) << 10);
        let held = match said.and_then(|said| said.standing) {
            Some(Holds::Held(held)) => Some(held),
            _ => None,
        };
        let base = held.as_ref().map(|held| held.base.clone());
        let to = ToHost {
            runtime: Arc::downgrade(self),
            host,
        };
        let mut computer = Device::new(to, base.filter(|base| !base.is_empty()));
        if let Some(idle) = self.launch().accounts.idle_on_computers {
            computer.idle = idle;
        }
        if let Some(held) = held {
            computer.sizes = vm_core::sizes(held.memory_gb, most_mib);
        }
        Arc::new(computer)
    }

    /// Forgets the key of the account `id` on every device. What its machines
    /// are known by stays, so that they are its sandboxes again once it is
    /// connected again. The key still works: only its person can end that, at
    /// the provider.
    pub(crate) fn disconnect_account(&self, id: &[u8]) -> Result<(), wire::Error> {
        let held = self.shared().read(|list| {
            connected(list)
                .find(|(known, held)| known.as_bytes() == id && held.kind() != Kind::Device)
        });
        let held = held.ok_or_else(|| wire_error(ErrorCode::NotFound, "no such account"))?;
        let (id, mut account) = held;
        account.key.clear();
        self.shared()
            .set(&format!("{PROVIDER}{id}"), account.encode_to_vec())
            .map_err(|error| error.to_wire())?;
        Ok(())
    }
}

/// Keeps the account `key` opens, or says why it opens none.
async fn checked(
    accounts: &Accounts,
    shared: &Shared,
    kind: Kind,
    key: String,
) -> Result<uuid::Uuid, String> {
    let opened = accounts.open(kind, &key);
    let opened = opened.ok_or("This version of amux cannot use that provider yet.")?;
    let account = opened.check().await.map_err(|error| error.to_string())?;
    let account = SharedSandboxProvider {
        kind: kind as i32,
        key,
        label: account.label,
        ..Default::default()
    };
    keep(shared, account).map_err(|error| error.to_string())
}

/// Keeps an account. One connected already, or before, keeps its id and its
/// mark, which its machines are named by, and takes the new key.
fn keep(shared: &Shared, account: SharedSandboxProvider) -> Result<uuid::Uuid, SharedError> {
    let same = |held: &SharedSandboxProvider| {
        held.kind == account.kind
            && (held.key == account.key
                || (held.label == account.label && !account.label.is_empty()))
    };
    let held = shared.read(|list| known(list).find(|(_, held)| same(held)));
    let (id, mark) = match held {
        Some((id, held)) => (id, held.mark),
        None => (uuid::Uuid::new_v4(), mark()),
    };
    let account = SharedSandboxProvider { mark, ..account };
    shared.set(&format!("{PROVIDER}{id}"), account.encode_to_vec())?;
    Ok(id)
}

/// Calls to a host's services, each on the link there is to it then: links
/// come and go for as long as an account is kept.
#[derive(Clone)]
struct ToHost {
    runtime: Weak<ProfileRuntime>,
    host: HostId,
}

impl ToHost {
    async fn send(self, request: http::Request<Body>) -> Result<http::Response<Body>, Status> {
        let gone = || Status::unavailable("amux is stopping.");
        let runtime = self.runtime.upgrade().ok_or_else(gone)?;
        if self.host == runtime.host() {
            return crate::api::machines_here(&runtime, request).await;
        }
        let channel = runtime.reach(self.host).await.map_err(|why| {
            let said = why.error(&runtime.host_name(self.host)).message;
            match why {
                Unreached::Unreachable => Status::unavailable(said),
                Unreached::Lapsed => Status::failed_precondition(said),
                Unreached::Revoked => Status::unauthenticated(said),
            }
        })?;
        let answer = channel.oneshot(request).await;
        answer.map_err(|error| Status::from_error(Box::new(error)))
    }
}

impl tower::Service<http::Request<Body>> for ToHost {
    type Response = http::Response<Body>;
    type Error = Infallible;
    type Future = BoxFuture<'static, Result<Self::Response, Infallible>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: http::Request<Body>) -> Self::Future {
        let sent = self.clone().send(request);
        Box::pin(async move { Ok(sent.await.unwrap_or_else(Status::into_http)) })
    }
}

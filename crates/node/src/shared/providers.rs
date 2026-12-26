//! The accounts sandboxes run on: connecting one with a key its person made
//! there, and forgetting it.

use std::fmt;
use std::sync::Arc;

use futures_util::{Stream, StreamExt as _};
use prost::Message as _;
use sandbox_providers::SandboxProvider;
use shared_values::List;
use wire::connect_sandbox_provider_response::Event;
use wire::{ErrorCode, SandboxProviderKind as Kind, SharedSandboxProvider};

use super::sign_ins::Answers;
use super::{Shared, SharedError};
use crate::grpc::wire_error;
use crate::runtime::ProfileRuntime;

/// Where each connected account is kept, by an id picked as it is.
pub const PROVIDER: &str = "sandbox-provider/";

/// How an account is opened with its key; none for a kind this build cannot
/// use. A test opens pretend ones.
#[derive(Clone)]
pub struct Accounts(Arc<Open>);

type Open = dyn Fn(Kind, &str) -> Option<Arc<dyn SandboxProvider>> + Send + Sync;

impl Accounts {
    pub fn new(
        open: impl Fn(Kind, &str) -> Option<Arc<dyn SandboxProvider>> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(open))
    }

    pub fn open(&self, kind: Kind, key: &str) -> Option<Arc<dyn SandboxProvider>> {
        (self.0)(kind, key)
    }
}

impl Default for Accounts {
    fn default() -> Self {
        Self::new(|_, _| None)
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
        Kind::Server | Kind::Unspecified => None,
    }
}

/// The accounts connected, by id.
pub fn connected(list: &List) -> impl Iterator<Item = (uuid::Uuid, SharedSandboxProvider)> {
    list.under(PROVIDER).filter_map(|(id, _, value)| {
        Some((id.parse().ok()?, SharedSandboxProvider::decode(value).ok()?))
    })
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
                    Ok(id) => Some((Event::ProviderId(id.as_bytes().to_vec()), None)),
                    Err(said) => Some((Event::Refused(said), Some(keys))),
                }
            }
        });
        let page = Event::KeyPage(page.to_owned());
        Ok(futures_util::stream::iter([page]).chain(answers))
    }

    /// Forgets the account `id` on every device. Its key still works: only
    /// its person can end that, at the provider.
    pub(crate) fn disconnect_account(&self, id: &[u8]) -> Result<(), wire::Error> {
        let known = uuid::Uuid::from_slice(id).ok().filter(|id| {
            self.shared()
                .read(|list| connected(list).any(|(known, _)| known == *id))
        });
        let id = known.ok_or_else(|| wire_error(ErrorCode::NotFound, "no such account"))?;
        self.shared()
            .delete(&format!("{PROVIDER}{id}"))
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
    keep(shared, kind, key, account.label).map_err(|error| error.to_string())
}

/// Keeps an account. One already connected keeps its id and its mark, which
/// its machines are named by, and takes the new key.
fn keep(
    shared: &Shared,
    kind: Kind,
    key: String,
    label: String,
) -> Result<uuid::Uuid, SharedError> {
    let same = |held: &SharedSandboxProvider| {
        held.kind() == kind && (held.key == key || (held.label == label && !label.is_empty()))
    };
    let held = shared.read(|list| connected(list).find(|(_, held)| same(held)));
    let (id, mark) = match held {
        Some((id, held)) => (id, held.mark),
        None => {
            let id = uuid::Uuid::new_v4();
            (id, id.simple().to_string()[..6].to_owned())
        }
    };
    let account = SharedSandboxProvider {
        kind: kind as i32,
        key,
        label,
        server_host_id: Vec::new(),
        mark,
    };
    shared.set(&format!("{PROVIDER}{id}"), account.encode_to_vec())?;
    Ok(id)
}

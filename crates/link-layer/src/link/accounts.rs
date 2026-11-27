//! The accounts a relay serves, each with the links its hosts hold there.

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::{RwLock, mpsc};
use tokio::task::JoinHandle;
use uuid::Uuid;

use super::InboundStream;
use super::relaying::Relaying;
use crate::routing::LinkRegistry;

/// The accounts a relay serves. A link accepted here joins its account's
/// registry once its Hello's token names the account; until then it is in
/// `unclaimed`, which no link is ever registered in.
pub struct Accounts {
    users: RwLock<HashMap<Uuid, RelayUser>>,
    relaying: Arc<Relaying>,
    unclaimed: Arc<LinkRegistry>,
}

impl Accounts {
    /// No accounts yet, on the one core `relaying` every account's links
    /// are paired by.
    pub fn new(relaying: Arc<Relaying>) -> Self {
        Self {
            users: RwLock::new(HashMap::new()),
            unclaimed: Arc::new(LinkRegistry::relayed(
                relaying.clone(),
                relay_core::UserId::default(),
            )),
            relaying,
        }
    }

    /// Where a link is before its token names its account.
    pub fn unclaimed(&self) -> &Arc<LinkRegistry> {
        &self.unclaimed
    }

    /// The registry of `user`'s links, and where a stream one of its hosts
    /// opens to the relay itself goes.
    pub async fn account(&self, user: Uuid) -> (Arc<LinkRegistry>, mpsc::Sender<InboundStream>) {
        let parts =
            |account: &RelayUser| (account.links.clone(), account.incoming_streams_tx.clone());
        if let Some(account) = self.users.read().await.get(&user) {
            return parts(account);
        }
        let mut users = self.users.write().await;
        parts(
            users
                .entry(user)
                .or_insert_with(|| RelayUser::new(self.relaying.clone(), user)),
        )
    }

    /// Every account's links.
    pub async fn all_links(&self) -> Vec<Arc<LinkRegistry>> {
        let users = self.users.read().await;
        users.values().map(|user| user.links.clone()).collect()
    }

    /// The registry of `user`'s links, if any of its hosts ever linked.
    pub async fn links_of(&self, user: Uuid) -> Option<Arc<LinkRegistry>> {
        Some(self.users.read().await.get(&user)?.links.clone())
    }
}

/// One account's side of the relay: the links its hosts hold here and the
/// adjacency they advertise to each other. Accounts never see each other.
struct RelayUser {
    links: Arc<LinkRegistry>,
    incoming_streams_tx: mpsc::Sender<InboundStream>,
    drain: JoinHandle<()>,
}

impl Drop for RelayUser {
    fn drop(&mut self) {
        self.drain.abort();
    }
}

impl RelayUser {
    fn new(relaying: Arc<Relaying>, user_id: Uuid) -> Self {
        let links = Arc::new(LinkRegistry::relayed(
            relaying,
            relay_core::UserId(user_id.into_bytes()),
        ));
        let (incoming_streams_tx, mut incoming) = mpsc::channel(64);
        // A stream addressed to the relay itself has nothing to reach: the
        // relay serves no calls of its own.
        let drain = tokio::spawn(async move { while incoming.recv().await.is_some() {} });
        Self {
            links,
            incoming_streams_tx,
            drain,
        }
    }
}

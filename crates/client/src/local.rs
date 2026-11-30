//! The local services: answered by the node the client is attached to,
//! from its own copy, for its own agents and its copies of other hosts'.

use wire::draft_service_client::DraftServiceClient;
use wire::inventory_service_client::InventoryServiceClient;
use wire::session_service_client::SessionServiceClient;
use wire::{
    Agent, HostEntry, InventoryEvent, Item, ListEntriesResponse, ListItemsResponse, SessionEvent,
};

use crate::{Conn, EventStream, RpcError, held, held_events, stub};

/// The fleet as the node holds it.
#[derive(Clone)]
pub struct Inventory {
    conn: Conn,
}

impl Inventory {
    pub(crate) fn new(conn: Conn) -> Inventory {
        Inventory { conn }
    }

    fn stub(&self) -> InventoryServiceClient<Conn> {
        stub!(
            InventoryServiceClient<Conn>,
            (self.conn.clone(), self.conn.origin())
        )
    }

    /// Every host and agent row the node holds: the current set, CaughtUp,
    /// then changes as they happen.
    pub async fn subscribe(&self) -> Result<EventStream<InventoryEvent>, RpcError> {
        let stream = self
            .stub()
            .subscribe_inventory(wire::SubscribeInventoryRequest {})
            .await?
            .into_inner();
        Ok(held_events(stream, |response| response.event))
    }

    /// An agent by name across the fleet the node holds.
    pub async fn resolve_agent(&self, name: &str) -> Result<Agent, RpcError> {
        let request = wire::ResolveAgentRequest {
            name: name.to_owned(),
        };
        held(self.stub().resolve_agent(request).await?.into_inner().agent)
    }

    /// A host by the name a person uses for it. Its id is what a host
    /// service on it is addressed by ([`crate::Client::host`]).
    pub async fn resolve_host(&self, name: &str) -> Result<HostEntry, RpcError> {
        let request = wire::ResolveHostRequest {
            name: name.to_owned(),
        };
        held(self.stub().resolve_host(request).await?.into_inner().host)
    }
}

/// The conversations the node holds, and the files they reference.
#[derive(Clone)]
pub struct Sessions {
    conn: Conn,
}

impl Sessions {
    pub(crate) fn new(conn: Conn) -> Sessions {
        Sessions { conn }
    }

    fn stub(&self) -> SessionServiceClient<Conn> {
        stub!(
            SessionServiceClient<Conn>,
            (self.conn.clone(), self.conn.origin())
        )
    }

    /// One conversation from the newest `tail` rows: its opening, the rows,
    /// CaughtUp, and what follows.
    pub async fn subscribe(
        &self,
        agent_id: &[u8],
        tail: u32,
    ) -> Result<EventStream<SessionEvent>, RpcError> {
        let request = wire::SubscribeSessionRequest {
            agent_id: agent_id.to_vec(),
            tail,
            ..wire::SubscribeSessionRequest::default()
        };
        let stream = self.stub().subscribe_session(request).await?.into_inner();
        Ok(held_events(stream, |response| response.event))
    }

    /// One conversation from its newest `tail` outline entries: a finished
    /// turn is one `turn` event with the items its fold draws, any other
    /// item its own entry; then CaughtUp and what follows.
    pub async fn subscribe_outline(
        &self,
        agent_id: &[u8],
        tail: u32,
    ) -> Result<EventStream<SessionEvent>, RpcError> {
        let request = wire::SubscribeSessionRequest {
            agent_id: agent_id.to_vec(),
            tail,
            outline: true,
        };
        let stream = self.stub().subscribe_session(request).await?.into_inner();
        Ok(held_events(stream, |response| response.event))
    }

    /// Up to `page_size` outline entries wholly older than `before_order`,
    /// newest first; absent, the newest.
    pub async fn list_entries(
        &self,
        agent_id: &[u8],
        before_order: Option<u64>,
        page_size: u32,
    ) -> Result<ListEntriesResponse, RpcError> {
        let request = wire::ListEntriesRequest {
            agent_id: agent_id.to_vec(),
            before_order,
            page_size,
        };
        Ok(self.stub().list_entries(request).await?.into_inner())
    }

    /// Up to `page_size` of one turn's items above `after_order` (zero,
    /// from its first), oldest first; `done` once its last is in the page.
    pub async fn list_items_of_turn(
        &self,
        agent_id: &[u8],
        turn: u64,
        after_order: u64,
        page_size: u32,
    ) -> Result<ListItemsResponse, RpcError> {
        let request = wire::ListItemsRequest {
            agent_id: agent_id.to_vec(),
            turn,
            after_order,
            page_size,
            ..wire::ListItemsRequest::default()
        };
        Ok(self.stub().list_items(request).await?.into_inner())
    }

    /// Up to `page_size` items older than `before_order`, newest first;
    /// absent, the newest.
    pub async fn list_items(
        &self,
        agent_id: &[u8],
        before_order: Option<u64>,
        page_size: u32,
    ) -> Result<ListItemsResponse, RpcError> {
        let request = wire::ListItemsRequest {
            agent_id: agent_id.to_vec(),
            before_order,
            page_size,
            ..wire::ListItemsRequest::default()
        };
        Ok(self.stub().list_items(request).await?.into_inner())
    }

    pub async fn get_item(&self, agent_id: &[u8], key: &str) -> Result<Item, RpcError> {
        let request = wire::GetItemRequest {
            agent_id: agent_id.to_vec(),
            key: key.to_owned(),
        };
        held(self.stub().get_item(request).await?.into_inner().item)
    }

    /// A file a conversation references, by the hash its reference names.
    /// One the node does not hold yet it fetches from the agent's host.
    pub async fn get_blob(&self, agent_id: &[u8], hash: &[u8]) -> Result<Vec<u8>, RpcError> {
        let request = wire::GetBlobRequest {
            agent_id: agent_id.to_vec(),
            hash: hash.to_vec(),
        };
        Ok(self.stub().get_blob(request).await?.into_inner().bytes)
    }
}

/// What this machine's person has typed into an agent's composer and not
/// sent, kept by the node.
#[derive(Clone)]
pub struct Drafts {
    conn: Conn,
}

impl Drafts {
    pub(crate) fn new(conn: Conn) -> Drafts {
        Drafts { conn }
    }

    fn stub(&self) -> DraftServiceClient<Conn> {
        stub!(
            DraftServiceClient<Conn>,
            (self.conn.clone(), self.conn.origin())
        )
    }

    /// Keeps the draft; an empty one forgets it.
    pub async fn update(
        &self,
        agent_id: &[u8],
        draft: wire::Draft,
    ) -> Result<wire::Draft, RpcError> {
        let request = wire::UpdateDraftRequest {
            agent_id: agent_id.to_vec(),
            draft: Some(draft),
        };
        held(self.stub().update_draft(request).await?.into_inner().draft)
    }

    pub async fn get(&self, agent_id: &[u8]) -> Result<wire::Draft, RpcError> {
        let request = wire::GetDraftRequest {
            agent_id: agent_id.to_vec(),
        };
        held(self.stub().get_draft(request).await?.into_inner().draft)
    }
}

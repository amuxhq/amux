//! Serving: what every client call reads. Fetch and Get read an agent's
//! rows, answered by the profile's core through its driver (whose streams
//! answer Subscribe and SubscribeInventory); ResolveAgent reads the fleet
//! here. None touches an agent process.

use daemon_core::payload::{CallError, PeerRead, Response, Status};
pub use daemon_core::serve::MAX_PAGE;
use link_layer::routing::core_host;
use store::{AgentKey, StoreError};
use wire::{
    Agent, ErrorCode, GetItemRequest, Item, ListEntriesRequest, ListEntriesResponse,
    ListItemsRequest, ListItemsResponse, ListMessagesRequest, ListMessagesResponse,
};

use crate::driver::{Answers, Ask, Delivered};
use crate::runtime::{ProfileRuntime, to_wire};

#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error("no agent with that id")]
    NoAgent,
    #[error("no agent named {0}")]
    NoAgentNamed(String),
    #[error(
        "{name} names more than one agent; pick one with {}",
        .forms.join(" or ")
    )]
    Ambiguous {
        name: String,
        /// A form that picks each candidate: `name@host`, or its id where
        /// its host's name does not tell it apart.
        forms: Vec<String>,
    },
    #[error("the agent holds no item {0}")]
    NoItem(String),
    #[error("the agent has no turn {0}")]
    NoTurn(u64),
    #[error("older history is held by the agent's host, which cannot be reached")]
    OriginUnreachable,
    #[error("the store: {0}")]
    Store(#[from] StoreError),
    #[error("the store: {0}")]
    Failed(String),
    #[error("an agent is at work")]
    Busy,
    #[error("the copy goes further than this host's own record")]
    Behind,
    #[error("the profile is no longer running")]
    Stopped,
}

impl From<crate::runtime::Stopped> for ServeError {
    fn from(_: crate::runtime::Stopped) -> Self {
        ServeError::Stopped
    }
}

impl From<Status> for ServeError {
    /// How a call the core ended without answering failed.
    fn from(status: Status) -> Self {
        match status {
            Status::Ok => ServeError::Stopped,
            Status::Failed(CallError::NoAgent) => ServeError::NoAgent,
            Status::Failed(CallError::NoItem(key)) => ServeError::NoItem(key),
            Status::Failed(CallError::NoTurn(turn)) => ServeError::NoTurn(turn),
            Status::Failed(CallError::Busy) => ServeError::Busy,
            Status::Failed(CallError::Behind) => ServeError::Behind,
            Status::Failed(CallError::OriginUnreachable) => ServeError::OriginUnreachable,
            Status::Failed(CallError::Store(why)) => ServeError::Failed(why),
            Status::Failed(
                error @ (CallError::Registry(_)
                | CallError::NoBlob(_)
                | CallError::Blob(_)
                | CallError::Message(_)
                | CallError::Trust(_)
                | CallError::Pairing(_)
                | CallError::Review(_)),
            ) => ServeError::Failed(format!("{error:?}")),
        }
    }
}

impl ServeError {
    /// The error as the wire carries it: a code and the message.
    pub fn to_wire(&self) -> wire::Error {
        let code = match self {
            Self::NoAgent | Self::NoAgentNamed(_) | Self::NoItem(_) | Self::NoTurn(_) => {
                ErrorCode::NotFound
            }
            Self::Ambiguous { .. } => ErrorCode::FailedPrecondition,
            Self::OriginUnreachable => {
                return wire::Error::because(wire::ErrorReason::HostUnreachable, self.to_string());
            }
            Self::Store(_) | Self::Failed(_) => ErrorCode::Internal,
            Self::Stopped | Self::Busy | Self::Behind => ErrorCode::Unavailable,
        };
        wire::Error::new(code, self.to_string())
    }
}

impl ProfileRuntime {
    /// A page of one turn's items, oldest first. A turn a replica holds as
    /// its outline is asked of the origin, and an origin that cannot be
    /// asked is an error, never the outline.
    pub async fn list_items(
        &self,
        request: &ListItemsRequest,
    ) -> Result<ListItemsResponse, ServeError> {
        let answers = self.driver().call(Ask::ListItems(request.clone()), 1).await;
        fetched(answers).await
    }

    /// A page of older outline entries, newest first. Held entries answer
    /// it; below a replica's block the origin is asked, and an origin that
    /// cannot be asked is an error, never an empty page.
    pub async fn list_entries(
        &self,
        request: &ListEntriesRequest,
    ) -> Result<ListEntriesResponse, ServeError> {
        let answers = self
            .driver()
            .call(Ask::ListEntries(request.clone()), 1)
            .await;
        entries(answers).await
    }

    /// Previews of a few of the person's messages, oldest first. A copy asks
    /// the agent's host for those it does not hold.
    pub async fn list_messages(
        &self,
        request: &ListMessagesRequest,
    ) -> Result<ListMessagesResponse, ServeError> {
        let answers = self
            .driver()
            .call(Ask::ListMessages(request.clone()), 1)
            .await;
        messages(answers).await
    }

    /// Previews of the person's messages to one of this host's own agents,
    /// for the paired host `from`. An agent this host only replicates is
    /// not found.
    pub(crate) async fn peer_list_messages(
        &self,
        from: crate::HostId,
        request: ListMessagesRequest,
    ) -> Result<ListMessagesResponse, ServeError> {
        let request = PeerRead::ListMessages(request);
        let answers = self.driver().peer_call(core_host(from), request, 1).await;
        messages(answers).await
    }

    /// A page of older outline entries of one of this host's own agents,
    /// for the paired host `from`. An agent this host only replicates is
    /// not found.
    pub(crate) async fn peer_list_entries(
        &self,
        from: crate::HostId,
        request: ListEntriesRequest,
    ) -> Result<ListEntriesResponse, ServeError> {
        let request = PeerRead::ListEntries(request);
        let answers = self.driver().peer_call(core_host(from), request, 1).await;
        entries(answers).await
    }

    /// A page of one turn of one of this host's own agents, for the paired
    /// host `from`. An agent this host only
    /// replicates is not found.
    pub(crate) async fn peer_list_items(
        &self,
        from: crate::HostId,
        request: ListItemsRequest,
    ) -> Result<ListItemsResponse, ServeError> {
        let request = PeerRead::ListItems(request);
        let answers = self.driver().peer_call(core_host(from), request, 1).await;
        fetched(answers).await
    }

    /// A device the paired host `from` introduces: what became of it, once
    /// its key is stored.
    pub(crate) async fn introduced(
        &self,
        from: crate::HostId,
        device: wire::PairingIdentity,
    ) -> Result<wire::IntroduceResponse, ServeError> {
        let request = PeerRead::Introduce(device);
        let answers = self.driver().peer_call(core_host(from), request, 1).await;
        match unary(answers).await? {
            Response::Introduced(answer) => Ok(answer),
            _ => Err(ServeError::Stopped),
        }
    }

    /// Whether the agent is one of this host's own, not a replica of
    /// another host's.
    pub(crate) async fn is_own(&self, agent_id: &[u8]) -> Result<bool, ServeError> {
        let agent_id = agent_id.to_vec();
        Ok(self
            .read_rows(move |store| store.agent(&AgentKey::new(store.own_host(), agent_id)))
            .await?
            .is_some())
    }

    /// One item in full.
    pub async fn get_item(&self, request: &GetItemRequest) -> Result<Item, ServeError> {
        let answers = self.driver().call(Ask::GetItem(request.clone()), 1).await;
        item(answers).await
    }

    /// The one agent a reference names, across the fleet the store knows.
    /// A reference is any form amux prints: the agent's id with or without
    /// dashes, the eight-character short id `amux ls` shows (any prefix of
    /// the id at least that long), its name, or, where names on two hosts
    /// meet, `host/name` as `amux ls` has it or `name@host`. Names are unique
    /// on a host; that several hosts are called the same matters only where
    /// each has an agent of that name.
    pub async fn resolve_agent(&self, reference: &str) -> Result<Agent, ServeError> {
        if let Ok(id) = uuid::Uuid::parse_str(reference) {
            return self
                .read_rows(move |store| store.agent_by_id(id.as_bytes()))
                .await?
                .map(|row| to_wire(&row))
                .ok_or_else(|| ServeError::NoAgentNamed(reference.to_owned()));
        }
        // No agent's name has either sign in it.
        let (name, host) = match (reference.split_once('@'), reference.rsplit_once('/')) {
            (Some((name, host)), _) | (None, Some((host, name))) => (name, Some(host)),
            (None, None) => (reference, None),
        };
        let hosts = host.map(|host| self.hosts_named(host));
        let short =
            (hosts.is_none() && is_short_id(reference)).then(|| reference.to_ascii_lowercase());
        let name = name.to_owned();
        let rows = self
            .read_rows(move |store| {
                let mut rows = store.agent_by_name(&name)?;
                if let Some(hosts) = hosts {
                    rows.retain(|row| hosts.contains(&row.agent.host));
                } else if let Some(prefix) = short.filter(|_| rows.is_empty()) {
                    rows = store.agents_by_id_prefix(&prefix)?;
                }
                Ok(rows)
            })
            .await?;
        // One agent may be held twice (its own row and a copy); it is one
        // agent all the same.
        let mut matches: Vec<Agent> = Vec::new();
        for row in &rows {
            if !matches
                .iter()
                .any(|agent| agent.agent_id == row.agent.agent)
            {
                matches.push(to_wire(row));
            }
        }
        match matches.len() {
            0 => Err(ServeError::NoAgentNamed(reference.to_owned())),
            1 => Ok(matches.remove(0)),
            _ => {
                let forms = self.picking_forms(&matches);
                Err(ServeError::Ambiguous {
                    name: reference.to_owned(),
                    forms,
                })
            }
        }
    }

    /// For each of several agents, a reference that picks it alone:
    /// `name@host` when its host's name is its own and no other candidate
    /// shares that host, else its id.
    fn picking_forms(&self, agents: &[Agent]) -> Vec<String> {
        let hosts = self.published_hosts();
        agents
            .iter()
            .map(|agent| {
                let host = hosts
                    .iter()
                    .find(|host| host.host_id() == agent.host_id)
                    .map(|host| host.name())
                    .filter(|name| !name.is_empty());
                let alone_there = agents
                    .iter()
                    .filter(|other| other.host_id == agent.host_id)
                    .count()
                    == 1;
                let named_once =
                    |name: &str| hosts.iter().filter(|host| host.name() == name).count() == 1;
                match host {
                    Some(host) if alone_there && named_once(host) => {
                        format!("{}@{host}", agent.name)
                    }
                    _ => uuid::Uuid::from_slice(&agent.agent_id)
                        .map(|id| id.to_string())
                        .unwrap_or_default(),
                }
            })
            .collect()
    }
}

/// Whether a reference could be a short id: at least the eight hex digits
/// `amux ls` prints, at most a whole id.
fn is_short_id(reference: &str) -> bool {
    (8..=32).contains(&reference.len()) && reference.chars().all(|c| c.is_ascii_hexdigit())
}

async fn fetched(answers: Answers) -> Result<ListItemsResponse, ServeError> {
    match unary(answers).await? {
        Response::Fetched(page) => Ok(page),
        _ => Err(ServeError::Stopped),
    }
}

async fn entries(answers: Answers) -> Result<ListEntriesResponse, ServeError> {
    match unary(answers).await? {
        Response::Entries(page) => Ok(page),
        _ => Err(ServeError::Stopped),
    }
}

async fn messages(answers: Answers) -> Result<ListMessagesResponse, ServeError> {
    match unary(answers).await? {
        Response::Messages(page) => Ok(page),
        _ => Err(ServeError::Stopped),
    }
}

async fn item(answers: Answers) -> Result<Item, ServeError> {
    match unary(answers).await? {
        Response::Item(item) => Ok(item),
        _ => Err(ServeError::Stopped),
    }
}

/// A call the core answers once.
async fn unary(mut answers: Answers) -> Result<Response, ServeError> {
    match answers.next().await {
        Some(Delivered::Answer(response)) => Ok(response),
        Some(Delivered::End(status)) => Err(status.into()),
        None => Err(ServeError::Stopped),
    }
}

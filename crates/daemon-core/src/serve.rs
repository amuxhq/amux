//! Answering client calls: Subscribe, Fetch and Get read an agent's rows;
//! SubscribeInventory reads the fleet. Each opening is store reads in one
//! step, and every change after it is answered by the step that committed
//! it, so a stream reads one cut and then each commit once, in commit
//! order.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use store::{AgentKey, AgentRow, Entry, Marker, PAGE_BYTES, PageEnd};
use wire::{
    Agent, AgentRef, CaughtUp, GetItemRequest, InventoryEvent, Lagged, ListEntriesRequest,
    ListEntriesResponse, ListItemsRequest, ListItemsResponse, ListMessagesRequest,
    ListMessagesResponse, SessionEvent, Snapshot, inventory_event, session_event,
};

use crate::ids::{CallId, JobId};
use crate::io::{Output, ShellWork};
use crate::payload::{CallError, ClientRequest, Opening, Response, Status};
use crate::peers::Asked;
use crate::{Daemon, Pending};

/// The most items one Fetch returns, whatever the limit asked for.
pub const MAX_PAGE: u32 = 500;

/// The most previews one ListMessages answers, the first of those asked
/// for: about what a reader's pointer is near.
pub const MAX_PREVIEWS: usize = 64;

/// Open calls, by id: what each streams, or that it awaits a job; and the
/// agents nothing is told about for now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answers {
    open: BTreeMap<CallId, OpenCall>,
    muted: BTreeSet<Key>,
    /// The highest generation a stream on this host's agents has opened
    /// under.
    opened_under: u64,
    /// Secondary index: `agent -> CallId`s of open `SubscribeSession` streams
    /// so `publish_session`, `agent_removed`, and `watched` are O(watchers).
    #[serde(skip)]
    sessions_by_agent: BTreeMap<Key, Vec<CallId>>,
    /// Secondary index: `CallId`s of open `SubscribeInventory` streams so
    /// `publish_inventory` does not scan session/page calls.
    #[serde(skip)]
    inventories: Vec<CallId>,
}

/// Fixed-size stack bytes for 16-byte UUIDs (zero heap allocation on the hot
/// path), with a `Vec<u8>` fallback for non-UUID test fixtures.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub(crate) enum KeyBytes {
    Uuid([u8; 16]),
    Other(Vec<u8>),
}

impl KeyBytes {
    pub(crate) fn from_slice(bytes: &[u8]) -> Self {
        match <[u8; 16]>::try_from(bytes) {
            Ok(uuid) => KeyBytes::Uuid(uuid),
            Err(_) => KeyBytes::Other(bytes.to_vec()),
        }
    }

    pub(crate) fn as_slice(&self) -> &[u8] {
        match self {
            KeyBytes::Uuid(uuid) => uuid.as_slice(),
            KeyBytes::Other(bytes) => bytes.as_slice(),
        }
    }

    pub(crate) fn to_vec(&self) -> Vec<u8> {
        self.as_slice().to_vec()
    }
}

impl std::ops::Deref for KeyBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl PartialEq<[u8; 16]> for KeyBytes {
    fn eq(&self, other: &[u8; 16]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl PartialEq<[u8]> for KeyBytes {
    fn eq(&self, other: &[u8]) -> bool {
        self.as_slice() == other
    }
}

/// An agent by its host and id, as the checkpoint keeps it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub(crate) struct Key {
    pub(crate) host: KeyBytes,
    pub(crate) agent: KeyBytes,
}

impl From<&AgentKey> for Key {
    fn from(key: &AgentKey) -> Self {
        Key {
            host: KeyBytes::from_slice(&key.host),
            agent: KeyBytes::from_slice(&key.agent),
        }
    }
}

impl Key {
    pub(crate) fn from_ids(host: [u8; 16], agent: [u8; 16]) -> Self {
        Key {
            host: KeyBytes::Uuid(host),
            agent: KeyBytes::Uuid(agent),
        }
    }

    pub(crate) fn agent_key(&self) -> AgentKey {
        AgentKey::new(self.host.to_vec(), self.agent.to_vec())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum OpenCall {
    /// A SubscribeSession stream on one agent.
    Session(Key),
    /// A SubscribeInventory stream, `only` one host's when it names one.
    Inventory { only: Option<Vec<u8>> },
    /// A page (of entries or one turn's items) waiting on the agent's
    /// origin.
    Page,
}

impl Answers {
    /// Rebuilds the in-memory secondary indexes from `open` after restoring
    /// a checkpoint.
    pub(crate) fn rebuild_indexes(&mut self) {
        self.sessions_by_agent.clear();
        self.inventories.clear();
        for (&call, open) in &self.open {
            match open {
                OpenCall::Session(key) => {
                    self.sessions_by_agent
                        .entry(key.clone())
                        .or_default()
                        .push(call);
                }
                OpenCall::Inventory { .. } => self.inventories.push(call),
                OpenCall::Page => {}
            }
        }
    }

    fn muted(&self, agent: &AgentKey) -> bool {
        !self.muted.is_empty() && self.muted.contains(&Key::from(agent))
    }

    /// Nothing about the agent reaches a subscriber until it is unmuted;
    /// its streams stay open.
    pub(crate) fn mute(&mut self, agent: &AgentKey) {
        self.muted.insert(Key::from(agent));
    }

    pub(crate) fn unmute(&mut self, agent: &AgentKey) {
        self.muted.remove(&Key::from(agent));
    }

    pub(crate) fn watched(&self, key: &Key) -> bool {
        self.sessions_by_agent
            .get(key)
            .is_some_and(|calls| !calls.is_empty())
    }

    /// Opens `call` as a stream on `agent`.
    fn watch(&mut self, call: CallId, agent: &AgentKey) {
        self.release(call);
        let key = Key::from(agent);
        self.sessions_by_agent
            .entry(key.clone())
            .or_default()
            .push(call);
        self.open.insert(call, OpenCall::Session(key));
    }

    /// Opens `call` as an inventory stream.
    fn watch_inventory(&mut self, call: CallId, only: Option<Vec<u8>>) {
        self.release(call);
        self.inventories.push(call);
        self.open.insert(call, OpenCall::Inventory { only });
    }

    /// Lets `call` go.
    fn release(&mut self, call: CallId) -> Option<OpenCall> {
        let removed = self.open.remove(&call)?;
        match &removed {
            OpenCall::Session(key) => {
                if let Some(calls) = self.sessions_by_agent.get_mut(key) {
                    calls.retain(|c| *c != call);
                    if calls.is_empty() {
                        self.sessions_by_agent.remove(key);
                    }
                }
            }
            OpenCall::Inventory { .. } => {
                self.inventories.retain(|c| *c != call);
            }
            OpenCall::Page => {}
        }
        Some(removed)
    }
}

impl Daemon {
    pub(crate) fn client_call(
        &mut self,
        call: CallId,
        request: ClientRequest,
        out: &mut Vec<Output>,
    ) {
        let answered = match request {
            ClientRequest::SubscribeSession { agent_id, tail } => {
                self.subscribe_session(call, &agent_id, Opening { tail, cursor: None }, out)
            }
            ClientRequest::ListEntries(request) => self.list_entries(call, &request, out),
            ClientRequest::ListItems(request) => self.list_items(call, &request, out),
            ClientRequest::ListMessages(request) => self.list_messages(call, &request, out),
            ClientRequest::GetItem(request) => self.get_item(call, &request, out),
            ClientRequest::SubscribeInventory => self.subscribe_inventory(call, None, out),
            // The registry answers its calls itself, once each is over.
            ClientRequest::CreateAgent(create) => {
                self.create(call, create, out);
                Ok(())
            }
            ClientRequest::ResumeAgent(resume) => {
                self.resume(call, resume, out);
                Ok(())
            }
            ClientRequest::SetFiling { agent, filing } => {
                self.file(call, agent, filing, out);
                Ok(())
            }
            ClientRequest::MarkSeen { agent, turn } => {
                self.mark_seen(call, agent, turn, out);
                Ok(())
            }
            ClientRequest::TakeBackRequests { agent } => {
                self.take_back_requests(call, agent, out);
                Ok(())
            }
            ClientRequest::KillAgent { agent } => {
                self.kill(call, agent, out);
                Ok(())
            }
            ClientRequest::DeleteAgent { agent, discard } => {
                self.delete(call, agent, discard, out);
                Ok(())
            }
            ClientRequest::RenameAgent { agent, name } => {
                self.rename(call, agent, name, out);
                Ok(())
            }
            ClientRequest::PutBlob {
                request,
                hash,
                bytes,
            } => self.put_blob(call, request, hash, bytes, out),
            ClientRequest::KeepBlob {
                agent_id,
                hash,
                bytes,
            } => self.keep_blob(call, &agent_id, hash, bytes, out),
            ClientRequest::GetBlob(request) => self.get_blob(call, &request, out),
            ClientRequest::Review(write) => self.review_write(call, *write, out),
            ClientRequest::UpdateDraft { agent_id, draft } => {
                self.update_draft(call, agent_id, &draft, out);
                Ok(())
            }
            ClientRequest::GetDraft { agent_id } => {
                self.get_draft(call, &agent_id, out);
                Ok(())
            }
            ClientRequest::ListDrafts => {
                self.list_drafts(call, out);
                Ok(())
            }
            ClientRequest::KeepFolder { path } => {
                self.keep_folder(&path, out);
                out.push(Output::EndCall {
                    call,
                    status: Status::Ok,
                });
                Ok(())
            }
            ClientRequest::RemoveFolder { path } => {
                self.remove_folder(call, &path, out);
                Ok(())
            }
            ClientRequest::ChangeTrust(change) => {
                self.change_trust_call(call, change, out);
                Ok(())
            }
            ClientRequest::SetIgnored { host, ignored } => {
                self.set_ignored(call, host, ignored, out)
            }
            ClientRequest::AwaitChat { chat, first, filed } => self
                .await_chat(call, &chat, first.map(|first| *first), filed, out)
                .map_err(Into::into),
            ClientRequest::Rest => self.rest(call, out),
            ClientRequest::Rouse => {
                self.rouse(call, out);
                Ok(())
            }
            ClientRequest::DevicesSeen => self.devices_seen(call, out),
            ClientRequest::AskToPair { host, addrs } => {
                self.ask_to_pair(call, host, &addrs, out);
                Ok(())
            }
            ClientRequest::Invite {
                secret,
                reusable,
                introduce,
            } => {
                self.invite(call, secret, reusable, introduce, out);
                self.publish_pairing(out);
                Ok(())
            }
            ClientRequest::AnswerAsk { token, press } => {
                let answered = self.answer_ask(call, &token, press, out);
                self.publish_pairing(out);
                answered
            }
            ClientRequest::PairOverSsh { local, peer, over } => {
                self.pair_over_ssh(call, &local, peer, over, out);
                Ok(())
            }
            ClientRequest::SendMessage { envelope } => self.send_message(call, *envelope, out),
            ClientRequest::HeardFromCaller {
                agent,
                caller,
                incarnation,
            } => self.heard_from_caller(call, agent, caller, incarnation, out),
        };
        self.end_unanswered(call, answered, out);
    }

    /// Ends a call that could not be answered, saying why.
    pub(crate) fn end_unanswered(
        &mut self,
        call: CallId,
        answered: Result<(), CallError>,
        out: &mut Vec<Output>,
    ) {
        if let Err(error) = answered {
            self.answers.release(call);
            out.push(Output::EndCall {
                call,
                status: Status::Failed(error),
            });
        }
    }

    /// Opens a Subscribe stream: its Opening, a Reset when a peer's cursor
    /// cannot be continued, its Snapshot, the rows the opening asks for,
    /// the marker that ends the replay, then whatever follows: CaughtUp
    /// with the cursor for this host's own agent, and for a replica that
    /// or Detached as its source stands, or nothing yet while its source
    /// is still taking the origin's replay. A replica's source is opened
    /// for it if none is.
    pub(crate) fn subscribe_session(
        &mut self,
        call: CallId,
        agent_id: &[u8],
        from: Opening,
        out: &mut Vec<Output>,
    ) -> Result<(), CallError> {
        let row = self
            .store
            .agent_by_id(agent_id)?
            .ok_or(CallError::NoAgent)?;
        let own = row.agent.host == self.store.own_host();
        let followed = !own && self.follow_replica(&row.agent, out);
        let store = &self.store;
        // The origin generation the rows belong to: this run's for an
        // agent of this host, and what the replica's source last caught
        // up under for a replica (0 until one has).
        let generation = if own {
            self.options.generation
        } else {
            row.source_generation
        };
        let agent = &row.agent;
        // A copy of what this host has not written: a machine put back to an
        // older disk, which nothing else shows it. It would mint those
        // revisions again for other content.
        if own
            && let Some(cursor) = from.cursor
            && cursor.generation == generation
            && cursor.revision >= row.next_revision
        {
            tracing::warn!(
                agent = %crate::hex(&agent.agent),
                copied = cursor.revision,
                next = row.next_revision,
                "a copy of this agent goes further than its host's own record"
            );
            out.push(Output::Shell(ShellWork::Behind { generation }));
            return Err(CallError::Behind);
        }
        // What was revised since a cursor, when this origin still runs the
        // generation it was taken under and that weighs no more than a
        // tail may: the copy then keeps the block it holds. A cursor of
        // another generation names revisions this origin may have minted
        // again for different content, and is answered as one too far
        // behind is.
        let delta = match from.cursor {
            Some(cursor) if cursor.generation == generation => {
                store.after(agent, cursor.revision, PAGE_BYTES)?
            }
            _ => None,
        };
        let (reset, rows, cut) = match delta {
            Some(delta) => (false, entry_events(delta), store.cut(agent, 0, 0)?),
            // A tail never exceeds what a replica keeps. One that answers
            // a cursor replaces what the copy holds, and says so.
            None => {
                let tail = from.tail.min(self.settings.tail_entries);
                let mut cut = store.cut(agent, tail, PAGE_BYTES)?;
                let held = std::mem::take(&mut cut.held);
                (from.cursor.is_some(), entry_events(held), cut)
            }
        };
        let mut answer = |of| {
            out.push(Output::Answer {
                call,
                response: Response::Session(Arc::new(event(of))),
            })
        };
        answer(session_event::Of::Opening(wire::Opening { generation }));
        if own {
            self.touched.opened_under = Some((generation, self.answers.opened_under));
            self.answers.opened_under = self.answers.opened_under.max(generation);
        }
        if reset {
            answer(session_event::Of::Reset(wire::Reset { generation }));
        }
        let snapshot = cut.snapshot.unwrap_or_else(|| Snapshot {
            // Nothing emitted yet: the kind tag and an empty body.
            kind: row.kind,
            status: Some(Box::new(wire::AgentStatus {
                phase: wire::Phase::Starting as i32,
                ..wire::AgentStatus::default()
            })),
            ..Snapshot::default()
        });
        answer(session_event::Of::Snapshot(snapshot));
        if let Some(orders) = cut.marks {
            answer(session_event::Of::Marks(wire::Marks { orders }));
        }
        for of in rows {
            answer(of);
        }
        // The replay ends with where it stands. This host's own agent's is
        // complete as it is read: what the agent writes next comes live. A
        // replica's is complete once its source has the origin's replay,
        // which is said then if not now.
        let marker = match cut.marker {
            _ if own => Some(Marker::CaughtUp),
            // A replica nobody follows is served as it stands, stale and
            // honestly: its host is away, or no source has reached it yet.
            None if !followed => Some(Marker::Detached),
            marker => marker,
        };
        match marker {
            Some(Marker::CaughtUp) => {
                let revision = if own {
                    row.next_revision.saturating_sub(1)
                } else {
                    row.source_cursor
                };
                answer(session_event::Of::CaughtUp(CaughtUp { revision }));
            }
            Some(Marker::Detached) => answer(session_event::Of::Detached(wire::Detached {})),
            None => {}
        }
        self.answers.watch(call, &row.agent);
        Ok(())
    }

    /// Opens a SubscribeInventory stream: the host set and every agent row
    /// the store holds, CaughtUp, then every change.
    pub(crate) fn subscribe_inventory(
        &mut self,
        call: CallId,
        only: Option<Vec<u8>>,
        out: &mut Vec<Output>,
    ) -> Result<(), CallError> {
        // What moved earlier in this step reaches the streams already open
        // first, so the opening lists the set as it stands.
        self.touched.host_set = true;
        self.publish_host_set(out);
        let hosts = self.host_set().to_vec();
        let rows = self.store.agents()?;
        let carried = |host: &[u8]| only.as_deref().is_none_or(|only| only == host);
        let mut answer = |of| {
            out.push(Output::Answer {
                call,
                response: Response::Inventory(Arc::new(inventory(of))),
            })
        };
        for host in hosts.into_iter().filter(|host| carried(host.host_id())) {
            answer(inventory_event::Of::Host(host));
        }
        for row in rows.iter().filter(|row| carried(&row.agent.host)) {
            answer(inventory_event::Of::Agent(to_wire(row)));
        }
        answer(inventory_event::Of::CaughtUp(CaughtUp::default()));
        self.answers.watch_inventory(call, only);
        Ok(())
    }

    /// One turn's items, oldest first: what opening a turn, or the running
    /// turn's earlier work, reads. Own rows and a turn a copy holds whole
    /// answer from the store; a turn a copy holds as its outline (the
    /// running one too, when the copy opened on it after it began), or
    /// does not hold, is asked of its origin, and its answer kept, which an
    /// origin out of reach fails rather than answering with the outline.
    pub(crate) fn list_items(
        &mut self,
        call: CallId,
        request: &ListItemsRequest,
        out: &mut Vec<Output>,
    ) -> Result<(), CallError> {
        let limit = request.page_size.min(MAX_PAGE);
        let row = self
            .store
            .agent_by_id(&request.agent_id)?
            .ok_or(CallError::NoAgent)?;
        let own = row.agent.host == self.store.own_host();
        let whole = self.store.turn_whole(&row.agent, request.turn)? == Some(true);
        if own || whole {
            let page = self
                .store
                .turn_items(
                    &row.agent,
                    request.turn,
                    request.after_order,
                    limit,
                    PAGE_BYTES,
                )?
                .ok_or(CallError::NoTurn(request.turn))?;
            answered(
                call,
                Response::Fetched(ListItemsResponse {
                    items: page.items,
                    done: page.done,
                }),
                out,
            );
            return Ok(());
        }
        let finished = self
            .store
            .turn(&row.agent, request.turn)?
            .is_some_and(|held| held.ended_at_ms.is_some());
        let asked = Asked::TurnItems {
            turn: request.turn,
            after_order: request.after_order,
            page_size: limit,
            finished,
        };
        match self.ask_page(call, &row.agent, asked, limit, out) {
            Ok(()) => {
                self.answers.open.insert(call, OpenCall::Page);
                Ok(())
            }
            Err(_) => Err(CallError::OriginUnreachable),
        }
    }

    /// A page of older outline entries, newest first. Held entries answer
    /// it; below a replica's block the history is at the origin, which is
    /// asked and whose answer extends the block where it joins it. An
    /// origin that cannot be asked is an error, never an empty page.
    pub(crate) fn list_entries(
        &mut self,
        call: CallId,
        request: &ListEntriesRequest,
        out: &mut Vec<Output>,
    ) -> Result<(), CallError> {
        let limit = request.page_size.min(MAX_PAGE);
        let row = self
            .store
            .agent_by_id(&request.agent_id)?
            .ok_or(CallError::NoAgent)?;
        let page = self
            .store
            .entries(&row.agent, request.before_order, limit, PAGE_BYTES)?;
        let own = row.agent.host == self.store.own_host();
        let held: Vec<wire::Entry> = page.entries.into_iter().map(Entry::into_wire).collect();
        if own || page.end != PageEnd::Boundary || held.len() >= limit as usize {
            answered(
                call,
                Response::Entries(ListEntriesResponse {
                    entries: held,
                    exhausted: page.end == PageEnd::Exhausted,
                }),
                out,
            );
            return Ok(());
        }
        let before_order = match (row.complete_from_order, request.before_order) {
            (Some(floor), Some(before)) => Some(floor.min(before)),
            (Some(floor), None) => Some(floor),
            (None, before) => before,
        };
        let rest = limit - held.len() as u32;
        match self.ask_page(
            call,
            &row.agent,
            Asked::Entries { before_order, held },
            rest,
            out,
        ) {
            Ok(()) => {
                self.answers.open.insert(call, OpenCall::Page);
            }
            Err(asked) => crate::sources::answer_page(call, asked, None, out),
        }
        Ok(())
    }

    /// Previews of a few of the person's messages, oldest first. A copy asks
    /// its origin for the ones it does not hold, and while that host is away
    /// answers with what it has, if anything.
    pub(crate) fn list_messages(
        &mut self,
        call: CallId,
        request: &ListMessagesRequest,
        out: &mut Vec<Output>,
    ) -> Result<(), CallError> {
        let row = self
            .store
            .agent_by_id(&request.agent_id)?
            .ok_or(CallError::NoAgent)?;
        let asked = request.orders.iter().copied().take(MAX_PREVIEWS);
        let mut missing: BTreeSet<u64> = asked.collect();
        let orders: Vec<u64> = missing.iter().copied().collect();
        let held = self.store.message_previews(&row.agent, &orders)?;
        for message in &held {
            missing.remove(&message.order);
        }
        if missing.is_empty() || row.agent.host == self.store.own_host() {
            let messages = ListMessagesResponse { messages: held };
            answered(call, Response::Messages(messages), out);
            return Ok(());
        }
        let orders: Vec<u64> = missing.into_iter().collect();
        let limit = orders.len() as u32;
        match self.ask_page(
            call,
            &row.agent,
            Asked::Messages { orders, held },
            limit,
            out,
        ) {
            Ok(()) => {
                self.answers.open.insert(call, OpenCall::Page);
            }
            Err(asked) => crate::sources::answer_page(call, asked, None, out),
        }
        Ok(())
    }

    /// One item in full.
    pub(crate) fn get_item(
        &mut self,
        call: CallId,
        request: &GetItemRequest,
        out: &mut Vec<Output>,
    ) -> Result<(), CallError> {
        let row = self
            .store
            .agent_by_id(&request.agent_id)?
            .ok_or(CallError::NoAgent)?;
        let item = self
            .store
            .get(&row.agent, &request.key)?
            .ok_or_else(|| CallError::NoItem(request.key.clone()))?;
        answered(call, Response::Item(item), out);
        Ok(())
    }

    /// The call's stream fell more than its queue behind. Saying so in
    /// band lets the reader resubscribe at once for a fresh opening, where
    /// a bare close would read as the far side going away; what it missed
    /// is in the store.
    pub(crate) fn lagged(&mut self, call: CallId, out: &mut Vec<Output>) {
        let response = match self.answers.open.get(&call) {
            Some(OpenCall::Session(_)) => {
                Response::Session(Arc::new(event(session_event::Of::Lagged(Lagged {}))))
            }
            Some(OpenCall::Inventory { .. }) => {
                Response::Inventory(Arc::new(inventory(inventory_event::Of::Lagged(Lagged {}))))
            }
            Some(OpenCall::Page) | None => return,
        };
        self.answers.release(call);
        answered(call, response, out);
    }

    /// This host's generation went up as it ran. Every stream open under the
    /// old one is ended as one that lagged is: its reader asks again, and a
    /// copy learns there that it starts over.
    pub(crate) fn generation_raised(&mut self, generation: u64, out: &mut Vec<Output>) {
        self.options.generation = generation;
        let own = self.store.own_host();
        let open: Vec<CallId> = self
            .answers
            .open
            .iter()
            .filter(|(_, open)| match open {
                OpenCall::Session(key) => key.host == *own,
                OpenCall::Inventory { only } => only.as_deref() == Some(own),
                OpenCall::Page => false,
            })
            .map(|(call, _)| *call)
            .collect();
        for call in open {
            self.lagged(call, out);
        }
        self.touched.host_set = true;
    }

    /// Lets `call` go; whether it was still open.
    pub(crate) fn release_call(&mut self, call: CallId) -> bool {
        self.answers.release(call).is_some()
    }

    /// The caller dropped the call or its stream.
    pub(crate) fn cancelled(&mut self, call: CallId) {
        self.answers.release(call);
    }

    /// Tells every stream on `agent` of one committed event, unless the
    /// agent is muted.
    pub(crate) fn publish_session(
        &mut self,
        agent: &AgentKey,
        event: Arc<SessionEvent>,
        out: &mut Vec<Output>,
    ) {
        if self.answers.muted(agent) {
            return;
        }
        if agent.host == self.store.own_host()
            && let Some(revision) = revision(&event)
        {
            self.touched.answered(agent, revision);
        }
        let key = Key::from(agent);
        if let Some(calls) = self.answers.sessions_by_agent.get(&key) {
            for &call in calls {
                out.push(Output::Answer {
                    call,
                    response: Response::Session(event.clone()),
                });
            }
        }
    }

    /// Tells every inventory stream that carries it of one change.
    pub(crate) fn publish_inventory(&self, event: Arc<InventoryEvent>, out: &mut Vec<Output>) {
        for &call in &self.answers.inventories {
            if let Some(OpenCall::Inventory { only }) = self.answers.open.get(&call)
                && carries(only.as_deref(), &event)
            {
                out.push(Output::Answer {
                    call,
                    response: Response::Inventory(event.clone()),
                });
            }
        }
    }

    /// The agent is gone: its streams end, and every inventory stream that
    /// carries it hears `removed`, which says why.
    pub(crate) fn agent_removed(
        &mut self,
        agent: &AgentKey,
        removed: Arc<InventoryEvent>,
        out: &mut Vec<Output>,
    ) {
        let key = Key::from(agent);
        let streams = self
            .answers
            .sessions_by_agent
            .remove(&key)
            .unwrap_or_default();
        for call in streams {
            self.answers.open.remove(&call);
            out.push(Output::EndCall {
                call,
                status: Status::Ok,
            });
        }
        self.publish_inventory(removed, out);
    }

    /// Tells inventory streams what the agent's row now says, unless the
    /// agent is muted.
    pub(crate) fn publish_row(
        &self,
        agent: &AgentKey,
        out: &mut Vec<Output>,
    ) -> Result<(), store::StoreError> {
        if self.answers.muted(agent) {
            return Ok(());
        }
        if let Some(row) = self.store.agent(agent)? {
            let event = inventory(inventory_event::Of::Agent(to_wire(&row)));
            self.publish_inventory(Arc::new(event), out);
        }
        Ok(())
    }
}

/// An outline's entries as a stream carries them: an item as itself, a
/// turn as its event, a finished one with the items it draws folded.
fn entry_events(entries: Vec<Entry>) -> Vec<session_event::Of> {
    entries
        .into_iter()
        .map(|entry| match entry {
            Entry::Item(item) => session_event::Of::Item(item),
            Entry::Turn(entry) => session_event::Of::Turn(entry.into_wire()),
        })
        .collect()
}

/// The revision of the agent's history an event carries, if it carries one.
fn revision(event: &SessionEvent) -> Option<u64> {
    match event.of.as_ref()? {
        session_event::Of::Item(item) => Some(item.revision),
        session_event::Of::Append(append) => Some(append.revision),
        session_event::Of::Snapshot(snapshot) => Some(snapshot.revision),
        session_event::Of::Turn(entry) => entry.turn.as_ref().map(|turn| turn.revision),
        session_event::Of::CaughtUp(caught_up) => Some(caught_up.revision),
        _ => None,
    }
}

/// Whether an inventory stream that carries `only` one host's changes, or
/// every host's, carries `event`.
fn carries(only: Option<&[u8]>, event: &InventoryEvent) -> bool {
    let Some(only) = only else {
        return true;
    };
    match &event.of {
        Some(inventory_event::Of::Host(host)) => host.host_id() == only,
        Some(inventory_event::Of::HostRemoved(removed)) => removed.host_id == only,
        Some(inventory_event::Of::Agent(agent)) => agent.host_id == only,
        Some(inventory_event::Of::AgentRemoved(removed)) => removed.host_id == only,
        Some(inventory_event::Of::CaughtUp(_) | inventory_event::Of::Lagged(_)) | None => true,
    }
}

impl Pending {
    pub(crate) fn mint(&mut self) -> JobId {
        self.next_job += 1;
        JobId(self.next_job)
    }
}

/// One answer and the call's end.
pub(crate) fn answered(call: CallId, response: Response, out: &mut Vec<Output>) {
    out.push(Output::Answer { call, response });
    out.push(Output::EndCall {
        call,
        status: Status::Ok,
    });
}

pub(crate) fn event(of: session_event::Of) -> SessionEvent {
    SessionEvent { of: Some(of) }
}

pub(crate) fn inventory(of: inventory_event::Of) -> InventoryEvent {
    InventoryEvent { of: Some(of) }
}

/// An agent's row as the inventory carries it.
pub fn to_wire(row: &AgentRow) -> Agent {
    let mut status = row.status.clone();
    status.title.clone_from(&row.title);
    // Before its first snapshot an agent has been starting since it was
    // created.
    if status.phase_since_ms == 0 {
        status.phase_since_ms = row.created_at_ms;
    }
    Agent {
        agent_id: row.agent.agent.clone(),
        host_id: row.agent.host.clone(),
        kind: row.kind,
        provider: row.provider.clone(),
        name: row.name.clone(),
        folder: row.folder.clone(),
        parent: row.parent.as_ref().map(|parent| AgentRef {
            host_id: parent.host.clone(),
            agent_id: parent.agent.clone(),
        }),
        created_at_ms: row.created_at_ms,
        lifecycle: row.lifecycle,
        exit: Some(row.exit()).filter(|exit| *exit != wire::IncarnationEnd::default()),
        incarnation: row.incarnation,
        descendants: row.descendants,
        filing: row.filing,
        filed_at_ms: row.filed_at_ms,
        native: row.native.clone(),
        status: Some(Box::new(status)),
        // Whole and undecoded: an own row's as this host's experiments
        // wrote it, a replica's as its origin sent it.
        experimental: row.experimental.clone(),
        review: row.review.clone(),
        approvals: row.approvals.clone(),
        worktree: row.worktree.clone(),
        parent_incarnation: row.parent_incarnation,
        started_by: row.started_by.as_ref().map(|agent| AgentRef {
            host_id: agent.host.clone(),
            agent_id: agent.agent.clone(),
        }),
        unseen_turn: row.unseen_turn,
        unseen_failed: row.unseen_failed,
        // A copy mints no revisions, so its row says zero.
        ended_at_revision: if row.lifecycle == wire::Lifecycle::Exited as i32 {
            row.next_revision.saturating_sub(1)
        } else {
            0
        },
    }
}

#[cfg(test)]
mod tests {
    use store::{AgentKey, Sqlite};

    use super::*;
    use crate::{Input, StartOptions};

    const OWN: &[u8; 16] = b"own-host-0000000";
    const OTHER: &[u8; 16] = b"far-host-0000000";

    fn daemon() -> Daemon {
        let mut store = Sqlite::open_in_memory(*OWN).expect("a store opens");
        let row = AgentRow::new(
            AgentKey::new(*OWN, *b"agent-0000000000"),
            wire::Kind::Codex,
            "/src",
        );
        store.put_agent(&row).expect("the store takes its agent");
        Daemon::new(
            store,
            StartOptions {
                generation: 7,
                budget: crate::StepBudget::UNLIMITED,
                ..StartOptions::default()
            },
        )
    }

    fn call(daemon: &mut Daemon, call: u64, request: ClientRequest) -> Vec<Output> {
        let mut out = Vec::new();
        daemon.step(
            Input::ClientCall {
                call: CallId(call),
                request,
            },
            &mut out,
        );
        out
    }

    fn step(daemon: &mut Daemon, input: Input) -> Vec<Output> {
        let mut out = Vec::new();
        daemon.step(input, &mut out);
        out
    }

    fn subscribe_session(agent_id: &[u8]) -> ClientRequest {
        ClientRequest::SubscribeSession {
            agent_id: agent_id.to_vec(),
            tail: 10,
        }
    }

    /// A machine put back to an older disk goes on as if nothing had
    /// happened. The copy that went further shows it: the copy is refused,
    /// the host raises its generation, and every copy then starts over.
    #[test]
    fn a_copy_ahead_of_its_host_has_the_host_raise_its_generation() {
        let mut daemon = daemon();
        let follow = |id: u64, revision| Input::PeerCall {
            from: crate::HostId(*OTHER),
            call: CallId(id),
            request: crate::payload::PeerRead::FollowSession(wire::FollowSessionRequest {
                agent_id: b"agent-0000000000".to_vec(),
                tail: 10,
                cursor: Some(wire::Cursor {
                    generation: 7,
                    revision,
                }),
            }),
        };
        let answers = |out: &[Output]| {
            out.iter()
                .filter_map(|output| match output {
                    Output::Answer {
                        response: Response::Session(event),
                        ..
                    } => event.of.clone(),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let level = step(&mut daemon, follow(1, 0));
        assert!(!answers(&level).is_empty(), "{level:?}");
        let ahead = step(&mut daemon, follow(2, 9));
        assert_eq!(
            ahead,
            vec![
                Output::Shell(ShellWork::Behind { generation: 7 }),
                Output::EndCall {
                    call: CallId(2),
                    status: Status::Failed(CallError::Behind),
                }
            ]
        );
        let raised = step(&mut daemon, Input::Generation(8));
        assert_eq!(
            answers(&raised),
            vec![session_event::Of::Lagged(Lagged {})],
            "the copy that was level asks again"
        );
        let again = answers(&step(&mut daemon, follow(3, 9)));
        assert!(
            again.contains(&session_event::Of::Reset(wire::Reset { generation: 8 })),
            "{again:?}"
        );
    }

    #[test]
    fn a_call_on_an_unknown_agent_ends_refused_without_an_answer() {
        let mut daemon = daemon();
        let get = ClientRequest::GetItem(GetItemRequest {
            agent_id: b"nobody-000000000".to_vec(),
            key: "k".into(),
        });
        assert_eq!(
            call(&mut daemon, 1, get),
            vec![Output::EndCall {
                call: CallId(1),
                status: Status::Failed(CallError::NoAgent),
            }]
        );
        assert_eq!(
            call(&mut daemon, 2, subscribe_session(b"nobody-000000000")),
            vec![Output::EndCall {
                call: CallId(2),
                status: Status::Failed(CallError::NoAgent),
            }]
        );
        assert_eq!(daemon.answers, Answers::default());
    }

    #[test]
    fn an_inventory_opening_carries_only_the_named_host_and_a_cancel_releases_it() {
        let mut daemon = daemon();
        // This host's entry as the core lists it, named as the driver says.
        let own = |name: &str| wire::HostEntry {
            host: Some(wire::Host {
                host_id: OWN.to_vec(),
                name: name.to_owned(),
                ..Default::default()
            }),
            generation: 7,
            standing: Some(wire::host_entry::Standing::Trusted(wire::Trusted {
                reach: Some(wire::trusted::Reach::Here(wire::Here {})),
                current: true,
                yours: Some(true),
                ..Default::default()
            })),
            ..Default::default()
        };
        let answers = |out: Vec<Output>| -> Vec<Output> {
            out.into_iter()
                .filter(|output| matches!(output, Output::Answer { .. }))
                .collect()
        };
        // A paired host's inventory carries this host's entry and agents.
        let out = step(
            &mut daemon,
            Input::PeerCall {
                from: crate::HostId(*OTHER),
                call: CallId(3),
                request: crate::payload::PeerRead::FollowAgents,
            },
        );
        let inventory_answer = |of| Output::Answer {
            call: CallId(3),
            response: Response::Inventory(Arc::new(inventory(of))),
        };
        let row = daemon
            .store
            .agent_by_id(b"agent-0000000000")
            .unwrap()
            .unwrap();
        assert_eq!(
            answers(out),
            vec![
                inventory_answer(inventory_event::Of::Host(own(""))),
                inventory_answer(inventory_event::Of::Agent(to_wire(&row))),
                inventory_answer(inventory_event::Of::CaughtUp(CaughtUp::default())),
            ]
        );
        let elsewhere = crate::host_set::Candidate {
            host: crate::HostId(*OTHER),
            name: "box".into(),
            addrs: Vec::new(),
            platform: wire::Platform::Unspecified,
        };
        assert_eq!(
            answers(step(
                &mut daemon,
                Input::Candidates {
                    found: vec![elsewhere]
                }
            )),
            Vec::new(),
            "another host's change is not carried"
        );
        assert_eq!(
            answers(step(
                &mut daemon,
                Input::OwnHost(Box::new(wire::HostEntry {
                    host: Some(wire::Host {
                        name: "desk".into(),
                        ..Default::default()
                    }),
                    ..wire::HostEntry::default()
                }))
            )),
            vec![inventory_answer(inventory_event::Of::Host(own("desk")))]
        );
        assert_eq!(
            step(&mut daemon, Input::CallCancelled { call: CallId(3) }),
            Vec::new()
        );
        assert_eq!(
            step(&mut daemon, Input::AnswerLagged { call: CallId(3) }),
            Vec::new(),
            "a cancelled stream is answered no more"
        );
        assert_eq!(daemon.answers, Answers::default());
    }

    #[test]
    fn a_muted_agent_is_told_nothing_until_unmuted_and_its_removal_ends_its_streams() {
        let mut daemon = daemon();
        let agent = AgentKey::new(*OWN, *b"agent-0000000000");
        call(&mut daemon, 1, subscribe_session(b"agent-0000000000"));
        call(&mut daemon, 2, subscribe_session(b"agent-0000000000"));
        let detached = Arc::new(event(session_event::Of::Detached(wire::Detached {})));
        daemon.answers.mute(&agent);
        assert_eq!(
            step(
                &mut daemon,
                Input::ShellSession {
                    agent: agent.clone(),
                    event: detached.clone(),
                }
            ),
            Vec::new()
        );
        daemon.answers.unmute(&agent);
        assert_eq!(
            step(
                &mut daemon,
                Input::ShellSession {
                    agent: agent.clone(),
                    event: detached.clone(),
                }
            ),
            vec![
                Output::Answer {
                    call: CallId(1),
                    response: Response::Session(detached.clone()),
                },
                Output::Answer {
                    call: CallId(2),
                    response: Response::Session(detached),
                },
            ]
        );

        let mut removed = Vec::new();
        daemon.removed_for_good(&agent, &mut removed);
        assert_eq!(
            removed,
            vec![
                Output::EndCall {
                    call: CallId(1),
                    status: Status::Ok,
                },
                Output::EndCall {
                    call: CallId(2),
                    status: Status::Ok,
                },
                Output::CloseJournalReader {
                    agent: crate::AgentId::from_slice(&agent.agent).unwrap(),
                },
            ]
        );
        assert_eq!(daemon.answers.open, BTreeMap::new(), "no stream is left");
        assert_eq!(daemon.answers.muted, BTreeSet::new(), "and no mute");
    }
}

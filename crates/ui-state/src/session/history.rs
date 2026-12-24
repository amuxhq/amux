//! A session and its messages as a dump carries them: wire values a replay
//! reads back into the same state and the same messages. The rows travel as
//! the wire's items, with their orders and revisions; every index over them
//! is rebuilt on the way back, so a window caught broken reads back broken.

use std::collections::BTreeMap;

use wire::Rejected;
use wire::dump::{
    ClientBlob, ClientBlobState, ClientCatalogue, ClientConnection, ClientEntries, ClientInput,
    ClientInputState, ClientSent, ClientSession, ClientSessionMsg, ClientTranscript, ClientTurn,
    ClientTurnAsked, ClientTurnItems, ClientTurnUnread, ClientUnread, client_sent,
    client_session_msg,
};

use super::{Arrivals, Msg, SessionState};
use crate::body::AgentState;
use crate::inputs::{InputOutcome, InputState, InputWhat, Inputs, Refusal, SentInput};
use crate::transcript::{Held, HeldTurn, Transcript, Unread};
use crate::{BlobStatus, Connection};

impl SessionState {
    /// The session as a dump carries it.
    pub fn to_wire(&self) -> ClientSession {
        ClientSession {
            agent: Some(self.agent.clone()),
            host: self.host.clone(),
            snapshot: self.snapshot.clone(),
            catalogue: self
                .catalogue
                .as_ref()
                .map(|(hash, catalogue)| ClientCatalogue {
                    hash: hash.clone(),
                    catalogue: Some(catalogue.clone()),
                }),
            transcript: Some(transcript(&self.transcript)),
            pending: self.pending.as_ref().map(transcript),
            retail: self.retail,
            retail_owes_work: self.retail_owes_work,
            generation: self.generation,
            inputs: self.inputs.iter().map(input).collect(),
            caught_up: self.caught_up,
            detached: self.detached,
            connection: connection(self.connection) as i32,
            exited_under: self.exited_under,
            epoch: self.epoch,
            blobs: self
                .blobs
                .iter()
                .map(|(hash, status)| blob(hash, status))
                .collect(),
            cap: self.cap as u64,
            following: self.following,
            arrivals: self
                .arrivals
                .rows
                .values()
                .map(|held| held.item.clone())
                .collect(),
            arrivals_moved_on: self.arrivals.moved_on,
            arrivals_changes: self.arrivals.changes,
            reload_owed: self.reload_owed,
            arrival_turns: self.arrivals.turns.values().cloned().collect(),
        }
    }

    /// The session a dump carried, as it stood.
    pub fn from_wire(session: ClientSession) -> Result<SessionState, String> {
        let agent = session.agent.ok_or("a session with no agent")?;
        let kind = agent.kind();
        let state = match &session.snapshot {
            Some(snapshot) => AgentState::from_snapshot(kind, snapshot),
            None => AgentState {
                kind,
                ..AgentState::default()
            },
        };
        let restore = |held: Option<ClientTranscript>| {
            let held = held.unwrap_or_default();
            let turns = held
                .turns
                .into_iter()
                .filter_map(|turn| {
                    Some(HeldTurn {
                        unread: from_unread(turn.unread()),
                        kept: turn.kept,
                        asked: turn.asked,
                        record: turn.record?,
                    })
                })
                .collect();
            Transcript::restore(
                kind,
                held.items,
                turns,
                held.gap_revisions,
                held.exhausted,
                held.marks.map(|marks| marks.orders),
            )
        };
        let mut arrivals = Arrivals {
            moved_on: session.arrivals_moved_on,
            changes: session.arrivals_changes,
            ..Arrivals::default()
        };
        for item in session.arrivals {
            arrivals.by_key.insert(item.key.clone(), item.order);
            arrivals.rows.insert(item.order, Held::new(kind, item));
        }
        for entry in session.arrival_turns {
            if let Some(id) = entry.turn.as_ref().map(|turn| turn.id) {
                arrivals.turns.insert(id, entry);
            }
        }
        let inputs = session
            .inputs
            .into_iter()
            .map(sent_input)
            .collect::<Result<Vec<_>, _>>()?;
        let mut restored = SessionState {
            agent,
            host: session.host,
            state,
            snapshot: session.snapshot,
            catalogue: session
                .catalogue
                .map(|held| (held.hash, held.catalogue.unwrap_or_default())),
            transcript: restore(session.transcript),
            pending: session.pending.map(|pending| restore(Some(pending))),
            retail: session.retail,
            retail_owes_work: session.retail_owes_work,
            generation: session.generation,
            inputs: Inputs::restore(inputs),
            caught_up: session.caught_up,
            detached: session.detached,
            connection: from_connection(session.connection),
            exited_under: session.exited_under,
            epoch: session.epoch,
            blobs: session
                .blobs
                .into_iter()
                .filter_map(|blob| {
                    let status = blob_status(&blob);
                    (status != BlobStatus::Missing).then_some((blob.hash, status))
                })
                .collect::<BTreeMap<_, _>>(),
            cap: usize::try_from(session.cap).unwrap_or(usize::MAX).max(1),
            following: session.following,
            arrivals,
            reload_owed: session.reload_owed,
            revision: super::Revision::next(),
            window: super::Revision::next(),
            settled: super::Revision::next(),
        };
        restored.offer();
        Ok(restored)
    }
}

impl Msg {
    /// The message as a dump carries it.
    pub fn to_wire(&self) -> ClientSessionMsg {
        use client_session_msg::Of;
        let of = match self {
            Msg::Event(event) => Of::Event(event.clone()),
            Msg::Entries {
                entries,
                exhausted,
                epoch,
            } => Of::Entries(ClientEntries {
                entries: entries.clone(),
                exhausted: *exhausted,
                epoch: *epoch,
            }),
            Msg::TurnItems {
                turn,
                items,
                done,
                epoch,
            } => Of::TurnItems(ClientTurnItems {
                turn: *turn,
                items: items.clone(),
                done: *done,
                epoch: *epoch,
            }),
            Msg::TurnAsked { turn, epoch } => Of::TurnAsked(ClientTurnAsked {
                turn: *turn,
                epoch: *epoch,
            }),
            Msg::TurnUnread { turn, epoch, why } => Of::TurnUnread(ClientTurnUnread {
                turn: *turn,
                epoch: *epoch,
                why: unread(Some(*why)) as i32,
            }),
            Msg::TurnClosed { turn } => Of::TurnClosed(*turn),
            Msg::Left => Of::Left(wire::dump::ClientLeft {}),
            Msg::Connection(state) => Of::Connection(connection(*state) as i32),
            Msg::Send(input) => Of::Send(input.clone()),
            Msg::Sent(id, outcome) => Of::Sent(ClientSent {
                input_id: id.clone(),
                outcome: Some(match outcome {
                    InputOutcome::Reply(reply) => client_sent::Outcome::Reply(reply.clone()),
                    InputOutcome::Lost => client_sent::Outcome::Lost(wire::dump::ClientLost {}),
                    InputOutcome::NotSent { detail } => {
                        client_sent::Outcome::NotSent(wire::dump::ClientNotSent {
                            detail: detail.clone(),
                        })
                    }
                }),
            }),
            Msg::Discard(id) => Of::DiscardInputId(id.clone()),
            Msg::Entry(agent) => Of::Entry(agent.clone()),
            Msg::Host(host) => Of::Host(host.clone()),
            Msg::Blob { hash, status } => Of::Blob(blob(hash, status)),
            Msg::Following(following) => Of::Following(*following),
            Msg::Reloading => Of::Reloading(wire::dump::ClientReloading {}),
            Msg::Window(cap) => Of::Window(*cap as u64),
            Msg::Catalogue { hash, catalogue } => Of::Catalogue(ClientCatalogue {
                hash: hash.clone(),
                catalogue: Some(catalogue.clone()),
            }),
        };
        ClientSessionMsg { of: Some(of) }
    }

    /// The message a dump carried.
    pub fn from_wire(msg: ClientSessionMsg) -> Result<Msg, String> {
        use client_session_msg::Of;
        Ok(match msg.of.ok_or("a message of no kind")? {
            Of::Event(event) => Msg::Event(event),
            Of::Entries(page) => Msg::Entries {
                entries: page.entries,
                exhausted: page.exhausted,
                epoch: page.epoch,
            },
            Of::TurnItems(page) => Msg::TurnItems {
                turn: page.turn,
                items: page.items,
                done: page.done,
                epoch: page.epoch,
            },
            Of::TurnAsked(asked) => Msg::TurnAsked {
                turn: asked.turn,
                epoch: asked.epoch,
            },
            Of::TurnUnread(held) => Msg::TurnUnread {
                turn: held.turn,
                epoch: held.epoch,
                why: from_unread(held.why()).ok_or("an unread turn with no reason")?,
            },
            Of::TurnClosed(turn) => Msg::TurnClosed { turn },
            Of::Left(_) => Msg::Left,
            Of::Connection(state) => Msg::Connection(from_connection(state)),
            Of::Send(input) => Msg::Send(input),
            Of::Sent(sent) => Msg::Sent(
                sent.input_id,
                match sent.outcome.ok_or("a send with no outcome")? {
                    client_sent::Outcome::Reply(reply) => InputOutcome::Reply(reply),
                    client_sent::Outcome::Lost(_) => InputOutcome::Lost,
                    client_sent::Outcome::NotSent(not_sent) => InputOutcome::NotSent {
                        detail: not_sent.detail,
                    },
                },
            ),
            Of::DiscardInputId(id) => Msg::Discard(id),
            Of::Entry(agent) => Msg::Entry(agent),
            Of::Host(host) => Msg::Host(host),
            Of::Blob(blob) => Msg::Blob {
                status: blob_status(&blob),
                hash: blob.hash,
            },
            Of::Following(following) => Msg::Following(following),
            Of::Reloading(_) => Msg::Reloading,
            Of::Window(cap) => Msg::Window(usize::try_from(cap).unwrap_or(usize::MAX)),
            Of::Catalogue(held) => Msg::Catalogue {
                hash: held.hash,
                catalogue: held.catalogue.unwrap_or_default(),
            },
        })
    }
}

fn transcript(transcript: &Transcript) -> ClientTranscript {
    ClientTranscript {
        items: transcript.iter().map(|held| held.item.clone()).collect(),
        exhausted: transcript.exhausted(),
        turns: transcript
            .turns()
            .map(|turn| ClientTurn {
                record: Some(turn.record.clone()),
                unread: unread(turn.unread) as i32,
                kept: turn.kept,
                asked: turn.asked,
            })
            .collect(),
        gap_revisions: transcript.gap_revisions().cloned().collect(),
        marks: transcript.marks().map(|orders| wire::Marks {
            orders: orders.to_vec(),
        }),
    }
}

fn unread(why: Option<Unread>) -> ClientUnread {
    match why {
        None => ClientUnread::None,
        Some(Unread::Unreachable) => ClientUnread::Unreachable,
        Some(Unread::Failed) => ClientUnread::Failed,
    }
}

fn from_unread(why: ClientUnread) -> Option<Unread> {
    match why {
        ClientUnread::None => None,
        ClientUnread::Unreachable => Some(Unread::Unreachable),
        ClientUnread::Failed => Some(Unread::Failed),
    }
}

fn connection(connection: Connection) -> ClientConnection {
    match connection {
        Connection::Connecting => ClientConnection::Connecting,
        Connection::Live => ClientConnection::Live,
        Connection::Reconnecting => ClientConnection::Reconnecting,
    }
}

fn from_connection(connection: i32) -> Connection {
    match ClientConnection::try_from(connection).unwrap_or_default() {
        ClientConnection::Connecting => Connection::Connecting,
        ClientConnection::Live => Connection::Live,
        ClientConnection::Reconnecting => Connection::Reconnecting,
    }
}

fn blob(hash: &[u8], status: &BlobStatus) -> ClientBlob {
    let (state, failed) = match status {
        BlobStatus::Missing => (ClientBlobState::Missing, String::new()),
        BlobStatus::Fetching => (ClientBlobState::Fetching, String::new()),
        BlobStatus::Ready => (ClientBlobState::Ready, String::new()),
        BlobStatus::Failed(why) => (ClientBlobState::Failed, why.clone()),
    };
    ClientBlob {
        hash: hash.to_vec(),
        state: state as i32,
        failed,
    }
}

fn blob_status(blob: &ClientBlob) -> BlobStatus {
    match blob.state() {
        ClientBlobState::Missing => BlobStatus::Missing,
        ClientBlobState::Fetching => BlobStatus::Fetching,
        ClientBlobState::Ready => BlobStatus::Ready,
        ClientBlobState::Failed => BlobStatus::Failed(blob.failed.clone()),
    }
}

fn input(sent: &SentInput) -> ClientInput {
    let (state, rejected) = match &sent.state {
        InputState::Sent => (ClientInputState::Sent, None),
        InputState::Queued => (ClientInputState::Queued, None),
        InputState::Settled => (ClientInputState::Settled, None),
        InputState::Uncertain => (ClientInputState::Uncertain, None),
        InputState::Rejected(refusal) => (
            match refusal.reason.wire() {
                Some(_) => ClientInputState::Rejected,
                None => ClientInputState::NotSent,
            },
            Some(Rejected {
                refusal: refusal.reason.wire().unwrap_or_default() as i32,
                detail: refusal.detail.clone(),
            }),
        ),
    };
    ClientInput {
        input: Some(sent.input.clone()),
        state: state as i32,
        rejected,
        seen_queued: sent.seen_queued,
        in_feed: sent.in_feed,
        judged: sent.judged,
    }
}

fn sent_input(held: ClientInput) -> Result<SentInput, String> {
    let state = match held.state() {
        ClientInputState::Sent => InputState::Sent,
        ClientInputState::Queued => InputState::Queued,
        ClientInputState::Settled => InputState::Settled,
        ClientInputState::Uncertain => InputState::Uncertain,
        ClientInputState::Rejected => InputState::Rejected(held.rejected.as_ref().map_or_else(
            || Refusal::of(wire::Refusal::Unspecified),
            crate::inputs::refusal,
        )),
        ClientInputState::NotSent => InputState::Rejected(Refusal {
            reason: crate::RefusalReason::HostUnreachable,
            detail: held.rejected.and_then(|rejected| rejected.detail.clone()),
        }),
    };
    let input = held
        .input
        .ok_or("an input this client sent with no input")?;
    Ok(SentInput {
        id: input.input_id.clone(),
        what: InputWhat::of(&input),
        state,
        input,
        seen_queued: held.seen_queued,
        judged: held.judged,
        in_feed: held.in_feed,
    })
}

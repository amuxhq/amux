//! A session's record: its history as a dump carries it with nothing
//! anybody wrote. The session model reads a row's key, order, revision,
//! kind, input id, attachment hashes and time, and of its body only what
//! [`crate::body::item_structure`] keeps; it reads a snapshot's envelope and
//! what [`crate::body::snapshot_structure`] keeps; it reads an input's arm
//! and the keys and ids it names. Everything else is emptied, so the record
//! replays through the same model to the same windows, runs, inputs and
//! failed checks as the whole history, and holds no text, name or path.
//! An attachment's hash is the hash of a person's file, so each is an
//! alias of its length, the same throughout the record: a row still
//! matches the blob that arrives for it.

use std::collections::HashMap;

use wire::dump::{
    ClientBlob, ClientCatalogue, ClientInput, ClientSent, ClientSession, ClientSessionEvents,
    ClientSessionHistory, ClientSessionMsg, ClientTraced, ClientTranscript, client_sent,
    client_session_msg, client_traced,
};
use wire::{
    Agent, Attachment, HostEntry, Input, Item, Kind, QueuedInput, SendInputResponse, SessionEvent,
    Snapshot, attachment, host_entry, send_input_response, session_event,
};

use crate::body::{item_structure, named_kind, snapshot_structure};

/// The record of a session's history: the same checkpoint and events, each
/// event's size kept, with every body, text, name and path emptied.
pub fn record(history: ClientSessionHistory) -> ClientSessionHistory {
    let mut hashes = Hashes::default();
    let hashes = &mut hashes;
    let kind = history
        .start
        .as_ref()
        .and_then(|start| start.agent.as_ref())
        .map_or(Kind::Unspecified, Agent::kind);
    ClientSessionHistory {
        agent_id: history.agent_id,
        start: history.start.map(|start| session(kind, start, hashes)),
        events: history.events.map(|events| ClientSessionEvents {
            traced: events
                .traced
                .into_iter()
                .map(|traced| ClientTraced {
                    event: traced.event.map(|event| match event {
                        client_traced::Event::Msg(msg) => {
                            client_traced::Event::Msg(message(kind, msg, hashes))
                        }
                        // The driver's own acts name keys, counts and the
                        // kinds of its errors, never their words; nothing
                        // in them comes from a body.
                        driver @ client_traced::Event::Driver(_) => driver,
                    }),
                    ..traced
                })
                .collect(),
        }),
        structure_only: true,
    }
}

/// The hashes of one record, each as an alias of its length: the record's
/// count of distinct hashes, big-endian at its end.
#[derive(Default)]
struct Hashes(HashMap<Vec<u8>, Vec<u8>>);

impl Hashes {
    fn alias(&mut self, hash: Vec<u8>) -> Vec<u8> {
        if hash.is_empty() {
            return hash;
        }
        let next = self.0.len() as u64 + 1;
        self.0
            .entry(hash)
            .or_insert_with_key(|hash| {
                let mut alias = vec![0; hash.len()];
                let count = next.to_be_bytes();
                let width = count.len().min(alias.len());
                let at = alias.len() - width;
                alias[at..].copy_from_slice(&count[count.len() - width..]);
                alias
            })
            .clone()
    }
}

fn items(kind: Kind, items: Vec<Item>, hashes: &mut Hashes) -> Vec<Item> {
    items
        .into_iter()
        .map(|held| item(kind, held, hashes))
        .collect()
}

fn session(kind: Kind, start: ClientSession, hashes: &mut Hashes) -> ClientSession {
    let mut window = |held: ClientTranscript| ClientTranscript {
        items: items(kind, held.items, hashes),
        gap_revisions: items(kind, held.gap_revisions, hashes),
        marks: held.marks,
        turns: held
            .turns
            .into_iter()
            .map(|held| wire::dump::ClientTurn {
                record: held.record.map(turn),
                ..held
            })
            .collect(),
        ..held
    };
    let transcript = start.transcript.map(&mut window);
    let pending = start.pending.map(&mut window);
    ClientSession {
        agent: start.agent.map(agent),
        host: start.host.map(host),
        snapshot: start.snapshot.map(|held| snapshot(kind, held)),
        catalogue: start.catalogue.map(catalogue),
        transcript,
        pending,
        inputs: start
            .inputs
            .into_iter()
            .map(|held| ClientInput {
                input: held.input.map(input),
                rejected: held.rejected.map(rejected),
                ..held
            })
            .collect(),
        blobs: start
            .blobs
            .into_iter()
            .map(|held| blob(held, hashes))
            .collect(),
        arrivals: items(kind, start.arrivals, hashes),
        arrival_turns: start
            .arrival_turns
            .into_iter()
            .map(|entry| turn_entry(kind, entry, hashes))
            .collect(),
        ..start
    }
}

fn message(kind: Kind, msg: ClientSessionMsg, hashes: &mut Hashes) -> ClientSessionMsg {
    use client_session_msg::Of;
    ClientSessionMsg {
        of: msg.of.map(|of| match of {
            Of::Event(held) => Of::Event(event(kind, held, hashes)),
            Of::Entries(page) => Of::Entries(wire::dump::ClientEntries {
                entries: page
                    .entries
                    .into_iter()
                    .map(|entry| wire::Entry {
                        of: entry.of.map(|of| match of {
                            wire::entry::Of::Item(held) => {
                                wire::entry::Of::Item(item(kind, held, hashes))
                            }
                            wire::entry::Of::Turn(held) => {
                                wire::entry::Of::Turn(turn_entry(kind, held, hashes))
                            }
                        }),
                    })
                    .collect(),
                ..page
            }),
            Of::TurnItems(page) => Of::TurnItems(wire::dump::ClientTurnItems {
                items: items(kind, page.items, hashes),
                ..page
            }),
            Of::Send(held) => Of::Send(input(held)),
            Of::Sent(sent) => Of::Sent(ClientSent {
                outcome: sent.outcome.map(|outcome| match outcome {
                    client_sent::Outcome::Reply(reply) => {
                        client_sent::Outcome::Reply(reply_of(reply))
                    }
                    // amux's own words, never the person's.
                    kept @ (client_sent::Outcome::Lost(_) | client_sent::Outcome::NotSent(_)) => {
                        kept
                    }
                }),
                ..sent
            }),
            Of::Entry(held) => Of::Entry(agent(held)),
            Of::Host(held) => Of::Host(host(held)),
            Of::Blob(held) => Of::Blob(blob(held, hashes)),
            Of::Catalogue(held) => Of::Catalogue(catalogue(held)),
            other @ (Of::Connection(_)
            | Of::DiscardInputId(_)
            | Of::Following(_)
            | Of::Reloading(_)
            | Of::Window(_)
            | Of::TurnAsked(_)
            | Of::TurnUnread(_)
            | Of::TurnClosed(_)
            | Of::Left(_)) => other,
        }),
    }
}

fn event(kind: Kind, event: SessionEvent, hashes: &mut Hashes) -> SessionEvent {
    use session_event::Of;
    SessionEvent {
        of: event.of.map(|of| match of {
            Of::Snapshot(held) => Of::Snapshot(snapshot(kind, held)),
            Of::Item(held) => Of::Item(item(kind, held, hashes)),
            Of::Append(append) => Of::Append(wire::Append {
                key: append.key,
                base_revision: append.base_revision,
                revision: append.revision,
                text: String::new(),
            }),
            Of::Turn(entry) => Of::Turn(turn_entry(kind, entry, hashes)),
            other @ (Of::CaughtUp(_)
            | Of::Lagged(_)
            | Of::Reset(_)
            | Of::Detached(_)
            | Of::Marks(_)
            | Of::Opening(_)) => other,
        }),
    }
}

fn turn_entry(kind: Kind, entry: wire::TurnEntry, hashes: &mut Hashes) -> wire::TurnEntry {
    wire::TurnEntry {
        turn: entry.turn.map(turn),
        shown: items(kind, entry.shown, hashes),
    }
}

/// A turn record keeps its envelope, whose keys and times the model reads,
/// but not the failure's words its body holds nor its exit's.
fn turn(turn: wire::Turn) -> wire::Turn {
    wire::Turn {
        body: Vec::new(),
        exit: turn.exit.map(|exit| wire::IncarnationEnd {
            detail: None,
            ..exit
        }),
        ..turn
    }
}

fn item(kind: Kind, item: Item, hashes: &mut Hashes) -> Item {
    let body = item_structure(named_kind(item.kind).unwrap_or(kind), &item.body);
    Item {
        key: item.key,
        order: item.order,
        revision: item.revision,
        input_id: item.input_id,
        text: String::new(),
        attachments: item
            .attachments
            .into_iter()
            .map(|held| attachment(held, hashes))
            .collect(),
        kind: item.kind,
        body,
        at_ms: item.at_ms,
        turn: item.turn,
        from_person: item.from_person,
    }
}

/// An attachment by its arm and the alias of the hash of the bytes it
/// names: what a row redraws on when those bytes arrive, and the size of the
/// picture they hold, which is the room the row leaves for it.
fn attachment(held: Attachment, hashes: &mut Hashes) -> Attachment {
    use attachment::Of;
    let mut blob = |blob: wire::BlobRef| wire::BlobRef {
        hash: hashes.alias(blob.hash),
        size: blob.size,
        width: blob.width,
        height: blob.height,
        ..Default::default()
    };
    Attachment {
        of: held.of.map(|of| match of {
            Of::Image(held) => Of::Image(blob(held)),
            Of::File(held) => Of::File(blob(held)),
            Of::Text(_) => Of::Text(Default::default()),
            Of::Page(page) => Of::Page(wire::PageReview {
                comments: page
                    .comments
                    .into_iter()
                    .map(|comment| wire::PageComment {
                        image: comment.image.map(&mut blob),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            }),
        }),
        // A sent review draws as one by this, so it is kept without the
        // paths its comments are on, as no experiment's entry is.
        review: held.review.map(|review| wire::SentReview {
            comments: review
                .comments
                .into_iter()
                .map(|comment| wire::SentReviewComment {
                    anchor: None,
                    ..comment
                })
                .collect(),
            ..review
        }),
        terminal_capture: None,
        experimental: Default::default(),
    }
}

fn snapshot(kind: Kind, snapshot: Snapshot) -> Snapshot {
    let body = snapshot_structure(named_kind(snapshot.kind).unwrap_or(kind), &snapshot.body);
    Snapshot {
        revision: snapshot.revision,
        queue: snapshot.queue.into_iter().map(queued).collect(),
        kind: snapshot.kind,
        body,
        at_ms: snapshot.at_ms,
        status: snapshot.status.map(|held| Box::new(status(*held))),
        catalogue: snapshot.catalogue,
        capabilities: snapshot.capabilities,
        model_name: None,
        sign_in: None,
        conversation: None,
        jobs: snapshot.jobs.map(jobs),
        // What a client draws, not what the model reads.
        context: None,
        tool_servers: Vec::new(),
        approvals: None,
        experimental: Default::default(),
    }
}

/// The background jobs by their keys, kinds and times, which the agent's
/// activity counts; the commands go, being what the agent wrote.
fn jobs(jobs: wire::BackgroundJobs) -> wire::BackgroundJobs {
    wire::BackgroundJobs {
        known: jobs.known,
        jobs: jobs
            .jobs
            .into_iter()
            .map(|job| wire::BackgroundJob {
                item_key: job.item_key,
                command: String::new(),
                started_at_ms: job.started_at_ms,
                kind: job.kind,
                key: job.key,
                stopping: job.stopping,
                stop_error: String::new(),
            })
            .collect(),
    }
}

/// A status by its phase, its timing and its job count. The settings'
/// values go: a model, permission or mode can be one the person typed.
fn status(status: wire::AgentStatus) -> wire::AgentStatus {
    wire::AgentStatus {
        phase: status.phase,
        phase_since_ms: status.phase_since_ms,
        working_on: None,
        git: None,
        background_jobs: status.background_jobs,
        title: None,
        settings: status.settings.map(|_| wire::AgentSettings::default()),
        newest_job_at_ms: status.newest_job_at_ms,
        notice: None,
        line: None,
    }
}

fn queued(queued: QueuedInput) -> QueuedInput {
    QueuedInput {
        input_id: queued.input_id,
        text: String::new(),
        attachments: Vec::new(),
        steer: queued.steer,
        sender: None,
        continuation: queued.continuation,
        experimental: queued.experimental,
    }
}

/// An input by its arm, with the ask it answers and the queued input it
/// withdraws or sends now; a prompt's text and attachments are emptied.
fn input(input: Input) -> Input {
    use wire::{KindInput, acp_input as acp, claude_input as claude, codex_input as codex};
    let prompt = || wire::PromptInput::default();
    let claude_answer = |answer: wire::ClaudeAnswer| wire::ClaudeAnswer {
        ask_key: answer.ask_key,
        of: None,
    };
    let outline = match input.decode_body() {
        Some(KindInput::Claude(held)) => KindInput::Claude(wire::ClaudeInput {
            of: held.of.map(|of| match of {
                claude::Of::Prompt(_) => claude::Of::Prompt(prompt()),
                claude::Of::Answer(answer) => claude::Of::Answer(claude_answer(answer)),
                // Each names the queued input it acts on by its id.
                named @ (claude::Of::Withdraw(_) | claude::Of::SendNow(_)) => named,
                claude::Of::Interrupt(_) => claude::Of::Interrupt(Default::default()),
                claude::Of::Permission(_) => claude::Of::Permission(Default::default()),
                claude::Of::Mode(_) => claude::Of::Mode(Default::default()),
                claude::Of::Model(_) => claude::Of::Model(Default::default()),
                claude::Of::Clear(_) => claude::Of::Clear(Default::default()),
                claude::Of::Effort(_) => claude::Of::Effort(Default::default()),
                claude::Of::StopJob(_) => claude::Of::StopJob(Default::default()),
            }),
        }),
        Some(KindInput::Codex(held)) => KindInput::Codex(wire::CodexInput {
            of: held.of.map(|of| match of {
                codex::Of::Prompt(_) => codex::Of::Prompt(prompt()),
                codex::Of::Answer(answer) => codex::Of::Answer(wire::CodexAnswer {
                    ask_key: answer.ask_key,
                    of: None,
                }),
                // Each names the queued input it acts on by its id.
                named @ (codex::Of::Withdraw(_) | codex::Of::SendNow(_)) => named,
                codex::Of::Interrupt(_) => codex::Of::Interrupt(Default::default()),
                codex::Of::Permission(_) => codex::Of::Permission(Default::default()),
                codex::Of::Mode(_) => codex::Of::Mode(Default::default()),
                codex::Of::Model(_) => codex::Of::Model(Default::default()),
                codex::Of::Effort(_) => codex::Of::Effort(Default::default()),
                codex::Of::StopJob(_) => codex::Of::StopJob(Default::default()),
            }),
        }),
        Some(KindInput::Acp(held)) => KindInput::Acp(wire::AcpInput {
            of: held.of.map(|of| match of {
                acp::Of::Prompt(_) => acp::Of::Prompt(prompt()),
                acp::Of::Answer(answer) => acp::Of::Answer(wire::AcpAnswer {
                    ask_key: answer.ask_key,
                    of: None,
                }),
                // Each names the queued input it acts on by its id.
                named @ (acp::Of::Withdraw(_) | acp::Of::SendNow(_)) => named,
                acp::Of::Interrupt(_) => acp::Of::Interrupt(Default::default()),
                acp::Of::Mode(_) => acp::Of::Mode(Default::default()),
                acp::Of::Permission(_) => acp::Of::Permission(Default::default()),
                acp::Of::Model(_) => acp::Of::Model(Default::default()),
                acp::Of::Effort(_) => acp::Of::Effort(Default::default()),
                acp::Of::StopJob(_) => acp::Of::StopJob(Default::default()),
            }),
        }),
        None => {
            return Input {
                input_id: input.input_id,
                kind: input.kind,
                body: Vec::new(),
            };
        }
    };
    Input::new(input.input_id, outline)
}

/// A verdict without the agent's or its provider's own words.
fn reply_of(reply: SendInputResponse) -> SendInputResponse {
    use send_input_response::Of;
    SendInputResponse {
        of: reply.of.map(|of| match of {
            Of::Rejected(held) => Of::Rejected(rejected(held)),
            accepted @ Of::Accepted(_) => accepted,
        }),
    }
}

fn rejected(rejected: wire::Rejected) -> wire::Rejected {
    wire::Rejected {
        refusal: rejected.refusal,
        detail: None,
    }
}

/// The inventory row by its ids, kind and states: no name, folder, task,
/// branch or exit words.
fn agent(agent: Agent) -> Agent {
    // A person's own agent is named by what they chose; only amux's own
    // ids are kept.
    let provider = kept_provider(&agent.provider);
    Agent {
        agent_id: agent.agent_id,
        host_id: agent.host_id,
        kind: agent.kind,
        provider,
        name: String::new(),
        folder: String::new(),
        parent: agent.parent,
        created_at_ms: agent.created_at_ms,
        lifecycle: agent.lifecycle,
        exit: agent.exit.map(|exit| wire::IncarnationEnd {
            cause: exit.cause,
            detail: None,
            ..Default::default()
        }),
        incarnation: agent.incarnation,
        descendants: agent.descendants,
        filing: agent.filing,
        filed_at_ms: agent.filed_at_ms,
        native: agent.native,
        status: agent.status.map(|held| Box::new(status(*held))),
        // An experiment's entry may name folders; none is kept.
        experimental: Default::default(),
        // Ids and counts alone.
        review: agent.review,
        // They quote addresses, commands and what the agent says.
        approvals: None,
        parent_incarnation: agent.parent_incarnation,
        started_by: agent.started_by,
        unseen_turn: agent.unseen_turn,
        unseen_failed: agent.unseen_failed,
        ended_at_revision: agent.ended_at_revision,
        // It names a branch and files.
        worktree: None,
    }
}

/// A provider id as a record keeps it: Claude's, Codex's or a built-in
/// agent's as it is, and any other as "custom".
fn kept_provider(provider: &str) -> String {
    let own = wire::agents::provider(provider).is_some();
    if own { provider } else { "custom" }.to_owned()
}

/// The host by its id, generation and standing's arm.
fn host(host: HostEntry) -> HostEntry {
    use host_entry::Standing;
    HostEntry {
        folders: Vec::new(),
        host: host.host.map(|held| wire::Host {
            host_id: held.host_id,
            ..Default::default()
        }),
        generation: host.generation,
        fresh: host.fresh,
        providers: Vec::new(),
        standing: host.standing.map(|standing| match standing {
            Standing::Trusted(_) => Standing::Trusted(Default::default()),
            Standing::Candidate(_) => Standing::Candidate(Default::default()),
        }),
        push_key: None,
        sandbox_server: None,
        approvals: Vec::new(),
        experimental: Default::default(),
        github: None,
    }
}

/// A catalogue by the hash it was fetched by: whether it is the one the
/// newest snapshot names is all the model asks of it.
fn catalogue(held: ClientCatalogue) -> ClientCatalogue {
    ClientCatalogue {
        hash: held.hash,
        catalogue: None,
    }
}

fn blob(held: ClientBlob, hashes: &mut Hashes) -> ClientBlob {
    ClientBlob {
        hash: hashes.alias(held.hash),
        failed: String::new(),
        ..held
    }
}

#[cfg(test)]
mod tests {
    use wire::SentReview;

    use super::*;

    /// A sent review is text with what it sends beside it: the record
    /// empties the text and keeps the rest, so it still draws as a review.
    #[test]
    fn a_recorded_sent_review_is_still_one() {
        let sent = SentReview {
            review_id: b"review".to_vec(),
            round: 1,
            snapshot: "4f2a".into(),
            base_commit: "9c1e".into(),
            comments: vec![wire::SentReviewComment {
                id: b"first".to_vec(),
                revision: 1,
                anchor: None,
            }],
        };
        let mut held = Attachment {
            of: Some(attachment::Of::Text(wire::InlineText {
                name: "review".into(),
                text: "src/lib.rs:4 Rename this.".into(),
            })),
            ..Default::default()
        };
        held.review = Some(sent.clone());
        let item = Item {
            key: "said".into(),
            text: "Have a look.".into(),
            attachments: vec![held.clone()],
            ..Default::default()
        };
        let whole = ClientSessionHistory {
            agent_id: b"agent".to_vec(),
            start: Some(ClientSession {
                transcript: Some(ClientTranscript {
                    items: vec![item],
                    exhausted: true,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        };

        let recorded = record(whole);
        let items = &recorded.start.unwrap().transcript.unwrap().items;
        let [attachment] = items[0].attachments.as_slice() else {
            panic!("one attachment: {items:?}");
        };
        assert_eq!(
            attachment.of,
            Some(attachment::Of::Text(Default::default())),
            "its text is emptied"
        );
        assert_eq!(attachment.review, Some(sent));
    }
}

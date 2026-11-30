//! Authored records and a tape that applies messages and prints what the
//! session looks like after each one.

use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use prost::Message;
use ui_state::{InputOutcome, ItemClass, Msg, Outcome, RunIndex, SessionState, Transcript};
use wire::{
    Agent, ClaudeAsk, CodexAsk, Input, Item, Kind, Lifecycle, Phase, QueuedInput,
    SendInputResponse, SessionEvent, Snapshot, ToolClass, ToolState, session_event,
};

pub const KINDS: [Kind; 3] = [Kind::ClaudePty, Kind::ClaudeSdk, Kind::Codex];

/// The window's cap in cases about something else: more rows than any of
/// them delivers.
pub const CAP: usize = 200;

pub fn agent(kind: Kind) -> Agent {
    Agent {
        agent_id: b"agent-1".to_vec(),
        host_id: b"host-a".to_vec(),
        kind: kind as i32,
        name: "worker".into(),
        cwd: "/src".into(),
        lifecycle: Lifecycle::Live as i32,
        status: wire::AgentStatus::in_phase(Phase::Idle),
        incarnation: 1,
        ..Agent::default()
    }
}

pub fn with_phase(mut agent: Agent, phase: Phase) -> Agent {
    agent.status_mut().phase = phase as i32;
    agent
}

pub fn exited(mut agent: Agent, cause: wire::ExitCause) -> Agent {
    agent.lifecycle = Lifecycle::Exited as i32;
    agent.exit = Some(wire::IncarnationEnd::new(cause, None));
    agent
}

/// An item body, authored once and encoded for any kind.
#[derive(Clone, Debug)]
pub enum Body {
    Prompt,
    Text {
        complete: bool,
    },
    Thinking {
        complete: bool,
    },
    Tool {
        name: &'static str,
        state: ToolState,
        explore: bool,
        subagent: bool,
    },
    Turn,
    Retry {
        attempt: u32,
        max: u32,
    },
    Compacting,
}

pub fn encode(kind: Kind, body: &Body) -> Vec<u8> {
    use wire::{claude_item as pty, claude_item as sdk, codex_item as codex};
    let class = |name: &str, explore: bool| {
        (match (explore, name) {
            (false, _) => ToolClass::Consequential,
            (true, "Read") => ToolClass::Read,
            (true, _) => ToolClass::Search,
        }) as i32
    };
    let tool = |name: &str, state: ToolState, explore: bool, subagent: bool| wire::ClaudeToolCall {
        name: name.into(),
        state: state as i32,
        class: class(name, explore),
        input: subagent.then(|| wire::ClaudeToolInput {
            of: Some(wire::claude_tool_input::Of::Subagent(wire::Empty {})),
            ..wire::ClaudeToolInput::default()
        }),
        ..wire::ClaudeToolCall::default()
    };
    let retry = |attempt: u32, max: u32| wire::ApiError {
        error_kind: "overloaded".into(),
        will_retry: true,
        attempt,
        max_attempts: max,
        ..wire::ApiError::default()
    };
    match kind {
        Kind::ClaudePty => {
            let kind = match body.clone() {
                Body::Prompt => pty::Kind::Prompt(wire::Prompt { continued: false }),
                Body::Text { complete } => pty::Kind::Message(wire::Text { complete }),
                Body::Thinking { complete } => pty::Kind::Thinking(wire::Thinking { complete }),
                Body::Tool {
                    name,
                    state,
                    explore,
                    subagent,
                } => pty::Kind::Tool(tool(name, state, explore, subagent)),
                Body::Turn => pty::Kind::Turn(wire::TurnItem::default()),
                Body::Retry { attempt, max } => pty::Kind::ApiError(retry(attempt, max)),
                Body::Compacting => pty::Kind::Compaction(wire::Compaction::default()),
            };
            wire::ClaudeItem { kind: Some(kind) }.encode_to_vec()
        }
        Kind::ClaudeSdk => {
            let kind = match body.clone() {
                Body::Prompt => sdk::Kind::Prompt(wire::Prompt { continued: false }),
                Body::Text { complete } => sdk::Kind::Message(wire::Text { complete }),
                Body::Thinking { complete } => sdk::Kind::Thinking(wire::Thinking { complete }),
                Body::Tool {
                    name,
                    state,
                    explore,
                    subagent,
                } => sdk::Kind::Tool(tool(name, state, explore, subagent)),
                Body::Turn => sdk::Kind::Turn(wire::TurnItem::default()),
                Body::Retry { attempt, max } => sdk::Kind::ApiError(retry(attempt, max)),
                Body::Compacting => sdk::Kind::Status(wire::ClaudeStatus {
                    status: wire::SdkStatus::Compacting as i32,
                    word: "compacting".into(),
                }),
            };
            wire::ClaudeItem { kind: Some(kind) }.encode_to_vec()
        }
        Kind::Codex => {
            let kind = match body.clone() {
                Body::Prompt => codex::Kind::Prompt(wire::Prompt { continued: false }),
                Body::Text { complete } => codex::Kind::Message(wire::Text { complete }),
                Body::Thinking { complete } => codex::Kind::Reasoning(wire::Reasoning {
                    complete,
                    summary: vec![],
                }),
                Body::Tool {
                    name,
                    state,
                    explore,
                    subagent,
                } => {
                    let of = if subagent {
                        wire::work::Of::Collab(wire::CollabWork::default())
                    } else {
                        wire::work::Of::Command(wire::CommandWork {
                            command: name.into(),
                            ..wire::CommandWork::default()
                        })
                    };
                    codex::Kind::Work(wire::Work {
                        of: Some(of),
                        state: state as i32,
                        class: class(name, explore),
                        ..wire::Work::default()
                    })
                }
                Body::Turn => codex::Kind::Turn(wire::TurnItem::default()),
                Body::Retry { attempt, max } => codex::Kind::Error(retry(attempt, max)),
                // Codex has no compacting status item; a boundary stands in.
                Body::Compacting => codex::Kind::Boundary(wire::Boundary::default()),
            };
            wire::CodexItem { kind: Some(kind) }.encode_to_vec()
        }
        // The client layer draws no ACP body yet, so no spec drives one.
        Kind::Acp | Kind::Unspecified => Vec::new(),
    }
}

pub fn item(kind: Kind, order: u64, revision: u64, text: &str, body: Body) -> Item {
    Item {
        key: format!("k{order}"),
        order,
        revision,
        text: text.into(),
        kind: kind as i32,
        body: encode(kind, &body),
        at_ms: 1_000 * order as i64,
        ..Item::default()
    }
}

pub fn text(kind: Kind, order: u64, revision: u64, text: &str) -> Item {
    item(kind, order, revision, text, Body::Text { complete: true })
}

pub fn streaming(kind: Kind, order: u64, revision: u64, text: &str) -> Item {
    item(kind, order, revision, text, Body::Text { complete: false })
}

pub fn prompt(kind: Kind, order: u64, revision: u64, text: &str, input_id: &[u8]) -> Item {
    let mut item = item(kind, order, revision, text, Body::Prompt);
    item.input_id = input_id.to_vec();
    item
}

pub fn read(kind: Kind, order: u64, revision: u64) -> Item {
    item(
        kind,
        order,
        revision,
        "",
        Body::Tool {
            name: "Read",
            state: ToolState::Succeeded,
            explore: true,
            subagent: false,
        },
    )
}

pub fn grep(kind: Kind, order: u64, revision: u64) -> Item {
    item(
        kind,
        order,
        revision,
        "",
        Body::Tool {
            name: "Grep",
            state: ToolState::Succeeded,
            explore: true,
            subagent: false,
        },
    )
}

pub fn thinking(kind: Kind, order: u64, revision: u64) -> Item {
    item(kind, order, revision, "", Body::Thinking { complete: true })
}

pub fn turn(kind: Kind, order: u64, revision: u64) -> Item {
    item(kind, order, revision, "", Body::Turn)
}

pub fn command(kind: Kind, order: u64, revision: u64, state: ToolState) -> Item {
    item(
        kind,
        order,
        revision,
        "",
        Body::Tool {
            name: "Bash",
            state,
            explore: false,
            subagent: false,
        },
    )
}

/// An open ask in the kind's own shape.
pub fn ask(kind: Kind, key: &str) -> Vec<u8> {
    match kind {
        Kind::Codex => CodexAsk {
            key: key.into(),
            body: Some(wire::codex_ask::Body::Command(wire::CommandApproval {
                command: "cargo test".into(),
                ..wire::CommandApproval::default()
            })),
            ..CodexAsk::default()
        }
        .encode_to_vec(),
        _ => ClaudeAsk {
            key: key.into(),
            body: Some(wire::claude_ask::Body::Permission(
                wire::ClaudePermissionAsk {
                    tool_name: "Bash".into(),
                    ..wire::ClaudePermissionAsk::default()
                },
            )),
            ..ClaudeAsk::default()
        }
        .encode_to_vec(),
    }
}

/// A snapshot body with these asks open and every other field at its
/// explicit unknown.
pub fn snapshot_body(kind: Kind, asks: &[&str]) -> Vec<u8> {
    match kind {
        Kind::ClaudePty => wire::ClaudeSnapshot {
            asks: asks
                .iter()
                .map(|key| ClaudeAsk::decode(&ask(kind, key)[..]).unwrap())
                .collect(),
            ..Default::default()
        }
        .encode_to_vec(),
        Kind::ClaudeSdk => wire::ClaudeSnapshot {
            asks: asks
                .iter()
                .map(|key| ClaudeAsk::decode(&ask(kind, key)[..]).unwrap())
                .collect(),
            ..Default::default()
        }
        .encode_to_vec(),
        Kind::Codex => wire::CodexSnapshot {
            asks: asks
                .iter()
                .map(|key| CodexAsk::decode(&ask(kind, key)[..]).unwrap())
                .collect(),
            ..Default::default()
        }
        .encode_to_vec(),
        // The client layer draws no ACP body yet, so no spec drives one.
        Kind::Acp | Kind::Unspecified => Vec::new(),
    }
}

pub fn snapshot(
    kind: Kind,
    revision: u64,
    phase: Phase,
    asks: &[&str],
    queue: &[(&[u8], bool)],
) -> Snapshot {
    Snapshot {
        revision,
        queue: queue
            .iter()
            .map(|(id, steer)| QueuedInput {
                input_id: id.to_vec(),
                text: format!("queued {}", String::from_utf8_lossy(id)),
                steer: *steer,
                ..QueuedInput::default()
            })
            .collect(),
        kind: kind as i32,
        body: snapshot_body(kind, asks),
        status: wire::AgentStatus::in_phase(phase),
        at_ms: 1_000 * revision as i64,
        capabilities: Some(Box::new(capabilities(kind))),
        ..Snapshot::default()
    }
}

/// What an agent of `kind` can do, as its interpreter says in each
/// snapshot (an ACP agent here is one that offered nothing at `initialize`).
pub fn capabilities(kind: Kind) -> wire::AgentCapabilities {
    match kind {
        Kind::ClaudePty => wire::AgentCapabilities::claude_pty(),
        Kind::ClaudeSdk => wire::AgentCapabilities::claude_sdk(),
        Kind::Codex => wire::AgentCapabilities::codex(wire::Platform::here()),
        _ => wire::AgentCapabilities::acp(false, false, false),
    }
}

fn event(of: session_event::Of) -> Msg {
    Msg::Event(SessionEvent { of: Some(of) })
}

pub fn ev_item(item: Item) -> Msg {
    event(session_event::Of::Item(item))
}

pub fn ev_snapshot(snapshot: Snapshot) -> Msg {
    event(session_event::Of::Snapshot(snapshot))
}

pub fn ev_append(key: &str, base: u64, revision: u64, text: &str) -> Msg {
    event(session_event::Of::Append(wire::Append {
        key: key.into(),
        base_revision: base,
        revision,
        text: text.into(),
    }))
}

pub fn caught_up(revision: u64) -> Msg {
    event(session_event::Of::CaughtUp(wire::CaughtUp { revision }))
}

pub fn reset(generation: u64) -> Msg {
    event(session_event::Of::Reset(wire::Reset { generation }))
}

pub fn detached() -> Msg {
    event(session_event::Of::Detached(wire::Detached {}))
}

pub fn lagged() -> Msg {
    event(session_event::Of::Lagged(wire::Lagged {}))
}

/// An item stamped with the turn it was first written in.
pub fn of_turn(mut item: Item, turn: u64) -> Item {
    item.turn = turn;
    item
}

/// A turn's record. `orders` is the span of its items, None before it has
/// any; `ended` its end time with its outcome, None while it runs.
pub struct Record {
    pub id: u64,
    pub revision: u64,
    pub orders: Option<(u64, u64)>,
    pub started: i64,
    pub ended: Option<(i64, wire::TurnOutcome)>,
    pub opened_by: Vec<&'static str>,
    pub steers: Vec<&'static str>,
    pub answer: Vec<&'static str>,
    pub detail: &'static str,
}

impl Record {
    /// A turn that opened at `started` with nothing more said of it.
    pub fn open(id: u64, revision: u64, started: i64) -> Record {
        Record {
            id,
            revision,
            orders: None,
            started,
            ended: None,
            opened_by: vec![],
            steers: vec![],
            answer: vec![],
            detail: "",
        }
    }

    /// A turn whose items took `first..=last`, ended completed at `ended`,
    /// opened by `opener` and answered by `answer`.
    pub fn done(
        id: u64,
        revision: u64,
        (first, last): (u64, u64),
        opener: &'static str,
        answer: &'static str,
    ) -> Record {
        Record {
            id,
            revision,
            orders: Some((first, last)),
            started: 1_000 * first as i64,
            ended: Some((1_000 * last as i64, wire::TurnOutcome::Completed)),
            opened_by: vec![opener],
            steers: vec![],
            answer: vec![answer],
            detail: "",
        }
    }

    pub fn wire(&self) -> wire::Turn {
        let (first_order, last_order) = self.orders.unwrap_or_default();
        wire::Turn {
            id: self.id,
            revision: self.revision,
            first_order,
            last_order,
            started_at_ms: self.started,
            ended_at_ms: self.ended.map(|(at, _)| at),
            outcome: self.ended.map_or(0, |(_, outcome)| outcome as i32),
            opened_by: self.opened_by.iter().map(|key| key.to_string()).collect(),
            steers: self.steers.iter().map(|key| key.to_string()).collect(),
            answer: self.answer.iter().map(|key| key.to_string()).collect(),
            body: if self.detail.is_empty() {
                Vec::new()
            } else {
                wire::TurnBody {
                    detail: self.detail.into(),
                }
                .encode_to_vec()
            },
        }
    }
}

/// A turn event: its record and, for a finished turn, the items it draws.
pub fn ev_turn(record: &Record, shown: Vec<Item>) -> Msg {
    event(session_event::Of::Turn(wire::TurnEntry {
        turn: Some(record.wire()),
        shown,
    }))
}

/// A turn as an outline page carries it.
pub fn turn_entry(record: &Record, shown: Vec<Item>) -> wire::Entry {
    wire::Entry {
        of: Some(wire::entry::Of::Turn(wire::TurnEntry {
            turn: Some(record.wire()),
            shown,
        })),
    }
}

/// An item as an outline page carries it.
pub fn item_entry(item: Item) -> wire::Entry {
    wire::Entry {
        of: Some(wire::entry::Of::Item(item)),
    }
}

/// An outline page requested now, under the state's current epoch.
pub fn apply_entries(
    state: &mut SessionState,
    entries: Vec<wire::Entry>,
    exhausted: bool,
) -> Outcome {
    let epoch = state.epoch();
    apply_block(
        state,
        Msg::Entries {
            entries,
            exhausted,
            epoch,
        },
    )
}

/// A page of one turn's items read now, under the state's current epoch.
pub fn apply_turn_items(
    state: &mut SessionState,
    turn: u64,
    items: Vec<Item>,
    done: bool,
) -> Outcome {
    let epoch = state.epoch();
    apply_block(
        state,
        Msg::TurnItems {
            turn,
            items,
            done,
            epoch,
        },
    )
}

/// A page requested now, under the state's current epoch.
pub fn apply_page(state: &mut SessionState, items: Vec<Item>, exhausted: bool) -> Outcome {
    let epoch = state.epoch();
    apply_checked(
        state,
        Msg::Page {
            items,
            exhausted,
            epoch,
        },
    )
}

pub fn prompt_input(kind: Kind, id: &[u8], text: &str) -> Input {
    use wire::KindInput as Of;
    let prompt = wire::PromptInput {
        text: text.into(),
        attachments: vec![],
    };
    let of = match kind {
        Kind::ClaudePty => Of::ClaudePty(wire::ClaudePtyInput {
            of: Some(wire::claude_pty_input::Of::Prompt(prompt)),
        }),
        Kind::ClaudeSdk => Of::ClaudeSdk(wire::ClaudeSdkInput {
            of: Some(wire::claude_sdk_input::Of::Prompt(prompt)),
        }),
        _ => Of::Codex(wire::CodexInput {
            of: Some(wire::codex_input::Of::Prompt(prompt)),
        }),
    };
    Input::new(id.to_vec(), of)
}

pub fn answer_input(kind: Kind, id: &[u8], ask_key: &str) -> Input {
    use wire::KindInput as Of;
    let answer = wire::ClaudeAnswer {
        ask_key: ask_key.into(),
        of: None,
    };
    let of = match kind {
        Kind::ClaudePty => Of::ClaudePty(wire::ClaudePtyInput {
            of: Some(wire::claude_pty_input::Of::Answer(answer)),
        }),
        Kind::ClaudeSdk => Of::ClaudeSdk(wire::ClaudeSdkInput {
            of: Some(wire::claude_sdk_input::Of::Answer(answer)),
        }),
        _ => Of::Codex(wire::CodexInput {
            of: Some(wire::codex_input::Of::Answer(wire::CodexAnswer {
                ask_key: ask_key.into(),
                of: Some(wire::codex_answer::Of::Approve(
                    wire::CodexDecision::Approve as i32,
                )),
            })),
        }),
    };
    Input::new(id.to_vec(), of)
}

pub fn send_now_input(kind: Kind, id: &[u8], target: &[u8]) -> Input {
    use wire::KindInput as Of;
    let now = wire::SendQueuedNow {
        queued_input_id: target.to_vec(),
    };
    let of = match kind {
        Kind::ClaudePty => Of::ClaudePty(wire::ClaudePtyInput {
            of: Some(wire::claude_pty_input::Of::SendNow(now)),
        }),
        Kind::ClaudeSdk => Of::ClaudeSdk(wire::ClaudeSdkInput {
            of: Some(wire::claude_sdk_input::Of::SendNow(now)),
        }),
        _ => Of::Codex(wire::CodexInput {
            of: Some(wire::codex_input::Of::SendNow(now)),
        }),
    };
    Input::new(id.to_vec(), of)
}

pub fn accepted(queued: bool) -> InputOutcome {
    InputOutcome::Reply(SendInputResponse {
        of: Some(wire::send_input_response::Of::Accepted(wire::Accepted {
            queued,
        })),
    })
}

pub fn rejected(refusal: wire::Refusal) -> InputOutcome {
    InputOutcome::Reply(SendInputResponse {
        of: Some(wire::send_input_response::Of::Rejected(wire::Rejected {
            refusal: refusal as i32,
            detail: None,
        })),
    })
}

/// Every held row's projection: what a view reads for it, including the
/// item drawn on its row.
pub fn projection(transcript: &Transcript) -> Vec<(String, String)> {
    transcript
        .iter()
        .map(|held| {
            // A step reads differently once its turn has ended.
            let ended = matches!(held.class, ItemClass::Tool(_))
                && transcript.turn_ended_after(held.item.order);
            // And once its turn's record is held, by whether it ended.
            let record = transcript.turn(held.item.turn).map(|turn| turn.finished());
            let row = format!(
                "{:?}|{:?}|{ended}|{record:?}",
                held,
                transcript.run_at(held.item.order)
            );
            (held.item.key.clone(), row)
        })
        .collect()
}

/// Checks the invariants every update must keep: the run index equals a
/// rebuild; the changed set names exactly the rows that differ; and the
/// state and the message read back from the form a dump carries them in as
/// themselves, so a dump's replay starts where the client stood.
pub fn apply_checked(state: &mut SessionState, msg: Msg) -> Outcome {
    let before = projection(state.transcript());
    assert_eq!(
        &SessionState::from_wire(state.to_wire()).expect("a session reads back"),
        state,
        "the session does not read back from its dump form before {msg:?}"
    );
    assert_eq!(
        Msg::from_wire(msg.to_wire()).expect("a message reads back"),
        msg,
        "the message does not read back from its dump form"
    );
    let outcome = state.update(msg.clone());
    let after = projection(state.transcript());
    assert_eq!(
        state.transcript().runs(),
        &RunIndex::rebuild(state.transcript()),
        "run index drifted from a rebuild after {msg:?}"
    );

    let mut differs: Vec<String> = Vec::new();
    for (key, row) in &after {
        if before.iter().find(|(k, _)| k == key).map(|(_, r)| r) != Some(row) {
            differs.push(key.clone());
        }
    }
    for (key, _) in &before {
        if !after.iter().any(|(k, _)| k == key) {
            differs.push(key.clone());
        }
    }
    let mut changed = outcome.changed.clone();
    changed.sort();
    differs.sort();
    assert_eq!(changed, differs, "changed keys wrong after {msg:?}");
    outcome
}

/// [`apply_checked`], and the block invariant after it: orders contiguous
/// and every index naming only held rows.
pub fn apply_block(state: &mut SessionState, msg: Msg) -> Outcome {
    let outcome = apply_checked(state, msg.clone());
    if let Err(broken) = state.transcript().check() {
        panic!("block invariant broken after {msg:?}: {broken}");
    }
    outcome
}

/// One line per held row, then the session's state.
pub fn describe(state: &SessionState) -> String {
    let mut out = String::new();
    let transcript = state.transcript();
    for held in transcript.iter() {
        let run = transcript
            .run_at(held.item.order)
            .map(|run| format!(" run[{}..{} x{}]", run.oldest, run.newest, run.steps))
            .unwrap_or_default();
        out.push_str(&format!(
            "    {:>3} {} r{} {:?} {:?}{run}\n",
            held.item.order, held.item.key, held.item.revision, held.class, held.item.text
        ));
    }
    let asks: Vec<&str> = state.open_asks().iter().map(|ask| ask.key()).collect();
    let queue: Vec<String> = state
        .queue()
        .iter()
        .map(|row| {
            format!(
                "{}{}",
                String::from_utf8_lossy(&row.entry.input_id),
                if row.steered { "(steered)" } else { "" }
            )
        })
        .collect();
    let inputs: Vec<String> = state
        .inputs()
        .iter()
        .map(|sent| format!("{}={:?}", String::from_utf8_lossy(&sent.id), sent.state))
        .collect();
    out.push_str(&format!(
        "    caught_up={} reset_pending={} composer={:?} phase={:?} asks={asks:?} queue={queue:?} inputs={inputs:?}\n",
        state.caught_up(),
        state.reset_pending(),
        state.composer(),
        state.phase(),
    ));
    out
}

/// Applies messages with the invariants checked, recording a readable
/// transcript of what the session showed after each.
pub struct Tape {
    pub state: SessionState,
    pub lines: String,
}

impl Tape {
    pub fn new(agent: Agent) -> Tape {
        let state = SessionState::new(agent, CAP);
        let mut tape = Tape {
            lines: String::new(),
            state,
        };
        tape.lines.push_str("open\n");
        tape.lines.push_str(&describe(&tape.state));
        tape
    }

    pub fn apply(&mut self, label: &str, msg: Msg) -> Outcome {
        let outcome = apply_checked(&mut self.state, msg);
        self.lines.push_str(&format!(
            "{label}  (changed {:?}{}{})\n",
            outcome.changed,
            if outcome.reloaded { ", reloaded" } else { "" },
            outcome
                .need_get
                .as_ref()
                .map(|key| format!(", get {key}"))
                .unwrap_or_default()
        ));
        self.lines.push_str(&describe(&self.state));
        outcome
    }

    pub fn print(&self, title: &str) {
        println!("== {title}\n{}", self.lines);
    }
}

/// The configuration the property tests run under: a fixed seed, so a run
/// repeats exactly unless PROPTEST_RNG_SEED names another, and no regression
/// files written beside the sources (a failure prints its shrunk input).
pub fn cases(cases: u32) -> ProptestConfig {
    let config = ProptestConfig::default();
    let rng_seed = match config.rng_seed {
        RngSeed::Random => RngSeed::Fixed(1),
        seed => seed,
    };
    ProptestConfig {
        cases,
        rng_seed,
        failure_persistence: None,
        ..config
    }
}

/// Any of the agent kinds.
pub fn kinds() -> impl Strategy<Value = Kind> {
    prop::sample::select(KINDS.to_vec())
}

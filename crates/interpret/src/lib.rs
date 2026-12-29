//! The per-kind interpreters: the only place provider facts are read and the
//! only code, besides the client's thin per-kind layer, that decodes an item
//! or snapshot body.
//!
//! An interpreter is pure. A provider fact, an input or a tick goes in; a
//! journal [`Step`] and the [`Effect`]s the agent process performs come out.
//! There is no clock (time arrives as [`Event::Tick`]), no id generation
//! (ids arrive on inputs and facts) and no I/O. The kind-neutral pieces every
//! interpreter shares live in [`Shared`]; the golden harness that replays
//! recorded and authored facts through an interpreter is `run_golden`
//! (compiled only under `test` or feature `golden`).

#![forbid(unsafe_code)]

pub mod acp;
mod ask_item;
pub mod checks;
pub mod claude;
pub mod codex;
mod describe;
#[cfg(any(test, feature = "golden"))]
mod golden;
mod launch;
mod line;
mod notice;
pub mod record;
mod requests;
pub mod ring;
mod serde_pb;
pub mod shape;
mod shared;
pub mod skeleton;
mod subagent;
pub mod unknown;
pub mod usage;

#[cfg(any(test, feature = "testkind"))]
pub mod testkind;

pub use claude::items::{FileStep, NOTEBOOK_OLD_SOURCE, file_step, tool_input};
#[cfg(any(test, feature = "golden"))]
pub use golden::{
    Committer, EndRules, FixtureInput, FixtureScript, GoldenReport, Replayed, TurnCoverage,
    UPDATE_GOLDENS_ENV, acp_input, check_invariants, claude_input, codex_input, fixture_script,
    render_item, render_steps, replay, run_golden, run_until, turn_coverage,
};
pub use launch::{Launch, PastTurn};
pub use requests::{EndWhy, KeyRef, KeyUse, OpenRequests};
pub use secret_core::RequestId;
use serde::Serialize;
use serde::de::DeserializeOwned;
pub use serde_pb::{from_hex, to_hex};
pub use shared::{
    AMUX_TOOL_SERVER, Asks, Emit, ItemDraft, OUTPUT_CAP, OpenAsk, OpenTurn, Output, Queue,
    SendOutcome, Shared, TurnCounter, Wakeup, agent_message_key, chat_title, is_attach_tool,
    is_send_tool, is_status_tool, output_cut, person, sent_message, status_working_on,
    without_terminal_codes,
};
pub use subagent::{RunEnd, Subagent, subagent_id};
use wire::{AgentSpec, Envelope, Input, SendInputResponse, Step};

/// One interpreter per agent kind.
pub trait Interpreter {
    /// Everything the interpreter holds; written as the checkpoint at facts
    /// ring rotation and resumed from on restart.
    type State: Checkpoint;

    /// The kind its items and snapshots carry.
    const KIND: wire::Kind;

    /// The state an agent starts in and the first journal frame: a Snapshot
    /// with phase starting and every field at its explicit unknown.
    fn initial(spec: &AgentSpec) -> (Self::State, Step);

    /// One event in; the step to journal and the effects to perform out.
    fn step(state: &mut Self::State, event: Event) -> Stepped;

    /// Continues a checkpointed state in the agent's next incarnation under
    /// `spec`: the spec's prompt joins the queue, what belonged to the
    /// previous provider process starts over, and every counter behind an
    /// item key carries on, so the new incarnation never reuses a key. The
    /// step it starts with re-emits every open item in full on its existing
    /// key, and the snapshot.
    fn reincarnate(state: Self::State, spec: &AgentSpec) -> (Self::State, Step);

    /// The snapshot body with every field at its explicit unknown.
    fn unknown_snapshot() -> Vec<u8>;

    /// The envelope ids of agent messages accepted but not yet consumed by
    /// the provider, in id order.
    fn pending_messages(state: &Self::State) -> Vec<Vec<u8>>;

    /// What the provider process holds that ending it now would lose or
    /// cut short: an agent suspends only while it holds nothing.
    fn holds(state: &Self::State) -> Holds;
    /// The answers of its person whose keys the agent may still use: the
    /// agent's process keeps no other key.
    fn keys_in_use(state: &Self::State) -> Vec<RequestId>;
    /// The agent's requests for a key that are not over. One with a parent
    /// isn't done while there is one.
    fn open_requests(state: &Self::State) -> OpenRequests;
    /// When the interpreter next wants a [`Event::Tick`] that no other
    /// event would bring: the agent process arms a timer for it and feeds
    /// the tick when it fires. None asks for nothing.
    fn wake_at(state: &Self::State) -> Option<i64> {
        let _ = state;
        None
    }
    /// Where the housekeeping the interpreter does on its own while the
    /// agent sits idle (an idle compaction) stands in this idle stretch:
    /// an agent suspends only once it is settled, so a suspension never
    /// cuts it short or comes before it.
    fn housekeeping(state: &Self::State) -> Housekeeping {
        let _ = state;
        Housekeeping::Settled
    }

    /// Reads an item body for goldens and invariants.
    fn describe_item(body: &[u8]) -> ItemView;

    /// What the agent's record keeps of a provider fact. No default: each
    /// kind says which reader its provider's facts need.
    fn fact_shape(fact: &Fact) -> shape::FactShape;

    /// What the agent's record keeps of a person's input: its arm, and the
    /// ask or queued input it names.
    fn input_shape(input: &Input) -> shape::InputShape;

    /// What the agent's record keeps of an item body: its arm, and whether
    /// it can still grow.
    fn item_shape(body: &[u8]) -> shape::ItemShape {
        let view = Self::describe_item(body);
        shape::ItemShape {
            arm: view.arm,
            complete: view.complete,
        }
    }

    /// What the agent's record keeps of the state: what is open and
    /// pending, by key.
    fn structure(state: &Self::State) -> shape::Structure;

    /// Reads a snapshot for goldens and invariants: its body, and what
    /// every kind says on the envelope that the kind's line prints.
    fn describe_snapshot(snapshot: &wire::Snapshot) -> SnapshotView;

    /// The wire input an authored fixture's input stands for. None for an
    /// input this kind has no arm for.
    #[cfg(any(test, feature = "golden"))]
    fn fixture_input(input_id: Vec<u8>, input: &FixtureInput) -> Option<Input>;

    /// Turns a recorded provider corpus into events, for recorded fixtures.
    /// A recording knows a provider subagent only by the provider's id for
    /// it, so a person's input to one comes back as [`Event::ChildInput`]
    /// whose `agent_id` is that id's UTF-8: the harness addresses it under
    /// the fixture's agent, as it does an authored `child_input`.
    #[cfg(any(test, feature = "golden"))]
    fn recording(format: &str, bytes: &[u8]) -> Result<Vec<Event>, String> {
        let _ = bytes;
        Err(format!(
            "{:?} has no reader for recordings in format {format:?}",
            Self::KIND
        ))
    }
}

/// What a provider process holds that ending it would lose or cut short,
/// as its interpreter last tracked it: what keeps an idle agent from
/// suspending.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Holds {
    /// Jobs it runs in the background, which a kill would end or orphan.
    pub background_jobs: usize,
    /// What its person allowed that amux is doing for it, which ends with the
    /// agent's process. What only waits for them does not count: the answer
    /// starts the next process.
    pub requests: usize,
    /// Subagents it runs as threads of its own (Codex's), which a kill
    /// would end.
    pub subagents: usize,
    /// A background job ended between turns, and the provider reports it
    /// in a turn of its own that has not started yet.
    pub turn_owed: bool,
    /// Wake-ups it scheduled and has not run, which live only in the
    /// process.
    pub wakeups: usize,
    /// amux granted it something for the rest of its session, which no
    /// resume restores.
    pub session_grant: bool,
    /// The provider cannot reopen its conversation in a new process, so
    /// ending this one ends the conversation (an ACP agent that offers
    /// neither to resume nor to load a session).
    pub unresumable: bool,
    /// The first message waits for it to open its conversation, which it does
    /// once its person has signed in.
    pub opening: bool,
}

impl Holds {
    /// Nothing that ending the process would lose or cut short.
    pub fn nothing(&self) -> bool {
        *self == Holds::default()
    }
}

/// The housekeeping an interpreter does on its own in an idle stretch, an
/// idle compaction, as it stands. It runs at most once a stretch, and a
/// stretch ends only with the agent's next turn: once settled, it stays
/// settled until then.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Housekeeping {
    /// It starts at this time, by the interpreter's clock, if the agent is
    /// still idle then. The interpreter's [`Interpreter::wake_at`] asks to
    /// hear that time.
    Due { at_ms: i64 },
    /// It runs.
    Running,
    /// Nothing more this stretch: it ran, or there is nothing worth doing
    /// (a small conversation, a cache that has gone cold or is not one that
    /// would outlive the wait).
    Settled,
}

/// What an interpreter consumes. One event is in hand at a time, so the
/// input variant's size costs nothing worth a box.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Fact(Fact),
    /// A person's input, its body as the client encoded it. The reply is
    /// keyed by its input id.
    Input(Input),
    /// A person's input to one of the provider subagents this agent's
    /// provider runs, named by the subagent's agent id
    /// ([`subagent_id`]): an input of this agent's kind, which is the
    /// subagent's (an answer to one of its asks, or a stop of one of its
    /// jobs from its chat), or the daemon's kind-neutral stop of one of its
    /// jobs. The interpreter answers the provider for the subagent; the
    /// reply is keyed by `input_id`, as for [`Event::Input`].
    ChildInput {
        agent_id: Vec<u8>,
        input_id: Vec<u8>,
        of: wire::child_input::Of,
    },
    /// An agent message with the envelope its daemon set: who it is from
    /// is the daemon's word, never a client's. The reply is keyed by the
    /// envelope id.
    AgentMessage(Envelope),
    /// News of what the agent asks its person to allow. An answer's reply is
    /// keyed by the request's id.
    Request(wire::request_news::Of),
    /// The daemon's word that the agent was renamed, which ends its title.
    /// Codex's thread takes the name, so Codex's own app shows what amux
    /// does.
    Rename {
        name: String,
    },
    /// The clock, as a fact: the agent process sends one before each event
    /// whose time matters, and when the time [`Interpreter::wake_at`] asked
    /// for comes.
    Tick {
        at_ms: i64,
    },
    /// The provider's process ended on its own: its exit code, or on
    /// Unix the signal that ended it.
    ProviderExit {
        code: Option<i32>,
        signal: Option<i32>,
    },
    /// The grace after ctl.sock closed ran out with no daemon back: the
    /// agent drains. The interpreter writes a daemon-lost boundary.
    DaemonLost,
    /// A stop from the daemon: the running turn is cancelled the
    /// provider's own way, as the interrupt input does, before the agent
    /// exits. A kill reaches no interpreter.
    StopRequested,
    /// The provider's program was signed in to since it said it is not. One
    /// that opens no session without a sign-in is asked for it again, so what
    /// waits for the session goes by itself.
    SignedIn,
    /// The agent process is ending this incarnation for `cause` (a drain,
    /// a stop, the one-shot rule): the final boundary, open asks closed.
    /// The provider's own exit that follows is not reported.
    Exiting(wire::IncarnationEnd),
    /// What the agent's folder says about its repository, read by the agent
    /// process at start and at each turn end; None outside a repository.
    Git(Option<wire::Git>),
    /// What an [`Effect::ReadPicture`] found: the picture, stored as a blob,
    /// or none where there was no picture to read.
    Picture {
        item: String,
        picture: Option<wire::BlobRef>,
    },
}

/// One provider fact exactly as it arrived; what the facts ring records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub channel: Channel,
    pub payload: Vec<u8>,
}

/// Where a fact came from. Each kind reads the channels its provider has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// A line of stream-JSON from Claude's stdout.
    Stream,
    /// A JSON-RPC message from the Codex app server, or from an ACP agent.
    Rpc,
    /// What the agent process itself observed about the provider it
    /// launched: for Claude, that it withheld amux's tool server.
    Agent,
}

/// A step's output.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stepped {
    pub step: Step,
    pub effects: Vec<Effect>,
    /// The agent changed files in its folder.
    pub changed_files: bool,
    /// The first of [`checks::CHECKS`] the step broke.
    pub broken: Option<checks::Violation>,
}

/// What the agent process does on an interpreter's behalf, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Bytes to the provider's one input channel, its stdin.
    ProviderWrite(Vec<u8>),
    /// The verdict on an input or an agent message, keyed by the input id
    /// or the envelope id: the daemon relays an input's as the SendInput
    /// reply and settles a message's delivery by it.
    Reply {
        input_id: Vec<u8>,
        verdict: SendInputResponse,
    },
    /// Hand an agent message to the provider's own injection channel: its
    /// envelope id, the text the model reads, label and all, and a
    /// message's attachments.
    Inject {
        id: Vec<u8>,
        text: String,
        attachments: Vec<wire::Attachment>,
    },
    /// What the agent's process does with its person's keys.
    Key(KeyUse),
    /// The agent process should exit with this cause.
    Exit { cause: String },
    /// The provider runs but never got going, in these words: it did not
    /// answer the requests that open its conversation in time. The agent
    /// process kills it and ends the incarnation as one whose provider
    /// could not be started.
    Unstarted { why: String },
    /// A line for the agent's own log, which a debug report carries:
    /// something the provider said that is for amux's developers and no
    /// client draws.
    Log { line: String },
    /// Write `bytes` to the agent's blob directory as `blobs/<hex of
    /// hash>`, the SHA-256 of the bytes: an image the model read, which an
    /// item in this step references, or the encoded `wire::Catalogue` the
    /// snapshot in this step names. The agent process writes it before it
    /// journals the step.
    WriteBlob { hash: Vec<u8>, bytes: Vec<u8> },
    /// Read the picture at `path`, which the provider's item `item` says it
    /// generated, and store it as a blob. The answer is [`Event::Picture`],
    /// before anything else the interpreter is fed: the item is written
    /// again with it, which a finished turn's items never are.
    ReadPicture { item: String, path: String },
    /// Claude: a user message on stdin carrying `uuid`, which
    /// Claude echoes on everything it reports about the message. The agent
    /// process encodes the attachments as content blocks.
    UserMessage {
        uuid: String,
        text: String,
        attachments: Vec<wire::Attachment>,
    },
    /// The provider's conversation is now `id` (Claude's session, Codex's
    /// thread, an ACP agent's session), which the next incarnation resumes
    /// (and, for Claude, later user messages name).
    ProviderSession { id: String },
    /// Codex: a `turn/start`, `turn/steer` or `thread/inject_items`
    /// request whose input carries attachments. The agent process appends
    /// each attachment as a Codex input item (an image blob by its path in
    /// the agent's blob directory, inline text and files as text; an
    /// injected message's as its element) and writes the request.
    CodexTurnInput {
        request: Vec<u8>,
        attachments: Vec<wire::Attachment>,
    },
    /// An ACP agent: a `session/prompt` request whose prompt carries
    /// attachments. The agent process appends each attachment to the
    /// request's prompt as a content block where the agent takes it, as
    /// `takes` says (an image blob as an image block, a file as an embedded
    /// resource), each after the element that names its file, and writes
    /// the request.
    AcpPrompt {
        request: Vec<u8>,
        attachments: Vec<wire::Attachment>,
        takes: acp::Takes,
    },
}

/// An item body as the harness and goldens read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemView {
    /// The body's oneof arm; a key never changes arm.
    pub arm: String,
    /// No append may follow.
    pub complete: bool,
    /// A one-line rendering for goldens.
    pub text: String,
}

/// A snapshot body as the harness and goldens read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotView {
    /// Open asks as (ask key, item key).
    pub asks: Vec<(String, String)>,
    pub text: String,
}

/// Interpreter state that can be written at ring rotation and resumed.
pub trait Checkpoint: Serialize + DeserializeOwned + Sized {
    /// The state to continue from and the step a resume starts with: every
    /// open item in full on its existing key, and the snapshot.
    fn resume(self) -> (Self, Step);
}

pub fn encode_checkpoint<S: Checkpoint>(state: &S) -> Vec<u8> {
    serde_json::to_vec(state).expect("interpreter state serializes")
}

pub fn decode_checkpoint<S: Checkpoint>(bytes: &[u8]) -> Result<S, serde_json::Error> {
    serde_json::from_slice(bytes)
}

/// SendInput verdicts.
pub mod reply {
    use wire::{Accepted, Refusal, Rejected, SendInputResponse, send_input_response};

    pub fn accepted(queued: bool) -> SendInputResponse {
        SendInputResponse {
            of: Some(send_input_response::Of::Accepted(Accepted {
                queued,
                repeated: false,
            })),
        }
    }

    /// An input accepted before, which came again.
    pub fn repeated(queued: bool) -> SendInputResponse {
        SendInputResponse {
            of: Some(send_input_response::Of::Accepted(Accepted {
                queued,
                repeated: true,
            })),
        }
    }

    pub fn rejected(refusal: Refusal) -> SendInputResponse {
        refused(Rejected {
            refusal: refusal as i32,
            detail: None,
        })
    }

    /// A refusal that may carry the interpreter's or provider's own words.
    pub fn refused(rejected: Rejected) -> SendInputResponse {
        SendInputResponse {
            of: Some(send_input_response::Of::Rejected(rejected)),
        }
    }
}

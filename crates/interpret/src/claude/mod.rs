//! Claude: headless `claude -p` speaking stream-JSON. The
//! facts are the lines Claude writes to stdout, events and control
//! requests alike, and the process's exit. Text, thinking and tool input
//! stream; asks arrive as named control requests, so nothing is inferred.
//!
//! Every user message the interpreter hands to Claude carries a uuid made
//! from its input or envelope id. Claude echoes it on the message's replay,
//! on its `command_lifecycle` frames and as its transcript row's uuid, so a
//! reflection is matched to what was sent by id; several messages written
//! while a turn runs fold into that turn, so arrival order would mismatch
//! them (Claude 2.1.282, probed).
//!
//! What the agent offers comes from Claude, never from a client catalogue:
//! the answer to the agent process's `initialize` request lists the models
//! (each with its effort levels) and the slash commands, and every later
//! snapshot carries them.

pub(crate) mod answers;
pub(crate) mod conversation;
mod facts;
pub(crate) mod items;
#[cfg(any(test, feature = "golden"))]
mod recording;
mod streamed;
mod subagents;
pub mod usage;

use std::collections::{BTreeMap, BTreeSet};

use answers::{Answer, AnswerShape, Decided};
use claude_protocol::stream::control::{
    ApplyFlagSettingsRequest, InterruptRequest, SetModelRequest, SetPermissionModeRequest,
};
use claude_protocol::stream::{
    self as claude_stream, ControlRequest, ControlRequestBody, ControlResponse, FlagSettings,
    GenerateSessionTitleRequest, PermissionMode, PermissionResult, PermissionUpdate,
    PermissionUpdateDestination,
};
use conversation::{MainThread, SubagentThread, Thread as _};
use items::{
    Jobs, Task, Verdict, agent_message_item, boundary_item, context_meter, item_body, launch_arg,
    task_list,
};
use prost::Message as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use wire::{
    AgentSpec, AskClosed, ClaudeAnswer, ClaudeAsk, ClaudeSnapshot, Envelope, Input, KindInput,
    OfferedCommand, OfferedModel, Refusal, SignIn, Step, ToolServer, claude_answer, claude_input,
    claude_item,
};

use crate::{
    Checkpoint, Effect, Emit, Event, Interpreter, ItemDraft, ItemView, Shared, SnapshotView,
    Stepped, ask_item, serde_pb, unknown,
};
#[cfg(any(test, feature = "golden"))]
use crate::{FixtureInput, claude_input};

/// The interpreter for kind `claude`.
pub struct Claude;

/// The one fact the agent process tells the interpreter about the Claude
/// it launched, on the agent channel (amux's own fact, not Claude's): it
/// launched Claude without amux's tool server, which an organization's
/// managed MCP config forbids. Written `{"type":"tools_withheld"}`.
const TOOLS_WITHHELD: &str = "tools_withheld";

/// An agent-channel fact, read by its `type`.
#[derive(Debug, Serialize, Deserialize)]
struct AgentFact {
    #[serde(rename = "type")]
    kind: String,
}

/// The fact that Claude was launched without amux's tool server because
/// the organization manages its MCP servers.
pub fn tools_withheld_fact() -> Vec<u8> {
    serde_json::to_vec(&AgentFact {
        kind: TOOLS_WITHHELD.to_owned(),
    })
    .expect("an agent fact serializes")
}

/// Whether an agent-channel payload is [`tools_withheld_fact`].
fn is_tools_withheld(payload: &[u8]) -> bool {
    serde_json::from_slice::<AgentFact>(payload).is_ok_and(|fact| fact.kind == TOOLS_WITHHELD)
}

/// The uuid a user message for this input or envelope id carries. Claude
/// wants a well-formed uuid, so the id's first sixteen bytes (zero padded)
/// get version 4 and the RFC 4122 variant; the interpreter remembers the
/// mapping rather than reversing it.
pub fn client_uuid(id: &[u8]) -> String {
    let mut bytes = [0u8; 16];
    for (slot, byte) in bytes.iter_mut().zip(id) {
        *slot = *byte;
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = crate::to_hex(&bytes);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// A message handed to Claude, awaiting or past its reflection.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Client {
    #[serde(with = "serde_pb::bytes")]
    id: Vec<u8>,
    /// An agent message, which leaves the pending set when Claude takes it.
    message: bool,
}

/// A call as its stream frames report it: Claude keeps nothing
/// beside what is drawn.
type Tool = items::Tool<()>;

/// One subagent Claude's Agent tool started, by Claude's id for it (its
/// task id, the `agent_id` on its frames and asks). Kept after it ends:
/// Claude's model can continue it, and a continuation names the call that
/// first started it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Sub {
    /// The Agent call that first started it.
    call: String,
    /// The subagent whose chat holds that call, for a nested one; None for
    /// one the agent's own conversation started.
    parent: Option<String>,
    /// What Claude calls its task, the row's title.
    title: String,
    started_at_ms: i64,
    /// Its start is written and its end is not.
    running: bool,
    /// A stop was sent and Claude has not said it ended.
    stopping: bool,
    /// Claude's refusal of the last stop.
    stop_error: String,
    /// The prompt its latest run's `task_started` drew, until Claude
    /// streams the same text as the subagent's own prompt, which is then not
    /// drawn again.
    #[serde(default)]
    prompt_drawn: Option<String>,
    conversation: conversation::Conversation,
}

/// What answering an ask needs beyond the wire Ask.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct AskMeta {
    tool_use_id: String,
    input: String,
    /// Each offered scope choice as Claude sent it, to send back.
    suggestions: Vec<String>,
    shape: AnswerShape,
    /// The subagent that asked; None for the main thread.
    agent: Option<String>,
    #[serde(default)]
    opened_at_ms: i64,
}

/// A control request the interpreter sent, awaiting its response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Request {
    Interrupt,
    Model(Option<String>),
    Mode {
        mode: String,
        #[serde(default)]
        remember: bool,
    },
    /// None clears the session's own effort, back to the settings'.
    Effort(Option<String>),
    /// What Claude applied: the effort it runs at, which a model change
    /// can also move.
    Settings,
    /// A stop for one background job, by its task id.
    StopJob(String),
    /// A title for the session.
    Title,
}

/// A shell call whose input Claude is still writing: its id and the
/// input's JSON as far as it has arrived.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct StreamingCall {
    id: String,
    name: String,
    json: String,
}

/// A subagent or background task Claude reports.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct TaskState {
    at_ms: i64,
    description: String,
    state: i32,
    tool_key: String,
    /// A shell Claude runs as a task: a background job, never a subagent.
    shell: bool,
    /// It runs in the background, past the call that started it: its
    /// notification is an item of its own.
    #[serde(default)]
    background: bool,
}

/// Everything the Claude interpreter holds; its checkpoint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    shared: Shared<wire::ClaudeAsk>,
    /// A title request is out or has been answered with a title; a prompt
    /// asks only while neither holds.
    title_asked: bool,
    incarnation: u32,
    session: Option<String>,
    model: Option<String>,
    /// The offered model amux last chose, which names the running one
    /// while it stands for it.
    chosen_model: Option<String>,
    effort: Option<String>,
    /// Claude's permission mode, as its permission and whether it plans.
    #[serde(default)]
    mode: items::ClaudeMode,
    /// The models that take the auto permission, once Claude listed its
    /// models.
    auto_models: Option<Vec<String>>,
    /// Launched allowing the never-ask permission.
    never_ask: bool,
    /// The folder Claude was launched in, which it may work in without
    /// being granted it.
    folder: String,
    /// The models the initialize response offers and the commands Claude
    /// last listed: the catalogue.
    #[serde(with = "serde_pb::msgs")]
    models: Vec<OfferedModel>,
    #[serde(with = "serde_pb::msgs")]
    commands: Vec<OfferedCommand>,
    inits: u32,
    exited: bool,
    clients: BTreeMap<String, Client>,
    /// The uuids of the messages amux handed Claude that no result has
    /// answered yet.
    unanswered: BTreeSet<String>,
    /// The message being streamed.
    stream: Option<String>,
    /// The shell calls of the message being streamed whose input is still
    /// arriving, by block index.
    #[serde(default)]
    streaming_calls: BTreeMap<u32, StreamingCall>,
    /// Content blocks seen per assistant message, so whole blocks and
    /// streamed ones land on the same key.
    blocks: BTreeMap<String, u32>,
    tools: BTreeMap<String, Tool>,
    asks: BTreeMap<String, AskMeta>,
    /// The subagents Claude's Agent tool started, by Claude's id for each,
    /// while each runs and while a call row still waits on it; nothing of
    /// one is kept past that.
    #[serde(default)]
    subagents: BTreeMap<String, Sub>,
    /// The tasks a subagent's calls started (the shells it runs), by task
    /// id, and the subagent each is for: kept past the subagent's end
    /// until the task's own notice, which can come after it.
    #[serde(default)]
    owned_tasks: BTreeMap<String, String>,
    requests: BTreeMap<String, Request>,
    next_request: u64,
    next_boundary: u64,
    /// The boundary drawn above a prompt submitted before the init that
    /// makes it: Claude reports its init only after it reads the
    /// first message. That init fills it in.
    early_boundary: Option<String>,
    /// A chat continued from outside amux: its first prompt waits to be
    /// drawn until the chat's earlier turns are, which the agent process
    /// tells before Claude says anything.
    #[serde(default)]
    hold_opening: bool,
    /// The cleared boundary drawn at a reset, until the next init names the
    /// session it began: Claude's reset frame names an id it made up
    /// before it made the session.
    cleared: Option<String>,
    tasks: Option<Vec<Task>>,
    active_tasks: BTreeMap<String, TaskState>,
    context_tokens: Option<u64>,
    context_window: Option<u64>,
    #[serde(with = "serde_pb::msgs")]
    servers: Vec<ToolServer>,
    /// Launched without amux's tool server, by organization policy.
    tools_withheld: bool,
    #[serde(with = "serde_pb::opt_msg")]
    sign_in: Option<SignIn>,
    /// The item key of the run of failed API attempts under way.
    retry_key: Option<String>,
    /// Claude's background jobs; the shared part publishes them.
    jobs: Jobs,
    /// Tasks Claude marks ambient, its own work rather than the person's.
    ambient: std::collections::BTreeSet<String>,
    /// The newest slash command sent, which a local command's output
    /// belongs to; taken by that output.
    slash: Option<String>,
    /// A built-in command's answer drawn before Claude named its command:
    /// its key and text, for the command's replay to name it.
    synthetic: Option<(String, String)>,
    /// An interrupt was sent in the running turn.
    interrupted: bool,
    /// The main conversation's prompt cache lives an hour, as the newest
    /// request that wrote to it said; None before one has.
    #[serde(default)]
    cache_hour: Option<bool>,
    /// The `/compact` amux sent while the agent sat idle, until its result.
    #[serde(default)]
    idle_compaction: Option<IdleCompaction>,
    /// How many idle compactions this agent has sent, which names the next.
    #[serde(default)]
    idle_compactions: u64,
    /// When the main conversation last sent Claude a request, which keeps
    /// its cache alive for the hour from then.
    #[serde(default)]
    last_request_ms: Option<i64>,
}

/// How long Claude sits idle before amux compacts it, as Claude's
/// own terminal does: just inside the hour its prompt cache lives, so the
/// summary is written from the cache and the next prompt sends the summary
/// rather than the whole conversation uncached. Claude does not do
/// this itself.
const IDLE_COMPACT_AFTER_MS: i64 = 55 * 60 * 1000;
/// How long the cache lives past the last request: an idle compaction
/// later than this would read the conversation uncached, which saves
/// nothing.
const CACHE_HOUR_MS: i64 = 60 * 60 * 1000;
/// The smallest conversation Claude's terminal compacts while idle.
const IDLE_COMPACT_MIN_TOKENS: u64 = 200_000;
/// How long an idle compaction may hold the queue without its result
/// before amux stops waiting for it: a result that named no message would
/// otherwise hold it forever.
const IDLE_COMPACT_WAIT_MS: i64 = 10 * 60 * 1000;

/// The `/compact` amux sent while the agent sat idle: its uuid, which
/// Claude's result names, and when it was sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct IdleCompaction {
    uuid: String,
    at_ms: i64,
}

/// A line for Claude's stdin.
fn write(input: &claude_stream::Input) -> Effect {
    Effect::ProviderWrite(claude_stream::encode(input))
}

/// Claude commands that open an interactive screen of Claude's own
/// terminal, or change a setting a client offers directly: typed into a
/// headless agent they do nothing useful, so its catalogue leaves them out.
const TERMINAL_ONLY_COMMANDS: &[&str] = &[
    "agents",
    "auto-mode-setup",
    "color",
    "config",
    "doctor",
    "effort",
    "exit",
    "heapdump",
    "hooks",
    "ide",
    "keybindings",
    "login",
    "logout",
    "mcp",
    "memory",
    "model",
    "permissions",
    "plugin",
    "resume",
    "statusline",
    "terminal-setup",
    "theme",
    "vim",
];

/// Whether the agent's first process copies a chat from outside amux.
fn continues_outside(spec: &AgentSpec) -> bool {
    spec.fork.as_ref().is_some_and(|fork| fork.outside)
}

/// Claude's command-line arguments for an incarnation: the person's own
/// (`spec.provider_args`), then the model, permission mode and effort the
/// spec's settings choose, after the person's so that Claude, which reads a
/// repeated flag's last value, starts on the chosen ones. Claude holds plan
/// and its permission in one mode: an agent to start planning is launched
/// in plan, and the permission it planned under stays in the settings for
/// the interpreter to go back to.
pub fn launch_args(spec: &AgentSpec) -> Vec<String> {
    let settings = spec
        .config
        .as_ref()
        .and_then(|config| config.settings.clone())
        .unwrap_or_default();
    let permission_mode = match settings.mode {
        Some(mode) if mode == items::PLAN => Some(mode),
        _ => settings.permission,
    };
    let mut args = spec.provider_args.clone();
    for (flag, value) in [
        ("--model", settings.model),
        ("--permission-mode", permission_mode),
        ("--effort", settings.effort),
    ] {
        if let Some(value) = value {
            args.extend([flag.to_owned(), value]);
        }
    }
    args
}

/// What Claude offers on a host with no agent running, from its initialize
/// answer, and what a new agent would start with by Claude's own settings,
/// from that and `applied`. Never-ask is listed: a new agent can be created
/// allowing it.
pub fn host_catalogue(
    initialized: &claude_protocol::stream::InitializationResult,
    applied: Option<&claude_protocol::stream::init::AppliedSettings>,
) -> wire::Catalogue {
    use items::{auto_models, offered_commands, offered_models, permissions};
    wire::Catalogue {
        models: offered_models(&initialized.models),
        commands: offered_commands(&initialized.commands),
        permissions: permissions(Some(&auto_models(&initialized.models)), true),
        modes: items::modes(),
        new_agent: Some({
            // A person whose Claude starts planning starts a new agent
            // planning, with Claude's ordinary permission to go back to.
            let mut mode = items::ClaudeMode::default();
            if let Some(current) = &initialized.current_permission_mode {
                mode.seen(current.as_str());
            }
            wire::AgentSettings {
                model: applied.and_then(|applied| applied.model.clone()),
                effort: applied.and_then(|applied| applied.effort.clone()),
                permission: mode.permission.clone(),
                mode: mode.planning.then(|| items::PLAN.to_owned()),
            }
        }),
        ..Default::default()
    }
}

impl State {
    /// The kind-neutral state: the agent process reads the pending
    /// agent-message set and quiescence from here.
    pub fn shared(&self) -> &Shared<ClaudeAsk> {
        &self.shared
    }

    fn new(spec: &AgentSpec) -> Self {
        let launched = launch_args(spec);
        Self {
            shared: Shared::new(spec, Claude::KIND),
            title_asked: false,
            incarnation: spec.incarnation,
            session: None,
            model: None,
            chosen_model: launch_arg(&launched, "--model"),
            // The launch argument until Claude says what it applied.
            effort: launch_arg(&launched, "--effort"),
            mode: items::ClaudeMode::at_launch(
                &launched,
                spec.config
                    .as_ref()
                    .and_then(|config| config.settings.as_ref()),
            ),
            auto_models: None,
            never_ask: true,
            folder: spec.folder.clone(),
            models: Vec::new(),
            commands: Vec::new(),
            inits: 0,
            exited: false,
            hold_opening: continues_outside(spec),
            clients: BTreeMap::new(),
            unanswered: BTreeSet::new(),
            stream: None,
            streaming_calls: BTreeMap::new(),
            blocks: BTreeMap::new(),
            tools: BTreeMap::new(),
            asks: BTreeMap::new(),
            subagents: BTreeMap::new(),
            owned_tasks: BTreeMap::new(),
            requests: BTreeMap::new(),
            next_request: 0,
            next_boundary: 0,
            early_boundary: None,
            cleared: None,
            tasks: None,
            active_tasks: BTreeMap::new(),
            context_tokens: None,
            context_window: None,
            servers: Vec::new(),
            tools_withheld: false,
            sign_in: None,
            retry_key: None,
            jobs: Jobs::default(),
            slash: None,
            synthetic: None,
            ambient: Default::default(),
            interrupted: false,
            cache_hour: None,
            idle_compaction: None,
            idle_compactions: 0,
            last_request_ms: None,
        }
    }

    /// When an idle compaction falls due: the conversation is big enough,
    /// on the hour-long cache, and the agent has done nothing since its
    /// last turn. None once the cache has run out.
    fn idle_compact_at(&self) -> Option<i64> {
        if let Some(sent) = &self.idle_compaction {
            return self
                .shared
                .is_housekeeping()
                .then_some(sent.at_ms + IDLE_COMPACT_WAIT_MS);
        }
        let big = self
            .context_tokens
            .is_some_and(|tokens| tokens >= IDLE_COMPACT_MIN_TOKENS);
        if !big || self.cache_hour != Some(true) || self.session.is_none() {
            return None;
        }
        let last = self.last_request_ms?;
        let at = self.shared.idle_wake(last, IDLE_COMPACT_AFTER_MS)?;
        (self.shared.now_ms() < last + CACHE_HOUR_MS).then_some(at)
    }

    /// Sends `/compact` when an idle compaction is due. It is no person's
    /// prompt: nothing draws it, and no turn starts or ends for it.
    fn compact_if_idle(&mut self, emit: &mut Emit) {
        let now = self.shared.now_ms();
        if self.idle_compact_at().is_none_or(|at| at > now) {
            return;
        }
        if let Some(sent) = self.idle_compaction.take() {
            // No result yet: the queue stops waiting, and a result that
            // comes later answers nothing of anybody's.
            self.unanswered.remove(&sent.uuid);
            return self.shared.housekeeping_ended();
        }
        self.shared.housekeeping_started();
        self.idle_compactions += 1;
        let uuid = client_uuid(format!("idle-compact:{}", self.idle_compactions).as_bytes());
        self.unanswered.insert(uuid.clone());
        self.idle_compaction = Some(IdleCompaction {
            uuid: uuid.clone(),
            at_ms: now,
        });
        emit.effect(Effect::UserMessage {
            uuid,
            text: "/compact".into(),
            attachments: Vec::new(),
        });
    }

    /// Whether Claude takes auto mode on this session's model. Claude lists
    /// its models by alias (`sonnet`, `opus[1m]`) and names the running one
    /// by id (`claude-sonnet-5`), so an alias names every id that holds it;
    /// before any model is named, the default one is running.
    fn offers_auto(&self) -> bool {
        let Some(models) = &self.auto_models else {
            return false;
        };
        let running = self.chosen_model.as_deref().or(self.model.as_deref());
        models.iter().any(|value| match running {
            None => value == "default",
            Some(running) => {
                let alias = value.trim_end_matches("[1m]");
                running.trim_end_matches("[1m]") == alias
                    || (alias != "default" && running.contains(alias))
            }
        })
    }

    /// The permissions Claude offers this session.
    fn permissions(&self) -> Vec<wire::OfferedPermission> {
        items::permissions(self.auto_models.as_deref(), self.never_ask)
    }

    /// Says on the snapshot's envelope what every kind says the same way.
    fn report(&mut self) {
        let model_name = crate::shared::model_name(
            self.model.as_deref(),
            self.chosen_model.as_deref(),
            &self.models,
            wire::agents::model_name,
        );
        self.shared.report(crate::shared::Report {
            model: self.model.as_deref(),
            effort: self.effort.as_deref(),
            permission: self.mode.permission.as_deref(),
            mode: self.mode.mode(),
            model_name,
            sign_in: self.sign_in.clone(),
            conversation: self.session.as_deref(),
            context: Some(context_meter(self.context_tokens, self.context_window)),
            tool_servers: if self.tools_withheld {
                items::amux_tools_withheld(self.servers.clone())
            } else {
                self.servers.clone()
            },
        });
    }

    fn body(&self) -> Vec<u8> {
        ClaudeSnapshot {
            asks: self.shared.asks().open_asks().to_vec(),
            tasks: Some(task_list(&self.tasks)),
            // A subagent is an agent of its own, drawn by its own row.
            active_tasks: self
                .active_tasks
                .iter()
                .filter(|(id, task)| {
                    task.state == wire::TaskState::Running as i32
                        && !task.shell
                        && !self.subagents.contains_key(*id)
                })
                .map(|(id, task)| task.to_wire(id))
                .collect(),
        }
        .encode_to_vec()
    }

    fn next_request_id(&mut self, request: Request) -> String {
        self.next_request += 1;
        let id = format!("amux-{}", self.next_request);
        self.requests.insert(id.clone(), request);
        id
    }

    fn control_request(&mut self, emit: &mut Emit, request: Request, body: ControlRequestBody) {
        let id = self.next_request_id(request);
        emit.effect(write(&claude_stream::Input::ControlRequest(
            ControlRequest::new(id, body),
        )));
    }

    /// Asks Claude to title the session from the first prompt that says
    /// what it is about. Claude's own interactive interface does this by
    /// itself.
    fn ask_title(&mut self, emit: &mut Emit, prompt: &str) {
        let Some(prompt) = crate::shared::titled_by(prompt) else {
            return;
        };
        if self.title_asked || !self.shared.wants_title() {
            return;
        }
        self.title_asked = true;
        self.control_request(
            emit,
            Request::Title,
            ControlRequestBody::GenerateSessionTitle(GenerateSessionTitleRequest {
                description: prompt.to_owned(),
                persist: true,
                extensions: Default::default(),
            }),
        );
    }

    // --- inputs ----------------------------------------------------------

    /// Gives the model what amux itself has to say.
    fn tell(&mut self, emit: &mut Emit, said: Vec<Envelope>) {
        for envelope in said {
            let from = emit.effects().len();
            self.agent_message(emit, envelope);
            emit.answers_nobody(from);
        }
    }

    fn agent_message(&mut self, emit: &mut Emit, envelope: Envelope) {
        let id = envelope.id.clone();
        if self.shared.message_repeated(emit, &id) {
            return;
        }
        self.shared.message_accepted(envelope);
        self.hand_messages(emit);
        self.shared.accept(emit, &id, true);
    }

    /// Hands Claude the messages waiting for it, once it takes input.
    fn hand_messages(&mut self, emit: &mut Emit) {
        for envelope in self.shared.messages_to_hand() {
            self.hand_message(emit, &envelope);
        }
    }

    /// An immediate hand-off to Claude's own queue: a message sent while a
    /// turn runs folds into it.
    fn hand_message(&mut self, emit: &mut Emit, envelope: &Envelope) {
        self.boundary_above_prompt(emit);
        let item = agent_message_item(&mut self.shared, envelope);
        self.clients.insert(
            client_uuid(&envelope.id),
            Client {
                id: envelope.id.clone(),
                message: true,
            },
        );
        self.unanswered.insert(client_uuid(&envelope.id));
        self.shared.message_handed();
        emit.effect(Effect::Inject {
            id: envelope.id.clone(),
            text: crate::shared::carried(envelope),
            attachments: item.attachments.clone(),
        });
        let key = item.key.clone();
        self.shared.item(emit, item);
        items::input_written(&mut self.shared, &key);
    }

    fn input(&mut self, emit: &mut Emit, input: Input) {
        let id = input.input_id.clone();
        if self.shared.input_repeated(emit, &id) {
            return;
        }
        // Another kind's input, or an arm a newer client sends that this
        // version cannot read.
        let arm = match input.decode_body() {
            Some(KindInput::Claude(wire::ClaudeInput { of: Some(arm) })) => arm,
            _ => return self.shared.reject(emit, &id, Refusal::Unsupported),
        };
        match arm {
            claude_input::Of::Prompt(prompt) => {
                if self.shared.refuse_unreadable(emit, &id, &prompt) {
                    return;
                }
                self.dismiss_plan(emit);
                if let Some(entry) = self.shared.admit_prompt(emit, &id, prompt) {
                    self.submit(emit, entry);
                }
            }
            claude_input::Of::Withdraw(withdraw) => {
                self.shared.withdraw(emit, &id, &withdraw.queued_input_id)
            }
            claude_input::Of::StopJob(stop) => self.stop_job(emit, &id, &stop.key, None),
            claude_input::Of::SendNow(send) => {
                let running = self.shared.is_busy();
                if let Some(entry) = self
                    .shared
                    .send_now(emit, &id, &send.queued_input_id, running)
                {
                    let uuid = client_uuid(&entry.input_id);
                    let text = entry.text.clone();
                    self.clients.insert(
                        uuid.clone(),
                        Client {
                            id: entry.input_id,
                            message: false,
                        },
                    );
                    self.unanswered.insert(uuid.clone());
                    let prompt = text.clone();
                    emit.effect(Effect::UserMessage {
                        uuid,
                        text,
                        attachments: entry.attachments,
                    });
                    self.ask_title(emit, &prompt);
                }
            }
            claude_input::Of::Interrupt(_) => {
                self.interrupt(emit);
                let told = self.shared.stop_asking(emit, &id);
                self.tell(emit, told);
            }
            claude_input::Of::Clear(_) => {
                let entry = wire::QueuedInput {
                    input_id: id.clone(),
                    text: "/clear".into(),
                    ..Default::default()
                };
                let prompt = wire::PromptInput {
                    text: entry.text,
                    ..Default::default()
                };
                if let Some(entry) = self.shared.admit_prompt(emit, &id, prompt) {
                    self.submit(emit, entry);
                }
            }
            claude_input::Of::Permission(permission) => {
                let offered = self
                    .permissions()
                    .iter()
                    .any(|offered| offered.value == permission.value);
                if !offered {
                    return self.shared.reject(emit, &id, Refusal::Unsupported);
                }
                // Claude holds plan and the permission in one setting, so a
                // permission chosen while planning leaves plan for it, as
                // Claude's own cycle does; a plan waiting to be decided is
                // approved with it.
                if self.leave_plan(emit, &permission.value) {
                    emit.picked_permission(permission.value);
                } else {
                    self.set_permission_mode(emit, &permission.value, true);
                }
                self.shared.accept(emit, &id, false);
            }
            claude_input::Of::Mode(mode) => {
                let planning = match mode.value.as_str() {
                    items::PLAN => true,
                    items::NOT_PLANNING => false,
                    _ => return self.shared.reject(emit, &id, Refusal::Unsupported),
                };
                if planning {
                    if !self.mode.planning {
                        self.set_permission_mode(emit, items::PLAN, false);
                    }
                } else if self.mode.planning || self.plan_ask().is_some() {
                    // Out of plan, back to the permission it planned under;
                    // a plan waiting to be decided is approved with it.
                    let back = self.mode.back().to_owned();
                    if !self.leave_plan(emit, &back) {
                        self.set_permission_mode(emit, &back, false);
                    }
                }
                self.shared.accept(emit, &id, false);
            }
            claude_input::Of::Model(model) => {
                let body = ControlRequestBody::SetModel(SetModelRequest {
                    model: model.model.clone(),
                    extensions: Default::default(),
                });
                self.control_request(emit, Request::Model(model.model), body);
                self.shared.accept(emit, &id, false);
            }
            claude_input::Of::Effort(effort) => {
                self.control_request(
                    emit,
                    Request::Effort(effort.effort.clone()),
                    ControlRequestBody::ApplyFlagSettings(ApplyFlagSettingsRequest {
                        settings: FlagSettings {
                            effort_level: Some(effort.effort),
                            extensions: Default::default(),
                        },
                        extensions: Default::default(),
                    }),
                );
                self.shared.accept(emit, &id, false);
            }
            claude_input::Of::Answer(answer) => self.answer(emit, &id, answer, None),
        }
    }

    /// Asks Claude to move to permission mode `mode`; the agent's mode
    /// follows once Claude says it did. `remember` records whether a confirmed
    /// non-plan permission should be persisted for future agents.
    fn set_permission_mode(&mut self, emit: &mut Emit, mode: &str, remember: bool) {
        self.control_request(
            emit,
            Request::Mode {
                mode: mode.to_owned(),
                remember,
            },
            ControlRequestBody::SetPermissionMode(SetPermissionModeRequest {
                mode: PermissionMode::parse(mode),
                extensions: Default::default(),
            }),
        );
    }

    /// The open plan ask, if any: its key and its call.
    fn plan_ask(&self) -> Option<(String, String)> {
        self.asks
            .iter()
            .find(|(_, meta)| {
                meta.agent.is_none() && matches!(meta.shape, AnswerShape::Plan { .. })
            })
            .map(|(key, meta)| (key.clone(), meta.tool_use_id.clone()))
    }

    /// The agent's permission once an allowance moved Claude's mode,
    /// recorded at once and confirmed by Claude's next report, so the snapshot a resume starts from says it
    /// whether or not Claude reports it before the agent suspends.
    fn moved_by(&mut self, result: &claude_protocol::stream::PermissionResult) {
        if let Some(mode) = answers::mode_set(result) {
            self.mode.seen(&mode);
        }
    }

    /// Answers the open plan ask without the person deciding it.
    fn close_plan(
        &mut self,
        emit: &mut Emit,
        key: &str,
        tool_use_id: &str,
        result: PermissionResult,
        verdict: Verdict,
    ) {
        self.asks.remove(key);
        self.shared.close_ask(key);
        if answers::for_session(&result) {
            self.shared.granted_for_session();
        }
        self.moved_by(&result);
        emit.effect(write(&claude_stream::Input::ControlResponse(
            ControlResponse::success(key, &result),
        )));
        self.decide(emit, tool_use_id, Decided::Plan(verdict));
    }

    /// A prompt typed instead of deciding the open plan: the plan is
    /// dismissed and its turn ends, so the prompt starts the next one.
    fn dismiss_plan(&mut self, emit: &mut Emit) {
        let Some((key, tool_use_id)) = self.plan_ask() else {
            return;
        };
        self.interrupted = true;
        let verdict = Verdict::of(wire::PlanVerdict::Dismissed);
        self.close_plan(emit, &key, &tool_use_id, answers::plan_dismissed(), verdict);
    }

    /// The person moved the agent out of plan while its plan waited: the
    /// plan is approved with that permission. False when no plan waited.
    fn leave_plan(&mut self, emit: &mut Emit, permission: &str) -> bool {
        let Some((key, tool_use_id)) = self.plan_ask() else {
            return false;
        };
        let input = self
            .asks
            .get(&key)
            .and_then(|meta| serde_json::from_str::<Value>(&meta.input).ok());
        let result = PermissionResult::Allow {
            updated_input: input,
            updated_permissions: Some(vec![PermissionUpdate::SetMode {
                mode: PermissionMode::parse(permission),
                destination: PermissionUpdateDestination::Session,
            }]),
            tool_use_id: None,
        };
        let verdict = Verdict::approved_for(Some(permission), self.mode.back());
        self.close_plan(emit, &key, &tool_use_id, result, verdict);
        true
    }

    /// Cancels the running turn, which also drops an open ask's tool call.
    fn interrupt(&mut self, emit: &mut Emit) {
        // A stop cancels an idle compaction too; its result ends it, and no
        // turn of anybody's was interrupted.
        if self.shared.is_housekeeping() {
            return self.control_request(
                emit,
                Request::Interrupt,
                ControlRequestBody::Interrupt(InterruptRequest::default()),
            );
        }
        if self.shared.is_busy() || !self.shared.asks().is_empty() {
            self.interrupted = true;
            self.control_request(
                emit,
                Request::Interrupt,
                ControlRequestBody::Interrupt(InterruptRequest::default()),
            );
        }
    }

    /// Hands a prompt to Claude. Its item is written now: the uuid it
    /// carries is the key Claude's own record of it uses.
    fn submit(&mut self, emit: &mut Emit, entry: wire::QueuedInput) {
        self.boundary_above_prompt(emit);
        let uuid = client_uuid(&entry.input_id);
        if entry.text.starts_with('/') {
            self.slash = Some(entry.text.clone());
        }
        self.clients.insert(
            uuid.clone(),
            Client {
                id: entry.input_id.clone(),
                message: false,
            },
        );
        self.unanswered.insert(uuid.clone());
        emit.effect(Effect::UserMessage {
            uuid: uuid.clone(),
            text: entry.text.clone(),
            attachments: entry.attachments.clone(),
        });
        self.ask_title(emit, &entry.text);
        if !self.shared.drawn_early(&entry.input_id) {
            self.prompt_row(emit, entry);
        }
    }

    /// Draws the first prompt while Claude is still starting.
    pub(super) fn draw_opening(&mut self, emit: &mut Emit) {
        if self.hold_opening {
            return;
        }
        if let Some(entry) = self.shared.opening_to_draw() {
            self.boundary_above_prompt(emit);
            self.prompt_row(emit, entry);
        }
    }

    /// The chat continued from outside amux opens with its earlier turns,
    /// before anything of this process.
    pub(super) fn earlier_turns(&mut self, emit: &mut Emit, turns: &[crate::PastTurn]) {
        for (n, turn) in turns.iter().enumerate() {
            self.shared.past_chat_titled(&[Some(&turn.prompt)]);
            self.shared.past_turn_begins(turn.started_at_ms);
            let key = format!("past:{n}:prompt");
            self.shared.item(
                emit,
                ItemDraft {
                    key: key.clone(),
                    text: turn.prompt.clone(),
                    from_person: true,
                    at_ms: Some(turn.started_at_ms),
                    body: item_body(claude_item::Kind::Prompt(wire::Prompt::default())),
                    complete: true,
                    ..Default::default()
                },
            );
            self.shared.opened_by(&key);
            if !turn.reply.trim().is_empty() {
                let (text, attachments) = crate::shared::parse_reply(turn.reply.clone());
                let key = format!("past:{n}:reply");
                self.shared.item(
                    emit,
                    ItemDraft {
                        key: key.clone(),
                        text,
                        attachments,
                        at_ms: Some(turn.ended_at_ms),
                        body: item_body(claude_item::Kind::Message(wire::Text { complete: true })),
                        complete: true,
                        ..Default::default()
                    },
                );
                self.shared.note_message(&key);
            }
            self.shared
                .past_turn_ends(turn.ended_at_ms, wire::TurnOutcome::Completed, None);
        }
    }

    /// The boundary Claude's init will fill in, written now so a prompt
    /// that goes in first is drawn below it. It is between turns: the
    /// prompt's turn may have begun already, with the prompt its first item.
    fn boundary_above_prompt(&mut self, emit: &mut Emit) {
        if self.early_boundary.is_none()
            && let Some(kind) = self.coming_boundary()
        {
            self.next_boundary += 1;
            let key = format!("boundary:{}", self.next_boundary);
            self.early_boundary_at(emit, key.clone(), kind);
            self.early_boundary = Some(key);
        }
    }

    /// The boundary drawn above a prompt that went in before Claude's
    /// init, under `key`, at `kind`: between turns, where it was first
    /// written, also when the init fills it in.
    pub(super) fn early_boundary_at(
        &mut self,
        emit: &mut Emit,
        key: String,
        kind: wire::BoundaryKind,
    ) {
        let draft = ItemDraft {
            turn: Some(0),
            ..boundary_item(key, kind, wire::IncarnationEnd::default())
        };
        self.shared.item(emit, draft);
    }

    /// A prompt's item, the first of the turn it opens when its turn has
    /// begun; one drawn while Claude starts is drawn before its turn.
    fn prompt_row(&mut self, emit: &mut Emit, entry: wire::QueuedInput) {
        let key = client_uuid(&entry.input_id);
        self.shared.item(
            emit,
            ItemDraft {
                key: key.clone(),
                from_person: self.shared.from_person(&entry),
                text: entry.text,
                attachments: entry.attachments,
                body: item_body(claude_item::Kind::Prompt(
                    self.shared.prompt(&entry.input_id),
                )),
                input_id: entry.input_id,
                complete: true,
                ..Default::default()
            },
        );
        items::input_written(&mut self.shared, &key);
    }

    /// An answer through amux, to the agent's own ask or, with `who`, to one
    /// its subagent raised: checked against the ask, then sent as the
    /// control response. The ask closes with the outcome it carries.
    fn answer(&mut self, emit: &mut Emit, id: &[u8], answer: ClaudeAnswer, who: Option<&str>) {
        let key = answer.ask_key;
        let Some(open) = self.open_ask(who, &key) else {
            self.answered(emit, who, id, &key);
            return;
        };
        let parsed = answer.of;
        let closed = match &parsed {
            Some(claude_answer::Of::Form(form)) => {
                let schema = match &open.body {
                    Some(wire::claude_ask::Body::Form(asked)) => asked.schema_json.as_slice(),
                    _ => &[],
                };
                Some(ask_item::form_sent(form, schema))
            }
            Some(claude_answer::Of::Link(link)) => Some(ask_item::link_answered(link.action)),
            _ => None,
        };
        let asked = match &open.body {
            Some(wire::claude_ask::Body::Question(asked)) => Some(asked.clone()),
            _ => None,
        };
        let Some((response, decision)) = self.asks.get(&key).and_then(|meta| {
            answers::decide(
                &meta.shape,
                &meta.input,
                &meta.suggestions,
                asked.as_ref(),
                parsed?,
            )
        }) else {
            return self.reject_as(emit, who, id, Refusal::Unsupported);
        };
        let ask = self.answered(emit, who, id, &key);
        let meta = self.asks.remove(&key);
        if let Answer::Permission(result) = &response {
            if answers::for_session(result) {
                self.shared.granted_for_session();
            }
            // Claude's mode is its session's, whichever thread asked.
            self.moved_by(result);
        }
        emit.effect(write(&claude_stream::Input::ControlResponse(
            match response {
                Answer::Permission(result) => ControlResponse::success(&key, &result),
                Answer::Elicitation(result) => ControlResponse::success(&key, &result),
            },
        )));
        let opened_at_ms = meta.as_ref().map(|meta| meta.opened_at_ms);
        if let (Some(meta), Some(decided)) = (meta, decision) {
            self.decide_as(emit, who, &meta.tool_use_id, decided);
        }
        if let (Some(ask), Some(closed)) = (ask, closed) {
            self.emit_ask(emit, who, &ask, opened_at_ms, Some(closed));
        }
        self.accept_as(emit, who, id);
    }

    /// The open ask keyed `key` of the agent, or of its subagent `who`.
    fn open_ask(&self, who: Option<&str>, key: &str) -> Option<ClaudeAsk> {
        match who {
            None => self.shared.asks().get(key).cloned(),
            Some(child) => self.shared.subagent_asks(child)?.get(key).cloned(),
        }
    }

    /// The stale-answer rule for an ask of the agent's or its subagent's:
    /// an open one closes and is handed back, one that is not is refused.
    fn answered(
        &mut self,
        emit: &mut Emit,
        who: Option<&str>,
        id: &[u8],
        key: &str,
    ) -> Option<ClaudeAsk> {
        match who {
            None => self.shared.answer(emit, id, key),
            Some(child) => self.shared.subagent(emit, child).answer(id, key),
        }
    }

    fn accept_as(&mut self, emit: &mut Emit, who: Option<&str>, id: &[u8]) {
        match who {
            None => self.shared.accept(emit, id, false),
            Some(child) => self.shared.subagent(emit, child).accept(id),
        }
    }

    fn reject_as(&mut self, emit: &mut Emit, who: Option<&str>, id: &[u8], refusal: Refusal) {
        match who {
            None => self.shared.reject(emit, id, refusal),
            Some(child) => self.shared.subagent(emit, child).reject(id, refusal),
        }
    }

    /// The running subagent that raised the ask keyed `key`; None for the
    /// agent's own.
    fn asker(&self, key: &str) -> Option<String> {
        self.asks
            .get(key)
            .and_then(|meta| meta.agent.clone())
            .filter(|child| self.shared.subagent_running(child))
    }

    /// Closes an open ask of whichever agent raised it, without letting go
    /// of what answering it needs.
    fn close_open_ask(&mut self, emit: &mut Emit, key: &str) -> Option<ClaudeAsk> {
        match self.asker(key) {
            None => self.shared.close_ask(key),
            Some(child) => self.shared.subagent(emit, &child).close_ask(key),
        }
    }

    /// Writes the item of a tool-server form or link, open or closed, into
    /// the chat of the agent that raised it: an ask that is the work. A
    /// question or plan is drawn on its own tool call.
    fn emit_ask(
        &mut self,
        emit: &mut Emit,
        who: Option<&str>,
        ask: &ClaudeAsk,
        opened_at_ms: Option<i64>,
        closed: Option<AskClosed>,
    ) {
        if !matches!(
            ask.body,
            Some(wire::claude_ask::Body::Form(_) | wire::claude_ask::Body::Link(_))
        ) {
            return;
        }
        let Some(draft) = conversation::ask_draft(ask, opened_at_ms, closed) else {
            return;
        };
        match who {
            None => self.shared.item(emit, draft),
            Some(child) => self.shared.subagent(emit, child).item(draft),
        }
    }

    /// Closes every open ask of the agent's own without an answer: the
    /// turn they were raised in is over.
    fn dismiss_own_asks(&mut self, emit: &mut Emit) {
        for ask in self.shared.close_all_asks() {
            self.dismissed(emit, None, &ask);
        }
    }

    /// Closes every open ask of the subagent `child` without an answer: it
    /// is ending.
    fn dismiss_subagent_asks(&mut self, emit: &mut Emit, child: &str) {
        if !self.shared.subagent_running(child) {
            return;
        }
        for ask in self.shared.subagent(emit, child).close_all_asks() {
            self.dismissed(emit, Some(child), &ask);
        }
    }

    /// Claude withdrew a request it had asked: an interrupt cancels an
    /// open permission request, and Claude refuses the call.
    pub(super) fn request_cancelled(&mut self, emit: &mut Emit, request_id: &str) {
        let who = self.asker(request_id);
        if let Some(ask) = self.close_open_ask(emit, request_id) {
            self.dismissed(emit, who.as_deref(), &ask);
        }
    }

    /// An ask of the agent's or of its subagent `who` closed with no
    /// answer. Its own item says so; a call it held that is still in
    /// flight will never run, so it reads cancelled until Claude says more.
    fn dismissed(&mut self, emit: &mut Emit, who: Option<&str>, ask: &ClaudeAsk) {
        let meta = self.asks.remove(&ask.key);
        let opened_at_ms = meta.as_ref().map(|meta| meta.opened_at_ms);
        self.emit_ask(emit, who, ask, opened_at_ms, Some(ask_item::dismissed()));
        let Some(id) = meta.map(|meta| meta.tool_use_id) else {
            return;
        };
        match who {
            Some(child) => {
                if let Some(mut thread) = self.subagent_thread(emit, child) {
                    thread.dismissed(&id);
                }
            }
            None => self.main_thread(emit).dismissed(&id),
        }
    }

    fn decide(&mut self, emit: &mut Emit, tool_use_id: &str, decided: Decided) {
        self.decide_as(emit, None, tool_use_id, decided);
    }

    /// A decision on a call of the agent's own, or of its subagent `who`.
    fn decide_as(
        &mut self,
        emit: &mut Emit,
        who: Option<&str>,
        tool_use_id: &str,
        decided: Decided,
    ) {
        match who {
            Some(child) => {
                if let Some(mut thread) = self.subagent_thread(emit, child) {
                    thread.decide(tool_use_id, decided);
                }
            }
            None => self.main_thread(emit).decide(tool_use_id, decided),
        }
    }

    fn emit_tool(&mut self, emit: &mut Emit, id: &str) {
        self.main_thread(emit).emit_tool(id);
    }

    /// The agent's own thread, to read into its own part of the step.
    fn main_thread<'a>(&'a mut self, emit: &'a mut Emit) -> MainThread<'a> {
        MainThread { state: self, emit }
    }

    /// The thread of the subagent `child`, to read into its part of the
    /// step; None when no record of it is kept.
    fn subagent_thread<'a>(
        &'a mut self,
        emit: &'a mut Emit,
        child: &str,
    ) -> Option<SubagentThread<'a>> {
        let sub = self.subagents.get_mut(child)?;
        Some(SubagentThread {
            conversation: &mut sub.conversation,
            view: self.shared.subagent(emit, child),
            tasks: &mut self.tasks,
        })
    }

    /// The boundary the next init makes when it is known before that init
    /// arrives: a new process's first, or a restart's.
    fn coming_boundary(&self) -> Option<wire::BoundaryKind> {
        if self.inits == 0 {
            Some(if self.incarnation > 1 {
                wire::BoundaryKind::Resumed
            } else {
                wire::BoundaryKind::Started
            })
        } else if self.exited {
            Some(wire::BoundaryKind::Restarted)
        } else {
            None
        }
    }

    /// Writes a new boundary item; returns its key.
    fn boundary(
        &mut self,
        emit: &mut Emit,
        kind: wire::BoundaryKind,
        exit: wire::IncarnationEnd,
    ) -> String {
        self.next_boundary += 1;
        let key = format!("boundary:{}", self.next_boundary);
        self.boundary_at(emit, key.clone(), kind, exit);
        key
    }

    fn boundary_at(
        &mut self,
        emit: &mut Emit,
        key: String,
        kind: wire::BoundaryKind,
        exit: wire::IncarnationEnd,
    ) {
        self.shared.item(emit, boundary_item(key, kind, exit));
    }
}

impl TaskState {
    fn to_wire(&self, id: &str) -> wire::ClaudeTask {
        wire::ClaudeTask {
            task_id: id.to_owned(),
            description: self.description.clone(),
            state: self.state,
        }
    }
}

impl Checkpoint for State {
    fn resume(mut self) -> (Self, Step) {
        // What the envelope says is said again from the state as it now
        // is: a new incarnation forgets some of it.
        self.report();
        let body = self.body();
        let step = self.shared.resume_step(body);
        (self, step)
    }
}

impl Interpreter for Claude {
    type State = State;
    const KIND: wire::Kind = wire::Kind::Claude;

    fn initial(spec: &AgentSpec) -> (State, Step) {
        let mut state = State::new(spec);
        let step = state.shared.initial_step(Self::unknown_snapshot());
        (state, step)
    }

    fn reincarnate(mut state: State, spec: &AgentSpec) -> (State, Step) {
        state.shared.reincarnate(spec);
        state.title_asked = false;
        state.jobs.clear();
        state.forget_subagents();
        // A new process: its first init is the incarnation's boundary.
        state.incarnation = spec.incarnation;
        state.folder = spec.folder.clone();
        state.inits = 0;
        state.exited = false;
        state.early_boundary = None;
        state.hold_opening = continues_outside(spec);
        // The agent says again at each launch whether policy withholds
        // amux's tools.
        state.tools_withheld = false;
        state.effort = launch_arg(&launch_args(spec), "--effort");
        state.resume()
    }

    fn step(state: &mut State, event: Event) -> Stepped {
        let mut emit = Emit::default();
        match event {
            Event::Tick { at_ms } => {
                state.shared.tick(at_ms);
                state.compact_if_idle(&mut emit);
            }
            Event::Fact(fact) => state.fact(&mut emit, fact),
            Event::Input(input) => state.input(&mut emit, input),
            Event::ChildInput {
                agent_id,
                input_id,
                of,
            } => state.child_input(&mut emit, &agent_id, input_id, of),
            Event::AgentMessage(envelope) => state.agent_message(&mut emit, envelope),
            Event::Request(news) => {
                let told = state.shared.request_news(&mut emit, news);
                state.tell(&mut emit, told);
            }
            Event::Rename { .. } => state.shared.renamed(),
            Event::ProviderExit { code, signal } => state.exited(
                &mut emit,
                wire::IncarnationEnd::provider_exited(code, signal),
            ),
            Event::Exiting(exiting) => state.exited(&mut emit, exiting),
            Event::DaemonLost => {
                state.shared.leaving();
                state.boundary(
                    &mut emit,
                    wire::BoundaryKind::DaemonLost,
                    wire::IncarnationEnd::default(),
                );
            }
            Event::StopRequested => {
                state.shared.stop_requested();
                state.interrupt(&mut emit);
            }
            // It opens its session signed out, and a turn says that it is.
            Event::SignedIn => {}
            Event::Git(git) => state.shared.set_git(git),
            // No item of this kind asks for a picture to be read.
            Event::Picture { .. } => {}
        }
        state.draw_opening(&mut emit);
        if let Some(entry) = state.shared.next_queued() {
            state.submit(&mut emit, entry);
        }
        state.hand_messages(&mut emit);
        state.forget_ended_subagents();
        state.subagent_snapshots(&mut emit);
        state.report();
        let body = state.body();
        let notice = state.shared.notice(crate::notice::claude_ask);
        state.shared.finish(emit, body, notice)
    }

    fn pending_messages(state: &Self::State) -> Vec<Vec<u8>> {
        state.shared.pending_messages().iter().cloned().collect()
    }

    /// An idle compaction falls due at a time its last tick may already
    /// have passed, when the turn that left the agent idle ended long after
    /// its last request: the next millisecond's tick starts it then.
    fn wake_at(state: &Self::State) -> Option<i64> {
        state
            .idle_compact_at()
            .map(|at| at.max(state.shared.now_ms().saturating_add(1)))
    }

    fn housekeeping(state: &Self::State) -> crate::Housekeeping {
        if state.shared.is_housekeeping() {
            crate::Housekeeping::Running
        } else {
            state
                .idle_compact_at()
                .map_or(crate::Housekeeping::Settled, |at_ms| {
                    crate::Housekeeping::Due { at_ms }
                })
        }
    }

    fn keys_in_use(state: &Self::State) -> Vec<crate::RequestId> {
        state.shared.keys_in_use()
    }

    fn open_requests(state: &Self::State) -> crate::OpenRequests {
        state.shared.open_requests()
    }

    fn holds(state: &Self::State) -> crate::Holds {
        state.shared.holds()
    }

    fn fact_shape(fact: &crate::Fact) -> crate::shape::FactShape {
        crate::shape::fact(fact)
    }

    fn input_shape(input: &Input) -> crate::shape::InputShape {
        crate::shape::claude_input(&input.body)
    }

    fn structure(state: &Self::State) -> crate::shape::Structure {
        state.shared.structure(|body| Self::item_shape(body).arm)
    }

    fn unknown_snapshot() -> Vec<u8> {
        unknown::claude().encode_to_vec()
    }

    fn describe_item(body: &[u8]) -> ItemView {
        items::describe_item(body)
    }

    fn describe_snapshot(snapshot: &wire::Snapshot) -> SnapshotView {
        items::describe_snapshot(snapshot)
    }

    #[cfg(any(test, feature = "golden"))]
    fn fixture_input(input_id: Vec<u8>, input: &FixtureInput) -> Option<Input> {
        claude_input(input_id, input)
    }

    #[cfg(any(test, feature = "golden"))]
    fn recording(format: &str, bytes: &[u8]) -> Result<Vec<Event>, String> {
        recording::read(format, bytes)
    }
}

#[cfg(test)]
mod fact_tests {
    /// The tools-withheld fact keeps the shape recordings hold, and a fact
    /// of another type is not read as it.
    #[test]
    fn the_tools_withheld_fact_is_written_and_read_as_recordings_hold_it() {
        assert_eq!(
            super::tools_withheld_fact(),
            br#"{"type":"tools_withheld"}"#
        );
        assert!(super::is_tools_withheld(br#"{"type":"tools_withheld"}"#));
        assert!(!super::is_tools_withheld(br#"{"type":"something_else"}"#));
        assert!(!super::is_tools_withheld(b"{}"));
    }
}

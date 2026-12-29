//! Codex: one `codex app-server` per agent, spoken to over JSON-RPC in
//! WebSocket text frames on a Unix socket (on Windows, over stdio). The
//! facts are the messages the server writes: notifications about
//! the thread, its turns and their items, requests that ask the person
//! something, and responses to the requests this interpreter sent.
//!
//! The agent process sends `initialize` as the server starts; the
//! interpreter sends everything after it (see `opening`): `initialized`,
//! then `thread/start`, `thread/fork` or `thread/resume`. It reads the
//! thread from that response or from `thread/started`, and writes every
//! request and response with ids it chooses (`amux-<n>`), so each
//! acknowledgement is matched to what it acknowledges.
//!
//! What the agent offers comes from the server, never from a client
//! catalogue: once the handshake's thread answer arrives, the interpreter
//! asks `model/list` (following `nextCursor` to the last page; hidden
//! models left out) and `skills/list` once per server, and the catalogue
//! carries the models with their reasoning efforts and the skills. A
//! refused or missing answer leaves its list empty.
//!
//! Codex's server has no slash commands: each command Codex's own view
//! offers is client code calling a server method. The ones amux runs are
//! [`COMMANDS`], each a request (or, for `/init`, Codex's fixed prompt),
//! and they are the catalogue's commands; any other `/word` is refused
//! rather than sent to the model as words, with the mention to type when it
//! names a skill. Codex selects a skill from a `$name` mention anywhere in a
//! message: the text goes as typed, with a skill input item naming the
//! file of each skill it mentions, as Codex's own app sends them, so two
//! skills of one name still select one (the first Codex lists).
//!
//! An agent message goes to Codex with `thread/inject_items`. Codex reports
//! nothing about an injected item, so the interpreter writes the
//! agent-message item itself. When the message leaves the pending set
//! depends on whether a running turn drains injected items or parks them
//! for the next turn: [`CODEX_INJECT_CONSUMPTION`].

mod children;
mod facts;
mod history;
mod opening;
pub use opening::INITIALIZE_WAIT_MS;
#[cfg(any(test, feature = "golden"))]
mod recording;
mod title;
pub mod usage;

use std::collections::{BTreeMap, BTreeSet};

use codex_protocol::client::{
    Answer, CustomReview, ElicitationAction, ElicitationResponse, GrantScope, InjectItemsParams,
    InjectedContent, InjectedItem, InjectedMessage, PermissionsApprovalResponse, ReviewStartParams,
    ReviewTarget, ThreadIdParams, ThreadStartParams, TurnInterruptParams, TurnStartParams,
    TurnSteerParams, UserInputResponse,
};
use codex_protocol::items::{NamedPath, TextContent, UserInput};
use codex_protocol::server::{
    CommandDecision, FileSystemPermissions, NetworkPermissions, PermissionProfile,
};
use codex_protocol::thread::{
    ApprovalPolicy, ApprovalsReviewer, AskForApproval, CollaborationMode, CollaborationSettings,
    ModeKind, ReasoningEffort, SandboxMode,
};
use codex_protocol::{ClientMessage, ClientRequest, ClientResponse, RequestId, RpcError};
use prost::Message as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use wire::{
    AgentSpec, AskClosed, AskItem, BackgroundJob, CodexAnswer, CodexAsk, CodexDecision, CodexGrant,
    CodexItem, CodexSnapshot, ContextMeter, DecisionOutcome, Envelope, FormAction, Input,
    KindInput, OfferedCommand, OfferedMode, OfferedModel, OfferedPermission, OfferedSkill,
    QueuedInput, Refusal, Rejected, Step, TaskList, TaskListEntry, ToolDecision, ToolServer, Work,
    codex_answer, codex_ask, codex_grant, codex_input, codex_item, tool_decision, work,
};

use crate::describe::{clip, describe_tasks, or_dash};
use crate::{
    Checkpoint, Effect, Emit, Event, Interpreter, ItemDraft, ItemView, Shared, SnapshotView,
    Stepped, agent_message_key, ask_item, serde_pb, unknown,
};
#[cfg(any(test, feature = "golden"))]
use crate::{FixtureInput, codex_input};

/// The slash commands amux runs for Codex: name, description and argument
/// hint. More of Codex's own view's commands are one entry each here and
/// one arm in [`Command`].
pub const COMMANDS: [(&str, &str, &str); 5] = [
    (
        "compact",
        "Summarize the conversation to free up context",
        "",
    ),
    ("clear", "Start a new conversation", ""),
    (
        "review",
        "Review the uncommitted changes, or what the instructions say",
        "[instructions]",
    ),
    ("init", "Write an AGENTS.md with instructions for Codex", ""),
    ("plan", "Switch to plan mode", "[prompt]"),
];

/// The prompt Codex's own `/init` sends, as Codex 0.161 words it.
const INIT_PROMPT: &str = include_str!("init_prompt.md");

/// The most characters Codex takes in a prompt's text (its
/// `MAX_USER_INPUT_TEXT_CHARS`, 2^20); a longer one it refuses with
/// `input_too_large` only after amux has taken the prompt.
pub const PROMPT_CHARS_MOST: usize = 1 << 20;

/// Prefix of the ids of the `thread/start` requests `/clear` sends: the
/// thread one answers is this agent's conversation from then on, which the
/// agent process records for its next incarnation to resume.
pub const CLEAR_REQUEST: &str = "amux-clear-";

/// Notifications amux never draws: the agent asks Codex not to send them at
/// `initialize`, and the interpreter drops them should an older Codex send
/// them anyway. A hook's effect on the turn reaches the conversation itself
/// (a blocked call's output names the hook), as it does for Claude. A model
/// reroute covers one request and Codex keeps the chosen model for the
/// next; Codex also sends a warning saying so, with a link, which is what
/// the person sees.
pub const DROPPED_NOTIFICATIONS: &[&str] = &[
    "hook/started",
    "hook/completed",
    "model/rerouted",
    "thread/archived",
    "thread/unarchived",
    "thread/goal/updated",
    "thread/readState/changed",
    "thread/compacted",
    "turn/moderationMetadata",
    "item/fileChange/outputDelta",
    "item/mcpToolCall/progress",
    "item/fileChange/patchUpdated",
    "app/list/updated",
    "thread/queue/changed",
    "thread/environment/connected",
    "thread/environment/disconnected",
    "thread/attachment/updated",
    "thread/prediction/updated",
    "account/gatewayOAuth/changed",
    "mcpServer/oauthLogin/completed",
    "mcpServer/event/stream/notification",
    "modelProvider/authRecoveryStarted",
    "modelProvider/authRecoveryCompleted",
    "windows/worldWritableWarning",
    "windowsSandbox/setupCompleted",
];

/// The id of the `initialize` request the agent process sends as Codex's
/// server starts.
pub const INITIALIZE_REQUEST: &str = "agent-initialize";

/// The id of the request that opens the agent's first thread: a new one,
/// or a fork of its parent's.
pub const THREAD_REQUEST: &str = "agent-thread";

/// The id of the request that resumes the thread a later incarnation
/// continues, without its turns.
pub const RESUME_REQUEST: &str = "agent-resume";

/// The interpreter's request for a new thread when the one being resumed
/// has no history left.
pub const FRESH_THREAD_REQUEST: &str = "amux-fresh-thread";

/// Whether the answer to request `id` names a thread the agent keeps as its
/// conversation, which the next incarnation resumes.
#[cfg(any(test, feature = "golden"))]
fn starts_a_thread(id: &str) -> bool {
    id == THREAD_REQUEST || id == FRESH_THREAD_REQUEST || id.starts_with(CLEAR_REQUEST)
}

/// A slash command typed for Codex.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Command {
    Compact,
    Clear,
    Review(String),
    Init,
    Plan(String),
}

impl Command {
    /// The command `text` names, if it is one amux runs. `Err` for a
    /// `/word` amux does not run. A command's name is a word with no
    /// further slash, as the composer reads it, so a prompt that starts
    /// with an absolute path is words.
    fn parse(text: &str) -> Option<Result<Self, ()>> {
        let text = text.trim();
        let rest = text.strip_prefix('/')?;
        let (name, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let is_name = name
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'));
        if !is_name {
            return None;
        }
        let args = args.trim().to_owned();
        Some(match name {
            "compact" => Ok(Self::Compact),
            "clear" => Ok(Self::Clear),
            "review" => Ok(Self::Review(args)),
            "init" => Ok(Self::Init),
            "plan" => Ok(Self::Plan(args)),
            _ => Err(()),
        })
    }
}

/// What a catalogue offers as commands: [`COMMANDS`].
fn offered_commands() -> Vec<OfferedCommand> {
    COMMANDS
        .iter()
        .map(|(name, description, hint)| OfferedCommand {
            name: (*name).to_owned(),
            description: (*description).to_owned(),
            argument_hint: (*hint).to_owned(),
            source: "codex".to_owned(),
        })
        .collect()
}

/// A skill `skills/list` named, with the file a skill item names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ListedSkill {
    name: String,
    description: String,
    source: String,
    path: String,
}

impl ListedSkill {
    fn offered(&self) -> OfferedSkill {
        OfferedSkill {
            name: self.name.clone(),
            description: self.description.clone(),
            source: self.source.clone(),
        }
    }
}

/// The names `text` mentions as Codex reads them: a `$` and a run of
/// letters, digits, `_`, `-` and `:`.
fn mentions(text: &str) -> Vec<&str> {
    let mention = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':');
    text.split('$')
        .skip(1)
        .filter_map(|after| {
            let end = after.find(|c: char| !mention(c)).unwrap_or(after.len());
            (end > 0).then(|| &after[..end])
        })
        .collect()
}

/// The interpreter for kind `codex`.
pub struct Codex;

/// A request this interpreter sent, awaiting its response.
/// A title asked of a hidden thread (see `title`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Titling {
    Unasked,
    /// Reading the configuration and starting the thread.
    Preparing {
        prompt: String,
    },
    Running {
        thread: String,
        answer: Option<String>,
    },
    Over,
}

/// An idle compaction under way: asked for, then running as a turn of
/// Codex's own that is nobody's turn.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum IdleCompaction {
    Requested { at_ms: i64 },
    Running { turn: String },
}

/// How long Codex sits idle before amux compacts it: inside the half hour
/// OpenAI's prompt cache keeps a conversation by default, so the summary is
/// written from the cache and the next prompt sends the summary rather than
/// the whole thread uncached.
const IDLE_COMPACT_AFTER_MS: i64 = 25 * 60 * 1000;
/// How long the cache is sure to last past the last request; later, the
/// conversation would be read uncached, which saves nothing.
const CACHE_LIFETIME_MS: i64 = 30 * 60 * 1000;
/// The smallest thread worth compacting while idle: below this the next
/// prompt costs little either way, and Codex compacts on its own near the
/// top of its window.
const IDLE_COMPACT_MIN_TOKENS: u64 = 100_000;
/// How long an accepted idle compaction may go without Codex starting the
/// turn it runs in before amux stops waiting for it: the queue waits on it,
/// and a Codex that compacted some other way would hold it forever.
const IDLE_COMPACT_START_MS: i64 = 2 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Request {
    /// `turn/start`. Agent messages that leave the pending set at its
    /// acknowledgement ride along: a kick for an idle inject, or held
    /// messages a queued prompt's turn carries.
    Turn {
        #[serde(with = "serde_pb::bytes_vec")]
        consumes: Vec<Vec<u8>>,
    },
    /// `turn/steer` for the queued prompt with this input id.
    Steer {
        #[serde(with = "serde_pb::bytes")]
        input_id: Vec<u8>,
    },
    Interrupt,
    Compact,
    /// `thread/compact/start` amux sent while the agent sat idle.
    IdleCompact,
    /// `thread/start` for `/clear`.
    Clear,
    /// `thread/unarchive` for the thread a resume found archived.
    Unarchive,
    /// `thread/resume` once that thread is unarchived.
    Resume,
    /// `thread/start` in place of a thread whose history is gone.
    Fresh,
    /// A page of `thread/turns/list`, for the history of a chat from
    /// outside amux.
    PastTurns,
    /// A page of `thread/items/list`, for that history.
    PastItems,
    /// `thread/unsubscribe` from a thread the agent left.
    Unsubscribe,
    /// `review/start` for `/review`.
    Review,
    Inject {
        #[serde(with = "serde_pb::bytes")]
        envelope_id: Vec<u8>,
        /// A turn was running when it was sent.
        during_turn: bool,
        /// That turn ended before the acknowledgement came.
        turn_over: bool,
    },
    /// A page of `model/list`, with the models earlier pages listed.
    Models {
        page: u32,
        #[serde(with = "serde_pb::msgs")]
        listed: Vec<OfferedModel>,
    },
    /// `thread/name/set`.
    Name,
    /// `config/read`, to shut a hidden title thread's MCP servers.
    TitleConfig,
    /// The hidden thread a title is asked of.
    TitleThread,
    /// The hidden thread's one turn.
    TitleTurn,
    /// `skills/list`.
    Skills,
    /// A page of `thread/backgroundTerminals/list`, with the jobs earlier
    /// pages listed: the agent's own thread's, or a child thread's.
    Jobs {
        page: u32,
        #[serde(with = "serde_pb::msgs")]
        listed: Vec<BackgroundJob>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        child: Option<String>,
    },
    /// `thread/backgroundTerminals/terminate` for the job with this key,
    /// Codex's process id, on the agent's own thread or a child thread.
    StopJob {
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        child: Option<String>,
    },
    /// `thread/read` on a child thread, for its nickname.
    ChildRead {
        thread: String,
    },
    /// `turn/interrupt` on a child thread's turn: the first step of the
    /// person's stop of that subagent.
    ChildInterrupt {
        thread: String,
    },
    /// The note to the parent that the person stopped a subagent: a steer
    /// into its running turn (`steered`), else an injected item.
    StopNote {
        thread: String,
        /// What the note calls the child, for sending it again.
        #[serde(default)]
        name: String,
        steered: bool,
    },
}

/// What answering an open ask needs beyond the wire ask.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct AskMeta {
    /// The server's request id, as it sent it.
    id: String,
    method: String,
    /// For approvals: the response each offered decision sends, in the
    /// order of the ask's decisions.
    responses: Vec<String>,
    /// For questions: each question's id and option labels.
    questions: Vec<(String, Vec<String>)>,
    /// When it opened, for the item of an ask that is the work.
    at_ms: i64,
    /// The thread that asked: the agent's own, or a child thread's on the
    /// same server, whose subagent the ask is open in.
    thread: String,
}

/// A unit of work as last emitted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct WorkState {
    at_ms: i64,
    #[serde(with = "serde_pb::opt_msg")]
    work: Option<Work>,
    text: String,
    turn: String,
    /// What it presented: a generated image's picture, or what amux's attach
    /// tool stored.
    #[serde(default, with = "serde_pb::msgs")]
    attachments: Vec<wire::Attachment>,
}

/// An image step as it stood when its picture was asked for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Awaited {
    /// The subagent whose step it is; None for the agent's own.
    child: Option<String>,
    work: WorkState,
}

/// A text item streaming from Codex: a message, a working note, a plan or
/// reasoning.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Streamed {
    Message,
    WorkingNote,
    Plan,
    Reasoning(Vec<String>),
}

/// The plan Codex proposed last, and how it was decided.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Proposed {
    /// Its item's key: Codex's item id.
    key: String,
    turn: String,
    at_ms: i64,
    /// Whole once the item completed; until then the open item's.
    text: String,
    complete: bool,
    verdict: i32,
    note: Option<String>,
}

/// What a plan ask's implement choice sends, as Codex's own app does.
const IMPLEMENT: &str = "Implement the plan.";

/// The key amux gives the plan ask it opens on a plan item.
fn plan_ask_key(item: &str) -> String {
    format!("plan:{item}")
}

/// Overrides the next `turn/start` carries; Codex keeps them for later
/// turns.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Overrides {
    model: Option<String>,
    effort: Option<Option<String>>,
    /// A permission's value; its settings go out.
    permission: Option<String>,
    /// A mode's value: Codex's collaboration mode.
    mode: Option<String>,
}

pub use wire::codex::{NamedPermission, PERMISSIONS, permission};

/// Codex's modes: its collaboration modes, value and name.
const MODES: [(&str, &str); 2] = [("default", "Normal"), ("plan", "Plan")];

/// The permission Codex's settings make, if any; a reviewer Codex has not
/// named is the person.
fn permission_of(approval: &str, sandbox: &str, reviewer: Option<&str>) -> Option<&'static str> {
    let reviewer = reviewer.unwrap_or("user");
    PERMISSIONS
        .iter()
        .find(|named| {
            named.approval_policy == approval
                && named.sandbox == sandbox
                && named.approvals_reviewer == reviewer
        })
        .map(|named| named.value)
}

/// What a new agent would start with by Codex's own settings: what its
/// configuration names, else the model its list marks as the default and
/// that model's own effort. The permission is named only when the settings
/// make one amux has a name for.
fn new_agent_defaults(
    models: &[codex_protocol::server::Model],
    config: Option<&codex_protocol::server::ResolvedConfig>,
) -> wire::AgentSettings {
    let model = config.and_then(|config| config.model.clone()).or_else(|| {
        models
            .iter()
            .find(|model| model.is_default)
            .map(|model| model.id.clone())
    });
    let effort = config
        .and_then(|config| config.model_reasoning_effort.clone())
        .or_else(|| {
            let model = model.as_deref()?;
            models
                .iter()
                .find(|listed| listed.id == model || listed.model == model)
                .map(|listed| listed.default_reasoning_effort.as_str().to_owned())
        })
        .filter(|effort| !effort.is_empty());
    let permission = config.and_then(|config| {
        let approval = config.approval_policy.as_ref()?.as_str()?;
        let sandbox = config.sandbox_mode.as_deref()?;
        permission_of(approval, sandbox, config.approvals_reviewer.as_deref()).map(str::to_owned)
    });
    wire::AgentSettings {
        model,
        effort,
        permission,
        mode: None,
    }
}

/// Codex's global arguments for an incarnation: the configuration
/// overrides its spec's settings make, the approval policy, sandbox and
/// reviewer the permission names and the effort. Its model goes in the
/// thread start and its mode in the first turn, which the interpreter
/// sends; a permission Codex's table does not name sets nothing.
pub fn launch_args(spec: &AgentSpec) -> Vec<String> {
    let settings = spec
        .config
        .as_ref()
        .and_then(|config| config.settings.clone())
        .unwrap_or_default();
    let named = settings.permission.as_deref().and_then(permission);
    let mut args = spec.provider_args.clone();
    for (key, value) in [
        ("approval_policy", named.map(|named| named.approval_policy)),
        ("sandbox_mode", named.map(|named| named.sandbox)),
        (
            "approvals_reviewer",
            named.map(|named| named.approvals_reviewer),
        ),
        ("model_reasoning_effort", settings.effort.as_deref()),
    ] {
        if let Some(value) = value {
            args.extend([
                "--config".to_owned(),
                format!("{key}={}", serde_json::json!(value)),
            ]);
        }
    }
    args
}

/// What Codex offers on a host with no agent running, from its
/// `model/list` pages and its `skills/list` answer, and what a new agent
/// would start with there.
pub fn host_catalogue(
    models: &[codex_protocol::server::Model],
    skills: codex_protocol::server::SkillsListResponse,
    config: Option<&codex_protocol::server::ResolvedConfig>,
) -> wire::Catalogue {
    wire::Catalogue {
        new_agent: Some(new_agent_defaults(models, config)),
        models: facts::offered_models(models),
        commands: offered_commands(),
        permissions: offered_permissions(),
        modes: offered_modes(),
        skills: facts::listed_skills(skills)
            .iter()
            .map(ListedSkill::offered)
            .collect(),
    }
}

fn offered_permissions() -> Vec<OfferedPermission> {
    PERMISSIONS
        .iter()
        .map(|named| OfferedPermission {
            value: named.value.to_owned(),
            display_name: named.display_name.to_owned(),
            normal: named.normal,
            never_asks: named.never_asks,
            models: Vec::new(),
        })
        .collect()
}

fn offered_modes() -> Vec<OfferedMode> {
    MODES
        .iter()
        .map(|(value, display_name)| OfferedMode {
            value: (*value).to_owned(),
            display_name: (*display_name).to_owned(),
            normal: *value == "default",
            // Codex's collaboration mode is apart from its permission.
            plans: *value == wire::permissions::PLAN,
            not_planning: if *value == wire::permissions::PLAN {
                "default".to_owned()
            } else {
                String::new()
            },
            ..Default::default()
        })
        .collect()
}

/// Everything the Codex interpreter holds; its checkpoint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    shared: Shared<CodexAsk>,
    /// The spec's incarnation: a later one's first thread is a resume.
    incarnation: u32,
    /// What this incarnation's thread is opened with.
    #[serde(default)]
    launch: opening::OpenWith,
    /// How far opening the thread has got in this process.
    #[serde(default)]
    opening: opening::Opening,
    /// The agent's name, which the thread carries.
    name: String,
    /// How many times the thread was named, for the requests' ids.
    names_set: u64,
    /// Where asking for a title has got to in this process.
    titling: Titling,
    thread_id: Option<String>,
    model: Option<String>,
    launch_model: Option<String>,
    effort: Option<String>,
    approval: Option<String>,
    sandbox: Option<String>,
    /// Who answers approvals, as Codex names it.
    reviewer: Option<String>,
    /// The collaboration mode, as Codex names it.
    collaboration: Option<String>,
    /// What `model/list` and `skills/list` answered, whole: the catalogue.
    #[serde(with = "serde_pb::msgs")]
    models: Vec<OfferedModel>,
    skills: Vec<ListedSkill>,
    /// This server was asked what it offers.
    offers_asked: bool,
    /// How many times `skills/list` was asked, which names each ask.
    skills_asked: u32,
    /// Codex said its skills changed after the pending `skills/list` was
    /// sent, so its answer may be stale: ask again once it comes.
    skills_stale: bool,
    overrides: Overrides,
    /// The turn Codex reports running.
    active_turn: Option<String>,
    /// The last turn Codex reported ended. Codex writes a turn's completion
    /// and the answer to the request that started it from separate tasks,
    /// so an answer naming this turn can come after it ended.
    ended_turn: Option<String>,
    /// An interrupt asked for before Codex named the turn.
    interrupt_pending: bool,
    requests: BTreeMap<String, Request>,
    next_request: u64,
    next_boundary: u64,
    /// The boundary drawn above a first prompt drawn before Codex started:
    /// the thread's start fills it in rather than drawing a second.
    #[serde(default)]
    early_boundary: Option<crate::shared::EarlyBoundary>,
    /// The thread being read's units of work, by item id. This and
    /// `streamed`, `sent` and `background` are one thread's item state:
    /// the agent's own, except while a child thread's notification is read,
    /// when that child's is swapped in (see `children`).
    works: BTreeMap<String, WorkState>,
    /// Image steps whose picture the agent process is reading, by item id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pictures: BTreeMap<String, Awaited>,
    /// When each amux send call started, so its completion keeps the time.
    sent: BTreeMap<String, i64>,
    streamed: BTreeMap<String, Streamed>,
    asks: BTreeMap<String, AskMeta>,
    context_tokens: Option<u64>,
    context_window: Option<u64>,
    /// Each thread's tokens as Codex last totalled them, by thread id.
    #[serde(default)]
    totals: BTreeMap<String, usage::Total>,
    #[serde(with = "serde_pb::msgs")]
    servers: Vec<ToolServer>,
    #[serde(with = "serde_pb::opt_msg")]
    sign_in: Option<wire::SignIn>,
    /// Reviewer verdicts on work Codex has not reported yet.
    #[serde(with = "serde_pb::msg_map")]
    reviewed: BTreeMap<String, ToolDecision>,
    /// The turn whose final error is already an item.
    final_error: Option<String>,
    /// That error's words, which the turn's end gives as why it failed.
    #[serde(default)]
    final_words: Option<String>,
    /// Commands still running after the turn that started them ended.
    background: Option<BTreeSet<String>>,
    /// The other threads on this agent's server, its native subagents, by
    /// thread id: whether each still runs. One that ended is kept, so a
    /// late report of its spawn does not bring it back.
    #[serde(default)]
    threads: BTreeMap<String, bool>,
    /// How many times Codex was asked for its background jobs, which
    /// names each ask.
    jobs_asked: u32,
    plan: Option<Vec<(String, i32)>>,
    /// The plan Codex proposed last.
    proposed: Option<Proposed>,
    /// The turn that proposed the waiting plan has not ended yet, though
    /// Codex's has: the plan's item takes the person's decision, and an
    /// item never changes once its turn ended, so the turn ends with the
    /// decision, as a turn waiting on any other ask would.
    #[serde(default)]
    plan_turn_waits: bool,
    /// The agent's folder, where a `/clear` starts its thread.
    folder: String,
    /// How many times `/clear` started a thread, which names each request.
    clears: u32,
    /// The compaction amux asked for while the agent sat idle, until the
    /// turn Codex runs it in completes.
    #[serde(default)]
    idle_compaction: Option<IdleCompaction>,
    /// A person's `/compact` was sent and its compaction has not arrived.
    #[serde(default)]
    compact_asked: bool,
    /// When Codex last reported a request's tokens, which keeps the
    /// thread's cache alive from then.
    #[serde(default)]
    last_request_ms: Option<i64>,
    /// The child threads Codex runs for this agent, each a provider
    /// subagent of its own, by thread id, from the first word of each until
    /// its end: nothing of a finished child is kept.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    children: BTreeMap<String, children::Child>,
    /// The child threads whose subagents ended in this incarnation, by
    /// thread id alone. Codex keeps an ended child loaded, with its tool
    /// servers, while this client is subscribed to it, and only that
    /// subscription brings a follow-up's turn on it to this client: each
    /// stays subscribed until `/clear` leaves it with the agent's old
    /// thread. A new incarnation's connection holds none of them.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    ended_children: BTreeSet<String>,
    /// Threads the agent left (`/clear`'s old thread and its children),
    /// whose late notifications start no subagent.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    left: BTreeSet<String>,
    /// How many requests were sent about child threads, which names each:
    /// by number, never by thread id, which a record's redaction rewrites
    /// apart from the answer naming it.
    #[serde(default)]
    child_requests: u64,
    /// The child thread whose notification is being read, its item state
    /// swapped in: what is written goes to that subagent's part of the
    /// step. None between steps.
    #[serde(skip)]
    speaking: Option<String>,
}

pub(crate) fn item_body(kind: codex_item::Kind) -> Vec<u8> {
    CodexItem { kind: Some(kind) }.encode_to_vec()
}

/// A request id as an ask key: the JSON the server sent.
fn ask_key(id: &codex_protocol::RequestId) -> String {
    serde_json::to_string(id).expect("a request id serializes")
}

impl State {
    /// The kind-neutral state: the agent process reads the pending
    /// agent-message set and quiescence from here.
    pub fn shared(&self) -> &Shared<CodexAsk> {
        &self.shared
    }

    fn new(spec: &AgentSpec) -> Self {
        let created_mode = spec
            .config
            .as_ref()
            .and_then(|config| config.settings.as_ref())
            .and_then(|settings| settings.mode.clone())
            .filter(|mode| MODES.iter().any(|(value, _)| value == mode));
        Self {
            shared: Shared::new(spec, KIND),
            incarnation: spec.incarnation,
            launch: opening::OpenWith::of(spec),
            opening: opening::Opening::Initializing { since_ms: None },
            name: spec.name.clone(),
            names_set: 0,
            titling: Titling::Unasked,
            thread_id: None,
            model: None,
            launch_model: None,
            effort: None,
            approval: None,
            sandbox: None,
            reviewer: None,
            // The mode the agent was created in, which its first turn sets.
            collaboration: created_mode.clone(),
            models: Vec::new(),
            skills: Vec::new(),
            offers_asked: false,
            skills_asked: 0,
            skills_stale: false,
            overrides: Overrides {
                mode: created_mode,
                ..Overrides::default()
            },
            active_turn: None,
            ended_turn: None,
            interrupt_pending: false,
            requests: BTreeMap::new(),
            next_request: 0,
            next_boundary: 0,
            early_boundary: None,
            works: BTreeMap::new(),
            pictures: BTreeMap::new(),
            sent: BTreeMap::new(),
            streamed: BTreeMap::new(),
            asks: BTreeMap::new(),
            context_tokens: None,
            context_window: None,
            totals: BTreeMap::new(),
            servers: Vec::new(),
            sign_in: None,
            reviewed: BTreeMap::new(),
            final_error: None,
            final_words: None,
            background: None,
            threads: BTreeMap::new(),
            jobs_asked: 0,
            plan: None,
            proposed: None,
            plan_turn_waits: false,
            folder: spec.folder.clone(),
            clears: 0,
            idle_compaction: None,
            compact_asked: false,
            last_request_ms: None,
            children: BTreeMap::new(),
            ended_children: BTreeSet::new(),
            left: BTreeSet::new(),
            child_requests: 0,
            speaking: None,
        }
    }

    /// Says on the snapshot's envelope what every kind says the same way.
    fn report(&mut self) {
        let mode = self
            .collaboration
            .as_deref()
            .filter(|mode| MODES.iter().any(|(value, _)| value == mode));
        self.shared.report(crate::shared::Report {
            model: self.model.as_deref(),
            effort: self.effort.as_deref(),
            permission: self.permission_value(),
            mode,
            // Codex's models are offered by their ids, so the one
            // chosen is the one whose value is the id.
            model_name: crate::shared::model_name(
                self.model.as_deref(),
                None,
                &self.models,
                wire::agents::model_name,
            ),
            sign_in: self.sign_in.clone(),
            conversation: self.thread_id.as_deref(),
            context: self.context_tokens.map(|used_tokens| ContextMeter {
                known: true,
                used_tokens,
                window_tokens: self.context_window,
            }),
            tool_servers: self.servers.clone(),
        });
    }

    fn body(&self) -> Vec<u8> {
        CodexSnapshot {
            asks: self.shared.asks().open_asks().to_vec(),
            approval_policy: self.approval.clone(),
            plan: Some(match &self.plan {
                None => unknown::task_list(),
                Some(steps) => TaskList {
                    known: true,
                    entries: steps
                        .iter()
                        .enumerate()
                        .map(|(index, (step, status))| TaskListEntry {
                            id: (index + 1).to_string(),
                            subject: step.clone(),
                            status: *status,
                            active_form: String::new(),
                        })
                        .collect(),
                },
            }),
        }
        .encode_to_vec()
    }

    // --- writing to Codex ------------------------------------------------

    fn request(&mut self, emit: &mut Emit, message: ClientRequest, request: Request) {
        emit.effect(Effect::ProviderWrite(self.request_bytes(message, request)));
    }

    fn request_bytes(&mut self, message: ClientRequest, request: Request) -> Vec<u8> {
        self.next_request += 1;
        let id = format!("amux-{}", self.next_request);
        self.request_as(id, message, request)
    }

    /// A new thread in the agent's folder, on its model and permission.
    fn new_thread(&self) -> ThreadStartParams {
        opening::thread_start(&self.folder, self.model.clone(), self.permission_value())
    }

    /// A request under an id of its own choosing, outside the numbered run
    /// that turns and their controls take.
    fn request_as(&mut self, id: String, message: ClientRequest, request: Request) -> Vec<u8> {
        self.requests.insert(id.clone(), request);
        codex_protocol::encode(&ClientMessage::request(RequestId::String(id), message))
    }

    /// Answers the server request an ask key names.
    fn respond(&mut self, emit: &mut Emit, key: &str, response: Result<ClientResponse, RpcError>) {
        let Ok(id) = serde_json::from_str::<RequestId>(key) else {
            return;
        };
        if response.as_ref().is_ok_and(for_session) {
            self.shared.granted_for_session();
        }
        emit.effect(Effect::ProviderWrite(codex_protocol::encode(
            &ClientMessage::Response {
                id,
                response,
                extra: Default::default(),
            },
        )));
    }

    fn thread(&self) -> String {
        self.thread_id.clone().unwrap_or_default()
    }

    // --- items -----------------------------------------------------------
    //
    // What is written goes to the chat of the thread being read: the
    // agent's own, or, while a child thread's notification is read
    // (`speaking`), that subagent's.

    fn emit_item(&mut self, emit: &mut Emit, draft: ItemDraft) {
        match self.speaking.clone() {
            None => self.shared.item(emit, draft),
            Some(child) => self.shared.subagent(emit, &child).item(draft),
        }
    }

    /// One of the thread being read's open items, at its current state.
    fn open_item(&mut self, emit: &mut Emit, key: &str) -> Option<wire::Item> {
        match self.speaking.clone() {
            None => self.shared.open_item(key).cloned(),
            Some(child) => self.shared.subagent(emit, &child).open_item(key).cloned(),
        }
    }

    fn append_text(&mut self, emit: &mut Emit, key: &str, text: &str) -> bool {
        match self.speaking.clone() {
            None => self.shared.append(emit, key, text),
            Some(child) => self.shared.subagent(emit, &child).append(key, text),
        }
    }

    fn append_output(&mut self, emit: &mut Emit, key: &str, text: &str) -> crate::shared::Output {
        match self.speaking.clone() {
            None => self.shared.append_output(emit, key, text),
            Some(child) => self.shared.subagent(emit, &child).append_output(key, text),
        }
    }

    // --- asks of the thread being read ------------------------------------

    fn ask(&mut self, emit: &mut Emit, key: &str) -> Option<CodexAsk> {
        match self.speaking.clone() {
            None => self.shared.asks().get(key).cloned(),
            Some(child) => self.shared.subagent(emit, &child).asks().get(key).cloned(),
        }
    }

    fn open_ask(&mut self, emit: &mut Emit, ask: CodexAsk) {
        match self.speaking.clone() {
            None => self.shared.open_ask(ask),
            Some(child) => self.shared.subagent(emit, &child).open_ask(ask),
        }
    }

    fn close_ask(&mut self, emit: &mut Emit, key: &str) -> Option<CodexAsk> {
        match self.speaking.clone() {
            None => self.shared.close_ask(key),
            Some(child) => self.shared.subagent(emit, &child).close_ask(key),
        }
    }

    fn close_all_asks(&mut self, emit: &mut Emit) -> Vec<CodexAsk> {
        match self.speaking.clone() {
            None => self.shared.close_all_asks(),
            Some(child) => self.shared.subagent(emit, &child).close_all_asks(),
        }
    }

    /// The stale-answer rule for an ask of the thread being read.
    fn answer_ask(&mut self, emit: &mut Emit, id: &[u8], key: &str) -> Option<CodexAsk> {
        match self.speaking.clone() {
            None => self.shared.answer(emit, id, key),
            Some(child) => self.shared.subagent(emit, &child).answer(id, key),
        }
    }

    fn accept(&mut self, emit: &mut Emit, id: &[u8]) {
        match self.speaking.clone() {
            None => self.shared.accept(emit, id, false),
            Some(child) => self.shared.subagent(emit, &child).accept(id),
        }
    }

    fn reject(&mut self, emit: &mut Emit, id: &[u8], refusal: Refusal) {
        match self.speaking.clone() {
            None => self.shared.reject(emit, id, refusal),
            Some(child) => self.shared.subagent(emit, &child).reject(id, refusal),
        }
    }

    /// The thread being read's own background commands.
    fn jobs(&self) -> wire::BackgroundJobs {
        match self
            .speaking
            .as_ref()
            .and_then(|child| self.children.get(child))
        {
            None => self.shared.jobs(),
            Some(child) => wire::BackgroundJobs {
                known: true,
                jobs: child.jobs.clone(),
            },
        }
    }

    fn set_jobs(&mut self, jobs: Vec<BackgroundJob>) {
        match self.speaking.clone() {
            None => self.shared.set_jobs(jobs),
            Some(child) => {
                if let Some(child) = self.children.get_mut(&child) {
                    child.jobs = jobs;
                }
            }
        }
    }

    /// The id of the next request about a child thread: `amux-<what>-<n>`.
    fn child_request_id(&mut self, what: &str) -> String {
        self.child_requests += 1;
        format!("amux-{what}-{}", self.child_requests)
    }

    /// The id of the thread being read.
    fn thread_here(&self) -> String {
        self.speaking.clone().unwrap_or_else(|| self.thread())
    }

    /// Extends an open item's text with an append; an item not open is
    /// sent whole.
    fn extend(&mut self, emit: &mut Emit, key: &str, delta: &str) {
        if delta.is_empty() {
            return;
        }
        if self.append_text(emit, key, delta) {
            return;
        }
        if let Some(open) = self.open_item(emit, key) {
            self.emit_item(
                emit,
                ItemDraft {
                    key: key.to_owned(),
                    text: open.text + delta,
                    attachments: open.attachments,
                    input_id: open.input_id,
                    body: open.body,
                    at_ms: Some(open.at_ms),
                    complete: false,
                    ..Default::default()
                },
            );
        }
    }

    fn emit_work(&mut self, emit: &mut Emit, key: &str) {
        if let Some(state) = self.works.get(key).cloned() {
            self.emit_state(emit, key, state);
        }
    }

    /// The picture of an image step, read since the step finished: the step
    /// is written again with it. Nothing is written where there was none.
    fn picture(&mut self, emit: &mut Emit, item: &str, picture: Option<wire::BlobRef>) {
        let (Some(mut awaited), Some(picture)) = (self.pictures.remove(item), picture) else {
            return;
        };
        awaited.work.attachments = vec![wire::Attachment {
            of: Some(wire::attachment::Of::Image(picture)),
            ..Default::default()
        }];
        if let Some(work) = self.works.get_mut(item) {
            work.attachments.clone_from(&awaited.work.attachments);
        }
        self.speaking = awaited.child;
        self.emit_state(emit, item, awaited.work);
        self.speaking = None;
    }

    fn emit_state(&mut self, emit: &mut Emit, key: &str, state: WorkState) {
        let Some(work) = state.work else {
            return;
        };
        let complete = work_complete(&work) || backgrounded(&work);
        self.emit_item(
            emit,
            ItemDraft {
                key: key.to_owned(),
                text: state.text,
                presents: !state.attachments.is_empty(),
                attachments: state.attachments,
                body: item_body(codex_item::Kind::Work(work)),
                at_ms: Some(state.at_ms),
                complete,
                ..Default::default()
            },
        );
    }

    /// Writes the item of an ask that is the work, open or closed; asks that
    /// point at a unit of work have none.
    fn emit_ask(&mut self, emit: &mut Emit, ask: &CodexAsk, at_ms: i64, closed: Option<AskClosed>) {
        let Some(item) = work_ask(ask) else {
            return;
        };
        let item = match closed {
            Some(closed) => ask_item::close(item, closed),
            None => item,
        };
        self.emit_item(
            emit,
            ItemDraft {
                key: ask.item_key.clone(),
                body: item_body(codex_item::Kind::Ask(item)),
                at_ms: Some(at_ms),
                complete: true,
                ..Default::default()
            },
        );
    }

    /// Closes an ask the server resolved without saying how: the decision
    /// on its unit of work, or its own item, reads dismissed.
    fn dismiss(&mut self, emit: &mut Emit, ask: &CodexAsk, meta: Option<AskMeta>) {
        self.decide(
            emit,
            &ask.item_key,
            ToolDecision {
                outcome: DecisionOutcome::Unknown as i32,
                ..Default::default()
            },
        );
        if let Some(meta) = meta {
            self.emit_ask(emit, ask, meta.at_ms, Some(ask_item::dismissed()));
        }
    }

    /// Puts a decision on the work item an ask pointed at.
    fn decide(&mut self, emit: &mut Emit, item_key: &str, decision: ToolDecision) {
        let Some(work) = self
            .works
            .get_mut(item_key)
            .and_then(|state| state.work.as_mut())
        else {
            return;
        };
        work.decision = Some(decision);
        self.emit_work(emit, item_key);
    }

    /// Cancels the running turn; one still starting is cancelled as soon
    /// as Codex names it.
    fn interrupt(&mut self, emit: &mut Emit) {
        // A stop cancels an idle compaction's turn too; its completion ends
        // it, and no turn of anybody's was interrupted.
        if let Some(IdleCompaction::Running { turn }) = self.idle_compaction.clone() {
            return self.request(
                emit,
                ClientRequest::TurnInterrupt(TurnInterruptParams {
                    thread_id: self.thread(),
                    turn_id: turn,
                    extra: Default::default(),
                }),
                Request::Interrupt,
            );
        }
        // Nothing runs in Codex while its plan waits: the stop dismisses it.
        if self.plan_ask().is_some() {
            return self.plan_dismissed(emit);
        }
        match self.active_turn.clone() {
            Some(turn) => self.request(
                emit,
                ClientRequest::TurnInterrupt(TurnInterruptParams {
                    thread_id: self.thread(),
                    turn_id: turn,
                    extra: Default::default(),
                }),
                Request::Interrupt,
            ),
            None if self.shared.is_busy() => self.interrupt_pending = true,
            None => {}
        }
    }

    fn boundary(&mut self, emit: &mut Emit, kind: wire::BoundaryKind, exit: wire::IncarnationEnd) {
        self.boundary_item(
            emit,
            wire::Boundary {
                kind: kind as i32,
                exit: (kind == wire::BoundaryKind::Exited).then_some(exit),
            },
        );
    }

    fn boundary_item(&mut self, emit: &mut Emit, boundary: wire::Boundary) -> String {
        self.next_boundary += 1;
        let key = format!("boundary:{}", self.next_boundary);
        self.boundary_at(emit, key.clone(), boundary);
        key
    }

    fn boundary_at(&mut self, emit: &mut Emit, key: String, boundary: wire::Boundary) {
        self.emit_item(
            emit,
            ItemDraft {
                key,
                body: item_body(codex_item::Kind::Boundary(boundary)),
                complete: true,
                ..Default::default()
            },
        );
    }

    /// A thread's start: the boundary a first prompt drawn ahead of it
    /// already placed above itself is filled in, else one is drawn.
    fn start_boundary(&mut self, emit: &mut Emit, kind: wire::BoundaryKind) {
        let boundary = wire::Boundary {
            kind: kind as i32,
            ..Default::default()
        };
        match self.early_boundary.take() {
            Some(early) => {
                if let Some(key) = early.refill(kind) {
                    self.boundary_at(emit, key, boundary);
                }
            }
            None => {
                self.boundary_item(emit, boundary);
            }
        }
    }

    /// When an idle compaction falls due: the thread is big enough and the
    /// agent has done nothing since its last turn. None once the cache has
    /// run out.
    fn idle_compact_at(&self) -> Option<i64> {
        if let Some(IdleCompaction::Requested { at_ms }) = &self.idle_compaction {
            return Some(at_ms + IDLE_COMPACT_START_MS);
        }
        let big = self
            .context_tokens
            .is_some_and(|tokens| tokens >= IDLE_COMPACT_MIN_TOKENS);
        if !big || self.thread_id.is_none() {
            return None;
        }
        let last = self.last_request_ms?;
        let at = self.shared.idle_wake(last, IDLE_COMPACT_AFTER_MS)?;
        (self.shared.now_ms() < last + CACHE_LIFETIME_MS).then_some(at)
    }

    /// Asks Codex to compact when an idle compaction is due. Nobody asked
    /// for it: nothing draws a prompt, and the turn Codex runs it in starts
    /// and ends none of the agent's.
    fn compact_if_idle(&mut self, emit: &mut Emit) {
        let now = self.shared.now_ms();
        if self.idle_compact_at().is_none_or(|at| at > now) {
            return;
        }
        if self.idle_compaction.is_some() {
            // Asked for and never started: stop waiting for it.
            return self.idle_compaction_over(emit);
        }
        self.shared.housekeeping_started();
        self.idle_compaction = Some(IdleCompaction::Requested { at_ms: now });
        self.request(
            emit,
            ClientRequest::ThreadCompactStart(ThreadIdParams {
                thread_id: self.thread(),
                extra: Default::default(),
            }),
            Request::IdleCompact,
        );
    }

    /// The idle compaction is over, however it ended: what waited for it
    /// goes on.
    fn idle_compaction_over(&mut self, emit: &mut Emit) {
        self.idle_compaction = None;
        self.shared.housekeeping_ended();
        self.hand_messages(emit);
    }

    // --- inputs ----------------------------------------------------------

    fn input(&mut self, emit: &mut Emit, input: Input) {
        let id = input.input_id.clone();
        if self.shared.input_repeated(emit, &id) {
            return;
        }
        // Another kind's input, or an arm a newer client sends that this
        // version cannot read.
        let arm = match input.decode_body() {
            Some(KindInput::Codex(wire::CodexInput { of: Some(arm) })) => arm,
            _ => return self.shared.reject(emit, &id, Refusal::Unsupported),
        };
        match arm {
            codex_input::Of::StopJob(stop) => self.stop_job(emit, &id, stop.key),
            // A `/word` that is not a command amux runs would reach the
            // model as words. A skill is mentioned as `$name` instead.
            codex_input::Of::Prompt(prompt) if Command::parse(&prompt.text) == Some(Err(())) => {
                match self.names_skill(&prompt.text) {
                    Some(skill) => {
                        let detail = format!("Codex takes a skill as a mention: type ${skill}");
                        self.shared.refuse(
                            emit,
                            &id,
                            Rejected {
                                refusal: Refusal::Unsupported as i32,
                                detail: Some(detail),
                            },
                        )
                    }
                    None => self.shared.reject(emit, &id, Refusal::Unsupported),
                }
            }
            // Refused here, so the words go back to the composer.
            codex_input::Of::Prompt(prompt) if prompt.text.chars().count() > PROMPT_CHARS_MOST => {
                self.shared.refuse(
                    emit,
                    &id,
                    Rejected {
                        refusal: Refusal::TooLong as i32,
                        detail: Some(format!(
                            "a prompt to Codex is at most {} characters, and this one is {}",
                            thousands(PROMPT_CHARS_MOST),
                            thousands(prompt.text.chars().count()),
                        )),
                    },
                )
            }
            codex_input::Of::Prompt(prompt) => {
                if self.shared.refuse_unreadable(emit, &id, &prompt) {
                    return;
                }
                if let Some(key) = self.plan_ask() {
                    self.shared.close_ask(&key);
                    self.decide_plan(emit, wire::PlanVerdict::Dismissed, None);
                }
                if let Some(entry) = self.shared.admit_prompt(emit, &id, prompt) {
                    self.submit(emit, entry, Vec::new());
                }
            }
            codex_input::Of::Withdraw(withdraw) => {
                self.shared.withdraw(emit, &id, &withdraw.queued_input_id)
            }
            codex_input::Of::SendNow(send) => {
                let turn = self.active_turn.clone();
                if let Some(entry) =
                    self.shared
                        .send_now(emit, &id, &send.queued_input_id, turn.is_some())
                    && let Some(turn) = turn
                {
                    self.steer(emit, &turn, entry);
                }
            }
            codex_input::Of::Interrupt(_) => {
                self.interrupt(emit);
                let told = self.shared.stop_asking(emit, &id);
                self.tell(emit, told);
            }
            codex_input::Of::Permission(set) => {
                let Some(named) = permission(&set.value) else {
                    return self.shared.reject(emit, &id, Refusal::Unsupported);
                };
                self.approval = Some(named.approval_policy.to_owned());
                self.sandbox = Some(named.sandbox.to_owned());
                self.reviewer = Some(named.approvals_reviewer.to_owned());
                emit.picked_permission(set.value.clone());
                self.overrides.permission = Some(set.value);
                self.shared.accept(emit, &id, false);
            }
            codex_input::Of::Mode(set) => {
                if !MODES.iter().any(|(value, _)| *value == set.value) {
                    return self.shared.reject(emit, &id, Refusal::Unsupported);
                }
                self.collaboration = Some(set.value.clone());
                self.overrides.mode = Some(set.value);
                self.left_plan(emit);
                self.shared.accept(emit, &id, false);
            }
            // A person's pick, which Codex takes without asking its
            // program: said at once, for the host to keep for the next new
            // agent, as a pick Claude or an ACP agent took is.
            codex_input::Of::Model(model) => {
                if let Some(picked) = &model.model {
                    emit.picked_model(picked.clone());
                }
                let model = model.model.or_else(|| self.launch_model.clone());
                self.model = model.clone();
                self.overrides.model = model;
                self.shared.accept(emit, &id, false);
            }
            codex_input::Of::Effort(effort) => {
                if let Some(picked) = &effort.effort {
                    emit.picked_effort(picked.clone());
                }
                self.effort = effort.effort.clone();
                self.overrides.effort = Some(effort.effort);
                self.shared.accept(emit, &id, false);
            }
            codex_input::Of::Answer(answer) => self.answer(emit, &id, answer),
        }
    }

    /// The daemon's word that the agent was renamed: the thread takes the
    /// name now, or when the handshake names the thread.
    fn rename(&mut self, emit: &mut Emit, name: String) {
        self.name = name;
        self.shared.renamed();
        if self.thread_id.is_some() {
            self.name_thread(emit);
        }
    }

    /// Starts a turn for a prompt. Its item is written now, keyed by its
    /// input id; Codex's reflection of it is recognised and left out.
    fn submit(&mut self, emit: &mut Emit, entry: QueuedInput, consumes: Vec<Vec<u8>>) {
        let command = Command::parse(&entry.text).and_then(Result::ok);
        match &command {
            // Codex compacts on request rather than from a message; the
            // compaction runs as a turn of its own and reflects nothing.
            Some(Command::Compact) => {
                self.shared.reflect_prompt();
                self.compact_asked = true;
                self.request(
                    emit,
                    ClientRequest::ThreadCompactStart(ThreadIdParams {
                        thread_id: self.thread(),
                        extra: Default::default(),
                    }),
                    Request::Compact,
                );
            }
            // A new thread, which becomes this agent's conversation when
            // Codex answers; nothing is sent until then.
            Some(Command::Clear) => {
                self.shared.reflect_prompt();
                self.clears += 1;
                let params = self.new_thread();
                let bytes = self.request_as(
                    format!("{CLEAR_REQUEST}{}", self.clears),
                    ClientRequest::ThreadStart(params),
                    Request::Clear,
                );
                emit.effect(Effect::ProviderWrite(bytes));
            }
            // Codex's own review, which runs as a turn on the thread.
            Some(Command::Review(instructions)) => {
                self.shared.reflect_prompt();
                let target = if instructions.is_empty() {
                    ReviewTarget::UncommittedChanges(Default::default())
                } else {
                    ReviewTarget::Custom(CustomReview {
                        instructions: instructions.clone(),
                        extra: Default::default(),
                    })
                };
                self.request(
                    emit,
                    ClientRequest::ReviewStart(ReviewStartParams {
                        thread_id: self.thread(),
                        target,
                        extra: Default::default(),
                    }),
                    Request::Review,
                );
            }
            // Plan mode from the next turn, as choosing the mode does; the
            // words after it, if any, are that turn's prompt.
            Some(Command::Plan(words)) if words.is_empty() => {
                self.collaboration = Some("plan".to_owned());
                self.overrides.mode = Some("plan".to_owned());
                self.shared.reflect_prompt();
            }
            _ => {
                let text = match &command {
                    Some(Command::Init) => INIT_PROMPT.trim_end().to_owned(),
                    Some(Command::Plan(words)) => {
                        self.collaboration = Some("plan".to_owned());
                        self.overrides.mode = Some("plan".to_owned());
                        words.clone()
                    }
                    _ => entry.text.clone(),
                };
                let mut params = self.turn_params(&text);
                params.client_user_message_id = Some(client_message_id(&entry.input_id));
                let request = self
                    .request_bytes(ClientRequest::TurnStart(params), Request::Turn { consumes });
                emit.effect(if entry.attachments.is_empty() {
                    Effect::ProviderWrite(request)
                } else {
                    Effect::CodexTurnInput {
                        request,
                        attachments: entry.attachments.clone(),
                    }
                });
            }
        }
        if !self.shared.drawn_early(&entry.input_id) {
            let key = prompt_key(&entry.input_id);
            self.prompt_row(emit, entry);
            self.shared.opened_by(&key);
        }
        // A mode switch alone runs no turn: what began as one is over, its
        // prompt its only item.
        if matches!(&command, Some(Command::Plan(words)) if words.is_empty()) {
            self.shared.turn_abandoned();
        }
    }

    /// Draws the incarnation's first prompt while Codex is still starting,
    /// under the boundary its thread's start will fill in: a later
    /// incarnation's thread is a resume.
    pub(super) fn draw_opening(&mut self, emit: &mut Emit) {
        if self.holds_opening() {
            return;
        }
        if let Some(entry) = self.shared.opening_to_draw() {
            // Held until the thread took input, it has the thread's own
            // boundary above it.
            if self.shared.is_started() {
                return self.prompt_row(emit, entry);
            }
            let kind = if self.incarnation > 1 {
                wire::BoundaryKind::Resumed
            } else {
                wire::BoundaryKind::Started
            };
            let boundary = wire::Boundary {
                kind: kind as i32,
                ..Default::default()
            };
            let key = self.boundary_item(emit, boundary);
            self.early_boundary = Some(crate::shared::EarlyBoundary {
                key,
                kind: kind as i32,
            });
            self.prompt_row(emit, entry);
        }
    }

    fn prompt_row(&mut self, emit: &mut Emit, entry: QueuedInput) {
        self.emit_item(
            emit,
            ItemDraft {
                key: prompt_key(&entry.input_id),
                from_person: self.shared.from_person(&entry),
                text: entry.text,
                attachments: entry.attachments,
                body: item_body(codex_item::Kind::Prompt(
                    self.shared.prompt(&entry.input_id),
                )),
                input_id: entry.input_id,
                complete: true,
                ..Default::default()
            },
        );
    }

    /// The skill `text`, a slash and a name, names, if Codex offers one.
    fn names_skill(&self, text: &str) -> Option<&str> {
        let name = text
            .trim()
            .trim_start_matches('/')
            .split(char::is_whitespace)
            .next()
            .unwrap_or_default();
        self.skills
            .iter()
            .find(|skill| skill.name == name)
            .map(|skill| skill.name.as_str())
    }

    /// What a message gives Codex: its text, then a skill item for each
    /// skill it mentions, the first Codex lists of a name.
    fn user_input(&self, text: &str) -> Vec<UserInput> {
        let mut input = vec![UserInput::text(text)];
        let mut named = BTreeSet::new();
        for name in mentions(text) {
            if let Some(skill) = self.skills.iter().find(|skill| skill.name == name)
                && named.insert(name)
            {
                input.push(UserInput::Skill(NamedPath {
                    name: skill.name.clone(),
                    path: skill.path.clone(),
                    extra: Default::default(),
                }));
            }
        }
        input
    }

    /// The permission Codex's settings make now, by its catalogue value.
    fn permission_value(&self) -> Option<&'static str> {
        permission_of(
            self.approval.as_deref()?,
            self.sandbox.as_deref()?,
            self.reviewer.as_deref(),
        )
    }

    fn turn_params(&mut self, text: &str) -> TurnStartParams {
        let overrides = std::mem::take(&mut self.overrides);
        let named = overrides.permission.as_deref().and_then(permission);
        // A collaboration mode carries the model and effort it runs with:
        // the ones in force, so changing the mode changes nothing else.
        let collaboration_mode = overrides.mode.map(|mode| CollaborationMode {
            mode: ModeKind::parse(&mode),
            settings: CollaborationSettings {
                model: overrides
                    .model
                    .clone()
                    .or_else(|| self.model.clone())
                    .unwrap_or_default(),
                reasoning_effort: self.effort.as_deref().map(ReasoningEffort::parse),
                developer_instructions: None,
                extra: Default::default(),
            },
            extra: Default::default(),
        });
        TurnStartParams {
            thread_id: self.thread(),
            input: if text.is_empty() {
                Vec::new()
            } else {
                self.user_input(text)
            },
            model: overrides.model,
            effort: overrides
                .effort
                .map(|effort| effort.as_deref().map(ReasoningEffort::parse)),
            approval_policy: named
                .map(|named| AskForApproval::Named(ApprovalPolicy::parse(named.approval_policy))),
            approvals_reviewer: named
                .map(|named| ApprovalsReviewer::parse(named.approvals_reviewer)),
            sandbox_policy: named.map(|named| SandboxMode::parse(named.sandbox).policy()),
            collaboration_mode,
            ..Default::default()
        }
    }

    /// Delivers a queued prompt into the running turn. Its item waits for
    /// Codex's reflection; a refused steer returns it to the queue.
    fn steer(&mut self, emit: &mut Emit, turn: &str, entry: QueuedInput) {
        let params = TurnSteerParams {
            thread_id: self.thread(),
            expected_turn_id: turn.to_owned(),
            input: self.user_input(&entry.text),
            client_user_message_id: Some(client_message_id(&entry.input_id)),
            ..Default::default()
        };
        let request = self.request_bytes(
            ClientRequest::TurnSteer(params),
            Request::Steer {
                input_id: entry.input_id,
            },
        );
        emit.effect(if entry.attachments.is_empty() {
            Effect::ProviderWrite(request)
        } else {
            Effect::CodexTurnInput {
                request,
                attachments: entry.attachments,
            }
        });
    }

    /// Gives the model what amux itself has to say.
    fn tell(&mut self, emit: &mut Emit, said: Vec<Envelope>) {
        for envelope in said {
            let from = emit.effects().len();
            self.agent_message(emit, envelope);
            emit.answers_nobody(from);
        }
    }

    /// An agent message: the inject, with its item, since Codex reports
    /// nothing about an injected item.
    fn agent_message(&mut self, emit: &mut Emit, envelope: Envelope) {
        let id = envelope.id.clone();
        if self.shared.message_repeated(emit, &id) {
            return;
        }
        self.shared.message_accepted(envelope);
        // An idle compaction runs as a turn of Codex's own, which nothing
        // should join: the message waits for it to end, and its item with
        // it, for the turn that takes the message to open with it.
        if !self.shared.is_started() || self.shared.is_housekeeping() {
            return self.shared.accept(emit, &id, true);
        }
        for envelope in self.shared.messages_to_hand() {
            self.inject(emit, &envelope);
        }
        self.shared.accept(emit, &id, false);
    }

    /// The item of an agent message the provider takes now: the opener of
    /// the turn it begins, or a steer of the turn running.
    fn agent_message_row(&mut self, emit: &mut Emit, envelope: &Envelope, opens: bool) {
        let key = agent_message_key(&envelope.id);
        let body = self.shared.message_body(envelope);
        self.emit_item(
            emit,
            ItemDraft {
                key: key.clone(),
                text: crate::shared::words(envelope),
                attachments: crate::shared::attachments(envelope).to_vec(),
                input_id: envelope.id.clone(),
                from_person: crate::shared::is_person(envelope.from.as_ref()),
                body: item_body(codex_item::Kind::AgentMessage(body)),
                complete: true,
                ..Default::default()
            },
        );
        if opens {
            self.shared.opened_by(&key);
        } else {
            self.shared.steered(&key);
        }
    }

    fn inject(&mut self, emit: &mut Emit, envelope: &Envelope) {
        // The turn it starts decides a waiting plan, as any turn would.
        self.plan_overtaken(emit);
        let during_turn = self.shared.is_busy();
        if !during_turn {
            // The empty turn that answers it begins now, so the message's
            // item is that turn's first.
            self.shared.turn_started();
        }
        self.agent_message_row(emit, envelope, !during_turn);
        self.inject_items(emit, envelope, during_turn);
        if !during_turn {
            // An idle thread records the item and waits; an empty turn
            // answers it.
            self.kick(emit, vec![envelope.id.clone()]);
        }
    }

    /// Records an agent message in the thread; whatever turn runs next
    /// sees it.
    fn inject_items(&mut self, emit: &mut Emit, envelope: &Envelope, during_turn: bool) {
        let message = InjectedMessage {
            role: "user".into(),
            content: vec![InjectedContent::InputText(TextContent {
                text: crate::shared::carried(envelope),
                extra: Default::default(),
            })],
            extra: Default::default(),
        };
        let request = self.request_bytes(
            ClientRequest::ThreadInjectItems(InjectItemsParams {
                thread_id: self.thread(),
                items: vec![InjectedItem::Message(message)],
                extra: Default::default(),
            }),
            Request::Inject {
                envelope_id: envelope.id.clone(),
                during_turn,
                turn_over: false,
            },
        );
        // The agent process names each attachment by its path on this host.
        let attachments = crate::shared::attachments(envelope);
        emit.effect(if attachments.is_empty() {
            Effect::ProviderWrite(request)
        } else {
            Effect::CodexTurnInput {
                request,
                attachments: attachments.to_vec(),
            }
        });
    }

    /// Starts an empty turn; the messages it carries are consumed at its
    /// acknowledgement.
    fn kick(&mut self, emit: &mut Emit, consumes: Vec<Vec<u8>>) {
        self.shared.turn_started();
        let params = self.turn_params("");
        self.request(
            emit,
            ClientRequest::TurnStart(params),
            Request::Turn { consumes },
        );
    }

    /// Inject what waited for a thread to be running. A prompt queued
    /// for the thread (a spawn's task) carries the waiting messages in its
    /// own turn, so the model reads its task with them rather than answering
    /// them first in an empty turn of their own.
    fn hand_messages(&mut self, emit: &mut Emit) {
        let held = self.shared.messages_to_hand();
        if held.is_empty() {
            return;
        }
        // A command that runs no turn of the person's words (a compaction,
        // a clear, a review) carries no messages.
        let compacts = !self.shared.has_opening()
            && self
                .shared
                .queue()
                .entries()
                .iter()
                .find(|entry| !entry.steer)
                .is_some_and(|entry| match Command::parse(&entry.text) {
                    Some(Ok(Command::Compact | Command::Clear | Command::Review(_))) => true,
                    Some(Ok(Command::Plan(words))) => words.is_empty(),
                    _ => false,
                });
        let Some(entry) = (!compacts).then(|| self.shared.next_queued()).flatten() else {
            for envelope in &held {
                self.inject(emit, envelope);
            }
            return;
        };
        for envelope in &held {
            self.inject_items(emit, envelope, false);
        }
        let consumes = held.iter().map(|envelope| envelope.id.clone()).collect();
        self.submit(emit, entry, consumes);
        // The prompt's turn opens with the prompt and the messages it
        // carries.
        for envelope in &held {
            self.agent_message_row(emit, envelope, true);
        }
    }

    /// A person's answer to an ask of the thread being read: the agent's
    /// own, or a subagent's, answered alike.
    fn answer(&mut self, emit: &mut Emit, id: &[u8], answer: CodexAnswer) {
        let key = answer.ask_key;
        let Some(ask) = self.ask(emit, &key) else {
            return self.reject(emit, id, Refusal::ClosedAsk);
        };
        let parsed = answer.of;
        if let Some(codex_ask::Body::Plan(_)) = ask.body {
            return match parsed {
                Some(codex_answer::Of::Plan(plan)) => self.answer_plan(emit, id, &key, plan),
                _ => self.reject(emit, id, Refusal::Unsupported),
            };
        }
        if let Some(codex_answer::Of::Approve(approve)) = parsed {
            return self.approve(emit, id, &ask, approve.decision);
        }
        if let (Some(codex_ask::Body::Question(asked)), Some(codex_answer::Of::Reply(reply))) =
            (&ask.body, &parsed)
        {
            // Replying instead sends the words as a message, and a
            // subagent takes none.
            if self.speaking.is_some() {
                return self.reject(emit, id, Refusal::Unsupported);
            }
            return self.reply_instead(emit, id, &ask, asked, reply);
        }
        let Some((meta, parsed)) = self.asks.get(&key).cloned().zip(parsed) else {
            return self.reject(emit, id, Refusal::Unsupported);
        };
        let Some((response, closed)) = codex_answer_response(&ask, &meta, parsed) else {
            return self.reject(emit, id, Refusal::Unsupported);
        };
        self.answer_ask(emit, id, &key);
        self.asks.remove(&key);
        self.respond(emit, &meta.id, Ok(response));
        self.emit_ask(emit, &ask, meta.at_ms, Some(closed));
        self.accept(emit, id);
    }

    /// An approval: only a decision the request offered is sent, as the
    /// response the request paired with it.
    fn approve(&mut self, emit: &mut Emit, id: &[u8], ask: &CodexAsk, decision: i32) {
        let key = ask.key.clone();
        let Some(meta) = self.asks.get(&key).cloned() else {
            return self.reject(emit, id, Refusal::Unsupported);
        };
        let Some(response) = ask
            .decisions
            .iter()
            .position(|offered| *offered == decision)
            .and_then(|at| meta.responses.get(at))
            .and_then(|response| serde_json::from_str::<ClientResponse>(response).ok())
        else {
            return self.reject(emit, id, Refusal::Unsupported);
        };
        self.answer_ask(emit, id, &key);
        self.asks.remove(&key);
        let decision = CodexDecision::try_from(decision).unwrap_or_default();
        let granted = granted(decision, &response);
        self.respond(emit, &meta.id, Ok(response));
        let outcome = match decision {
            CodexDecision::Approve
            | CodexDecision::ApproveSession
            | CodexDecision::ApproveSimilar
            | CodexDecision::ApproveNetwork
            | CodexDecision::ApproveAlways => DecisionOutcome::Allowed,
            CodexDecision::Deny | CodexDecision::Abort => DecisionOutcome::Denied,
            CodexDecision::Unspecified => DecisionOutcome::Unknown,
        };
        self.decide(
            emit,
            &ask.item_key,
            ToolDecision {
                outcome: outcome as i32,
                note: String::new(),
                granted: granted.map(tool_decision::Granted::Codex),
            },
        );
        self.accept(emit, id);
    }
}

impl State {
    /// The open plan ask's key, if one is open.
    fn plan_ask(&self) -> Option<String> {
        let key = plan_ask_key(&self.proposed.as_ref()?.key);
        self.shared.asks().get(&key).is_some().then_some(key)
    }

    /// Records how the last plan was decided and sends its item again,
    /// then ends the turn that proposed it, which waited for this. A turn
    /// that ended without it (a new incarnation ends the last one's) keeps
    /// its plan as it was.
    fn decide_plan(&mut self, emit: &mut Emit, verdict: wire::PlanVerdict, note: Option<String>) {
        let Some(proposed) = &mut self.proposed else {
            return;
        };
        proposed.verdict = verdict as i32;
        proposed.note = note;
        if std::mem::take(&mut self.plan_turn_waits) {
            self.emit_plan(emit);
            self.shared
                .turn_ended(emit, wire::TurnOutcome::Completed, None);
        }
    }

    pub(super) fn emit_plan(&mut self, emit: &mut Emit) {
        let Some(proposed) = self.proposed.clone() else {
            return;
        };
        self.emit_item(
            emit,
            ItemDraft {
                key: proposed.key,
                text: proposed.text,
                body: item_body(codex_item::Kind::Plan(wire::Plan {
                    verdict: proposed.verdict,
                    note: proposed.note,
                    complete: proposed.complete,
                    permission: String::new(),
                })),
                at_ms: Some(proposed.at_ms),
                complete: proposed.complete,
                ..Default::default()
            },
        );
    }

    /// A turn in plan mode ended with a plan: Codex asks nothing, so amux
    /// opens the decision itself. True when it opened one.
    pub(super) fn open_plan_ask(&mut self, turn: &str) -> bool {
        let Some(proposed) = &self.proposed else {
            return false;
        };
        if proposed.turn != turn
            || !proposed.complete
            || proposed.verdict != wire::PlanVerdict::Undecided as i32
            || self.collaboration.as_deref() != Some("plan")
        {
            return false;
        }
        self.shared.open_ask(CodexAsk {
            key: plan_ask_key(&proposed.key),
            item_key: proposed.key.clone(),
            body: Some(codex_ask::Body::Plan(wire::PlanAsk {
                choices: vec![
                    wire::PlanChoice::Start as i32,
                    wire::PlanChoice::KeepPlanning as i32,
                ],
                switch_permission: String::new(),
            })),
            decisions: Vec::new(),
        });
        true
    }

    /// The agent left plan, whoever moved it: the waiting plan was
    /// approved.
    pub(super) fn left_plan(&mut self, emit: &mut Emit) {
        if self.collaboration.as_deref() == Some("plan") {
            return;
        }
        if let Some(key) = self.plan_ask() {
            self.shared.close_ask(&key);
            self.decide_plan(emit, wire::PlanVerdict::Approved, None);
        }
    }

    /// Something runs with the plan waiting, whoever started it (a turn,
    /// or an agent message that starts one): the mode it runs in says how
    /// the plan was decided.
    pub(super) fn plan_overtaken(&mut self, emit: &mut Emit) {
        if let Some(key) = self.plan_ask() {
            self.shared.close_ask(&key);
            let verdict = if self.collaboration.as_deref() == Some("plan") {
                wire::PlanVerdict::SentBack
            } else {
                wire::PlanVerdict::Approved
            };
            self.decide_plan(emit, verdict, None);
        }
    }

    /// The waiting plan is dismissed undecided: a stop, or the provider
    /// going.
    pub(super) fn plan_dismissed(&mut self, emit: &mut Emit) {
        if let Some(key) = self.plan_ask() {
            self.shared.close_ask(&key);
            self.decide_plan(emit, wire::PlanVerdict::Dismissed, None);
        }
    }

    /// The person replied in their own words instead of answering: the turn
    /// is interrupted, which withdraws the question, and the words go as
    /// the next prompt.
    fn reply_instead(
        &mut self,
        emit: &mut Emit,
        id: &[u8],
        ask: &CodexAsk,
        asked: &wire::QuestionAsk,
        reply: &wire::ReplyInstead,
    ) {
        let fits =
            reply.answers_so_far.is_empty() || reply.answers_so_far.len() == asked.questions.len();
        let Some(closed) =
            ask_item::replied(asked, reply).filter(|_| fits && !reply.text.trim().is_empty())
        else {
            return self.shared.reject(emit, id, Refusal::Unsupported);
        };
        if self.shared.answer(emit, id, &ask.key).is_none() {
            return;
        }
        let meta = self.asks.remove(&ask.key);
        self.emit_ask(emit, ask, meta.map_or(0, |meta| meta.at_ms), Some(closed));
        // The question, answered by the reply, is the turn's answer.
        self.shared.replied_instead(&ask.item_key);
        self.interrupt(emit);
        let prompt = wire::PromptInput {
            text: reply.text.clone(),
            ..Default::default()
        };
        if let Some(entry) = self.shared.admit_prompt(emit, id, prompt) {
            self.submit(emit, entry, Vec::new());
        }
    }

    /// Implement leaves plan for the default mode, keeping the permission,
    /// and starts a turn with Codex's own words; stay sends the note, if
    /// any, as the next prompt, still in plan mode.
    fn answer_plan(&mut self, emit: &mut Emit, id: &[u8], key: &str, plan: wire::PlanAnswer) {
        let (verdict, prompt) = match plan.choice() {
            wire::PlanChoice::Start => (wire::PlanVerdict::Approved, Some(IMPLEMENT.to_owned())),
            wire::PlanChoice::KeepPlanning => (
                wire::PlanVerdict::SentBack,
                plan.note.clone().filter(|note| !note.trim().is_empty()),
            ),
            _ => return self.shared.reject(emit, id, Refusal::Unsupported),
        };
        if self.shared.answer(emit, id, key).is_none() {
            return;
        }
        if verdict == wire::PlanVerdict::Approved {
            self.collaboration = Some("default".to_owned());
            self.overrides.mode = Some("default".to_owned());
        }
        let note = (verdict == wire::PlanVerdict::SentBack)
            .then_some(plan.note)
            .flatten();
        self.decide_plan(emit, verdict, note);
        let Some(text) = prompt else {
            return self.shared.accept(emit, id, false);
        };
        let prompt = wire::PromptInput {
            text,
            ..Default::default()
        };
        if let Some(entry) = self.shared.admit_prompt(emit, id, prompt) {
            self.submit(emit, entry, Vec::new());
        }
    }
}

/// The text the model sees for an agent message.
/// The client message id a prompt or steer goes to Codex with: its input
/// id, which Codex echoes on the user message it reports, so the echo is
/// told apart as a prompt or a steer by id rather than by order.
fn client_message_id(input_id: &[u8]) -> String {
    serde_pb::to_hex(input_id)
}

fn prompt_key(input_id: &[u8]) -> String {
    format!("prompt:{}", serde_pb::to_hex(input_id))
}

/// The key of the item that says how a command that ran on in the
/// background ended: one per command, apart from the command's own.
fn background_ended_key(id: &str) -> String {
    format!("ended:{id}")
}

/// A command left running in the background when its turn ended: final
/// then, since a finished turn never changes. What it does after is the
/// job list's (`Snapshot.jobs`), never its item's; how it ended is an item
/// of its own ([`background_ended_key`]).
fn backgrounded(work: &Work) -> bool {
    matches!(&work.of, Some(work::Of::Command(command)) if command.background)
}

fn work_complete(work: &Work) -> bool {
    !matches!(
        wire::ToolState::try_from(work.state).unwrap_or_default(),
        wire::ToolState::Pending | wire::ToolState::Running | wire::ToolState::Unspecified
    )
}

/// How Codex marks a note among a question's answers.
pub(crate) const USER_NOTE: &str = "user_note: ";

/// The response an answer sends, and how the ask's own item closes; None
/// when the answer does not fit the ask.
fn codex_answer_response(
    ask: &CodexAsk,
    meta: &AskMeta,
    answer: codex_answer::Of,
) -> Option<(ClientResponse, AskClosed)> {
    match (ask.body.as_ref()?, answer) {
        (codex_ask::Body::Question(asked), codex_answer::Of::Question(answer)) => {
            if answer.answers.len() != meta.questions.len() {
                return None;
            }
            let mut answers = std::collections::BTreeMap::new();
            for ((question, labels), response) in meta.questions.iter().zip(&answer.answers) {
                // A skipped question goes with no answers, and a note is
                // appended to its question's answers, as Codex's own form
                // sends them.
                let mut picked = Vec::new();
                for index in &response.selected {
                    picked.push(labels.get(*index as usize)?.clone());
                }
                picked.extend(response.other.clone());
                if let Some(note) = response
                    .note
                    .as_deref()
                    .filter(|note| !note.trim().is_empty())
                {
                    picked.push(format!("{USER_NOTE}{note}"));
                }
                answers.insert(
                    question.clone(),
                    Answer {
                        answers: picked,
                        extra: Default::default(),
                    },
                );
            }
            Some((
                ClientResponse::UserInput(UserInputResponse {
                    answers,
                    extra: Default::default(),
                }),
                ask_item::answered(asked, &answer)?,
            ))
        }
        (codex_ask::Body::McpForm(asked), codex_answer::Of::Form(form)) => {
            let action = form_action(form.action)?;
            let content = (action == ElicitationAction::Accept).then(|| {
                serde_json::from_slice(&form.content_json)
                    .unwrap_or_else(|_| Value::Object(Default::default()))
            });
            Some((
                elicitation_response(action, content, None),
                ask_item::form_sent(&form, &asked.schema_json),
            ))
        }
        (codex_ask::Body::McpLink(_), codex_answer::Of::Link(link)) => Some((
            elicitation_response(form_action(link.action)?, None, None),
            ask_item::link_answered(link.action),
        )),
        (codex_ask::Body::Access(asked), codex_answer::Of::Grant(grant)) => {
            let subset = |granted: &[String], asked: &[String]| {
                granted.iter().all(|path| asked.contains(path))
            };
            if !subset(&grant.read, &asked.read)
                || !subset(&grant.write, &asked.write)
                || (grant.network && !asked.network)
            {
                return None;
            }
            let files = (!grant.read.is_empty() || !grant.write.is_empty()).then(|| {
                Some(FileSystemPermissions {
                    read: Some(grant.read.clone()),
                    write: Some(grant.write.clone()),
                    extra: Default::default(),
                })
            });
            let network = grant.network.then(|| {
                Some(NetworkPermissions {
                    enabled: Some(true),
                    extra: Default::default(),
                })
            });
            let scope = if grant.for_session {
                GrantScope::Session
            } else {
                GrantScope::Turn
            };
            Some((
                ClientResponse::PermissionsApproval(PermissionsApprovalResponse {
                    permissions: PermissionProfile {
                        file_system: files,
                        network,
                        extra: Default::default(),
                    },
                    scope: Some(scope),
                    extra: Default::default(),
                }),
                ask_item::granted(&grant),
            ))
        }
        _ => None,
    }
}

/// The item an ask that is the work opens with; None for an approval,
/// whose decision lands on the unit of work it points at.
fn work_ask(ask: &CodexAsk) -> Option<AskItem> {
    let asked = match ask.body.as_ref()? {
        codex_ask::Body::Question(question) => wire::ask_item::Ask::Question(question.clone()),
        codex_ask::Body::McpForm(form) => wire::ask_item::Ask::Form(form.clone()),
        codex_ask::Body::McpLink(link) => wire::ask_item::Ask::Link(link.clone()),
        codex_ask::Body::Access(access) => wire::ask_item::Ask::Access(access.clone()),
        codex_ask::Body::Command(_)
        | codex_ask::Body::FileChange(_)
        | codex_ask::Body::McpTool(_)
        | codex_ask::Body::Plan(_) => return None,
    };
    Some(ask_item::opened(asked))
}

fn form_action(action: i32) -> Option<ElicitationAction> {
    Some(match FormAction::try_from(action).ok()? {
        FormAction::Accept => ElicitationAction::Accept,
        FormAction::Decline => ElicitationAction::Decline,
        FormAction::Cancel => ElicitationAction::Cancel,
        FormAction::Unspecified => return None,
    })
}

/// An answer to an MCP server's elicitation.
fn elicitation_response(
    action: ElicitationAction,
    content: Option<Value>,
    persist: Option<&str>,
) -> ClientResponse {
    ClientResponse::Elicitation(ElicitationResponse {
        action,
        content,
        meta: persist.map(|persist| codex_protocol::client::ElicitationResponseMeta {
            persist: Some(persist.to_owned()),
            extra: Default::default(),
        }),
        extra: Default::default(),
    })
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

const KIND: wire::Kind = wire::Kind::Codex;

impl Interpreter for Codex {
    type State = State;
    const KIND: wire::Kind = KIND;

    fn initial(spec: &AgentSpec) -> (State, Step) {
        let mut state = State::new(spec);
        let step = state.shared.initial_step(Self::unknown_snapshot());
        (state, step)
    }

    fn reincarnate(mut state: State, spec: &AgentSpec) -> (State, Step) {
        state.children_went();
        state.shared.reincarnate(spec);
        // The turn a waiting plan held open ended with the incarnation.
        state.plan_turn_waits = false;
        state.incarnation = spec.incarnation;
        state.launch = opening::OpenWith::of(spec);
        state.opening = opening::Opening::Initializing { since_ms: None };
        state.name = spec.name.clone();
        // A hidden thread goes with the process that held it, and so do
        // its commands and subagents.
        state.titling = Titling::Unasked;
        state.background = None;
        state.threads.clear();
        state.resume()
    }

    fn step(state: &mut State, event: Event) -> Stepped {
        let mut emit = Emit::default();
        match event {
            Event::Tick { at_ms } => {
                state.shared.tick(at_ms);
                state.opening_tick(&mut emit, at_ms);
                state.begin_overdue(&mut emit);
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
            Event::Rename { name } => state.rename(&mut emit, name),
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
            Event::Picture { item, picture } => state.picture(&mut emit, &item, picture),
        }
        state.draw_opening(&mut emit);
        if let Some(entry) = state.shared.next_queued() {
            state.submit(&mut emit, entry, Vec::new());
        }
        state.child_snapshots(&mut emit);
        state.report();
        let body = state.body();
        let notice = state.shared.notice(crate::notice::codex_ask);
        state.shared.finish(emit, body, notice)
    }

    fn pending_messages(state: &Self::State) -> Vec<Vec<u8>> {
        state.shared.pending_messages().iter().cloned().collect()
    }

    /// The opening's wait for `initialize` and its pause before asking
    /// again for a held thread, and an idle compaction, which falls due at
    /// a time its last tick may already have passed, when the turn that
    /// left the agent idle ended long after its last request: the next
    /// millisecond's tick starts it then.
    fn wake_at(state: &Self::State) -> Option<i64> {
        let compaction = state
            .idle_compact_at()
            .map(|at| at.max(state.shared.now_ms().saturating_add(1)));
        [compaction, state.opening_wake()]
            .into_iter()
            .flatten()
            .min()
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

    /// The shared holds, with two more of Codex's own: a command known to
    /// run on past its turn counts until its own `item/completed`, even
    /// before Codex lists its background terminals or if that fails, and
    /// every subagent thread still running.
    fn keys_in_use(state: &Self::State) -> Vec<crate::RequestId> {
        state.shared.keys_in_use()
    }

    fn open_requests(state: &Self::State) -> crate::OpenRequests {
        state.shared.open_requests()
    }

    fn holds(state: &Self::State) -> crate::Holds {
        let mut holds = state.shared.holds();
        let mut running: BTreeSet<String> = state
            .shared
            .jobs()
            .jobs
            .into_iter()
            .map(|job| job.item_key)
            .collect();
        running.extend(state.background.iter().flatten().cloned());
        holds.background_jobs = running.len();
        holds.subagents = state.threads.values().filter(|running| **running).count();
        holds
    }

    fn fact_shape(fact: &crate::Fact) -> crate::shape::FactShape {
        // What the agent process launched names the thread: none of it is
        // kept.
        if crate::Launch::of(fact).is_some() {
            return crate::shape::FactShape {
                variant: "launch".into(),
                ..Default::default()
            };
        }
        crate::shape::fact(fact)
    }

    fn input_shape(input: &Input) -> crate::shape::InputShape {
        crate::shape::codex_input(&input.body)
    }

    fn structure(state: &Self::State) -> crate::shape::Structure {
        state.shared.structure(|body| Self::item_shape(body).arm)
    }

    fn unknown_snapshot() -> Vec<u8> {
        unknown::codex().encode_to_vec()
    }

    fn describe_item(body: &[u8]) -> ItemView {
        describe_item(body)
    }

    fn describe_snapshot(snapshot: &wire::Snapshot) -> SnapshotView {
        describe_snapshot(snapshot)
    }

    #[cfg(any(test, feature = "golden"))]
    fn fixture_input(input_id: Vec<u8>, input: &FixtureInput) -> Option<Input> {
        codex_input(input_id, input)
    }

    #[cfg(any(test, feature = "golden"))]
    fn recording(format: &str, bytes: &[u8]) -> Result<Vec<Event>, String> {
        recording::read(format, bytes)
    }
}

fn describe_work(work: &Work) -> String {
    let mut text = match &work.of {
        Some(work::Of::Command(command)) => format!(
            "command {} cwd={}{}{}{}",
            clip(&command.command, 60),
            or_dash(&command.cwd),
            command
                .exit_code
                .map_or(String::new(), |code| format!(" exit={code}")),
            if command.background {
                " background"
            } else {
                ""
            },
            match command.output_dropped_bytes {
                0 => String::new(),
                dropped => format!(" dropped={dropped}"),
            }
        ),
        Some(work::Of::FileChange(change)) => format!(
            "file_change [{}]",
            change
                .changes
                .iter()
                .map(|file| format!(
                    "{} {}{}{} patch={}",
                    wire::FileChangeKind::try_from(file.kind)
                        .map_or("?", |kind| kind.as_str_name()),
                    file.path,
                    if file.move_to.is_empty() {
                        String::new()
                    } else {
                        format!(" -> {}", file.move_to)
                    },
                    file.line
                        .map(|line| format!(" line={line}"))
                        .unwrap_or_default(),
                    clip(&file.patch, 40)
                ))
                .collect::<Vec<_>>()
                .join("; ")
        ),
        Some(work::Of::Mcp(call)) => format!(
            "mcp {}·{} args={} result={}{}",
            call.server,
            call.tool,
            clip(&String::from_utf8_lossy(&call.arguments_json), 40),
            clip(&String::from_utf8_lossy(&call.result_json), 40),
            if call.error.is_empty() {
                String::new()
            } else {
                format!(" error={}", Value::String(call.error.clone()))
            }
        ),
        Some(work::Of::WebSearch(search)) => {
            format!("web_search {}", Value::String(search.query.clone()))
        }
        Some(work::Of::Image(image)) => format!(
            "image {} {}",
            if image.generated {
                "generated"
            } else {
                "viewed"
            },
            image.path
        ),
        Some(work::Of::Collab(collab)) => format!(
            "collab {} prompt={}{}",
            collab.tool,
            clip(&collab.prompt, 40),
            if collab.agent_ids.is_empty() {
                String::new()
            } else {
                // Named as the golden printer names a subagent's part.
                let agents: Vec<String> = collab
                    .agent_ids
                    .iter()
                    .map(|id| format!("sub-{}", &serde_pb::to_hex(id)[..8]))
                    .collect();
                format!(" agents=[{}]", agents.join(","))
            }
        ),
        None => "none".to_owned(),
    };
    text.push_str(&format!(
        " {}",
        wire::ToolState::try_from(work.state).map_or("?", |state| state.as_str_name())
    ));
    text.push_str(crate::describe::describe_class(work.class));
    if let Some(decision) = &work.decision {
        text.push_str(&format!(
            " decision={}{}",
            DecisionOutcome::try_from(decision.outcome)
                .map_or("?", |outcome| outcome.as_str_name()),
            crate::describe::describe_grant(decision.granted.as_ref()),
        ));
    }
    if let Some(started) = work.started_at_ms {
        text.push_str(&format!(" started={started}"));
    }
    if let Some(ended) = work.ended_at_ms {
        text.push_str(&format!(" ended={ended}"));
    }
    text
}

fn describe_item(body: &[u8]) -> ItemView {
    use codex_item::Kind;
    let item = CodexItem::decode(body).unwrap_or_default();
    let (arm, complete, text) = match item.kind {
        None => ("none", true, String::new()),
        Some(Kind::Prompt(_)) => ("prompt", true, String::new()),
        Some(Kind::Message(text)) => ("message", text.complete, String::new()),
        Some(Kind::Plan(plan)) => ("plan", plan.complete, crate::shared::describe_plan(&plan)),
        Some(Kind::CommandOutput(output)) => ("command_output", true, output.command),
        Some(Kind::SafetyCheck(check)) => (
            "safety_check",
            !check.running,
            format!("running={}", check.running),
        ),
        Some(Kind::WorkingNote(text)) => ("working_note", text.complete, String::new()),
        Some(Kind::Reasoning(reasoning)) => (
            "reasoning",
            reasoning.complete,
            format!(
                "summary=[{}]",
                reasoning
                    .summary
                    .iter()
                    .map(|part| clip(part, 60))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        ),
        // A command that ran on in the background and ended is a
        // background job's result, as Claude's notification of one is.
        Some(Kind::Work(work)) if backgrounded(&work) && work_complete(&work) => {
            ("task", true, describe_work(&work))
        }
        Some(Kind::Work(work)) => (
            "work",
            work_complete(&work) || backgrounded(&work),
            describe_work(&work),
        ),
        Some(Kind::Steer(_)) => ("steer", true, String::new()),
        Some(Kind::Compaction(compaction)) => (
            "compaction",
            true,
            crate::describe::describe_compaction(&compaction),
        ),
        Some(Kind::Boundary(boundary)) => (
            "boundary",
            true,
            format!(
                "{}{}",
                wire::BoundaryKind::try_from(boundary.kind).map_or("?", |kind| kind.as_str_name()),
                crate::describe::describe_cause(&boundary)
            ),
        ),
        Some(Kind::AgentMessage(message)) => (
            "agent_message",
            true,
            crate::shared::describe_agent_message(&message),
        ),
        Some(Kind::Error(error)) => (
            "error",
            true,
            format!(
                "{} {} retry={} {}/{}",
                error.error_kind,
                clip(&error.message, 80),
                error.will_retry,
                error.attempt,
                error.max_attempts,
            ),
        ),
        Some(Kind::Unrecognized(unrecognized)) => (
            "unrecognized",
            true,
            format!(
                "{} {}",
                unrecognized.fact_type,
                Value::String(unrecognized.summary)
            ),
        ),
        Some(Kind::Ask(item)) => ("ask", true, ask_item::describe(&item)),
        Some(Kind::Verdict(verdict)) => (
            "verdict",
            true,
            format!(
                "{}:{} risk={} on={} {}",
                wire::ReviewStatus::try_from(verdict.status).map_or("?", |status| status
                    .as_str_name()
                    .trim_start_matches("REVIEW_STATUS_")),
                verdict.status_word,
                or_dash(&verdict.risk),
                or_dash(&verdict.item_key),
                clip(&verdict.rationale, 60)
            ),
        ),
    };
    ItemView {
        arm: arm.into(),
        complete,
        text,
    }
}

/// Whether an answer allows something for the rest of Codex's session: a
/// command or file change accepted for the session, permissions granted
/// for it, or a tool server's form accepted to persist for it. Codex keeps
/// these only in its process, and nothing re-applies them after a resume,
/// so an agent holding one must not be suspended.
fn for_session(response: &ClientResponse) -> bool {
    match response {
        ClientResponse::CommandApproval(answer) => matches!(
            answer.decision,
            CommandDecision::Plain(codex_protocol::server::Decision::AcceptForSession)
        ),
        ClientResponse::PermissionsApproval(answer) => {
            answer.scope == Some(codex_protocol::client::GrantScope::Session)
        }
        ClientResponse::Elicitation(answer) => answer
            .meta
            .as_ref()
            .is_some_and(|meta| meta.persist.as_deref() == Some("session")),
        ClientResponse::UserInput(_) => false,
    }
}

/// What an approval allows from now on, read from the answer sent: the
/// rule it carries, or the session-wide choice.
fn granted(decision: CodexDecision, response: &ClientResponse) -> Option<CodexGrant> {
    let of = match response {
        ClientResponse::CommandApproval(answer) => match &answer.decision {
            CommandDecision::AcceptWithExecpolicyAmendment {
                accept_with_execpolicy_amendment: rule,
            } => Some(codex_grant::Of::CommandPrefix(wire::CommandPrefix {
                words: rule.execpolicy_amendment.clone(),
            })),
            CommandDecision::ApplyNetworkPolicyAmendment {
                apply_network_policy_amendment: choice,
            } if choice.network_policy_amendment.action == "allow" => {
                Some(codex_grant::Of::NetworkHosts(wire::NetworkHosts {
                    hosts: vec![choice.network_policy_amendment.host.clone()],
                }))
            }
            _ => None,
        },
        _ => None,
    };
    of.or(match decision {
        CodexDecision::ApproveSession => Some(codex_grant::Of::Session(wire::Empty {})),
        CodexDecision::ApproveAlways => Some(codex_grant::Of::Always(wire::Empty {})),
        _ => None,
    })
    .map(|of| CodexGrant { of: Some(of) })
}

fn describe_ask(ask: &CodexAsk) -> String {
    let body = match &ask.body {
        Some(codex_ask::Body::Command(command)) => format!(
            "command {} reason={}{}{}",
            clip(&command.command, 50),
            Value::String(command.reason.clone()),
            if command.allow_prefix.is_empty() {
                String::new()
            } else {
                format!(" prefix={:?}", command.allow_prefix)
            },
            if command.network_hosts.is_empty() {
                String::new()
            } else {
                format!(" hosts={:?}", command.network_hosts)
            }
        ),
        Some(codex_ask::Body::FileChange(change)) => format!(
            "file_change files={} reason={}{}",
            change.changes.len(),
            Value::String(change.reason.clone()),
            if change.grant_root.is_empty() {
                String::new()
            } else {
                format!(" root={}", change.grant_root)
            }
        ),
        Some(codex_ask::Body::McpTool(tool)) => format!(
            "mcp_tool {}·{} args={}",
            tool.server,
            tool.tool,
            clip(&String::from_utf8_lossy(&tool.arguments_json), 40)
        ),
        Some(codex_ask::Body::McpForm(form)) => format!(
            "form {} {} schema={}",
            form.server,
            clip(&form.message, 50),
            clip(&String::from_utf8_lossy(&form.schema_json), 40)
        ),
        Some(codex_ask::Body::McpLink(link)) => {
            format!(
                "link {} {} {}",
                link.server,
                clip(&link.message, 50),
                link.url
            )
        }
        Some(codex_ask::Body::Access(access)) => format!(
            "access reason={} read={:?} write={:?} network={}{}",
            Value::String(access.reason.clone()),
            access.read,
            access.write,
            access.network,
            if access.network_hosts.is_empty() {
                String::new()
            } else {
                format!(" hosts={:?}", access.network_hosts)
            }
        ),
        Some(codex_ask::Body::Plan(plan)) => crate::shared::describe_plan_ask(plan),
        Some(codex_ask::Body::Question(question)) => format!(
            "question [{}]",
            question
                .questions
                .iter()
                .map(|question| format!(
                    "{}{}{}{} ({})",
                    Value::String(question.question.clone()),
                    if question.multi_select { " multi" } else { "" },
                    if question.allow_other { " other" } else { "" },
                    if question.secret { " secret" } else { "" },
                    question
                        .options
                        .iter()
                        .map(|option| format!(
                            "{}{}",
                            option.label,
                            if option.recommended { "*" } else { "" }
                        ))
                        .collect::<Vec<_>>()
                        .join("|")
                ))
                .collect::<Vec<_>>()
                .join("; ")
        ),
        None => "none".into(),
    };
    format!(
        "{}→{} {} decisions=[{}]",
        ask.key,
        or_dash(&ask.item_key),
        body,
        ask.decisions
            .iter()
            .map(|decision| CodexDecision::try_from(*decision)
                .map_or("?", |decision| decision.as_str_name())
                .trim_start_matches("CODEX_DECISION_"))
            .collect::<Vec<_>>()
            .join(",")
    )
}

fn describe_snapshot(envelope: &wire::Snapshot) -> SnapshotView {
    let snapshot = CodexSnapshot::decode(envelope.body.as_slice()).unwrap_or_default();
    let context = envelope.context.unwrap_or_default();
    let servers = &envelope.tool_servers;
    SnapshotView {
        asks: snapshot
            .asks
            .iter()
            .map(|ask| (ask.key.clone(), ask.item_key.clone()))
            .collect(),
        text: format!(
            "asks=[{}] approval={} context={} plan={} servers={}",
            snapshot
                .asks
                .iter()
                .map(describe_ask)
                .collect::<Vec<_>>()
                .join("; "),
            snapshot.approval_policy.as_deref().unwrap_or("?"),
            if context.known {
                format!(
                    "{}/{}",
                    context.used_tokens,
                    context
                        .window_tokens
                        .map_or("?".to_owned(), |window| window.to_string())
                )
            } else {
                "?".into()
            },
            describe_tasks(&snapshot.plan.unwrap_or_default()),
            crate::shared::describe_servers(servers),
        ),
    }
}

/// A count with its thousands marked: 1,048,576.
fn thousands(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    /// A prompt that starts with an absolute path is words, not a command:
    /// a command's name holds no further slash.
    #[test]
    fn a_prompt_starting_with_a_path_is_not_a_command() {
        use super::Command;
        assert_eq!(Command::parse("/Users/me/src/lib.rs has a bug"), None);
        assert_eq!(Command::parse("/etc/hosts"), None);
        assert_eq!(Command::parse("/ alone"), None);
        assert_eq!(Command::parse("/compact"), Some(Ok(Command::Compact)));
        assert_eq!(Command::parse("/status"), Some(Err(())));
        assert_eq!(
            Command::parse("/review src/lib.rs"),
            Some(Ok(Command::Review("src/lib.rs".into())))
        );
    }
}

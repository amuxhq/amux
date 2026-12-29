//! The authored script a fake provider plays.
//!
//! A script is the model's side of a session: what it says, which tools it
//! calls, what it asks, and when it stops. How the provider reacts to the
//! host — handshakes, echoes of what was sent, queueing and folding of
//! messages written mid-turn, answers to control requests — is the fake's
//! protocol engine, not the script, so every script gets the same provider
//! behaviour.
//!
//! Steps run in order. When the fake is idle it waits for the next prompt
//! (or injected message) and then plays steps until a [`Step::TurnEnd`]. An
//! [`Step::Ask`] blocks until the host answers it. A [`Step::WaitFor`]
//! blocks until a file exists, so a test can hold a turn open while it
//! kills a daemon; a [`Step::Pause`] keeps it busy for a while. When the steps run out the fake stays idle until its
//! input closes, then exits 0; [`Step::Exit`] ends the process early.
//!
//! The script is a crate of its own, below the fakes that play it, so what
//! only writes scripts (the protocol models) is not rebuilt when a fake's
//! engine changes. `provider_fakes::script` is this crate, re-exported.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The environment variable naming the script a fake plays.
pub const SCRIPT_ENV: &str = "AMUX_FAKE_SCRIPT";
/// The environment variable naming a recording a fake plays back verbatim.
pub const PLAYBACK_ENV: &str = "AMUX_FAKE_PLAYBACK";
/// The environment variable naming a file a stdio fake appends every line
/// its host writes to, so a test can see exactly what the provider got.
pub const INPUT_LOG_ENV: &str = "AMUX_FAKE_INPUT_LOG";
/// The environment variable naming a file a fake writes its environment
/// to as it starts, a JSON object of each variable's value, so a test can
/// see what the provider was started with.
pub const ENV_LOG_ENV: &str = "AMUX_FAKE_ENV_LOG";

/// Write this process's environment to the env log, when the environment
/// names one.
pub fn log_env() {
    let Some(path) = std::env::var_os(ENV_LOG_ENV) else {
        return;
    };
    let env: std::collections::BTreeMap<String, String> = std::env::vars_os()
        .map(|(key, value)| {
            (
                key.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect();
    let written = serde_json::to_vec(&env)
        .map_err(std::io::Error::other)
        .and_then(|text| std::fs::write(&path, text));
    if let Err(error) = written {
        eprintln!("env log {}: {error}", Path::new(&path).display());
    }
}

/// Append one host line to the input log, when the environment names one.
pub fn log_input(line: &str) {
    use std::io::Write as _;

    let Some(path) = std::env::var_os(INPUT_LOG_ENV) else {
        return;
    };
    let appended = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| writeln!(file, "{line}"));
    if let Err(error) = appended {
        eprintln!("input log {}: {error}", Path::new(&path).display());
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    #[serde(default)]
    pub steps: Vec<Step>,
    /// The model the session reports when the launch names none.
    #[serde(default)]
    pub model: Option<String>,
    /// The models the session offers: Claude's initialize answer,
    /// Codex's `model/list`. None scripted offers the session's model with
    /// efforts low, medium and high.
    #[serde(default)]
    pub models: Vec<OfferedModel>,
    /// The commands the session offers: Claude's slash commands,
    /// Codex's skills.
    #[serde(default)]
    pub commands: Vec<OfferedCommand>,
    /// The tool servers Claude reports at the start of each turn,
    /// with their state (`connected`, `failed`, `needs-auth`).
    #[serde(default)]
    pub servers: Vec<ServerState>,
    /// How long the provider takes between a message's chunks, where it
    /// streams them, as a model writing does.
    #[serde(default)]
    pub chunk_ms: u64,
    /// How long each completed turn says it took (Claude's result
    /// `duration_ms`, which a chat shows as "Worked 6m"); 1 ms when unset.
    #[serde(default)]
    pub turn_ms: Option<u64>,
    /// File tools change the files they name, as the real tools do: a
    /// Write writes its content, an Edit replaces its old string, a Codex
    /// patch writes each file it adds. Off by default, so a script's paths
    /// need not exist.
    #[serde(default)]
    pub edit_files: bool,
    /// The version `--version` prints and the handshake reports; the
    /// fake's own when unset.
    #[serde(default)]
    pub version: Option<String>,
    /// The provider is signed out of its account: Claude's
    /// initialize answer names no account, Codex's `account/read` none.
    #[serde(default)]
    pub signed_out: bool,
    /// The account the provider is signed in to, and what it says of it.
    #[serde(default)]
    pub account: Account,
    /// Codex asked to finish (the end of its input, or SIGTERM) takes this
    /// many milliseconds to exit once its running turn has ended, still
    /// holding its thread, as a real server can take seconds. None by
    /// default: it exits at once.
    #[serde(default)]
    pub exit_ms: u64,
    /// What an ACP agent is and offers (fake-acp only).
    #[serde(default)]
    pub acp: AcpAgent,
    /// The chats the provider already has, to list and to copy (fake-codex,
    /// fake-acp). Claude's are transcripts on disk.
    #[serde(default)]
    pub chats: Vec<PastChat>,
}

/// A chat a provider had before it was started.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PastChat {
    pub session: String,
    pub folder: String,
    pub title: String,
    pub last_used_at_ms: i64,
    /// The client that started it, as Codex keeps; Codex's own terminal
    /// when empty.
    pub originator: String,
    /// Each turn's prompt and reply; a command ran between them.
    pub turns: Vec<(String, String)>,
    /// A copy's history is given only once this file exists.
    pub held_until: Option<PathBuf>,
}

/// What a scripted ACP agent says it is and can do, and how it acts where
/// the recorded agents differ (each choice names the recording under
/// `crates/interpret/fixtures/acp/live/` that shows it).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AcpAgent {
    /// `agentInfo.name`; the version is the script's `version`.
    pub name: String,
    /// No `agentInfo` at all, as Grok sends none (`grok-catalogue`).
    pub anonymous: bool,
    /// `session/load`: offered as `loadSession` and a `load` session
    /// capability (Antigravity offers both, `agy-catalogue`).
    pub load: bool,
    /// `session/resume`, offered as a `resume` session capability. With
    /// neither this nor `load` the agent cannot reopen a session in a new
    /// process.
    pub resume: bool,
    /// `session/list` and `session/fork`, over the script's
    /// [`Script::chats`]: without both, a chat from outside amux cannot be
    /// continued (Grok forks nothing).
    pub list: bool,
    pub fork: bool,
    /// `session/list` names only the chats of the folder it is asked of,
    /// and none when it names no folder, as OpenCode's does of chats in a
    /// repository.
    pub lists_by_folder: bool,
    /// The prompt capabilities: images and embedded resources.
    pub image: bool,
    pub embedded_context: bool,
    /// The session's `mode` option; Antigravity's four modes when unset
    /// (`agy-config`), and no mode option when empty (as Grok).
    pub modes: Option<Vec<OfferedMode>>,
    /// The id of the thought-level option, whose category is what a client
    /// reads: `thought_level` (Antigravity), `effort` (OpenCode) or
    /// `reasoning_effort` (Grok).
    pub thought_level_id: String,
    /// What a `session/prompt` sent while a turn runs does.
    pub mid_turn: MidTurn,
    /// How many of the turn's chunks still stream after `session/cancel`
    /// before the `cancelled` answer: Antigravity streamed two
    /// (`agy-cancel`).
    pub cancel_chunks: usize,
    /// `session/resume` and `session/load` refuse every session, as for one
    /// the agent no longer has.
    pub refuse_reopen: bool,
    /// A reopened session comes back with the agent's default model,
    /// thought level and mode, as Antigravity's does (`agy-resume`); the
    /// others keep what was set.
    pub forgets_settings: bool,
    /// The protocol version `initialize` answers with; ACP's own, 1, unless
    /// set.
    pub protocol_version: u16,
    /// A request method the agent never answers, as an agent stuck at its
    /// start would not (`initialize`, `session/new`, ...).
    pub unanswered: Option<String>,
    /// Signed out until this file exists, as an agent a person signs in to
    /// meanwhile: each session it is asked to open checks again. One that
    /// starts with `~/` is in the home it runs in.
    pub signed_in_at: Option<PathBuf>,
}

impl Default for AcpAgent {
    fn default() -> Self {
        Self {
            name: "Fake ACP Agent".into(),
            anonymous: false,
            load: true,
            resume: true,
            list: true,
            fork: true,
            lists_by_folder: false,
            image: true,
            embedded_context: true,
            modes: None,
            thought_level_id: "thought_level".into(),
            mid_turn: MidTurn::default(),
            cancel_chunks: 2,
            refuse_reopen: false,
            forgets_settings: false,
            signed_in_at: None,
            protocol_version: 1,
            unanswered: None,
        }
    }
}

/// What an ACP agent does with a prompt sent while one runs, as the
/// recorded agents differ (`*-mid_turn`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MidTurn {
    /// Run it as its own turn once the running one is answered (Grok).
    #[default]
    Queue,
    /// Answer the running prompt `end_turn` at once and go on with the
    /// turn under the new one (Antigravity).
    Steer,
    /// Play the new prompt's turn straight after the running one's, then
    /// answer both at once with the same answer (OpenCode).
    Together,
}

/// A mode an ACP session offers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfferedMode {
    pub value: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
}

/// A tool server as Claude reports it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerState {
    pub name: String,
    pub status: String,
}

/// A model a scripted session offers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfferedModel {
    pub value: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub description: String,
    /// Its effort levels, in order.
    #[serde(default)]
    pub efforts: Vec<String>,
    #[serde(default)]
    pub default_effort: Option<String>,
    /// The model id an alias stands for, as Claude reports it
    /// ("default" stands for "claude-opus-5[1m]").
    #[serde(default)]
    pub resolved_model: Option<String>,
}

impl OfferedModel {
    /// The one model a script that names none offers.
    pub fn standard(value: &str) -> Self {
        Self {
            value: value.to_owned(),
            display_name: None,
            description: "The scripted model".into(),
            efforts: ["low", "medium", "high"].map(str::to_owned).to_vec(),
            default_effort: Some("medium".into()),
            resolved_model: None,
        }
    }

    /// What the session offers: the scripted models, or the standard one.
    pub fn offered(scripted: &[Self], model: &str) -> Vec<Self> {
        if scripted.is_empty() {
            vec![Self::standard(model)]
        } else {
            scripted.to_vec()
        }
    }

    pub fn display_name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.value)
    }
}

/// A command a scripted session offers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfferedCommand {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub argument_hint: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    /// Streamed assistant text: one message, delivered chunk by chunk where
    /// the provider streams.
    Text { chunks: Vec<String> },
    /// Reasoning before the next step.
    Thinking { text: String },
    /// A tool call that runs without asking.
    Tool(Tool),
    /// Something the host must answer before the turn goes on.
    Ask(Ask),
    /// Hold the turn until this file exists.
    WaitFor { path: PathBuf },
    /// Stay busy for this long, as a model at work does.
    Pause { ms: u64 },
    /// Start `sh -c command` as a session of its own, as Claude's and
    /// Codex's tool shells are, and go on without waiting for it: what a
    /// long command leaves running under the provider, out of reach of a
    /// kill of the provider's own process group.
    Spawn { command: String },
    /// Finish the turn successfully.
    TurnEnd,
    /// Exit the provider process with this code, mid-turn or not.
    Exit { code: i32 },
    /// The account's usage limits as the provider reports them
    /// (Claude, Codex). One reached fails the turn where its steps end, as
    /// Claude's does.
    Usage(Usage),
    /// The provider's credential is refused, and the turn fails on it:
    /// Claude says so in an error message, without retrying, and
    /// ends the turn; Codex reconnects a few times and fails the turn.
    AuthFailed { message: String },
    /// Play `steps` this many times in a row, as if written out: a flood
    /// of messages without a script the size of the flood. `{pass}` in the
    /// text or thinking of a step directly inside becomes the pass's
    /// number, counted from 1, so a watcher can tell the messages apart.
    Repeat {
        times: usize,
        steps: Vec<Step>,
        /// The passes already played, as the repeat unrolls.
        #[serde(skip)]
        played: usize,
    },
    /// Subagents the model starts together and waits for: each plays its
    /// own steps as the provider runs a subagent (Codex: a child thread on
    /// the same server), the subagents' steps taking turns so their items
    /// interleave as parallel ones do. The parent's turn goes on once the
    /// last has finished.
    Subagents { agents: Vec<Subagent> },
    /// A tool call in an ACP agent's own terms (fake-acp).
    Call(Call),
    /// A call of a tool on one of the tool servers the session was given
    /// (fake-acp), named as Antigravity names it: `mcp_<server>_<tool>`.
    ToolServer(ToolServerCall),
    /// How much of its context window the session has used: ACP's
    /// `usage_update` (fake-acp).
    Context { used: u64, size: u64 },
    /// The title the agent gives the session: ACP's `session_info_update`
    /// (fake-acp).
    Title { title: String },
    /// End the turn with this ACP stop reason (`end_turn`, `max_tokens`,
    /// `max_turn_requests`, `refusal`, `cancelled`) (fake-acp).
    Stop { reason: String },
}

/// An ACP tool call: announced `pending`, asked about when `ask` names
/// the options, then `in_progress` and `completed` (or `failed` when the
/// outcome is an error or the person rejects it).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    /// ACP's tool kind: read, edit, delete, move, search, execute, think,
    /// fetch or other.
    pub kind: String,
    pub title: String,
    /// The agent's own name for the tool; one for the kind when unset.
    #[serde(default)]
    pub name: Option<String>,
    /// What the tool was given (`rawInput`).
    #[serde(default)]
    pub input: Option<Value>,
    /// The files it touches.
    #[serde(default)]
    pub locations: Vec<String>,
    /// The change it makes to a file, shown in the ask and the completed
    /// call. With the script's `edit_files` the file is written.
    #[serde(default)]
    pub diff: Option<Diff>,
    /// Ask permission first, offering this set of options.
    #[serde(default)]
    pub ask: Option<Offer>,
    #[serde(default)]
    pub outcome: Outcome,
}

/// A file's text before and after a call.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diff {
    pub path: String,
    #[serde(default)]
    pub old_text: String,
    pub new_text: String,
}

/// The options an ACP permission request offers, as the recorded agents
/// offer them (`agy-allow`, `opencode-allow_always`); nobody offered
/// `reject_always`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Offer {
    /// Antigravity's: allow once or deny.
    Once,
    /// OpenCode's: allow once, always allow or reject. An always answer
    /// holds for the rest of the process: the same title is not asked
    /// about again.
    Always,
}

/// A call of a tool on a tool server the session was given.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolServerCall {
    pub server: String,
    pub tool: String,
    #[serde(default)]
    pub input: Option<Value>,
    #[serde(default)]
    pub ask: Option<Offer>,
    #[serde(default)]
    pub outcome: Outcome,
}

/// One subagent of a [`Step::Subagents`]: its task and what it does. Its
/// steps are a turn's (text, thinking, tools, asks, pauses); they end when
/// they run out, so a subagent has no `turn_end` of its own.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subagent {
    /// What the parent asked it to do.
    pub task: String,
    /// The name the provider gives it (Codex's nickname); one of the
    /// provider's own when unset.
    #[serde(default)]
    pub nickname: Option<String>,
    /// Its turn waits until a client has read its thread and been answered,
    /// as a client reading the nickname at the spawn sees Codex answer
    /// before the child's turn starts. Without it the turn starts at once.
    #[serde(default)]
    pub await_read: bool,
    /// Started in the background, as Claude starts one unless its call asks
    /// otherwise (Claude only): its call returns at once, the
    /// turn that started it goes on and may end while it works, and its
    /// steps play while no turn runs. Its end starts a turn of its own on
    /// its notification, which plays the script's next steps.
    #[serde(default)]
    pub background: bool,
    #[serde(default)]
    pub steps: Vec<Step>,
}

/// A tool call. The class picks a tool of that class when no name is given:
/// exploration reads, consequential runs a command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    #[serde(default)]
    pub name: Option<String>,
    pub class: ToolClass,
    /// The call's input in the provider's terms; a default for the class
    /// otherwise.
    #[serde(default)]
    pub input: Option<Value>,
    #[serde(default)]
    pub outcome: Outcome,
    /// The call runs until this file exists, as a long command does, so a
    /// test can write to the provider while a tool is running. A command
    /// run in the background returns at once and its job runs until then.
    #[serde(default)]
    pub wait_for: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolClass {
    Exploration,
    Consequential,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    #[serde(default)]
    pub output: String,
    /// The tool ran and failed.
    #[serde(default)]
    pub error: bool,
    /// The command prints `output` this many times as it runs, `{piece}`
    /// in it numbered from 1: a long build's log without a script the size
    /// of the log. Codex streams each piece as it is printed; the others
    /// return the pieces joined.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pieces: Option<usize>,
    /// The call runs this long before it returns, so its row shows a
    /// believable duration; at once when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
}

impl Outcome {
    /// What the command prints, a piece at a time.
    pub fn printed(&self) -> impl Iterator<Item = String> + '_ {
        let pieces = self.pieces;
        (1..=pieces.unwrap_or(1)).map(move |piece| match pieces {
            Some(_) => self.output.replace("{piece}", &piece.to_string()),
            None => self.output.clone(),
        })
    }

    /// Everything the command printed.
    pub fn text(&self) -> String {
        self.printed().collect()
    }

    /// When a call started now returns.
    pub fn until(&self) -> tokio::time::Instant {
        tokio::time::Instant::now() + std::time::Duration::from_millis(self.ms.unwrap_or(0))
    }
}

/// Every kind of ask the providers raise. Not every provider raises every
/// kind; a script asking a provider for one it cannot raise fails to load.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Ask {
    /// Permission to make this call; allowed, it runs with its outcome.
    Permission(Tool),
    /// Multiple-choice questions.
    Question { questions: Vec<Question> },
    /// A plan to approve before the work starts.
    Plan { markdown: String },
    /// A tool server's form.
    Form {
        server: String,
        message: String,
        schema: Schema,
    },
    /// A tool server's request to open a link.
    Link {
        server: String,
        message: String,
        url: String,
    },
    /// Wider access for the rest of the turn or session (Codex).
    Grant { reason: String, paths: Vec<String> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub question: String,
    pub header: String,
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub multi_select: bool,
    /// Codex: an answer may be typed instead of picked.
    #[serde(default)]
    pub other: bool,
    /// Codex: the answer is a secret.
    #[serde(default)]
    pub secret: bool,
}

/// A tool server's form schema, kept exactly as written: a parsed JSON
/// value would sort its keys, and the order of its properties is the order
/// the form asks for them.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Schema(pub Box<serde_json::value::RawValue>);

impl Schema {
    pub fn text(&self) -> &str {
        self.0.get()
    }

    /// The schema on one line, its keys in their order: whitespace outside
    /// strings dropped.
    pub fn compact(&self) -> String {
        let mut out = String::with_capacity(self.text().len());
        let (mut quoted, mut escaped) = (false, false);
        for c in self.text().chars() {
            if quoted {
                out.push(c);
                match (escaped, c) {
                    (true, _) => escaped = false,
                    (false, '\\') => escaped = true,
                    (false, '"') => quoted = false,
                    _ => {}
                }
            } else if c == '"' {
                quoted = true;
                out.push(c);
            } else if !c.is_whitespace() {
                out.push(c);
            }
        }
        out
    }
}

impl PartialEq for Schema {
    fn eq(&self, other: &Schema) -> bool {
        self.text() == other.text()
    }
}

/// Where a frame carries a form schema, written out as the schema's own
/// text when the frame is sent.
pub const SCHEMA_SLOT: &str = "__fake_schema__";

/// One option of a question: its label, or the label with a description
/// and a preview (Claude).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum QuestionOption {
    Label(String),
    Full {
        label: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        preview: Option<String>,
    },
}

impl From<&str> for QuestionOption {
    fn from(label: &str) -> Self {
        QuestionOption::Label(label.to_owned())
    }
}

impl QuestionOption {
    pub fn label(&self) -> &str {
        match self {
            QuestionOption::Label(label) | QuestionOption::Full { label, .. } => label,
        }
    }

    /// Its description; the label where none is given.
    pub fn description(&self) -> &str {
        match self {
            QuestionOption::Full {
                description: Some(description),
                ..
            } => description,
            option => option.label(),
        }
    }

    pub fn preview(&self) -> Option<&str> {
        match self {
            QuestionOption::Full { preview, .. } => preview.as_deref(),
            QuestionOption::Label(_) => None,
        }
    }
}

/// A provider's account: what it says when asked with no turn running, and
/// what each completed turn spends of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Account {
    /// The fake's own when unset.
    pub email: Option<String>,
    /// Every window, as the provider lists them when asked; none, and the
    /// account has no limits to list.
    pub limits: Vec<ListedWindow>,
    /// The ids of the resets it was given (Codex). Redeeming one empties
    /// every window; what was redeemed is kept beside the script, for the
    /// fakes started with it since.
    pub resets: Vec<String>,
    /// What each completed turn spends; unset, next to nothing.
    pub tokens: Option<TurnTokens>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListedWindow {
    /// `five_hour` or `seven_day`.
    pub name: String,
    /// The model or group of models it counts; every one when unset.
    #[serde(default)]
    pub scope: Option<String>,
    pub used_percent: f64,
    /// When it resets, in seconds from now; unset, it has not started.
    #[serde(default)]
    pub resets_in_s: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TurnTokens {
    /// Neither read from the cache nor written to it.
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// Thinking included.
    pub output: u64,
    pub thinking: u64,
    /// What the provider says it cost, in dollars (Claude).
    pub cost: f64,
}

/// Usage limits, as both providers report them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Usage {
    /// `allowed`, `allowed_warning` (near a limit) or `rejected` (a limit
    /// reached), in Claude's words.
    pub status: String,
    pub windows: Vec<UsageWindow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageWindow {
    /// `five_hour` or `seven_day`.
    pub name: String,
    /// How much of it is used, out of 100.
    pub used_percent: f64,
    /// When it resets, in seconds from now.
    pub resets_in_s: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum ScriptError {
    #[error("reading script {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("parsing script {path}: {source}")]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("{provider} cannot raise a {ask} ask")]
    Unsupported {
        provider: &'static str,
        ask: &'static str,
    },
    #[error("{provider} cannot play a {step} step")]
    UnsupportedStep {
        provider: &'static str,
        step: &'static str,
    },
}

impl Script {
    pub fn load(path: &Path) -> Result<Self, ScriptError> {
        let bytes = std::fs::read(path).map_err(|source| ScriptError::Read {
            path: path.to_owned(),
            source,
        })?;
        serde_json::from_slice(&bytes).map_err(|source| ScriptError::Parse {
            path: path.to_owned(),
            source,
        })
    }

    /// Refuse asks this provider has no way to raise, and steps it has no
    /// way to play (`plays` names the provider-specific ones it can).
    pub fn check(
        &self,
        provider: &'static str,
        raises: &[&str],
        plays: &[&str],
    ) -> Result<(), ScriptError> {
        check_steps(&self.steps, provider, raises, plays)
    }
}

impl Ask {
    pub fn kind(&self) -> &'static str {
        match self {
            Ask::Permission(_) => "permission",
            Ask::Question { .. } => "question",
            Ask::Plan { .. } => "plan",
            Ask::Form { .. } => "form",
            Ask::Link { .. } => "link",
            Ask::Grant { .. } => "grant",
        }
    }
}

impl Tool {
    pub fn is_exploration(&self) -> bool {
        self.class == ToolClass::Exploration
    }
}

fn check_steps(
    steps: &[Step],
    provider: &'static str,
    raises: &[&str],
    plays: &[&str],
) -> Result<(), ScriptError> {
    for step in steps {
        match step {
            Step::Ask(ask) if !raises.contains(&ask.kind()) => {
                return Err(ScriptError::Unsupported {
                    provider,
                    ask: ask.kind(),
                });
            }
            Step::Repeat { steps, .. } => check_steps(steps, provider, raises, plays)?,
            Step::Subagents { agents } => {
                if !plays.contains(&"subagents") {
                    return Err(ScriptError::UnsupportedStep {
                        provider,
                        step: "subagents",
                    });
                }
                for agent in agents {
                    if agent.background && !plays.contains(&"background_subagents") {
                        return Err(ScriptError::UnsupportedStep {
                            provider,
                            step: "background subagents",
                        });
                    }
                    if let Some(step) = agent.steps.iter().find_map(Step::outside_a_subagent) {
                        return Err(ScriptError::UnsupportedStep { provider, step });
                    }
                    check_steps(&agent.steps, provider, raises, plays)?;
                }
            }
            step => {
                if let Some(kind) = step.provider_kind()
                    && !plays.contains(&kind)
                {
                    return Err(ScriptError::UnsupportedStep {
                        provider,
                        step: kind,
                    });
                }
            }
        }
    }
    Ok(())
}

impl Step {
    /// The name of a step only some providers can play.
    pub fn provider_kind(&self) -> Option<&'static str> {
        match self {
            Step::Usage(_) => Some("usage"),
            Step::AuthFailed { .. } => Some("auth_failed"),
            Step::Subagents { .. } => Some("subagents"),
            Step::Call(_) => Some("call"),
            Step::ToolServer(_) => Some("tool_server"),
            Step::Context { .. } => Some("context"),
            Step::Title { .. } => Some("title"),
            Step::Stop { .. } => Some("stop"),
            _ => None,
        }
    }

    /// The name of a step only a turn can play, not a subagent inside one:
    /// what ends or reports on the whole session, and subagents of its own.
    fn outside_a_subagent(&self) -> Option<&'static str> {
        match self {
            Step::TurnEnd => Some("turn_end in a subagent"),
            Step::Exit { .. } => Some("exit in a subagent"),
            Step::Usage(_) => Some("usage in a subagent"),
            Step::AuthFailed { .. } => Some("auth_failed in a subagent"),
            Step::Repeat { .. } => Some("repeat in a subagent"),
            Step::Subagents { .. } => Some("subagents in a subagent"),
            Step::Stop { .. } => Some("stop in a subagent"),
            _ => None,
        }
    }
}

/// The next step to play, with repeats unrolled one pass at a time so a
/// long repeat never sits in memory written out. Never returns a
/// [`Step::Repeat`].
pub fn next_step(steps: &mut std::collections::VecDeque<Step>) -> Option<Step> {
    loop {
        match steps.pop_front()? {
            Step::Repeat {
                times,
                steps: body,
                played,
            } => {
                if times == 0 || body.is_empty() {
                    continue;
                }
                let pass = (played + 1).to_string();
                if times > 1 {
                    steps.push_front(Step::Repeat {
                        times: times - 1,
                        steps: body.clone(),
                        played: played + 1,
                    });
                }
                for step in body.into_iter().rev() {
                    steps.push_front(numbered(step, &pass));
                }
            }
            step => return Some(step),
        }
    }
}

/// A step of a repeat's pass, with `{pass}` in its words made the pass's
/// number.
fn numbered(step: Step, pass: &str) -> Step {
    match step {
        Step::Text { chunks } => Step::Text {
            chunks: chunks
                .into_iter()
                .map(|chunk| chunk.replace("{pass}", pass))
                .collect(),
        },
        Step::Thinking { text } => Step::Thinking {
            text: text.replace("{pass}", pass),
        },
        step => step,
    }
}

/// Where a scripted pause stands: polled rather than watched so it works the
/// same on every platform and filesystem.
pub async fn wait_for(path: &Path) {
    while !path.exists() {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[cfg(test)]
mod repeat_tests {
    use std::collections::VecDeque;

    use super::{Step, next_step};

    fn text(text: &str) -> Step {
        Step::Text {
            chunks: vec![text.to_owned()],
        }
    }

    #[test]
    fn a_repeat_plays_as_if_written_out_and_parses_from_json() {
        let steps: Vec<Step> = serde_json::from_str(
            r#"[{"repeat": {"times": 3, "steps": [{"text": {"chunks": ["a"]}}, {"repeat": {"times": 2, "steps": [{"text": {"chunks": ["b"]}}]}}]}}, "turn_end"]"#,
        )
        .unwrap();
        let mut queue: VecDeque<Step> = steps.into();
        let mut played = Vec::new();
        while let Some(step) = next_step(&mut queue) {
            played.push(step);
        }
        let mut expected = Vec::new();
        for _ in 0..3 {
            expected.extend([text("a"), text("b"), text("b")]);
        }
        expected.push(Step::TurnEnd);
        assert_eq!(played, expected);
    }

    #[test]
    fn a_repeat_numbers_its_passes_where_its_text_asks() {
        let steps: Vec<Step> = serde_json::from_str(
            r#"[{"repeat": {"times": 2, "steps": [{"text": {"chunks": ["message {pass}"]}}, {"thinking": {"text": "on {pass}"}}, {"repeat": {"times": 2, "steps": [{"text": {"chunks": ["{pass}"]}}]}}]}}]"#,
        )
        .unwrap();
        let mut queue: VecDeque<Step> = steps.into();
        let mut played = Vec::new();
        while let Some(step) = next_step(&mut queue) {
            played.push(step);
        }
        let thinking = |text: &str| Step::Thinking {
            text: text.to_owned(),
        };
        assert_eq!(
            played,
            [
                text("message 1"),
                thinking("on 1"),
                text("1"),
                text("2"),
                text("message 2"),
                thinking("on 2"),
                text("1"),
                text("2"),
            ]
        );
    }
}

#[cfg(test)]
mod schema_tests {
    use super::Schema;

    #[test]
    fn a_schema_keeps_its_key_order_on_one_line() {
        let schema: Schema = serde_json::from_str(
            "{\n  \"properties\": {\n    \"team\": {\"title\": \"Team name\"},\n    \"\\\"quoted\\\" key\": {}\n  }\n}",
        )
        .unwrap();
        assert_eq!(
            schema.compact(),
            r#"{"properties":{"team":{"title":"Team name"},"\"quoted\" key":{}}}"#
        );
    }
}

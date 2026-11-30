//! Claude in a terminal. The facts are rows of Claude's transcript file,
//! hook payloads on the agent's hooks socket, the agent process's own launch
//! fact and the PTY's exit. Rows arrive whole; a reply streams from the
//! MessageDisplay hook until its row lands.
//!
//! The transcript is the source of rows and hooks fill only its gaps. Every
//! row, tool calls included, is emitted from its transcript row in
//! transcript order: Claude writes a call's tool_use row as the call starts
//! and its tool_result row as it ends, so a running call is live and the
//! text that introduced a call sits above it. A prompt's row precedes the
//! rows of the turn it began, so nothing waits for it. Hooks carry what the
//! transcript never does: SessionStart names the transcript and the
//! session, PermissionRequest and Elicitation open asks Claude waits on for
//! amux's decision, PermissionDenied says why auto mode refused a call,
//! MessageDisplay draws a reply as Claude writes it, PostModelSwitch names
//! the model Claude moved to, Stop closes what the turn left open, and
//! SubagentStart names a subagent, whose own file amux then follows (see the
//! subagents module). PreToolUse and PostToolUse
//! mark a call running, for the activity line while its row is on the way,
//! and PreToolUse names the call an ask that follows is raised for; they
//! make no row but a plan's. PostToolUse's duration says when the call
//! began running, after any wait for approval, which the call's row time
//! includes.
//!
//! Claude's asks are answered on their hooks, but a person can also answer
//! one in Claude's own terminal, which says nothing until the call's row or
//! result lands, so how an ask ends is inferred, and every inference rule
//! lives in this module:
//!
//! - An ask opens on the PermissionRequest hook, which names no tool-use id,
//!   as a card carrying the hook's tool and input; it is raised for the call
//!   the PreToolUse before it announced. Claude writes a gated call's row
//!   only once the call is decided (AskUserQuestion's once it is answered),
//!   so the card points at no row until that call's row lands, and then at
//!   that row.
//! - An answer through amux goes back on the hook, built as headless
//!   Claude's control reply is, and closes the ask with the outcome it
//!   carries. An ask that closes any other way releases its hook with no
//!   decision, so Claude carries on with its own dialog: it closes on the
//!   call's tool result (answered in the terminal: a refusal is a deny,
//!   anything else an allow), or on a later fact that proves the call is
//!   over without saying how: a new prompt, an interruption, the turn's
//!   end, a session change, the provider exiting, or a row from a later
//!   assistant message (outcome unknown, drawn dismissed, until the call's
//!   result says how it went). Nothing else closes one; a tick never does.
//! - A subagent's hooks carry its agent id, and its rows are in a file of
//!   its own, not the followed transcript: its calls and asks are its own
//!   chat's, and an ask it raises closes on its own PostToolUse for the
//!   call. A subagent Claude runs in the background answers the Agent call
//!   at once with launch metadata, and the call finishes as launched: a
//!   finished turn never changes. Claude reports the end of any background
//!   task to its model in a notification, as a user row of
//!   task-notification origin that opens a turn of its own, or as a queued
//!   command folded into the turn running; either is an item of its own,
//!   with the task's result, and the first item of the turn it opens.
//! - A tool server's form or link reaches amux on the Elicitation hook,
//!   which Claude waits on before drawing its own dialog. It opens an ask
//!   with an item of its own, pointing at the call that was running (a tool
//!   server's, when one was). When that call's row has not landed yet, the
//!   item waits for it, so it sits below the call and the rows before it.
//!   An interrupt through amux closes it cancelled, cancelling it on the
//!   hook too; that call's result, a row from a later assistant message,
//!   and the facts that close every ask close it dismissed. Someone
//!   watching Claude's own terminal must see the dialog, so while a
//!   terminal client shows its screen the hook is let go at once, and one
//!   that comes to it lets go of the hook that waits: Claude draws its dialog, and
//!   the ask says it is answered there. Its item keeps what was asked.
//! - A reply's batches open a message item keyed by the hook's message id,
//!   which is not the row's. Claude writes rows in the order it draws
//!   replies, so the next text row takes over the oldest reply not yet
//!   written; a row that lands before its reply's first batch keeps its own
//!   key and the late batch draws nothing. Hooks and rows travel apart, so
//!   a reply's last batch can also come after the row that ended its turn,
//!   even after the next prompt; every hook names the prompt its turn
//!   answers, and a batch for a prompt whose turn is over draws nothing.
//! - Claude's first screen may ask whether its folder is trusted; the
//!   agent process reports it before Claude counts as ready. It opens a
//!   question with its own item, answered through amux with keys (no hook
//!   runs before it) or closed by the session starting (trusted in the
//!   terminal) or Claude exiting.
//! - A plan ask's switch is the permission the first entry of Claude's own
//!   plan menu moves to, which follows from how Claude was launched and
//!   what its model offers: never ask where Claude was launched allowing
//!   it, else auto mode where the host's Claude offers it for the running
//!   model, else accept edits. The answer agreeing to the switch names no
//!   permission: it is the ask's, fixed when the ask was made.
//! - In manual mode, where Claude offers auto mode, a permission ask offers
//!   one more scope after the suggestions, switching to auto.
//! - The permission is the one amux last cycled Claude to (amux knows
//!   Claude's cycle: default, accept edits, plan, then never ask and auto
//!   mode where they are on offer, and back to default), confirmed by the
//!   permission Claude next records on a row or hook. Nothing is read off
//!   the screen.
//! - A turn starts when Claude records its prompt, not when amux types it:
//!   keys typed into a terminal may land in one of Claude's own screens and
//!   never reach the conversation. An agent's message is the exception: it
//!   goes to Claude's messaging socket, not its screen, and Claude runs it
//!   as a turn of its own when idle, so that turn begins at the hand-off and
//!   the message's item is its first. A turn ends on the transcript's
//!   duration row, which follows the turn's own rows.
//! - An agent is its conversation. A SessionStart resuming another session
//!   means Claude's own view now shows a conversation that is not this
//!   agent's: the snapshot names it, prompts are refused, the other
//!   session's hooks are ignored, and switching back types `/resume` with
//!   this agent's session. A clear is this agent starting afresh.
//!
//! Terminal Claude offers no list of models, efforts or commands a program
//! could read, so it takes no model or effort input: a person types
//! `/model <name>` or `/effort <level>` as any other prompt. The model is
//! what Claude's newest assistant row ran (or what PostModelSwitch names,
//! until a row does), and the effort is the one that row ran with. The
//! permission mode changes only by cycling.

mod facts;
mod recording;
mod subagents;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use prost::Message as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub(crate) use subagents::{CONTINUED_CLOSING, CONTINUED_PREAMBLE};
use wire::{
    AgentSpec, AskClosed, Attachment, BoundaryKind, ClaudeAnswer, ClaudeAsk, ClaudeGrant,
    ClaudeSnapshot, DecisionOutcome, Envelope, Input, KindInput, Refusal, RunningCall, Step,
    ToolDecision, claude_answer, claude_item, claude_pty_input, tool_decision,
};

use crate::claude_answers::{self, AnswerShape, Decided};
use crate::claude_common::{
    Jobs, Task, Verdict, agent_message_item, boundary_item, context_meter, item_body, same_json,
    task_list,
};
use crate::{
    Carrier, Checkpoint, Effect, Emit, Event, FixtureInput, Interpreter, ItemDraft, ItemView,
    Shared, SnapshotView, Stepped, ask_item, claude_pty_input, person, serde_pb, unknown,
};

/// The interpreter for kind `claude_pty`.
pub struct ClaudePty;

/// A semantic input for the agent process to type into Claude's terminal.
/// Asks are answered through the hooks Claude waits on, not typed; what
/// is typed is a prompt, the keys that interrupt and cycle the permission
/// mode, and the answer to the folder-trust dialog, which Claude shows
/// before any hook runs.
#[derive(Clone, Debug, PartialEq)]
pub enum TerminalInput {
    /// Paste the text and submit it.
    Prompt {
        text: String,
        attachments: Vec<Attachment>,
    },
    /// Type a queued prompt into the running turn, which Claude hands the
    /// model at its next tool boundary.
    SendNow {
        text: String,
        attachments: Vec<Attachment>,
    },
    /// Stop the running turn.
    Interrupt,
    /// Start a new conversation: /clear.
    Clear,
    /// Cycle Claude's permission mode, as its own key for that does.
    CyclePermissionMode,
    /// Answer the folder-trust dialog: trust the folder, or exit.
    Trust { trust: bool },
}

impl fmt::Display for TerminalInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Prompt { text, attachments } => {
                write!(f, "prompt {}", Value::String(text.clone()))?;
                if !attachments.is_empty() {
                    write!(f, " attachments={}", attachments.len())?;
                }
                Ok(())
            }
            Self::SendNow { text, attachments } => {
                write!(f, "send now {}", Value::String(text.clone()))?;
                if !attachments.is_empty() {
                    write!(f, " attachments={}", attachments.len())?;
                }
                Ok(())
            }
            Self::Interrupt => f.write_str("interrupt"),
            Self::Clear => f.write_str("clear"),
            Self::CyclePermissionMode => f.write_str("cycle permission mode"),
            Self::Trust { trust } => write!(f, "trust {trust}"),
        }
    }
}

/// What the agent process tells the interpreter about Claude's terminal on
/// the agent channel. These are amux's own facts, not Claude's.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum AgentFact {
    /// Sent before the provider's first fact, and again after the agent
    /// process relaunches it.
    Launch,
    /// Claude's terminal first drew with bracketed paste on: its input is
    /// live, so a prompt can be typed. Some versions report their session
    /// start only after the first prompt, so nothing else says a new
    /// terminal takes input.
    Ready,
    /// Claude's first screen is its folder-trust dialog; sent before
    /// [`AgentFact::Ready`].
    TrustDialog,
    /// Whether a terminal client shows Claude's own terminal: sent when
    /// the first comes to it and when the last leaves it.
    Watched { watched: bool },
    /// The agent launched Claude without amux's tool server, which an
    /// organization's managed MCP config forbids. Headless Claude's
    /// interpreter reads this one too.
    ToolsWithheld,
    /// A subagent's `meta.json`, which Claude writes before the subagent's
    /// first row, as the agent process read it.
    SubagentMeta {
        agent_id: String,
        meta: serde_json::Value,
    },
    /// The agent process read a subagent's file to its end, as a drain
    /// asked.
    SubagentDrained { agent_id: String },
    /// The agent process cannot read a subagent's file, or found it cut
    /// short.
    SubagentUnreadable { agent_id: String, error: String },
}

impl AgentFact {
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("an agent fact serializes")
    }
}

/// The launch fact, as the agent process sends it.
pub fn launch_fact() -> Vec<u8> {
    AgentFact::Launch.encode()
}

/// The fact that Claude's terminal takes input.
pub fn ready_fact() -> Vec<u8> {
    AgentFact::Ready.encode()
}

/// The fact that Claude's first screen is its folder-trust dialog.
pub fn trust_dialog_fact() -> Vec<u8> {
    AgentFact::TrustDialog.encode()
}

/// The fact that some terminal client shows Claude's own terminal, or
/// that none any longer does.
pub fn watched_fact(watched: bool) -> Vec<u8> {
    AgentFact::Watched { watched }.encode()
}

/// The fact, for either Claude kind, that Claude was launched without
/// amux's tool server because the organization manages its MCP servers.
pub fn tools_withheld_fact() -> Vec<u8> {
    AgentFact::ToolsWithheld.encode()
}

/// Whether a row of a subagent's own transcript enters the facts ring.
/// Claude's copies of each API request and its other attachments (most of
/// the file) say nothing of the conversation, so only the conversation's
/// own rows are kept.
pub fn subagent_row_kept(row: &[u8]) -> bool {
    #[derive(Deserialize)]
    struct Typed<'a> {
        #[serde(borrow, default)]
        r#type: &'a str,
    }
    serde_json::from_slice::<Typed>(row)
        .is_ok_and(|row| matches!(row.r#type, "user" | "assistant" | "system"))
}

/// What a row of a subagent's own transcript says, as the interpreter
/// takes it for the subagent's last words; None for a row that says nothing.
pub fn subagent_row_said(row: &[u8]) -> Option<String> {
    subagents::row_said(row)
}

/// Whether `said`, from [`subagent_row_said`], is the last reply `reply`
/// that a [`crate::Effect::DrainSubagent`] waits for, as the interpreter
/// matches the two.
pub fn subagent_said_is_reply(said: &str, reply: &str) -> bool {
    subagents::is_last_reply(said, reply)
}

/// The fact that the subagent `agent_id`'s `meta.json` reads `meta`.
pub fn subagent_meta_fact(agent_id: &str, meta: serde_json::Value) -> Vec<u8> {
    AgentFact::SubagentMeta {
        agent_id: agent_id.to_owned(),
        meta,
    }
    .encode()
}

/// The fact that the subagent `agent_id`'s file was read to its end.
pub fn subagent_drained_fact(agent_id: &str) -> Vec<u8> {
    AgentFact::SubagentDrained {
        agent_id: agent_id.to_owned(),
    }
    .encode()
}

/// The fact that the subagent `agent_id`'s file cannot be read.
pub fn subagent_unreadable_fact(agent_id: &str, error: &str) -> Vec<u8> {
    AgentFact::SubagentUnreadable {
        agent_id: agent_id.to_owned(),
        error: error.to_owned(),
    }
    .encode()
}

/// What the interpreter knows about the Claude process and its session.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Provider {
    session: Option<String>,
    transcript: Option<String>,
    launches: u32,
    /// Launched again after an earlier launch; the next session start is a
    /// restart whatever its source says.
    relaunched: bool,
    model: Option<String>,
    /// The reasoning effort Claude's newest assistant row ran with.
    effort: Option<String>,
    /// Claude's permission mode, as its permission and whether it plans.
    #[serde(default)]
    mode: crate::claude_common::ClaudeMode,
    /// Launched allowing the never-ask permission.
    never_ask: bool,
    /// The permission Claude was launched in, from its arguments.
    launched_permission: Option<String>,
    /// The model Claude was launched with (`--model`), which runs until
    /// Claude names the running one: it starts its session only once a
    /// prompt arrives.
    launched_model: Option<String>,
    /// Claude's own view resumed another conversation and still shows one
    /// that is not this agent's.
    switched_away: bool,
    /// Launched without amux's tool server, by organization policy.
    tools_withheld: bool,
    /// What the host's Claude offers, from the spec: a terminal offers
    /// nothing a program can read.
    #[serde(with = "serde_pb::opt_msg")]
    offered: Option<wire::Catalogue>,
}

/// A tool call as its transcript rows report it.
type Tool = crate::claude_common::Tool<Call>;

/// What a call's rows and hooks say beside what is drawn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Call {
    /// Arrival order, so the newest running call can be found.
    seq: u64,
    /// The assistant message the call's row belongs to.
    message_id: String,
    /// Its tool result row arrived.
    finished: bool,
    /// An Agent call: it starts a subagent.
    #[serde(default)]
    agent_call: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Decision {
    outcome: i32,
    /// What allowing granted; None when it allowed only the call, and when
    /// it was answered in Claude's own terminal, which does not say.
    #[serde(with = "serde_pb::opt_msg")]
    grant: Option<ClaudeGrant>,
    note: String,
    elsewhere: bool,
    /// How a plan ask closed, which its plan carries instead.
    verdict: Option<Verdict>,
    /// How a question closed, which its item carries instead.
    #[serde(with = "serde_pb::opt_msg")]
    record: Option<AskClosed>,
}

impl From<Decided> for Decision {
    fn from(decided: Decided) -> Self {
        match decided {
            Decided::Tool(tool) => Self {
                outcome: tool.outcome,
                grant: tool.grant,
                note: tool.note,
                ..Self::unknown()
            },
            Decided::Plan(verdict) => Self::plan(verdict),
            Decided::Question(record) => Self::question(record),
        }
    }
}

impl Decision {
    /// Auto mode refused the call, for the rule it names.
    fn refused(reason: &str) -> Self {
        Self {
            outcome: DecisionOutcome::Denied as i32,
            note: reason.to_owned(),
            ..Self::unknown()
        }
    }

    fn elsewhere(outcome: DecisionOutcome) -> Self {
        Self {
            outcome: outcome as i32,
            grant: None,
            note: String::new(),
            elsewhere: true,
            verdict: None,
            record: None,
        }
    }

    fn unknown() -> Self {
        Self {
            outcome: DecisionOutcome::Unknown as i32,
            grant: None,
            note: String::new(),
            elsewhere: false,
            verdict: None,
            record: None,
        }
    }

    fn plan(verdict: Verdict) -> Self {
        Self {
            verdict: Some(verdict),
            ..Self::unknown()
        }
    }

    fn question(record: AskClosed) -> Self {
        Self {
            record: Some(record),
            ..Self::unknown()
        }
    }

    /// The plan's verdict this decision stands for, when it closed a plan
    /// ask: an approval reads the permission Claude left plan for.
    fn plan_verdict(&self, permission: Option<&str>, back: &str) -> Verdict {
        if let Some(verdict) = &self.verdict {
            return verdict.clone();
        }
        match DecisionOutcome::try_from(self.outcome) {
            Ok(DecisionOutcome::Allowed) => Verdict::approved_for(permission, back),
            Ok(DecisionOutcome::Denied) => Verdict::sent_back(&self.note),
            _ => Verdict::of(wire::PlanVerdict::Dismissed),
        }
    }

    /// Puts the decision on the call it was reached for.
    fn apply<T>(self, tool: &mut crate::claude_common::Tool<T>) {
        if tool.question {
            // Answered in Claude's own terminal, the question's result
            // says how; anything else closed it without answers.
            match (self.record, DecisionOutcome::try_from(self.outcome)) {
                (Some(record), _) => tool.asked = Some(record),
                (None, Ok(DecisionOutcome::Allowed)) => {}
                (None, _) => tool.asked = Some(ask_item::dismissed()),
            }
        } else {
            match &mut tool.plan {
                Some(plan) => *plan = self.plan_verdict(None, ""),
                None => tool.decision = Some(self.to_wire()),
            }
        }
    }

    fn to_wire(&self) -> ToolDecision {
        ToolDecision {
            outcome: self.outcome,
            note: self.note.clone(),
            elsewhere: self.elsewhere,
            granted: self.grant.clone().map(tool_decision::Granted::Claude),
        }
    }
}

/// What the interpreter keeps about an ask beside the wire Ask: the call
/// it was raised for, and the hook Claude waits on for its answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct AskMeta {
    tool_name: String,
    input: String,
    /// Each scope choice offered, as Claude sends a permission change: the
    /// hook's suggestions, then the switch to auto mode where Claude's own
    /// menu has one.
    suggestions: Vec<String>,
    shape: AskShape,
    /// The call it was raised for: the one its PreToolUse hook announced,
    /// or for a tool server's form, the call that was running.
    call: Option<String>,
    /// The call whose row it points at, once that row is drawn.
    bound: Option<String>,
    /// Closed before its call's row was drawn: the decision waits for it.
    closed: Option<Decision>,
    /// Raised inside the subagent with this agent id: never bound to a
    /// call of the main conversation.
    agent: Option<String>,
    /// The hook Claude waits on for the answer, by the number the agent
    /// process gave it; None once answered or released, and for a payload
    /// that came without one.
    hook: Option<u64>,
    /// A form or link left to Claude's own dialog, as the tool server
    /// asked it: the open ask only says it is answered in the terminal,
    /// and its item keeps what was asked.
    #[serde(with = "serde_pb::opt_msg")]
    asked: Option<ClaudeAsk>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum AskShape {
    /// Answered through its hook, with the decision headless Claude would
    /// be handed.
    Answer(AnswerShape),
    /// Claude's folder-trust dialog, answered by typing.
    Trust,
}

/// An ask whose hook cannot be answered: it was left to Claude's own
/// dialog, or its payload named no hook.
fn no_hook_for_answer() -> wire::Rejected {
    crate::reply::unsupported_saying("Claude's terminal is asking this; answer it there")
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct PendingMessage {
    #[serde(with = "serde_pb::bytes")]
    id: Vec<u8>,
    /// The text Claude was handed, its sender's label included.
    text: String,
    /// The message's own words, without the label.
    words: String,
    /// Its row, held until Claude shows the message to the model when
    /// Claude could not take it as it arrived: drawn then, it is the first
    /// item of the turn Claude runs for it, or a steer of the turn it joins,
    /// rather than an item before the turn it opens.
    #[serde(default, with = "serde_pb::opt_msg")]
    row: Option<wire::Item>,
}

/// The newest slash command's item, which its output row fills in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Slash {
    key: String,
    command: String,
    args: String,
    #[serde(with = "serde_pb::bytes")]
    input_id: Vec<u8>,
    at_ms: i64,
    output: Option<String>,
}

/// A call a PreToolUse hook announced, until its result.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Running {
    id: String,
    name: String,
    since_ms: i64,
}

/// Everything the Claude PTY interpreter holds; its checkpoint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    shared: Shared<ClaudeAsk>,
    provider: Provider,
    tools: BTreeMap<String, Tool>,
    asks: BTreeMap<String, AskMeta>,
    seq: u64,
    next_ask: u64,
    next_boundary: u64,
    /// The spec's incarnation: a later one's session is a resume.
    #[serde(default)]
    incarnation: u32,
    /// The boundary drawn above a first prompt drawn before Claude
    /// started: the session's start fills it in rather than drawing a
    /// second.
    #[serde(default)]
    early_boundary: Option<crate::shared::EarlyBoundary>,
    tasks: Option<Vec<Task>>,
    context_tokens: Option<u64>,
    /// Claude's background jobs; the shared part publishes them.
    jobs: Jobs,
    messages: Vec<PendingMessage>,
    /// The subagents Claude's Agent tool started, by Claude's agent id for
    /// each, from when Claude names one until its end: nothing of a
    /// finished subagent stays, so a long-lived agent's checkpoint does not
    /// grow with every subagent it ever ran.
    #[serde(default)]
    subagents: BTreeMap<String, subagents::Sub>,
    /// The finished subagents a SendMessage that continued them still
    /// waits on Claude's result for, by agent id: that result can be read
    /// after the subagent's end, and the call still opens its chat. Each
    /// goes once that call settles.
    #[serde(default)]
    ended_continued: BTreeSet<String>,
    /// The background commands a subagent's calls started, by task id, and
    /// the subagent each is for.
    #[serde(default)]
    owned_tasks: BTreeMap<String, String>,
    slash: Option<Slash>,
    /// The running turn began with a local command, not a model request.
    local_turn: bool,
    /// The row that ended the last turn as interrupted. Claude follows it
    /// with that turn's duration row, which must not end the turn begun
    /// since (a reply typed the moment the interruption landed).
    interruption: Option<String>,
    running: Vec<Running>,
    /// When calls whose PostToolUse hook came before their row began
    /// running, by tool-use id, until the row lands.
    ran_from: BTreeMap<String, i64>,
    /// The text of each prompt typed through amux and not yet reflected,
    /// by input id: a prompt Claude folds into a running turn is reflected
    /// by its text alone.
    submitted: Vec<PendingMessage>,
    /// Calls a hook opens before Claude writes their row (a plan, and a
    /// call that waits on the person), not yet drawn: they wait for the row
    /// of the prompt that began their turn.
    hook_rows: Vec<HookRow>,
    /// The calls PreToolUse hooks announced, until they end: an ask is
    /// raised for one of them.
    announced: Vec<Announced>,
    /// The replies Claude is drawing (MessageDisplay), oldest first, until
    /// the transcript rows they become land.
    streams: Vec<Stream>,
    /// Replies whose rows landed before Claude drew a line of them: the
    /// stream that follows for each is already drawn.
    unstreamed: u32,
    /// The prompts the running turn answers, and those of the last turns
    /// over. Hooks and rows travel apart, so a reply's last batch can come
    /// after the row that ended its turn, even after the next prompt; a
    /// batch for a prompt whose turn is over draws nothing.
    turn_prompts: Vec<String>,
    ended_prompts: VecDeque<String>,
    /// A new turn's prompt its `UserPromptSubmit` announced, until the
    /// prompt's row lands, and the reply's batches that came before it:
    /// drawn first, they would sit above the prompt. The hook can come
    /// after the row too: `prompt_seen` is the newest prompt row's.
    prompt_unseen: Option<String>,
    prompt_seen: Option<String>,
    /// Calls whose PostToolUse came before their row. Claude wrote the row
    /// before the call ran, so a reply drawn after the hook is a later
    /// message's: drawn before the row lands, it would sit above the call.
    calls_unseen: Vec<String>,
    /// The batches held while a prompt's or a call's row is owed.
    held_displays: Vec<HeldDisplay>,
    /// Why auto mode refused a call whose row has not landed yet, by
    /// tool-use id.
    refused: BTreeMap<String, String>,
    /// The step of a `!command` typed in Claude's own view, until its
    /// output row.
    bang: Option<String>,
    /// A terminal client shows Claude's own terminal, so a tool server's
    /// form is left to Claude's dialog.
    watched: bool,
    /// The question of the running turn the person replied to instead of
    /// answering, by its item's key. Claude interrupts the turn for the
    /// reply, which it takes as the next prompt: the turn ends completed,
    /// with the question as its answer.
    #[serde(default)]
    replied: Option<String>,
    /// The newest transcript rows read, by uuid.
    #[serde(default, skip_serializing_if = "crate::checks::Recent::is_empty")]
    rows_read: crate::checks::Recent,
}

/// A call a hook opens before its row: its id, tool name and input.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct HookRow {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) input: serde_json::Value,
}

/// A call its PreToolUse hook announced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Announced {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) input: String,
    pub(super) agent: Option<String>,
}

/// A reply's batch held until its prompt's row lands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct HeldDisplay {
    pub(super) message_id: String,
    pub(super) delta: String,
}

/// A reply Claude is drawing, by its display id, under the key its item
/// has; the transcript row it becomes takes the key over.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Stream {
    pub(super) message_id: String,
    pub(super) key: String,
    /// Its row already landed: what Claude draws of it is not drawn again.
    pub(super) landed: bool,
}

impl State {
    /// The kind-neutral state: the agent process reads the pending
    /// agent-message set and quiescence from here.
    pub fn shared(&self) -> &Shared<ClaudeAsk> {
        &self.shared
    }

    fn new(spec: &AgentSpec) -> Self {
        let mut shared = Shared::new(spec, ClaudePty::KIND);
        // Keys typed into a terminal may land in one of Claude's own
        // screens and never reach the conversation: a turn starts when
        // Claude records the prompt.
        shared.start_turns_on_reflection();
        Self {
            shared,
            provider: Provider {
                never_ask: crate::claude_common::allows_never_ask(&spec.provider_args),
                launched_permission: crate::claude_common::launched_permission(&spec.provider_args),
                mode: crate::claude_common::ClaudeMode::at_launch(
                    &spec.provider_args,
                    spec.config
                        .as_ref()
                        .and_then(|config| config.settings.as_ref()),
                ),
                launched_model: crate::claude_common::launch_arg(&spec.provider_args, "--model"),
                offered: spec.offered.clone(),
                ..Provider::default()
            },
            tools: BTreeMap::new(),
            asks: BTreeMap::new(),
            seq: 0,
            next_ask: 0,
            next_boundary: 0,
            incarnation: spec.incarnation,
            early_boundary: None,
            tasks: None,
            context_tokens: None,
            jobs: Jobs::default(),
            messages: Vec::new(),
            subagents: BTreeMap::new(),
            ended_continued: BTreeSet::new(),
            owned_tasks: BTreeMap::new(),
            slash: None,
            local_turn: false,
            interruption: None,
            running: Vec::new(),
            ran_from: BTreeMap::new(),
            submitted: Vec::new(),
            hook_rows: Vec::new(),
            announced: Vec::new(),
            streams: Vec::new(),
            unstreamed: 0,
            turn_prompts: Vec::new(),
            ended_prompts: VecDeque::new(),
            prompt_unseen: None,
            prompt_seen: None,
            calls_unseen: Vec::new(),
            held_displays: Vec::new(),
            refused: BTreeMap::new(),
            bang: None,
            watched: false,
            replied: None,
            rows_read: Default::default(),
        }
    }

    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    /// Says on the snapshot's envelope what every kind says the same way.
    /// Terminal Claude reports no sign-in.
    fn report(&mut self) {
        let provider = &self.provider;
        self.shared.report(crate::shared::Report {
            model: provider.model.as_deref(),
            effort: provider.effort.as_deref(),
            permission: provider.mode.permission.as_deref(),
            mode: provider.mode.mode(),
            // Terminal Claude lists no models of its own to name it from.
            model_name: provider
                .model
                .as_deref()
                .filter(|model| !model.is_empty())
                .map(crate::claude_common::tidy_model),
            sign_in: None,
            conversation: provider.session.as_deref(),
        });
    }

    fn body(&self) -> Vec<u8> {
        let tasks = task_list(&self.tasks);
        ClaudeSnapshot {
            asks: self.shared.asks().open_asks().to_vec(),
            tasks: Some(tasks),
            context: Some(context_meter(self.context_tokens, None)),
            switched_away: Some(self.provider.switched_away),
            servers: if self.provider.tools_withheld {
                crate::claude_common::amux_tools_withheld(Vec::new())
            } else {
                Vec::new()
            },
            running_calls: self
                .running
                .iter()
                .map(|running| RunningCall {
                    tool_use_id: running.id.clone(),
                    tool_name: running.name.clone(),
                    since_ms: running.since_ms,
                })
                .collect(),
            ..unknown::claude()
        }
        .encode_to_vec()
    }

    // --- tools -----------------------------------------------------------

    /// Emits a tool call's item if it is drawn and changed since the last
    /// emission.
    fn emit_tool(&mut self, emit: &mut Emit, id: &str) {
        if let Some(tool) = self.tools.get_mut(id) {
            tool.emit(&mut self.shared, emit, id);
        }
    }

    // --- asks ------------------------------------------------------------

    /// The running subagent that raised the ask keyed `ask_key`, whose
    /// chat holds it; None for the agent's own.
    fn asker(&self, ask_key: &str) -> Option<String> {
        self.asks
            .get(ask_key)
            .and_then(|meta| meta.agent.clone())
            .filter(|child| self.shared.subagent_running(child))
    }

    /// The open ask keyed `ask_key`, in whichever agent's snapshot holds it.
    fn wire_ask(&self, ask_key: &str) -> Option<ClaudeAsk> {
        match self.asker(ask_key) {
            None => self.shared.asks().get(ask_key).cloned(),
            Some(child) => self.shared.subagent_asks(&child)?.get(ask_key).cloned(),
        }
    }

    /// Opens an ask, or rewrites the open one, in the snapshot of the agent
    /// that raised it.
    fn put_ask(&mut self, emit: &mut Emit, ask: ClaudeAsk) {
        match self.asker(&ask.key) {
            None => self.shared.open_ask(ask),
            Some(child) => self.shared.subagent(emit, &child).open_ask(ask),
        }
    }

    /// Closes an open ask in the snapshot of the agent that raised it.
    fn take_ask(&mut self, emit: &mut Emit, ask_key: &str) -> Option<ClaudeAsk> {
        match self.asker(ask_key) {
            None => self.shared.close_ask(ask_key),
            Some(child) => self.shared.subagent(emit, &child).close_ask(ask_key),
        }
    }

    /// Writes an item into the chat of the agent `who`, the agent's own for
    /// None.
    fn draw(&mut self, emit: &mut Emit, who: Option<&str>, draft: ItemDraft) {
        match who {
            None => self.shared.item(emit, draft),
            Some(child) => self.shared.subagent(emit, child).item(draft),
        }
    }

    /// Points an ask at a call's row: the wire ask gains its item key, or a
    /// decision reached before the row was drawn goes onto the call.
    fn bind(&mut self, emit: &mut Emit, ask_key: &str, tool_id: &str) {
        let who = self.asker(ask_key);
        let Some(meta) = self.asks.get_mut(ask_key) else {
            return;
        };
        meta.bound = Some(tool_id.to_owned());
        match meta.closed.clone() {
            Some(decision) => {
                self.asks.remove(ask_key);
                self.decide_as(emit, who.as_deref(), tool_id, decision);
            }
            None => {
                if let Some(open) = self.wire_ask(ask_key) {
                    let ask = ClaudeAsk {
                        item_key: tool_id.to_owned(),
                        ..open
                    };
                    self.put_ask(emit, ask);
                }
            }
        }
    }

    /// A call's row is drawn: the asks raised for it point at it.
    fn bind_asks_for(&mut self, emit: &mut Emit, tool_id: &str) {
        if !self.tools.get(tool_id).is_some_and(|tool| !tool.hidden) {
            return;
        }
        let keys = self
            .asks
            .iter()
            .filter(|(_, meta)| {
                meta.agent.is_none()
                    && meta.bound.is_none()
                    && meta.call.as_deref() == Some(tool_id)
                    && matches!(meta.shape, AskShape::Answer(ref shape) if !shape.is_dialog())
            })
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        for key in keys {
            self.bind(emit, &key, tool_id);
        }
    }

    /// A decision on a call of the agent's own, or of its subagent `who`.
    fn decide_as(&mut self, emit: &mut Emit, who: Option<&str>, tool_id: &str, decision: Decision) {
        if let Some(child) = who {
            if let Some(sub) = self.subagents.get_mut(child)
                && let Some(tool) = sub.conversation.tools.get_mut(tool_id)
            {
                decision.apply(tool);
                let mut view = self.shared.subagent(emit, child);
                sub.conversation.emit_tool(&mut view, tool_id);
            }
            return;
        }
        if let Some(tool) = self.tools.get_mut(tool_id) {
            decision.apply(tool);
            self.emit_tool(emit, tool_id);
        }
    }

    /// Lets go of the hook Claude waits on for an ask that is over: Claude
    /// decided it itself, or it no longer matters.
    fn release(&mut self, emit: &mut Emit, ask_key: &str) {
        if let Some(id) = self.asks.get_mut(ask_key).and_then(|meta| meta.hook.take()) {
            emit.effect(Effect::HookAnswer {
                id,
                answer: Vec::new(),
            });
        }
    }

    /// Closes an ask with the outcome the closing fact carries.
    fn close(&mut self, emit: &mut Emit, ask_key: &str, mut decision: Decision) {
        self.release(emit, ask_key);
        match self.asks.get(ask_key).map(|meta| &meta.shape) {
            Some(AskShape::Trust) => {
                return self.close_ask_item(emit, ask_key, ask_item::dismissed());
            }
            Some(AskShape::Answer(shape)) if shape.is_dialog() => {
                return self.close_ask_item(emit, ask_key, ask_item::dismissed());
            }
            // Read now: the permission Claude is in when the plan closes.
            Some(AskShape::Answer(AnswerShape::Plan { .. })) => {
                let mode = &self.provider.mode;
                decision.verdict = Some(decision.plan_verdict(mode.in_force(), mode.back()));
            }
            _ => {}
        }
        let who = self.asker(ask_key);
        self.take_ask(emit, ask_key);
        let Some(meta) = self.asks.get_mut(ask_key) else {
            return;
        };
        match meta.bound.clone() {
            Some(tool_id) => {
                self.asks.remove(ask_key);
                self.decide_as(emit, who.as_deref(), &tool_id, decision);
            }
            // The call's row may still be on its way: Claude writes a gated
            // call's row once it is decided. A subagent that ended has no
            // more rows to come.
            None if meta.call.is_none() || (meta.agent.is_some() && who.is_none()) => {
                self.asks.remove(ask_key);
            }
            None => meta.closed = Some(decision),
        }
    }

    /// The keys of every open ask: the agent's own, and its running
    /// subagents'.
    fn open_ask_keys(&self) -> Vec<String> {
        self.asks
            .keys()
            .filter(|key| self.wire_ask(key).is_some())
            .cloned()
            .collect()
    }

    /// The keys of the agent's own open asks.
    fn own_ask_keys(&self) -> Vec<String> {
        self.shared
            .asks()
            .open_asks()
            .iter()
            .map(|ask| ask.key.clone())
            .collect()
    }

    /// The open plan ask of the agent's own, if any.
    fn plan_ask(&self) -> Option<String> {
        self.own_ask_keys().into_iter().find(|key| {
            self.asks.get(key).is_some_and(|meta| {
                matches!(meta.shape, AskShape::Answer(AnswerShape::Plan { .. }))
            })
        })
    }

    /// Claude's permission mode is now `permission`: leaving plan while its
    /// plan waited approves the plan, answered in Claude's own terminal,
    /// switching where Claude left for another permission than the one it
    /// planned under.
    pub(super) fn permission_seen(&mut self, emit: &mut Emit, permission: &str) {
        let back = self.provider.mode.back().to_owned();
        let left_plan = self.provider.mode.seen(permission);
        if left_plan && let Some(key) = self.plan_ask() {
            let decision = Decision {
                verdict: Some(Verdict::approved_for(Some(permission), &back)),
                ..Decision::elsewhere(DecisionOutcome::Allowed)
            };
            self.close(emit, &key, decision);
        }
    }

    /// Whether Claude's permission menu has "Yes, and switch to auto mode":
    /// in manual mode, where Claude offers auto mode for the running model.
    pub(super) fn menu_offers_auto(&self) -> bool {
        let current = self
            .provider
            .mode
            .in_force()
            .or(self.provider.launched_permission.as_deref())
            .unwrap_or("default");
        current == "default" && !self.provider.never_ask && self.offers_auto()
    }

    /// Whether Claude offers auto mode for the running model, as the
    /// host's Claude says (its models' `supportsAutoMode`).
    fn offers_auto(&self) -> bool {
        // Before Claude names its model, the one it was launched with runs,
        // else its default.
        let model = self
            .provider
            .model
            .as_deref()
            .or(self.provider.launched_model.as_deref())
            .unwrap_or("default");
        self.provider.offered.as_ref().is_some_and(|offered| {
            offered.permissions.iter().any(|permission| {
                permission.value == "auto"
                    && (permission.models.is_empty()
                        || permission.models.iter().any(|named| named == model))
            })
        })
    }

    /// The permission Claude's cycle key moves to from the one it is in,
    /// as Claude's own cycle goes: default, accept edits, plan, then never
    /// ask where Claude was launched allowing it and auto mode where its
    /// model offers it, and back to default.
    fn next_permission(&self) -> String {
        let current = self
            .provider
            .mode
            .in_force()
            .map(str::to_owned)
            .or_else(|| self.provider.launched_permission.clone())
            .unwrap_or_else(|| "default".to_owned());
        let never_ask = self.provider.never_ask;
        let auto = self.offers_auto();
        match current.as_str() {
            "default" => "acceptEdits",
            "acceptEdits" => "plan",
            "plan" if never_ask => crate::claude_common::NEVER_ASK,
            "plan" | "bypassPermissions" if auto => "auto",
            _ => "default",
        }
        .to_owned()
    }

    /// A prompt typed instead of deciding the open plan: the plan is
    /// dismissed and the turn ends, as headless Claude's does, so the
    /// prompt is typed once it has.
    fn dismiss_plan(&mut self, emit: &mut Emit) {
        let Some(key) = self.plan_ask() else {
            return;
        };
        match self.asks.get_mut(&key).and_then(|meta| meta.hook.take()) {
            Some(id) => emit.effect(Effect::HookAnswer {
                id,
                answer: hook_output(claude_answers::Answer::Permission(
                    claude_answers::plan_dismissed(),
                )),
            }),
            None => emit.effect(Effect::Terminal(TerminalInput::Interrupt)),
        }
        self.close(
            emit,
            &key,
            Decision::plan(Verdict::of(wire::PlanVerdict::Dismissed)),
        );
    }

    /// A fact that proves every open ask is over without saying how.
    fn close_all_unknown(&mut self, emit: &mut Emit) {
        for key in self.open_ask_keys() {
            self.close(emit, &key, Decision::unknown());
        }
    }

    /// A fact that proves the agent's own asks are over without saying how.
    /// A subagent's asks are its own, and end with its calls or itself.
    fn close_own_asks(&mut self, emit: &mut Emit) {
        for key in self.own_ask_keys() {
            self.close(emit, &key, Decision::unknown());
        }
    }

    /// Writes the own item of an ask that is not a call's (a tool server's
    /// form or link, the trust question), open or closed, into the chat of
    /// the agent that raised it.
    fn emit_ask_item(&mut self, emit: &mut Emit, ask: &ClaudeAsk, closed: Option<AskClosed>) {
        let who = self.asker(&ask.key);
        if let Some(draft) = crate::claude_subagent::ask_draft(ask, closed) {
            self.draw(emit, who.as_deref(), draft);
        }
    }

    fn close_ask_item(&mut self, emit: &mut Emit, ask_key: &str, closed: AskClosed) {
        self.release(emit, ask_key);
        if let Some(ask) = self.wire_ask(ask_key) {
            let ask = self.as_asked(ask);
            self.emit_closed_ask_item(emit, ask_key, ask, closed);
            self.take_ask(emit, ask_key);
        }
        self.asks.remove(ask_key);
    }

    /// An open ask as its item records it: what the tool server asked,
    /// for one left to Claude's dialog.
    fn as_asked(&self, ask: ClaudeAsk) -> ClaudeAsk {
        match self.asks.get(&ask.key).and_then(|meta| meta.asked.as_ref()) {
            Some(asked) => ClaudeAsk {
                body: asked.body.clone(),
                ..ask
            },
            None => ask,
        }
    }

    /// Leaves a tool server's form or link to Claude's own dialog for
    /// someone at its terminal: the hook is let go, so Claude draws it,
    /// and the open ask says where it is answered.
    pub(super) fn leave_to_terminal(&mut self, emit: &mut Emit, ask_key: &str) {
        let Some(meta) = self.asks.get(ask_key) else {
            return;
        };
        if meta.hook.is_none() || meta.asked.is_some() {
            return;
        }
        let Some(open) = self.wire_ask(ask_key) else {
            return;
        };
        let reason = match &open.body {
            Some(wire::claude_ask::Body::Link(link)) => format!(
                "{} is showing a link in Claude's terminal; open it there, or stop the agent.",
                link.server
            ),
            Some(wire::claude_ask::Body::Form(form)) => format!(
                "{} is showing a form in Claude's terminal; answer it there, or stop the agent.",
                form.server
            ),
            _ => return,
        };
        self.release(emit, ask_key);
        self.put_ask(
            emit,
            ClaudeAsk {
                body: Some(wire::claude_ask::Body::Unanswerable(
                    wire::UnanswerableAsk { reason },
                )),
                ..open.clone()
            },
        );
        if let Some(meta) = self.asks.get_mut(ask_key) {
            meta.asked = Some(open);
        }
    }

    /// An ask closed before the row it waited for lands now, under its
    /// own key.
    fn emit_closed_ask_item(
        &mut self,
        emit: &mut Emit,
        ask_key: &str,
        mut ask: ClaudeAsk,
        closed: AskClosed,
    ) {
        if ask.item_key.is_empty() {
            ask.item_key = ask_item::key(ask_key);
        }
        self.emit_ask_item(emit, &ask, Some(closed));
    }

    /// The open trust question, if any.
    pub(super) fn trust_ask(&self) -> Option<String> {
        self.asks
            .iter()
            .find(|(_, meta)| matches!(meta.shape, AskShape::Trust))
            .map(|(key, _)| key.clone())
    }

    /// The session started with the trust question open: the folder was
    /// trusted in Claude's own terminal.
    fn close_trust_answered_elsewhere(&mut self, emit: &mut Emit) {
        let Some(key) = self.trust_ask() else {
            return;
        };
        let closed = AskClosed {
            outcome: wire::AskOutcome::Answered as i32,
            answers: vec![wire::AnsweredQuestion {
                picked: vec![facts::TRUST_YES.to_owned()],
                ..Default::default()
            }],
            ..Default::default()
        };
        self.close_ask_item(emit, &key, closed);
    }

    /// The open forms and links of tool servers, and the call each was
    /// raised under.
    fn dialog_asks(&self) -> Vec<(String, Option<String>)> {
        self.asks
            .iter()
            .filter(|(_, meta)| matches!(&meta.shape, AskShape::Answer(shape) if shape.is_dialog()))
            .map(|(key, meta)| (key.clone(), meta.call.clone()))
            .collect()
    }

    /// Draws the dialogs that waited for this call's row, below it, or with
    /// no call, those raised for none, which waited for the row of the
    /// prompt that began their turn.
    pub(super) fn emit_dialog_items_for(&mut self, emit: &mut Emit, tool_id: Option<&str>) {
        for (key, call) in self.dialog_asks() {
            if call.as_deref() != tool_id {
                continue;
            }
            let Some(open) = self.wire_ask(&key) else {
                continue;
            };
            if !open.item_key.is_empty() {
                continue;
            }
            let ask = ClaudeAsk {
                item_key: ask_item::key(&key),
                ..open
            };
            self.put_ask(emit, ask.clone());
            let ask = self.as_asked(ask);
            self.emit_ask_item(emit, &ask, None);
        }
    }

    /// A call's result ends the form raised while it ran, or one raised
    /// while no call ran.
    fn close_dialogs_for_tool(&mut self, emit: &mut Emit, tool_id: &str) {
        for (key, call) in self.dialog_asks() {
            if call.as_deref().is_none_or(|call| call == tool_id) {
                self.close_ask_item(emit, &key, ask_item::dismissed());
            }
        }
    }

    /// The call's own result closes the asks raised for it.
    fn close_for_tool(&mut self, emit: &mut Emit, tool_id: &str, outcome: DecisionOutcome) {
        for key in self.open_ask_keys() {
            let meta = self.asks.get(&key);
            if meta.and_then(|meta| meta.call.as_deref()) == Some(tool_id)
                && meta.is_some_and(
                    |meta| matches!(&meta.shape, AskShape::Answer(shape) if !shape.is_dialog()),
                )
            {
                self.close(emit, &key, Decision::elsewhere(outcome));
            }
        }
    }

    /// The call an ask for this tool and input was raised for: the newest
    /// its PreToolUse hook announced, in the same conversation, with equal
    /// input, that no other ask was raised for. Claude runs that hook
    /// before it asks.
    fn announced_call(&self, name: &str, input: &Value, agent: Option<&str>) -> Option<String> {
        let asked = self
            .asks
            .values()
            .filter_map(|meta| meta.call.as_deref())
            .collect::<Vec<_>>();
        self.announced
            .iter()
            .rev()
            .find(|call| {
                call.name == name
                    && call.agent.as_deref() == agent
                    && !asked.contains(&call.id.as_str())
                    && same_json(&call.input, input)
            })
            .map(|call| call.id.clone())
    }

    // --- items -----------------------------------------------------------

    /// Cancels the running turn with the interrupt key, which also
    /// dismisses an open ask's dialog.
    fn interrupt(&mut self, emit: &mut Emit) {
        if self.shared.is_busy() || !self.shared.asks().is_empty() {
            emit.effect(Effect::Terminal(TerminalInput::Interrupt));
        }
        // The interrupt key cancels a tool server's form whether or not
        // the turn goes on, and nothing else reports that. A form whose
        // hook still waits is cancelled there too, so Claude never draws it.
        for (key, _) in self.dialog_asks() {
            if let Some(id) = self.asks.get_mut(&key).and_then(|meta| meta.hook.take()) {
                let cancel = claude_protocol::stream::ElicitationResult::Cancel {
                    extensions: Default::default(),
                };
                emit.effect(Effect::HookAnswer {
                    id,
                    answer: hook_output(claude_answers::Answer::Elicitation(cancel)),
                });
            }
            self.close_ask_item(emit, &key, ask_item::outcome(wire::AskOutcome::Cancelled));
        }
    }

    fn boundary(
        &mut self,
        emit: &mut Emit,
        kind: BoundaryKind,
        exit: wire::IncarnationEnd,
    ) -> String {
        self.next_boundary += 1;
        let key = format!("boundary:{}", self.next_boundary);
        self.shared
            .item(emit, boundary_item(key.clone(), kind, exit));
        key
    }

    /// A session's start: the boundary a first prompt drawn ahead of it
    /// already placed above itself is filled in, else one is drawn.
    fn start_boundary(&mut self, emit: &mut Emit, kind: BoundaryKind) {
        let exit = wire::IncarnationEnd::default();
        match self.early_boundary.take() {
            Some(early) => {
                if let Some(key) = early.refill(kind) {
                    self.shared.item(emit, boundary_item(key, kind, exit));
                }
            }
            None => {
                self.boundary(emit, kind, exit);
            }
        }
    }

    /// Draws the incarnation's first prompt while Claude is still starting,
    /// under the boundary its session's start will fill in: a later
    /// incarnation's session is a resume. Claude's own record of the
    /// prompt comes only after it is typed and adds no second row.
    fn draw_opening(&mut self, emit: &mut Emit) {
        let Some(entry) = self.shared.opening_to_draw() else {
            return;
        };
        let kind = if self.incarnation > 1 {
            BoundaryKind::Resumed
        } else {
            BoundaryKind::Started
        };
        let key = self.boundary(emit, kind, wire::IncarnationEnd::default());
        self.early_boundary = Some(crate::shared::EarlyBoundary {
            key,
            kind: kind as i32,
        });
        self.shared.item(
            emit,
            ItemDraft {
                key: format!("prompt:{}", crate::serde_pb::to_hex(&entry.input_id)),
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
    }

    fn emit_slash(&mut self, emit: &mut Emit) {
        let Some(slash) = &self.slash else {
            return;
        };
        let draft = ItemDraft {
            key: slash.key.clone(),
            text: slash.output.clone().unwrap_or_default(),
            input_id: slash.input_id.clone(),
            body: item_body(claude_item::Kind::Slash(wire::SlashOutput {
                command: slash.command.clone(),
                args: slash.args.clone(),
            })),
            at_ms: Some(slash.at_ms),
            complete: true,
            ..Default::default()
        };
        self.shared.item(emit, draft);
    }

    // --- inputs ----------------------------------------------------------

    /// Types a prompt submitted from the queue or at once, remembering its
    /// text until its reflection.
    fn typed(&mut self, emit: &mut Emit, entry: wire::QueuedInput) {
        // Another agent's words go in labelled, and Claude's transcript
        // reflects them so; the prompt's row keeps the words alone.
        let text = crate::shared::provider_text(&entry);
        let words = if text == entry.text {
            String::new()
        } else {
            entry.text
        };
        self.submitted.push(PendingMessage {
            id: entry.input_id,
            text: text.clone(),
            words,
            row: None,
        });
        emit.effect(Effect::Terminal(TerminalInput::Prompt {
            text,
            attachments: entry.attachments,
        }));
    }

    /// An agent message goes to Claude's messaging socket and is accepted
    /// at once. Claude runs it as a turn of its own when idle and folds it
    /// into the turn running otherwise, so an idle agent's turn begins at
    /// the hand-off and the message's row is its first item. Idle is known
    /// only once Claude has started and nothing it will run first is on its
    /// way: a prompt typed through amux or in its own terminal whose row is
    /// owed. Otherwise the row waits until Claude shows the message to the
    /// model, which says which turn took it.
    fn agent_message(&mut self, emit: &mut Emit, envelope: Envelope) {
        if self.shared.message_repeated(emit, &envelope.id) {
            return;
        }
        self.shared.message_accepted(&envelope.id);
        let item = agent_message_item(&envelope);
        // Claude shows the model the text as carried, label and all, and
        // that is what its transcript reflects.
        let carried = crate::shared::carried(&envelope);
        let idle = self.shared.is_started()
            && !self.shared.is_busy()
            && !self.shared.typed_unrecorded()
            && self.prompt_unseen.is_none();
        emit.effect(Effect::Inject {
            id: envelope.id.clone(),
            text: carried.clone(),
            attachments: item.attachments.clone(),
            via: Carrier::MessagingSocket,
        });
        let row = if idle {
            self.shared.turn_started();
            let key = item.key.clone();
            self.shared.item(emit, item.clone());
            crate::claude_common::input_written(&mut self.shared, &key);
            None
        } else {
            Some(wire::Item {
                key: item.key.clone(),
                text: item.text.clone(),
                attachments: item.attachments.clone(),
                input_id: item.input_id.clone(),
                body: item.body.clone(),
                ..Default::default()
            })
        };
        self.messages.push(PendingMessage {
            id: envelope.id.clone(),
            text: carried,
            words: item.text,
            row,
        });
        self.shared.accept(emit, &envelope.id, true);
    }

    fn input(&mut self, emit: &mut Emit, input: Input) {
        let id = input.input_id.clone();
        // Another kind's input, or an arm a newer client sends that this
        // version cannot read.
        let arm = match input.decode_body() {
            Some(KindInput::ClaudePty(wire::ClaudePtyInput { of: Some(arm) })) => arm,
            _ => return self.shared.reject(emit, &id, Refusal::Unsupported),
        };
        match arm {
            // Claude's own view shows a conversation that is not this
            // agent's: nothing is typed into it.
            claude_pty_input::Of::Prompt(_) if self.provider.switched_away => {
                self.shared
                    .reject(emit, &id, Refusal::ConversationElsewhere)
            }
            claude_pty_input::Of::Prompt(prompt) => {
                if self.shared.refuse_unreadable(emit, &id, &prompt) {
                    return;
                }
                self.dismiss_plan(emit);
                if let Some(entry) = self.shared.admit_prompt(emit, &id, prompt, person()) {
                    self.typed(emit, entry);
                }
            }
            claude_pty_input::Of::Withdraw(withdraw) => {
                self.shared.withdraw(emit, &id, &withdraw.queued_input_id)
            }
            // Back to this agent's conversation: Claude's own resume of it.
            claude_pty_input::Of::SwitchBack(_) => {
                let ours = self.provider.session.clone();
                match ours.filter(|_| self.provider.switched_away) {
                    Some(session) => {
                        emit.effect(Effect::Terminal(TerminalInput::Prompt {
                            text: format!("/resume {session}"),
                            attachments: Vec::new(),
                        }));
                        self.shared.accept(emit, &id, false);
                    }
                    None => self.shared.reject(emit, &id, Refusal::Unsupported),
                }
            }
            // Typed while the turn runs, a prompt joins it at the next tool
            // boundary, as Codex's steer and headless Claude's mid-turn
            // message do. Claude's send-now chord is not used: it moves a
            // running command to the background or cancels the reply being
            // written. Nothing is typed over an open menu.
            claude_pty_input::Of::SendNow(send) => {
                let running = self.shared.is_busy() && self.shared.asks().is_empty();
                if let Some(entry) = self
                    .shared
                    .send_now(emit, &id, &send.queued_input_id, running)
                {
                    emit.effect(Effect::Terminal(TerminalInput::SendNow {
                        text: crate::shared::provider_text(&entry),
                        attachments: entry.attachments,
                    }));
                }
            }
            claude_pty_input::Of::Interrupt(_) => {
                self.interrupt(emit);
                self.shared.accept(emit, &id, false);
            }
            claude_pty_input::Of::Clear(_) => {
                emit.effect(Effect::Terminal(TerminalInput::Clear));
                self.shared.accept(emit, &id, false);
            }
            // amux knows Claude's cycle, so the permission it moves to is
            // recorded at once; Claude's next record of it confirms it.
            claude_pty_input::Of::CyclePermissionMode(_) => {
                emit.effect(Effect::Terminal(TerminalInput::CyclePermissionMode));
                let next = self.next_permission();
                self.permission_seen(emit, &next);
                self.shared.accept(emit, &id, false);
            }
            claude_pty_input::Of::Answer(answer) => self.answer(emit, &id, answer, None),
        }
    }

    /// An answer through amux: checked against the open ask's shape, then
    /// handed to Claude as the output of the hook it waits on, the decision
    /// headless Claude would be handed. The ask closes with the outcome the
    /// answer carries.
    /// `who` is the subagent whose ask it answers; None for the agent's
    /// own.
    fn answer(&mut self, emit: &mut Emit, id: &[u8], answer: ClaudeAnswer, who: Option<&str>) {
        let key = answer.ask_key;
        let open = match who {
            None => self.shared.asks().get(&key).cloned(),
            Some(child) => self
                .shared
                .subagent_asks(child)
                .and_then(|asks| asks.get(&key).cloned()),
        };
        let Some(open) = open else {
            self.answered(emit, who, id, &key);
            return;
        };
        let parsed = answer.of;
        let Some(meta) = self.asks.get(&key).cloned() else {
            return self.reply_as(emit, who, id, crate::reply::rejected(Refusal::Unsupported));
        };
        let shape = match meta.shape {
            AskShape::Trust => return self.answer_trust(emit, id, &key, parsed),
            AskShape::Answer(shape) => shape,
        };
        let body = open.body.clone();
        let asked = match &body {
            Some(wire::claude_ask::Body::Question(asked)) => Some(asked.clone()),
            _ => None,
        };
        // A tool server's form or link is the ask's own item, closed with
        // what was sent.
        let dialog = match (&parsed, &body) {
            (Some(claude_answer::Of::Form(form)), Some(wire::claude_ask::Body::Form(asked))) => {
                Some(ask_item::form_sent(form, &asked.schema_json))
            }
            (Some(claude_answer::Of::Link(link)), _) => Some(ask_item::link_answered(link.action)),
            _ => None,
        };
        let Some((decision, decided)) = parsed.and_then(|parsed| {
            claude_answers::decide(
                &shape,
                &meta.input,
                &meta.suggestions,
                asked.as_ref(),
                parsed,
            )
        }) else {
            return self.reply_as(emit, who, id, crate::reply::rejected(Refusal::Unsupported));
        };
        let Some(hook) = meta.hook else {
            let refused = wire::SendInputResponse {
                of: Some(wire::send_input_response::Of::Rejected(no_hook_for_answer())),
            };
            return self.reply_as(emit, who, id, refused);
        };
        // amux knows where an allowance moves Claude's permission, as it
        // knows Claude's cycle: recorded at once, confirmed by Claude's
        // next record.
        let switched_to = match &decision {
            claude_answers::Answer::Permission(
                claude_protocol::stream::PermissionResult::Allow {
                    updated_permissions: Some(updates),
                    ..
                },
            ) => updates.iter().find_map(|update| match update {
                claude_protocol::stream::PermissionUpdate::SetMode { mode, .. } => {
                    Some(mode.as_str().to_owned())
                }
                _ => None,
            }),
            _ => None,
        };
        if let Some(meta) = self.asks.get_mut(&key) {
            meta.hook = None;
        }
        if matches!(&decision, claude_answers::Answer::Permission(result) if claude_answers::for_session(result))
        {
            self.shared.granted_for_session();
        }
        emit.effect(Effect::HookAnswer {
            id: hook,
            answer: hook_output(decision),
        });
        if who.is_none()
            && let Some(Decided::Question(closed)) = &decided
            && closed.outcome == wire::AskOutcome::Replied as i32
        {
            self.replied.clone_from(&meta.call);
        }
        // The ask stays in its holder's snapshot until it is closed below,
        // so a dialog's item lands in the chat that holds it.
        match (dialog, decided) {
            (Some(closed), _) => {
                self.emit_closed_ask_item(emit, &key, open, closed);
                self.answered(emit, who, id, &key);
                self.asks.remove(&key);
            }
            (decision, decided) => {
                let decision = match (decision, decided) {
                    (None, Some(decided)) => Decision::from(decided),
                    _ => Decision::unknown(),
                };
                self.answered(emit, who, id, &key);
                self.close(emit, &key, decision);
            }
        }
        if let Some(permission) = switched_to {
            self.permission_seen(emit, &permission);
        }
        self.reply_as(emit, who, id, crate::reply::accepted(false));
    }

    /// The stale-answer rule for an ask of the agent's or of its subagent
    /// `who`: an open one closes and is handed back, one that is not is
    /// refused as answered already.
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

    /// Replies to a person's input by its id, from the chat it came from.
    fn reply_as(
        &mut self,
        emit: &mut Emit,
        who: Option<&str>,
        id: &[u8],
        verdict: wire::SendInputResponse,
    ) {
        let effect = Effect::Reply {
            input_id: id.to_vec(),
            verdict,
        };
        match who {
            None => emit.effect(effect),
            Some(child) => self.shared.subagent(emit, child).effect(effect),
        }
    }
}

impl State {
    /// The trust question answered through amux: its first answer trusts
    /// the folder, its second exits.
    fn answer_trust(
        &mut self,
        emit: &mut Emit,
        id: &[u8],
        key: &str,
        parsed: Option<claude_answer::Of>,
    ) {
        let trust = match &parsed {
            Some(claude_answer::Of::Question(answer))
                if answer
                    .answers
                    .iter()
                    .all(|response| response.note.is_none())
                    && answer.answers.len() == 1
                    && answer.answers[0].other.is_none() =>
            {
                match answer.answers[0].selected.as_slice() {
                    [0] => Some(true),
                    [1] => Some(false),
                    _ => None,
                }
            }
            _ => None,
        };
        let (Some(trust), Some(claude_answer::Of::Question(answer))) = (trust, parsed) else {
            return self.shared.reject(emit, id, Refusal::Unsupported);
        };
        let Some(ask) = self.shared.answer(emit, id, key) else {
            return;
        };
        self.asks.remove(key);
        let closed = match &ask.body {
            Some(wire::claude_ask::Body::Question(asked)) => ask_item::answered(asked, &answer),
            _ => None,
        };
        self.emit_ask_item(emit, &ask, closed);
        emit.effect(Effect::Terminal(TerminalInput::Trust { trust }));
        self.shared.accept(emit, id, false);
    }
}

/// The output of the hook Claude waits on that hands it `answer`.
fn hook_output(answer: claude_answers::Answer) -> Vec<u8> {
    use claude_protocol::hooks::{HookDecision, HookOutput};
    let hook_specific_output = match answer {
        claude_answers::Answer::Permission(decision) => {
            HookDecision::PermissionRequest { decision }
        }
        claude_answers::Answer::Elicitation(result) => HookDecision::Elicitation(result),
    };
    serde_json::to_vec(&HookOutput {
        hook_specific_output,
    })
    .expect("a hook's output serializes")
}

impl Checkpoint for State {
    fn resume(mut self) -> (Self, Step) {
        let body = self.body();
        let step = self.shared.resume_step(body);
        (self, step)
    }
}

impl Interpreter for ClaudePty {
    type State = State;
    const KIND: wire::Kind = wire::Kind::ClaudePty;

    fn initial(spec: &AgentSpec) -> (State, Step) {
        let mut state = State::new(spec);
        let step = state.shared.initial_step(Self::unknown_snapshot());
        (state, step)
    }

    fn reincarnate(mut state: State, spec: &AgentSpec) -> (State, Step) {
        state.shared.reincarnate(spec);
        state.incarnation = spec.incarnation;
        state.jobs.clear();
        // The launch fact of the new process is its first, not a relaunch:
        // the session it resumes is a resume, not a restart.
        state.provider.launches = 0;
        state.provider.relaunched = false;
        // The new process's transcript is followed anew, from wherever the
        // agent process last read it.
        state.provider.transcript = None;
        // The agent says again at each launch whether policy withholds
        // amux's tools.
        state.provider.tools_withheld = false;
        state.provider.offered = spec.offered.clone();
        // The new process runs none of the last one's subagents, and follows
        // a file again only once Claude names it again.
        state.forget_subagents();
        // The new process counts its own terminal clients, each of which
        // says so again: one attached when the last process ended never
        // said it left.
        state.watched = false;
        state.resume()
    }

    fn step(state: &mut State, event: Event) -> Stepped {
        let mut emit = Emit::default();
        match event {
            Event::Tick { at_ms } => {
                state.shared.tick(at_ms);
                state.endings_due(&mut emit);
            }
            Event::Fact(fact) => state.fact(&mut emit, fact),
            Event::Input(input) => state.input(&mut emit, input),
            Event::ChildInput {
                agent_id,
                input_id,
                of,
            } => state.child_input(&mut emit, &agent_id, input_id, of),
            Event::AgentMessage(envelope) => state.agent_message(&mut emit, envelope),
            Event::Rename { .. } => state.shared.renamed(),
            Event::ProviderExit { code } => state.exited(&mut emit, crate::provider_exit(code)),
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
            Event::Git(git) => state.shared.set_git(git),
        }
        state.draw_opening(&mut emit);
        if let Some(entry) = state.shared.next_queued() {
            state.typed(&mut emit, entry);
        }
        let awaiting = state.shared.awaiting_reflection();
        state
            .submitted
            .retain(|prompt| awaiting.contains(&prompt.id));
        state.drop_settled_runs();
        state.subagent_snapshots(&mut emit);
        state.report();
        let body = state.body();
        let notice = state.shared.notice(crate::notice::claude_ask);
        state.shared.finish(emit, body, notice)
    }

    fn pending_messages(state: &Self::State) -> Vec<Vec<u8>> {
        state.shared.pending_messages().iter().cloned().collect()
    }

    /// A subagent whose parent learned it ended waits a bounded moment for
    /// its last rows.
    fn wake_at(state: &Self::State) -> Option<i64> {
        state.ending_at()
    }

    fn typed_unrecorded(state: &Self::State) -> bool {
        state.shared.typed_unrecorded()
    }

    fn holds(state: &Self::State) -> crate::Holds {
        state.shared.holds()
    }

    fn fact_shape(fact: &crate::Fact) -> crate::shape::FactShape {
        crate::shape::fact(fact)
    }

    fn input_shape(input: &Input) -> crate::shape::InputShape {
        crate::shape::claude_pty_input(&input.body)
    }

    fn structure(state: &Self::State) -> crate::shape::Structure {
        state.shared.structure(|body| Self::item_shape(body).arm)
    }

    fn unknown_snapshot() -> Vec<u8> {
        unknown::claude().encode_to_vec()
    }

    fn describe_item(body: &[u8]) -> ItemView {
        crate::claude_common::describe_item(body)
    }

    fn describe_snapshot(body: &[u8]) -> SnapshotView {
        crate::claude_common::describe_snapshot(body)
    }

    fn fixture_input(input_id: Vec<u8>, input: &FixtureInput) -> Option<Input> {
        claude_pty_input(input_id, input)
    }

    fn recording(format: &str, bytes: &[u8]) -> Result<Vec<Event>, String> {
        recording::read(format, bytes)
    }
}

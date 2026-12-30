//! Chat rows: one row per item, the row id the item key. A run of tool
//! steps is an attribute on its members (see [`crate::run`]).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use ui_state::{Held, ItemBody, Key, PhaseView, SessionState};
use wire::{
    Attachment, BlobRef, BoundaryKind, ClaudeToolCall, DecisionOutcome, EnvelopeKind,
    FileChangeKind, SendState, ToolState, claude_tool_input,
};

pub(crate) mod acp;

use ui_format::code::{HunkStart, LineKind, PatchHunk, PatchLine};
use ui_format::file_link::FileLink;
use ui_format::markdown::{InlineRun, Markdown};
use ui_format::segments::{AttachmentView, ProsePart, prose_parts, segments};
use ui_format::text::{terminal_text, within, without_direction_controls};
use ui_format::{acp_subject, web_subject};

use crate::approvals::{past, words};
use crate::asks::ask::{QuestionView, Scope, lift_rule, lifted, question, scope_of};
use crate::feed::run::{InRun, Run, RunClause, RunCounts};
use crate::feed::subagents::{Groups, SubagentGroup};

/// The output's last lines a command row carries.
pub const OUTPUT_TAIL_LINES: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
pub struct Row {
    pub id: Key,
    pub order: u64,
    pub at_ms: i64,
    pub kind: RowKind,
    #[uniffi(default = None)]
    pub run: Option<Run>,
    /// Where it stands in its run, as every client draws it: on its own,
    /// under the run's line, as the folded run's one line, or kept in view
    /// by a folded run.
    pub placement: Placement,
    /// A permission decision, meta on the tool call's own row.
    #[uniffi(default = None)]
    pub decision: Option<Decision>,
    /// Drawn in the attention ink: an open ask points at it, or it failed.
    pub attention: bool,
    /// The agent this call started or continues, by its id: a provider
    /// subagent or a child amux's spawn made. Every client opens that
    /// agent's chat from the row, a gesture apart from expanding it, and
    /// reads how the agent stands from its fleet row
    /// ([`crate::feed::subagents::opened_agent`]), never from the call.
    #[uniffi(default = None)]
    pub opens: Option<wire::ByteKey>,
    /// The file a step read, for a client to open from its name. The row's
    /// subject is what the step says it read, which for Codex is its
    /// command and for an ACP agent can be a title.
    #[uniffi(default = None)]
    pub reads: Option<FileLink>,
    /// The calls that opened agents in this row's turn, when they opened
    /// more than one: they fold into one row (see [`SubagentGroup`]).
    #[uniffi(default = None)]
    pub group: Option<SubagentGroup>,
    /// A finished turn's closing words, drawn under this row: on the row
    /// of the turn's final message, or on its line when the turn left
    /// none.
    #[uniffi(default = None)]
    pub closing: Option<TurnClosing>,
}

impl Row {
    /// The files it draws.
    pub(crate) fn files(&self) -> impl Iterator<Item = &BlobRef> {
        let image = match &self.kind {
            RowKind::Image { image, .. } => image.as_ref(),
            _ => None,
        };
        let parts = match &self.kind {
            RowKind::Prompt { text, .. }
            | RowKind::Prose { text, .. }
            | RowKind::AgentMessage { text, .. } => &text[..],
            _ => &[],
        };
        let attached = parts.iter().filter_map(|part| match part {
            ProsePart::Attachment(view) => file_of(view),
            ProsePart::Text(_) => None,
        });
        image.into_iter().chain(attached)
    }

    /// Whether it draws an attachment, whose bytes come apart from the row.
    pub fn holds_attachment(&self) -> bool {
        match &self.kind {
            RowKind::Image { .. } => true,
            RowKind::Prompt { text, .. } | RowKind::Prose { text, .. } => text
                .iter()
                .any(|part| matches!(part, ProsePart::Attachment(_))),
            _ => false,
        }
    }
}

/// The words a finished turn closes with, ready to draw under the row that
/// carries them: why it failed, in the provider's or the daemon's words,
/// that the provider exited ("Claude exited: exit code 1"), or that its
/// answer was cut off ("Stopped"). A turn that ended otherwise closes with
/// none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TurnClosing {
    pub words: String,
    /// The turn failed: the words are drawn in the failure ink.
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Enum)]
pub enum RowKind {
    Prompt {
        text: Vec<ProsePart>,
        steered: bool,
    },
    Prose {
        text: Vec<ProsePart>,
        streaming: bool,
        working_note: bool,
    },
    /// "Thought for 8s"; the text when the provider records it.
    Thinking {
        text: String,
        open: bool,
        duration_ms: Option<i64>,
    },
    ToolCall {
        server: String,
        tool: String,
        fact: String,
        state: CallPhase,
        result: String,
    },
    FileChange {
        files: Vec<FileRow>,
        state: CallPhase,
    },
    /// amux's own call that starts an agent or stops a subagent: "Started
    /// payment-tests on build · Codex". `host` is empty for the caller's own
    /// host, and `kind` empty when the call does not say it.
    Child {
        action: ChildAction,
        name: String,
        host: String,
        kind: String,
        state: CallPhase,
        result: String,
    },
    Command {
        command: String,
        /// What the agent said the command is for, as it wrote it; empty
        /// when it said nothing, as Codex never does.
        description: String,
        state: CallPhase,
        exit_code: Option<i32>,
        /// The output's start was dropped to keep a long command's output
        /// bounded, so the lines counted before its last are not all it
        /// printed.
        output_trimmed: bool,
        /// The output's last lines, for a step opened to show how it
        /// ended; the lines before them number `output_lines` less these.
        output_tail: Vec<String>,
        /// How many lines of output it has, all told: a step's row draws
        /// none of them, and opened it says how many came before its tail.
        output_lines: u32,
        duration_ms: Option<i64>,
    },
    Explore {
        verb: ExploreVerb,
        subject: String,
        state: CallPhase,
        /// Why it failed, or what a search, listing or fetch found, in the
        /// provider's words; empty when it said nothing. A read's result is
        /// the file itself, which the row does not carry.
        result: String,
    },
    /// A call that started or continued a subagent its provider runs:
    /// Claude's Agent call or a SendMessage to its subagent, Codex's spawn
    /// or follow-up of a child thread. The row opens the subagent's chat
    /// ([`Row::opens`]); how the subagent stands is its fleet row's, since a
    /// call can return while its subagent runs on. Only a call from history
    /// opens nothing, and then `state` is all there is to say.
    Subagent {
        /// What the call asked for: a new subagent's description, or the
        /// message a continuation sent; empty when the provider gave none
        /// (Codex), when the subagent's own title names it.
        description: String,
        /// It continued a subagent started earlier.
        continued: bool,
        /// It started the subagent in the background: the call returned
        /// once the subagent was under way, so it reads as started, never
        /// as finished. Its notification is a row of its own
        /// ([`RowKind::Task`]).
        background: bool,
        state: CallPhase,
        /// What the subagent handed back, once the call returned it.
        answer: String,
        duration_ms: Option<i64>,
    },
    /// A call that started a shell in the background. The call returns
    /// once the shell is under way, so once it is done it reads as started
    /// in the background, never as finished: the job's end is its
    /// notification's row ([`RowKind::Task`]), and while it runs the
    /// agent's background count says so.
    Background {
        command: String,
        /// What the agent said the command is for; empty when it said
        /// nothing.
        description: String,
        /// The starting call itself is still under way.
        running: bool,
        /// How long the starting call took.
        duration_ms: Option<i64>,
    },
    /// Work started in the background has ended: "Background task
    /// finished: run tests". Claude says so in a notification of its own,
    /// the first item of the turn it opens when the agent was idle; for
    /// Codex it is the command's final state, filed apart from its launch
    /// in the turn running when it ended or between turns.
    Task {
        /// What the job was started to do: its description, else its
        /// command.
        description: String,
        /// How it ended: succeeded, failed, or cancelled when it was
        /// stopped.
        state: CallPhase,
        /// What it said, which an opened row shows: the notification's
        /// words, or the command's output's tail.
        result: String,
        /// The command's exit code, when the provider gives one apart from
        /// its words.
        exit_code: Option<i32>,
    },
    Image {
        image: Option<BlobRef>,
        path: String,
        generated: bool,
    },
    SlashOutput {
        command: String,
        args: String,
        output: String,
    },
    /// An ask that is the work: resolves in place.
    Ask(AskRow),
    /// The line of a finished turn, a row of its own between what opened
    /// the turn and its answer: "Worked for 1m 31s ›". Its id is
    /// `turn-line:<turn>`. Only the feed draws it.
    TurnLine(TurnLine),
    /// The running turn's work older than its newest items, which a chat
    /// that opened on the turn does not hold: one row between what opened
    /// and steered the turn and its newest items, worded "Earlier work"
    /// with no count. Opening it reads that work from the turn's top, its
    /// rows arriving under this one as the pages land, and it stays where
    /// it is. Its id is `earlier-work:<turn>`. Only the feed draws it.
    EarlierWork {
        turn: u64,
        /// The reader opened it: the turn's earlier work draws under it.
        open: bool,
        /// Opened, and not all of the work is held yet.
        loading: bool,
        /// The work could not be read, the agent's owner being out of
        /// reach: it stays closed, and the row says so.
        unreachable: bool,
        /// The work could not be read for another reason: it stays
        /// closed, and the row says it couldn't be loaded. Opened again,
        /// it is read again.
        failed: bool,
    },
    Compaction {
        tokens_before: Option<u64>,
        tokens_after: Option<u64>,
        automatic: bool,
        /// amux compacted the conversation while the agent sat idle.
        idle: bool,
    },
    Error {
        error_kind: String,
        message: String,
        attempts: u32,
        gave_up: bool,
    },
    ModelSwitch {
        to: String,
        reason: String,
    },
    Boundary {
        kind: BoundaryKind,
        /// For an exit: its cause in words, then the cause's own.
        cause: String,
    },
    AgentMessage {
        from: String,
        kind: EnvelopeKind,
        /// Its words, with its attachments where their placeholders stand.
        text: Vec<ProsePart>,
        /// A message this agent sent: the recipient as the model named it,
        /// and how the send went; empty and unspecified on one it received.
        to: String,
        sent: SendState,
        rejection: String,
        /// Its recipient's sandbox does not reach this agent.
        cannot_answer: bool,
    },
    /// Codex's automatic reviewer on an action. A client words the status,
    /// and says `status_word` for one this build does not know.
    AutoReview {
        status: wire::ReviewStatus,
        status_word: String,
        risk: String,
        rationale: String,
        subject: Key,
    },
    /// Something the agent, or the end of its turn, says to the person
    /// that is not the conversation: the agent's own notice, under its own
    /// title when it gives one, or why its turn stopped short. Also amux's
    /// own, of the files the agent's worktree went without.
    Notice {
        reason: NoticeReason,
        severity: NoticeSeverity,
        title: String,
        text: String,
    },
    Unrecognized {
        what: String,
        summary: String,
    },
    /// amux says that new sandboxes for the repository start ready, by what
    /// this chat's agent proposed. Its id is `set-up-ready`. Only the feed
    /// draws it.
    SetUpReady {
        repository: String,
    },
    /// A web request the agent made that takes a key of the person's: "Asked
    /// Hetzner". It has the answer where the person had allowed reading
    /// there; else that it waits for them, and what comes of it is
    /// [`RowKind::KeyAnswer`]. Or a command, which always waits: "Asked to use
    /// Fly".
    Asked {
        /// It is a command.
        runs: bool,
        /// What the keys are called: "Hetzner".
        keys: String,
        /// `GET /v1/servers`, or `fly deploy`.
        request: String,
        /// The whole of it, with a name where each key goes.
        sent: String,
        state: CallPhase,
        result: String,
    },
    /// What the person answered about a key, and what came of it.
    KeyAnswer {
        answered: KeyAnswered,
        names: Vec<String>,
        /// "You allowed Hetzner until it’s done".
        said: String,
        /// `POST /v1/servers/4711/actions/reboot`; empty where it was reading
        /// that was allowed, whatever was read first.
        request: String,
        sent: String,
        /// What the website answered, or how the command ended and what it
        /// printed; empty where nothing was done.
        answer: String,
    },
    /// The agent is done, and with it what it was allowed to read: "Hetzner
    /// is locked again". Its id is `key-locked:<turn>`. Only the feed draws
    /// it.
    KeyLocked {
        said: String,
    },
    /// An item that belongs to the overview or the activity line, never a row.
    Hidden,
}

/// What a person answered about a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum KeyAnswered {
    /// Allowed, and the agent can read there with it until it is done.
    Open,
    /// The same, and it is over.
    WasOpen,
    /// Allowed for this one request.
    Once,
    Refused,
    /// The person stopped it before it was made.
    Stopped,
    /// Allowed, and cut off by its device stopping.
    CutOff,
}

/// A finished turn's line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TurnLine {
    pub turn: u64,
    /// How long it ran: its end less its start.
    #[uniffi(default = None)]
    pub duration_ms: Option<i64>,
    pub outcome: TurnEnding,
    /// The turn has items other than the ones it draws folded. Without any
    /// the line is words alone, with no chevron and nothing to open.
    pub work: bool,
    /// The reader opened it: its work draws between the line and the
    /// answer.
    pub open: bool,
    /// Opened, and not all of its work is held yet: rows appear as its
    /// pages land.
    pub loading: bool,
    /// Its work could not be read, the agent's owner being out of reach:
    /// it stays folded, and its line says so.
    pub unreachable: bool,
    /// Its work could not be read for another reason, as when the owner no
    /// longer keeps it: it stays folded, and its line says "Couldn't load
    /// this turn". Opened again, it is read again.
    pub failed: bool,
}

/// How a finished turn ended, as its line says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum TurnEnding {
    /// "Worked for": it ended as it meant to, an ask the agent stopped on
    /// and a reply sent instead of an answer included.
    Completed,
    /// "Stopped after": the person interrupted or stopped it.
    Stopped,
    /// "Failed after", in the failure colour; its words close the turn
    /// ([`Row::closing`]).
    Failed,
    /// "Ended after"; the provider's exit closes the turn.
    Exited,
    /// "Ended after", with nothing more to say: the store ended a turn its
    /// interpreter left open.
    Ended,
}

/// Where a row stands in its run of tool steps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum Placement {
    /// Outside a run, or a step of an opened run below its first: drawn as
    /// itself.
    Own,
    /// A step drawn as itself under its run's line: an opened run's oldest
    /// step, under the line that folds it again, counting every step; or
    /// the oldest of a live run's shown steps, under what the steps it no
    /// longer shows did.
    Under {
        counts: RunCounts,
        clauses: Vec<RunClause>,
        open: bool,
    },
    /// A finished run's newest step, which draws as the run's one line.
    /// `kept`: the step is also a failure its turn never fixed, drawn
    /// under that line.
    Folded {
        counts: RunCounts,
        clauses: Vec<RunClause>,
        kept: bool,
    },
    /// A step a folded run keeps in view on its own row: a failure its
    /// turn never fixed.
    Kept,
}

/// What a notice is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum NoticeReason {
    /// The agent's own words.
    Agent,
    /// The model refused to continue; the turn is over.
    Refusal,
    /// The turn reached the model's limit on tokens.
    MaxTokens,
    /// The turn reached the agent's limit on model requests in one turn.
    MaxTurnRequests,
}

/// How much a notice matters, as its agent marks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum NoticeSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Enum)]
pub enum AskRow {
    /// A plan the agent proposed, and what the person decided: its title,
    /// lifted from an opening heading that names it, and the rest as its
    /// body. While its first line is still being written there is no title
    /// yet and nothing of that line in the body.
    Plan {
        title: Option<String>,
        body: Markdown,
        verdict: PlanVerdict,
        /// Approved switching: the permission switched to, and its name as
        /// the agent's catalogue gives it. Empty otherwise.
        mode: String,
        mode_name: String,
        /// Why it was sent back, when the person said.
        note: Option<String>,
        /// Still being written: it grows as it streams.
        writing: bool,
    },
    /// Questions asked as the work, then the answers sent: "answered 2 of
    /// 3", or the person's own words when they replied instead.
    Questions {
        questions: Vec<QuestionView>,
        /// One per question once answered, in the ask's order; with a
        /// reply, the answers given before it.
        answers: Vec<AnswerView>,
        /// How many of the answers are skips.
        skipped: u32,
        /// What the person wrote instead of answering.
        reply: Option<String>,
        resolution: Resolution,
    },
    /// A tool server's form: "Sent 3 fields to github".
    Form {
        server: String,
        message: String,
        /// The fields sent, by the titles the form gave them (Antigravity
        /// names its questions `q1`, titling them with the question), else
        /// by name.
        fields: Vec<String>,
        resolution: Resolution,
    },
    /// A tool server's link to open.
    Link {
        server: String,
        message: String,
        url: String,
        resolution: Resolution,
    },
    /// Files and network beyond the sandbox: "Granted write target/ this
    /// turn".
    Grant {
        reason: String,
        read: Vec<String>,
        write: Vec<String>,
        network: bool,
        hosts: Vec<String>,
        granted: Option<Granted>,
        resolution: Resolution,
    },
}

/// How an ask that is the work closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum Resolution {
    Open,
    /// Answered, sent, opened or granted.
    Answered,
    /// Declined, or a grant that granted nothing.
    Declined,
    /// The person replied in their own words instead of answering.
    Replied,
    Cancelled,
    /// Closed by a fact that did not say how.
    Dismissed,
}

/// One question's answer: the picked options, a typed answer, or a secret
/// answer that reads "answered (hidden)"; skipped when it is none of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct AnswerView {
    /// "(Recommended)" lifted off, as on the card.
    pub picked: Vec<String>,
    /// Each picked label as its inline markdown reads.
    pub picked_runs: Vec<Vec<InlineRun>>,
    #[uniffi(default = None)]
    pub other: Option<String>,
    pub hidden: bool,
    /// The person's note on this question.
    #[uniffi(default = None)]
    pub note: Option<String>,
    pub skipped: bool,
}

/// What an access grant granted, and for how long.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct Granted {
    pub read: Vec<String>,
    pub write: Vec<String>,
    pub network: bool,
    pub for_session: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum PlanVerdict {
    Open,
    Approved,
    /// Approved, switching to another permission from then on.
    ApprovedSwitching,
    SentBack,
    Dismissed,
}

/// Where a call stands for the person: one answer both clients word and
/// branch on. Asking: an open ask points at it and nothing has decided it
/// yet, so it runs only if the person allows it. Pending: announced, not
/// started, and asking nobody. Denied: refused, by the person or by the
/// agent's own rules, whatever the call reports after. The rest are the
/// call's own state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum CallPhase {
    Asking,
    Pending,
    Running,
    Succeeded,
    Failed,
    Denied,
    Cancelled,
}

impl CallPhase {
    /// Not yet done: asking, pending or running.
    pub fn in_flight(self) -> bool {
        matches!(
            self,
            CallPhase::Asking | CallPhase::Pending | CallPhase::Running
        )
    }
}

impl Row {
    /// The call's phase, for a row that is a call with one.
    pub fn call_phase(&self) -> Option<CallPhase> {
        phase_of(&self.kind)
    }
}

/// The call's phase, for a kind of row that is a call with one.
pub(crate) fn phase_of(kind: &RowKind) -> Option<CallPhase> {
    match kind {
        RowKind::ToolCall { state, .. }
        | RowKind::Child { state, .. }
        | RowKind::Subagent { state, .. }
        | RowKind::FileChange { state, .. }
        | RowKind::Command { state, .. }
        | RowKind::Asked { state, .. }
        | RowKind::Explore { state, .. } => Some(*state),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ChildAction {
    Start,
    /// It started an agent with no parent, which is no subagent of this
    /// chat's.
    StartTopLevel,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ExploreVerb {
    Read,
    Search,
    List,
    Fetch,
    WebSearch,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct FileRow {
    pub path: String,
    pub change: FileChangeView,
    pub added: u32,
    pub removed: u32,
    /// The line the edit's first change landed on, once it landed.
    #[uniffi(default = None)]
    pub line: Option<u32>,
}

impl FileRow {
    /// The file as it is after the change, for a client to open: where a
    /// move took it, and none once deleted.
    pub fn link(&self) -> Option<FileLink> {
        let path = match &self.change {
            FileChangeView::Deleted => return None,
            FileChangeView::Moved { to } => to,
            _ => &self.path,
        };
        Some(FileLink {
            line: self.line,
            ..FileLink::whole(path)
        })
    }
}

/// The file a read step read, as its provider names it.
fn read_file(held: &Held, kind: &RowKind) -> Option<FileLink> {
    let RowKind::Explore {
        verb: ExploreVerb::Read,
        ..
    } = kind
    else {
        return None;
    };
    let path = match &held.body {
        // It reads an MCP server's resource, which is no file.
        ItemBody::Claude(wire::claude_item::Kind::Tool(tool))
            if tool.name == "ReadMcpResourceTool" =>
        {
            return None;
        }
        ItemBody::Claude(wire::claude_item::Kind::Tool(tool)) => read_input(tool).0,
        ItemBody::Codex(wire::codex_item::Kind::Work(work)) => match &work.of {
            Some(wire::work::Of::Command(command)) => command.reads.as_str(),
            _ => return None,
        },
        ItemBody::Acp(wire::acp_item::Kind::Tool(tool)) => &tool.locations.first()?.path,
        _ => return None,
    };
    (!path.is_empty()).then(|| FileLink::whole(path))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum FileChangeView {
    Edited,
    Created {
        lines: u32,
    },
    Deleted,
    Moved {
        to: String,
    },
    /// A whole-file write not yet done: whether it makes the file or
    /// replaces one is known only once it is.
    Writing {
        lines: u32,
    },
}

/// A permission decision: allowed or denied, with what it granted and a
/// note when the provider says them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct Decision {
    pub outcome: DecisionView,
    /// What an allowance granted beyond this one call.
    #[uniffi(default = None)]
    pub granted: Option<PermissionGrant>,
    #[uniffi(default = None)]
    pub note: Option<String>,
}

/// What a permission allowed from then on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum PermissionGrant {
    /// Claude's standing permission: what it allows ("cargo test", as on
    /// the card), folders added, the permission it switched to, and the
    /// grant's destination: where Claude keeps it.
    Claude {
        subjects: Vec<String>,
        directories: Vec<String>,
        /// The permission switched to, by its value; empty when none.
        mode: String,
        /// That permission by the catalogue's name; empty when the
        /// catalogue does not name it.
        mode_name: String,
        destination: Scope,
    },
    /// Codex: approvals like this one, for the rest of the session.
    Session,
    /// Codex: calls like this one, saved in the person's Codex config for
    /// every project.
    Always,
    /// Codex: commands starting with these words.
    CommandPrefix { words: Vec<String> },
    /// Codex: network access to these hosts.
    NetworkHosts { hosts: Vec<String> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum DecisionView {
    Allowed,
    Denied,
    AutoApproved,
    /// Closed by a fact that did not say how.
    Dismissed,
}

/// The item's row, or None when it does not draw: it carries nothing to
/// draw, or a fold holds it. Each run folds to its newest step, where its
/// one line goes, keeping a failure its turn left unresolved; under way it
/// shows its newest step and any still running. A run `open` holds a step
/// of shows every step (see [`crate::feed::run::run_is_open`]), and so does a group of
/// subagent calls `open` holds a call of.
pub(crate) fn row(
    state: &SessionState,
    held: &Held,
    open: &HashSet<Key>,
    groups: &mut Groups,
) -> Option<Row> {
    let item = &held.item;
    let (kind, decision, failed) = kind_of(state, held);
    if matches!(kind, RowKind::Hidden) {
        return None;
    }
    let (run, placement) = match crate::feed::run::place(state, held, &kind, failed, open) {
        InRun::Outside => (None, Placement::Own),
        InRun::FoldedAway => return None,
        InRun::Placed(run, placement) => (Some(run), placement),
    };
    let reads = read_file(held, &kind);
    // An ask left open in a settled row's turn no longer asks anything.
    let asked = asked(state, held) && !settled(state, held);
    let opens = ui_state::opens(&held.body).map(<[u8]>::to_vec);
    let group = opens.as_ref().and_then(|_| groups.of(state, held, open));
    // A folded group draws as its first call; the rest wait for it to open.
    let grouped_away = group
        .as_ref()
        .is_some_and(|group| !group.open && group.first != item.key);
    if grouped_away {
        return None;
    }
    Some(Row {
        id: item.key.clone(),
        order: item.order,
        at_ms: item.at_ms,
        kind,
        run,
        placement,
        decision,
        attention: asked || failed,
        opens: opens.map(wire::ByteKey),
        reads,
        group,
        closing: None,
    })
}

/// Whether an open ask points at the item.
fn asked(state: &SessionState, held: &Held) -> bool {
    state
        .open_asks()
        .iter()
        .any(|ask| ask.item_key() == held.item.key)
}

/// What a step acted on: a redo of a failed step acts on the same.
pub(crate) fn subject_of(held: &Held) -> String {
    match &held.body {
        ItemBody::Claude(wire::claude_item::Kind::Tool(tool)) => read_input(tool).0.to_owned(),
        ItemBody::Codex(wire::codex_item::Kind::Work(work)) => match &work.of {
            Some(wire::work::Of::Command(command)) => command.command.clone(),
            Some(wire::work::Of::WebSearch(search)) => web_subject(search).to_owned(),
            _ => String::new(),
        },
        ItemBody::Acp(wire::acp_item::Kind::Tool(tool)) => acp_subject(tool).to_owned(),
        _ => String::new(),
    }
}

/// The call's phase from its state, its decision, and whether an open ask
/// points at it. A refusal decides it whatever state the call reports.
fn call_phase(
    session: &SessionState,
    held: &Held,
    state: i32,
    decision: Option<&Decision>,
) -> CallPhase {
    let asked = asked(session, held);
    let denied = decision.is_some_and(|decision| decision.outcome == DecisionView::Denied);
    match ToolState::try_from(state).unwrap_or(ToolState::Unspecified) {
        _ if denied => CallPhase::Denied,
        ToolState::Unspecified | ToolState::Pending | ToolState::Running
            if asked && decision.is_none() =>
        {
            CallPhase::Asking
        }
        ToolState::Unspecified | ToolState::Pending => CallPhase::Pending,
        ToolState::Running => CallPhase::Running,
        ToolState::Succeeded => CallPhase::Succeeded,
        ToolState::Failed => CallPhase::Failed,
        ToolState::Denied => CallPhase::Denied,
        ToolState::Cancelled => CallPhase::Cancelled,
    }
}

fn succeeded(state: i32) -> bool {
    ToolState::try_from(state) == Ok(ToolState::Succeeded)
}

fn decision_view(
    decision: Option<&wire::ToolDecision>,
    offered: &[wire::OfferedPermission],
) -> Option<Decision> {
    let decision = decision?;
    let outcome = match DecisionOutcome::try_from(decision.outcome).ok()? {
        DecisionOutcome::Unspecified => return None,
        DecisionOutcome::Allowed => DecisionView::Allowed,
        DecisionOutcome::Denied => DecisionView::Denied,
        DecisionOutcome::AutoApproved => DecisionView::AutoApproved,
        DecisionOutcome::Unknown => DecisionView::Dismissed,
    };
    let text = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    let granted = match &decision.granted {
        Some(wire::tool_decision::Granted::Claude(grant)) => {
            let mode = grant.mode.clone().unwrap_or_default();
            Some(PermissionGrant::Claude {
                subjects: grant.rules.iter().map(|rule| lift_rule(rule)).collect(),
                directories: grant.directories.clone(),
                mode_name: offered
                    .iter()
                    .find(|permission| !mode.is_empty() && permission.value == mode)
                    .map(|permission| permission.display_name.clone())
                    .unwrap_or_default(),
                mode,
                destination: scope_of(grant),
            })
        }
        Some(wire::tool_decision::Granted::Codex(grant)) => match &grant.of {
            Some(wire::codex_grant::Of::Session(_)) => Some(PermissionGrant::Session),
            Some(wire::codex_grant::Of::Always(_)) => Some(PermissionGrant::Always),
            Some(wire::codex_grant::Of::CommandPrefix(prefix)) => {
                Some(PermissionGrant::CommandPrefix {
                    words: crate::asks::ask::shown_prefix(&prefix.words),
                })
            }
            Some(wire::codex_grant::Of::NetworkHosts(hosts)) => {
                Some(PermissionGrant::NetworkHosts {
                    hosts: hosts.hosts.clone(),
                })
            }
            None => None,
        },
        None => None,
    };
    Some(Decision {
        outcome,
        granted,
        note: text(&decision.note),
    })
}

/// How long a call ran: from when it started running, else from its
/// item's time, to when it ended.
fn duration(started: i64, ended: Option<i64>) -> Option<i64> {
    ended.map(|ended| (ended - started).max(0))
}

/// When a Claude call started running: after any wait for the person's
/// approval, where the provider says, else when its item was written.
fn claude_started(held: &Held, tool: &ClaudeToolCall) -> i64 {
    tool.started_at_ms.unwrap_or(held.item.at_ms)
}

/// What a run's summary tally needs from a single step, without building the
/// full row (avoiding command output ANSI stripping, tail slicing, diff hunk
/// counting, and JSON parsing for folded steps). Returns `None` for item
/// variants that should fall back to [`kind_of`].
pub(crate) enum StepTally {
    Denied,
    Command,
    Edits(Vec<String>),
    Read(String),
    Search,
    List,
    Fetch,
    Subagent,
    Hidden,
    Other,
}

fn step_denied(state: i32, decision: Option<&wire::ToolDecision>) -> bool {
    decision.is_some_and(|d| d.outcome == DecisionOutcome::Denied as i32)
        || ToolState::try_from(state) == Ok(ToolState::Denied)
}

fn amux_call_tally(server: &str, tool: &str, denied: bool) -> Option<StepTally> {
    if server != wire::AMUX_TOOL_SERVER {
        return None;
    }
    match tool {
        wire::AGENTS_TOOL | wire::HOSTS_TOOL => Some(StepTally::Hidden),
        wire::START_TOOL | wire::STOP_TOOL => Some(if denied {
            StepTally::Denied
        } else {
            StepTally::Subagent
        }),
        wire::START_TOP_LEVEL_TOOL => Some(if denied {
            StepTally::Denied
        } else {
            StepTally::Other
        }),
        _ => None,
    }
}

fn explore_tally(verb: ExploreVerb, subject: impl FnOnce() -> String, denied: bool) -> StepTally {
    if denied {
        return StepTally::Denied;
    }
    match verb {
        ExploreVerb::Read => StepTally::Read(subject()),
        ExploreVerb::Search | ExploreVerb::WebSearch => StepTally::Search,
        ExploreVerb::List => StepTally::List,
        ExploreVerb::Fetch => StepTally::Fetch,
    }
}

/// Fast classification of a tool step for [`crate::feed::run::tally`], matching
/// `Counting::count(&kind_of(state, held).0)` without formatting outputs or
/// parsing patches.
pub(crate) fn tally_step(state: &SessionState, held: &Held) -> Option<StepTally> {
    if key_request(held).is_some() {
        return None;
    }
    match &held.body {
        ItemBody::Claude(wire::claude_item::Kind::Tool(tool)) => {
            let denied = step_denied(tool.state, tool.decision.as_ref());
            let (named, of) = read_input(tool);
            if !tool.server.is_empty() {
                if let Some(tally) = amux_call_tally(&tool.server, &tool.name, denied) {
                    return Some(tally);
                }
                return Some(if denied {
                    StepTally::Denied
                } else {
                    StepTally::Other
                });
            }
            if let Some(verb) = explore_verb(tool.class) {
                return Some(explore_tally(verb, || file_named(state, named), denied));
            }
            Some(match of {
                Some(claude_tool_input::Of::Shell(_)) if tool.background => StepTally::Command,
                Some(claude_tool_input::Of::Shell(_)) => {
                    if denied {
                        StepTally::Denied
                    } else {
                        StepTally::Command
                    }
                }
                Some(claude_tool_input::Of::Edit(_)) => {
                    if denied {
                        StepTally::Denied
                    } else {
                        StepTally::Edits(vec![within(&state.agent().folder, named)])
                    }
                }
                Some(claude_tool_input::Of::Subagent(_)) => {
                    if denied {
                        StepTally::Denied
                    } else {
                        StepTally::Subagent
                    }
                }
                Some(claude_tool_input::Of::TaskList(_)) => StepTally::Hidden,
                _ if !tool.child_agent_id.is_empty() => {
                    if denied {
                        StepTally::Denied
                    } else {
                        StepTally::Subagent
                    }
                }
                _ => {
                    if denied {
                        StepTally::Denied
                    } else {
                        StepTally::Other
                    }
                }
            })
        }
        ItemBody::Codex(wire::codex_item::Kind::Work(work)) => {
            use wire::work::Of;
            let denied = step_denied(work.state, work.decision.as_ref());
            match (&work.of, explore_verb(work.class)) {
                (Some(Of::Command(command)), Some(verb)) => {
                    Some(explore_tally(verb, || command.command.clone(), denied))
                }
                (Some(Of::Command(_)), _)
                    if ui_state::body::background_end(&held.item, &held.body) =>
                {
                    Some(StepTally::Other)
                }
                (Some(Of::Command(command)), _) if command.background => Some(StepTally::Command),
                (Some(Of::Command(_)), _) => Some(if denied {
                    StepTally::Denied
                } else {
                    StepTally::Command
                }),
                (Some(Of::FileChange(change)), _) => Some(if denied {
                    StepTally::Denied
                } else {
                    let folder = &state.agent().folder;
                    StepTally::Edits(
                        change
                            .changes
                            .iter()
                            .map(|c| within(folder, &c.path))
                            .collect(),
                    )
                }),
                (Some(Of::Mcp(call)), _) => {
                    if let Some(tally) = amux_call_tally(&call.server, &call.tool, denied) {
                        return Some(tally);
                    }
                    Some(if denied {
                        StepTally::Denied
                    } else {
                        StepTally::Other
                    })
                }
                (Some(Of::WebSearch(search)), _) => {
                    let verb = match search.action() {
                        wire::WebAction::OpenPage => ExploreVerb::Fetch,
                        wire::WebAction::FindInPage => ExploreVerb::Search,
                        wire::WebAction::Search | wire::WebAction::Unspecified => {
                            ExploreVerb::WebSearch
                        }
                    };
                    Some(explore_tally(verb, String::new, denied))
                }
                (Some(Of::Image(_)), _) => Some(StepTally::Other),
                (Some(Of::Collab(collab)), _)
                    if ui_state::opens(&held.body).is_some() || collab.tool == "spawnAgent" =>
                {
                    Some(if denied {
                        StepTally::Denied
                    } else {
                        StepTally::Subagent
                    })
                }
                (Some(Of::Collab(_)), _) => Some(StepTally::Hidden),
                (None, _) => Some(StepTally::Other),
            }
        }
        _ => None,
    }
}

/// The row kind, the decision meta, and whether it failed, settled when
/// nothing will move it again (see [`settle`]).
pub(crate) fn kind_of(state: &SessionState, held: &Held) -> (RowKind, Option<Decision>, bool) {
    let (mut kind, decision, failed) = reported_kind(state, held);
    if let Some(asked) = asked_with_a_key(held, &kind) {
        kind = asked;
    }
    if settled(state, held) {
        settle(&mut kind, held);
    }
    (kind, decision, failed)
}

/// Whether nothing will move the item's row again: its turn has ended, or
/// its agent has exited. The interpreter leaves every item of a turn final
/// before ending it, but a turn can end without that: a killed provider's
/// turn is ended by the daemon as the kill left it, and the store ends a
/// turn its interpreter left open.
fn settled(state: &SessionState, held: &Held) -> bool {
    matches!(state.phase(), PhaseView::Exited { .. })
        || state.transcript().turn_ended(held.item.order)
}

/// A settled row reads as what it is now, never as under way: a call that
/// never got its end was cut off (cancelled), a reply or plan still being
/// written is as far as it got, thinking is over, a background launch is
/// done launching, and an ask nobody answered was closed without saying
/// how (dismissed), so no client offers to answer it.
fn settle(kind: &mut RowKind, held: &Held) {
    match kind {
        RowKind::ToolCall { state, .. }
        | RowKind::FileChange { state, .. }
        | RowKind::Child { state, .. }
        | RowKind::Command { state, .. }
        | RowKind::Asked { state, .. }
        | RowKind::Explore { state, .. }
        | RowKind::Subagent { state, .. }
        | RowKind::Task { state, .. }
            if state.in_flight() =>
        {
            *state = CallPhase::Cancelled;
        }
        RowKind::Background { running, .. } => *running = false,
        RowKind::Prose {
            text, streaming, ..
        } if *streaming => {
            *text = chat_text(held, false);
            *streaming = false;
        }
        RowKind::Thinking { open, .. } => *open = false,
        RowKind::KeyAnswer {
            answered: answered @ KeyAnswered::Open,
            names,
            said,
            ..
        } => {
            *answered = KeyAnswered::WasOpen;
            *said = words::answered(*answered, names, false);
        }
        RowKind::Ask(ask) => settle_ask(ask, held),
        _ => {}
    }
}

fn settle_ask(ask: &mut AskRow, held: &Held) {
    match ask {
        AskRow::Plan {
            title,
            body,
            verdict,
            writing,
            ..
        } => {
            if *writing {
                let (lifted, rest) = plan_parts(&held.item.text, false);
                *title = lifted;
                *body = Markdown::parse(&rest, false);
                *writing = false;
            }
            if *verdict == PlanVerdict::Open {
                *verdict = PlanVerdict::Dismissed;
            }
        }
        AskRow::Questions { resolution, .. }
        | AskRow::Form { resolution, .. }
        | AskRow::Link { resolution, .. }
        | AskRow::Grant { resolution, .. } => {
            if *resolution == Resolution::Open {
                *resolution = Resolution::Dismissed;
            }
        }
    }
}

impl Row {
    /// The row with the pictures whose references do not say their size
    /// given it, where `size` knows any; None where it stands as it is.
    pub(super) fn sized(&self, size: impl Fn(&BlobRef) -> Option<(u32, u32)>) -> Option<Row> {
        let unsaid = |picture: &BlobRef| picture.width == 0 || picture.height == 0;
        let lacks = |picture: &BlobRef| unsaid(picture) && size(picture).is_some();
        let has = match &self.kind {
            RowKind::Prompt { text, .. }
            | RowKind::Prose { text, .. }
            | RowKind::AgentMessage { text, .. } => text.iter().any(|part| {
                matches!(part, ProsePart::Attachment(AttachmentView::Image(picture)) if lacks(picture))
            }),
            RowKind::Image { image, .. } => image.as_ref().is_some_and(lacks),
            _ => false,
        };
        if !has {
            return None;
        }
        let mut row = self.clone();
        let say = |picture: &mut BlobRef| {
            if let Some((width, height)) = size(picture) {
                (picture.width, picture.height) = (width, height);
            }
        };
        match &mut row.kind {
            RowKind::Prompt { text, .. }
            | RowKind::Prose { text, .. }
            | RowKind::AgentMessage { text, .. } => {
                let pictures = text.iter_mut().filter_map(|part| match part {
                    ProsePart::Attachment(AttachmentView::Image(picture)) => Some(picture),
                    _ => None,
                });
                pictures.for_each(say);
            }
            RowKind::Image { image, .. } => image.iter_mut().for_each(say),
            _ => {}
        }
        Some(row)
    }
}

/// The row kind as the item reports it.
fn reported_kind(state: &SessionState, held: &Held) -> (RowKind, Option<Decision>, bool) {
    use wire::claude_item::Kind as Claude;
    use wire::codex_item::Kind as Codex;
    let item = &held.item;
    let text = || chat_text(held, false);
    let plain = |kind| (kind, None, false);
    match &held.body {
        ItemBody::Claude(kind) => match kind {
            Claude::Prompt(prompt) if prompt.continuation => plain(continued()),
            Claude::Prompt(_) => plain(RowKind::Prompt {
                text: text(),
                steered: false,
            }),
            Claude::Steer(_) => plain(RowKind::Prompt {
                text: text(),
                steered: true,
            }),
            Claude::Message(m) => plain(prose(held, m.complete, false)),
            Claude::Thinking(t) => plain(thinking(state, held, t.complete)),
            Claude::Tool(tool) => claude_tool(state, held, tool),
            // A background job's notification: its launching call finished
            // as launched, so what the job said is the notification's text.
            Claude::Task(task) => plain(RowKind::Task {
                description: task.description.clone(),
                state: match task.state() {
                    wire::TaskState::Running => CallPhase::Running,
                    wire::TaskState::Failed => CallPhase::Failed,
                    wire::TaskState::Stopped => CallPhase::Cancelled,
                    _ => CallPhase::Succeeded,
                },
                result: held.item.text.clone(),
                exit_code: None,
            }),
            Claude::Status(_) => plain(RowKind::Hidden),
            Claude::Boundary(b) => plain(boundary(state, b)),
            Claude::AgentMessage(m) => plain(agent_message(state, held, m)),
            Claude::ApiError(e) => error(e),
            Claude::Slash(s) => plain(slash(held, s)),
            Claude::Unrecognized(u) => plain(unrecognized(u)),
            Claude::Plan(plan) => plain(plan_row(state, held, plan)),
            Claude::ModelSwitch(m) => plain(model_switch(m)),
            Claude::Compaction(c) => plain(compaction(c)),
            Claude::Ask(ask) => plain(ask_row(ask)),
        },
        ItemBody::Codex(kind) => match kind {
            Codex::CommandOutput(s) => plain(slash(held, s)),
            Codex::SafetyCheck(_) => plain(RowKind::Hidden),
            Codex::Prompt(prompt) if prompt.continuation => plain(continued()),
            Codex::Prompt(_) => plain(RowKind::Prompt {
                text: text(),
                steered: false,
            }),
            Codex::Steer(_) => plain(RowKind::Prompt {
                text: text(),
                steered: true,
            }),
            Codex::Message(m) => plain(prose(held, m.complete, false)),
            Codex::WorkingNote(m) => plain(prose(held, m.complete, true)),
            Codex::Plan(plan) => plain(plan_row(state, held, plan)),
            Codex::Reasoning(r) => {
                let text = if item.text.is_empty() {
                    r.summary.join("\n")
                } else {
                    item.text.clone()
                };
                plain(RowKind::Thinking {
                    text,
                    open: !r.complete,
                    duration_ms: thinking_duration(state, held, r.complete),
                })
            }
            Codex::Work(work) => codex_work(state, held, work),
            Codex::Boundary(b) => plain(boundary(state, b)),
            Codex::Compaction(c) => plain(compaction(c)),
            Codex::AgentMessage(m) => plain(agent_message(state, held, m)),
            Codex::Error(e) => error(e),
            Codex::Unrecognized(u) => plain(unrecognized(u)),
            Codex::Verdict(v) => plain(RowKind::AutoReview {
                status: v.status(),
                status_word: v.status_word.clone(),
                risk: v.risk.clone(),
                rationale: v.rationale.clone(),
                subject: v.item_key.clone(),
            }),
            Codex::Ask(ask) => plain(ask_row(ask)),
        },
        ItemBody::Acp(kind) => acp::kind_of(state, held, kind),
        ItemBody::Undecodable => plain(RowKind::Unrecognized {
            what: match wire::Kind::try_from(item.kind) {
                Ok(kind) => kind
                    .as_str_name()
                    .trim_start_matches("KIND_")
                    .to_ascii_lowercase(),
                Err(_) => format!("kind {}", item.kind),
            },
            summary: String::new(),
        }),
    }
}

/// An ask that is the work, drawn from its own item.
fn ask_row(item: &wire::AskItem) -> RowKind {
    use wire::ask_item::Ask;
    let closed = item.closed.clone().unwrap_or_default();
    let resolution = match item.closed.as_ref().map(|closed| closed.outcome()) {
        None => Resolution::Open,
        Some(wire::AskOutcome::Answered) => Resolution::Answered,
        Some(wire::AskOutcome::Declined) => Resolution::Declined,
        Some(wire::AskOutcome::Replied) => Resolution::Replied,
        Some(wire::AskOutcome::Cancelled) => Resolution::Cancelled,
        Some(wire::AskOutcome::Dismissed | wire::AskOutcome::Unspecified) => Resolution::Dismissed,
    };
    RowKind::Ask(match &item.ask {
        Some(Ask::Question(asked)) => {
            let answers: Vec<AnswerView> = closed
                .answers
                .iter()
                .map(|answer| AnswerView {
                    picked: answer
                        .picked
                        .iter()
                        .map(|label| lifted(label, "", "", false).label)
                        .collect(),
                    picked_runs: answer
                        .picked
                        .iter()
                        .map(|label| lifted(label, "", "", false).label_runs)
                        .collect(),
                    other: answer.other.clone(),
                    hidden: answer.hidden,
                    note: answer.note.clone(),
                    skipped: answer.picked.is_empty() && answer.other.is_none() && !answer.hidden,
                })
                .collect();
            AskRow::Questions {
                questions: asked.questions.iter().map(question).collect(),
                skipped: answers.iter().filter(|answer| answer.skipped).count() as u32,
                answers,
                reply: (!closed.reply.is_empty()).then_some(closed.reply),
                resolution,
            }
        }
        Some(Ask::Form(form)) => {
            let titled = crate::asks::form::form_fields(&form.schema_json);
            let title = |name: String| {
                titled
                    .iter()
                    .find(|field| field.name == name)
                    .map_or(name, |field| field.title.clone())
            };
            AskRow::Form {
                server: form.server.clone(),
                message: form.message.clone(),
                fields: closed.fields.into_iter().map(title).collect(),
                resolution,
            }
        }
        Some(Ask::Link(link)) => AskRow::Link {
            server: link.server.clone(),
            message: link.message.clone(),
            url: link.url.clone(),
            resolution,
        },
        Some(Ask::Access(access)) => AskRow::Grant {
            reason: access.reason.clone(),
            read: access.read.clone(),
            write: access.write.clone(),
            network: access.network,
            hosts: access.network_hosts.clone(),
            granted: closed.grant.map(|grant| Granted {
                read: grant.read,
                write: grant.write,
                network: grant.network,
                for_session: grant.for_session,
            }),
            resolution,
        },
        None => {
            return RowKind::Unrecognized {
                what: "ask".into(),
                summary: String::new(),
            };
        }
    })
}

/// A plan item: the plan is the item's text.
fn plan_row(state: &SessionState, held: &Held, plan: &wire::Plan) -> RowKind {
    let verdict = match plan.verdict() {
        wire::PlanVerdict::Undecided => PlanVerdict::Open,
        wire::PlanVerdict::Approved => PlanVerdict::Approved,
        wire::PlanVerdict::ApprovedSwitching => PlanVerdict::ApprovedSwitching,
        wire::PlanVerdict::SentBack => PlanVerdict::SentBack,
        // A verdict from a newer build reads as closed, never as a call to act.
        wire::PlanVerdict::Dismissed | wire::PlanVerdict::Unspecified => PlanVerdict::Dismissed,
    };
    let (title, body) = plan_parts(&held.item.text, !plan.complete);
    RowKind::Ask(AskRow::Plan {
        title,
        body: Markdown::parse(&body, !plan.complete),
        verdict,
        mode_name: permission_name(&state.agent_state().permissions, &plan.permission),
        mode: plan.permission.clone(),
        note: plan.note.clone(),
        writing: !plan.complete,
    })
}

/// A permission's name as the agent's catalogue gives it; empty where the
/// catalogue does not name it, so a client words the value itself.
pub(crate) fn permission_name(offered: &[wire::OfferedPermission], mode: &str) -> String {
    offered
        .iter()
        .find(|permission| !mode.is_empty() && permission.value == mode)
        .map(|permission| permission.display_name.clone())
        .unwrap_or_default()
}

/// A plan's title and body. An opening heading of any level is lifted out
/// as the title, unless it only says "Plan", which names nothing beyond
/// the plan's own landmark; the body is what follows it. While the first
/// line is still being written it may yet become a heading, so there is
/// no title yet and nothing of that line in the body.
pub(crate) fn plan_parts(text: &str, writing: bool) -> (Option<String>, String) {
    let text = text.trim_start_matches(['\n', '\r', ' ']);
    let (first, rest) = match text.split_once('\n') {
        Some(split) => split,
        None if writing && (text.is_empty() || text.starts_with('#')) => {
            return (None, String::new());
        }
        None => (text, ""),
    };
    let heading = first.trim_start();
    if !heading.starts_with('#') {
        return (None, text.to_owned());
    }
    let title = heading.trim_start_matches('#').trim();
    let named = !title.is_empty() && !title.eq_ignore_ascii_case("plan");
    (named.then(|| title.to_owned()), rest.to_owned())
}

/// A message's text and attachments as a row draws them, its words read
/// as markdown; `streaming` while it is still being written. Direction
/// controls are dropped from the text, so a name quoted in it reads the
/// same on every client and cannot turn the rest of the message around.
pub(super) fn chat_text(held: &Held, streaming: bool) -> Vec<ProsePart> {
    prose_parts(
        segments(
            &without_direction_controls(&held.item.text),
            &held.item.attachments,
            &held.item.input_id,
        ),
        streaming,
    )
}

/// A reply starts before its first words come. Until they do it takes no
/// row: an empty one still takes the space under a message, so what is above
/// it would move up for a frame or two and then settle back.
fn prose(held: &Held, complete: bool, working_note: bool) -> RowKind {
    let text = chat_text(held, !complete);
    let blank = |part: &ProsePart| matches!(part, ProsePart::Text(text) if text.blocks.is_empty());
    if text.iter().all(blank) {
        return RowKind::Hidden;
    }
    RowKind::Prose {
        text,
        streaming: !complete,
        working_note,
    }
}

fn thinking(state: &SessionState, held: &Held, complete: bool) -> RowKind {
    RowKind::Thinking {
        text: held.item.text.clone(),
        open: !complete,
        duration_ms: thinking_duration(state, held, complete),
    }
}

/// "Thought for 8s": the thinking item's time minus the item before it, or
/// when the calls before it were done, passing over Claude's status items. Claude records one as each
/// request goes out, and timing from it would leave out the time between
/// the person's prompt or the last tool result and that request. None when
/// the window does not hold the item before it, as above a running turn's
/// earlier work: timed from the nearest one held, the turn's prompt, a short
/// thought read as hours.
fn thinking_duration(state: &SessionState, held: &Held, complete: bool) -> Option<i64> {
    if !complete {
        return None;
    }
    let mut before = (0..held.item.order)
        .rev()
        .map_while(|order| state.transcript().at(order))
        .filter(|before| !is_status(before))
        .peekable();
    let last = before.peek()?.item.at_ms;
    // It thinks once the calls before it are done, which may have taken long,
    // or waited for the person.
    let calls = before.map_while(ended_at);
    let since = calls.fold(last, i64::max);
    Some(held.item.at_ms - since).filter(|ms| *ms > 0)
}

/// When a call was done; none for what is not one, or is not done.
fn ended_at(held: &Held) -> Option<i64> {
    match &held.body {
        ItemBody::Claude(wire::claude_item::Kind::Tool(tool)) => tool.ended_at_ms,
        ItemBody::Codex(wire::codex_item::Kind::Work(work)) => work.ended_at_ms,
        ItemBody::Acp(wire::acp_item::Kind::Tool(tool)) => tool.ended_at_ms,
        _ => None,
    }
}

fn is_status(held: &Held) -> bool {
    matches!(
        held.body,
        ItemBody::Claude(wire::claude_item::Kind::Status(_))
    )
}

fn compaction(c: &wire::Compaction) -> RowKind {
    RowKind::Compaction {
        tokens_before: c.tokens_before,
        tokens_after: c.tokens_after,
        automatic: c.automatic,
        idle: c.idle,
    }
}

fn error(e: &wire::ApiError) -> (RowKind, Option<Decision>, bool) {
    let gave_up = !e.will_retry;
    (
        RowKind::Error {
            error_kind: e.error_kind.clone(),
            message: e.message.clone(),
            attempts: e.attempt,
            gave_up,
        },
        None,
        gave_up,
    )
}

/// A boundary is drawn only where the chat above it no longer holds: a clear,
/// after which the agent remembers none of it, and a lost daemon. A start, a
/// resume, a restart, a fork or an exit carries on the same conversation, and
/// a rule across it for each said nothing the person acts on; how an exited
/// agent ended is the composer's to say. A compaction is drawn from its own
/// row beside the boundary.
fn draws(boundary: &wire::Boundary) -> bool {
    match boundary.kind() {
        BoundaryKind::Cleared | BoundaryKind::DaemonLost => true,
        BoundaryKind::Unspecified
        | BoundaryKind::Started
        | BoundaryKind::Compacted
        | BoundaryKind::Resumed
        | BoundaryKind::Forked
        | BoundaryKind::Restarted
        | BoundaryKind::Exited => false,
    }
}

/// A boundary that draws nothing, whatever the session's state.
pub(crate) fn only_marks(held: &Held) -> bool {
    use wire::{acp_item, claude_item, codex_item};
    match &held.body {
        ItemBody::Claude(claude_item::Kind::Boundary(b))
        | ItemBody::Codex(codex_item::Kind::Boundary(b))
        | ItemBody::Acp(acp_item::Kind::Boundary(b)) => !draws(b),
        _ => false,
    }
}

fn boundary(state: &SessionState, b: &wire::Boundary) -> RowKind {
    if !draws(b) {
        return RowKind::Hidden;
    }
    let exit = b.exit.as_ref();
    RowKind::Boundary {
        kind: b.kind(),
        cause: exit.map_or_else(String::new, |exit| {
            ui_state::exit_words(&state.provider_name(), exit)
        }),
    }
}

/// The prompt an agent was resumed with after the machine restarted under
/// its turn: nobody sent it, so it is drawn as the line saying the agent
/// carried on, not as the person's words.
fn continued() -> RowKind {
    RowKind::Boundary {
        kind: BoundaryKind::Resumed,
        cause: CONTINUED_WORDS.to_owned(),
    }
}

/// What the line over a continuation after a restart says, after the
/// boundary's own word.
pub const CONTINUED_WORDS: &str = "after the device restarted";

/// What the agent handed amux's tool that makes a web request with a key of
/// the person's, or the one that runs a command, and whether it is that;
/// where the item is a call of either.
fn key_request(held: &Held) -> Option<(bool, &[u8])> {
    let (server, tool, input) = match &held.body {
        ItemBody::Claude(wire::claude_item::Kind::Tool(tool)) => match read_input(tool).1 {
            Some(claude_tool_input::Of::Other(other)) => (&*tool.server, &*tool.name, &other.json),
            _ => return None,
        },
        ItemBody::Codex(wire::codex_item::Kind::Work(work)) => match &work.of {
            Some(wire::work::Of::Mcp(call)) => (&*call.server, &*call.tool, &call.arguments_json),
            _ => return None,
        },
        ItemBody::Acp(wire::acp_item::Kind::Tool(tool)) => {
            (wire::AMUX_TOOL_SERVER, &*tool.amux_tool, &tool.input_json)
        }
        _ => return None,
    };
    let runs = match tool {
        _ if server != wire::AMUX_TOOL_SERVER => return None,
        wire::REQUEST_WITH_SECRET_TOOL => false,
        wire::RUN_WITH_SECRET_TOOL => true,
        _ => return None,
    };
    Some((runs, input))
}

/// The row of what the agent asked to do with a key of the person's, which
/// its provider reports as a call like any other: `kind`.
fn asked_with_a_key(held: &Held, kind: &RowKind) -> Option<RowKind> {
    let (runs, input) = key_request(held)?;
    let input = std::str::from_utf8(input).ok()?;
    let result = match kind {
        RowKind::ToolCall { result, .. } | RowKind::Explore { result, .. } => result,
        _ => return None,
    };
    let result = match &held.body {
        ItemBody::Codex(_) => mcp_text(result),
        _ => result.clone(),
    };
    past::call(runs, input, phase_of(kind)?, result)
}

/// Said of a message to an agent whose sandbox does not reach the sender.
pub const CANNOT_ANSWER: &str = "can’t answer from its sandbox";

/// The words of a tool server's answer, which Codex keeps as it came.
fn mcp_text(answer: &str) -> String {
    let parsed = serde_json::from_str::<serde_json::Value>(answer).ok();
    let content = parsed
        .as_ref()
        .and_then(|answer| answer["content"].as_array());
    let Some(content) = content else {
        return answer.to_owned();
    };
    let words = content.iter().filter_map(|part| part["text"].as_str());
    words.collect::<Vec<_>>().join("\n")
}

fn agent_message(state: &SessionState, held: &Held, m: &wire::AgentMessage) -> RowKind {
    let approvals = state.agent().approvals.as_ref();
    let reading = approvals.map_or(&[][..], |approvals| &approvals.reading);
    if let Some(came) = past::came(m, &held.item.text, reading) {
        return came;
    }
    let from = match m.from.as_ref().and_then(|from| from.value.as_ref()) {
        Some(wire::sender::Value::Agent(agent)) => agent.name.clone(),
        Some(wire::sender::Value::Person(_)) | None => String::new(),
    };
    RowKind::AgentMessage {
        from,
        kind: m.kind(),
        text: chat_text(held, false),
        to: m.to.clone(),
        sent: m.send_state(),
        rejection: m.rejection.clone(),
        cannot_answer: m.cannot_answer && !m.to.is_empty(),
    }
}

fn slash(held: &Held, s: &wire::SlashOutput) -> RowKind {
    RowKind::SlashOutput {
        command: s.command.clone(),
        args: s.args.clone(),
        output: held.item.text.clone(),
    }
}

fn model_switch(m: &wire::ModelSwitch) -> RowKind {
    RowKind::ModelSwitch {
        to: m.to.clone(),
        reason: m.reason.clone(),
    }
}

fn unrecognized(u: &wire::Unrecognized) -> RowKind {
    RowKind::Unrecognized {
        what: u.fact_type.clone(),
        summary: u.summary.clone(),
    }
}

/// How many lines `text` holds, as `str::lines` counts them: each `\n`
/// ends one, and text after the last is one more. Counted by byte, since
/// it runs over every step's output whenever the chat's rows are built.
pub(crate) fn lines(text: &str) -> u32 {
    let ends = text.bytes().filter(|&byte| byte == b'\n').count();
    let open = usize::from(!text.is_empty() && !text.ends_with('\n'));
    u32::try_from(ends + open).unwrap_or(u32::MAX)
}

/// What the interpreter read from a call's input: what it names, and the
/// arm the views draw it by.
fn read_input(tool: &ClaudeToolCall) -> (&str, Option<&claude_tool_input::Of>) {
    tool.input.as_ref().map_or(("", None), |input| {
        (input.subject.as_str(), input.of.as_ref())
    })
}

/// What a step that only looks says about how it went: why it failed, or
/// what it found. A read found the file, which is not news on its row.
fn explore_result(verb: ExploreVerb, phase: CallPhase, outcome: &str) -> String {
    match phase {
        CallPhase::Failed => terminal_text(outcome).trim().to_owned(),
        CallPhase::Succeeded if verb != ExploreVerb::Read => {
            terminal_text(outcome).trim().to_owned()
        }
        _ => String::new(),
    }
}

/// What a command row keeps of its output: the last lines and the count.
/// Read from the end of the text without splitting the rest, so a long
/// output costs a count of its line ends.
struct Output {
    tail: Vec<String>,
    lines: u32,
}

fn command_output(text: &str) -> Output {
    Output {
        tail: output_tail(text),
        lines: lines(text),
    }
}

fn output_tail(text: &str) -> Vec<String> {
    let mut tail: Vec<String> = text
        .lines()
        .rev()
        .take(OUTPUT_TAIL_LINES)
        .map(str::to_owned)
        .collect();
    tail.reverse();
    tail
}

/// A file as a step names it: from the agent's folder where it is in it,
/// and one that came with a message by the name it had there. The agent
/// reads that one where amux keeps it, under a code.
fn file_named(state: &SessionState, path: &str) -> String {
    let kept = path.rsplit_once(['/', '\\']);
    let kept = kept.filter(|(folder, _)| folder.ends_with("blobs"));
    let hash = kept.and_then(|(_, code)| bytes_of(code));
    match hash.and_then(|hash| state.attached_name(&hash)) {
        Some(name) => name.to_owned(),
        None => within(&state.agent().folder, path),
    }
}

/// The bytes that hexadecimal digits say.
fn bytes_of(digits: &str) -> Option<Vec<u8>> {
    let digits = digits.as_bytes().chunks(2);
    digits
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

fn image_of(attachments: &[Attachment]) -> Option<BlobRef> {
    attachments
        .iter()
        .find_map(|attachment| match &attachment.of {
            Some(wire::attachment::Of::Image(blob)) => Some(blob.clone()),
            _ => None,
        })
}

/// Claude edits files and runs commands one after another, so a call written
/// after one that waits for the person has not begun, though its item says it
/// runs.
fn waits_its_turn(
    state: &SessionState,
    held: &Held,
    tool: &ClaudeToolCall,
    of: Option<&claude_tool_input::Of>,
) -> bool {
    use claude_tool_input::Of;
    let in_turn = matches!(of, Some(Of::Edit(_) | Of::Shell(_)));
    let asks = state.open_asks().iter();
    let mut asked = asks.filter_map(|ask| state.transcript().get(ask.item_key()));
    in_turn
        && tool.started_at_ms.is_none()
        && asked
            .any(|asked| asked.item.turn == held.item.turn && asked.item.order < held.item.order)
}

fn claude_tool(
    state: &SessionState,
    held: &Held,
    tool: &ClaudeToolCall,
) -> (RowKind, Option<Decision>, bool) {
    let decision = decision_view(tool.decision.as_ref(), &state.agent_state().permissions);
    let (named, of) = read_input(tool);
    let view = match call_phase(state, held, tool.state, decision.as_ref()) {
        CallPhase::Running if waits_its_turn(state, held, tool, of) => CallPhase::Pending,
        view => view,
    };
    let failed = view == CallPhase::Failed;
    // Paths in the agent's folder are named from it.
    let subject = file_named(state, named);
    let duration_ms = duration(claude_started(held, tool), tool.ended_at_ms);
    let kind = if !tool.server.is_empty() {
        amux_call(
            state,
            &tool.server,
            &tool.name,
            tool.amux_subagent.as_ref(),
            &tool.outcome_text,
            view,
        )
        .unwrap_or_else(|| RowKind::ToolCall {
            server: tool.server.clone(),
            tool: tool.name.clone(),
            fact: named.to_owned(),
            state: view,
            result: tool.outcome_text.clone(),
        })
    } else if let Some(verb) = explore_verb(tool.class) {
        RowKind::Explore {
            verb,
            subject,
            state: view,
            result: explore_result(verb, view, &tool.outcome_text),
        }
    } else {
        match of {
            Some(claude_tool_input::Of::Shell(shell)) if tool.background => RowKind::Background {
                command: named.to_owned(),
                description: shell.description.clone(),
                running: view.in_flight(),
                duration_ms,
            },
            Some(claude_tool_input::Of::Shell(shell)) => {
                let output = command_output(&terminal_text(&tool.outcome_text));
                RowKind::Command {
                    command: named.to_owned(),
                    description: shell.description.clone(),
                    state: view,
                    // Claude's shell result does not say its exit code.
                    exit_code: None,
                    output_trimmed: false,
                    output_tail: output.tail,
                    output_lines: output.lines,
                    duration_ms,
                }
            }
            Some(claude_tool_input::Of::Edit(edit)) if edit.write => {
                let content = edit
                    .replacements
                    .first()
                    .map_or(0, |write| lines(&write.new));
                let (change, (added, removed)) = match tool.created {
                    Some(true) => (FileChangeView::Created { lines: content }, (content, 0)),
                    Some(false) => (FileChangeView::Edited, claude_counts(tool, edit)),
                    None => (FileChangeView::Writing { lines: content }, (content, 0)),
                };
                RowKind::FileChange {
                    files: vec![FileRow {
                        path: subject,
                        change,
                        added,
                        removed,
                        line: tool.line,
                    }],
                    state: view,
                }
            }
            Some(claude_tool_input::Of::Edit(edit)) => {
                let (added, removed) = claude_counts(tool, edit);
                RowKind::FileChange {
                    files: vec![FileRow {
                        path: subject,
                        change: FileChangeView::Edited,
                        added,
                        removed,
                        line: tool.line,
                    }],
                    state: view,
                }
            }
            Some(claude_tool_input::Of::Subagent(_)) => RowKind::Subagent {
                description: named.to_owned(),
                continued: false,
                background: tool.background,
                state: view,
                answer: tool.outcome_text.clone(),
                duration_ms,
            },
            Some(claude_tool_input::Of::TaskList(_)) => RowKind::Hidden,
            // A SendMessage to a subagent it started: the call that
            // continues it, opening the same chat.
            _ if !tool.child_agent_id.is_empty() => RowKind::Subagent {
                description: named.to_owned(),
                continued: true,
                background: tool.background,
                state: view,
                answer: tool.outcome_text.clone(),
                duration_ms,
            },
            _ => RowKind::ToolCall {
                server: String::new(),
                tool: tool.name.clone(),
                fact: named.to_owned(),
                state: view,
                result: tool.outcome_text.clone(),
            },
        }
    };
    (kind, decision, failed)
}

/// amux's own calls that a person reads better as what they did than as
/// a tool call: an agent started, or a subagent stopped. Listing the fleet
/// or the hosts is the agent looking around, and hidden. None for any other call.
fn amux_call(
    session: &SessionState,
    server: &str,
    tool: &str,
    subagent: Option<&wire::AmuxSubagentCall>,
    result: &str,
    state: CallPhase,
) -> Option<RowKind> {
    if server != wire::AMUX_TOOL_SERVER {
        return None;
    }
    if matches!(tool, wire::AGENTS_TOOL | wire::HOSTS_TOOL) {
        return Some(RowKind::Hidden);
    }
    let subagent = subagent?;
    let action = match subagent.action() {
        wire::AmuxSubagentAction::Start => ChildAction::Start,
        wire::AmuxSubagentAction::StartTopLevel => ChildAction::StartTopLevel,
        wire::AmuxSubagentAction::Stop => ChildAction::Stop,
        wire::AmuxSubagentAction::Unspecified => return None,
    };
    // The agent it starts, by its provider's name as the caller's host
    // gives it, else the name amux knows it by, else as the call names
    // it; empty when it names none.
    let kind = session
        .host()
        .and_then(|host| host.provider(&subagent.provider))
        .map_or_else(
            || wire::agents::name_or_id(&subagent.provider).to_owned(),
            |offered| offered.name().to_owned(),
        );
    Some(RowKind::Child {
        action,
        name: subagent.name.clone(),
        host: subagent.host.clone(),
        kind,
        state,
        result: if state == CallPhase::Failed {
            result.to_owned()
        } else {
            String::new()
        },
    })
}

/// Added and removed lines: from the patch Claude reported when it gave
/// one, else from the replaced and replacing text.
fn claude_counts(tool: &ClaudeToolCall, edit: &wire::EditInput) -> (u32, u32) {
    if !tool.patch.is_empty() {
        let mut added = 0;
        let mut removed = 0;
        for line in tool.patch.iter().flat_map(|hunk| &hunk.lines) {
            match line.chars().next() {
                Some('+') => added += 1,
                Some('-') => removed += 1,
                _ => {}
            }
        }
        return (added, removed);
    }
    edit.replacements
        .iter()
        .fold((0, 0), |(added, removed), replacement| {
            (
                added + lines(&replacement.new),
                removed + lines(&replacement.old),
            )
        })
}

/// The verb a call that only looks is drawn with; none for one drawn its
/// own way.
fn explore_verb(class: i32) -> Option<ExploreVerb> {
    match wire::ToolClass::try_from(class) {
        Ok(wire::ToolClass::Read) => Some(ExploreVerb::Read),
        Ok(wire::ToolClass::Search) => Some(ExploreVerb::Search),
        Ok(wire::ToolClass::List) => Some(ExploreVerb::List),
        Ok(wire::ToolClass::Fetch) => Some(ExploreVerb::Fetch),
        Ok(wire::ToolClass::WebSearch) => Some(ExploreVerb::WebSearch),
        Ok(
            wire::ToolClass::Look | wire::ToolClass::Unspecified | wire::ToolClass::Consequential,
        )
        | Err(_) => None,
    }
}

fn codex_work(
    state: &SessionState,
    held: &Held,
    work: &wire::Work,
) -> (RowKind, Option<Decision>, bool) {
    use wire::work::Of;
    let decision = decision_view(work.decision.as_ref(), &state.agent_state().permissions);
    let view = call_phase(state, held, work.state, decision.as_ref());
    let failed = view == CallPhase::Failed;
    let duration_ms = duration(
        work.started_at_ms.unwrap_or(held.item.at_ms),
        work.ended_at_ms,
    );
    let kind = match (&work.of, explore_verb(work.class)) {
        (Some(Of::Command(command)), Some(verb)) => RowKind::Explore {
            verb,
            subject: command.command.clone(),
            state: view,
            result: explore_result(verb, view, &held.item.text),
        },
        (Some(Of::Command(command)), _)
            if ui_state::body::background_end(&held.item, &held.body) =>
        {
            RowKind::Task {
                description: command.command.clone(),
                state: view,
                result: output_tail(&terminal_text(&held.item.text)).join("\n"),
                exit_code: command.exit_code,
            }
        }
        (of, _) => match of {
            // Codex reports the command itself, which runs on after its
            // turn ends: the launch is over once that turn is.
            Some(Of::Command(command)) if command.background => RowKind::Background {
                command: command.command.clone(),
                description: String::new(),
                running: view.in_flight(),
                duration_ms,
            },
            Some(Of::Command(command)) => {
                let output = command_output(&terminal_text(&held.item.text));
                RowKind::Command {
                    command: command.command.clone(),
                    description: String::new(),
                    state: view,
                    exit_code: command.exit_code,
                    output_trimmed: command.output_dropped_bytes > 0,
                    output_tail: output.tail,
                    output_lines: output.lines,
                    duration_ms,
                }
            }
            Some(Of::FileChange(change)) => {
                // A patch that did not land wrote nothing: a file it would
                // have added is not said to be created.
                let landed = view.in_flight() || view == CallPhase::Succeeded;
                RowKind::FileChange {
                    files: change
                        .changes
                        .iter()
                        .map(|change| codex_file(&state.agent().folder, change, landed))
                        .collect(),
                    state: view,
                }
            }
            Some(Of::Mcp(call)) => {
                let result = if call.error.is_empty() {
                    String::from_utf8_lossy(&call.result_json).into_owned()
                } else {
                    call.error.clone()
                };
                amux_call(
                    state,
                    &call.server,
                    &call.tool,
                    call.amux_subagent.as_ref(),
                    &result,
                    view,
                )
                .unwrap_or_else(|| RowKind::ToolCall {
                    server: call.server.clone(),
                    tool: call.tool.clone(),
                    fact: call.subject.clone(),
                    state: view,
                    result,
                })
            }
            Some(Of::WebSearch(search)) => {
                let (verb, subject) = web_step(search);
                RowKind::Explore {
                    verb,
                    subject,
                    state: view,
                    result: explore_result(verb, view, &held.item.text),
                }
            }
            Some(Of::Image(image)) => RowKind::Image {
                image: image_of(&held.item.attachments),
                path: image.path.clone(),
                generated: image.generated,
            },
            // Waiting on, closing, interrupting or listing child threads is
            // the parent's bookkeeping on agents its spawns open; a spawn
            // from history that names no agent still draws.
            Some(Of::Collab(collab))
                if ui_state::opens(&held.body).is_some() || collab.tool == "spawnAgent" =>
            {
                let spawns = collab.tool == "spawnAgent";
                // A spawn that opens its child is named by the child's
                // title; the task Codex also puts on the call opens the
                // child's own chat. A follow-up says what it sent. Each
                // call returns at once while the child works on, so its
                // own time is not the child's.
                let named_by_child = spawns && ui_state::opens(&held.body).is_some();
                RowKind::Subagent {
                    description: if named_by_child {
                        String::new()
                    } else {
                        collab.prompt.clone()
                    },
                    continued: !spawns,
                    background: false,
                    state: view,
                    answer: String::new(),
                    duration_ms: None,
                }
            }
            Some(Of::Collab(_)) => RowKind::Hidden,
            None => RowKind::Unrecognized {
                what: "work".into(),
                summary: String::new(),
            },
        },
    };
    (kind, decision, failed)
}

/// What a Codex web step looked at: the page it opened, the words it
/// looked for within one, or what it searched the web for.
fn web_step(search: &wire::WebSearch) -> (ExploreVerb, String) {
    let verb = match search.action() {
        wire::WebAction::OpenPage => ExploreVerb::Fetch,
        wire::WebAction::FindInPage => ExploreVerb::Search,
        wire::WebAction::Search | wire::WebAction::Unspecified => ExploreVerb::WebSearch,
    };
    (verb, web_subject(search).to_owned())
}

/// A Codex file change as a row's file, named from the agent's folder
/// `folder`. One that did not `land` (failed, denied or cancelled) made no
/// file, so a file it would have added reads as a write that never
/// happened.
pub(crate) fn codex_file(folder: &str, change: &wire::FileChange, landed: bool) -> FileRow {
    let (added, removed) = counts(&change_hunks(change));
    let change_view =
        match FileChangeKind::try_from(change.kind).unwrap_or(FileChangeKind::Unspecified) {
            FileChangeKind::Add if landed => FileChangeView::Created { lines: added },
            FileChangeKind::Add => FileChangeView::Writing { lines: added },
            FileChangeKind::Delete => FileChangeView::Deleted,
            _ if !change.move_to.is_empty() => FileChangeView::Moved {
                to: within(folder, &change.move_to),
            },
            _ => FileChangeView::Edited,
        };
    FileRow {
        path: within(folder, &change.path),
        change: change_view,
        added,
        removed,
        line: change.line,
    }
}

/// A Codex file change's patch as hunks. Codex gives a file it adds or
/// deletes as the file's text, not as a diff, so each of its lines is added
/// or removed whole, in one hunk.
pub(crate) fn change_hunks(change: &wire::FileChange) -> Vec<PatchHunk> {
    let whole = |kind| {
        let lines: Vec<PatchLine> = change
            .patch
            .lines()
            .enumerate()
            .map(|(i, text)| PatchLine {
                number: Some(i as u32 + 1),
                kind,
                text: text.to_owned(),
            })
            .collect();
        if lines.is_empty() {
            Vec::new()
        } else {
            vec![PatchHunk { start: None, lines }]
        }
    };
    let diff = change.patch.lines().any(|line| line.starts_with("@@"));
    match FileChangeKind::try_from(change.kind).unwrap_or(FileChangeKind::Unspecified) {
        FileChangeKind::Add if !diff => whole(LineKind::Added),
        FileChangeKind::Delete if !diff => whole(LineKind::Removed),
        _ => unified_patch(&change.patch),
    }
}

/// Added and removed lines among hunks.
pub(crate) fn counts<'a>(hunks: impl IntoIterator<Item = &'a PatchHunk>) -> (u32, u32) {
    hunks
        .into_iter()
        .flat_map(|hunk| &hunk.lines)
        .fold((0, 0), |(added, removed), line| match line.kind {
            LineKind::Added => (added + 1, removed),
            LineKind::Removed => (added, removed + 1),
            LineKind::Context => (added, removed),
        })
}

/// One file's part of an edit ask's patch, as hunks. A file's own header
/// lines are not carried. Each client decides whether to draw a hunk's
/// start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct FilePatch {
    /// In a patch of several files, the file these hunks are in, named
    /// from the agent's folder, and what happens to it (added, deleted,
    /// moved or edited), with its counts, for the client to draw where its
    /// lines start. None in an edit of one file, which the card names
    /// already.
    #[uniffi(default = None)]
    pub file: Option<FileRow>,
    pub hunks: Vec<PatchHunk>,
}

/// The head of a landed file change: its first file's first lines, hunk
/// by hunk, and how many lines of that file's patch follow them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PatchHead {
    pub hunks: Vec<PatchHunk>,
    pub more: usize,
    /// The change went on past what the agent's texts kept: amux cut a
    /// change too long to send whole, so the patch ends short of it, as a
    /// command's trimmed output starts late.
    pub cut: bool,
}

impl PatchHead {
    /// Every line of the head, hunk after hunk.
    pub fn lines(&self) -> impl Iterator<Item = &PatchLine> {
        self.hunks.iter().flat_map(|hunk| &hunk.lines)
    }
}

/// The first `max` lines of the patch a landed file change made, for a
/// chat to show under its row; None for a row that changed no file, has
/// not landed, or carries no patch.
pub fn patch_head(state: &SessionState, key: &Key, max: usize) -> Option<PatchHead> {
    let held = state.transcript().get(key)?;
    let mut cut = false;
    let hunks = match &held.body {
        ItemBody::Claude(wire::claude_item::Kind::Tool(tool)) => {
            if !succeeded(tool.state) {
                return None;
            }
            claude_patch(tool)?
        }
        ItemBody::Codex(wire::codex_item::Kind::Work(work)) => {
            if !succeeded(work.state) {
                return None;
            }
            match &work.of {
                Some(wire::work::Of::FileChange(change)) => {
                    let change = change.changes.first()?;
                    cut = change.truncated;
                    change_hunks(change)
                }
                _ => return None,
            }
        }
        ItemBody::Acp(wire::acp_item::Kind::Tool(tool)) => {
            if !succeeded(tool.state) {
                return None;
            }
            cut = tool.diffs.first().is_some_and(|diff| diff.truncated);
            acp::patch(tool)?
        }
        _ => return None,
    };
    let total: usize = hunks.iter().map(|hunk| hunk.lines.len()).sum();
    if total == 0 {
        return None;
    }
    let mut left = max;
    let hunks = hunks
        .into_iter()
        .map_while(|mut hunk| {
            if left == 0 {
                return None;
            }
            hunk.lines.truncate(left);
            left -= hunk.lines.len();
            Some(hunk)
        })
        .filter(|hunk| !hunk.lines.is_empty())
        .collect();
    Some(PatchHead {
        hunks,
        more: total.saturating_sub(max),
        cut,
    })
}

fn claude_patch(tool: &ClaudeToolCall) -> Option<Vec<PatchHunk>> {
    let (_, Some(claude_tool_input::Of::Edit(edit))) = read_input(tool) else {
        return None;
    };
    if !tool.patch.is_empty() {
        return Some(
            tool.patch
                .iter()
                .map(|hunk| {
                    let (mut old, mut new) = (Some(hunk.old_start), Some(hunk.new_start));
                    PatchHunk {
                        start: Some(HunkStart {
                            old: hunk.old_start,
                            new: hunk.new_start,
                        }),
                        lines: hunk
                            .lines
                            .iter()
                            .map(|line| numbered(line, &mut old, &mut new))
                            .collect(),
                    }
                })
                .collect(),
        );
    }
    if edit.write {
        let content = edit.replacements.first().map_or("", |write| &write.new);
        return Some(vec![PatchHunk {
            start: None,
            lines: content
                .lines()
                .enumerate()
                .map(|(i, text)| PatchLine {
                    number: Some(i as u32 + 1),
                    kind: LineKind::Added,
                    text: text.to_owned(),
                })
                .collect(),
        }]);
    }
    Some(replaced_hunks(edit))
}

/// What a Claude edit replaces and writes, as unnumbered hunks, one for
/// each replacement, since each is a place of its own in the file: the
/// replaced text removed, then its replacement added. There is no file to
/// number them against.
pub(crate) fn replaced_hunks(edit: &wire::EditInput) -> Vec<PatchHunk> {
    edit.replacements
        .iter()
        .map(|replacement| PatchHunk {
            start: None,
            lines: replacement_lines(replacement),
        })
        .filter(|hunk| !hunk.lines.is_empty())
        .collect()
}

/// One replacement's lines: the replaced text removed, then its
/// replacement added.
fn replacement_lines(replacement: &wire::Replacement) -> Vec<PatchLine> {
    [
        (&replacement.old, LineKind::Removed),
        (&replacement.new, LineKind::Added),
    ]
    .into_iter()
    .flat_map(|(text, kind)| {
        text.lines().map(move |text| PatchLine {
            number: None,
            kind,
            text: text.to_owned(),
        })
    })
    .collect()
}

/// One patch line, numbered from the running old and new positions.
fn numbered(line: &str, old: &mut Option<u32>, new: &mut Option<u32>) -> PatchLine {
    let (kind, text) = match line.chars().next() {
        Some('+') => (LineKind::Added, &line[1..]),
        Some('-') => (LineKind::Removed, &line[1..]),
        Some(' ') => (LineKind::Context, &line[1..]),
        _ => (LineKind::Context, line),
    };
    let number = if kind == LineKind::Removed {
        *old
    } else {
        *new
    };
    let step = |at: &mut Option<u32>| {
        if let Some(at) = at.as_mut() {
            *at += 1;
        }
    };
    match kind {
        LineKind::Removed => step(old),
        LineKind::Added => step(new),
        LineKind::Context => {
            step(old);
            step(new);
        }
    }
    PatchLine {
        number,
        kind,
        text: text.to_owned(),
    }
}

/// A unified diff's hunks, their lines numbered from each hunk's header. A
/// file's header lines ("--- ", "+++ ", "index " and the rest) come only
/// outside a hunk: inside one, the header's counts say how many lines are
/// the hunk's, so a removed "-- comment" or an added "++i" is a line of
/// the patch. A hunk header without counts runs to the next header, and
/// has no start. Every header, and every file's `diff --git` line, starts
/// a hunk; lines before the first form one of their own.
pub(crate) fn unified_patch(patch: &str) -> Vec<PatchHunk> {
    let mut hunks = vec![PatchHunk {
        start: None,
        lines: Vec::new(),
    }];
    let (mut old, mut new) = (None, None);
    // Lines each side of the open hunk still holds, from its header.
    let (mut old_left, mut new_left) = (0u32, 0u32);
    let mut uncounted = false;
    fn push(hunks: &mut [PatchHunk], line: PatchLine) {
        hunks
            .last_mut()
            .expect("one hunk at least")
            .lines
            .push(line);
    }
    for line in patch.lines() {
        if line.starts_with('\\') {
            continue;
        }
        if old_left > 0 || new_left > 0 {
            match line.chars().next() {
                Some('-') => old_left = old_left.saturating_sub(1),
                Some('+') => new_left = new_left.saturating_sub(1),
                _ => {
                    old_left = old_left.saturating_sub(1);
                    new_left = new_left.saturating_sub(1);
                }
            }
            push(&mut hunks, numbered(line, &mut old, &mut new));
            continue;
        }
        if let Some(header) = line.strip_prefix("@@") {
            let range = |sign: char| {
                let range = header
                    .split_whitespace()
                    .find_map(|part| part.strip_prefix(sign))?;
                let mut parts = range.split(',');
                let start = parts.next()?.parse().ok()?;
                let count = parts.next().map_or(Some(1), |count| count.parse().ok())?;
                Some((start, count))
            };
            let (from, to) = (range('-'), range('+'));
            (old, new) = (from.map(|(start, _)| start), to.map(|(start, _)| start));
            (old_left, new_left) = (
                from.map_or(0, |(_, count)| count),
                to.map_or(0, |(_, count)| count),
            );
            uncounted = from.is_none() || to.is_none();
            hunks.push(PatchHunk {
                start: from
                    .zip(to)
                    .map(|((old, _), (new, _))| HunkStart { old, new }),
                lines: Vec::new(),
            });
            continue;
        }
        if line.starts_with("diff --git") {
            uncounted = false;
            (old, new) = (None, None);
            hunks.push(PatchHunk {
                start: None,
                lines: Vec::new(),
            });
            continue;
        }
        if !uncounted
            && (line.starts_with("index ")
                || line.starts_with("--- ")
                || line.starts_with("+++ ")
                || line.starts_with("new file")
                || line.starts_with("deleted file"))
        {
            continue;
        }
        push(&mut hunks, numbered(line, &mut old, &mut new));
    }
    hunks.retain(|hunk| !hunk.lines.is_empty());
    hunks
}

/// The new file's line a file's first change lands on: an added line's
/// own, or for a removal the new-side line where it was, counting from its
/// hunk's start past the context before it.
pub(crate) fn first_change(hunks: &[PatchHunk]) -> Option<u32> {
    for hunk in hunks {
        let mut at = hunk.start.map(|start| start.new);
        for line in &hunk.lines {
            match line.kind {
                LineKind::Added => return line.number.or(at).map(|n| n.max(1)),
                LineKind::Removed => return at.map(|n| n.max(1)),
                LineKind::Context => at = line.number.map(|n| n + 1),
            }
        }
    }
    None
}

/// The file an attachment in a chat refers to.
pub(crate) fn file_of(view: &AttachmentView) -> Option<&BlobRef> {
    match view {
        AttachmentView::Image(file) | AttachmentView::Video(file) | AttachmentView::File(file) => {
            Some(file)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commands_output_is_counted_and_cut_as_its_lines_read() {
        for text in [
            "",
            "\n",
            "a",
            "a\n",
            "a\n\nb",
            "a\r\nb\r\n",
            "\n\n\n",
            "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13\n14",
        ] {
            let all: Vec<&str> = text.lines().collect();
            let output = command_output(text);
            assert_eq!(output.lines as usize, all.len(), "{text:?}");
            assert_eq!(
                output.tail,
                all[all.len().saturating_sub(OUTPUT_TAIL_LINES)..].to_vec(),
                "{text:?}"
            );
        }
    }

    fn line(number: u32, kind: LineKind, text: &str) -> PatchLine {
        PatchLine {
            number: Some(number),
            kind,
            text: text.to_owned(),
        }
    }

    /// Inside a hunk its header's counts say which lines are the patch's,
    /// so a removed SQL comment and an added increment are lines of it, not
    /// a file's header lines; the file's own headers before it are dropped.
    #[test]
    fn a_patch_keeps_lines_that_look_like_file_headers_inside_its_hunks() {
        let patch = "--- a/q.sql\n+++ b/q.sql\n@@ -3,3 +3,3 @@\n select 1;\n--- old note\n+++i;\n select 2;\n";
        let hunks = unified_patch(patch);
        assert_eq!(
            hunks,
            vec![PatchHunk {
                start: Some(HunkStart { old: 3, new: 3 }),
                lines: vec![
                    line(3, LineKind::Context, "select 1;"),
                    line(4, LineKind::Removed, "-- old note"),
                    line(4, LineKind::Added, "++i;"),
                    line(5, LineKind::Context, "select 2;"),
                ],
            }]
        );
        assert_eq!(counts(&hunks), (1, 1));
        assert_eq!(first_change(&hunks), Some(4), "past the hunk's context");
    }

    /// Every hunk header starts a hunk of its own, one without counts
    /// too, and so does each file of a patch: no two places in a file, or
    /// two files, share one.
    #[test]
    fn every_hunk_header_and_file_starts_a_hunk() {
        let patch = "@@ -1 +1 @@\n-a\n+b\n@@\n+c\n@@\n+d\ndiff --git a/e b/e\n+e\n";
        let hunks = unified_patch(patch);
        let shape: Vec<(Option<HunkStart>, Vec<&str>)> = hunks
            .iter()
            .map(|hunk| {
                let texts = hunk.lines.iter().map(|line| line.text.as_str()).collect();
                (hunk.start, texts)
            })
            .collect();
        assert_eq!(
            shape,
            vec![
                (Some(HunkStart { old: 1, new: 1 }), vec!["a", "b"]),
                (None, vec!["c"]),
                (None, vec!["d"]),
                (None, vec!["e"]),
            ]
        );
    }

    /// Each of a Claude edit's replacements is a place of its own in the
    /// file, so each is its own hunk.
    #[test]
    fn each_replacement_of_a_claude_edit_is_its_own_hunk() {
        let edit = wire::EditInput {
            replacements: vec![
                wire::Replacement {
                    old: "a".into(),
                    new: "/* b".into(),
                },
                wire::Replacement {
                    old: "c".into(),
                    new: "d".into(),
                },
            ],
            ..Default::default()
        };
        let hunks = replaced_hunks(&edit);
        let texts: Vec<Vec<(LineKind, &str)>> = hunks
            .iter()
            .map(|hunk| {
                hunk.lines
                    .iter()
                    .map(|line| (line.kind, line.text.as_str()))
                    .collect()
            })
            .collect();
        assert_eq!(
            texts,
            vec![
                vec![(LineKind::Removed, "a"), (LineKind::Added, "/* b")],
                vec![(LineKind::Removed, "c"), (LineKind::Added, "d")],
            ]
        );
        assert!(hunks.iter().all(|hunk| hunk.start.is_none()));
        assert_eq!(counts(&hunks), (2, 2));
    }

    #[test]
    fn a_plan_lifts_an_opening_heading_that_names_it() {
        let parts = |text, writing| plan_parts(text, writing);
        assert_eq!(
            parts("\n## Ship it\n\n- one", false),
            (Some("Ship it".to_owned()), "\n- one".to_owned())
        );
        // "Plan" names nothing the landmark does not.
        assert_eq!(parts("# Plan\n- one", false), (None, "- one".to_owned()));
        assert_eq!(parts("- one", false), (None, "- one".to_owned()));
        // A first line still being written may yet be a heading.
        assert_eq!(parts("## Shi", true), (None, String::new()));
        assert_eq!(parts("Do", true), (None, "Do".to_owned()));
        assert_eq!(
            parts("# Ship it", false),
            (Some("Ship it".to_owned()), String::new())
        );
    }
}

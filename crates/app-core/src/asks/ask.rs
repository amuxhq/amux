//! The ask card: one anatomy for every kind. The head ask with its count,
//! the subject verbatim, the body variant, and choices stated as outcomes.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ui_format::markdown::{InlineRun, Markdown, inline_runs};
use ui_format::text::within;
use ui_state::{InputState, OpenAsk, Refusal, SessionState};
use wire::{ClaudeAnswer, CodexAnswer, CodexDecision, claude_answer, claude_ask, codex_ask};

use crate::asks::form::{FormField, form_fields};
use crate::feed::rows::{
    FilePatch, change_hunks, codex_file, counts, first_change, plan_parts, replaced_hunks,
};

#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
pub struct AskCard {
    pub kind: wire::Kind,
    /// What an answer names.
    pub key: String,
    /// The item the ask points at: the call it would let run, or the row of
    /// an ask that is the work.
    pub item_key: String,
    /// "1 of 3" when asks are queued.
    pub position: u32,
    pub count: u32,
    pub body: AskBody,
    /// The likely choice first. Only what this agent offers.
    pub choices: Vec<Choice>,
    /// The person may reply in their own words instead of answering
    /// whatever the ask is (an ACP agent's): the turn is cancelled, which
    /// closes the ask, and the words go as the next prompt. The card's
    /// refusal takes them as its note, and [`reply_answer`] sends them on
    /// their own.
    pub reply_instead: bool,
    /// Stopping interrupts a running turn. Codex proposes a plan as its
    /// turn ends, so with its plan open there is no turn to stop.
    pub stops_turn: bool,
    /// Approving must be deliberate: a keyboard view opens the card on its
    /// refusal and takes no digit shortcut, and nothing pre-selects
    /// approve.
    pub default_to_no: bool,
    pub state: CardState,
}

/// Where the card is after the person acts. Stop is in the menu while a
/// turn runs: it is the interrupt, and the agent stays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum CardState {
    Open,
    /// Shrunk to one line until the agent confirms.
    Sending,
    /// The card is back, with why the answer was refused.
    Rejected(Refusal),
    /// The connection dropped before a reply: resend or discard.
    NotConfirmed,
    /// The agent exited with the ask open.
    Dismissed,
}

/// A file later sandboxes get, and what is said of what goes into it.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Record)]
pub struct FileAdds {
    pub path: String,
    pub said: Vec<InlineRun>,
}

#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Enum)]
pub enum AskBody {
    Command {
        command: String,
        /// Where the command runs, in full, only when that is not the
        /// agent's own folder: there it says nothing the chat's title does
        /// not, and elsewhere it is part of what is being allowed.
        cwd: String,
        reason: String,
        description: String,
    },
    /// The patch, file by file and each file as its hunks, and the new
    /// file's line its first change lands on when the patch says (a Claude
    /// edit's does not: it is only the text replaced and the text
    /// replacing it).
    Edit {
        path: String,
        files: u32,
        added: u32,
        removed: u32,
        patch: Vec<FilePatch>,
        line: Option<u32>,
        reason: String,
        /// Whether the file is new: true "Wants to create", false "Wants
        /// to edit". None for a write that may do either: Claude says
        /// which only once it is done ("Wants to write").
        created: Option<bool>,
    },
    /// A tool call. Its arguments are the input, each by its name on a line
    /// of its own, except for Claude's web fetch and web search, whose arguments are the
    /// address it would fetch or the words it would search for, as Claude's
    /// own dialog shows them.
    Tool {
        server: String,
        tool: String,
        arguments: String,
    },
    Question(Vec<QuestionView>),
    /// The plan's title and body, as its row has them.
    Plan {
        title: Option<String>,
        body: Markdown,
    },
    Form {
        server: String,
        message: String,
        /// The schema's fields, in the order the server wrote them.
        fields: Vec<FormField>,
    },
    Link {
        server: String,
        message: String,
        url: String,
        /// The page is on the agent's own machine (`localhost`), so the
        /// link opens only in a browser there.
        local_page: bool,
    },
    Access {
        reason: String,
        read: Vec<String>,
        write: Vec<String>,
        network: bool,
        hosts: Vec<String>,
    },
    /// How an agent in a sandbox proposes its repository is set up, from now
    /// on and for every new sandbox. amux asks it, and the agent works on
    /// meanwhile.
    SetUp {
        /// What is asked, and what comes of a yes.
        title: String,
        about: String,
        /// As its person calls it: `shop`.
        repository: String,
        /// It changes the setup there is, and the files show only what
        /// changes. Otherwise they are whole, and nothing in them is marked.
        changes: bool,
        /// The agent's words: what it does, and what won't work.
        summary: String,
        /// Its file and what changes in it, as an edit has them; with two
        /// files the path is empty, and the patch names each.
        path: String,
        added: u32,
        removed: u32,
        patch: Vec<FilePatch>,
        /// What it adds to files Git does not have: names, and never values.
        /// This may be all it proposes.
        adds: Vec<FileAdds>,
        /// Said where a stranger wrote what the chat works on; else empty.
        warning: Vec<InlineRun>,
    },
    /// Something that takes a key the agent must not see. amux asks it, and
    /// the agent works on meanwhile. What it is for is the view's
    /// [`KeyView`](crate::approvals::KeyView).
    Key {
        title: String,
        /// The agent's words.
        why: String,
    },
    /// An ask this build cannot read, one a newer protocol added: the only
    /// way out is Stop.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct QuestionView {
    pub header: String,
    pub question: String,
    /// The header and the question as their inline markdown reads.
    pub header_runs: Vec<InlineRun>,
    pub question_runs: Vec<InlineRun>,
    pub multi_select: bool,
    pub options: Vec<OptionView>,
    /// "Something else…" is always last when offered.
    pub allow_other: bool,
    /// Typed answers are hidden, and the row later says "answered (hidden)".
    pub secret: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct OptionView {
    /// "(Recommended)" lifted out into `recommended`.
    pub label: String,
    pub description: String,
    pub preview: String,
    pub recommended: bool,
    /// The label and the description as their inline markdown reads.
    pub label_runs: Vec<InlineRun>,
    pub description_runs: Vec<InlineRun>,
}

/// One choice, stated as what happens, with the answer it sends.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Choice {
    pub outcome: ChoiceOutcome,
    pub primary: bool,
    /// The person may add a note that goes back to the agent.
    pub takes_note: bool,
    /// The choice turns the agent down ([`ChoiceOutcome::refuses`]), so a
    /// client sets it apart from the choices that let it go on.
    pub refuses: bool,
    #[serde(skip)]
    pub answer: Answer,
}

/// UniFFI record projection of [`Choice`] without the Rust-only `answer` payload.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ChoiceView {
    pub outcome: ChoiceOutcome,
    pub primary: bool,
    pub takes_note: bool,
    pub refuses: bool,
}

uniffi::custom_type!(Choice, ChoiceView, {
    lower: |choice| ChoiceView {
        outcome: choice.outcome,
        primary: choice.primary,
        takes_note: choice.takes_note,
        refuses: choice.refuses,
    },
    try_lift: |_view| Err(uniffi::deps::anyhow::anyhow!(
        "Choice is read-only and cannot be lifted from foreign code"
    )),
});

impl Choice {
    /// A choice that is not the likely one and takes no note.
    pub fn new(outcome: ChoiceOutcome, answer: Answer) -> Self {
        Self {
            refuses: outcome.refuses(),
            outcome,
            primary: false,
            takes_note: false,
            answer,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum ChoiceOutcome {
    AllowOnce,
    /// "Always allow cargo test in this project": what, and for how long.
    AllowAlways {
        subjects: Vec<String>,
        directories: Vec<String>,
        /// The permission it switches to, by its value; empty when none.
        mode: String,
        /// That permission by the catalogue's name; empty when the
        /// catalogue does not name it.
        mode_name: String,
        scope: Scope,
    },
    AllowForSession,
    /// Codex: the exact command prefix it would allow.
    AllowSimilar {
        prefix: Vec<String>,
    },
    AllowNetwork {
        hosts: Vec<String>,
    },
    /// Deny and let it carry on.
    Deny,
    DenyAndStop,
    /// Approve the plan; with a `mode`, switching to that permission, which
    /// `mode_name` names as the agent's catalogue does.
    ApprovePlan {
        mode: String,
        mode_name: String,
    },
    SendBack,
    /// An option the agent offered in its own words, for what it decides
    /// itself: an ACP agent's "always" options, which it keeps as long as
    /// it chooses, and an option of a kind this build does not know.
    /// `refuses` says it turns the call down.
    Offered {
        name: String,
        refuses: bool,
    },
    Submit,
    Decline,
    OpenLink,
    GrantForTurn,
    GrantForSession,
    /// New sandboxes are set up this way.
    UseSetUp,
    /// The same, and the agent opens a pull request with it.
    UseSetUpAndOpenPullRequest,
    DontUseSetUp,
    /// The agent may read a website with the person's key, until it is done.
    /// `label` says what the device then asks the person for.
    AllowKey {
        label: String,
    },
    /// The same, and nothing that waits to change something there is sent.
    AllowKeyToRead,
    /// What the card shows is sent with the key.
    SendWithKey,
    /// The command that the card shows is run with the key.
    RunWithKey,
    /// No key is used. The agent may ask again.
    NotNow,
}

impl ChoiceOutcome {
    /// Whether the choice turns the agent down: a denial, with or without
    /// stopping, a declined form or link, a plan sent back, or an option the
    /// agent offered that it marks as refusing. Every client reads this
    /// through [`Choice::refuses`] rather than deciding it again.
    pub fn refuses(&self) -> bool {
        match self {
            Self::Offered { refuses, .. } => *refuses,
            Self::Deny
            | Self::DenyAndStop
            | Self::Decline
            | Self::SendBack
            | Self::DontUseSetUp
            | Self::NotNow => true,
            Self::AllowOnce
            | Self::AllowAlways { .. }
            | Self::AllowForSession
            | Self::AllowSimilar { .. }
            | Self::AllowNetwork { .. }
            | Self::ApprovePlan { .. }
            | Self::Submit
            | Self::OpenLink
            | Self::GrantForTurn
            | Self::GrantForSession
            | Self::UseSetUp
            | Self::UseSetUpAndOpenPullRequest
            | Self::AllowKey { .. }
            | Self::AllowKeyToRead
            | Self::SendWithKey
            | Self::RunWithKey => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum Scope {
    Session,
    /// This project, for this person.
    Project,
    /// This project, shared with everyone who works on it.
    ProjectShared,
    /// Every project.
    User,
    Other(String),
}

/// The answer body a choice sends; [`answer_input`] puts it in an input.
/// It stays on this side of the phone bridge: the phone names a choice by
/// its position and the answer is rebuilt here. Its ask key is filled in
/// from the card when it is sent.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Claude(ClaudeAnswer),
    Codex(CodexAnswer),
    /// Any ACP agent's. One with nothing in it (a question answer, which no
    /// ACP ask takes) sends nothing.
    Acp(wire::AcpAnswer),
    /// What becomes of a proposed setup. This device keeps it: the agent is
    /// sent nothing.
    SetUp(wire::SetUpAnswer),
    /// Of a key that is asked for. It is made of what the card holds when it
    /// is given, and goes to the agent's host.
    Key,
}

/// The head ask, or None when nothing is open or, before CaughtUp, when the
/// entry does not say needs_you.
pub fn ask_card(state: &SessionState) -> Option<AskCard> {
    let asks = state.open_asks();
    let head = asks.first()?;
    let ((mut body, choices), rules) = match head {
        OpenAsk::Claude(ask) => (
            claude(state, ask, &state.agent_state().permissions),
            Rules::claude(ask),
        ),
        OpenAsk::Codex(ask) => (codex(state, ask), Rules::codex(ask)),
        OpenAsk::Acp(ask) => (acp(state, ask), Rules::acp()),
    };
    if let AskBody::Edit { path, .. } = &mut body {
        *path = within(&state.agent().folder, path);
    }
    let card_state = if state.asks_dismissed() {
        CardState::Dismissed
    } else {
        match state.answering(head.key()).map(|sent| &sent.state) {
            Some(InputState::Sent | InputState::Settled | InputState::Queued) => CardState::Sending,
            Some(InputState::Rejected(reason)) => CardState::Rejected(reason.clone()),
            Some(InputState::Uncertain) => CardState::NotConfirmed,
            None => CardState::Open,
        }
    };
    // An ask this build cannot read offers only Stop: a reply instead would
    // answer something the person was never shown.
    let reply_instead = rules.reply_instead && !matches!(body, AskBody::Unknown);
    Some(AskCard {
        kind: state.kind(),
        key: head.key().to_owned(),
        item_key: head.item_key().to_owned(),
        position: 1,
        count: asks.len() as u32,
        body,
        choices,
        reply_instead,
        stops_turn: rules.stops_turn,
        default_to_no: rules.default_to_no,
        state: card_state,
    })
}

/// How the card may be answered, as each kind's ask says it, read where
/// that ask is decoded: what the ask carries where it says (a permission
/// that must be refused by default), and what holds of every ask of its
/// protocol where it does not.
struct Rules {
    reply_instead: bool,
    stops_turn: bool,
    default_to_no: bool,
}

impl Rules {
    fn claude(ask: &wire::ClaudeAsk) -> Self {
        Self {
            // Claude takes words instead only of a question, in its
            // answer's own reply.
            reply_instead: false,
            stops_turn: true,
            default_to_no: matches!(&ask.body,
                Some(claude_ask::Body::Permission(permission)) if permission.default_to_no),
        }
    }

    fn codex(ask: &wire::CodexAsk) -> Self {
        Self {
            reply_instead: false,
            // Codex proposes its plan as its turn ends, so with the plan
            // open there is no turn to stop.
            stops_turn: !matches!(&ask.body, Some(codex_ask::Body::Plan(_))),
            default_to_no: false,
        }
    }

    fn acp() -> Self {
        Self {
            // ACP answers every ask the agent makes, so cancelling the turn
            // closes any of them: words instead go as the next prompt.
            reply_instead: true,
            stops_turn: true,
            default_to_no: false,
        }
    }
}

fn choice(outcome: ChoiceOutcome, answer: Answer) -> Choice {
    // Only Claude's deny and plan send-back carry a note back to the agent.
    let takes_note = match &answer {
        Answer::Claude(ClaudeAnswer { of: Some(of), .. }) => match of {
            claude_answer::Of::Permission(permission) => {
                matches!(permission.of, Some(wire::permission_answer::Of::Deny(_)))
            }
            claude_answer::Of::Plan(plan) => plan.choice() == wire::PlanChoice::KeepPlanning,
            _ => false,
        },
        Answer::Codex(CodexAnswer {
            of: Some(wire::codex_answer::Of::Plan(plan)),
            ..
        }) => plan.choice() == wire::PlanChoice::KeepPlanning,
        _ => false,
    };
    Choice {
        takes_note,
        ..Choice::new(outcome, answer)
    }
}

fn claude_answer(of: claude_answer::Of) -> Answer {
    Answer::Claude(ClaudeAnswer {
        of: Some(of),
        ..Default::default()
    })
}

fn permission(of: wire::permission_answer::Of) -> Answer {
    claude_answer(claude_answer::Of::Permission(wire::PermissionAnswer {
        of: Some(of),
    }))
}

fn claude(
    state: &SessionState,
    ask: &wire::ClaudeAsk,
    offered: &[wire::OfferedPermission],
) -> (AskBody, Vec<Choice>) {
    use wire::permission_answer::Of as P;
    let (body, mut choices) = match &ask.body {
        Some(claude_ask::Body::Permission(p)) => {
            let body = permission_body(p);
            let mut choices = vec![choice(
                ChoiceOutcome::AllowOnce,
                permission(P::Allow(wire::PermissionAllow { scope: None })),
            )];
            for (index, grant) in p.scopes.iter().enumerate() {
                let mode = grant.mode.clone().unwrap_or_default();
                choices.push(choice(
                    ChoiceOutcome::AllowAlways {
                        subjects: grant.rules.iter().map(|rule| lift_rule(rule)).collect(),
                        directories: grant.directories.clone(),
                        mode_name: offered
                            .iter()
                            .find(|permission| permission.value == mode)
                            .map(|permission| permission.display_name.clone())
                            .unwrap_or_default(),
                        mode,
                        scope: scope_of(grant),
                    },
                    permission(P::Allow(wire::PermissionAllow {
                        scope: Some(index as u32),
                    })),
                ));
            }
            let deny = |stop| {
                permission(P::Deny(wire::PermissionDeny {
                    note: String::new(),
                    stop,
                }))
            };
            choices.push(choice(ChoiceOutcome::Deny, deny(false)));
            choices.push(choice(ChoiceOutcome::DenyAndStop, deny(true)));
            (body, choices)
        }
        Some(claude_ask::Body::Question(q)) => (
            AskBody::Question(q.questions.iter().map(question).collect()),
            vec![],
        ),
        Some(claude_ask::Body::Plan(plan)) => plan_card(state, &ask.item_key, plan, |plan| {
            claude_answer(claude_answer::Of::Plan(plan))
        }),
        Some(claude_ask::Body::Form(form)) => {
            let action = |action: wire::FormAction| {
                claude_answer(claude_answer::Of::Form(wire::FormAnswer {
                    action: action as i32,
                    content_json: vec![],
                }))
            };
            (
                form_body(form),
                vec![
                    choice(ChoiceOutcome::Submit, action(wire::FormAction::Accept)),
                    choice(ChoiceOutcome::Decline, action(wire::FormAction::Decline)),
                ],
            )
        }
        Some(claude_ask::Body::Link(link)) => {
            let action = |action: wire::FormAction| {
                claude_answer(claude_answer::Of::Link(wire::LinkAnswer {
                    action: action as i32,
                }))
            };
            (
                link_body(link),
                vec![
                    choice(ChoiceOutcome::OpenLink, action(wire::FormAction::Accept)),
                    choice(ChoiceOutcome::Decline, action(wire::FormAction::Decline)),
                ],
            )
        }
        None => (AskBody::Unknown, vec![]),
    };
    if let Some(first) = choices.first_mut() {
        first.primary = true;
    }
    (body, choices)
}

fn permission_body(p: &wire::ClaudePermissionAsk) -> AskBody {
    use wire::claude_tool_input::Of;
    let (subject, of) = p.input.as_ref().map_or(("", None), |input| {
        (input.subject.as_str(), input.of.as_ref())
    });
    let tool = |arguments: String| AskBody::Tool {
        server: p.server.clone(),
        tool: p.tool_name.clone(),
        arguments,
    };
    match of {
        Some(Of::Other(other)) => tool(named(
            &serde_json::from_slice(&other.json).unwrap_or(Value::Null),
        )),
        Some(Of::Shell(shell)) => AskBody::Command {
            command: subject.to_owned(),
            cwd: String::new(),
            reason: p.reason.clone(),
            description: if p.description.is_empty() {
                shell.description.clone()
            } else {
                p.description.clone()
            },
        },
        Some(Of::Edit(edit)) => {
            let hunks = replaced_hunks(edit);
            let (added, removed) = counts(&hunks);
            // A notebook edit says which cell and what happens to it, as
            // Claude's own dialog does: the patch alone cannot tell a
            // replaced cell from a new one.
            let reason = match edit.cell.as_ref().map(notebook_change) {
                Some(change) if p.reason.is_empty() => change,
                Some(change) => format!("{change}: {}", p.reason),
                None => p.reason.clone(),
            };
            AskBody::Edit {
                path: subject.to_owned(),
                files: 1,
                added,
                removed,
                line: first_change(&hunks),
                patch: vec![FilePatch { file: None, hunks }],
                reason,
                created: (!edit.write).then_some(false),
            }
        }
        // A fetch, a search, a subagent: what it names says what it does.
        _ => tool(subject.to_owned()),
    }
}

/// What a notebook edit does to its cell: "Replace cell cell-0", "Delete
/// cell cell-1", "Insert a new markdown cell after cell-1".
fn notebook_change(cell: &wire::NotebookCell) -> String {
    let id = &cell.id;
    match wire::NotebookEditMode::try_from(cell.mode) {
        Ok(wire::NotebookEditMode::Insert) => {
            let kind = match cell.cell_type.as_str() {
                "" => "code",
                kind => kind,
            };
            if id.is_empty() {
                format!("Insert a new {kind} cell at the top")
            } else {
                format!("Insert a new {kind} cell after {id}")
            }
        }
        Ok(wire::NotebookEditMode::Delete) if id.is_empty() => "Delete a cell".to_owned(),
        Ok(wire::NotebookEditMode::Delete) => format!("Delete cell {id}"),
        _ if id.is_empty() => "Replace a cell".to_owned(),
        _ => format!("Replace cell {id}"),
    }
}

/// What a tool was given: each argument by its name, on a line of its own
/// ("path: /tmp/a.txt"), and one of several lines under its name. A tool
/// called with none shows no arguments block: null, `{}` and `[]` all read as
/// nothing.
fn named(value: &Value) -> String {
    let said = |value: &Value| match value {
        Value::String(words) => words.clone(),
        Value::Array(items) if items.iter().all(|it| !it.is_object() && !it.is_array()) => {
            let items = items.iter().map(|item| match item {
                Value::String(words) => words.clone(),
                item => item.to_string(),
            });
            items.collect::<Vec<_>>().join(", ")
        }
        value @ (Value::Array(_) | Value::Object(_)) => {
            serde_json::to_string_pretty(value).unwrap_or_default()
        }
        value => value.to_string(),
    };
    match value {
        Value::Null => String::new(),
        Value::Object(fields) => {
            let lines = fields.iter().map(|(name, value)| {
                let said = said(value);
                let sep = if said.contains('\n') { "\n" } else { " " };
                format!("{name}:{sep}{said}")
            });
            lines.collect::<Vec<_>>().join("\n")
        }
        value => said(value),
    }
}

/// An ACP agent's own form or link names no tool server: the agent asks
/// it, so it is named as the agent.
fn asked_by_agent(state: &SessionState, mut body: AskBody) -> AskBody {
    if let AskBody::Form { server, .. } | AskBody::Link { server, .. } = &mut body
        && server.is_empty()
    {
        *server = state.provider_name();
    }
    body
}

fn form_body(form: &wire::FormAsk) -> AskBody {
    AskBody::Form {
        server: form.server.clone(),
        message: form.message.clone(),
        fields: form_fields(&form.schema_json),
    }
}

fn link_body(link: &wire::LinkAsk) -> AskBody {
    AskBody::Link {
        server: link.server.clone(),
        message: link.message.clone(),
        url: link.url.clone(),
        local_page: crate::previews::target::names_the_agents_machine(&link.url),
    }
}

/// "Bash(cargo test:*)" reads "cargo test"; a bare tool name stays.
pub(crate) fn lift_rule(rule: &str) -> String {
    let Some((_, inner)) = rule.split_once('(') else {
        return rule.to_owned();
    };
    let inner = inner.strip_suffix(')').unwrap_or(inner);
    let inner = inner
        .strip_suffix(":*")
        .or_else(|| inner.strip_suffix(" *"))
        .unwrap_or(inner);
    let inner = inner.strip_prefix("domain:").unwrap_or(inner);
    inner.to_owned()
}

/// Where a grant is saved, as the person reads it; a destination this
/// build does not know is shown in Claude's own word.
pub(crate) fn scope_of(grant: &wire::ClaudeGrant) -> Scope {
    match grant.destination() {
        wire::ScopeDestination::Session => Scope::Session,
        wire::ScopeDestination::LocalSettings => Scope::Project,
        wire::ScopeDestination::ProjectSettings => Scope::ProjectShared,
        wire::ScopeDestination::UserSettings => Scope::User,
        wire::ScopeDestination::Unspecified => Scope::Other(grant.destination_word.clone()),
    }
}

pub(crate) fn question(q: &wire::Question) -> QuestionView {
    QuestionView {
        header: q.header.clone(),
        question: q.question.clone(),
        header_runs: inline_runs(&q.header),
        question_runs: inline_runs(&q.question),
        multi_select: q.multi_select,
        options: q
            .options
            .iter()
            .map(|option| {
                lifted(
                    &option.label,
                    &option.description,
                    &option.preview,
                    option.recommended,
                )
            })
            .collect(),
        allow_other: q.allow_other,
        secret: q.secret,
    }
}

impl OptionView {
    /// An option as an agent wrote it: a label ending "(Recommended)" is
    /// recommended, and its words are read as inline markdown.
    pub fn new(label: &str, description: &str, preview: &str, recommended: bool) -> OptionView {
        lifted(label, description, preview, recommended)
    }
}

pub(crate) fn lifted(
    label: &str,
    description: &str,
    preview: &str,
    recommended: bool,
) -> OptionView {
    let trimmed = label.trim_end();
    let (label, tagged) = match trimmed.strip_suffix("(Recommended)") {
        Some(rest) => (rest.trim_end().to_owned(), true),
        None => (trimmed.to_owned(), false),
    };
    OptionView {
        label_runs: inline_runs(&label),
        description_runs: inline_runs(description),
        label,
        description: description.to_owned(),
        preview: preview.to_owned(),
        recommended: recommended || tagged,
    }
}

/// A plan's decision: the plan is the text of the item the ask points at,
/// and the choices are the ones the ask lists.
fn plan_card(
    state: &SessionState,
    item_key: &str,
    plan: &wire::PlanAsk,
    answer: impl Fn(wire::PlanAnswer) -> Answer,
) -> (AskBody, Vec<Choice>) {
    let choices = plan
        .choices()
        .filter_map(|offered| {
            let outcome = match offered {
                wire::PlanChoice::Start => ChoiceOutcome::ApprovePlan {
                    mode: String::new(),
                    mode_name: String::new(),
                },
                wire::PlanChoice::StartSwitching if !plan.switch_permission.is_empty() => {
                    let mode = plan.switch_permission.clone();
                    ChoiceOutcome::ApprovePlan {
                        mode_name: crate::feed::rows::permission_name(
                            &state.agent_state().permissions,
                            &mode,
                        ),
                        mode,
                    }
                }
                wire::PlanChoice::KeepPlanning => ChoiceOutcome::SendBack,
                wire::PlanChoice::StartSwitching | wire::PlanChoice::Unspecified => return None,
            };
            let answer = answer(wire::PlanAnswer {
                choice: offered as i32,
                note: None,
            });
            Some(choice(outcome, answer))
        })
        .collect();
    let (title, body) = state
        .transcript()
        .get(item_key)
        .map(|held| {
            let writing = matches!(
                &held.body,
                ui_state::ItemBody::Claude(wire::claude_item::Kind::Plan(plan))
                | ui_state::ItemBody::Codex(wire::codex_item::Kind::Plan(plan))
                    if !plan.complete
            );
            let (title, body) = plan_parts(&held.item.text, writing);
            (title, Markdown::parse(&body, writing))
        })
        .unwrap_or_default();
    (AskBody::Plan { title, body }, choices)
}

fn codex(state: &SessionState, ask: &wire::CodexAsk) -> (AskBody, Vec<Choice>) {
    let decisions: Vec<CodexDecision> = ask
        .decisions
        .iter()
        .filter_map(|d| CodexDecision::try_from(*d).ok())
        .collect();
    // Codex saves "always" on a tool server's call in the person's config:
    // that tool, in every project.
    let always: Vec<String> = match &ask.body {
        Some(codex_ask::Body::McpTool(tool)) => vec![tool.tool.clone()],
        _ => vec![],
    };
    // `files`: what approving for the session covers, when it covers
    // only these files (a patch's) rather than everything like this ask.
    let decision_choices = |similar: Vec<String>, hosts: Vec<String>, files: Vec<String>| {
        decisions
            .iter()
            .filter_map(|decision| {
                let outcome = match decision {
                    CodexDecision::Approve => ChoiceOutcome::AllowOnce,
                    CodexDecision::ApproveSession if !files.is_empty() => {
                        ChoiceOutcome::AllowAlways {
                            subjects: files.clone(),
                            directories: vec![],
                            mode: String::new(),
                            mode_name: String::new(),
                            scope: Scope::Session,
                        }
                    }
                    CodexDecision::ApproveSession => ChoiceOutcome::AllowForSession,
                    CodexDecision::ApproveSimilar => ChoiceOutcome::AllowSimilar {
                        prefix: shown_prefix(&similar),
                    },
                    CodexDecision::ApproveNetwork => ChoiceOutcome::AllowNetwork {
                        hosts: hosts.clone(),
                    },
                    CodexDecision::Deny => ChoiceOutcome::Deny,
                    CodexDecision::Abort => ChoiceOutcome::DenyAndStop,
                    CodexDecision::ApproveAlways => ChoiceOutcome::AllowAlways {
                        subjects: always.clone(),
                        directories: vec![],
                        mode: String::new(),
                        mode_name: String::new(),
                        scope: Scope::User,
                    },
                    CodexDecision::Unspecified => return None,
                };
                Some(choice(
                    outcome,
                    Answer::Codex(CodexAnswer {
                        of: Some(wire::codex_answer::Of::Approve(wire::CodexApprovalAnswer {
                            decision: *decision as i32,
                        })),
                        ..Default::default()
                    }),
                ))
            })
            .collect::<Vec<_>>()
    };
    let codex_answer = |of: wire::codex_answer::Of| {
        Answer::Codex(CodexAnswer {
            of: Some(of),
            ..Default::default()
        })
    };
    let (body, mut choices) = match &ask.body {
        Some(codex_ask::Body::Plan(plan)) => plan_card(state, &ask.item_key, plan, |plan| {
            codex_answer(wire::codex_answer::Of::Plan(plan))
        }),
        Some(codex_ask::Body::Command(c)) => (
            AskBody::Command {
                command: c.command.clone(),
                cwd: elsewhere(&state.agent().folder, &c.cwd),
                reason: c.reason.clone(),
                description: String::new(),
            },
            decision_choices(c.allow_prefix.clone(), c.network_hosts.clone(), vec![]),
        ),
        Some(codex_ask::Body::FileChange(f)) => {
            // A patch of several files names the file each part is in,
            // with what happens to it, so no file reads as holding the
            // others' lines.
            let cwd = &state.agent().folder;
            let several = f.changes.len() > 1;
            let patch: Vec<FilePatch> = f
                .changes
                .iter()
                .map(|change| FilePatch {
                    file: several.then(|| codex_file(cwd, change, true)),
                    hunks: change_hunks(change),
                })
                .collect();
            let (added, removed) = counts(patch.iter().flat_map(|file| &file.hunks));
            // Codex's "don't ask again" on a patch covers its files.
            let files = f
                .changes
                .iter()
                .map(|change| within(cwd, &change.path))
                .collect();
            (
                AskBody::Edit {
                    path: f
                        .changes
                        .first()
                        .map(|change| change.path.clone())
                        .unwrap_or_else(|| f.grant_root.clone()),
                    files: f.changes.len() as u32,
                    added,
                    removed,
                    line: patch.first().and_then(|file| first_change(&file.hunks)),
                    patch,
                    reason: f.reason.clone(),
                    created: Some(
                        f.changes.len() == 1 && f.changes[0].kind() == wire::FileChangeKind::Add,
                    ),
                },
                decision_choices(vec![], vec![], files),
            )
        }
        Some(codex_ask::Body::McpTool(t)) => (
            AskBody::Tool {
                server: t.server.clone(),
                tool: t.tool.clone(),
                arguments: named(&serde_json::from_slice(&t.arguments_json).unwrap_or(Value::Null)),
            },
            decision_choices(vec![], vec![], vec![]),
        ),
        Some(codex_ask::Body::McpForm(form)) => {
            let action = |action: wire::FormAction| {
                codex_answer(wire::codex_answer::Of::Form(wire::FormAnswer {
                    action: action as i32,
                    content_json: vec![],
                }))
            };
            (
                form_body(form),
                vec![
                    choice(ChoiceOutcome::Submit, action(wire::FormAction::Accept)),
                    choice(ChoiceOutcome::Decline, action(wire::FormAction::Decline)),
                ],
            )
        }
        Some(codex_ask::Body::McpLink(link)) => {
            let action = |action: wire::FormAction| {
                codex_answer(wire::codex_answer::Of::Link(wire::LinkAnswer {
                    action: action as i32,
                }))
            };
            (
                link_body(link),
                vec![
                    choice(ChoiceOutcome::OpenLink, action(wire::FormAction::Accept)),
                    choice(ChoiceOutcome::Decline, action(wire::FormAction::Decline)),
                ],
            )
        }
        Some(codex_ask::Body::Access(grant)) => {
            let answer = |for_session: bool, all: bool| {
                codex_answer(wire::codex_answer::Of::Grant(wire::GrantAnswer {
                    read: if all { grant.read.clone() } else { vec![] },
                    write: if all { grant.write.clone() } else { vec![] },
                    network: all && grant.network,
                    for_session,
                }))
            };
            (
                AskBody::Access {
                    reason: grant.reason.clone(),
                    read: grant.read.clone(),
                    write: grant.write.clone(),
                    network: grant.network,
                    hosts: grant.network_hosts.clone(),
                },
                vec![
                    choice(ChoiceOutcome::GrantForTurn, answer(false, true)),
                    choice(ChoiceOutcome::GrantForSession, answer(true, true)),
                    choice(ChoiceOutcome::Deny, answer(false, false)),
                ],
            )
        }
        Some(codex_ask::Body::Question(q)) => (
            AskBody::Question(q.questions.iter().map(question).collect()),
            vec![],
        ),
        None => (AskBody::Unknown, vec![]),
    };
    if let Some(first) = choices.first_mut() {
        first.primary = true;
    }
    (body, choices)
}

/// An ACP agent's ask: a permission with exactly the options it offered, in
/// its order, a form or link, or questions its own tool put. Its refusal (the one-time one of a
/// permission, a form's or link's decline) takes the person's words, which
/// go instead of answering (see [`with_note`]).
fn acp(state: &SessionState, ask: &wire::AcpAsk) -> (AskBody, Vec<Choice>) {
    use wire::acp_ask::Body;
    let answer = |of: wire::acp_answer::Of| {
        Answer::Acp(wire::AcpAnswer {
            of: Some(of),
            ..Default::default()
        })
    };
    let (body, mut choices) = match &ask.body {
        // Answered question by question, as Claude's and Codex's are.
        Some(Body::Question(q)) => (
            AskBody::Question(q.questions.iter().map(question).collect()),
            vec![],
        ),
        Some(Body::Permission(permission)) => {
            use wire::AcpPermissionKind as Kind;
            let choices = permission
                .options
                .iter()
                .map(|option| {
                    let kind = Kind::try_from(option.kind).unwrap_or(Kind::Unspecified);
                    let outcome = match kind {
                        Kind::AllowOnce => ChoiceOutcome::AllowOnce,
                        Kind::RejectOnce => ChoiceOutcome::Deny,
                        Kind::AllowAlways | Kind::Unspecified => ChoiceOutcome::Offered {
                            name: option.name.clone(),
                            refuses: false,
                        },
                        Kind::RejectAlways => ChoiceOutcome::Offered {
                            name: option.name.clone(),
                            refuses: true,
                        },
                    };
                    Choice {
                        takes_note: kind == Kind::RejectOnce,
                        ..choice(
                            outcome,
                            answer(wire::acp_answer::Of::Option(wire::AcpOptionAnswer {
                                option_id: option.option_id.clone(),
                            })),
                        )
                    }
                })
                .collect();
            (
                acp_permission_body(state, &ask.item_key, permission),
                choices,
            )
        }
        Some(Body::Form(form)) => {
            let action = |action: wire::FormAction| {
                answer(wire::acp_answer::Of::Form(wire::FormAnswer {
                    action: action as i32,
                    content_json: vec![],
                }))
            };
            (
                asked_by_agent(state, form_body(form)),
                vec![
                    choice(ChoiceOutcome::Submit, action(wire::FormAction::Accept)),
                    Choice {
                        takes_note: true,
                        ..choice(ChoiceOutcome::Decline, action(wire::FormAction::Decline))
                    },
                ],
            )
        }
        Some(Body::Link(link)) => {
            let action = |action: wire::FormAction| {
                answer(wire::acp_answer::Of::Link(wire::LinkAnswer {
                    action: action as i32,
                }))
            };
            (
                asked_by_agent(state, link_body(link)),
                vec![
                    choice(ChoiceOutcome::OpenLink, action(wire::FormAction::Accept)),
                    Choice {
                        takes_note: true,
                        ..choice(ChoiceOutcome::Decline, action(wire::FormAction::Decline))
                    },
                ],
            )
        }
        None => (AskBody::Unknown, vec![]),
    };
    // The likely choice is the first that lets the call run, else the first.
    let primary = choices
        .iter()
        .position(|choice| !choice.refuses)
        .or((!choices.is_empty()).then_some(0));
    if let Some(primary) = primary {
        choices[primary].primary = true;
    }
    (body, choices)
}

/// What an ACP agent's permission would let run, from the call's own row:
/// a command it runs, the changes it makes, else the call by its title
/// with what it was given.
fn acp_permission_body(
    state: &SessionState,
    item_key: &str,
    permission: &wire::AcpPermission,
) -> AskBody {
    use crate::feed::rows::acp::diff_patch;
    let tool = match state.transcript().get(item_key).map(|held| &held.body) {
        Some(ui_state::ItemBody::Acp(wire::acp_item::Kind::Tool(tool))) => tool.clone(),
        _ => wire::AcpTool {
            title: permission.title.clone(),
            kind: permission.kind,
            ..Default::default()
        },
    };
    let title = if permission.title.is_empty() {
        tool.title.clone()
    } else {
        permission.title.clone()
    };
    let input: Value = serde_json::from_slice(&tool.input_json).unwrap_or(Value::Null);
    match wire::AcpToolKind::try_from(permission.kind).unwrap_or_default() {
        wire::AcpToolKind::Execute => {
            let (command, description) = ui_format::acp_command(&tool);
            AskBody::Command {
                command: command.to_owned(),
                cwd: String::new(),
                reason: String::new(),
                description: description.to_owned(),
            }
        }
        wire::AcpToolKind::Edit | wire::AcpToolKind::Delete | wire::AcpToolKind::Move
            if !tool.diffs.is_empty() =>
        {
            let cwd = &state.agent().folder;
            let several = tool.diffs.len() > 1;
            // A change of several files names the file each part is in,
            // as Codex's does.
            let patch: Vec<FilePatch> = tool
                .diffs
                .iter()
                .map(|diff| {
                    let hunks = diff_patch(diff);
                    let file = several.then(|| {
                        let (added, removed) = counts(&hunks);
                        crate::feed::rows::FileRow {
                            path: within(cwd, &diff.path),
                            change: match diff.old_text {
                                None => crate::feed::rows::FileChangeView::Created { lines: added },
                                Some(_) => crate::feed::rows::FileChangeView::Edited,
                            },
                            added,
                            removed,
                            line: first_change(&hunks),
                        }
                    });
                    FilePatch { file, hunks }
                })
                .collect();
            let (added, removed) = counts(patch.iter().flat_map(|file| &file.hunks));
            AskBody::Edit {
                path: tool.diffs[0].path.clone(),
                files: tool.diffs.len() as u32,
                added,
                removed,
                line: patch.first().and_then(|file| first_change(&file.hunks)),
                patch,
                reason: String::new(),
                created: Some(tool.diffs.len() == 1 && tool.diffs[0].old_text.is_none()),
            }
        }
        _ => AskBody::Tool {
            server: String::new(),
            tool: title,
            arguments: named(&input),
        },
    }
}

/// One question's answer as the person gave it: the options picked, the
/// words typed as "Something else", and a note. A multi-select carries
/// picks and typed words together; nothing picked and nothing typed skips
/// the question.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionResponse {
    #[serde(default)]
    pub picked: Vec<u32>,
    /// The words typed as "Something else"; None when nothing was typed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
    /// Empty when there is none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl QuestionResponse {
    /// The question left unanswered.
    pub fn skip() -> QuestionResponse {
        QuestionResponse::default()
    }
}

fn responses(given: &[QuestionResponse]) -> Vec<wire::QuestionResponse> {
    given
        .iter()
        .map(|response| wire::QuestionResponse {
            selected: response.picked.clone(),
            other: response.other.clone().filter(|other| !other.is_empty()),
            note: (!response.note.is_empty()).then(|| response.note.clone()),
        })
        .collect()
}

/// The answer to a question ask: one response per question, in order.
pub fn question_answer(card: &AskCard, given: &[QuestionResponse]) -> Answer {
    let answers = wire::QuestionAnswer {
        answers: responses(given),
    };
    match card.kind {
        wire::Kind::Codex => Answer::Codex(CodexAnswer {
            of: Some(wire::codex_answer::Of::Question(answers)),
            ..Default::default()
        }),
        wire::Kind::Acp => Answer::Acp(wire::AcpAnswer {
            of: Some(wire::acp_answer::Of::Question(answers)),
            ..Default::default()
        }),
        wire::Kind::Unspecified => Answer::Acp(wire::AcpAnswer::default()),
        wire::Kind::Claude => Answer::Claude(ClaudeAnswer {
            of: Some(claude_answer::Of::Question(answers)),
            ..Default::default()
        }),
    }
}

/// The person's own words instead of answering a question ask, or any ask
/// of an ACP agent, with what they had answered so far: one response per question, a skip where
/// nothing was.
pub fn reply_answer(card: &AskCard, text: &str, so_far: &[QuestionResponse]) -> Answer {
    let reply = wire::ReplyInstead {
        text: text.to_owned(),
        answers_so_far: responses(so_far),
    };
    match card.kind {
        wire::Kind::Codex => Answer::Codex(CodexAnswer {
            of: Some(wire::codex_answer::Of::Reply(reply)),
            ..Default::default()
        }),
        // An ACP agent takes a reply instead of any of its asks.
        wire::Kind::Acp => Answer::Acp(wire::AcpAnswer {
            of: Some(wire::acp_answer::Of::Reply(reply)),
            ..Default::default()
        }),
        wire::Kind::Unspecified => Answer::Acp(wire::AcpAnswer::default()),
        wire::Kind::Claude => Answer::Claude(ClaudeAnswer {
            of: Some(claude_answer::Of::Reply(reply)),
            ..Default::default()
        }),
    }
}

/// The input that sends `answer` to the card's ask, in the card's kind's
/// arm, under the ask's key. `note` goes back to the agent with a choice
/// that takes one; other answers ignore it. The input has no id: the
/// session gives it a fresh one when it sends it. None when the kind does
/// not take this answer.
pub fn answer_input(card: &AskCard, answer: &Answer, note: &str) -> Option<wire::Input> {
    use wire::{KindInput, acp_input, claude_input, codex_input};
    let input = match (card.kind, with_note(answer, note)) {
        (wire::Kind::Claude, Answer::Claude(answer)) => KindInput::Claude(wire::ClaudeInput {
            of: Some(claude_input::Of::Answer(ClaudeAnswer {
                ask_key: card.key.clone(),
                ..answer
            })),
        }),
        (wire::Kind::Codex, Answer::Codex(answer)) => KindInput::Codex(wire::CodexInput {
            of: Some(codex_input::Of::Answer(CodexAnswer {
                ask_key: card.key.clone(),
                ..answer
            })),
        }),
        (wire::Kind::Acp, Answer::Acp(answer)) if answer.of.is_some() => {
            KindInput::Acp(wire::AcpInput {
                of: Some(acp_input::Of::Answer(wire::AcpAnswer {
                    ask_key: card.key.clone(),
                    ..answer
                })),
            })
        }
        _ => return None,
    };
    Some(wire::Input::new(Vec::new(), input))
}

/// The answer with the person's note in the place its kind carries one.
fn with_note(answer: &Answer, note: &str) -> Answer {
    let mut answer = answer.clone();
    if note.is_empty() {
        return answer;
    }
    match &mut answer {
        Answer::Claude(ClaudeAnswer { of: Some(of), .. }) => match of {
            claude_answer::Of::Permission(wire::PermissionAnswer {
                of: Some(wire::permission_answer::Of::Deny(deny)),
            }) => deny.note = note.to_owned(),
            claude_answer::Of::Plan(plan) if plan.choice() == wire::PlanChoice::KeepPlanning => {
                plan.note = Some(note.to_owned())
            }
            _ => {}
        },
        Answer::Codex(CodexAnswer {
            of: Some(wire::codex_answer::Of::Plan(plan)),
            ..
        }) if plan.choice() == wire::PlanChoice::KeepPlanning => plan.note = Some(note.to_owned()),
        // ACP has no note on an answer: words given with a refusal go
        // instead of it, cancelling the turn, as the next prompt.
        Answer::Acp(wire::AcpAnswer { of: Some(of), .. }) => {
            *of = wire::acp_answer::Of::Reply(wire::ReplyInstead {
                text: note.to_owned(),
                answers_so_far: Vec::new(),
            })
        }
        _ => {}
    }
    answer
}

/// The words of a Codex command rule as Codex itself names them: a rule
/// for a shell running a script (`/bin/zsh -lc "echo hi && touch b"`)
/// reads as the script, since the wrapper is how Codex runs every
/// command, not what the person is allowing.
pub fn shown_prefix(words: &[String]) -> Vec<String> {
    match words {
        [shell, flag, script] if matches!(flag.as_str(), "-lc" | "-c") => {
            let name = shell.rsplit('/').next().unwrap_or(shell);
            if matches!(name, "bash" | "zsh" | "sh") {
                vec![script.clone()]
            } else {
                words.to_vec()
            }
        }
        _ => words.to_vec(),
    }
}

/// `cwd` unless it is the agent's own folder `home`, else empty.
fn elsewhere(home: &str, cwd: &str) -> String {
    let trim = |path: &str| path.trim_end_matches('/').to_owned();
    if cwd.is_empty() || trim(cwd) == trim(home) {
        String::new()
    } else {
        cwd.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use ui_format::code::LineKind;

    use super::*;

    fn words(of: &[&str]) -> Vec<String> {
        of.iter().map(|word| (*word).to_owned()).collect()
    }

    fn notebook_card(input: serde_json::Value) -> (Vec<(LineKind, String)>, String) {
        // The host's read of the cell rides beside Claude's input.
        let old_source = input["old_source"].as_str().unwrap_or_default();
        let body = permission_body(&wire::ClaudePermissionAsk {
            tool_name: "NotebookEdit".into(),
            input: Some(interpret::tool_input(
                "NotebookEdit",
                "",
                &input,
                old_source,
            )),
            ..Default::default()
        });
        let AskBody::Edit { patch, reason, .. } = body else {
            panic!("not an edit card: {body:?}");
        };
        let lines = patch
            .into_iter()
            .flat_map(|file| file.hunks)
            .flat_map(|hunk| hunk.lines)
            .map(|line| (line.kind, line.text))
            .collect();
        (lines, reason)
    }

    /// A notebook edit's card names the cell and what happens to it, and
    /// shows the source it replaces, which its host read from the notebook,
    /// as removed lines: it read as one added line, an insertion.
    #[test]
    fn a_notebook_edit_card_names_its_cell_and_what_it_replaces() {
        let (lines, reason) = notebook_card(serde_json::json!({
            "notebook_path": "/w/n.ipynb",
            "cell_id": "cell-0",
            "new_source": "print(10)",
            "old_source": "print(1)",
        }));
        assert_eq!(
            lines,
            [
                (LineKind::Removed, "print(1)".to_owned()),
                (LineKind::Added, "print(10)".to_owned()),
            ]
        );
        assert_eq!(reason, "Replace cell cell-0");
        let (lines, reason) = notebook_card(serde_json::json!({
            "notebook_path": "/w/n.ipynb",
            "cell_id": "cell-1",
            "new_source": "",
            "edit_mode": "delete",
            "old_source": "print(2)",
        }));
        assert_eq!(lines, [(LineKind::Removed, "print(2)".to_owned())]);
        assert_eq!(reason, "Delete cell cell-1");
        let (lines, reason) = notebook_card(serde_json::json!({
            "notebook_path": "/w/n.ipynb",
            "cell_id": "cell-1",
            "new_source": "# notes",
            "cell_type": "markdown",
            "edit_mode": "insert",
        }));
        assert_eq!(lines, [(LineKind::Added, "# notes".to_owned())]);
        assert_eq!(reason, "Insert a new markdown cell after cell-1");
    }

    #[test]
    fn a_command_prefix_names_the_script_its_shell_runs() {
        let script = "echo hi > a.txt && touch b.txt";
        for shell in ["/bin/zsh", "bash", "/usr/bin/sh"] {
            for flag in ["-lc", "-c"] {
                assert_eq!(
                    shown_prefix(&words(&[shell, flag, script])),
                    words(&[script])
                );
            }
        }
        assert_eq!(
            shown_prefix(&words(&["curl", "-s"])),
            words(&["curl", "-s"])
        );
        assert_eq!(
            shown_prefix(&words(&["/usr/bin/python3", "-c", "print(1)"])),
            words(&["/usr/bin/python3", "-c", "print(1)"])
        );
    }

    #[test]
    fn a_tool_called_with_no_arguments_shows_no_arguments_block() {
        assert_eq!(named(&Value::Null), "");
        assert_eq!(named(&serde_json::json!({})), "");
        assert_eq!(named(&serde_json::json!([])), "");
    }

    #[test]
    fn a_tools_arguments_are_said_by_name_with_nothing_of_json() {
        let given = serde_json::json!({
            "path": "C:\\Users\\ada\\tally",
            "pattern": "**/*.rs",
            "limit": 20,
            "kinds": ["file", "folder"],
            "words": "one\ntwo",
        });
        let mut lines = named(&given).lines().map(str::to_owned).collect::<Vec<_>>();
        lines.sort();
        assert_eq!(
            lines,
            [
                "kinds: file, folder",
                "limit: 20",
                "one",
                "path: C:\\Users\\ada\\tally",
                "pattern: **/*.rs",
                "two",
                "words:",
            ]
        );
    }

    #[test]
    fn an_asked_commands_folder_shows_only_when_it_is_not_the_agents() {
        assert_eq!(
            super::elsewhere("/Users/ada/tally", "/Users/ada/tally/"),
            ""
        );
        assert_eq!(super::elsewhere("/Users/ada/tally", ""), "");
        assert_eq!(
            super::elsewhere("/Users/ada/tally", "/Users/ada/other"),
            "/Users/ada/other"
        );
    }

    /// A sign-in that sends its browser back to the agent's own machine
    /// opens only there; anything else opens anywhere.
    #[test]
    fn a_link_to_localhost_is_a_page_on_the_agents_machine() {
        for url in [
            "http://localhost:8765/callback?code=1",
            "http://LOCALHOST/",
            "http://auth.localhost:3000",
            "http://127.0.0.1:53682/",
            "http://user@127.0.0.1",
            "http://[::1]:8080/cb",
            "http://0.0.0.0:9000",
            "http://[0:0:0:0:0:0:0:1]/",
            "http://[::ffff:127.0.0.1]:80/",
            "http://localhost./cb",
        ] {
            assert!(
                crate::previews::target::names_the_agents_machine(url),
                "{url} is on the agent's machine"
            );
        }
        for url in [
            "https://linear.app/oauth/authorize",
            "https://localhost.example.com/",
            "https://example.com/?next=http://localhost:8765",
            "https://10.0.0.5/sign-in",
            "https://127.example.com/",
            "example.com/?next=http://localhost:8765",
        ] {
            assert!(
                !crate::previews::target::names_the_agents_machine(url),
                "{url} opens anywhere"
            );
        }
    }

    /// Every way of turning the agent down refuses, on every kind of card,
    /// and nothing that lets it go on does.
    #[test]
    fn the_refusals_are_the_denials_the_declines_and_a_plan_sent_back() {
        for outcome in [
            ChoiceOutcome::Deny,
            ChoiceOutcome::DenyAndStop,
            ChoiceOutcome::Decline,
            ChoiceOutcome::SendBack,
            ChoiceOutcome::Offered {
                name: "Reject always".into(),
                refuses: true,
            },
        ] {
            assert!(outcome.refuses(), "{outcome:?} lets the agent go on");
        }
        for outcome in [
            ChoiceOutcome::AllowOnce,
            ChoiceOutcome::AllowForSession,
            ChoiceOutcome::ApprovePlan {
                mode: String::new(),
                mode_name: String::new(),
            },
            ChoiceOutcome::Submit,
            ChoiceOutcome::OpenLink,
            ChoiceOutcome::GrantForTurn,
            ChoiceOutcome::Offered {
                name: "Allow always".into(),
                refuses: false,
            },
        ] {
            assert!(!outcome.refuses(), "{outcome:?} refuses");
        }
    }
}

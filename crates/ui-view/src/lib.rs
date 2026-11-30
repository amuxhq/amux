//! Pure content values both amux clients compose. Every view is a function
//! of a [`ui_state::SessionState`] or [`ui_state::FleetState`] and the
//! client's explicit arguments (an order range, keys, an option struct, an
//! expansion set), never a size. Views carry typed facts; wording, geometry,
//! theme and animation belong to each renderer.
//!
//! Rows are items: the row id is the item key and never moves, and a run of
//! tool steps is an attribute on its members, as is a group of calls that
//! opened agents. The [`feed`] is the chat as every client draws it: the
//! rows that draw, folded by turn, each placed in its run; a finished
//! turn's line is the one row that is no item.

mod ask;
mod changed_words;
mod code;
mod composer;
mod feed;
mod fleet;
mod form;
mod inputs;
mod markdown;
mod onboarding;
mod overview;
mod repository;
mod review_page;
mod rows;
mod run;
mod segments;
mod settings;
mod subagents;
mod text;
mod turn;

pub use ask::{
    Answer, AskBody, AskCard, CardState, Choice, ChoiceOutcome, OptionView, QuestionResponse,
    QuestionView, Scope, answer_input, ask_card, question_answer, reply_answer,
};
/// The character that marks an attachment's place in text.
pub use attachments::PLACEHOLDER;
pub use attachments::sent_review;
pub use changed_words::*;
pub use code::{CodeRun, HighlightedCode, LineKind, TokenKind};
pub use composer::{
    CONTEXT_NEAR_FULL_PERCENT, CommandMatch, ComposerView, ContextView, Lands, PASTE_CHARS,
    PASTE_LINES, QueuedRow, RefusedPrompt, SentPrompt, SignInView, Underway, Untaken,
    command_matches, composer, context, pastes_as_attachment, prompts_underway, queue_rows,
    refused_prompts, sign_in, switched_away, untaken, untaken_by, untaken_file,
};
pub use feed::{
    Feed, FeedChanges, FoldState, Splice, earlier_work_id, feed, feed_changes, turn_line_id,
};
pub use fleet::{
    ActivityLine, ExitCause, FamilyHeader, FleetCard, FleetFilter, FleetOnly, FleetRow,
    FleetSection, FleetView, LoudMember, Offline, Reach, SecondLine, SectionKind, SessionLine,
    SettleTurn, SettleWarning, family_header, fleet_card, fleet_view, matches, reach, session_line,
    settle_warning,
};
pub use form::{
    FieldProblem, FormField, FormFieldKind, FormProblem, FormValue, form_answer, form_fields,
    form_problems,
};
pub use inputs::{Act, act_input, create_request};
pub use markdown::{
    InlineRun, Markdown, ProseBlock, ProseItem, TableAlign, inline_runs, runs_text,
};
pub use onboarding::{OnboardingView, SetupStep, next_step, onboarding_view, step_open};
pub use overview::{
    ChangeTotals, ChangedFile, Changes, Comparison, FileStatus, Folder, JobRow, JobStop, Overview,
    ServerView, TaskLine, TaskMark, TasksView, UsageLabel, UsageView, UsageWindowView, changes,
    lists_changes, overview, usage_windows,
};
pub use repository::{REPOSITORY_COLOURS, REPOSITORY_TINTS, Repository};
pub use review_page::*;
pub use rows::{
    AnswerView, AskRow, CONTINUED_WORDS, CallPhase, ChildAction, Decision, DecisionView,
    ExploreVerb, FileChangeView, FilePatch, FileRow, Granted, HunkStart, NoticeReason,
    NoticeSeverity, OUTPUT_HEAD_LINES, PatchHead, PatchHunk, PatchLine, PermissionGrant, Placement,
    PlanVerdict, Resolution, Row, RowKind, ToolRows, TurnEnding, TurnLine, chat_rows_cached,
    chat_rows_for, patch_head,
};
pub use run::{Run, RunCounts, keep_open_runs, run_is_open, toggle_run};
pub use segments::{
    AttachmentView, ProsePart, Segment, SentReviewRef, THUMBNAIL_SIZE_LIMIT, prose_parts, segments,
};
pub use settings::{
    Changeability, Changeable, ClientCommand, CommandView, ControlsSummary, EffortChoice,
    ModeChoice, ModelChoice, NewAgentChoices, NewAgentPick, PermissionChoice, SettingChange,
    SettingsView, Slash, controls, cycle_step, new_agent_pick, new_agent_settings, next_setting,
    setting_input, settings, slash, typed_setting,
};
pub use subagents::{
    ChatAgents, GroupState, GroupView, OpenedAgent, SubagentGroup, chat_agents, group_state,
    opened_agent, subagent_rows_moved, toggle_group,
};
pub use turn::{TurnCache, TurnPart, TurnPlace, Worked, turn_keys, turn_rows_moved};
/// Why an input was refused, which every client words.
pub use ui_state::Refusal;
/// The most an attachment may hold, which every client checks before it
/// reads or uploads one.
pub use wire::ATTACHMENT_SIZE_LIMIT;
/// What a host offers an agent to pick from, which a new agent's settings
/// are built from.
pub use wire::Catalogue;
/// The rule a host holds every agent name to, for a client's name field.
pub use wire::{AgentNameProblem, agent_name_problem};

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

uniffi::setup_scaffolding!("amux_ui_view");

pub mod terminal;

mod adding;
mod ask;
mod ask_draft;
mod changed_words;
mod code;
mod composer;
mod devices;
mod feed;
mod file_link;
mod file_page;
mod files;
mod find;
mod fleet;
mod form;
mod inputs;
mod live;
mod markdown;
mod onboarding;
mod overview;
mod page_file;
mod pairing;
mod preview;
mod repository;
mod review_find;
mod review_page;
mod review_rows;
mod rows;
mod run;
mod saved_file;
mod scopes;
mod segments;
mod settings;
mod status;
mod subagents;
mod text;
mod usage;

pub use ::preview::plain_words;
pub use adding::{AddEnd, AddStepState, Adding, ssh_offers, ssh_words};
pub use ask::{
    Answer, AskBody, AskCard, CardState, Choice, ChoiceOutcome, OptionView, QuestionResponse,
    QuestionView, Scope, answer_input, ask_card, question_answer, reply_answer,
};
pub use ask_draft::{
    AccessControls, AskDraft, AskEvent, AskMode, AskSpec, AskSpecBody, AskSubmit, AskTransition,
    AskViewState, ChoiceSpec, DenyNoteChoice, DenyNoteView, FormViewState, LinkControls,
    PermissionControls, PlanControls, QuestionAnswerSummary, QuestionDraftItem, QuestionOptionSpec,
    QuestionSpec, QuestionStepState, QuestionsViewState, StepAdvance, ask_draft_init,
    ask_question_responses, ask_reduce, ask_submit_input, ask_view_state,
};
/// The character that marks an attachment's place in text.
pub use attachments::PLACEHOLDER;
pub use attachments::sent_review;
pub use changed_words::*;
pub use code::{CodeRun, HighlightedCode, LineKind, TokenKind, line_hash};
pub use composer::{
    CommandMatch, ComposerView, DraftInk, DraftRun, Lands, PASTE_CHARS, PASTE_LINES, QueuedRow,
    RefusedPrompt, SentPrompt, SignInView, Underway, Untaken, command_matches, composer,
    draft_inks, draft_runs, pastes_as_attachment, prompts_underway, queue_rows, quote_block,
    quoted, refused_prompts, sign_in, untaken, untaken_by, untaken_file,
};
pub use devices::{
    Device, DeviceLine, DevicePlace, FREE_PLAN_AWAY, day_words, device_words, devices,
    unpair_others,
};
pub use feed::{
    Feed, FeedCache, FeedChanges, FoldState, Splice, TurnToggle, earlier_work_id, feed,
    feed_changes, feed_rows, feed_with, settle_fold, toggle_turn, turn_line_id,
};
pub use file_link::{FileLink, file_path};
pub use file_page::{DrawnAs, FileBody, FilePage, drawn_as, file_page, file_text, is_prose};
pub use files::*;
pub use find::{
    FoundInFile, FoundName, FoundPlace, FoundRun, MOST_NAMES, Names, find_in_text, found_line,
};
pub use fleet::{
    ChildStanding, ExitCause, FamilyChild, FamilyHeader, FleetCard, FleetFilter, FleetOnly,
    FleetRow, FleetSection, FleetView, LastStep, Offline, Reach, RowState, SecondLine, SectionKind,
    SessionLine, SettleTurn, SettleWarning, family_header, fleet_card, fleet_view, matches,
    need_you, reach, session_line, settle_warning,
};
pub use form::{
    FieldProblem, FormField, FormFieldKind, FormProblem, FormValue, form_answer, form_fields,
    form_problems,
};
pub use inputs::{Act, act_input, create_request};
pub use live::{LiveRow, live_row, newest_row};
pub use markdown::{
    GALLERY, InlineRun, Markdown, ProseBlock, ProseItem, TableAlign, gallery, inline_runs,
    runs_text,
};
pub use onboarding::{
    CANT_FIND_AFTER, HomeCard, OnboardingView, SetupOrder, SetupRun, SetupStep, home_cards,
    next_step, onboarding_view, recent_chats_in, setup_order, setup_part, started_from, step_open,
};
pub use overview::{
    ChangeTotals, ChangedFile, Changes, FileStatus, Folder, JobRow, JobStop, LimitReached,
    Overview, ServerView, TaskLine, TaskMark, TasksView, change_totals, changes, limit_reached,
    lists_changes, overview,
};
pub use page_file::{opens_as_page, page_mime, page_path, page_url};
pub use pairing::{Others, PairEnd, pairing_digits};
pub use preview::{
    PreviewTarget, TypedAddress, preview_link, preview_target, preview_workspaces, shown_address,
    typed_address,
};
pub use repository::{REPOSITORY_COLOURS, REPOSITORY_TINTS, Repository};
pub use review_find::{
    ReviewFound, ReviewFoundDefinition, ReviewFoundFile, ReviewFoundLine, find_in_change,
};
pub use review_page::*;
pub use review_rows::{comment_code, lines_to_show};
pub use rows::{
    AnswerView, AskRow, CONTINUED_WORDS, CallPhase, ChildAction, Decision, DecisionView,
    ExploreVerb, FileChangeView, FilePatch, FileRow, Granted, HunkStart, NoticeReason,
    NoticeSeverity, PatchHead, PatchHunk, PatchLine, PermissionGrant, Placement, PlanVerdict,
    Resolution, Row, RowKind, TurnClosing, TurnEnding, TurnLine, file_row_link, patch_head,
};
pub use run::{
    Run, RunClause, RunClauseKind, RunCount, RunCounts, run_clauses, run_is_open, toggle_run,
};
pub use saved_file::saved_file_name;
pub use scopes::{CodeScope, code_scopes, scope_at};
pub use segments::{
    AttachmentView, ProsePart, Segment, SentReviewRef, THUMBNAIL_SIZE_LIMIT, prose_parts, segments,
};
pub use settings::{
    Changeability, ClientCommand, CommandView, ControlsSummary, EffortChoice, ModeChoice,
    ModelChoice, NewAgentChoices, NewAgentPick, PermissionChoice, SettingChange, SettingsView,
    Slash, controls, cycle_step, new_agent_pick, new_agent_settings, next_setting, plan_after,
    setting_input, settings, slash,
};
pub use status::{
    ActivityNotice, AgentExit, AwayReason, ChatProblem, CompactionKind, ComposerWait,
    NoticeDisplay, PermissionDetail, ReadingState, SettleCuts, Tone, activity_notice, chat_problem,
    compaction_kind, composer_wait, notice_display, permission_detail, reading_state, settle_cuts,
};
pub use subagents::{
    AgentStanding, ChatAgents, GroupState, GroupView, OpenedAgent, StandingCount, SubagentGroup,
    SubagentGroupSummary, chat_agents, group_state, opened_agent, toggle_group,
};
pub use terminal::{TerminalCard, TerminalInk, TerminalSpan, TerminalUnderlineStyle};
/// Why an input was refused, which every client words.
pub use ui_state::Refusal;
pub use usage::{
    AccountActivity, AccountOn, ActivityBar, ActivityRange, ActivitySummary, ActivityView,
    AgentUse, LimitStanding, LimitView, ModelUse, PaceView, ProviderPart, RepositoryUse,
    ResetRedeemed, ResetView, UsageAccount, UsageView, UsedView, activity_edges, activity_view,
    usage_hosts, usage_view,
};
/// The most an attachment may hold, which every client checks before it
/// reads or uploads one.
pub use wire::ATTACHMENT_SIZE_LIMIT;
/// What a host offers an agent to pick from, which a new agent's settings
/// are built from.
pub use wire::Catalogue;
/// The rule a host holds every agent name to, for a client's name field.
pub use wire::{AgentNameProblem, agent_name_problem};

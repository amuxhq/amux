//! Everything amux's apps decide, as plain state stepped by inputs.
//!
//! An app is a [`kit::App`]: an input goes in with the time, what the
//! outside must do comes out, and what is on screen is read from the state.
//! Nothing here waits, reads a clock or knows a toolkit, so a test runs the
//! whole of an app in memory and cannot be told from a shipped one.
//!
//! [`kit`] is what every feature is written against, and [`body`] holds the
//! features together. Each other module is one feature: its state, its
//! rules and what it shows.

uniffi::setup_scaffolding!("amux_app_core");

pub mod accounts;
pub mod act;
pub mod approvals;
pub mod asks;
pub mod body;
pub mod buying;
pub mod card;
pub mod composer;
pub mod crashes;
pub mod devices;
pub mod feed;
pub mod files;
pub mod fleet;
pub mod kit;
pub mod message;
pub mod network;
pub mod new_agent;
pub mod notice;
pub mod notifications;
pub mod pane;
pub mod previews;
pub mod reports;
pub mod review;
pub mod sandboxes;
pub mod secrets;
pub mod seen;
pub mod settings;
pub mod setup;
pub mod terminals;
pub mod updates;
pub mod usage;

mod export;
mod web_page;

pub use act::{Act, Control, FieldId, Gone, NotTaken, Offer, Why};
pub use asks::ask::{
    Answer, AskBody, AskCard, CardState, Choice, ChoiceOutcome, FileAdds, OptionView,
    QuestionResponse, QuestionView, Scope, answer_input, ask_card, question_answer, reply_answer,
};
pub use asks::draft::{
    AccessControls, AskDraft, AskEvent, AskMode, AskSpec, AskSpecBody, AskSubmit, AskTransition,
    AskViewState, ChoiceSpec, DenyNoteChoice, DenyNoteView, FormViewState, LinkControls,
    PermissionControls, PlanControls, QuestionAnswerSummary, QuestionDraftItem, QuestionOptionSpec,
    QuestionSpec, QuestionStepState, QuestionsViewState, StepAdvance, ask_draft_init,
    ask_question_responses, ask_reduce, ask_submit_input, ask_view_state,
};
pub use asks::form::{
    FieldProblem, FormField, FormFieldKind, FormProblem, FormValue, form_answer, form_fields,
    form_problems,
};
pub use body::{Body, Chat, Core, News, Profile, Shape, Wanted};
pub use card::overview::{
    ChangeTotals, ChangedFile, Changes, FileStatus, Folder, JobRow, JobStop, LimitReached,
    ServerView, TaskLine, TaskMark, TasksView, change_totals, changes, limit_reached,
    lists_changes, overview,
};
pub use composer::session::{
    CommandMatch, Lands, QueuedRow, RefusedPrompt, SentPrompt, SessionComposer, SignInView,
    Underway, Untaken, command_matches, composer, prompts_underway, queue_rows, refused_prompts,
    sign_in, untaken, untaken_by, untaken_file,
};
pub use devices::adding::{AddStepState, Adding, ssh_offers, ssh_words};
pub use devices::list::{
    Device, DeviceLine, DevicePlace, FREE_PLAN_AWAY, day_words, device_words, devices, name_taken,
    unpair_others,
};
pub use devices::pairing::{PairEnd, name_taken_words, pairing_digits};
pub use feed::fold::{
    FeedCache, FeedChanges, FoldState, Splice, TurnToggle, earlier_work_id, feed, feed_changes,
    feed_rows, feed_with, presented_id, settle_fold, toggle_turn, turn_line_id,
};
pub use feed::inputs::{act_input, create_request};
pub use feed::live::{LiveRow, live_row, newest_row};
pub use feed::rows::{
    AnswerView, AskRow, CANNOT_ANSWER, CONTINUED_WORDS, CallPhase, ChildAction, Decision,
    DecisionView, ExploreVerb, FileChangeView, FilePatch, FileRow, Granted, KeyAnswered,
    NoticeReason, NoticeSeverity, PatchHead, PermissionGrant, Placement, PlanVerdict, Resolution,
    Row, RowKind, TurnClosing, TurnEnding, TurnLine, patch_head,
};
pub use feed::run::{
    AskedCount, Run, RunClause, RunClauseKind, RunCount, RunCounts, run_clauses, run_is_open,
    toggle_run,
};
pub use feed::subagents::{
    AgentStanding, ChatAgents, GroupState, GroupView, OpenedAgent, StandingCount, SubagentGroup,
    SubagentGroupSummary, chat_agents, group_state, opened_agent, toggle_group,
};
pub use files::file_page::{DrawnAs, FileBody, FilePage, drawn_as, file_page, file_text, is_prose};
pub use files::tree::*;
pub use fleet::projection::{
    ChildStanding, ExitCause, FamilyChild, FamilyHeader, FleetCard, FleetFilter, FleetOnly,
    FleetRow, FleetSection, FleetView, LastStep, Offline, Reach, RowState, SecondLine, SectionKind,
    SettleTurn, SettleWarning, family_header, fleet_card, fleet_view, matches, need_you, reach,
    settle_warning, stopped_words,
};
pub use fleet::repository::{REPOSITORY_COLOURS, REPOSITORY_TINTS, Repository};
pub use fleet::status::{
    ActivityNotice, AgentExit, AwayReason, ChatProblem, CompactionKind, ComposerWait,
    NoticeDisplay, PermissionDetail, ReadingState, SettleCuts, Tone, activity_notice, chat_problem,
    compaction_kind, composer_wait, notice_display, permission_detail, reading_state, settle_cuts,
};
pub use notice::{Button, Notice};
pub use pane::{
    ChatPane, ChatPart, ChatParts, NativeChat, NativeCopy, NativePages, Page, PagePart, Pages,
    Screen, ScreenMoved, SharedMoved, Tool,
};
pub use previews::page_file::{opens_as_page, page_mime, page_path, page_url};
pub use previews::target::{
    PreviewTarget, TypedAddress, preview_link, preview_target, preview_workspaces, shown_address,
    typed_address,
};
pub use review::diff_rows::{comment_code, lines_to_show};
pub use review::find::{
    ReviewFound, ReviewFoundDefinition, ReviewFoundFile, ReviewFoundLine, find_in_change,
};
pub use review::page::*;
pub use settings::choices::{
    Changeability, ClientCommand, CommandView, ControlsSummary, EffortChoice, ModeChoice,
    ModelChoice, NewAgentChoices, NewAgentPick, PermissionChoice, SettingChange, SettingsView,
    Slash, controls, cycle_step, new_agent_pick, new_agent_settings, next_setting, plan_after,
    setting_input, settings, slash,
};
pub use setup::onboarding::{
    CANT_FIND_AFTER, HomeCard, OnboardingView, SetupOrder, SetupRun, SetupStep, home_cards,
    next_step, onboarding_view, recent_chats_in, setup_order, setup_part, started_from, step_open,
};
/// What an agent is known by, and how to know it from its row, for an app
/// that names agents without reading the wire itself.
pub use ui_state::{AgentKey, Attention, agent_key, attention};
pub use usage::model::{
    AccountActivity, AccountOn, ActivityBar, ActivityRange, ActivitySummary, ActivityView,
    AgentUse, LimitStanding, LimitView, ModelUse, PaceView, ProviderPart, RepositoryUse,
    ResetRedeemed, ResetView, UsageAccount, UsageView, UsedView, activity_edges, activity_view,
    usage_hosts, usage_view,
};
pub use wire::{ByteKey, Filing};

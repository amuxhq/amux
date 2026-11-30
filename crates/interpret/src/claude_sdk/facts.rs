//! Stream-JSON lines from headless Claude, read into state and items.

use std::collections::{BTreeMap, BTreeSet};

use claude_protocol::stream::control::{CanUseToolRequest, ControlOutcome};
use claude_protocol::stream::init::SlashCommand;
use claude_protocol::stream::{
    self, AssistantMessage, CompactTrigger, ContentBlock, ControlRequest, ControlRequestBody,
    ControlResponse, InitializationResult, Message, MessageContent, ModelUsage, Output,
    RateLimitInfo, ResultCommon, ResultError, ResultMessage, SessionTitleResult, SettingsResult,
    StreamDelta, StreamEvent, SystemInitMessage, TaskUsage, Usage, UserMessageOutput,
};
use prost::Message as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use wire::claude_item::Kind;
use wire::{
    BoundaryKind, ClaudePermissionAsk, ClaudeUsage, ClaudeUsageWindow, DecisionOutcome, FormAsk,
    Limit, LinkAsk, SignIn, SignInState, TaskState as WireTaskState, ToolServer, ToolServerStatus,
    ToolState, TurnItem, TurnOutcome, UsageMeter, UsageState,
};

use super::{AskMeta, Request, State, StreamingCall, TaskState, Tool, streamed};
use crate::claude_answers::{AnswerShape, Decided, ToolDecisionState};
use crate::claude_common::{
    AnsweredResult, JobInput, PLAN_TOOL, QUESTION_TOOL, SHELL_TOOL, auto_models, blocks_text,
    claude_limit, item_body, job_kind, message_text, offered_commands, offered_models, old_source,
    permission_scopes, plan_ask, question_ask, question_ask_text, split_tool_name, tool_input,
    tool_result_text,
};
use crate::claude_subagent::{launched_in_background, runs_subagent, subagent_answer};
use crate::shared::{json_as_written, without_terminal_codes};
use crate::{
    Channel, Effect, Emit, Fact, ItemDraft, Wakeup, ask_item, is_status_tool, status_working_on,
};

const INTERRUPTED: &str = "[Request interrupted by user";

/// Claude's own tools that schedule a wake-up and cancel one.
const SCHEDULE_WAKEUP_TOOL: &str = "ScheduleWakeup";
const CRON_CREATE_TOOL: &str = "CronCreate";
const CRON_DELETE_TOOL: &str = "CronDelete";
/// The prefixes of the ids a wake-up is kept under: a ScheduleWakeup's by
/// its fire time, a cron's by its id.
const LOOP_WAKEUP: &str = "loop:";
const CRON_WAKEUP: &str = "cron:";

/// ScheduleWakeup's input, as far as amux reads it: `stop` ends the loop.
#[derive(Deserialize)]
struct ScheduleWakeupInput {
    #[serde(default)]
    stop: bool,
}

/// ScheduleWakeup's result: when the wake-up fires, in ms since the epoch.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WakeupScheduled {
    scheduled_for: i64,
}

/// CronCreate's result.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CronCreated {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    recurring: Option<bool>,
    /// In fractional milliseconds since the epoch.
    #[serde(default)]
    next_fire_at: Option<f64>,
}

/// The cron CronDelete names, in its input and its result.
#[derive(Deserialize)]
struct CronNamed {
    id: String,
}

/// Text Claude wrote, when it wrote any.
fn written(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

/// Whether a task in `state` (a `TaskState`) ran to its end, completed or
/// failed, rather than being stopped.
fn ran_out(state: i32) -> bool {
    matches!(
        WireTaskState::try_from(state),
        Ok(WireTaskState::Completed | WireTaskState::Failed)
    )
}

fn written_opt(text: Option<&str>) -> Option<String> {
    text.and_then(written)
}

/// The error Claude reports when the API rejects its credential.
const AUTHENTICATION_FAILED: &str = "authentication_failed";

/// The error Claude reports when it has no better word for a failure.
const UNKNOWN_ERROR: &str = "unknown";

/// What one of Claude's task frames says about a task: its start, an update,
/// progress, or the notification that it ended.
#[derive(Default)]
struct TaskReport<'a> {
    task_id: &'a str,
    description: Option<&'a str>,
    tool_use_id: Option<&'a str>,
    last_tool_name: Option<&'a str>,
    usage: Option<&'a TaskUsage>,
    status: Option<&'a str>,
    summary: Option<&'a str>,
    task_type: Option<&'a str>,
    backgrounded: bool,
    /// Claude's id for the notification this report is: the task ended.
    notification: Option<&'a str>,
}

/// A shell call's input as far as it has been read while streaming.
#[derive(Serialize)]
struct StreamedShell<'a> {
    description: &'a str,
    command: &'a str,
}

impl State {
    /// Whether a path is in the folder Claude was launched in. An agent
    /// whose folder is not known has none to be in.
    fn in_folder(&self, path: &str) -> bool {
        !self.cwd.is_empty() && std::path::Path::new(path).starts_with(&self.cwd)
    }

    pub(super) fn fact(&mut self, emit: &mut Emit, fact: Fact) {
        if fact.channel == Channel::Agent {
            if let Ok(crate::claude_pty::AgentFact::ToolsWithheld) =
                serde_json::from_slice(&fact.payload)
            {
                self.tools_withheld = true;
            }
            return;
        }
        if fact.channel != Channel::Stream {
            return;
        }
        let Ok(output) = stream::decode(&fact.payload) else {
            return;
        };
        match output {
            Output::Message(message) => self.message(emit, message),
            Output::ControlRequest(request) => {
                self.control_request_in(emit, request, &fact.payload)
            }
            Output::ControlCancelRequest(cancel) => {
                self.request_cancelled(emit, &cancel.request_id)
            }
            Output::ControlResponse(response) => self.control_response_in(emit, response),
            Output::Unknown(_) => {}
        }
    }

    fn message(&mut self, emit: &mut Emit, message: Message) {
        if matches!(
            message,
            Message::StreamEvent(_) | Message::Assistant(_) | Message::User(_) | Message::Result(_)
        ) {
            self.retry_key = None;
        }
        match message {
            Message::System(init) => self.init(emit, &init),
            Message::StreamEvent(event) => self.stream_event(
                emit,
                &event.event,
                event.parent_tool_use_id.as_deref().unwrap_or_default(),
            ),
            // A subagent's frame is its own, in its own chat; one of a
            // subagent nothing started draws nothing.
            Message::Assistant(assistant) => {
                let call = written_opt(assistant.parent_tool_use_id.as_deref());
                match self.frame_subagent(assistant.agent_id.as_deref(), call.as_deref()) {
                    Some(child) => self.subagent_assistant(emit, &child, &assistant),
                    None if call.is_some() => {}
                    None => self.assistant(emit, &assistant),
                }
            }
            Message::User(user) => {
                let call = written_opt(user.parent_tool_use_id.as_deref());
                match self.frame_subagent(user.agent_id.as_deref(), call.as_deref()) {
                    Some(child) => self.subagent_user(emit, &child, &user),
                    None if call.is_some() => {}
                    None => self.user(emit, &user),
                }
            }
            Message::UserReplay(replay) => {
                let whole = message_text(&replay.message.content);
                if let Some(output) = local_output(&whole) {
                    return self.slash_output(emit, replay.uuid, &output);
                }
                if let Some(command) = command_name(&whole)
                    && let Some((key, text)) = self.synthetic.take()
                {
                    self.slash_item(emit, key, text, &command);
                }
                self.steer_replayed(emit, &replay.uuid);
                self.taken(&replay.uuid);
            }
            Message::Result(result) => self.result(emit, &result),
            Message::SessionTitleChanged(changed) => self.shared.person_titled(&changed.title),
            Message::CommandLifecycle(lifecycle) => {
                if lifecycle.state == "started" {
                    // A wake-up Claude scheduled for itself fires: a turn
                    // it starts with nothing from amux.
                    if let Some(source) = lifecycle.wakeup_source.as_deref() {
                        self.woke(source, lifecycle.scheduled_for);
                        self.shared.turn_started();
                    }
                    self.taken(&lifecycle.command_uuid);
                }
            }
            Message::RateLimit(event) => self.rate_limit(&event.rate_limit_info),
            Message::CommandsChanged(changed) => self.commands_changed(emit, &changed.commands),
            Message::AuthStatus(status) => {
                self.sign_in = Some(match written_opt(status.error.as_deref()) {
                    Some(error) => SignIn {
                        state: SignInState::Failed as i32,
                        account: String::new(),
                        message: error,
                    },
                    None if status.is_authenticating => SignIn {
                        state: SignInState::SignedOut as i32,
                        ..Default::default()
                    },
                    None => SignIn {
                        state: SignInState::SignedIn as i32,
                        ..Default::default()
                    },
                });
                if self
                    .sign_in
                    .as_ref()
                    .is_some_and(|sign_in| sign_in.state == SignInState::SignedIn as i32)
                {
                    self.shared.signed_in();
                }
            }
            // Every reset, whatever started it, is a new session the next
            // init names.
            Message::ConversationReset(_) => {
                self.session = None;
                self.context_tokens = None;
                self.cleared = Some(self.boundary(
                    emit,
                    BoundaryKind::Cleared,
                    wire::IncarnationEnd::default(),
                ));
            }
            Message::Status(status) => {
                if let Some(mode) = status
                    .permission_mode
                    .as_ref()
                    .and_then(|mode| written(mode.as_str()))
                {
                    self.mode.seen(&mode);
                }
                // The activity line reads "Compacting" from this item until
                // the compaction row lands; a status of null only ends one.
                if let Some(word) = status.status.as_deref().map(without_terminal_codes) {
                    let typed = match word.as_str() {
                        "compacting" => wire::SdkStatus::Compacting,
                        _ => wire::SdkStatus::Unspecified,
                    };
                    self.shared.item(
                        emit,
                        ItemDraft {
                            key: status.uuid,
                            body: item_body(Kind::Status(wire::ClaudeStatus {
                                status: typed as i32,
                                word,
                            })),
                            complete: true,
                            ..Default::default()
                        },
                    );
                }
            }
            Message::CompactBoundary(compact) => {
                let metadata = &compact.compact_metadata;
                let after = metadata.post_tokens;
                if after.is_some() {
                    self.context_tokens = after;
                }
                self.shared.item(
                    emit,
                    ItemDraft {
                        key: compact.uuid,
                        body: item_body(Kind::Compaction(wire::Compaction {
                            tokens_before: Some(metadata.pre_tokens),
                            tokens_after: after,
                            automatic: metadata.trigger == CompactTrigger::Auto,
                            idle: self.idle_compaction.is_some(),
                        })),
                        complete: true,
                        ..Default::default()
                    },
                );
                self.boundary(
                    emit,
                    BoundaryKind::Compacted,
                    wire::IncarnationEnd::default(),
                );
            }
            // A retry says nothing about the sign-in, even a 401: Claude
            // can recover from it by itself, and says so when it can't.
            Message::ApiRetry(retry) => {
                let (error, message) = match (retry.error.as_str(), retry.error_status) {
                    // No status means no answer from the API at all.
                    (UNKNOWN_ERROR, None) => ("", "Can't reach Claude".to_owned()),
                    (error, Some(status)) => (error, format!("HTTP {status}")),
                    (error, None) => (error, String::new()),
                };
                let retry_at_ms = Some(self.shared.now_ms() + retry.retry_delay_ms as i64);
                // A run of failed attempts is one row that moves on with
                // each attempt, under the first attempt's key.
                let key = self
                    .retry_key
                    .get_or_insert_with(|| retry.uuid.clone())
                    .clone();
                self.shared.item(
                    emit,
                    ItemDraft {
                        key,
                        body: item_body(Kind::ApiError(wire::ApiError {
                            error_kind: error.to_owned(),
                            message,
                            will_retry: true,
                            attempt: retry.attempt,
                            max_attempts: retry.max_retries,
                            retry_at_ms,
                        })),
                        complete: true,
                        ..Default::default()
                    },
                );
            }
            Message::ModelRefusalFallback(fallback) => {
                self.model = Some(fallback.fallback_model.clone());
                self.chosen_model = None;
                let reason = without_terminal_codes(
                    &written_opt(fallback.api_refusal_explanation.as_deref())
                        .or_else(|| written_opt(fallback.api_refusal_category.as_deref()))
                        .unwrap_or(fallback.content),
                );
                self.shared.item(
                    emit,
                    ItemDraft {
                        key: fallback.uuid,
                        body: item_body(Kind::ModelSwitch(wire::ModelSwitch {
                            from: fallback.original_model,
                            to: fallback.fallback_model,
                            reason,
                        })),
                        complete: true,
                        ..Default::default()
                    },
                );
            }
            Message::ModelRefusalNoFallback(refusal) => {
                let message = without_terminal_codes(
                    &written_opt(refusal.api_refusal_explanation.as_deref())
                        .unwrap_or(refusal.content),
                );
                self.shared.stopped_by(crate::notice::failed(&message));
                self.shared.item(
                    emit,
                    ItemDraft {
                        key: refusal.uuid,
                        body: item_body(Kind::ApiError(wire::ApiError {
                            error_kind: "refusal".into(),
                            message,
                            ..Default::default()
                        })),
                        complete: true,
                        ..Default::default()
                    },
                );
            }
            Message::LocalCommandOutput(output) => {
                self.slash_output(emit, output.uuid, &without_terminal_codes(&output.content))
            }
            // Claude's own ambient work (memory consolidation and the
            // like) is nothing the person started: no row, no job.
            Message::TaskStarted(task) if task.ambient == Some(true) => {
                self.ambient.insert(task.task_id);
            }
            Message::TaskStarted(task) if self.task_started(emit, &task) => {}
            Message::TaskStarted(task) if self.owned_task_started(&task) => {}
            Message::TaskStarted(task) => self.task_event(
                emit,
                TaskReport {
                    task_id: &task.task_id,
                    description: Some(&task.description),
                    tool_use_id: task.tool_use_id.as_deref(),
                    task_type: task.task_type.as_deref(),
                    backgrounded: task.is_backgrounded == Some(true),
                    ..Default::default()
                },
            ),
            // A task sent to the background after it started says so only
            // here, as a patch. A subagent's end is its notification.
            Message::TaskUpdated(task) if self.subagents.contains_key(&task.task_id) => {
                let call = self.subagents[&task.task_id].call.clone();
                if task.patch.is_backgrounded == Some(true) {
                    self.backgrounded(emit, &call);
                }
            }
            Message::TaskUpdated(task) if self.owned_tasks.contains_key(&task.task_id) => {
                if task.patch.is_backgrounded == Some(true) {
                    let description = task.patch.description.clone().unwrap_or_default();
                    self.owned_backgrounded(&task.task_id, None, &description);
                }
            }
            Message::TaskUpdated(task) => self.task_event(
                emit,
                TaskReport {
                    task_id: &task.task_id,
                    description: task.patch.description.as_deref(),
                    status: task.patch.status.as_deref(),
                    backgrounded: task.patch.is_backgrounded == Some(true),
                    ..Default::default()
                },
            ),
            // A subagent's progress is its own row's; its steps are its own
            // items.
            Message::TaskProgress(task)
                if self.subagents.contains_key(&task.task_id)
                    || self.owned_tasks.contains_key(&task.task_id) => {}
            Message::TaskProgress(task) => self.task_event(
                emit,
                TaskReport {
                    task_id: &task.task_id,
                    description: Some(&task.description),
                    tool_use_id: task.tool_use_id.as_deref(),
                    last_tool_name: task.last_tool_name.as_deref(),
                    usage: Some(&task.usage),
                    summary: task.summary.as_deref(),
                    ..Default::default()
                },
            ),
            Message::TaskNotification(task) if self.task_notified(emit, &task) => {}
            Message::TaskNotification(task) if self.owned_task_notified(emit, &task) => {}
            Message::TaskNotification(task) => self.task_event(
                emit,
                TaskReport {
                    task_id: &task.task_id,
                    tool_use_id: task.tool_use_id.as_deref(),
                    usage: task.usage.as_ref(),
                    status: Some(&task.status),
                    summary: Some(&task.summary),
                    notification: Some(&task.uuid),
                    ..Default::default()
                },
            ),
            Message::BackgroundTasksChanged(changed) => {
                if let Some(tasks) = changed.tasks {
                    let now = self.shared.now_ms();
                    let ambient = &mut self.ambient;
                    let jobs = self.jobs.listed(
                        tasks.into_iter().filter_map(|task| {
                            if task.ambient == Some(true) {
                                ambient.insert(task.task_id);
                                return None;
                            }
                            let kind = job_kind(&task.task_type);
                            Some((task.task_id, task.description, kind))
                        }),
                        now,
                    );
                    let jobs = self.host_jobs(jobs);
                    self.shared.set_jobs(jobs);
                }
            }
            Message::PermissionDenied(denied) => {
                let note = without_terminal_codes(
                    &written_opt(denied.decision_reason.as_deref()).unwrap_or(denied.message),
                );
                let who = denied
                    .agent_id
                    .clone()
                    .filter(|child| self.shared.subagent_running(child));
                self.decide_as(
                    emit,
                    who.as_deref(),
                    &denied.tool_use_id,
                    Decided::Tool(ToolDecisionState {
                        outcome: DecisionOutcome::Denied as i32,
                        grant: None,
                        note,
                    }),
                );
            }
            Message::ElicitationComplete(complete) => {
                let elicitation = complete.elicitation_id;
                let keys: Vec<String> = self.asks.keys().cloned().collect();
                for key in keys {
                    let who = self.asker(&key);
                    let matches = self.open_ask(who.as_deref(), &key).is_some_and(|ask| {
                        matches!(&ask.body, Some(wire::claude_ask::Body::Link(link)) if link.url.contains(&elicitation))
                    }) || key == elicitation;
                    if matches && let Some(ask) = self.close_open_ask(emit, &key) {
                        self.asks.remove(&key);
                        self.emit_ask(
                            emit,
                            who.as_deref(),
                            &ask,
                            Some(ask_item::outcome(wire::AskOutcome::Answered)),
                        );
                    }
                }
            }
            // Tool progress, summaries, suggestions and the rest are
            // Claude's own interface; they stay in the facts ring.
            _ => {}
        }
    }

    pub(super) fn exited(&mut self, emit: &mut Emit, exit: wire::IncarnationEnd) {
        emit.end_incarnation(exit.clone());
        // Before its subagents end: one still running is work cut off.
        self.shared.provider_exited_as(&exit);
        // The subagents it ran end with it, for its cause.
        self.end_all_subagents(emit, &exit);
        self.dismiss_own_asks(emit);
        self.boundary(emit, BoundaryKind::Exited, exit);
        self.jobs.clear();
        self.exited = true;
        self.unanswered.clear();
        self.idle_compaction = None;
        self.early_boundary = None;
        // A message Claude died streaming ends as far as it got.
        if let Some(message) = self.stream.take() {
            for key in self.shared.open_keys(&format!("{message}:")) {
                self.close_streamed(emit, key);
            }
        }
    }

    /// What a scheduling tool's result did to the wake-ups Claude holds.
    /// Headless Claude says nothing of them otherwise, so the interpreter
    /// keeps the set: ScheduleWakeup's result gives the time it fires
    /// (`scheduledFor`), CronCreate's the cron's id, whether it recurs and
    /// its next fire time, CronDelete names the id it removed, and a
    /// ScheduleWakeup with `stop` ends the loop.
    fn scheduled(&mut self, call: &str, name: &str, input: &str, result: Option<&Value>) {
        let result = result.unwrap_or(&Value::Null);
        match name {
            SCHEDULE_WAKEUP_TOOL => {
                let stop = serde_json::from_str::<ScheduleWakeupInput>(input)
                    .is_ok_and(|input| input.stop);
                if stop {
                    let loops = self.wakeup_ids(LOOP_WAKEUP);
                    for id in loops {
                        self.shared.wakeup_gone(&id);
                    }
                } else if let Ok(scheduled) = WakeupScheduled::deserialize(result) {
                    let at_ms = scheduled.scheduled_for;
                    self.shared.wakeup_scheduled(
                        format!("{LOOP_WAKEUP}{at_ms}"),
                        Wakeup {
                            recurring: false,
                            at_ms: Some(at_ms),
                        },
                    );
                }
            }
            CRON_CREATE_TOOL => {
                // A cron whose result does not name it is still pending:
                // kept under its call's id, it only keeps the agent awake.
                let created = CronCreated::deserialize(result).unwrap_or_default();
                let id = created.id.unwrap_or_else(|| call.to_owned());
                self.shared.wakeup_scheduled(
                    format!("{CRON_WAKEUP}{id}"),
                    Wakeup {
                        recurring: created.recurring.unwrap_or(true),
                        // Claude gives it in fractional milliseconds.
                        at_ms: created.next_fire_at.map(|at| at as i64),
                    },
                );
            }
            CRON_DELETE_TOOL => {
                let named = CronNamed::deserialize(result)
                    .or_else(|_| serde_json::from_str::<CronNamed>(input));
                if let Ok(named) = named {
                    self.shared
                        .wakeup_gone(&format!("{CRON_WAKEUP}{}", named.id));
                }
            }
            _ => {}
        }
    }

    /// A wake-up fired, as its command's `wakeup_source` says: the
    /// one-shot it was leaves the set, but only when the firing is surely
    /// its, since a one-shot dropped by mistake is cancelled by the next
    /// suspension. A ScheduleWakeup's firing names its time, which must be
    /// a one-shot's exactly. A cron's names nothing: it is the one-shot
    /// cron due by now only when that is the only one due and no recurring
    /// cron, which could be the one firing, is pending. A recurring cron
    /// stays either way.
    fn woke(&mut self, source: &str, scheduled_for: Option<i64>) {
        let wakeups = self.shared.wakeups();
        let fired = match source {
            "loop_wakeup" => scheduled_for.and_then(|at| {
                wakeups
                    .iter()
                    .find(|(id, wakeup)| {
                        id.starts_with(LOOP_WAKEUP) && !wakeup.recurring && wakeup.at_ms == Some(at)
                    })
                    .map(|(id, _)| id.clone())
            }),
            "schedule_wakeup" => {
                let now = self.shared.now_ms();
                let crons = || wakeups.iter().filter(|(id, _)| id.starts_with(CRON_WAKEUP));
                let due = crons()
                    .filter(|(_, wakeup)| {
                        !wakeup.recurring && wakeup.at_ms.is_none_or(|at| at <= now)
                    })
                    .map(|(id, _)| id.clone())
                    .collect::<Vec<_>>();
                let recurring = crons().any(|(_, wakeup)| wakeup.recurring);
                match due.as_slice() {
                    [one] if !recurring => Some(one.clone()),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(id) = fired {
            self.shared.wakeup_gone(&id);
        }
    }

    fn wakeup_ids(&self, prefix: &str) -> Vec<String> {
        self.shared
            .wakeups()
            .keys()
            .filter(|id| id.starts_with(prefix))
            .cloned()
            .collect()
    }

    /// Claude took the message with this uuid: an agent message is
    /// consumed.
    fn taken(&mut self, uuid: &str) {
        if let Some(client) = self.clients.get(uuid)
            && client.message
        {
            let id = client.id.clone();
            self.clients.remove(uuid);
            self.shared.message_consumed(&id);
            self.shared.turn_started();
        }
    }

    // --- system ----------------------------------------------------------

    fn init(&mut self, emit: &mut Emit, init: &SystemInitMessage) {
        self.shared.provider_started();
        let session = written(&init.session_id);
        let previous = self.session.clone();
        self.session = session.clone().or(previous.clone());
        if let Some(model) = written(&init.model) {
            self.model = Some(model);
        }
        if let Some(mode) = written(init.permission_mode.as_str()) {
            self.mode.seen(&mode);
        }
        if let Some(effort) = &init.effort {
            self.effort = effort.clone();
        }
        if let Some(servers) = &init.mcp_servers {
            self.servers = server_health(
                servers
                    .iter()
                    .map(|server| (server.name.as_str(), server.status.as_str(), "")),
            );
        }
        let changed = session.is_some() && session != previous;
        // A reset's boundary names the session it began once one does.
        let cleared = self.cleared.take();
        // The session the process launched under is saved already; one it
        // moved to (a reset's) is the one the next incarnation resumes.
        if changed
            && (previous.is_some() || cleared.is_some())
            && let Some(id) = &session
        {
            emit.effect(Effect::ProviderSession { id: id.clone() });
        }
        if let Some(key) = &cleared {
            self.boundary_at(
                emit,
                key.clone(),
                BoundaryKind::Cleared,
                wire::IncarnationEnd::default(),
            );
        }
        // Claude repeats its init at every turn; only a new process or a
        // new session it did not reset to is a boundary.
        let kind = self
            .coming_boundary()
            .or_else(|| (changed && cleared.is_none()).then_some(BoundaryKind::Forked));
        self.exited = false;
        self.inits += 1;
        let Some(kind) = kind else {
            return;
        };
        // A prompt that went in first already drew this boundary above it.
        match self.early_boundary.take() {
            Some(key) if kind != BoundaryKind::Forked => self.early_boundary_at(emit, key, kind),
            _ => {
                self.boundary(emit, kind, wire::IncarnationEnd::default());
            }
        }
    }

    /// Claude reports one window's status at a time, with every window's
    /// use: the named window takes the status, and every other keeps the
    /// last status stated for it until it resets. A window whose reported
    /// reset is later than the one held has reset, so the status stated for
    /// it is dropped (back to unknown) before the report is applied: a
    /// window stated near or reached reads so only until it resets. The
    /// overall state is the report's own.
    fn rate_limit(&mut self, info: &RateLimitInfo) {
        let state = match info.status.as_str() {
            "allowed" => UsageState::Ok,
            "allowed_warning" => UsageState::NearLimit,
            "rejected" => UsageState::Blocked,
            _ => UsageState::Unspecified,
        };
        let usage = self.usage.get_or_insert_with(crate::unknown::claude_usage);
        usage.state = state as i32;
        for (name, window) in info.unified_windows.iter().flatten() {
            report_window(
                claude_window(usage, name),
                window.utilization,
                window.resets_at.map(|at| at * 1000),
            );
        }
        if let Some(name) = info
            .rate_limit_type
            .as_deref()
            .filter(|name| !name.is_empty())
        {
            let listed = info
                .unified_windows
                .as_ref()
                .is_some_and(|windows| windows.contains_key(name));
            let meter = claude_window(usage, name);
            if !listed {
                report_window(
                    meter,
                    info.utilization,
                    info.resets_at.map(|at| at as i64 * 1000),
                );
            }
            meter.state = state as i32;
        }
    }

    /// What Claude reports of a task that is not a subagent: progress goes
    /// to the active tasks and the background list only. A call the task
    /// went on from in the background finished with its own result, final
    /// with its turn; the task's notification at its end is an item of its
    /// own, the first of the turn Claude runs to report it when nothing
    /// else runs.
    fn task_event(&mut self, emit: &mut Emit, report: TaskReport) {
        let id = report.task_id.to_owned();
        if id.is_empty() || self.ambient.contains(&id) {
            return;
        }
        let now = self.shared.now_ms();
        let task = self.active_tasks.entry(id.clone()).or_insert(TaskState {
            at_ms: now,
            description: String::new(),
            state: WireTaskState::Running as i32,
            tool_count: 0,
            last_tool: String::new(),
            tool_key: String::new(),
            tokens: 0,
            shell: false,
            background: false,
        });
        if report.task_type == Some("local_bash") {
            task.shell = true;
        }
        if let Some(description) = written_opt(report.description) {
            task.description = description;
        }
        if let Some(tool) = written_opt(report.tool_use_id) {
            task.tool_key = tool;
        }
        if let Some(last) = written_opt(report.last_tool_name) {
            task.last_tool = last;
        }
        if let Some(usage) = report.usage {
            task.tool_count = usage.tool_uses;
            task.tokens = usage.total_tokens;
        }
        if let Some(status) = report.status {
            task.state = match status {
                "completed" => WireTaskState::Completed,
                "failed" => WireTaskState::Failed,
                "killed" | "stopped" | "cancelled" => WireTaskState::Stopped,
                _ => WireTaskState::Running,
            } as i32;
        }
        let (key, state, shell) = (task.tool_key.clone(), task.state, task.shell);
        let running = state == WireTaskState::Running as i32;
        // A call sent to the background is a job of the agent's while its
        // task runs, and its row says so.
        if let Some(tool) = self.tools.get_mut(&key)
            && (tool.background || report.backgrounded)
        {
            if running && report.backgrounded {
                let kind = if shell {
                    wire::BackgroundKind::Shell
                } else {
                    wire::BackgroundKind::Other
                };
                let (command, at_ms) = (JobInput::command(&tool.input), tool.at_ms);
                self.jobs.launched(&id, &key, command, at_ms, kind);
                if !tool.background {
                    tool.background = true;
                    self.emit_tool(emit, &key);
                }
            }
            if let Some(task) = self.active_tasks.get_mut(&id) {
                task.background = true;
            }
        }
        // A job that ended leaves the list, whether or not its call was
        // shown.
        if !running && let Some(jobs) = self.jobs.ended(&id) {
            let jobs = self.host_jobs(jobs);
            self.shared.set_jobs(jobs);
            // A job that ran to its end between turns is reported in a turn
            // Claude starts itself. One stopped is not, as far as the
            // recordings show.
            if ran_out(state) {
                self.shared.turn_owed();
            }
        } else if let Some(jobs) = self.jobs.current() {
            let jobs = self.host_jobs(jobs);
            self.shared.set_jobs(jobs);
        }
        let Some(uuid) = report.notification else {
            return;
        };
        let Some(task) = self.active_tasks.remove(&id) else {
            return;
        };
        // A task of a call in the foreground ends with that call's own
        // result.
        if !task.background && self.tools.contains_key(&key) {
            return;
        }
        if ran_out(task.state) && !self.shared.is_busy() {
            self.shared.turn_started();
        }
        let said = written_opt(report.summary).unwrap_or_default();
        crate::claude_common::write_notification(
            &mut self.shared,
            emit,
            uuid,
            task.to_wire(&id),
            &said,
            Some(now),
        );
    }

    // --- streams ---------------------------------------------------------

    fn stream_event(&mut self, emit: &mut Emit, event: &StreamEvent, parent: &str) {
        // A subagent's stream is its own; its whole assistant frame carries
        // the calls it makes.
        if !parent.is_empty() {
            return;
        }
        match event {
            StreamEvent::MessageStart { message, .. } => {
                self.stream = written(&message.id);
                self.streaming_calls.clear();
                self.last_request_ms = Some(self.shared.now_ms());
                self.usage_seen(&message.usage);
                self.shared.turn_started();
            }
            StreamEvent::ContentBlockStart {
                index,
                content_block,
                ..
            } => {
                let Some(message) = self.stream.clone() else {
                    return;
                };
                let key = format!("{message}:{index}");
                match content_block {
                    ContentBlock::Text { text, .. } => self.open_block(emit, key, text, false),
                    ContentBlock::Thinking { thinking, .. } => {
                        self.open_block(emit, key, thinking, true)
                    }
                    // A shell call waits for what it is for; anything
                    // else is drawn from its name until its input arrives.
                    ContentBlock::ToolUse { id, name, .. } if name == SHELL_TOOL => {
                        self.streaming_calls.insert(
                            *index,
                            StreamingCall {
                                id: id.clone(),
                                name: name.clone(),
                                json: String::new(),
                            },
                        );
                    }
                    ContentBlock::ToolUse { id, name, .. } => {
                        self.tool_seen(emit, id, name, None);
                    }
                    _ => {}
                }
            }
            StreamEvent::ContentBlockDelta { index, delta, .. } => {
                let Some(message) = self.stream.clone() else {
                    return;
                };
                let key = format!("{message}:{index}");
                let appended = match delta {
                    StreamDelta::Text { text, .. } => text,
                    StreamDelta::Thinking { thinking, .. } => thinking,
                    StreamDelta::ToolInput { partial_json, .. } => {
                        return self.call_streamed(emit, *index, partial_json);
                    }
                    _ => return,
                };
                self.shared.append(emit, &key, appended);
            }
            StreamEvent::ContentBlockStop { index, .. } => {
                self.streaming_calls.remove(index);
                let Some(message) = self.stream.clone() else {
                    return;
                };
                self.close_streamed(emit, format!("{message}:{index}"));
            }
            StreamEvent::MessageDelta { usage, .. } => self.context_seen(
                usage.input_tokens,
                usage.cache_creation_input_tokens,
                usage.cache_read_input_tokens,
            ),
            StreamEvent::MessageStop { .. } => self.stream = None,
            StreamEvent::Unknown(_) => {}
        }
    }

    /// More of a shell call's input. The call is drawn once its
    /// description has arrived, with as much of the command's first line as
    /// has arrived under it, and grows with that line until its end; the
    /// whole command comes with the finished call. Before its description
    /// the call is not drawn at all: its row would have to change shape when
    /// the description arrived. Claude is asked to write the description
    /// first; when it writes the command first, the call appears just
    /// before it is complete.
    fn call_streamed(&mut self, emit: &mut Emit, index: u32, json: &str) {
        let Some(call) = self.streaming_calls.get_mut(&index) else {
            return;
        };
        call.json.push_str(json);
        let fields = streamed::string_fields(&call.json);
        let field = |key: &str| fields.iter().find(|field| field.key == key);
        let Some(description) =
            field("description").filter(|field| field.complete && !field.value.trim().is_empty())
        else {
            return;
        };
        let (command, line_ended) = match field("command") {
            Some(field) => match field.value.split_once('\n') {
                Some((line, _)) => (line, true),
                None => (field.value.as_str(), field.complete),
            },
            None => ("", false),
        };
        let input = serde_json::to_value(StreamedShell {
            description: &description.value,
            command,
        })
        .expect("two strings serialize");
        let (id, name) = (call.id.clone(), call.name.clone());
        // Past the first line nothing drawn changes until the call is
        // finished, so the rest of the input is not read.
        if line_ended {
            self.streaming_calls.remove(&index);
        }
        self.tool_seen(emit, &id, &name, Some(&input));
    }

    fn open_block(&mut self, emit: &mut Emit, key: String, text: &str, thinking: bool) {
        let body = if thinking {
            item_body(Kind::Thinking(wire::Thinking { complete: false }))
        } else {
            item_body(Kind::Message(wire::Text { complete: false }))
        };
        self.shared.item(
            emit,
            ItemDraft {
                key,
                text: text.to_owned(),
                body,
                ..Default::default()
            },
        );
    }

    /// A streamed block ends as far as it streamed.
    fn close_streamed(&mut self, emit: &mut Emit, key: String) {
        if let Some(open) = self.shared.open_item(&key).cloned() {
            let thinking = matches!(
                wire::ClaudeItem::decode(open.body.as_slice()).map(|item| item.kind),
                Ok(Some(Kind::Thinking(_)))
            );
            self.close_block(emit, key, open.text, thinking);
        }
    }

    fn close_block(&mut self, emit: &mut Emit, key: String, text: String, thinking: bool) {
        let (body, (text, attachments)) = if thinking {
            (
                item_body(Kind::Thinking(wire::Thinking { complete: true })),
                (text, Vec::new()),
            )
        } else {
            (
                item_body(Kind::Message(wire::Text { complete: true })),
                crate::shared::parse_reply(text),
            )
        };
        self.shared.item(
            emit,
            ItemDraft {
                key: key.clone(),
                text,
                attachments,
                body,
                complete: true,
                ..Default::default()
            },
        );
        if !thinking {
            self.shared.note_message(&key);
            self.shared.reply_said(emit, &key);
        }
    }

    fn usage_seen(&mut self, usage: &Usage) {
        self.context_seen(
            Some(usage.input_tokens),
            usage.cache_creation_input_tokens,
            usage.cache_read_input_tokens,
        );
        // Only a request that wrote to the cache says how long it lives;
        // one that only read it leaves what the last write said.
        if let Some(created) = &usage.cache_creation {
            let hour = created.ephemeral_1h_input_tokens.unwrap_or(0);
            let minutes = created.ephemeral_5m_input_tokens.unwrap_or(0);
            if hour + minutes > 0 {
                self.cache_hour = Some(hour > 0);
            }
        }
    }

    /// The tokens a request sent: what the context holds now.
    fn context_seen(&mut self, input: Option<u64>, created: Option<u64>, read: Option<u64>) {
        let tokens = [input, created, read].into_iter().flatten().sum::<u64>();
        if tokens > 0 {
            self.context_tokens = Some(tokens);
        }
    }

    /// Claude rejected the credential: the sign-in problem the strip
    /// shows until Claude reports an account again.
    /// When the spent usage windows reset.
    fn spent_until(&self) -> Option<i64> {
        self.usage.as_ref().and_then(|usage| {
            crate::notice::spent_until(
                usage
                    .windows
                    .iter()
                    .filter_map(|window| window.meter.as_ref()),
            )
        })
    }

    fn sign_in_failed(&mut self, message: &str) {
        let account = self
            .sign_in
            .as_ref()
            .map(|sign_in| sign_in.account.clone())
            .unwrap_or_default();
        self.sign_in = Some(SignIn {
            state: SignInState::Failed as i32,
            account,
            message: message.to_owned(),
        });
    }

    // --- whole messages --------------------------------------------------

    fn assistant(&mut self, emit: &mut Emit, assistant: &AssistantMessage) {
        let message = &assistant.message;
        self.shared.turn_started();
        let message_id = message.id.clone();
        if let Some(model) = written(&message.model)
            && model != "<synthetic>"
        {
            self.model = Some(model);
        }
        self.usage_seen(&message.usage);
        let blocks = &message.content;
        if let Some(error) = assistant
            .error
            .as_ref()
            .and_then(|error| written(error.as_str()))
        {
            let text = blocks_text(blocks);
            if error == AUTHENTICATION_FAILED {
                self.sign_in_failed(&text);
            }
            self.shared.stopped_by(crate::claude_common::blocked_by(
                &error,
                &text,
                self.spent_until(),
            ));
            self.shared.item(
                emit,
                ItemDraft {
                    key: assistant.uuid.clone(),
                    body: item_body(Kind::ApiError(wire::ApiError {
                        error_kind: error,
                        message: text,
                        ..Default::default()
                    })),
                    complete: true,
                    ..Default::default()
                },
            );
            return;
        }
        if message.model != "<synthetic>" {
            crate::notice::model_answered(&mut self.sign_in);
        }
        let base = self.blocks.get(&message_id).copied().unwrap_or(0);
        // A built-in command Claude runs itself answers as the `<synthetic>`
        // model: the answer is the command's output, not a reply.
        if message.model == "<synthetic>"
            && !blocks.is_empty()
            && blocks
                .iter()
                .all(|block| matches!(block, ContentBlock::Text { .. }))
        {
            self.blocks.insert(message_id.clone(), base + 1);
            let key = format!("{message_id}:{base}");
            let text = blocks_text(blocks);
            match self.slash.take() {
                Some(slash) => self.slash_item(emit, key, text, &slash),
                None => {
                    self.synthetic = Some((key.clone(), text.clone()));
                    self.slash_item(emit, key, text, "");
                }
            }
            return;
        }
        self.blocks
            .insert(message_id.clone(), base + blocks.len() as u32);
        for (offset, block) in blocks.iter().enumerate() {
            let key = format!("{message_id}:{}", base + offset as u32);
            match block {
                ContentBlock::Text { text, .. } => self.close_block(emit, key, text.clone(), false),
                ContentBlock::Thinking { thinking, .. } => {
                    self.close_block(emit, key, thinking.clone(), true)
                }
                // Claude keeps a redacted block's thinking to itself.
                ContentBlock::RedactedThinking { .. } => {
                    self.close_block(emit, key, String::new(), true)
                }
                ContentBlock::ToolUse {
                    id, name, input, ..
                } => {
                    self.tool_seen(emit, id, name, Some(input));
                }
                other => self.shared.item(
                    emit,
                    ItemDraft {
                        key,
                        body: item_body(Kind::Unrecognized(wire::Unrecognized {
                            fact_type: format!("assistant/{}", other.kind()),
                            summary: String::new(),
                        })),
                        complete: true,
                        ..Default::default()
                    },
                ),
            }
        }
    }

    fn tool_seen(&mut self, emit: &mut Emit, id: &str, name: &str, input: Option<&Value>) {
        if id.is_empty() {
            return;
        }
        let (server, tool_name) = split_tool_name(name);
        let status = is_status_tool(&server, &tool_name);
        if status
            && let Some(input) = input
            && let Some(working_on) = status_working_on(input.to_string().as_bytes())
        {
            self.shared.set_working_on(working_on);
        }
        let now = self.shared.now_ms();
        let planning = self.mode.in_force();
        let tool = self
            .tools
            .entry(id.to_owned())
            .or_insert_with(|| Tool::running(name, now, planning, ()));
        if let Some(input) = input {
            tool.set_input(input);
        }
        self.emit_tool(emit, id);
    }

    fn user(&mut self, emit: &mut Emit, user: &UserMessageOutput) {
        let content = &user.message.content;
        if let MessageContent::Blocks(blocks) = content {
            for block in blocks {
                if let ContentBlock::ToolResult {
                    tool_use_id,
                    content,
                    is_error,
                    ..
                } = block
                {
                    self.tool_result(
                        emit,
                        tool_use_id,
                        content.as_ref(),
                        is_error.unwrap_or(false),
                        user.tool_use_result.as_ref(),
                    );
                }
            }
        }
        // The compaction summary Claude writes back is its own; the SDK's
        // compaction row carries the counts.
        if message_text(content).trim_start().starts_with(INTERRUPTED) {
            self.interrupted = true;
        }
    }

    /// Claude replays a prompt sent into the running turn when it takes it:
    /// before the turn's result it joined that turn at a tool boundary and
    /// its item is marked steered; after it, no boundary was left and it
    /// opened a turn of its own as an ordinary prompt.
    fn steer_replayed(&mut self, emit: &mut Emit, uuid: &str) {
        let Some(client) = self.clients.get(uuid).filter(|client| !client.message) else {
            return;
        };
        let id = client.id.clone();
        let Some(entry) = self.shared.steer_reflected(|entry| entry.input_id == id) else {
            return;
        };
        self.clients.remove(uuid);
        let steered = self.shared.is_busy();
        let body = if steered {
            Kind::Steer(wire::Steer {})
        } else {
            self.shared.turn_started();
            Kind::Prompt(self.shared.prompt(&entry.input_id))
        };
        self.shared.item(
            emit,
            ItemDraft {
                key: uuid.to_owned(),
                text: entry.text,
                attachments: entry.attachments,
                input_id: entry.input_id,
                body: item_body(body),
                complete: true,
                ..Default::default()
            },
        );
        if steered {
            self.shared.steered(uuid);
        } else {
            crate::claude_common::input_written(&mut self.shared, uuid);
        }
    }

    fn tool_result(
        &mut self,
        emit: &mut Emit,
        id: &str,
        content: Option<&stream::ToolResultBody>,
        is_error: bool,
        result: Option<&Value>,
    ) {
        let output = tool_result_text(content);
        let now = self.shared.now_ms();
        let said = self
            .tools
            .get(id)
            .filter(|tool| !tool.child_agent_id.is_empty())
            .and_then(|tool| self.last_said(&tool.child_agent_id));
        self.call_returned(emit, id, is_error, &output, result);
        let Some(tool) = self.tools.get_mut(id) else {
            self.shared.result_without_call("a user message");
            return;
        };
        if tool.server.is_empty() && !is_error {
            let (name, input) = (tool.name.clone(), tool.input.clone());
            self.scheduled(id, &name, &input, result);
        }
        let Some(tool) = self.tools.get_mut(id) else {
            return;
        };
        let denied = tool
            .decision
            .as_ref()
            .is_some_and(|decision| decision.outcome == DecisionOutcome::Denied as i32);
        // A subagent launched, or continued, in the background: the call
        // finishes as launched, and what its result says is for the model.
        if !is_error && runs_subagent(tool) && launched_in_background(result, &output) {
            tool.finish_as_launched(now);
            return self.emit_tool(emit, id);
        }
        tool.state = if denied {
            ToolState::Denied
        } else if is_error {
            ToolState::Failed
        } else {
            ToolState::Succeeded
        } as i32;
        // A denial's result is the rejection amux wrote; the person's note
        // is on the decision.
        tool.outcome_text = if denied && output.starts_with(crate::claude_answers::REJECTED) {
            String::new()
        } else if tool.state == ToolState::Succeeded as i32 && runs_subagent(tool) {
            subagent_answer(said.as_deref(), output)
        } else {
            output
        };
        tool.take_result(result);
        // A question nothing here closed: Claude's own record says how.
        if tool.question && tool.asked.is_none() {
            tool.asked = Some(match result.map(AnsweredResult::deserialize) {
                Some(Ok(answered)) if !is_error => ask_item::recorded_by_claude(
                    &question_ask_text(&tool.input),
                    &answered.answers,
                    &answered.annotations,
                ),
                _ => ask_item::dismissed(),
            });
        }
        tool.ended_at_ms.get_or_insert(now);
        tool.apply_to_tasks(&mut self.tasks, result.unwrap_or(&Value::Null));
        self.emit_tool(emit, id);
    }

    /// A local command's output. Output no command typed through amux
    /// asked for is Claude's note on a setting amux changed (its "Set model
    /// to" after a model chosen from the settings), which the snapshot
    /// already shows: it draws nothing.
    fn slash_output(&mut self, emit: &mut Emit, key: String, output: &str) {
        let output = local_output(output).unwrap_or_else(|| output.to_owned());
        let Some(slash) = self.slash.take() else {
            return;
        };
        self.slash_item(emit, key, output, &slash);
    }

    /// A slash command's output item, the command as typed (`/name args`).
    fn slash_item(&mut self, emit: &mut Emit, key: String, output: String, slash: &str) {
        let (command, args) = slash.split_once(char::is_whitespace).unwrap_or((slash, ""));
        let (command, args) = (command.to_owned(), args.trim().to_owned());
        self.shared.item(
            emit,
            ItemDraft {
                key,
                text: output,
                body: item_body(Kind::Slash(wire::SlashOutput { command, args })),
                complete: true,
                ..Default::default()
            },
        );
    }

    fn result(&mut self, emit: &mut Emit, result: &ResultMessage) {
        // A result of a kind this build does not know still carries the
        // fields every result does.
        let unknown = match result {
            ResultMessage::Unknown(raw) => ResultError::deserialize(&raw.raw).ok(),
            _ => None,
        };
        let (common, errors): (Option<&ResultCommon>, &[String]) = match result {
            ResultMessage::Success(success) => (Some(&success.common), &[]),
            ResultMessage::ErrorDuringExecution(error)
            | ResultMessage::ErrorMaxTurns(error)
            | ResultMessage::ErrorMaxBudgetUsd(error)
            | ResultMessage::ErrorMaxStructuredOutputRetries(error) => {
                (Some(&error.common), &error.errors)
            }
            ResultMessage::Unknown(_) => match &unknown {
                Some(error) => (Some(&error.common), &error.errors),
                None => (None, &[]),
            },
        };
        // Any result states the window, the main thread's model's.
        if let Some(window) = common
            .and_then(|common| common.model_usage.as_ref())
            .and_then(|models| context_window(models, self.model.as_deref().unwrap_or_default()))
        {
            self.context_window = Some(window);
        }
        if let Some(common) = common
            && self.idle_compaction_over(common)
        {
            return;
        }
        if common.is_some_and(|common| self.foreign(common)) {
            return;
        }
        // A subagent's asks are its own, and outlive the turn.
        self.dismiss_own_asks(emit);
        // A command that ran a turn (a custom command or a skill) wrote no
        // output of its own; a later note is not its.
        self.slash = None;
        let subtype = result.subtype();
        let aborted = common
            .and_then(|common| common.terminal_reason.as_deref())
            .is_some_and(|reason| reason.starts_with("aborted"));
        // An API failure ends the turn with subtype success and is_error;
        // the assistant row before it already carried the error.
        let api_failure = common.is_some_and(|common| common.is_error);
        let outcome = if std::mem::take(&mut self.interrupted) || aborted {
            TurnOutcome::Interrupted
        } else if subtype == "success" && !api_failure {
            TurnOutcome::Completed
        } else {
            TurnOutcome::Failed
        };
        let uuid = common
            .map(|common| common.uuid.as_str())
            .unwrap_or_default();
        if outcome == TurnOutcome::Failed && subtype != "success" {
            self.shared
                .stopped_by(crate::notice::failed(&errors.join("; ")));
            self.shared.item(
                emit,
                ItemDraft {
                    key: format!("{uuid}:error"),
                    body: item_body(Kind::ApiError(wire::ApiError {
                        error_kind: subtype.to_owned(),
                        message: errors.join("; "),
                        ..Default::default()
                    })),
                    complete: true,
                    ..Default::default()
                },
            );
        }
        // A failure's words: Claude's errors, or for an API failure the
        // result's text, which its error row already showed.
        let detail = (outcome == TurnOutcome::Failed).then(|| match result {
            ResultMessage::Success(success) => success.result.clone(),
            _ => errors.join("; "),
        });
        let Some(turn) = self.shared.turn_ended(emit, outcome, detail) else {
            return;
        };
        let at_ms = self.shared.now_ms();
        let started_at_ms = common.map_or(turn.started_at_ms, |common| {
            at_ms - common.duration_ms as i64
        });
        self.shared.item(
            emit,
            ItemDraft {
                key: format!("turn:{}", turn.id),
                body: item_body(Kind::Turn(TurnItem {
                    turn_id: turn.id,
                    outcome: turn.outcome,
                    started_at_ms,
                })),
                at_ms: Some(at_ms),
                complete: true,
                turn: Some(turn.id),
                ..Default::default()
            },
        );
        // A finished turn's calls never change: work they left running in
        // the background reports in a notification of its own.
        self.tools.clear();
        self.blocks.clear();
    }

    /// Whether `result` answers the `/compact` amux sent while the agent
    /// sat idle, however it went: it was nobody's turn, so it ends none,
    /// and the queue moves again.
    fn idle_compaction_over(&mut self, common: &ResultCommon) -> bool {
        let Some(uuid) = self.idle_compaction.as_ref().map(|sent| sent.uuid.as_str()) else {
            return false;
        };
        let answers = common.user_message_uuid.as_deref() == Some(uuid)
            || common
                .user_message_uuids
                .iter()
                .flatten()
                .any(|named| named == uuid);
        if answers {
            self.unanswered.remove(uuid);
            self.idle_compaction = None;
            self.shared.housekeeping_ended();
        }
        answers
    }

    /// Whether `result` ends work of Claude's own while a message amux
    /// handed it is unanswered: it names none of amux's messages, or names
    /// none at all and is not a person's. Such a result changes nothing of
    /// the person's turn. Any other answers the messages it names, or all
    /// of them when it names none.
    fn foreign(&mut self, common: &ResultCommon) -> bool {
        let named: BTreeSet<&str> = common
            .user_message_uuids
            .iter()
            .flatten()
            .chain(&common.user_message_uuid)
            .map(String::as_str)
            .collect();
        if !self.unanswered.is_empty() {
            let foreign = if named.is_empty() {
                common
                    .origin
                    .as_ref()
                    .and_then(|origin| origin.kind.as_deref())
                    .is_some_and(|kind| kind != "human")
            } else {
                !named.iter().any(|uuid| self.unanswered.contains(*uuid))
            };
            if foreign {
                return true;
            }
        }
        if named.is_empty() {
            self.unanswered.clear();
        } else {
            self.unanswered
                .retain(|uuid| !named.contains(uuid.as_str()));
        }
        false
    }

    // --- control ---------------------------------------------------------

    fn control_request_in(&mut self, emit: &mut Emit, request: ControlRequest, payload: &[u8]) {
        let request_id = request.request_id;
        match request.request {
            ControlRequestBody::CanUseTool(asked) => self.can_use_tool(emit, &request_id, asked),
            ControlRequestBody::Elicitation(elicitation) => {
                let server = elicitation.mcp_server_name;
                let message = without_terminal_codes(&elicitation.message);
                let (body, shape) = if elicitation.mode.as_deref() == Some("url") {
                    (
                        wire::claude_ask::Body::Link(LinkAsk {
                            server,
                            message,
                            url: elicitation.url.unwrap_or_default(),
                        }),
                        AnswerShape::Link,
                    )
                } else {
                    (
                        wire::claude_ask::Body::Form(FormAsk {
                            server,
                            message,
                            // The schema as Claude wrote it, key order kept.
                            schema_json: json_as_written(payload, &["request", "requested_schema"])
                                .unwrap_or_default(),
                        }),
                        AnswerShape::Form,
                    )
                };
                // Claude names no agent on a tool server's form: it is the
                // form of the one agent with a call to that server running.
                let server = match &body {
                    wire::claude_ask::Body::Link(link) => link.server.clone(),
                    wire::claude_ask::Body::Form(form) => form.server.clone(),
                    _ => String::new(),
                };
                let who = self.form_owner(&server);
                self.asks.insert(
                    request_id.clone(),
                    AskMeta {
                        tool_use_id: String::new(),
                        input: String::new(),
                        suggestions: Vec::new(),
                        shape,
                        agent: who.clone(),
                    },
                );
                let ask = wire::ClaudeAsk {
                    item_key: ask_item::key(&request_id),
                    key: request_id,
                    body: Some(body),
                    opened_at_ms: self.shared.now_ms(),
                };
                self.emit_ask(emit, who.as_deref(), &ask, None);
                match who {
                    Some(child) => self.shared.subagent(emit, &child).open_ask(ask),
                    None => self.shared.open_ask(ask),
                }
            }
            other => emit.effect(super::write(&stream::Input::ControlResponse(
                ControlResponse::error(
                    request_id,
                    format!("amux does not handle {}", other.kind()),
                ),
            ))),
        }
    }

    fn can_use_tool(&mut self, emit: &mut Emit, request_id: &str, asked: CanUseToolRequest) {
        let name = &asked.tool_name;
        let input = &asked.input;
        let tool_use_id = asked.tool_use_id.clone();
        // A subagent's ask is its own, in its own chat.
        let who = asked
            .agent_id
            .clone()
            .filter(|child| !child.is_empty())
            .filter(|child| self.subagent_runs(child));
        // The call's row may not have been written yet: the request names
        // it, so the ask always has an item to point at.
        match &who {
            Some(child) => {
                let now = self.shared.now_ms();
                if let Some(sub) = self.subagents.get_mut(child) {
                    let mut view = self.shared.subagent(emit, child);
                    sub.conversation
                        .tool_seen(&mut view, &tool_use_id, name, Some(input), now);
                }
            }
            None => self.tool_seen(emit, &tool_use_id, name, Some(input)),
        }
        let (server, tool) = split_tool_name(name);
        // An ask Claude says may offer no persistent rule offers no scope:
        // a rule sent back would be narrowed or dropped, and amux would
        // record a grant Claude never applied.
        let suggestions = if asked.suppress_always_allow_rule == Some(true) {
            Vec::new()
        } else {
            asked.permission_suggestions.clone().unwrap_or_default()
        };
        let (body, shape) = match tool.as_str() {
            QUESTION_TOOL if server.is_empty() => {
                let question = question_ask(input);
                let questions = question
                    .questions
                    .iter()
                    .map(|question| {
                        (
                            question.question.clone(),
                            question
                                .options
                                .iter()
                                .map(|option| option.label.clone())
                                .collect(),
                            question.multi_select,
                        )
                    })
                    .collect();
                (
                    wire::claude_ask::Body::Question(question),
                    AnswerShape::Question(questions),
                )
            }
            PLAN_TOOL if server.is_empty() => {
                if who.is_none()
                    && let Some(plan) = crate::claude_common::plan_text(input)
                {
                    self.shared.plan_written(&plan);
                }
                let switch = crate::claude_common::plan_switch(self.offers_auto(), self.never_ask)
                    .to_owned();
                (
                    wire::claude_ask::Body::Plan(plan_ask(&switch)),
                    AnswerShape::Plan {
                        switch,
                        back: self.mode.back().to_owned(),
                    },
                )
            }
            _ => {
                let reason = match &asked.decision_reason {
                    Some(reason) => without_terminal_codes(reason),
                    // Claude names the path a command would write even
                    // inside its folder, where it asks only because writes
                    // need asking; only a path beyond the folder is the
                    // reason.
                    None => written_opt(asked.blocked_path.as_deref())
                        .filter(|path| !self.in_folder(path))
                        .map(|path| format!("outside the allowed directories: {path}"))
                        .unwrap_or_default(),
                };
                (
                    wire::claude_ask::Body::Permission(ClaudePermissionAsk {
                        tool_name: tool.clone(),
                        input: Some(tool_input(
                            &tool,
                            &server,
                            input,
                            old_source(&asked.extensions),
                        )),
                        scopes: permission_scopes(&suggestions),
                        reason,
                        description: without_terminal_codes(
                            &written_opt(asked.description.as_deref())
                                .or_else(|| written_opt(asked.title.as_deref()))
                                .unwrap_or_default(),
                        ),
                        default_to_no: asked.default_to_no == Some(true),
                        server: server.clone(),
                    }),
                    AnswerShape::Permission,
                )
            }
        };
        self.asks.insert(
            request_id.to_owned(),
            AskMeta {
                tool_use_id: tool_use_id.clone(),
                input: input.to_string(),
                suggestions: suggestions
                    .iter()
                    .map(|suggestion| {
                        serde_json::to_value(suggestion)
                            .expect("a permission change serializes")
                            .to_string()
                    })
                    .collect(),
                shape,
                agent: who.clone(),
            },
        );
        let drawn = match &who {
            Some(child) => self
                .subagents
                .get(child)
                .and_then(|sub| sub.conversation.tools.get(&tool_use_id))
                .is_some_and(|tool| !tool.hidden),
            None => self
                .tools
                .get(&tool_use_id)
                .is_some_and(|tool| !tool.hidden),
        };
        let ask = wire::ClaudeAsk {
            key: request_id.to_owned(),
            item_key: if drawn { tool_use_id } else { String::new() },
            body: Some(body),
            opened_at_ms: self.shared.now_ms(),
        };
        match who {
            Some(child) => self.shared.subagent(emit, &child).open_ask(ask),
            None => self.shared.open_ask(ask),
        }
    }

    /// Asks Claude what it applied from its settings and this session's
    /// changes; the answer carries the effort it runs at.
    fn ask_settings(&mut self, emit: &mut Emit) {
        self.control_request(
            emit,
            Request::Settings,
            ControlRequestBody::GetSettings(Default::default()),
        );
    }

    /// Responses to requests: the interpreter's own, matched by id, and
    /// the agent process's initialize, recognised by its shape.
    fn control_response_in(&mut self, emit: &mut Emit, response: ControlResponse) {
        let ok = response.response.subtype == ControlOutcome::Success;
        match self.requests.remove(response.request_id()) {
            Some(Request::Model(model)) if ok => {
                // Taken: its host keeps a person's pick from here.
                if let Some(model) = &model {
                    emit.picked_model(model.clone());
                }
                self.chosen_model.clone_from(&model);
                self.model = model.or(self.model.take());
                self.ask_settings(emit);
            }
            Some(Request::Mode(mode)) if ok => {
                self.mode.seen(&mode);
            }
            Some(Request::StopJob(task)) if !ok => {
                let error = response.response.error.as_deref().unwrap_or_default();
                self.stop_refused(&task, without_terminal_codes(error));
            }
            Some(Request::Title) => {
                if ok
                    && let Some(Ok(SessionTitleResult {
                        title: Some(title), ..
                    })) = response.result()
                {
                    self.shared.provider_titled(&title);
                }
                // An untitled answer leaves the next prompt to ask again.
                self.title_asked = !self.shared.wants_title();
            }
            Some(Request::Effort(Some(effort))) if ok => {
                emit.picked_effort(effort.clone());
                self.effort = Some(effort);
            }
            Some(Request::Effort(None)) if ok => self.ask_settings(emit),
            Some(Request::Settings) if ok => {
                let Some(Ok(settings)) = response.result::<SettingsResult>() else {
                    return;
                };
                if let Some(effort) = settings.applied.effort {
                    self.effort = Some(effort);
                }
                // Claude names its model in its init only once a turn
                // starts; until then the applied settings say which it is.
                if self.model.is_none()
                    && let Some(model) = settings.applied.model
                {
                    self.model = Some(model);
                }
            }
            Some(_) => {}
            None => self.agent_answer(emit, ok, &response),
        }
    }

    /// An answer to one of the agent process's own requests.
    fn agent_answer(&mut self, emit: &mut Emit, ok: bool, response: &ControlResponse) {
        if let Some(Ok(initialized)) = response.result::<InitializationResult>() {
            self.models = offered_models(&initialized.models);
            self.auto_models = Some(auto_models(&initialized.models));
            self.commands_listed(emit, ok, &initialized.commands);
            let account = &initialized.account;
            self.sign_in = Some(SignIn {
                state: SignInState::SignedIn as i32,
                account: written_opt(account.email.as_deref())
                    .or_else(|| written_opt(account.subscription_type.as_deref()))
                    .unwrap_or_default(),
                message: String::new(),
            });
        }
    }
}

impl State {
    /// Initialize's answer, which lists Claude's commands. Claude reports
    /// its init only once the first message arrives, so this answer is
    /// what says it takes input; without it a queued first prompt would
    /// wait for an init that only a prompt can bring. What it applies may
    /// have changed with it.
    fn commands_listed(&mut self, emit: &mut Emit, ok: bool, commands: &[SlashCommand]) {
        if ok {
            self.shared.provider_started();
            self.ask_settings(emit);
        }
        self.commands_changed(emit, commands);
    }

    /// Claude listed its commands, in an answer or unasked: the catalogue
    /// is rebuilt with them.
    fn commands_changed(&mut self, emit: &mut Emit, commands: &[SlashCommand]) {
        self.commands = offered_commands(commands)
            .into_iter()
            .filter(|command| !super::TERMINAL_ONLY_COMMANDS.contains(&command.name.as_str()))
            .collect();
        self.shared.set_catalogue(
            emit,
            wire::Catalogue {
                models: self.models.clone(),
                commands: self.commands.clone(),
                permissions: self.permissions(),
                modes: crate::claude_common::modes(true),
                ..Default::default()
            },
        );
    }
}

/// The context window the turn's model ran with: the named model's, or the
/// first Claude reports.
fn context_window(models: &BTreeMap<String, ModelUsage>, model: &str) -> Option<u64> {
    models
        .get(model)
        .or_else(|| models.values().next())
        .map(|usage| usage.context_window)
}

/// The command a slash command's replay names, with its arguments, as
/// typed.
fn command_name(text: &str) -> Option<String> {
    let tag = |name: &str| {
        let open = format!("<{name}>");
        let close = format!("</{name}>");
        let start = text.find(&open)? + open.len();
        let end = text[start..].find(&close)? + start;
        Some(text[start..end].trim().to_owned())
    };
    let command = tag("command-name")?;
    Some(match tag("command-args").filter(|args| !args.is_empty()) {
        Some(args) => format!("{command} {args}"),
        None => command,
    })
}

/// A local command's output as Claude replays it.
fn local_output(text: &str) -> Option<String> {
    let text = text.trim();
    for tag in ["local-command-stdout", "local-command-stderr"] {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        if let Some(rest) = text.strip_prefix(&open) {
            return Some(
                rest.split(&close)
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
            );
        }
    }
    None
}

fn server_health<'a>(
    servers: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
) -> Vec<ToolServer> {
    servers
        .map(|(name, status, error)| ToolServer {
            name: name.to_owned(),
            status: match status {
                "connected" => ToolServerStatus::Ready,
                "pending" => ToolServerStatus::Starting,
                "needs-auth" => ToolServerStatus::NeedsAuth,
                "failed" => ToolServerStatus::Failed,
                _ => ToolServerStatus::Unspecified,
            } as i32,
            error: error.to_owned(),
        })
        .collect()
}

/// One window's use and reset as reported; a reset later than the one held
/// means the window has reset, which ends the status stated for it. A use
/// or reset the report leaves out keeps the one held.
fn report_window(meter: &mut UsageMeter, utilization: Option<f64>, resets_at_ms: Option<i64>) {
    if let (Some(held), Some(reported)) = (meter.resets_at_ms, resets_at_ms)
        && reported > held
    {
        meter.state = UsageState::Unspecified as i32;
    }
    if let Some(utilization) = utilization {
        meter.used_percent = utilization * 100.0;
        meter.used_unknown = false;
    }
    if resets_at_ms.is_some() {
        meter.resets_at_ms = resets_at_ms;
    }
}

/// The meter of the window Claude calls `name`, added the first time it
/// is named, its use unknown until a report gives it.
fn claude_window<'a>(usage: &'a mut ClaudeUsage, name: &str) -> &'a mut UsageMeter {
    let at = match usage
        .windows
        .iter()
        .position(|window| window.provider_name == name)
    {
        Some(at) => at,
        None => {
            let (limit, model) = claude_limit(name).unwrap_or((Limit::Unspecified, None));
            usage.windows.push(ClaudeUsageWindow {
                limit: limit as i32,
                model: model.map(str::to_owned),
                provider_name: name.to_owned(),
                meter: Some(UsageMeter {
                    used_unknown: true,
                    ..Default::default()
                }),
            });
            usage.windows.len() - 1
        }
    };
    usage.windows[at].meter.get_or_insert_default()
}

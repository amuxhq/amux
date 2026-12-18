//! What the agent writes: answers, notifications and requests.

use acp_protocol::agent::{
    AuthState, InitializeResponse, NewSessionResponse, PermissionOptionKind, PromptResponse,
    RequestPermissionRequest, SessionSetup, SetSessionConfigOptionResponse, StopReason,
};
use acp_protocol::content::EmbeddedResourceResource;
use acp_protocol::elicitation::CreateElicitationRequest;
use acp_protocol::session::SessionConfigOption;
use acp_protocol::update::{
    CompactionStatus, ContentChunk, NoticeSeverity, PlanEntryStatus, SessionUpdate, ToolCall,
    ToolCallContent, ToolCallLocation, ToolCallStatus, ToolCallUpdate, ToolKind,
};
use acp_protocol::{
    AgentMessage, AgentNotification, AgentRequest, ContentBlock, Extension, RequestId, RpcError,
    xai,
};
use serde::Deserialize;
use serde_json::Value;
use wire::{AcpAsk, AcpTool, acp_ask, acp_item};

use super::history::Presented;
use super::{
    Category, INITIALIZE_REQUEST, LOAD_REQUEST, NEW_SESSION_REQUEST, RESUME_REQUEST, Request,
    State, Streamed, choices, finished, grok, item_body, permission_kind, tool_class, tool_kind,
};
use crate::{Channel, Effect, Emit, Fact, ItemDraft, ask_item, unknown};

/// Grok's own session events, beside ACP's `session/update`.
const XAI_SESSION_NOTIFICATION: &str = "_x.ai/session_notification";

/// Grok's report of a compaction it ran on its own (`grok-compact`).
#[derive(Deserialize)]
struct XaiNotification {
    update: XaiUpdate,
}

#[derive(Deserialize)]
struct XaiUpdate {
    #[serde(rename = "sessionUpdate")]
    session_update: String,
    #[serde(default)]
    tokens_before: Option<u64>,
    #[serde(default)]
    tokens_after: Option<u64>,
    /// What Grok's interaction with a call is, and the call
    /// (`grok-allow`).
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    tool_call_id: Option<String>,
}

/// The input of Grok's `use_tool` call, which runs a tool server's tool
/// by its name (`grok-elicitation`).
#[derive(Deserialize)]
struct UseTool {
    tool_name: String,
}

fn tool_state(status: Option<&ToolCallStatus>) -> wire::ToolState {
    match status {
        Some(ToolCallStatus::Pending) => wire::ToolState::Pending,
        Some(ToolCallStatus::Completed) => wire::ToolState::Succeeded,
        Some(ToolCallStatus::Failed) => wire::ToolState::Failed,
        // Grok starts a call with no status at all (`grok-read`): it runs.
        Some(ToolCallStatus::InProgress | ToolCallStatus::Other(_)) | None => {
            wire::ToolState::Running
        }
    }
}

/// How a link the agent wrote reads in its reply: its name, linked to
/// where it points, or the address alone when it has no other name.
fn link_words(name: &str, uri: &str) -> String {
    if name.is_empty() || name == uri {
        uri.to_owned()
    } else {
        format!("[{name}]({uri})")
    }
}

/// The last segment of a URI's path, its query and fragment left off: the
/// name of what it points at. None where the path ends in a slash.
fn last_segment(uri: &str) -> Option<&str> {
    let path = uri.split(['?', '#']).next().unwrap_or(uri);
    path.rsplit('/').next().filter(|name| !name.is_empty())
}

/// The file extension a MIME type's files take: its subtype, as
/// `image/png` is `png`, with a few written otherwise; `bin` for one with
/// no subtype.
fn extension(mime: &str) -> &str {
    let subtype = mime
        .split(';')
        .next()
        .and_then(|mime| mime.split_once('/'))
        .map(|(_, subtype)| subtype.trim())
        .unwrap_or_default();
    let subtype = subtype.strip_prefix("x-").unwrap_or(subtype);
    match subtype {
        "" => "bin",
        "jpeg" => "jpg",
        "svg+xml" => "svg",
        "mpeg" => "mp3",
        "wave" => "wav",
        subtype => subtype,
    }
}

fn block_text(block: &ContentBlock) -> Option<&str> {
    match block {
        ContentBlock::Text(text) => Some(&text.text),
        ContentBlock::ResourceLink(link) => Some(&link.uri),
        ContentBlock::Image(_)
        | ContentBlock::Audio(_)
        | ContentBlock::Resource(_)
        | ContentBlock::Unknown(_) => None,
    }
}

/// A call's content as its row holds it: what it printed, and its diffs.
fn tool_content(content: &[ToolCallContent]) -> (String, Vec<wire::AcpDiff>) {
    let mut texts = Vec::new();
    let mut diffs = Vec::new();
    for part in content {
        match part {
            ToolCallContent::Content(content) => texts.extend(block_text(&content.content)),
            ToolCallContent::Diff(diff) => {
                let (old_line, new_line) = diff_starts(diff.meta.as_ref());
                diffs.push(kept_diff(
                    diff.path.clone(),
                    diff.old_text.clone().flatten(),
                    &diff.new_text,
                    old_line,
                    new_line,
                ));
            }
            // amux offers the agent no terminals, so none is shown.
            ToolCallContent::Terminal(_) | ToolCallContent::Unknown(_) => {}
        }
    }
    let output = texts.join("\n");
    let cut = crate::shared::output_cut(&output);
    (output[cut..].to_owned(), diffs)
}

/// Where a diff's texts start in the file, where the agent says: Grok puts
/// the lines in the diff's `_meta`, or in its first edit's details
/// (`grok-edit`).
fn diff_starts(meta: Option<&Value>) -> (Option<u32>, Option<u32>) {
    #[derive(Default, Deserialize)]
    struct Lines {
        #[serde(default)]
        old_line: Option<u32>,
        #[serde(default)]
        new_line: Option<u32>,
    }
    #[derive(Default, Deserialize)]
    struct DiffMeta {
        #[serde(flatten)]
        lines: Lines,
        #[serde(default)]
        details: Vec<Lines>,
    }
    let meta = meta
        .and_then(|meta| DiffMeta::deserialize(meta).ok())
        .unwrap_or_default();
    let first = meta.details.into_iter().next().unwrap_or_default();
    let line = |line: Option<u32>| line.filter(|line| *line > 0);
    (
        line(meta.lines.old_line).or(line(first.old_line)),
        line(meta.lines.new_line).or(line(first.new_line)),
    )
}

/// A change as amux keeps it. The lines both texts share at their start and
/// end are left out, since no row draws them: OpenCode sends the whole file
/// on every update (`opencode-edit`), which would otherwise go to every
/// device each time. Lines the agent gave for the texts' start move past
/// what was left out. When either text left is longer than twice
/// [`OUTPUT_CAP`](crate::shared::OUTPUT_CAP), both are cut after the same
/// number of lines, the most whose bytes fit the cap on each side, so what
/// is kept is still a true part of the change; the diff then says it was
/// cut. A new file's text is cut the same way.
pub(super) fn kept_diff(
    path: String,
    old: Option<String>,
    new: &str,
    old_line: Option<u32>,
    new_line: Option<u32>,
) -> wire::AcpDiff {
    let new_lines: Vec<&str> = new.split_inclusive('\n').collect();
    let Some(old) = old else {
        let ((_, kept), truncated) = cut_lines(&[], &new_lines);
        return wire::AcpDiff {
            path,
            old_text: None,
            new_text: kept.concat(),
            old_line,
            new_line,
            truncated,
        };
    };
    let old_lines: Vec<&str> = old.split_inclusive('\n').collect();
    let start = old_lines
        .iter()
        .zip(&new_lines)
        .take_while(|(old, new)| old == new)
        .count();
    let end = old_lines[start..]
        .iter()
        .rev()
        .zip(new_lines[start..].iter().rev())
        .take_while(|(old, new)| old == new)
        .count();
    let ((old_kept, new_kept), truncated) = cut_lines(
        &old_lines[start..old_lines.len() - end],
        &new_lines[start..new_lines.len() - end],
    );
    let moved = |line: Option<u32>| line.map(|line| line.saturating_add(start as u32));
    wire::AcpDiff {
        path,
        old_text: Some(old_kept.concat()),
        new_text: new_kept.concat(),
        old_line: moved(old_line),
        new_line: moved(new_line),
        truncated,
    }
}

/// The lines of a change's two sides as kept ([`kept_diff`]): whole when
/// neither is longer than twice the output cap, else each side's first
/// lines, the same number of them on both, as many as fit the cap on each;
/// and whether they were cut.
fn cut_lines<'a>(old: &'a [&'a str], new: &'a [&'a str]) -> ((&'a [&'a str], &'a [&'a str]), bool) {
    let cap = crate::shared::OUTPUT_CAP;
    let bytes = |lines: &[&str]| lines.iter().map(|line| line.len()).sum::<usize>();
    if bytes(old) <= 2 * cap && bytes(new) <= 2 * cap {
        return ((old, new), false);
    }
    let (mut kept, mut old_bytes, mut new_bytes) = (0, 0, 0);
    while kept < old.len().max(new.len()) {
        let old_next = old_bytes + old.get(kept).map_or(0, |line| line.len());
        let new_next = new_bytes + new.get(kept).map_or(0, |line| line.len());
        if old_next > cap || new_next > cap {
            break;
        }
        (old_bytes, new_bytes) = (old_next, new_next);
        kept += 1;
    }
    (
        (&old[..kept.min(old.len())], &new[..kept.min(new.len())]),
        true,
    )
}

/// A text longer than twice the output cap, cut to its first cap's worth
/// at the last line break in it, else at a character boundary, and ending
/// in an ellipsis that says so.
fn head(text: &str) -> String {
    let kept = crate::shared::head_cut(text);
    if kept == text.len() {
        return text.to_owned();
    }
    format!("{}…", &text[..kept])
}

/// A call's input as amux keeps it: each string in it longer than twice
/// the output cap cut to its first cap's worth and marked with an ellipsis
/// (a file an agent writes is often there whole), so the input stays JSON
/// a client reads.
fn kept_input(input: &Value) -> Vec<u8> {
    fn cut(value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(head(text)),
            Value::Array(items) => Value::Array(items.iter().map(cut).collect()),
            Value::Object(fields) => Value::Object(
                fields
                    .iter()
                    .map(|(name, value)| (name.clone(), cut(value)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
    serde_json::to_vec(&cut(input)).unwrap_or_default()
}

/// What a call's raw output says of a command: its exit code, under any of
/// the names agents give it (Antigravity's and Grok's `exit_code`,
/// OpenCode's `metadata.exit`, in `agy-allow` and `opencode-allow`), and
/// whether the agent cut its output short (OpenCode's
/// `metadata.truncated`).
fn command_end(raw: &Value) -> (Option<i32>, bool) {
    // Each field as any value, so one of an unexpected type leaves the
    // rest readable.
    #[derive(Default, Deserialize)]
    struct End {
        #[serde(default)]
        exit_code: Option<Value>,
        #[serde(default, rename = "exitCode")]
        exit_code_camel: Option<Value>,
        #[serde(default)]
        exit: Option<Value>,
        #[serde(default)]
        truncated: Option<Value>,
    }
    #[derive(Default, Deserialize)]
    struct RawOutput {
        #[serde(flatten)]
        end: End,
        #[serde(default)]
        metadata: Option<End>,
    }
    let raw = RawOutput::deserialize(raw).unwrap_or_default();
    let places = [raw.end, raw.metadata.unwrap_or_default()];
    let exit = places
        .iter()
        .flat_map(|end| [&end.exit_code, &end.exit_code_camel, &end.exit])
        .flatten()
        .find_map(Value::as_i64)
        .and_then(|code| i32::try_from(code).ok());
    let truncated = places
        .iter()
        .any(|end| end.truncated.as_ref().and_then(Value::as_bool) == Some(true));
    (exit, truncated)
}

/// Where each change OpenCode made starts, by file, from the patch in its
/// raw output (`metadata.filediff`, `opencode-edit`): the old and new line
/// of the first line its first hunk removes or adds. Its texts are the
/// whole file, so once the lines they share are left out
/// ([`kept_diff`]), they start there.
fn patch_starts(raw: &Value) -> Option<(String, u32, u32)> {
    #[derive(Deserialize)]
    struct FileDiff {
        file: String,
        patch: String,
    }
    #[derive(Deserialize)]
    struct Metadata {
        #[serde(default)]
        filediff: Option<FileDiff>,
    }
    #[derive(Deserialize)]
    struct RawOutput {
        #[serde(default)]
        metadata: Option<Metadata>,
    }
    let FileDiff { file, patch } = RawOutput::deserialize(raw).ok()?.metadata?.filediff?;
    let mut lines = patch.lines().skip_while(|line| !line.starts_with("@@ "));
    let header = lines.next()?;
    let mut ranges = header.trim_start_matches("@@ ").split(' ');
    let start = |range: Option<&str>, sign: char| -> Option<u32> {
        range?.strip_prefix(sign)?.split(',').next()?.parse().ok()
    };
    let (mut old, mut new) = (start(ranges.next(), '-')?, start(ranges.next(), '+')?);
    for line in lines {
        if line.starts_with('-') || line.starts_with('+') {
            return Some((file, old.max(1), new.max(1)));
        }
        old += 1;
        new += 1;
    }
    None
}

/// Gives a call's kept changes the lines its raw output's patch names, for
/// a change whose texts did not say where they start.
fn number_diffs(diffs: &mut [wire::AcpDiff], raw: &Value) {
    let Some((file, old, new)) = patch_starts(raw) else {
        return;
    };
    for diff in diffs
        .iter_mut()
        .filter(|diff| diff.path == file && diff.old_text.is_some() && diff.old_line.is_none())
    {
        diff.old_line = Some(old);
        diff.new_line = Some(new);
    }
}

fn locations(locations: &[ToolCallLocation]) -> Vec<wire::AcpLocation> {
    locations
        .iter()
        .map(|location| wire::AcpLocation {
            path: location.path.clone(),
            line: location.line.flatten(),
        })
        .collect()
}

fn signed(state: wire::SignInState) -> wire::SignIn {
    wire::SignIn {
        state: state as i32,
        ..unknown::sign_in()
    }
}

/// Whether a tool call or update is Antigravity's `update_steps` checklist
/// tool rather than an ordinary step.
fn is_update_steps_call(name: Option<&str>, title: Option<&str>, kind: Option<&ToolKind>) -> bool {
    if !matches!(kind, None | Some(ToolKind::Generic)) {
        return false;
    }
    name == Some("update_steps") || title == Some("Run update_steps")
}

/// Steps from Antigravity's `update_steps` tool input, mapped onto amux's
/// task-list statuses (`done` is completed; `skipped` and `failed` stay
/// unspecified, as unknown ACP plan statuses do).
fn update_steps_plan(raw: &Value) -> Option<Vec<(String, i32)>> {
    #[derive(Deserialize)]
    struct Step {
        title: String,
        #[serde(default)]
        status: Option<String>,
    }
    #[derive(Deserialize)]
    struct Input {
        steps: Vec<Step>,
    }
    let Input { steps } = Input::deserialize(raw).ok()?;
    Some(
        steps
            .into_iter()
            .map(|step| {
                let status = match step.status.as_deref() {
                    Some("pending") => wire::TaskListStatus::Pending,
                    Some("in_progress") => wire::TaskListStatus::InProgress,
                    Some("done" | "completed") => wire::TaskListStatus::Completed,
                    _ => wire::TaskListStatus::Unspecified,
                };
                (step.title, status as i32)
            })
            .collect(),
    )
}

impl State {
    pub(super) fn fact(&mut self, emit: &mut Emit, fact: Fact) {
        if let Some(launch) = crate::Launch::of(&fact) {
            return self.launched(launch);
        }
        if fact.channel == Channel::Agent
            && let Ok(super::Stderr { stderr }) = serde_json::from_slice(&fact.payload)
        {
            return self.log(emit, format!("{} on stderr: {stderr}", self.agent));
        }
        if fact.channel != Channel::Rpc {
            return self.unrecognized(
                emit,
                &format!("{:?}", fact.channel),
                "a fact on a channel ACP agents do not use",
            );
        }
        let Ok(message) = acp_protocol::decode(&fact.payload) else {
            return self.unrecognized(emit, "unparsed", "a line that is not a JSON object");
        };
        match message {
            AgentMessage::Notification { notification, .. } => {
                self.notification(emit, notification)
            }
            AgentMessage::Request { id, request, .. } => {
                self.agent_request(emit, id, request, &fact.payload)
            }
            AgentMessage::Response { id, result, .. } => self.response(emit, id, result),
            AgentMessage::Extension { extension, .. } => self.extension(emit, extension),
            AgentMessage::Unknown(unknown) => self.unknown(emit, unknown),
        }
    }

    pub(super) fn log(&self, emit: &mut Emit, line: String) {
        emit.effect(Effect::Log { line });
    }

    fn unrecognized(&mut self, emit: &mut Emit, fact_type: &str, summary: &str) {
        let key = self.local_key("unrecognized");
        self.emit_item(
            emit,
            ItemDraft {
                key,
                body: item_body(acp_item::Kind::Unrecognized(wire::Unrecognized {
                    fact_type: fact_type.to_owned(),
                    summary: summary.to_owned(),
                })),
                complete: true,
                ..Default::default()
            },
        );
    }

    /// Whether something naming `session` is about this agent's session.
    /// Before this process's session answer, the agent may speak of the
    /// session it is opening before naming it (Grok, `grok-prompt`), so
    /// anything counts.
    fn ours(&self, session: &str) -> bool {
        !self.opened || self.session_id.as_deref() == Some(session)
    }

    // --- notifications -----------------------------------------------------

    fn notification(&mut self, emit: &mut Emit, notification: AgentNotification) {
        match notification {
            AgentNotification::SessionUpdate(update) => {
                if !self.ours(&update.session_id) {
                    return self.log(emit, "an update for another session".to_owned());
                }
                if self.quirks().context_in_update_meta
                    && let Some(used) = grok::context_used(update.meta.as_ref())
                {
                    self.context_used = Some(used);
                }
                self.update(emit, update.update)
            }
            // The page was answered when the person answered its ask.
            AgentNotification::ElicitationComplete(_) => {}
            AgentNotification::AuthStatusUpdate(status) => match status.state {
                AuthState::Authenticated | AuthState::NotRequired => {
                    self.sign_in = Some(signed(wire::SignInState::SignedIn));
                    self.shared.signed_in();
                }
                AuthState::Unauthenticated => {
                    self.sign_in = Some(signed(wire::SignInState::SignedOut))
                }
                AuthState::Unknown | AuthState::Other(_) => {}
            },
            // The agent withdrew a request of its own: its ask closes.
            AgentNotification::CancelRequest(cancel) => {
                let id = super::request_id_key(&cancel.request_id);
                let key = self
                    .ask_requests
                    .iter()
                    .find(|(_, request)| **request == id)
                    .map(|(key, _)| key.clone());
                if let Some(key) = key {
                    self.ask_requests.remove(&key);
                    if let Some(ask) = self.shared.close_ask(&key) {
                        self.dismiss(emit, &ask);
                    }
                }
            }
        }
    }

    fn update(&mut self, emit: &mut Emit, update: SessionUpdate) {
        let kind = update.kind().to_owned();
        let history = self.in_history();
        if history {
            self.history_heard();
            if matches!(
                update,
                SessionUpdate::AgentMessageChunk(_)
                    | SessionUpdate::AgentThoughtChunk(_)
                    | SessionUpdate::ToolCall(_)
                    | SessionUpdate::ToolCallUpdate(_)
                    | SessionUpdate::Notice(_)
                    | SessionUpdate::CompactionUpdate(_)
            ) {
                self.past_prompt(emit);
            }
        }
        let draws = self.opened || history;
        match update {
            SessionUpdate::UserMessageChunk(chunk) if history => self.past_said(emit, &chunk),
            // ACP sends the person's words back only replaying a loaded
            // session, and amux drew each prompt as it sent it.
            SessionUpdate::UserMessageChunk(_) => {}
            SessionUpdate::AgentMessageChunk(chunk) if draws => {
                self.chunk(emit, Streamed::Message, &chunk)
            }
            SessionUpdate::AgentThoughtChunk(chunk) if draws => {
                self.chunk(emit, Streamed::Thought, &chunk)
            }
            SessionUpdate::ToolCall(call) if draws => {
                if self.quirks().steps_as_tool
                    && is_update_steps_call(
                        call.name.as_ref().and_then(Option::as_deref),
                        Some(&call.title),
                        call.kind.as_ref(),
                    )
                {
                    self.apply_steps_call(
                        &call.tool_call_id,
                        call.raw_input.as_ref().or(call.args.as_ref()),
                        call.status.as_ref(),
                    );
                    return;
                }
                self.close_stream(emit);
                self.tool_call(emit, call);
            }
            SessionUpdate::ToolCallUpdate(update) if draws => {
                if self.quirks().steps_as_tool
                    && (self.step_tools.contains(&update.tool_call_id)
                        || is_update_steps_call(
                            update.name.as_ref().and_then(Option::as_deref),
                            update.title.as_ref().and_then(Option::as_deref),
                            update.kind.as_ref().and_then(Option::as_ref),
                        ))
                {
                    self.apply_steps_call(
                        &update.tool_call_id,
                        update.raw_input.as_ref().or(update.args.as_ref()),
                        update.status.as_ref().and_then(Option::as_ref),
                    );
                    return;
                }
                self.close_stream(emit);
                self.tool_update(emit, &update);
            }
            SessionUpdate::Notice(notice) if draws => {
                self.close_stream(emit);
                let severity = match notice.severity {
                    NoticeSeverity::Info => wire::AcpNoticeSeverity::Info,
                    NoticeSeverity::Warning => wire::AcpNoticeSeverity::Warning,
                    NoticeSeverity::Error => wire::AcpNoticeSeverity::Error,
                    NoticeSeverity::Other(_) => wire::AcpNoticeSeverity::Unspecified,
                };
                self.notice(
                    emit,
                    wire::AcpNoticeKind::Agent,
                    severity,
                    notice.title,
                    notice.description.flatten().unwrap_or_default(),
                );
            }
            SessionUpdate::CompactionUpdate(compaction) if draws => match compaction.status {
                CompactionStatus::Completed => {
                    self.close_stream(emit);
                    self.compaction(emit, &compaction.compaction_id, None, None, false);
                }
                CompactionStatus::Failed => self.log(
                    emit,
                    format!(
                        "compaction failed: {}",
                        compaction.error.flatten().unwrap_or_default()
                    ),
                ),
                CompactionStatus::InProgress
                | CompactionStatus::Cancelled
                | CompactionStatus::Other(_) => {}
            },
            // The tasks of a turn long over are not what the agent does now.
            SessionUpdate::Plan(_) if history => {}
            // What else comes before this process's session answer replays a
            // loaded session (`agy-load`, `opencode-load`, `grok-load`),
            // which the chat already holds; a compaction's summary is the
            // model's, not the person's to read.
            SessionUpdate::AgentMessageChunk(_)
            | SessionUpdate::AgentThoughtChunk(_)
            | SessionUpdate::ToolCall(_)
            | SessionUpdate::ToolCallUpdate(_)
            | SessionUpdate::Notice(_)
            | SessionUpdate::CompactionUpdate(_)
            | SessionUpdate::CompactionSummaryChunk(_) => {}
            SessionUpdate::Plan(plan) => {
                self.plan = Some(
                    plan.entries
                        .into_iter()
                        .map(|entry| {
                            let status = match entry.status {
                                PlanEntryStatus::Pending => wire::TaskListStatus::Pending,
                                PlanEntryStatus::InProgress => wire::TaskListStatus::InProgress,
                                PlanEntryStatus::Completed => wire::TaskListStatus::Completed,
                                PlanEntryStatus::Other(_) => wire::TaskListStatus::Unspecified,
                            };
                            (entry.content, status as i32)
                        })
                        .collect(),
                )
            }
            SessionUpdate::AvailableCommandsUpdate(update) => {
                self.commands = update
                    .available_commands
                    .into_iter()
                    .map(|command| wire::OfferedCommand {
                        name: command.name,
                        description: command.description,
                        argument_hint: command
                            .input
                            .flatten()
                            .map(|input| input.hint)
                            .unwrap_or_default(),
                        source: String::new(),
                    })
                    .collect();
                self.offers_changed = true;
            }
            SessionUpdate::CurrentModeUpdate(update) => {
                if let Some(choice) = self
                    .choices
                    .iter_mut()
                    .find(|choice| choice.category == Category::Mode)
                {
                    choice.current = update.current_mode_id;
                }
            }
            SessionUpdate::ConfigOptionUpdate(update) => {
                if !self.setting_pending() {
                    self.merge_options(&update.config_options);
                }
            }
            SessionUpdate::SessionInfoUpdate(info) => {
                if let Some(Some(title)) = info.title
                    && self.shared.wants_title()
                {
                    self.shared.provider_titled(&title);
                }
            }
            SessionUpdate::UsageUpdate(update) => {
                self.context = Some((update.used, update.size));
            }
            SessionUpdate::Unknown(_) if draws => self.unrecognized(
                emit,
                &format!("session/update {kind}"),
                "an update amux does not read",
            ),
            SessionUpdate::Unknown(_) => {}
        }
    }

    /// Replaces the config options, keeping an older mode or model list
    /// for a category no option covers.
    fn merge_options(&mut self, options: &[SessionConfigOption]) {
        let mut merged = choices(Some(options), None, None);
        for legacy in self.choices.iter().filter(|choice| choice.id.is_empty()) {
            if !merged
                .iter()
                .any(|choice| choice.category == legacy.category)
            {
                merged.push(legacy.clone());
            }
        }
        merged.sort_by_key(|choice| choice.category);
        self.choices = merged;
        self.offers_changed = true;
    }

    /// A piece of the agent's reply or thinking. What the agent presents in
    /// its reply beside its words, as bytes it sent itself (an image, a
    /// sound, a file it embedded), becomes an attachment in its place: every
    /// device draws it, as a person's own attachments are drawn. Its
    /// thinking is words alone.
    fn chunk(&mut self, emit: &mut Emit, kind: Streamed, chunk: &ContentChunk) {
        let presented = match (&chunk.content, kind) {
            (ContentBlock::Text(_) | ContentBlock::ResourceLink(_), _) => {
                let (words, _) = self.block(&chunk.content);
                return self.stream(emit, kind, &words);
            }
            (_, Streamed::Message) => self.block(&chunk.content).1,
            (_, Streamed::Thought) => None,
        };
        match presented {
            Some(presented) => self.present(emit, presented),
            None => self.log(
                emit,
                format!(
                    "a {} block in the agent's {} that amux cannot read",
                    chunk.content.kind(),
                    match kind {
                        Streamed::Message => "reply",
                        Streamed::Thought => "thinking",
                    }
                ),
            ),
        }
    }

    /// A block's words, or what it holds beside words. Neither for a block
    /// amux cannot read.
    pub(super) fn block(&mut self, block: &ContentBlock) -> (String, Option<Presented>) {
        let presented = match block {
            // A placeholder stands only for an attachment.
            ContentBlock::Text(text) => {
                return (
                    text.text.replace(attachments::PLACEHOLDER, "\u{FFFD}"),
                    None,
                );
            }
            // A link, even to a local file, stays words: reading a file
            // the agent names is the agent's to ask for, through amux's
            // attach tool and the person's permission, and a stored file
            // would reach the agent's blobs, which it reads unasked, and
            // every device.
            ContentBlock::ResourceLink(link) => {
                return (link_words(&link.name, &link.uri), None);
            }
            ContentBlock::Image(image) => crate::shared::base64_bytes(&image.data).map(|bytes| {
                let n = self.next_presented();
                let name = format!("image-{n}.{}", extension(&image.mime_type));
                crate::shared::presented(true, &name, &image.mime_type, bytes)
            }),
            ContentBlock::Audio(audio) => crate::shared::base64_bytes(&audio.data).map(|bytes| {
                let n = self.next_presented();
                let name = format!("audio-{n}.{}", extension(&audio.mime_type));
                crate::shared::presented(false, &name, &audio.mime_type, bytes)
            }),
            ContentBlock::Resource(resource) => {
                let (uri, mime, bytes) = match &resource.resource {
                    EmbeddedResourceResource::Text(text) => (
                        &text.uri,
                        text.mime_type
                            .clone()
                            .flatten()
                            .unwrap_or_else(|| "text/plain".into()),
                        Some(text.text.clone().into_bytes()),
                    ),
                    EmbeddedResourceResource::Blob(blob) => (
                        &blob.uri,
                        blob.mime_type
                            .clone()
                            .flatten()
                            .unwrap_or_else(|| "application/octet-stream".into()),
                        crate::shared::base64_bytes(&blob.blob),
                    ),
                };
                bytes.map(|bytes| {
                    let name = match last_segment(uri) {
                        Some(name) => name.to_owned(),
                        None => format!("file-{}", self.next_presented()),
                    };
                    crate::shared::presented(false, &name, &mime, bytes)
                })
            }
            _ => None,
        };
        (String::new(), presented)
    }

    pub(super) fn notice(
        &mut self,
        emit: &mut Emit,
        kind: wire::AcpNoticeKind,
        severity: wire::AcpNoticeSeverity,
        title: String,
        text: String,
    ) {
        let key = self.local_key("notice");
        self.emit_item(
            emit,
            ItemDraft {
                key,
                text,
                body: item_body(acp_item::Kind::Notice(wire::AcpNotice {
                    kind: kind as i32,
                    severity: severity as i32,
                    title,
                })),
                complete: true,
                ..Default::default()
            },
        );
    }

    fn compaction(
        &mut self,
        emit: &mut Emit,
        id: &str,
        tokens_before: Option<u64>,
        tokens_after: Option<u64>,
        automatic: bool,
    ) {
        self.emit_item(
            emit,
            ItemDraft {
                key: format!("compaction:{id}"),
                body: item_body(acp_item::Kind::Compaction(wire::Compaction {
                    tokens_before,
                    tokens_after,
                    automatic,
                    idle: false,
                })),
                complete: true,
                ..Default::default()
            },
        );
    }

    fn apply_steps_call(
        &mut self,
        id: &str,
        input: Option<&Value>,
        status: Option<&ToolCallStatus>,
    ) {
        if let Some(entries) = input.and_then(update_steps_plan)
            && !self.in_history()
        {
            self.plan = Some(entries);
        }
        if matches!(
            status,
            Some(ToolCallStatus::Completed | ToolCallStatus::Failed)
        ) {
            self.step_tools.remove(id);
        } else {
            self.step_tools.insert(id.to_owned());
        }
    }

    fn tool_call(&mut self, emit: &mut Emit, call: ToolCall) {
        let id = call.tool_call_id.clone();
        if self.tool_closed(&id) {
            return;
        }
        let kind = tool_kind(call.kind.as_ref());
        let (output, diffs) = tool_content(call.content.as_deref().unwrap_or_default());
        let state = self.reviewed_state(tool_state(call.status.as_ref()), &output);
        let decision = self.tools.get(&id).and_then(|tool| tool.decision.clone());
        let (exit_code, output_truncated) = call
            .raw_output
            .as_ref()
            .map(command_end)
            .unwrap_or_default();
        let mut tool = AcpTool {
            title: call.title,
            kind: kind as i32,
            state: state as i32,
            class: tool_class(kind) as i32,
            decision,
            locations: locations(call.locations.as_deref().unwrap_or_default()),
            diffs,
            input_json: call.raw_input.as_ref().map(kept_input).unwrap_or_default(),
            ended_at_ms: finished(state as i32).then(|| self.clock()),
            // Named on emitting, from the asks that named the call.
            ask_item_key: String::new(),
            exit_code,
            output_truncated,
            // Read from the input on emitting, as an update may change it.
            command: String::new(),
            command_description: String::new(),
            amux_tool: String::new(),
            amux_subagent: None,
        };
        if let Some(raw) = &call.raw_output {
            number_diffs(&mut tool.diffs, raw);
        }
        self.tools.insert(id.clone(), tool);
        // While the agent's reviewer decides, the call's content is its
        // description, which is no output of a call that has not run.
        if !self.reviewing.contains(&id) {
            self.outputs.insert(id.clone(), output);
        }
        self.emit_tool(emit, &id);
    }

    /// A call's change: only the fields it carries change. A call never
    /// seen starts from it.
    fn tool_update(&mut self, emit: &mut Emit, update: &ToolCallUpdate) {
        let id = update.tool_call_id.clone();
        if self.tool_closed(&id) {
            return;
        }
        let now = self.clock();
        let output = update
            .content
            .as_ref()
            .and_then(Option::as_deref)
            .map(tool_content);
        let state = update
            .status
            .as_ref()
            .and_then(Option::as_ref)
            .map(|status| {
                let words = output.as_ref().map(|(words, _)| words.as_str());
                self.reviewed_state(tool_state(Some(status)), words.unwrap_or_default())
            });
        let reviewing = self.reviewing.contains(&id);
        let tool = self.tools.entry(id.clone()).or_insert_with(|| AcpTool {
            state: wire::ToolState::Running as i32,
            class: wire::ToolClass::Consequential as i32,
            ..Default::default()
        });
        if let Some(Some(title)) = &update.title {
            tool.title = title.clone();
        }
        if let Some(kind) = &update.kind {
            let kind = tool_kind(kind.as_ref());
            tool.kind = kind as i32;
            tool.class = tool_class(kind) as i32;
        }
        if let Some(state) = state {
            tool.state = state as i32;
        }
        if let Some(Some(found)) = &update.locations {
            tool.locations = locations(found);
        }
        if let Some(input) = &update.raw_input {
            tool.input_json = kept_input(input);
        }
        if finished(tool.state) && tool.ended_at_ms.is_none() {
            tool.ended_at_ms = Some(now);
        }
        if let Some((output, diffs)) = output {
            tool.diffs = diffs;
            if !reviewing {
                self.outputs.insert(id.clone(), output);
            }
        }
        if let Some(raw) = &update.raw_output {
            (tool.exit_code, tool.output_truncated) = command_end(raw);
            number_diffs(&mut tool.diffs, raw);
        }
        self.emit_tool(emit, &id);
    }

    // --- the agent's requests ----------------------------------------------

    fn agent_request(
        &mut self,
        emit: &mut Emit,
        id: RequestId,
        request: AgentRequest,
        payload: &[u8],
    ) {
        // An ask that comes while amux is cancelling the turn would only be
        // answered cancelled, as every open ask was: so it is, at once.
        let asks = matches!(
            request,
            AgentRequest::RequestPermission(_)
                | AgentRequest::ElicitationCreate(
                    CreateElicitationRequest::Form(_) | CreateElicitationRequest::Url(_)
                )
        );
        if asks && self.cancelled {
            self.asks_seen += 1;
            let response = match request {
                AgentRequest::RequestPermission(_) => {
                    acp_protocol::ClientResponse::RequestPermission(
                        acp_protocol::client::RequestPermissionResponse::cancelled(),
                    )
                }
                _ => acp_protocol::ClientResponse::ElicitationCreate(
                    acp_protocol::elicitation::CreateElicitationResponse::Cancel(
                        acp_protocol::Empty::default(),
                    ),
                ),
            };
            return self.write(emit, &acp_protocol::ClientMessage::response(id, response));
        }
        match request {
            AgentRequest::RequestPermission(request) => self.permission(emit, &id, request),
            AgentRequest::ElicitationCreate(CreateElicitationRequest::Form(form)) => {
                let schema_json =
                    crate::shared::json_as_written(payload, &["params", "requestedSchema"])
                        .map(|schema| crate::ask_item::titled_choices(&schema))
                        .unwrap_or_default();
                self.work_ask(
                    emit,
                    &id,
                    acp_ask::Body::Form(wire::FormAsk {
                        server: String::new(),
                        message: form.message,
                        schema_json,
                    }),
                    form.tool_call_id.flatten(),
                );
            }
            AgentRequest::ElicitationCreate(CreateElicitationRequest::Url(page)) => self.work_ask(
                emit,
                &id,
                acp_ask::Body::Link(wire::LinkAsk {
                    server: String::new(),
                    message: page.message,
                    url: page.url,
                }),
                page.tool_call_id.flatten(),
            ),
            AgentRequest::ElicitationCreate(CreateElicitationRequest::Unknown(_)) => {
                self.refuse_request(emit, id, "elicitation/create");
                self.unrecognized(
                    emit,
                    "elicitation/create",
                    "an elicitation amux cannot show",
                );
            }
            // amux offers the agent neither files nor terminals at
            // `initialize`, so only an agent ignoring that asks.
            AgentRequest::ReadTextFile(_)
            | AgentRequest::WriteTextFile(_)
            | AgentRequest::TerminalCreate(_)
            | AgentRequest::TerminalOutput(_)
            | AgentRequest::TerminalRelease(_)
            | AgentRequest::TerminalKill(_)
            | AgentRequest::TerminalWaitForExit(_) => {
                let method = request.method();
                self.log(
                    emit,
                    format!(
                        "{} asked for {method}, which amux does not offer",
                        self.agent
                    ),
                );
                self.refuse_request(emit, id, method);
            }
        }
    }

    /// A call waiting for the person: its row is drawn, or updated from
    /// what the request says of it, and the ask offers exactly the agent's
    /// options.
    fn permission(&mut self, emit: &mut Emit, id: &RequestId, request: RequestPermissionRequest) {
        self.close_stream(emit);
        let call = request.tool_call.tool_call_id.clone();
        let amux_tool = self.amux_tool(&request.tool_call);
        self.tool_update(emit, &request.tool_call);
        if amux_tool || self.yolo {
            // amux's own tools never ask; in Yolo mode every tool permission
            // request is auto-approved. Prefer AllowOnce so switching out of
            // Yolo later resumes asking; fall back to AllowAlways if the agent
            // only offers AllowAlways.
            let allow = request
                .options
                .iter()
                .find(|option| option.kind == PermissionOptionKind::AllowOnce)
                .or_else(|| {
                    self.yolo
                        .then(|| {
                            request
                                .options
                                .iter()
                                .find(|option| option.kind == PermissionOptionKind::AllowAlways)
                        })
                        .flatten()
                });
            if let Some(allow) = allow {
                let response = acp_protocol::ClientResponse::RequestPermission(
                    acp_protocol::client::RequestPermissionResponse::selected(&allow.option_id),
                );
                self.write(
                    emit,
                    &acp_protocol::ClientMessage::response(id.clone(), response),
                );
                return self.decide(
                    emit,
                    &super::tool_key(&call),
                    wire::DecisionOutcome::Allowed,
                );
            }
        }
        let tool = self.tools.get(&call).cloned().unwrap_or_default();
        let ask = AcpAsk {
            key: self.ask_for(id),
            item_key: super::tool_key(&call),
            body: Some(acp_ask::Body::Permission(wire::AcpPermission {
                title: tool.title,
                kind: tool.kind,
                options: request
                    .options
                    .iter()
                    .map(|option| wire::AcpPermissionOption {
                        option_id: option.option_id.clone(),
                        name: option.name.clone(),
                        kind: permission_kind(&option.kind) as i32,
                    })
                    .collect(),
            })),
        };
        self.shared.open_ask(ask);
    }

    /// Whether a call is to one of amux's own tools that never ask, by the
    /// names the agent gives it: its title so far, and the title, name and
    /// input the permission request carries. OpenCode titles a call by its
    /// tool and its permission request by what it does (`opencode-allow`),
    /// so the call's earlier title counts too.
    fn amux_tool(&self, call: &ToolCallUpdate) -> bool {
        let naming = self.quirks().tool_naming;
        let tracked = self.tools.get(&call.tool_call_id);
        let used: Option<UseTool> = tracked
            .and_then(|tool| serde_json::from_slice(&tool.input_json).ok())
            .or_else(|| {
                call.raw_input
                    .clone()
                    .and_then(|input| serde_json::from_value(input).ok())
            });
        let names = [
            tracked.map(|tool| tool.title.clone()),
            call.title.clone().flatten(),
            call.name.clone().flatten(),
            used.map(|used| used.tool_name),
        ];
        names
            .iter()
            .flatten()
            .any(|name| naming.amux_tool(name).is_some())
    }

    /// An ask that is the work, drawn as its own row. The call it names as
    /// its own (`toolCallId`: Antigravity's question tool, `agy-question`,
    /// and Grok's, `grok-question`) is how the agent asks, so the call is
    /// drawn naming the ask's item, which stands for it as Claude's
    /// question does, and no client draws it as a step beside the ask.
    fn work_ask(
        &mut self,
        emit: &mut Emit,
        id: &RequestId,
        body: acp_ask::Body,
        call: Option<String>,
    ) {
        self.close_stream(emit);
        let key = self.ask_for(id);
        let ask = AcpAsk {
            item_key: ask_item::key(&key),
            key,
            body: Some(body),
        };
        if let Some(call) = call.filter(|call| !call.is_empty()) {
            self.folded.insert(call.clone(), ask.item_key.clone());
            if !self.tool_closed(&call) {
                self.emit_tool(emit, &call);
            }
        }
        self.shared.open_ask(ask.clone());
        self.emit_ask_item(emit, &ask, None);
    }

    /// A vendor's own method. Grok's questions open a question ask where
    /// the agent's quirks say it asks that way (`grok-question`). Any other
    /// request is refused at once, so the agent does not wait on amux for
    /// it: Grok's tool-server forms (`grok-elicitation`) included, as the
    /// answer they would take was never recorded. A notification on the
    /// known list is dropped by name, Grok's compaction report aside; one
    /// not on it is logged, so a new one is seen without being drawn.
    fn extension(&mut self, emit: &mut Emit, extension: Extension) {
        if let Some(id) = extension.id.clone() {
            if extension.method == xai::ASK_USER_QUESTION
                && self.quirks().xai_questions
                && let Ok(request) =
                    serde_json::from_value::<xai::AskUserQuestionRequest>(extension.params.clone())
            {
                return self.xai_question(emit, id, request);
            }
            self.refuse_request(emit, id, &extension.method);
        }
        if extension.method == grok::MODELS_UPDATE && self.quirks().context_in_update_meta {
            self.learn_windows(grok::windows(&extension.params));
        }
        if extension.method == grok::SERVER_STATUS
            && self.quirks().xai_servers
            && let Some(server) = grok::server(&extension.params)
        {
            match self
                .servers
                .iter_mut()
                .find(|held| held.name == server.name)
            {
                Some(held) => *held = server,
                None => self.servers.push(server),
            }
        }
        if extension.method == XAI_SESSION_NOTIFICATION
            && self.opened
            && self.quirks().xai_review
            && let Ok(notification) =
                serde_json::from_value::<XaiNotification>(extension.params.clone())
            && let Some(review) = grok::review(
                &notification.update.session_update,
                notification.update.kind.as_deref(),
                notification.update.tool_call_id.as_deref(),
            )
        {
            self.review(emit, review);
        }
        if extension.method == XAI_SESSION_NOTIFICATION
            && self.opened
            && let Ok(notification) =
                serde_json::from_value::<XaiNotification>(extension.params.clone())
            && notification.update.session_update == "auto_compact_completed"
        {
            self.close_stream(emit);
            let id = self.local_key("auto");
            self.compaction(
                emit,
                &id,
                notification.update.tokens_before,
                notification.update.tokens_after,
                true,
            );
        }
        if !extension.is_known() {
            self.log(
                emit,
                format!(
                    "{} sent {}, which amux does not read",
                    self.agent, extension.method
                ),
            );
        }
    }

    /// Grok's questions as a question ask: each with its options, one or
    /// several to pick, and words of the person's own taken too, as Grok
    /// takes them. One that comes while amux cancels the turn is answered
    /// cancelled at once, as every open ask was.
    fn xai_question(
        &mut self,
        emit: &mut Emit,
        id: RequestId,
        request: xai::AskUserQuestionRequest,
    ) {
        if self.cancelled {
            self.asks_seen += 1;
            let answer = xai::ExtensionAnswer::AskUserQuestion(xai::AskUserQuestionResponse::new(
                xai::QuestionOutcome::Cancelled,
                None,
            ));
            return self.write(
                emit,
                &acp_protocol::ClientMessage::ExtensionAnswer {
                    id,
                    answer,
                    extra: acp_protocol::Extra::new(),
                },
            );
        }
        let questions = request
            .questions
            .into_iter()
            .map(|question| wire::Question {
                header: String::new(),
                question: question.question,
                multi_select: question.multi_select.flatten().unwrap_or(false),
                options: question
                    .options
                    .into_iter()
                    .map(|option| wire::QuestionOption {
                        label: option.label,
                        description: option.description.unwrap_or_default(),
                        ..Default::default()
                    })
                    .collect(),
                allow_other: true,
                secret: false,
            })
            .collect();
        self.work_ask(
            emit,
            &id,
            acp_ask::Body::Question(wire::QuestionAsk { questions }),
            Some(request.tool_call_id),
        );
    }

    fn unknown(&mut self, emit: &mut Emit, unknown: acp_protocol::Unknown) {
        match (unknown.method.clone(), unknown.id.clone()) {
            (Some(method), Some(id)) => {
                self.refuse_request(emit, id, &method);
                self.unrecognized(emit, &method, "a request amux cannot read");
            }
            (Some(method), None) => {
                if unknown
                    .session_id()
                    .is_some_and(|session| !self.ours(&session))
                {
                    return;
                }
                self.unrecognized(emit, &method, "a notification amux cannot read");
            }
            (None, Some(id)) => {
                let unreadable = RpcError {
                    code: 0,
                    message: "an answer amux cannot read".to_owned(),
                    data: None,
                    extra: acp_protocol::Extra::new(),
                };
                self.response(emit, id, Err(unreadable));
            }
            (None, None) => self.unrecognized(emit, "message", "neither a request nor a response"),
        }
    }

    // --- answers -----------------------------------------------------------

    fn response(&mut self, emit: &mut Emit, id: RequestId, result: Result<Value, RpcError>) {
        let RequestId::String(id) = id else {
            return self.log(
                emit,
                format!("an answer to request {id}, which amux did not make"),
            );
        };
        match id.as_str() {
            INITIALIZE_REQUEST => self.initialized(emit, result),
            NEW_SESSION_REQUEST | RESUME_REQUEST | LOAD_REQUEST => {
                self.session_opened(emit, &id, result)
            }
            _ => match self.requests.remove(&id) {
                Some(Request::Prompt {
                    input_id,
                    message,
                    steer,
                }) => self.prompt_answered(emit, &id, input_id, message, steer, result),
                Some(Request::Set {
                    category,
                    value,
                    apply,
                }) => self.set_answered(emit, category, value, apply, result),
                // A request of an earlier process's.
                None if id.starts_with("amux-") => {}
                None => self.log(
                    emit,
                    format!("an answer to request {id}, which amux did not make"),
                ),
            },
        }
    }

    /// The agent answered `initialize`: unless it refused, or speaks another
    /// version of ACP, or cannot reopen the conversation, its session is
    /// opened. Every way out ends the incarnation, since no session would
    /// ever open and the agent would wait for good.
    fn initialized(&mut self, emit: &mut Emit, result: Result<Value, RpcError>) {
        self.start = super::opening::Start::Done;
        let init = match result {
            Ok(result) => serde_json::from_value::<InitializeResponse>(result),
            Err(error) => {
                return emit.effect(Effect::Exit {
                    cause: format!("{} refused to start: {}", self.agent, error.message),
                });
            }
        };
        let Ok(init) = init else {
            return emit.effect(Effect::Exit {
                cause: format!(
                    "{} answered initialize in a way amux cannot read",
                    self.agent
                ),
            });
        };
        if let Err(cause) = super::speaks(&self.agent, &init) {
            return emit.effect(Effect::Exit { cause });
        }
        if self.quirks().context_in_update_meta {
            self.learn_windows(grok::windows_at_start(init.meta.as_ref()));
        }
        self.reopens = Some(super::Reopens::of(&init));
        self.takes = Some(super::Takes::of(&init));
        self.say_capabilities();
        match self.opening(&init) {
            super::Opening::Unresumable => {
                return emit.effect(Effect::Exit {
                    cause: super::UNRESUMABLE.to_owned(),
                });
            }
            super::Opening::Unforkable => {
                return emit.effect(Effect::Exit {
                    cause: super::UNFORKABLE.to_owned(),
                });
            }
            super::Opening::Uncontinuable => {
                return emit.effect(Effect::Exit {
                    cause: super::UNCONTINUABLE.to_owned(),
                });
            }
            _ => {}
        }
        if let Some(method) = self.quirks().signed_in_method {
            let present = init
                .auth_methods
                .iter()
                .flatten()
                .any(|offered| offered.id() == Some(method));
            if present {
                self.sign_in = Some(signed(wire::SignInState::SignedIn));
                self.shared.signed_in();
            } else {
                self.sign_in = Some(signed(wire::SignInState::SignedOut));
            }
        }
        self.open_session(emit, &init);
    }

    /// The agent opened the session, or refused to. A refusal ends the
    /// incarnation with the agent's words: waiting would leave the agent
    /// starting for good, and a refused reopening is never covered by a new
    /// session, which would pass a fresh conversation off as the old one.
    /// The session id never changes under an agent, so nothing keyed by the
    /// agent's ids (its calls, its requests) needs the session in its key.
    fn session_opened(&mut self, emit: &mut Emit, id: &str, result: Result<Value, RpcError>) {
        self.start = super::opening::Start::Done;
        let reopened = id != NEW_SESSION_REQUEST;
        // The copy this process made was loaded for its history.
        let copied = self.in_history();
        // A new session where a conversation was had: the agent process
        // lost the conversation's id, and a fresh conversation is never
        // passed off as the old one reopened.
        if !reopened && self.session_id.is_some() {
            return emit.effect(Effect::Exit {
                cause: format!(
                    "the id of {}'s conversation was lost, so the conversation cannot be reopened; amux does not start a new one in its place",
                    self.agent
                ),
            });
        }
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                if error.code == acp_protocol::error_code::AUTH_REQUIRED {
                    // Not an end: the agent waits, signed out, as Claude
                    // does, and the next prompt asks it again.
                    self.sign_in = Some(signed(wire::SignInState::SignedOut));
                    self.shared.stopped_by(crate::notice::signed_out());
                    self.shared.awaiting_sign_in(true);
                    self.awaiting_sign_in = true;
                    self.reopening = false;
                    self.log(
                        emit,
                        format!(
                            "{} wants a sign-in before it opens a session: {}",
                            self.agent, error.message
                        ),
                    );
                    // A prompt that came while this ask was in flight is
                    // asked for once more, not left for the next prompt.
                    if std::mem::take(&mut self.reopen_again) {
                        self.reopen_after_sign_in(emit);
                    }
                    return;
                }
                // The copy is open all the same, and remembers.
                if copied {
                    self.history_over(emit, true);
                    return self.session_ready(emit, wire::BoundaryKind::Forked);
                }
                let what = if reopened {
                    "reopen its conversation"
                } else {
                    "open a session"
                };
                return emit.effect(Effect::Exit {
                    cause: format!("{} refused to {what}: {}", self.agent, error.message),
                });
            }
        };
        if self.quirks().context_in_update_meta {
            self.learn_windows(grok::windows_in_session(&result));
        }
        let setup = if reopened {
            serde_json::from_value::<SessionSetup>(result).ok()
        } else {
            // A new session must name itself.
            serde_json::from_value::<NewSessionResponse>(result)
                .ok()
                .map(|answer| SessionSetup {
                    session_id: Some(answer.session_id),
                    modes: answer.modes,
                    models: answer.models,
                    config_options: answer.config_options,
                    meta: answer.meta,
                    extra: answer.extra,
                })
        };
        let Some(setup) = setup else {
            return emit.effect(Effect::Exit {
                cause: format!("{} opened a session amux cannot read", self.agent),
            });
        };
        if let Some(session) = setup.session_id
            && self.session_id.as_ref() != Some(&session)
        {
            emit.effect(Effect::ProviderSession {
                id: session.clone(),
            });
            self.session_id = Some(session);
            // Now it has a conversation to lose.
            self.say_capabilities();
        }
        let offered = choices(
            setup.config_options.flatten().as_deref(),
            setup.modes.flatten().as_ref(),
            setup.models.as_ref(),
        );
        // A load may leave out what the fork already said.
        if !copied || !offered.is_empty() {
            self.choices = offered;
        }
        self.offers_changed = true;
        if !reopened || self.starting.is_empty() {
            self.starting = self
                .choices
                .iter()
                .map(|choice| (choice.category, choice.current.clone()))
                .collect();
        }
        // An agent that gives a session needs no sign-in it lacks.
        self.sign_in = Some(signed(wire::SignInState::SignedIn));
        self.shared.signed_in();
        self.shared.awaiting_sign_in(false);
        self.awaiting_sign_in = false;
        self.reopening = false;
        self.reopen_again = false;
        if !reopened && self.continues_outside() {
            return self.read_history(emit);
        }
        self.history_over(emit, false);
        self.session_ready(
            emit,
            match (copied, reopened) {
                (true, _) => wire::BoundaryKind::Forked,
                (false, true) => wire::BoundaryKind::Resumed,
                (false, false) => wire::BoundaryKind::Started,
            },
        );
    }

    /// The session is open: the agent takes input once its settings are
    /// restored.
    fn session_ready(&mut self, emit: &mut Emit, kind: wire::BoundaryKind) {
        self.opened = true;
        self.start_boundary(emit, kind);
        self.apply_wanted(emit);
    }

    /// A setting's answer. What amux wants follows the newest pick of each
    /// setting: an answer to an older one, refused or not, changes it only
    /// while no newer pick of the same setting is in flight.
    fn set_answered(
        &mut self,
        emit: &mut Emit,
        category: Category,
        value: String,
        apply: bool,
        result: Result<Value, RpcError>,
    ) {
        let newer = self.requests.values().any(|request| {
            matches!(request, Request::Set { category: pending, .. } if *pending == category)
        });
        match result {
            Err(error) => {
                self.log(
                    emit,
                    format!("{} refused a setting: {}", self.agent, error.message),
                );
                if !newer {
                    // A person's pick it refused is not kept for later
                    // agents either.
                    self.picking.remove(&category);
                    // The session keeps what it has.
                    match self.current(category) {
                        Some(current) if !apply => {
                            self.wanted.insert(category, current);
                        }
                        _ => {
                            self.wanted.remove(&category);
                        }
                    }
                }
            }
            Ok(result) => {
                match serde_json::from_value::<SetSessionConfigOptionResponse>(result) {
                    Ok(answer) => self.merge_options(&answer.config_options),
                    // `session/set_mode` answers `{}` (`agy-config`): the
                    // session has the mode now.
                    Err(_) => {
                        if let Some(choice) = self
                            .choices
                            .iter_mut()
                            .find(|choice| choice.category == category)
                        {
                            choice.current = value.clone();
                        }
                    }
                }
                if !newer {
                    // The newest pick of the setting, taken: its host keeps
                    // a person's model or effort, never a mode.
                    if self.picking.remove(&category) {
                        match category {
                            Category::Model => emit.picked_model(value.clone()),
                            Category::Effort => emit.picked_effort(value.clone()),
                            Category::Mode
                                if !self.yolo && super::is_permission(&self.agent, &value) =>
                            {
                                emit.picked_permission(value.clone());
                            }
                            Category::Mode => {}
                        }
                    }
                    self.wanted.insert(category, value);
                }
            }
        }
        if apply {
            self.apply_wanted(emit);
        }
    }

    fn prompt_answered(
        &mut self,
        emit: &mut Emit,
        id: &str,
        input_id: Vec<u8>,
        message: bool,
        steer: bool,
        result: Result<Value, RpcError>,
    ) {
        self.prompts.retain(|prompt| prompt != id);
        if let Ok(answer) = &result
            && let Ok(PromptResponse {
                usage: Some(Some(used)),
                ..
            }) = PromptResponse::deserialize(answer)
        {
            let model = self.current(Category::Model).unwrap_or_default();
            self.shared
                .usage()
                .spent(super::usage::spent(&model, &used));
        }
        if message {
            self.shared.message_consumed(&input_id);
        }
        if steer && let Err(error) = &result {
            // The agent would not take the prompt into its turn: it waits
            // again, and the refusal says why.
            self.shared.steer_refused(&input_id);
            let key = self.local_key("error");
            self.emit_item(
                emit,
                ItemDraft {
                    key,
                    body: item_body(acp_item::Kind::Error(wire::ApiError {
                        error_kind: error.code.to_string(),
                        message: error.message.clone(),
                        ..Default::default()
                    })),
                    complete: true,
                    ..Default::default()
                },
            );
            if !self.prompts.is_empty() {
                return;
            }
        }
        if steer && result.is_ok() {
            self.steer_reflected(emit, &input_id);
        }
        // A later prompt the agent folded into this turn: the turn goes on
        // under it (`agy-mid_turn`).
        if let Some(later) = self.prompts.first().cloned() {
            if let Some(Request::Prompt {
                input_id,
                steer: true,
                ..
            }) = self.requests.get(&later).cloned()
            {
                self.steer_reflected(emit, &input_id);
            }
            return;
        }
        self.turn_over(emit, result);
    }

    fn steer_reflected(&mut self, emit: &mut Emit, input_id: &[u8]) {
        let Some(entry) = self
            .shared
            .steer_reflected(|entry| entry.input_id == input_id)
        else {
            return;
        };
        self.close_stream(emit);
        // An agent message sent into the turn draws as the message it is.
        let key = match self.message_row(emit, &entry.input_id) {
            Some(key) => key,
            None => {
                let key = super::prompt_key(&entry.input_id);
                self.emit_item(
                    emit,
                    ItemDraft {
                        key: key.clone(),
                        from_person: self.shared.from_person(&entry),
                        text: entry.text,
                        attachments: entry.attachments,
                        input_id: entry.input_id,
                        body: item_body(acp_item::Kind::Steer(wire::Steer {})),
                        complete: true,
                        ..Default::default()
                    },
                );
                key
            }
        };
        self.shared.steered(&key);
    }

    /// The turn is over: the answer to its last prompt came.
    fn turn_over(&mut self, emit: &mut Emit, result: Result<Value, RpcError>) {
        use wire::{AcpNoticeKind as Notice, TurnOutcome as Outcome};
        self.close_stream(emit);
        self.cancelled = false;
        let ended = |kind, words: &str| (kind, words.to_owned());
        // Why it failed, in the agent's words, for the turn's record.
        let mut detail = None;
        let (outcome, notice) = match result {
            Ok(result) => match serde_json::from_value::<PromptResponse>(result) {
                Ok(answer) => match answer.stop_reason {
                    StopReason::EndTurn => (Outcome::Completed, None),
                    StopReason::Cancelled => (Outcome::Interrupted, None),
                    StopReason::Refusal => (
                        Outcome::Completed,
                        Some(ended(Notice::Refusal, "The model refused to go on.")),
                    ),
                    // A stop at a limit is not a failure: the turn ended
                    // there, and its notice says which limit.
                    StopReason::MaxTokens => (
                        Outcome::Completed,
                        Some(ended(
                            Notice::MaxTokens,
                            "The turn reached the model's token limit.",
                        )),
                    ),
                    StopReason::MaxTurnRequests => (
                        Outcome::Completed,
                        Some(ended(
                            Notice::MaxTurnRequests,
                            "The turn reached the agent's limit on model requests.",
                        )),
                    ),
                    StopReason::Other(reason) => {
                        self.log(emit, format!("a turn ended {reason:?}"));
                        (Outcome::Completed, None)
                    }
                },
                Err(_) => {
                    self.log(emit, "a prompt answer amux cannot read".to_owned());
                    (Outcome::Completed, None)
                }
            },
            Err(error) => {
                detail = Some(error.message.clone());
                if error.code == acp_protocol::error_code::AUTH_REQUIRED {
                    self.sign_in = Some(signed(wire::SignInState::SignedOut));
                    self.shared.stopped_by(crate::notice::signed_out());
                } else {
                    self.shared
                        .stopped_by(crate::notice::failed(&error.message));
                }
                let key = self.local_key("error");
                self.emit_item(
                    emit,
                    ItemDraft {
                        key,
                        body: item_body(acp_item::Kind::Error(wire::ApiError {
                            error_kind: error.code.to_string(),
                            message: error.message,
                            ..Default::default()
                        })),
                        complete: true,
                        ..Default::default()
                    },
                );
                (Outcome::Failed, None)
            }
        };
        if let Some((kind, words)) = notice {
            self.notice(
                emit,
                kind,
                wire::AcpNoticeSeverity::Warning,
                String::new(),
                words,
            );
        }
        for ask in self.shared.close_all_asks() {
            self.dismiss(emit, &ask);
        }
        self.settle_tools(emit);
        self.step_tools.clear();
        self.shared.steers_lost();
        self.shared.turn_ended(emit, outcome, detail);
    }
}

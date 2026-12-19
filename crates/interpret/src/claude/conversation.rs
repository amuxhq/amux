//! A thread of a Claude conversation, read into its chat: the agent's own
//! (its main thread), or one of its subagents'.
//!
//! Claude's Agent tool starts subagents inside the agent's own Claude
//! process; each is an amux agent of its own (see `crate::subagent`), and
//! its chat holds its prompt, thinking, text, tool calls and results.
//! Claude forwards each subagent's frames on its stream, tagged with the
//! subagent's id, written as it writes the agent's own, so one reader
//! ([`Thread`]) reads both, with the thread as its parameter: what a thread
//! reads differently is in its implementation, [`MainThread`] or
//! [`SubagentThread`]. What only the main thread reads (Claude's stream,
//! commands, results, tasks and the rest of the session) is `facts`'. How
//! Claude says a subagent started, which call started it, how it ended, how
//! its asks are answered and how it is stopped is `subagents`'.

use std::collections::BTreeMap;

use claude_protocol::stream::{ContentBlock, MessageContent, ToolResultBody};
use prost::Message as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use wire::{
    AskClosed, BackgroundJob, ClaudeAsk, ClaudeSnapshot, DecisionOutcome, ToolState, claude_item,
};

use super::answers::Decided;
use super::items::{
    AnsweredResult, Task, Tool, item_body, message_text, question_ask_text, split_tool_name,
    tool_result_text,
};
use crate::{
    Emit, ItemDraft, RunEnd, Subagent, ask_item, is_status_tool, status_working_on, unknown,
};

/// The text Claude writes when a person stops a call or a subagent.
const INTERRUPTED: &str = "[Request interrupted by user";

/// The tool that starts a Claude subagent.
pub(crate) const AGENT_TOOL: &str = "Agent";

/// What a subagent's own call keeps beside what is drawn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct SubCall {
    /// Its result returned only that a task was launched in the background
    /// (a nested subagent, a shell): the row stays running until that
    /// task's end finishes it.
    pub(crate) launched: bool,
}

/// One Claude subagent's conversation as its chat draws it: its calls by
/// tool-use id while they can still change, and the blocks of each
/// assistant message seen so far, which key its items.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Conversation {
    pub(crate) tools: BTreeMap<String, Tool<SubCall>>,
    pub(crate) blocks: BTreeMap<String, u32>,
    /// The model its newest assistant message ran.
    pub(crate) model: Option<String>,
    /// What it last said it is working on, with amux's status tool: a
    /// subagent's own `status` call is about itself.
    pub(crate) working_on: Option<String>,
    /// The text of its newest assistant frame that had any: what a
    /// completed subagent reports, which outlives its end so the call that
    /// ran it can hand it back.
    #[serde(default)]
    pub(crate) last_said: String,
}

/// The line that opens Claude's frame around a subagent's report in the
/// result of the call that ran it (as Claude 2.1.325 writes it). Above it
/// Claude lists the subagent's tools in a tag of its own; below it every
/// line of the report is indented two spaces, so the first line at column
/// zero ends the report: the subagent's id and token use, for the model.
const HAND_BACK: &str = "[Subagent hand-back]";

/// The report inside Claude's frame, as the subagent wrote it; None for a
/// result with no frame.
pub(crate) fn hand_back(output: &str) -> Option<String> {
    let mut lines = output.lines();
    lines.find(|line| line.starts_with(HAND_BACK))?;
    let report: Vec<&str> = lines.map_while(|line| line.strip_prefix("  ")).collect();
    Some(report.join("\n").trim_end().to_owned())
}

/// What a call that ran a subagent hands back, out of its result `output`:
/// `said`, the subagent's own last words, when they are known to be its
/// last; else the report out of Claude's frame, which is for the parent's
/// model and not a reader; else the result as it came. A result that is a
/// JSON object is Claude's bookkeeping for the model (a SendMessage's
/// `{"success":true,"message":"Resuming agent …"}`), never the subagent's
/// words, so it hands back nothing.
pub(crate) fn subagent_answer(said: Option<&str>, output: String) -> String {
    match said.filter(|said| !said.trim().is_empty()) {
        Some(said) => said.to_owned(),
        None if serde_json::from_str::<serde_json::Map<String, Value>>(&output).is_ok() => {
            String::new()
        }
        None => hand_back(&output).unwrap_or(output),
    }
}

/// Whether a SendMessage's result says only that it resumed a subagent
/// that had stopped, which runs on in the background: Claude's
/// `{"success":true,"message":"Resuming agent …","resumedAgentId":…}`, in
/// the structured result or as the text. The subagent's end says how it
/// went, with its words.
pub(crate) fn resumed_in_background(result: Option<&Value>, output: &str) -> bool {
    let resumed = |value: &Value| {
        value
            .get("resumedAgentId")
            .and_then(Value::as_str)
            .is_some_and(|id| !id.is_empty())
    };
    result.is_some_and(resumed)
        || serde_json::from_str::<Value>(output).is_ok_and(|value| resumed(&value))
}

/// Whether the call `tool` ran a subagent, whose result is that subagent's
/// report: an Agent call, or a SendMessage that continued one.
pub(crate) fn runs_subagent<T>(tool: &Tool<T>) -> bool {
    !tool.child_agent_id.is_empty() || (tool.server.is_empty() && tool.name == AGENT_TOOL)
}

/// Whether a user message's text is Claude's own note to the model rather
/// than something its parent said to the subagent: a background task's
/// notification, a reminder, or the marker of an interruption.
fn claude_note(text: &str) -> bool {
    let text = text.trim_start();
    text.is_empty()
        || text.starts_with(INTERRUPTED)
        || text.starts_with("<task-notification>")
        || text.starts_with("[SYSTEM NOTIFICATION")
        || text.starts_with("<system-reminder>")
}

/// Whether a call's result says only that it launched work in the
/// background: an Agent call whose subagent runs on, a SendMessage that
/// resumed one, or a shell sent to the background. The work's own end says
/// how it went.
pub(crate) fn launched_in_background(result: Option<&Value>, output: &str) -> bool {
    if resumed_in_background(result, output) {
        return true;
    }
    let Some(result) = result else {
        return output.starts_with("Async agent launched");
    };
    result.get("isAsync").and_then(Value::as_bool) == Some(true)
        || result.get("status").and_then(Value::as_str) == Some("async_launched")
        || result
            .get("backgroundTaskId")
            .and_then(Value::as_str)
            .is_some_and(|id| !id.is_empty())
}

/// How a subagent ended, as Claude's notice would say it, read from the
/// result of the call that ran it in the foreground when no notice came
/// first: a call cut by an interrupt or refused stopped it, another error
/// failed it, and an answer finished it.
pub(crate) fn returned_status(is_error: bool, output: &str) -> &'static str {
    if !is_error {
        "completed"
    } else if output.starts_with(super::answers::REJECTED) || output.contains(INTERRUPTED) {
        "stopped"
    } else {
        "failed"
    }
}

/// A thread's calls by tool-use id.
pub(crate) type Calls<C> = BTreeMap<String, Tool<C>>;

/// The result blocks of a user frame: each call's id, its result's body,
/// and whether Claude marked it an error.
pub(crate) fn results(
    content: &MessageContent,
) -> impl Iterator<Item = (&str, Option<&ToolResultBody>, bool)> {
    let blocks = match content {
        MessageContent::Blocks(blocks) => blocks.as_slice(),
        MessageContent::Text(_) => &[],
    };
    blocks.iter().filter_map(|block| match block {
        ContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error,
            ..
        } => Some((
            tool_use_id.as_str(),
            content.as_ref(),
            is_error.unwrap_or(false),
        )),
        _ => None,
    })
}

/// The calls among `calls` whose results `content` carries that ran a
/// subagent of their own, each with that subagent's agent id.
pub(crate) fn ran_subagents<C>(
    calls: &Calls<C>,
    content: &MessageContent,
) -> Vec<(String, Vec<u8>)> {
    results(content)
        .filter_map(|(id, _, _)| {
            let tool = calls.get(id)?;
            (!tool.child_agent_id.is_empty()).then(|| (id.to_owned(), tool.child_agent_id.clone()))
        })
        .collect()
}

/// One thread of a Claude conversation as its chat draws it: the agent's
/// own ([`MainThread`]) or one of its subagents' ([`SubagentThread`]).
/// Claude writes both alike, so the provided methods read both; what a
/// thread does differently is in what it implements.
pub(crate) trait Thread {
    /// What a call of this thread keeps beside what is drawn.
    type Call: Default;

    /// Its calls by tool-use id, and the session's task list, which a
    /// task tool's result changes whichever thread called it: Claude keeps
    /// one list for a host and all its subagents.
    fn calls_and_tasks(&mut self) -> (&mut Calls<Self::Call>, &mut Option<Vec<Task>>);

    /// The blocks of each assistant message seen so far, which key its
    /// items.
    fn blocks(&mut self) -> &mut BTreeMap<String, u32>;

    fn now_ms(&self) -> i64;

    /// Claude's permission mode, which a new call is read under: a file
    /// written in plan mode is part of the plan.
    fn permission(&self) -> Option<String>;

    /// Writes one of its items at its full current state.
    fn item(&mut self, draft: ItemDraft);

    /// A complete reply written under `key`.
    fn replied(&mut self, key: &str);

    /// What it says it is working on, with amux's status tool.
    fn working_on(&mut self, working_on: Option<String>);

    /// Whether the result of `tool` says only that it launched work in the
    /// background, the row taking that as this thread draws it.
    fn launched(
        tool: &mut Tool<Self::Call>,
        is_error: bool,
        output: &str,
        result: Option<&Value>,
        now_ms: i64,
    ) -> bool;

    /// A result came for a call it does not hold.
    fn result_without_call(&mut self);

    /// The call `id` has its result.
    fn finished(&mut self, id: &str);

    /// What a user frame says besides its calls' results; `results` is
    /// whether it carried any.
    fn words(&mut self, key: &str, content: &MessageContent, results: bool);

    fn calls(&mut self) -> &mut Calls<Self::Call> {
        self.calls_and_tasks().0
    }

    /// Writes the call's row, if it changed.
    fn emit_tool(&mut self, id: &str) {
        if let Some(draft) = self.calls().get_mut(id).and_then(|tool| tool.draft(id)) {
            self.item(draft);
        }
    }

    /// A call it makes: its row opens running, or takes the input that
    /// arrived since. An ask for a call can come before the call's own
    /// frame, and a streamed call before its input, so any of them may
    /// open it.
    fn tool_seen(&mut self, id: &str, name: &str, input: Option<&Value>) {
        if id.is_empty() {
            return;
        }
        let (server, tool_name) = split_tool_name(name);
        if is_status_tool(&server, &tool_name)
            && let Some(input) = input
            && let Some(working_on) = status_working_on(input.to_string().as_bytes())
        {
            self.working_on(working_on);
        }
        let (now, permission) = (self.now_ms(), self.permission());
        let tool = self.calls().entry(id.to_owned()).or_insert_with(|| {
            Tool::running(name, now, permission.as_deref(), Self::Call::default())
        });
        if let Some(input) = input {
            tool.set_input(input);
        }
        self.emit_tool(id);
    }

    /// A text or thinking block, finished as it stands.
    fn said(&mut self, key: String, text: String, thinking: bool) {
        let (body, (text, attachments)) = if thinking {
            (
                item_body(claude_item::Kind::Thinking(wire::Thinking {
                    complete: true,
                })),
                (text, Vec::new()),
            )
        } else {
            (
                item_body(claude_item::Kind::Message(wire::Text { complete: true })),
                crate::shared::parse_reply(text),
            )
        };
        self.item(ItemDraft {
            key: key.clone(),
            text,
            attachments,
            body,
            complete: true,
            ..Default::default()
        });
        if !thinking {
            self.replied(&key);
        }
    }

    /// One assistant message's blocks, or the next of them: Claude writes
    /// a message a block at a time on both of its channels, so each block
    /// is keyed by its message and its place in it.
    fn content(&mut self, message_id: &str, blocks: &[ContentBlock]) {
        let base = self.blocks().get(message_id).copied().unwrap_or(0);
        self.blocks()
            .insert(message_id.to_owned(), base + blocks.len() as u32);
        for (offset, block) in blocks.iter().enumerate() {
            let key = format!("{message_id}:{}", base + offset as u32);
            match block {
                ContentBlock::Text { text, .. } => self.said(key, text.clone(), false),
                ContentBlock::Thinking { thinking, .. } => self.said(key, thinking.clone(), true),
                // Claude keeps a redacted block's thinking to itself.
                ContentBlock::RedactedThinking { .. } => self.said(key, String::new(), true),
                ContentBlock::ToolUse {
                    id, name, input, ..
                } => self.tool_seen(id, name, Some(input)),
                other => self.item(ItemDraft {
                    key,
                    body: item_body(claude_item::Kind::Unrecognized(wire::Unrecognized {
                        fact_type: format!("assistant/{}", other.kind()),
                        summary: String::new(),
                    })),
                    complete: true,
                    ..Default::default()
                }),
            }
        }
    }

    /// An assistant frame Claude marked as an error, under its uuid: the
    /// error's row, with the frame's words.
    fn failed(&mut self, uuid: &str, error: String, message: String) {
        self.item(ItemDraft {
            key: uuid.to_owned(),
            body: item_body(claude_item::Kind::ApiError(wire::ApiError {
                error_kind: error,
                message,
                ..Default::default()
            })),
            complete: true,
            ..Default::default()
        });
    }

    /// One user frame: its calls' results, then whatever else it says.
    /// `key` is its uuid; `result` is its structured result of a call;
    /// `said` is, by call, the last words of a subagent one of these
    /// results ran, where they are known to be its last.
    fn user(
        &mut self,
        key: &str,
        content: &MessageContent,
        result: Option<&Value>,
        said: &BTreeMap<String, String>,
    ) {
        let mut any = false;
        for (id, body, is_error) in results(content) {
            any = true;
            let said = said.get(id).map(String::as_str);
            self.tool_result(id, body, is_error, result, said);
        }
        self.words(key, content, any);
    }

    fn tool_result(
        &mut self,
        id: &str,
        content: Option<&ToolResultBody>,
        is_error: bool,
        result: Option<&Value>,
        said: Option<&str>,
    ) {
        let output = tool_result_text(content);
        let now = self.now_ms();
        let (calls, tasks) = self.calls_and_tasks();
        let Some(tool) = calls.get_mut(id) else {
            return self.result_without_call();
        };
        if Self::launched(tool, is_error, &output, result, now) {
            return self.emit_tool(id);
        }
        let denied = tool
            .decision
            .as_ref()
            .is_some_and(|decision| decision.outcome == DecisionOutcome::Denied as i32);
        // A call the person interrupted, or one amux's own rejection
        // refused, was cancelled rather than failed: neither is the tool
        // going wrong.
        let refused = is_error && output.starts_with(super::answers::REJECTED);
        tool.state = if denied {
            ToolState::Denied
        } else if refused || (is_error && output.starts_with(INTERRUPTED)) {
            ToolState::Cancelled
        } else if is_error {
            ToolState::Failed
        } else {
            ToolState::Succeeded
        } as i32;
        // A denial's result is the rejection amux wrote; the person's note
        // is on the decision.
        tool.outcome_text = if denied && output.starts_with(super::answers::REJECTED) {
            String::new()
        } else if tool.state == ToolState::Succeeded as i32 && runs_subagent(tool) {
            subagent_answer(said, output)
        } else {
            output
        };
        tool.take_result(result);
        // A question nothing here closed: Claude's own record says how.
        if tool.question && tool.asked.is_none() {
            tool.asked = Some(match result.map(AnsweredResult::deserialize) {
                // A record with no answers in it answered nothing: every
                // field of Claude's record is optional, so any object reads
                // as one.
                Some(Ok(answered)) if !is_error && !answered.answers.is_empty() => {
                    ask_item::recorded_by_claude(
                        &question_ask_text(&tool.input),
                        &answered.answers,
                        &answered.annotations,
                    )
                }
                _ => ask_item::dismissed(),
            });
        }
        tool.ended_at_ms.get_or_insert(now);
        tool.apply_to_tasks(tasks, result.unwrap_or(&Value::Null));
        self.emit_tool(id);
        self.finished(id);
    }

    /// A decision on one of its calls, reached on an ask: an allowance, a
    /// denial, a plan's verdict or a question's record.
    fn decide(&mut self, id: &str, decided: Decided) {
        let now = self.now_ms();
        let Some(tool) = self.calls().get_mut(id) else {
            return;
        };
        match decided {
            // A question cannot be declined: one refused anyway closed
            // without answers.
            Decided::Tool(_) if tool.question => {
                tool.asked.get_or_insert_with(ask_item::dismissed);
            }
            Decided::Tool(decision) => {
                if decision.outcome == DecisionOutcome::Allowed as i32 {
                    tool.started_at_ms.get_or_insert(now);
                }
                tool.decision = Some(decision.to_wire());
            }
            Decided::Plan(verdict) => tool.plan = Some(verdict),
            Decided::Question(closed) => tool.asked = Some(closed),
        }
        self.emit_tool(id);
    }

    /// An ask it raised for the call `call` closed with no answer: a call
    /// still in flight will never run as asked, so it reads cancelled until
    /// Claude says more.
    fn dismissed(&mut self, call: &str) {
        let now = self.now_ms();
        let Some(tool) = self.calls().get_mut(call) else {
            return;
        };
        if let Some(plan) = tool.plan.as_mut().filter(|plan| plan.undecided()) {
            *plan = super::items::Verdict::of(wire::PlanVerdict::Dismissed);
        }
        if tool.question && tool.asked.is_none() {
            tool.asked = Some(ask_item::dismissed());
        }
        if matches!(
            ToolState::try_from(tool.state),
            Ok(ToolState::Pending | ToolState::Running)
        ) {
            tool.state = ToolState::Cancelled as i32;
            tool.ended_at_ms.get_or_insert(now);
        }
        self.emit_tool(call);
    }

    /// One of its calls now opens the provider subagent `child`: the
    /// Agent call that started it, or a SendMessage that continued it.
    /// False when the call is not one of its own.
    fn link(&mut self, call: &str, child: &[u8]) -> bool {
        let Some(tool) = self.calls().get_mut(call) else {
            return false;
        };
        if tool.child_agent_id != child {
            tool.child_agent_id = child.to_vec();
            self.emit_tool(call);
        }
        true
    }
}

/// The agent's own thread, written into its own part of the step.
pub(crate) struct MainThread<'a> {
    pub(crate) state: &'a mut super::State,
    pub(crate) emit: &'a mut Emit,
}

impl Thread for MainThread<'_> {
    type Call = ();

    fn calls_and_tasks(&mut self) -> (&mut Calls<()>, &mut Option<Vec<Task>>) {
        (&mut self.state.tools, &mut self.state.tasks)
    }

    fn blocks(&mut self) -> &mut BTreeMap<String, u32> {
        &mut self.state.blocks
    }

    fn now_ms(&self) -> i64 {
        self.state.shared.now_ms()
    }

    fn permission(&self) -> Option<String> {
        self.state.mode.in_force().map(str::to_owned)
    }

    fn item(&mut self, draft: ItemDraft) {
        self.state.shared.item(self.emit, draft);
    }

    /// The agent's reply is also the line its row quotes.
    fn replied(&mut self, key: &str) {
        self.state.shared.note_message(key);
        self.state.shared.reply_said(self.emit, key);
    }

    fn working_on(&mut self, working_on: Option<String>) {
        self.state.shared.set_working_on(working_on);
    }

    /// A subagent launched, or continued, in the background: the call
    /// finishes as launched, final with its turn, and what its result says
    /// is for the model. A finished turn never changes, so the work's end
    /// is its notification's own item. Any other call that went on in the
    /// background (a shell) finishes with its result and runs on as one of
    /// the agent's jobs.
    fn launched(
        tool: &mut Tool<()>,
        is_error: bool,
        output: &str,
        result: Option<&Value>,
        now_ms: i64,
    ) -> bool {
        if is_error || !runs_subagent(tool) || !launched_in_background(result, output) {
            return false;
        }
        tool.finish_as_launched(now_ms);
        true
    }

    fn result_without_call(&mut self) {
        self.state.shared.result_without_call("a user message");
    }

    /// A finished call stays until its turn ends: a background task's
    /// notification, and a subagent's frames, are matched to the call that
    /// ran it.
    fn finished(&mut self, _id: &str) {}

    /// Its prompts are drawn as amux hands them to Claude, never from
    /// Claude's record of them: the marker of an interruption is all the
    /// words that are read.
    fn words(&mut self, _key: &str, content: &MessageContent, _results: bool) {
        if message_text(content).trim_start().starts_with(INTERRUPTED) {
            self.state.interrupted = true;
        }
    }
}

/// A subagent's thread, written into its part of the step.
pub(crate) struct SubagentThread<'a> {
    pub(crate) conversation: &'a mut Conversation,
    pub(crate) view: Subagent<'a, ClaudeAsk>,
    pub(crate) tasks: &'a mut Option<Vec<Task>>,
}

impl Thread for SubagentThread<'_> {
    type Call = SubCall;

    fn calls_and_tasks(&mut self) -> (&mut Calls<SubCall>, &mut Option<Vec<Task>>) {
        (&mut self.conversation.tools, self.tasks)
    }

    fn blocks(&mut self) -> &mut BTreeMap<String, u32> {
        &mut self.conversation.blocks
    }

    fn now_ms(&self) -> i64 {
        self.view.now_ms
    }

    /// The permission mode amux reads is the agent's own: nothing a
    /// subagent writes is read as part of the agent's plan.
    fn permission(&self) -> Option<String> {
        None
    }

    fn item(&mut self, draft: ItemDraft) {
        self.view.item(draft);
    }

    fn replied(&mut self, key: &str) {
        self.view.note_message(key);
    }

    /// A subagent's own `status` call is about itself.
    fn working_on(&mut self, working_on: Option<String>) {
        self.conversation.working_on = working_on;
    }

    /// Work it launched in the background (a nested subagent, a shell):
    /// its run is one turn, still open, so the row stays running until
    /// that work's end finishes it.
    fn launched(
        tool: &mut Tool<SubCall>,
        is_error: bool,
        output: &str,
        result: Option<&Value>,
        _now_ms: i64,
    ) -> bool {
        if is_error || !launched_in_background(result, output) {
            return false;
        }
        tool.of.launched = true;
        tool.background = true;
        true
    }

    /// Its frames can begin mid-run (a frame tagged with a subagent no
    /// start announced starts it), so a result of a call it never saw is
    /// not a fault.
    fn result_without_call(&mut self) {}

    /// A finished call never changes, and the run it is in may be long, so
    /// it goes at once rather than at a turn's end: the checkpoint does not
    /// grow with every call, and a frame that names it later is a late one
    /// of work that ended.
    fn finished(&mut self, id: &str) {
        self.conversation.tools.remove(id);
    }

    /// What its parent's model asked of it (its prompt, or a message
    /// continuing it) is its prompt row; Claude's own notes to the model
    /// draw nothing.
    fn words(&mut self, key: &str, content: &MessageContent, results: bool) {
        if results {
            return;
        }
        let text = message_text(content);
        if claude_note(&text) || key.is_empty() {
            return;
        }
        let (text, attachments) = crate::shared::parse_reply(text);
        self.view.item(ItemDraft {
            key: key.to_owned(),
            text,
            attachments,
            body: item_body(claude_item::Kind::Prompt(wire::Prompt::default())),
            complete: true,
            ..Default::default()
        });
        self.view.input_written(key);
    }
}

impl SubagentThread<'_> {
    /// One assistant frame of its own: the model it ran, its words, which
    /// are what it reports if they are its last, and its blocks.
    pub(crate) fn assistant(&mut self, message_id: &str, model: &str, blocks: &[ContentBlock]) {
        if !model.is_empty() && model != "<synthetic>" {
            self.conversation.model = Some(model.to_owned());
        }
        let said = super::items::blocks_text(blocks);
        if !said.is_empty() {
            self.conversation.last_said = said;
        }
        self.content(message_id, blocks);
    }

    /// A call it launched into the background finished: a nested
    /// subagent's end, or its shell's. `text` is what the task reported.
    pub(crate) fn finish_launched(&mut self, call: &str, state: ToolState, text: Option<&str>) {
        let now = self.now_ms();
        let Some(tool) = self
            .conversation
            .tools
            .get_mut(call)
            .filter(|tool| tool.of.launched)
        else {
            return;
        };
        tool.state = state as i32;
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            text.clone_into(&mut tool.outcome_text);
        }
        tool.ended_at_ms.get_or_insert(now);
        self.emit_tool(call);
        self.conversation.tools.remove(call);
    }

    /// It is ending: a call still running will not finish, so it ends as
    /// cancelled, now.
    pub(crate) fn close(&mut self) {
        let now = self.now_ms();
        let open: Vec<String> = self.conversation.tools.keys().cloned().collect();
        for id in open {
            if let Some(tool) = self.conversation.tools.get_mut(&id)
                && matches!(
                    ToolState::try_from(tool.state),
                    Ok(ToolState::Pending | ToolState::Running)
                )
            {
                tool.state = ToolState::Cancelled as i32;
                tool.ended_at_ms.get_or_insert(now);
            }
            self.emit_tool(&id);
        }
        self.conversation.tools.clear();
        self.conversation.blocks.clear();
    }
}

impl Conversation {
    /// Whether one of its calls is `call`, still open.
    pub(crate) fn holds(&self, call: &str) -> bool {
        self.tools.contains_key(call)
    }

    /// Whether it has a call to tool server `server` still running: a form
    /// that server raises mid-call is that call's.
    pub(crate) fn calls_server(&self, server: &str) -> bool {
        self.tools.values().any(|tool| {
            tool.server == server && tool.state == ToolState::Running as i32 && !tool.of.launched
        })
    }

    /// Its snapshot: its open asks, the jobs it lists (its own, where it
    /// can be stopped, and the background commands it started), the model
    /// it runs and what it says it is working on. Its title is left out:
    /// the start carries it, and the daemon keeps it from there.
    /// `stops_job` is whether the kind running it stops one of its jobs,
    /// which is how a person stops the subagent.
    pub(crate) fn snapshot(
        &self,
        sub: &mut Subagent<'_, ClaudeAsk>,
        jobs: Vec<BackgroundJob>,
        stops_job: bool,
    ) {
        // What its row counts as running in the background leaves out its
        // own job, which its chat stops and which is the subagent itself.
        let count = jobs
            .iter()
            .filter(|job| job.kind != wire::BackgroundKind::Subagent as i32)
            .count() as u32;
        let asks = sub.asks().open_asks().to_vec();
        // What it asks of the person, for its row to say, as a Codex
        // child's and every agent's snapshot carries.
        let notice = asks
            .first()
            .map(|head| Box::new(crate::notice::claude_ask(head, asks.len() as u32 - 1, "")));
        let body = ClaudeSnapshot {
            asks,
            ..unknown::claude()
        }
        .encode_to_vec();
        let settings = wire::AgentSettings {
            model: self.model.clone(),
            ..Default::default()
        };
        sub.snapshot(wire::Snapshot {
            body,
            status: Some(Box::new(wire::AgentStatus {
                phase: sub.phase() as i32,
                working_on: self.working_on.clone(),
                background_jobs: count,
                settings: (!settings.is_none()).then_some(settings),
                ..Default::default()
            })),
            notice,
            model_name: self.model.as_deref().map(wire::agents::model_name),
            jobs: Some(wire::BackgroundJobs { known: true, jobs }),
            capabilities: Some(Box::new(crate::shared::subagent_capabilities(stops_job))),
            ..Default::default()
        });
    }
}

/// Writes the own item of an ask that is not a call's (a tool server's
/// form or link), open or closed, into whichever part `item` lands in.
pub(crate) fn ask_draft(
    ask: &ClaudeAsk,
    opened_at_ms: Option<i64>,
    closed: Option<AskClosed>,
) -> Option<ItemDraft> {
    let asked = match &ask.body {
        Some(wire::claude_ask::Body::Form(form)) => wire::ask_item::Ask::Form(form.clone()),
        Some(wire::claude_ask::Body::Link(link)) => wire::ask_item::Ask::Link(link.clone()),
        Some(wire::claude_ask::Body::Question(question)) => {
            wire::ask_item::Ask::Question(question.clone())
        }
        _ => return None,
    };
    let item = ask_item::opened(asked);
    let item = match closed {
        Some(closed) => ask_item::close(item, closed),
        None => item,
    };
    Some(ItemDraft {
        key: ask.item_key.clone(),
        body: item_body(claude_item::Kind::Ask(item)),
        at_ms: opened_at_ms,
        complete: true,
        ..Default::default()
    })
}

/// How a Claude task's final status ends a subagent's run: the cause its
/// row takes, and its turn's outcome.
pub(crate) fn run_end(status: &str, summary: &str) -> RunEnd {
    use wire::{ExitCause, TurnOutcome};
    let (cause, outcome, detail) = match status {
        "completed" => (ExitCause::Finished, TurnOutcome::Completed, None),
        "failed" => (
            ExitCause::ProviderExited,
            TurnOutcome::Failed,
            Some(if summary.is_empty() {
                "failed".to_owned()
            } else {
                format!("failed: {summary}")
            }),
        ),
        _ => (ExitCause::Stopped, TurnOutcome::Stopped, None),
    };
    RunEnd {
        end: wire::IncarnationEnd {
            cause: cause as i32,
            detail,
            ..Default::default()
        },
        outcome,
    }
}

/// How the call row that started a subagent ends with the subagent.
pub(crate) fn call_state(status: &str) -> ToolState {
    match status {
        "completed" => ToolState::Succeeded,
        "failed" => ToolState::Failed,
        _ => ToolState::Cancelled,
    }
}

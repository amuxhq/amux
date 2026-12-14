//! The history of a chat from outside amux that this agent continues as a
//! copy, read back from Codex and drawn before the agent takes anything new.
//!
//! The copy is made without its turns, since one answer holding all of them
//! can outgrow a line. Once it is made the interpreter asks how each turn
//! began and ended (`thread/turns/list`), then for the items of all of them
//! in small pages (`thread/items/list`), oldest first. An item in a page is
//! the one the live notifications carried, so it is drawn by the same rules,
//! finished, inside a record of its turn.
//!
//! Until the last page is drawn the agent is still starting, so a prompt
//! sent meanwhile waits and lands below the history. Nothing in it is
//! tracked: a subagent it started or a command it left running is a row and
//! no more, as neither runs under this agent.

use std::collections::BTreeMap;

use codex_protocol::ClientRequest;
use codex_protocol::client::{
    SortDirection, ThreadItemsListParams, ThreadTurnsListParams, TurnItemsView,
};
use codex_protocol::items::{MessagePhase, SubAgentActivityKind, ThreadItem, UserInput};
use codex_protocol::server::{ThreadItemEntry, ThreadItemsListResponse, ThreadTurnsListResponse};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use wire::{ApiError, TurnOutcome, codex_item};

use super::facts::{error_kind, error_message};
use super::opening::Opening;
use super::{Request, State, Streamed, item_body};
use crate::{Emit, ItemDraft};

/// How many turns a page asks for: each is a few hundred bytes without its
/// items.
const TURNS_PAGE: u32 = 200;
/// How many items a page asks for. One item can be tens of megabytes (a
/// patch that rewrote generated files), and amux reads no line from a
/// provider beyond 128 MB, nor writes a journal frame beyond 64 MB.
const ITEMS_PAGE: u32 = 20;

/// Reading the history: what the pages so far said.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct History {
    /// Each turn's beginning and end, by Codex's id for it.
    turns: BTreeMap<String, PastTurn>,
    /// The turn whose items are being drawn.
    turn: Option<String>,
    /// A compaction its turn began with, until what follows it is here:
    /// Codex makes room before it takes the prompt, and the prompt opens
    /// the turn.
    compacted: Option<ThreadItemEntry>,
    /// When the newest thing drawn happened: Codex kept no item's times
    /// until lately, and an item without any takes its neighbour's.
    at_ms: i64,
}

/// What Codex says of a past turn as a whole.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct PastTurn {
    started_at_ms: Option<i64>,
    ended_at_ms: Option<i64>,
    duration_ms: Option<u64>,
    outcome: i32,
    /// The kind and words of the error it failed with.
    error: Option<(String, String)>,
}

impl PastTurn {
    fn of(turn: &codex_protocol::Turn) -> Self {
        let ms = |seconds: Option<i64>| seconds.map(|seconds| seconds.saturating_mul(1000));
        Self {
            started_at_ms: ms(turn.started_at),
            ended_at_ms: ms(turn.completed_at),
            duration_ms: turn.duration_ms.and_then(|ms| u64::try_from(ms).ok()),
            outcome: super::facts::turn_outcome(&turn.status) as i32,
            error: turn
                .error
                .as_ref()
                .map(|error| (error_kind(error), error_message(error))),
        }
    }
}

impl State {
    /// The history being read, while it is.
    fn history(&mut self) -> Option<&mut History> {
        match &mut self.opening {
            Opening::Reading(history) => Some(history),
            _ => None,
        }
    }

    /// Whether what is drawn now is the chat's history.
    pub(super) fn in_history(&self) -> bool {
        matches!(self.opening, Opening::Reading(_))
    }

    /// The copy is made: asks for its history.
    pub(super) fn read_history(&mut self, emit: &mut Emit) {
        self.opening = Opening::Reading(Box::default());
        self.ask_turns(emit, None);
    }

    fn ask_turns(&mut self, emit: &mut Emit, cursor: Option<String>) {
        let params = ThreadTurnsListParams {
            thread_id: self.thread(),
            cursor,
            limit: Some(TURNS_PAGE),
            sort_direction: Some(SortDirection::Ascending),
            items_view: Some(TurnItemsView::NotLoaded),
            ..Default::default()
        };
        self.request(
            emit,
            ClientRequest::ThreadTurnsList(params),
            Request::PastTurns,
        );
    }

    fn ask_items(&mut self, emit: &mut Emit, cursor: Option<String>) {
        let params = ThreadItemsListParams {
            thread_id: self.thread(),
            cursor,
            limit: Some(ITEMS_PAGE),
            ..Default::default()
        };
        self.request(
            emit,
            ClientRequest::ThreadItemsList(params),
            Request::PastItems,
        );
    }

    /// A page of the turns, None when Codex refused it.
    pub(super) fn past_turns(&mut self, emit: &mut Emit, page: Option<&Value>) {
        let Some(history) = self.history() else {
            return;
        };
        let Some(page) =
            page.and_then(|page| codex_protocol::result::<ThreadTurnsListResponse>(page).ok())
        else {
            return self.history_over(emit, false);
        };
        history.turns.extend(
            page.data
                .iter()
                .map(|turn| (turn.id.clone(), PastTurn::of(turn))),
        );
        match page.next_cursor {
            Some(cursor) => self.ask_turns(emit, Some(cursor)),
            None => self.ask_items(emit, None),
        }
    }

    /// A page of the items, None when Codex refused it.
    pub(super) fn past_items(&mut self, emit: &mut Emit, page: Option<&Value>) {
        if !self.in_history() {
            return;
        }
        let Some(page) =
            page.and_then(|page| codex_protocol::result::<ThreadItemsListResponse>(page).ok())
        else {
            return self.history_over(emit, false);
        };
        for entry in &page.data {
            self.past_entry(emit, entry);
        }
        match page.next_cursor {
            Some(cursor) => self.ask_items(emit, Some(cursor)),
            None => self.history_over(emit, true),
        }
    }

    /// The history is drawn, or as much of it as Codex gave: the agent
    /// starts as any copy does.
    fn history_over(&mut self, emit: &mut Emit, whole: bool) {
        self.past_turn_over(emit);
        if !whole {
            self.history_cut(emit);
        }
        self.thread_ready(emit, wire::BoundaryKind::Forked);
        self.name_thread(emit);
        self.list_offers(emit);
    }

    fn history_cut(&mut self, emit: &mut Emit) {
        self.warning(
            emit,
            "missingHistory",
            "Codex could not load all of this chat's earlier messages. It still remembers them."
                .to_owned(),
        );
    }

    /// Codex ended while its history was still being read: what was drawn
    /// stands, and the turn it broke off in is over.
    pub(super) fn history_lost(&mut self, emit: &mut Emit) {
        if self.in_history() {
            self.past_turn_over(emit);
            self.history_cut(emit);
            self.opening = Opening::Done;
        }
    }

    fn past_entry(&mut self, emit: &mut Emit, entry: &ThreadItemEntry) {
        let Some(history) = self.history() else {
            return;
        };
        if history.turn.as_ref() != Some(&entry.turn_id) {
            self.past_turn_over(emit);
            self.past_turn(entry);
            if let (ThreadItem::ContextCompaction(_), Some(history)) = (&entry.item, self.history())
            {
                history.compacted = Some(entry.clone());
                return;
            }
        }
        if matches!(entry.item, ThreadItem::UserMessage(_)) {
            self.draw_past(emit, entry);
            self.past_compaction(emit);
        } else {
            self.past_compaction(emit);
            self.draw_past(emit, entry);
        }
    }

    fn past_compaction(&mut self, emit: &mut Emit) {
        let held = self.history().and_then(|history| history.compacted.take());
        if let Some(entry) = held {
            self.draw_past(emit, &entry);
        }
    }

    fn draw_past(&mut self, emit: &mut Emit, entry: &ThreadItemEntry) {
        let Some(history) = self.history() else {
            return;
        };
        let at_ms = entry.started_at_ms.unwrap_or(history.at_ms);
        let ended_at_ms = entry.completed_at_ms.unwrap_or_else(|| {
            let ran = match &entry.item {
                ThreadItem::CommandExecution(command) => command.duration_ms,
                ThreadItem::McpToolCall(call) => call.duration_ms,
                _ => None,
            };
            at_ms.saturating_add(ran.unwrap_or_default())
        });
        history.at_ms = history.at_ms.max(ended_at_ms);
        self.past_item(emit, &entry.turn_id, &entry.item, at_ms, ended_at_ms);
    }

    fn past_turn(&mut self, first: &ThreadItemEntry) {
        let Some(history) = self.history() else {
            return;
        };
        let started_at_ms = history
            .turns
            .get(&first.turn_id)
            .and_then(|turn| turn.started_at_ms)
            .or(first.started_at_ms)
            .unwrap_or(history.at_ms);
        history.turn = Some(first.turn_id.clone());
        history.at_ms = started_at_ms;
        self.shared.past_turn_begins(started_at_ms);
    }

    fn past_turn_over(&mut self, emit: &mut Emit) {
        self.past_compaction(emit);
        let Some(history) = self.history() else {
            return;
        };
        let Some(id) = history.turn.take() else {
            return;
        };
        let turn = history.turns.get(&id).cloned().unwrap_or_default();
        let at_ms = turn.ended_at_ms.unwrap_or(history.at_ms);
        history.at_ms = at_ms;
        // One copied while it ran is interrupted in the copy.
        let outcome = match TurnOutcome::try_from(turn.outcome) {
            Ok(TurnOutcome::Unspecified) | Err(_) => TurnOutcome::Interrupted,
            Ok(outcome) => outcome,
        };
        if let Some((error_kind, message)) = turn.error.clone() {
            self.emit_item(
                emit,
                ItemDraft {
                    key: format!("error:{id}"),
                    body: item_body(codex_item::Kind::Error(ApiError {
                        error_kind,
                        message,
                        ..Default::default()
                    })),
                    at_ms: Some(at_ms),
                    complete: true,
                    ..Default::default()
                },
            );
        }
        if let Some(duration_ms) = turn.duration_ms {
            self.shared.turn_measured(duration_ms);
        }
        let detail = turn
            .error
            .map(|(_, message)| message)
            .filter(|_| outcome == TurnOutcome::Failed);
        self.shared.past_turn_ends(at_ms, outcome, detail);
    }

    /// One finished item of a past turn, drawn as the live one was.
    fn past_item(
        &mut self,
        emit: &mut Emit,
        turn: &str,
        item: &ThreadItem,
        at_ms: i64,
        ended_at_ms: i64,
    ) {
        let key = item.id().to_owned();
        let row = |text: String, kind| ItemDraft {
            key: key.clone(),
            text,
            body: item_body(kind),
            at_ms: Some(at_ms),
            complete: true,
            ..Default::default()
        };
        match item {
            // The turn's prompt is its first item. One further in was sent
            // while it ran.
            ThreadItem::UserMessage(message) => {
                let text = message
                    .content
                    .iter()
                    .filter_map(|part| match part {
                        UserInput::Text(text) => Some(text.text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let (text, attachments) = crate::shared::parse_reply(text);
                let opens = self
                    .shared
                    .turn()
                    .is_some_and(|turn| turn.first().is_none());
                let kind = if opens {
                    codex_item::Kind::Prompt(wire::Prompt::default())
                } else {
                    codex_item::Kind::Steer(wire::Steer {})
                };
                let draft = ItemDraft {
                    from_person: true,
                    attachments,
                    ..row(text, kind)
                };
                self.emit_item(emit, draft);
                if opens {
                    self.shared.opened_by(&key);
                } else {
                    self.shared.steered(&key);
                }
            }
            ThreadItem::Plan(plan) => {
                let kind = codex_item::Kind::Plan(wire::Plan {
                    complete: true,
                    ..Default::default()
                });
                self.emit_item(emit, row(plan.text.clone(), kind));
                self.shared.note_message(&key);
            }
            ThreadItem::AgentMessage(message) => {
                let kind = if message.phase == Some(MessagePhase::Commentary) {
                    Streamed::WorkingNote
                } else {
                    Streamed::Message
                };
                self.message_item(emit, &key, &message.text, kind, Some(at_ms), true);
            }
            // Most say nothing, and then only their time is drawn, which
            // history does not have.
            ThreadItem::Reasoning(reasoning) => {
                let summary = reasoning.summary.clone().unwrap_or_default();
                let text = reasoning.content.clone().unwrap_or_default().join("\n");
                if !summary.is_empty() || !text.is_empty() {
                    let kind = codex_item::Kind::Reasoning(wire::Reasoning {
                        complete: true,
                        summary,
                    });
                    self.emit_item(emit, row(text, kind));
                }
            }
            ThreadItem::ContextCompaction(_) => {
                let kind = codex_item::Kind::Compaction(wire::Compaction {
                    automatic: true,
                    ..Default::default()
                });
                self.emit_item(emit, row(String::new(), kind));
            }
            ThreadItem::SubAgentActivity(activity)
                if !matches!(
                    activity.kind,
                    SubAgentActivityKind::Started | SubAgentActivityKind::Interacted
                ) => {}
            ThreadItem::CollabAgentToolCall(_) | ThreadItem::SubAgentActivity(_) => {
                self.work_item(emit, &key, item, turn, Some(at_ms), Some(ended_at_ms), true)
            }
            _ => self.item_event(emit, item, turn, Some(at_ms), Some(ended_at_ms), true),
        }
        // Whatever it kept to follow a running item is done with.
        self.works.remove(&key);
        self.sent.remove(&key);
        self.streamed.remove(&key);
    }
}

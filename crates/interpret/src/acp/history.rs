//! The history of a chat from outside amux that this agent continues as a
//! copy, drawn from the agent's own replay of it.
//!
//! ACP shows a conversation only by loading it: `session/load` replays the
//! whole of it as the updates live turns send, and then answers. So once
//! `session/fork` has made the copy, the copy is loaded in the same process
//! and its replay drawn by the rules live updates are. What an agent sends
//! before the fork's own answer is dropped: OpenCode replays the chat there
//! too (`opencode-fork`).
//!
//! ACP says neither where a turn ends nor when anything happened. A turn
//! runs from one message of the person's to the next, and everything is
//! dated to when the chat was last used, where that is known.
//!
//! Until the load is answered the agent is still starting, so a prompt sent
//! meanwhile waits and lands below the history.

use acp_protocol::update::ContentChunk;
use serde::{Deserialize, Serialize};
use wire::{Attachment, acp_item};

use super::opening::Start;
use super::{Opening, State, item_body};
use crate::{Effect, Emit, ItemDraft};

/// Drawing the replay of the copy.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct History {
    /// The person's message being put together, which opens a turn: an
    /// agent may send one in pieces.
    said: Option<Said>,
    /// When the chat was last used.
    at_ms: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Said {
    id: Option<String>,
    text: String,
    #[serde(with = "crate::serde_pb::msgs")]
    attachments: Vec<Attachment>,
}

impl State {
    /// Whether what the agent sends now is the chat's history.
    pub(super) fn in_history(&self) -> bool {
        self.history.is_some()
    }

    /// When what is drawn now happened.
    pub(super) fn clock(&self) -> i64 {
        self.history
            .as_ref()
            .map_or_else(|| self.shared.now_ms(), |history| history.at_ms)
    }

    /// The copy is made: loads it, for its replay.
    pub(super) fn read_history(&mut self, emit: &mut Emit) {
        let at_ms = self
            .open_with
            .last_used_ms
            .unwrap_or_else(|| self.shared.now_ms());
        self.history = Some(History { said: None, at_ms });
        self.ask_to_open(emit, &Opening::Load(self.session()));
    }

    /// An update of the replay came: the agent is at work on its answer,
    /// which a long chat takes a while to reach.
    pub(super) fn history_heard(&mut self) {
        let now_ms = self.shared.now_ms();
        if let Start::Asked { sent_ms, .. } = &mut self.start {
            *sent_ms = now_ms;
        }
    }

    /// A piece of something the person wrote. Where the agent names its
    /// messages, pieces of one share its name. Antigravity names none and
    /// splits a command from its words, which then begin with their space
    /// (`/goal`, ` Build it`); anything else is a message of its own.
    pub(super) fn past_said(&mut self, emit: &mut Emit, chunk: &ContentChunk) {
        let id = chunk.message_id.clone().flatten();
        let (words, presented) = self.block(&chunk.content);
        let continues = self
            .history
            .as_ref()
            .and_then(|history| history.said.as_ref())
            .is_some_and(|said| match &id {
                Some(_) => said.id == id,
                None => words.starts_with(char::is_whitespace) || presented.is_some(),
            });
        if !continues {
            self.past_turn_over(emit);
            self.shared.past_turn_begins(self.clock());
        }
        let Some(history) = &mut self.history else {
            return;
        };
        let said = history.said.get_or_insert_with(|| Said {
            id,
            ..Default::default()
        });
        said.text.push_str(&words);
        if let Some((attachment, write)) = presented {
            emit.effect(write);
            said.text.push(attachments::PLACEHOLDER);
            said.attachments.push(attachment);
        }
    }

    /// The person's message is whole: what follows is the agent's.
    pub(super) fn past_prompt(&mut self, emit: &mut Emit) {
        let said = self
            .history
            .as_mut()
            .and_then(|history| history.said.take());
        let Some(said) = said else {
            return;
        };
        let key = self.local_key("prompt");
        let (text, attachments) = crate::shared::parse_reply_between(&said.text, &said.attachments);
        self.shared.past_chat_titled(&[Some(&text)]);
        self.emit_item(
            emit,
            ItemDraft {
                key: key.clone(),
                text,
                from_person: true,
                attachments,
                body: item_body(acp_item::Kind::Prompt(wire::Prompt::default())),
                complete: true,
                ..Default::default()
            },
        );
        self.shared.opened_by(&key);
    }

    fn past_turn_over(&mut self, emit: &mut Emit) {
        self.past_prompt(emit);
        self.close_stream(emit);
        self.settle_tools(emit);
        self.shared
            .past_turn_ends(self.clock(), wire::TurnOutcome::Completed, None);
    }

    /// The replay is over, or broke off: `cut` says so.
    pub(super) fn history_over(&mut self, emit: &mut Emit, cut: bool) {
        if !self.in_history() {
            return;
        }
        self.past_turn_over(emit);
        self.history = None;
        if cut {
            self.notice(
                emit,
                wire::AcpNoticeKind::Agent,
                wire::AcpNoticeSeverity::Warning,
                format!(
                    "{} could not load all of this chat's earlier messages. It still remembers them.",
                    super::built_in(&self.agent).map_or(self.agent.as_str(), |agent| agent.name)
                ),
                String::new(),
            );
        }
    }
}

/// What the agent presented beside its words: the attachment, and the
/// write of its bytes.
pub(super) type Presented = (Attachment, Effect);

//! A chat a person had outside amux and continues here as a copy: its chat
//! opens with the turns it had there, each a prompt and the answer that
//! ended it. Steps, thinking and tool calls of those turns are not shown:
//! they happened elsewhere, and the copy is what carries them on. An ACP
//! agent's earlier turns stay inside the agent, so its chat opens empty.

use serde::{Deserialize, Serialize};
use wire::{Kind, Prompt, Text, claude_item, codex_item};

use crate::claude::items::item_body as claude_body;
use crate::codex::item_body as codex_body;
use crate::shared::ItemDraft;

/// One earlier turn: what the person wrote and the answer that ended it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastTurn {
    pub prompt: String,
    pub reply: String,
    /// When the person wrote the prompt, where the provider says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<i64>,
}

/// The items a continued chat opens with, in order, each finished and in no
/// turn: no turn record, report or attention comes of them.
pub(crate) fn drafts(kind: Kind, turns: &[PastTurn]) -> Vec<ItemDraft> {
    let prompt = || match kind {
        Kind::Claude => claude_body(claude_item::Kind::Prompt(Prompt::default())),
        _ => codex_body(codex_item::Kind::Prompt(Prompt::default())),
    };
    let reply = || match kind {
        Kind::Claude => claude_body(claude_item::Kind::Message(Text { complete: true })),
        _ => codex_body(codex_item::Kind::Message(Text { complete: true })),
    };
    let mut drafts = Vec::new();
    for (n, turn) in turns.iter().enumerate() {
        if !turn.prompt.trim().is_empty() {
            drafts.push(ItemDraft {
                key: format!("continued:{n}:prompt"),
                text: turn.prompt.clone(),
                at_ms: turn.at_ms,
                from_person: true,
                body: prompt(),
                complete: true,
                ..Default::default()
            });
        }
        if !turn.reply.trim().is_empty() {
            let (text, attachments) = crate::shared::parse_reply(turn.reply.clone());
            drafts.push(ItemDraft {
                key: format!("continued:{n}:reply"),
                text,
                attachments,
                at_ms: turn.at_ms,
                body: reply(),
                complete: true,
                ..Default::default()
            });
        }
    }
    drafts
}

/// The step that gives a chat its earlier turns before any provider runs
/// for it: what a copy waiting for its first message shows until then. The
/// interpreter writes the same items under the same keys once the copy is
/// made, which leaves them where they are.
pub fn history(kind: Kind, turns: &[PastTurn], now_ms: i64) -> wire::Step {
    let items = drafts(kind, turns)
        .into_iter()
        .map(|draft| wire::Item {
            key: draft.key,
            text: draft.text,
            from_person: draft.from_person,
            attachments: draft.attachments,
            kind: kind as i32,
            body: draft.body,
            at_ms: draft.at_ms.unwrap_or(now_ms),
            ..Default::default()
        })
        .collect();
    wire::Step {
        items,
        ..Default::default()
    }
}

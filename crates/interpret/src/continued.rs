//! A chat a person had outside amux and continues here as a copy: its chat
//! opens with a "Continued from" row and the earlier turns under it, each
//! a prompt and the answer that ended it. Steps, thinking and tool calls of
//! those turns are not shown: they happened elsewhere, and the copy is
//! what carries them on.

use serde::{Deserialize, Serialize};

use crate::shared::ItemDraft;

/// What a continued chat shows before its first new turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Continued {
    /// The provider the chat came from, by the name people see.
    pub from: String,
    /// Its earlier turns, oldest first. Empty for a provider whose own
    /// replay of the copy gives them, which the interpreter reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<PastTurn>,
}

/// One earlier turn: what the person wrote and the answer that ended it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastTurn {
    pub prompt: String,
    pub reply: String,
    /// When the person wrote the prompt, where the provider says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_ms: Option<i64>,
}

/// The key of the "Continued from" row.
pub const BOUNDARY_KEY: &str = "continued";

/// The items a continued chat opens with, in order, each finished and in no
/// turn: no turn record, report or attention comes of them. `boundary`,
/// `prompt` and `reply` give the provider's own bodies for each.
pub(crate) fn drafts(
    from: &str,
    turns: &[PastTurn],
    boundary: impl Fn(wire::Boundary) -> Vec<u8>,
    prompt: impl Fn() -> Vec<u8>,
    reply: impl Fn() -> Vec<u8>,
) -> Vec<ItemDraft> {
    let mut drafts = vec![ItemDraft {
        key: BOUNDARY_KEY.to_owned(),
        body: boundary(wire::Boundary {
            kind: wire::BoundaryKind::Continued as i32,
            exit: None,
            continued_from: from.to_owned(),
        }),
        complete: true,
        ..Default::default()
    }];
    for (n, turn) in turns.iter().enumerate() {
        if !turn.prompt.trim().is_empty() {
            drafts.push(ItemDraft {
                key: format!("continued:{n}:prompt"),
                text: turn.prompt.clone(),
                at_ms: turn.at_ms,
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

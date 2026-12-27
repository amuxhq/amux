//! What a fleet row says of an item an agent wrote: its words, or the step
//! it is. The interpreter keeps the newest of the turn on the snapshot's
//! status, since it alone sees every item, whole and in order.

use prost::Message as _;
use wire::agent_status::Line;
use wire::{acp_item, claude_item, codex_item};

use crate::shared::ItemDraft;

/// What the row says of `draft`, an item of the kind numbered `kind` that an
/// agent working in `folder` wrote; None for what it never says: thinking,
/// asks, subagents, and words not whole yet, as a line changing with every
/// word would be a snapshot for each. The test kind writes Claude's bodies
/// under no kind.
pub(crate) fn of(folder: &str, kind: i32, draft: &ItemDraft) -> Option<Line> {
    let words = || {
        draft
            .complete
            .then(|| preview::said_line(&draft.text, &draft.attachments))
            .flatten()
            .map(Line::Said)
    };
    let body = draft.body.as_slice();
    match wire::Kind::try_from(kind) {
        Ok(wire::Kind::Codex) => match wire::CodexItem::decode(body).ok()?.kind? {
            codex_item::Kind::Message(_)
            | codex_item::Kind::WorkingNote(_)
            | codex_item::Kind::Plan(_) => words(),
            // The end of a command left running in the background is no step
            // of the turn it lands in.
            codex_item::Kind::Work(_) if draft.key.starts_with("ended:") => None,
            codex_item::Kind::Work(work) => preview::codex_step(folder, &work).map(Line::Step),
            _ => None,
        },
        Ok(wire::Kind::Acp) => match wire::AcpItem::decode(body).ok()?.kind? {
            acp_item::Kind::Message(_) => words(),
            acp_item::Kind::Tool(tool) => preview::acp_step(folder, &tool).map(Line::Step),
            _ => None,
        },
        _ => match wire::ClaudeItem::decode(body).ok()?.kind? {
            claude_item::Kind::Message(_) | claude_item::Kind::Plan(_) => words(),
            claude_item::Kind::Tool(tool) => preview::claude_step(folder, &tool).map(Line::Step),
            _ => None,
        },
    }
}

//! What opens beside a chat, over its overview: the review of the agent's
//! changes, and its files.

use app_core::Tool;
use app_core::kit::ChatId;
use ratatui::Frame as Paint;
use ratatui::layout::Rect;

use super::{Face, Out, Spot};

pub(super) fn draw(
    face: &mut Face,
    chat: &ChatId,
    tool: &Tool,
    paint: &mut Paint<'_>,
    area: Rect,
    _now_ms: i64,
) -> (Vec<Spot>, Vec<Out>) {
    match tool {
        Tool::Review => super::review::draw(face, chat, paint, area),
        Tool::Files | Tool::Folder(_) | Tool::File(_) => (
            super::files::draw(face, chat, tool, paint, area),
            Vec::new(),
        ),
        // The terminal client opens no terminals or previews of its own:
        // the person's own terminal is where they are.
        _ => (Vec::new(), Vec::new()),
    }
}

//! What opens beside a chat, over its overview: the review of the agent's
//! changes, and its files.

use app_core::Tool;
use app_core::kit::ChatId;
use ratatui::Frame as Paint;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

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
        _ => {
            let theme = face.theme();
            let lines = vec![Line::from(Span::styled("  Files", theme.muted()))];
            paint.render_widget(Paragraph::new(lines), area);
            (Vec::new(), Vec::new())
        }
    }
}

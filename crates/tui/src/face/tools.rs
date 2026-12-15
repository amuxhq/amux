//! What opens beside a chat, over its overview: the review of the agent's
//! changes.

use app_core::Tool;
use app_core::kit::ChatId;
use ratatui::Frame as Paint;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{Face, Spot};

pub(super) fn draw(
    face: &mut Face,
    _chat: &ChatId,
    tool: &Tool,
    paint: &mut Paint<'_>,
    area: Rect,
    _now_ms: i64,
) -> Vec<Spot> {
    let theme = face.theme();
    let words = match tool {
        Tool::Review => "Review",
        _ => "",
    };
    let lines = vec![Line::from(Span::styled(format!("│ {words}"), theme.muted()))];
    paint.render_widget(Paragraph::new(lines), area);
    Vec::new()
}

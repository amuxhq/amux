//! What opens beside a chat, over its overview: the review of the agent's
//! changes, and its files.

use app_core::Tool;
use app_core::kit::ChatId;
use app_term::Go;
use ratatui::Frame as Paint;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{Face, Out, Spot};
use crate::text;

pub(super) fn draw(
    face: &mut Face,
    chat: &ChatId,
    tool: &Tool,
    paint: &mut Paint<'_>,
    area: Rect,
    _now_ms: i64,
) -> (Vec<Spot>, Vec<Out>) {
    let (mut spots, outs) = drawn(face, chat, tool, paint, area);
    spots.extend(controls(face, paint, area));
    (spots, outs)
}

/// The columns the size and close keys take at the right of a tool's
/// title, with a gap before them.
pub(super) const CONTROLS: usize = 19;

/// Its size and close, at the right end of its title: the keys that do
/// each, and a click on either does it too.
fn controls(face: &Face, paint: &mut Paint<'_>, area: Rect) -> Vec<Spot> {
    let theme = face.theme();
    let full = matches!(&face.screen.frame.at, app_term::At::Chat(at) if at.tool.as_ref().is_some_and(|tool| tool.full));
    let size = if full { "beside" } else { "full" };
    let parts = [("f ", size, Go::ToolSize), ("  esc ", "✕", Go::CloseTool)];
    let wide: usize = parts
        .iter()
        .map(|(key, mark, _)| text::str_width(key) + text::str_width(mark))
        .sum();
    let width = usize::from(area.width);
    if width < wide + 24 || area.height == 0 {
        return Vec::new();
    }
    let at = area.x + (width - wide - super::review::RIGHT_MARGIN) as u16;
    let mut line = Line::default();
    let mut spots = Vec::new();
    let mut x = at;
    for (key, mark, go) in parts {
        line.spans.push(Span::styled(key, theme.muted()));
        line.spans.push(Span::styled(mark, theme.faint()));
        let columns = (text::str_width(key) + text::str_width(mark)) as u16;
        spots.push(Spot {
            area: Rect::new(x, area.y, columns, 1),
            click: Face::go(go),
        });
        x += columns;
    }
    paint.render_widget(Paragraph::new(line), Rect::new(at, area.y, wide as u16, 1));
    spots
}

fn drawn(
    face: &mut Face,
    chat: &ChatId,
    tool: &Tool,
    paint: &mut Paint<'_>,
    area: Rect,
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

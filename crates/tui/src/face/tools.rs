//! What opens beside a chat, over its overview: the review of the agent's
//! changes, and its files.

use app_core::files::FilesOf;
use app_core::kit::ChatId;
use app_core::{GroupState, Tool};
use app_term::Go;
use ratatui::Frame as Paint;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::doc::{Doc, MARGIN};
use super::{Face, Out, Spot};
use crate::chat::words::quiet_activity;
use crate::text;

pub(super) fn draw(
    face: &mut Face,
    chat: &ChatId,
    tool: &Tool,
    paint: &mut Paint<'_>,
    area: Rect,
    now_ms: i64,
) -> (Vec<Spot>, Vec<Out>) {
    let (mut spots, outs) = match waits(face, chat, tool, area, now_ms) {
        Some(doc) => (doc.paint(paint, area, 0), Vec::new()),
        None => drawn(face, chat, tool, paint, area),
    };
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

/// What stands in place of a tool that has nothing to show before its sandbox
/// is up.
fn waits(face: &Face, chat: &ChatId, tool: &Tool, area: Rect, now_ms: i64) -> Option<Doc> {
    let files = face.screen.files.get(&FilesOf::Agent(chat.clone()));
    let wait = face.screen.chats.get(chat)?.instead_of(tool, files)?;
    let mut doc = Doc::new(usize::from(area.width), face.theme());
    let named = match tool {
        Tool::Review => "Review",
        _ => "Files",
    };
    doc.blank().para(named, MARGIN, face.theme().text());
    if let Some(starting) = &wait.starting {
        let line = quiet_activity(
            starting,
            &GroupState::default(),
            now_ms,
            doc.width,
            doc.theme,
        );
        doc.blank().lines.push(line);
    }
    if let Some(notice) = &wait.notice {
        super::sandboxes::notice(doc.blank(), notice, MARGIN);
    }
    Some(doc)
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

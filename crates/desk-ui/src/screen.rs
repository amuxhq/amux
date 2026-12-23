use std::time::Duration;

use app_desk::{DeskScreen, Rail};
use gui::el::{Align, El, column, nothing, row};
use gui::geom::{Size, size};
use gui::window::Around;

use crate::chat::chat;
use crate::does::Do;
use crate::feed::began;
use crate::open_chat;
use crate::pictures::Pictures;
use crate::theme::*;
use crate::title::title_row;

/// The main window at a moment, in milliseconds since 1970.
pub fn screen(desk: &DeskScreen, around: &Around, now_ms: i64, pictures: &Pictures) -> El<Do> {
    let agents = desk.frame.rail == Rail::Agents;
    column([
        title_row(desk, around),
        row([
            column([]).width(RAIL_WIDTH),
            row([
                match agents && desk.frame.menu.sidebar_shown {
                    true => row([
                        column([]).grow().fill(SIDEBAR),
                        column([]).width(1.0).fill(LINE),
                    ])
                    .cross(Align::Stretch)
                    .width(SIDEBAR_WIDTH + 1.0),
                    false => nothing(),
                },
                match agents {
                    true => chat(desk, now_ms, pictures),
                    false => nothing(),
                },
            ])
            .cross(Align::Stretch)
            .grow()
            .fill(CONTENT)
            .border(1.0, EDGE)
            .round(CARD_CORNER)
            .clip(),
        ])
        .cross(Align::Stretch)
        .grow_down()
        .pads([0.0, GAP, GAP, 0.0]),
    ])
}

/// The least size the window works at: the rail, a chat that can be read, and
/// the tools at their narrowest while they are open.
pub fn least(desk: &DeskScreen) -> Size {
    let open = desk.frame.tools.as_ref().is_some_and(|tools| tools.open);
    let tools = if open { TOOLS_LEAST + 1.0 } else { 0.0 };
    size(RAIL_WIDTH + CHAT_LEAST + tools + GAP, 560.0)
}

/// The settings, in a window of their own.
pub fn settings(_: &DeskScreen) -> El<Do> {
    // The window is there before its screen is.
    column([]).fill(CONTENT)
}

/// How much longer the screen reads as it does if nothing happens: until a
/// clock on it moves on.
pub fn stands_for(desk: &DeskScreen, now_ms: i64) -> Option<Duration> {
    let (_, chat) = open_chat(desk)?;
    chat.feed.live.as_ref().filter(|live| live.timed)?;
    let since = began(chat.feed.activity.as_ref()?);
    let over = (now_ms - since).rem_euclid(1000);
    Some(Duration::from_millis(1000 - over as u64))
}

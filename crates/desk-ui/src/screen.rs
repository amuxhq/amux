use std::time::Duration;

use app_core::kit::ChatId;
use app_core::{ActivityNotice, ChatPane, Row};
use app_desk::{DeskScreen, Rail};
use gui::el::{Align, El, column, nothing, part, row, scroll};
use gui::geom::{Size, size};
use gui::window::Around;

use crate::composer::composer;
use crate::does::Do;
use crate::open_chat;
use crate::step::{Step, step_row};
use crate::theme::*;
use crate::title::title_row;
use crate::words::duration;

/// The main window at a moment, in milliseconds since 1970.
pub fn screen(desk: &DeskScreen, around: &Around, now_ms: i64) -> El<Do> {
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
                    true => chat(desk, now_ms),
                    false => nothing(),
                },
                match desk.frame.tools.as_ref().is_some_and(|tools| tools.open) {
                    true => {
                        let left = around.width as f32 / around.scale - RAIL_WIDTH - GAP;
                        crate::tools::panel(desk, (left / 2.0).max(TOOLS_LEAST), now_ms).stiff()
                    }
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
        crate::tools::over(desk),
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

/// When what the agent does now began.
fn began(activity: &ActivityNotice) -> i64 {
    match activity {
        ActivityNotice::Working { since_ms }
        | ActivityNotice::Thinking { since_ms }
        | ActivityNotice::Running { since_ms, .. }
        | ActivityNotice::SubagentsWorking { since_ms, .. }
        | ActivityNotice::SubagentsWaiting { since_ms, .. }
        | ActivityNotice::BackgroundJobs { since_ms, .. }
        | ActivityNotice::Compacting { since_ms }
        | ActivityNotice::SafetyCheck { since_ms }
        | ActivityNotice::Retrying { since_ms, .. } => *since_ms,
    }
}

fn chat(desk: &DeskScreen, now_ms: i64) -> El<Do> {
    let Some((id, chat)) = open_chat(desk) else {
        return nothing();
    };
    let steps = steps(id, chat, now_ms).map(|step| {
        let row = step.row.clone();
        part(step, step_row).id(&row.id)
    });
    column([
        scroll(
            ("chat", id),
            column(steps)
                .pads([16.0, GUTTER, 0.0, GUTTER])
                .grow()
                .most_width(READING_WIDTH + 2.0 * GUTTER)
                .side(Align::Middle),
        ),
        column([composer(id, chat, desk.pages.keys.as_ref())])
            .pads([0.0, GUTTER, 18.0, GUTTER])
            .grow()
            .most_width(READING_WIDTH + 2.0 * GUTTER)
            .side(Align::Middle),
    ])
    .grow()
}

fn steps(id: &ChatId, chat: &ChatPane, now_ms: i64) -> impl Iterator<Item = Step> {
    chat.rows.iter().enumerate().map(move |(at, row)| {
        let run = |row: &Row| row.run.as_ref().map(|run| run.last.clone());
        let next = chat.rows.get(at + 1);
        let live = chat.feed.live.as_ref().filter(|live| live.row == row.id);
        let live = live.map(|live| {
            let began = chat
                .feed
                .activity
                .as_ref()
                .filter(|_| live.timed)
                .map(began);
            // Whole seconds that have passed, so it starts from nothing.
            began.map(|began| duration((now_ms - began) / 1000 * 1000))
        });
        Step {
            chat: id.clone(),
            row: row.clone(),
            open: chat.feed.expanded.contains(&row.id),
            live,
            goes_on: row.run.is_some() && next.is_some_and(|next| run(next) == run(row)),
        }
    })
}

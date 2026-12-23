use std::time::Duration;

use app_core::kit::{ChatId, Shared};
use app_core::{ActivityNotice, ChatPane, Row};
use app_desk::{DeskScreen, Rail};
use gui::el::{Align, El, Opens, column, layers, nothing, row};
use gui::geom::{Size, size};
use gui::list::{Go, RowId, To, list_of};
use gui::window::Around;
use jiff::Zoned;

use crate::agent_row::AGES;
use crate::columns::{Columns, GRAB, Widths};
use crate::composer::composer;
use crate::controls::SLIDE;
use crate::devices::{device_middle, devices};
use crate::does::Do;
use crate::open_chat;
use crate::over::{not_made, over};
use crate::rail::rail;
use crate::sidebar::agents;
use crate::step::{Step, step_row};
use crate::theme::*;
use crate::title::title_row;
use crate::usage::{accounts, usage_middle};
use crate::words::duration;

/// The main window at a moment where the person is, with its columns as wide
/// as they made them.
pub fn screen(desk: &DeskScreen, around: &Around, widths: Widths, now: &Zoned) -> El<Do> {
    let now_ms = now.timestamp().as_millisecond();
    let columns = Columns::of(desk, around, widths);
    let window = around.width as f32 / around.scale;
    let tall = around.height as f32 / around.scale - TITLE_ROW - GAP;
    let list = match desk.frame.rail {
        Rail::Agents => agents(desk, tall, around.command, now_ms),
        Rail::Devices => devices(desk, around.command, now),
        Rail::Usage => accounts(desk),
    };
    let sidebar = match columns.sidebar > 0.0 {
        true => row([
            column([list.grow_down()]).grow().fill(SIDEBAR),
            column([]).width(1.0).fill(LINE),
        ])
        .cross(Align::Stretch)
        .width(columns.sidebar)
        .clip()
        .comes_and_goes(SLIDE),
        false => nothing(),
    };
    let middle = match (desk.frame.rail, columns.wide) {
        // It is behind the tools, which have all the room.
        (_, true) => nothing(),
        (Rail::Usage, _) => usage_middle(desk, now),
        (Rail::Devices, _) => device_middle(desk, around.command, now),
        (Rail::Agents, false) => layers([chat(desk, now_ms).least(CHAT_LEAST, 0.0)])
            .grow()
            .clip()
            .comes_and_goes(SLIDE),
    };
    let tools = match columns.tools > 0.0 {
        true => row([
            column([]).width(1.0).fill(LINE),
            crate::tools::panel(desk, columns.tools - 1.0, now_ms).stiff(),
        ])
        .cross(Align::Stretch)
        .width(columns.tools)
        .clip()
        .slides(SLIDE, columns.wide)
        .comes_and_goes(SLIDE),
        false => nothing(),
    };
    // Another chat comes with its own tools, open or not, all at once: only
    // opening and shutting them slides.
    let beside = row([middle, tools])
        .cross(Align::Stretch)
        .grow()
        .id(("chat", &desk.frame.chat));
    let edge = |x: f32, name: &str, to: Box<dyn Fn(f32) -> Widths>| {
        let grip = column([])
            .width(1.0 + 2.0 * GRAB)
            .name(name)
            .drags(move |corner| Do::Widths(to(corner.x)));
        row([column([]).width(x - GRAB), grip]).cross(Align::Stretch)
    };
    let sidebar_edge = match columns.sidebar > 0.0 {
        true => edge(
            columns.sidebar - 1.0,
            "Edge of the sidebar",
            Box::new(move |x| widths.sidebar_to(x)),
        ),
        false => nothing(),
    };
    let tools_edge = match columns.tools > 0.0 && !columns.wide {
        true => edge(
            window - RAIL_WIDTH - GAP - columns.tools,
            "Edge of the tools",
            Box::new(move |x| widths.tools_to(x, window)),
        ),
        false => nothing(),
    };
    let workspace = layers([
        row([sidebar, beside]).cross(Align::Stretch),
        sidebar_edge,
        tools_edge,
    ])
    .grow()
    .fill(CONTENT)
    .border(1.0, EDGE)
    .round(CARD_CORNER)
    .clip();
    let whole = layers([
        column([
            title_row(desk, around, &columns),
            row([rail(desk, around.command), workspace])
                .cross(Align::Stretch)
                .grow_down()
                .pads([0.0, GAP, GAP, 0.0]),
        ]),
        crate::tools::over(desk),
        layers([not_made(desk)]).pad(16.0),
    ]);
    match over(desk, around.command) {
        Some((away, sheet)) => whole.opens(Opens::Middle, away, sheet),
        None => whole,
    }
}

/// What the app tells the core of a window like this one.
pub fn news(desk: &DeskScreen, around: &Around, widths: Widths) -> Option<Do> {
    Columns::of(desk, around, widths).news(desk)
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
/// clock on it moves on, or among the devices the day may have.
pub fn stands_for(desk: &DeskScreen, now_ms: i64) -> Option<Duration> {
    let until = |every: i64| Duration::from_millis((every - now_ms.rem_euclid(every)) as u64);
    let ages = desk.frame.menu.sidebar_shown.then(|| until(AGES));
    // Days among the devices, and times of day among the limits.
    let days = (desk.frame.rail != Rail::Agents).then(|| until(60_000));
    let ages = ages.into_iter().chain(days);
    ages.chain(chat_stands_for(desk, now_ms)).min()
}

fn chat_stands_for(desk: &DeskScreen, now_ms: i64) -> Option<Duration> {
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
    let newest = Go {
        number: chat.feed.to_newest,
        to: To::End,
    };
    let feed = list_of(
        ("chat", id),
        chat.rows.clone(),
        |row| RowId::of(&row.id),
        step(id, chat, now_ms),
        |step| reading_width(step_row(step)),
    );
    column([
        feed.follows()
            .pages()
            .go(Some(newest))
            .el()
            .pads([16.0, 0.0, 16.0, 0.0]),
        reading_width(composer(id, chat, desk.pages.keys.as_ref()))
            .pads([0.0, GUTTER, 18.0, GUTTER]),
    ])
    .grow()
}

/// As wide as a chat is read at, in the middle of what is wider.
fn reading_width(what: El<Do>) -> El<Do> {
    column([what])
        .pad_xy(GUTTER, 0.0)
        .grow()
        .most_width(READING_WIDTH + 2.0 * GUTTER)
        .side(Align::Middle)
}

/// What the row at a place shows, which is more than the row's own value.
fn step(
    id: &ChatId,
    chat: &ChatPane,
    now_ms: i64,
) -> impl Fn(&[Shared<Row>], usize) -> Step + 'static {
    let (id, expanded) = (id.clone(), chat.feed.expanded.clone());
    // Whole seconds that have passed, so it starts from nothing.
    let since = |activity| duration((now_ms - began(activity)) / 1000 * 1000);
    let live = chat.feed.live.as_ref().map(|live| {
        let activity = chat.feed.activity.as_ref().filter(|_| live.timed);
        (live.row.clone(), activity.map(since))
    });
    move |rows, at| {
        let row = &rows[at];
        let run = |row: &Row| row.run.as_ref().map(|run| run.last.clone());
        let next = rows.get(at + 1);
        let live = live.as_ref().filter(|(live, _)| *live == row.id);
        Step {
            chat: id.clone(),
            row: row.clone(),
            open: expanded.contains(&row.id),
            live: live.map(|(_, since)| since.clone()),
            goes_on: row.run.is_some() && next.is_some_and(|next| run(next) == run(row)),
        }
    }
}

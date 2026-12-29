use std::sync::Arc;
use std::time::Duration;

use app_desk::{DeskScreen, Rail, Window};
use gui::el::{Align, El, Opens, column, layers, nothing, row};
use gui::geom::{Size, size};
use gui::paint::Pixels;
use gui::window::Around;

use crate::agent_row::AGES;
use crate::chat::chat;
use crate::columns::{Columns, GRAB, Widths};
use crate::controls::SLIDE;
use crate::devices::{Nearby, device_middle, devices};
use crate::does::Do;
use crate::drawn::Drawn;
use crate::open_chat;
use crate::over::{not_made, over, typed};
use crate::rail::rail;
use crate::sandboxes::sandboxes_middle;
use crate::secrets::secrets_middle;
use crate::settings::settings;
use crate::setup::setup;
use crate::shortcuts::shortcuts;
use crate::sidebar::agents;
use crate::theme::*;
use crate::title::{OpensIn, title_row};
use crate::tools::Pages;
use crate::usage::{accounts, usage_middle};
use crate::words::{Now, chat as says};

/// How much of the workspace a list standing over its page takes.
const ABOVE: f32 = 0.42;

/// What the app gives the screens beside what the core shows.
#[derive(Clone, Copy)]
pub struct FromApp<'a> {
    pub around: &'a Around,
    pub widths: Widths,
    pub now: &'a Now,
    /// What was made of files and pictures.
    pub drawn: &'a Drawn,
    /// The web pages open in it, as they stand.
    pub pages: &'a Pages,
    pub opens: &'a OpensIn,
    /// What was on screen as they asked to report a problem, while they write
    /// of it.
    pub frozen: Option<&'a Arc<Pixels>>,
    pub nearby: Nearby,
    /// The shortcuts are listed over it.
    pub shortcuts: bool,
}

/// A window at a moment where the person is, with its columns as wide as they
/// made them.
pub fn screen(desk: &DeskScreen, which: Window, app: &FromApp) -> El<Do> {
    if which == Window::Settings {
        return settings(desk, app);
    }
    let whole = match setup(desk, app.around.command, app.nearby) {
        Some(setting_up) => setting_up,
        None => workspace(desk, app),
    };
    match over(desk, app).or_else(|| shortcuts(desk, app)) {
        Some((away, sheet)) => whole.opens(Opens::Middle, away, sheet),
        None => whole,
    }
}

/// The columns under the title row, and what floats in them.
fn workspace(desk: &DeskScreen, app: &FromApp) -> El<Do> {
    let FromApp {
        around,
        widths,
        now,
        drawn,
        ..
    } = *app;
    let columns = Columns::of(desk, around, widths);
    let window = around.width as f32 / around.scale;
    let tall = around.height as f32 / around.scale - TITLE_ROW - GAP;
    let list = match desk.frame.rail {
        Rail::Agents => agents(desk, tall, app.opens, now),
        Rail::Devices => devices(desk, around.command, app.nearby, now),
        Rail::Usage => accounts(desk),
        Rail::Sandboxes | Rail::Secrets => nothing(),
    };
    let (sidebar, above) = match (columns.sidebar > 0.0, columns.stacked) {
        (true, _) => {
            let beside = row([
                column([list.grow_down()]).grow().fill(SIDEBAR),
                match columns.alone {
                    true => nothing(),
                    false => column([]).width(1.0).fill(LINE),
                },
            ])
            .cross(Align::Stretch)
            .width(columns.sidebar)
            .clip()
            .comes_and_goes(SLIDE);
            (beside, nothing())
        }
        (false, true) => {
            let above = column([
                column([list.grow_down()]).grow_down().fill(SIDEBAR),
                column([]).height(1.0).fill(LINE),
            ])
            .height(tall * ABOVE)
            .clip();
            (nothing(), above)
        }
        (false, false) => (nothing(), nothing()),
    };
    let middle = match (desk.frame.rail, columns.wide || columns.alone) {
        // It is behind the tools or the list, which has all the room.
        (_, true) => nothing(),
        (Rail::Usage, _) => usage_middle(desk, now),
        (Rail::Sandboxes, _) => sandboxes_middle(desk, now),
        (Rail::Secrets, _) => secrets_middle(desk),
        (Rail::Devices, _) => {
            let room = size(window - RAIL_WIDTH - GAP - columns.sidebar, tall);
            match crate::tools::of_device(desk, drawn, room, around.command) {
                Some(files) => files.grow(),
                None => device_middle(desk, around.command, now),
            }
        }
        (Rail::Agents, false) => layers([chat(desk, app).least(CHAT_LEAST, 0.0)])
            .grow()
            .clip()
            .comes_and_goes(SLIDE),
    };
    let tools = match columns.tools > 0.0 {
        true => row([
            // Where they cover the chat the sidebar's own line is there.
            match columns.wide && columns.sidebar > 0.0 {
                true => column([]).width(1.0),
                false => column([]).width(1.0).fill(LINE),
            },
            crate::tools::panel(desk, app, columns.tools - 1.0).stiff(),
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
    let sidebar_edge = match columns.sidebar > 0.0 && !columns.alone {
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
        column([
            above,
            row([sidebar, beside]).cross(Align::Stretch).grow_down(),
        ]),
        sidebar_edge,
        tools_edge,
    ])
    .grow()
    .fill(CONTENT)
    .border(1.0, EDGE)
    .round(CARD_CORNER)
    .clip();
    layers([
        column([
            title_row(desk, app, around, &columns, app.opens),
            row([
                rail(desk, &drawn.faces, around.command, tall, now),
                workspace,
            ])
            .cross(Align::Stretch)
            .grow_down()
            .pads([0.0, GAP, GAP, 0.0]),
        ]),
        crate::tools::over(desk, around.command),
        layers([typed(desk, app)]).pads([52.0, 16.0, 16.0, 16.0]),
        layers([not_made(desk)]).pad(16.0),
    ])
}

/// What the app tells the core of a window like this one.
pub fn news(desk: &DeskScreen, which: Window, around: &Around, widths: Widths) -> Option<Do> {
    match which {
        Window::Main => Columns::of(desk, around, widths).news(desk),
        Window::Settings => None,
    }
}

/// The least size a window works at. The main one's has the rail, a chat that
/// can be read, and the tools at their narrowest while they are open.
pub fn least(desk: &DeskScreen, which: Window) -> Size {
    if which == Window::Settings {
        return size(480.0, 240.0);
    }
    let open = desk.frame.tools.as_ref().is_some_and(|tools| tools.open);
    let tools = if open { TOOLS_LEAST + 1.0 } else { 0.0 };
    size(RAIL_WIDTH + CHAT_LEAST + tools + GAP, 560.0)
}

/// How much longer the screen reads as it does if nothing happens: until a
/// clock on it moves on, or among the devices the day may have.
pub fn stands_for(desk: &DeskScreen, which: Window, now_ms: i64) -> Option<Duration> {
    if which == Window::Settings {
        return None;
    }
    let until = |every: i64| Duration::from_millis((every - now_ms.rem_euclid(every)) as u64);
    let listed = desk.frame.rail == Rail::Agents && desk.frame.menu.sidebar_shown;
    // Beside the list's ages there are days among the devices, and times of day
    // among the limits, which show wherever the pointer rests on Usage.
    let ages = until(if listed { AGES } else { 60_000 });
    let chat = chat_stands_for(desk, now_ms);
    chat.into_iter().chain([ages]).min()
}

fn chat_stands_for(desk: &DeskScreen, now_ms: i64) -> Option<Duration> {
    let (_, chat) = open_chat(desk)?;
    // On the row it is about, or on a line of its own.
    let timed = chat.feed.live.as_ref().is_none_or(|live| live.timed);
    let activity = chat.feed.activity.as_ref().filter(|_| timed);
    let starting = chat
        .sandbox_wait
        .as_ref()
        .and_then(|wait| wait.starting.as_ref());
    let turn = [activity, starting].into_iter().flatten();
    let turn = turn.filter_map(|it| says::activity_stands_for(it, now_ms));
    // A job is said to have run for so many seconds, and then minutes.
    let jobs = chat.card.iter().flat_map(|card| &card.jobs);
    let jobs = jobs.map(|job| job.started_at_ms);
    let jobs = jobs.map(|since| {
        (
            since,
            if now_ms - since < 60_000 {
                1000
            } else {
                60_000
            },
        )
    });
    let jobs = jobs.map(|(since, every)| every - (now_ms - since).rem_euclid(every));
    jobs.chain(turn)
        .min()
        .map(|ms| Duration::from_millis(ms as u64))
}

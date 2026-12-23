//! The tools beside a chat: a tab for each, and what the one in front shows.

use app_core::ChatPane;
use app_core::terminals::{TerminalItem, TerminalRunState};
use app_desk::{DeskScreen, Shows, TabView, ToolsView};
use gui::brush::Drawing;
use gui::el::{Align, El, Offer, column, mark, maybe, nothing, row, scroll, words};
use gui::strip;
use gui::text::span;
use gui::window::accesskit::Role;

use crate::controls::{line_across, spinner};
use crate::theme::*;
use crate::words::{offer, tools as say};
use crate::{Do, icons, middle};

const TAB_LEAST: f32 = 104.0;
const TAB_MOST: f32 = 200.0;

/// The tabs, in the window's own row over the tools.
pub fn strip(desk: &DeskScreen) -> El<Do> {
    let Some(tools) = open(desk) else {
        return nothing();
    };
    let chat = desk.chats.get(&tools.chat);
    let front = tools.tabs.iter().position(|tab| tab.front);
    let tabs = tools.tabs.iter().map(|it| tab(it, chat)).collect();
    let new = middle(mark(icons::PLUS, 14.0, SECONDARY))
        .size(BUTTON, 26.0)
        .stiff()
        .hover(HOVER)
        .held(PRESSED)
        .round(CONTROL)
        .name(say::NEW_TAB)
        .help(say::NEW_TAB)
        .press(offer(&tools.new_tab));
    row([
        strip::strip(("tabs", &tools.chat), TAB_LEAST, 4.0, front, tabs),
        new,
    ])
    .gap(4.0)
    .pads([0.0, 0.0, 0.0, 8.0])
}

fn open(desk: &DeskScreen) -> Option<&ToolsView> {
    desk.frame.tools.as_ref().filter(|tools| tools.open)
}

fn tab(tab: &TabView, chat: Option<&ChatPane>) -> El<Do> {
    let (icon, called) = named(&tab.shows);
    let name = match &*tab.name {
        "" => called,
        name => name,
    };
    let terminals = chat.and_then(|chat| chat.terminals.as_ref());
    let shell = terminals
        .into_iter()
        .flat_map(|terminals| &terminals.tabs)
        .find(|it| tab.shows == Shows::Terminal(it.view))
        .and_then(|it| it.shell.as_ref());
    let standing = shell.map_or(Standing::Quiet, standing);
    let ink = if tab.front { TEXT } else { SECONDARY };
    let close = middle(mark(icons::X, 12.0, TERTIARY))
        .size(18.0, 18.0)
        .stiff()
        .hover(HOVER)
        .held(PRESSED)
        .round(TAG)
        .name(format!("{}: {name}", say::CLOSE_TAB))
        .help(say::CLOSE_TAB)
        .press(offer(&tab.close));
    let whole = row([
        match standing {
            Standing::Busy => row([middle(spinner("Running")).size(14.0, 14.0)]).stiff(),
            _ => maybe(icon, |icon| mark(icon, 14.0, ink).stiff()),
        },
        words(span(name.to_owned(), BODY, ink)).lines(1),
        failed(standing),
        close,
    ])
    .gap(6.0)
    .height(BUTTON)
    .pads([0.0, 5.0, 0.0, 10.0])
    .most_width(TAB_MOST)
    .round(CONTROL)
    .id(tab.id)
    .role(Role::Tab)
    .on(tab.front)
    .name(match standing {
        Standing::Quiet => name.to_owned(),
        Standing::Busy => format!("{name}, running"),
        Standing::Failed(code) => format!("{name}, {}", say::exit(code)),
    })
    .press(offer(&tab.show));
    match tab.front {
        true => whole.fill(SELECTION).border(1.0, SELECTION_RING),
        false => whole.hover(HOVER),
    }
}

fn named(shows: &Shows) -> (Option<Drawing>, &'static str) {
    match shows {
        Shows::Choosing => (None, say::NEW_TAB),
        Shows::Review => (Some(icons::REVIEW), say::REVIEW),
        Shows::Files => (Some(icons::FOLDER), say::FILES),
        Shows::File(_) => (Some(icons::FILE_TEXT), "File"),
        Shows::Terminal(_) => (Some(icons::TERMINAL), say::TERMINAL),
        Shows::Page(_) => (Some(icons::GLOBE), "New Page"),
    }
}

/// How what runs in a terminal goes.
#[derive(Clone, Copy)]
enum Standing {
    Quiet,
    Busy,
    Failed(i32),
}

fn standing(shell: &TerminalItem) -> Standing {
    match (shell.state, shell.exit_code) {
        (TerminalRunState::Running, _) => Standing::Busy,
        (_, Some(code)) if code != 0 => Standing::Failed(code),
        _ => Standing::Quiet,
    }
}

fn failed(standing: Standing) -> El<Do> {
    match standing {
        Standing::Failed(code) => words(span(say::exit(code), CAPTION, FAILURE))
            .lines(1)
            .stiff(),
        _ => nothing(),
    }
}

/// What the tab in front shows, as wide as the room it has.
pub fn panel(desk: &DeskScreen, width: f32, now_ms: i64) -> El<Do> {
    let _ = now_ms;
    let front = open(desk).and_then(|tools| Some((tools, tools.tabs.iter().find(|it| it.front)?)));
    let Some((tools, tab)) = front else {
        return nothing();
    };
    let chat = desk.chats.get(&tools.chat);
    let shown = match tab.shows {
        Shows::Choosing => choosing(tools, chat),
        _ => nothing(),
    };
    column([shown]).width(width).fill(CONTENT)
}

/// What stands over the whole window: the search for a file.
pub fn over(_: &DeskScreen) -> El<Do> {
    nothing()
}

/// The tools there are, each with what it is for. One that cannot be opened
/// stays, and says why. Terminal has a row for every shell of the agent's
/// folder that has no tab.
fn choosing(tools: &ToolsView, chat: Option<&ChatPane>) -> El<Do> {
    let terminals = chat.and_then(|chat| chat.terminals.as_ref());
    let shells = terminals.into_iter().flat_map(|it| &it.shells);
    let shells: Vec<_> = shells.filter(|shell| shell.tab.is_none()).collect();
    let rows = [
        tool(
            icons::REVIEW,
            say::REVIEW,
            "The agent’s changes",
            offer(&tools.review),
            &[],
        ),
        tool(
            icons::FOLDER,
            say::FILES,
            "The agent’s folder",
            offer(&tools.files),
            &[],
        ),
        maybe(terminals, |terminals| {
            tool(
                icons::TERMINAL,
                say::TERMINAL,
                say::terminal_detail(&terminals.open),
                offer(&terminals.open),
                &shells,
            )
        }),
        tool(
            icons::GLOBE,
            say::BROWSER,
            &say::browser_detail(tools),
            offer(&tools.previews),
            &[],
        ),
    ];
    let rows = column(rows).gap(8.0).pad(24.0);
    let rows = column([rows.grow().most_width(360.0 + 48.0).side(Align::Middle)]);
    scroll(
        ("tools", &tools.chat),
        column([
            gui::el::space().grow_down(),
            rows,
            gui::el::space().grow_down(),
        ]),
    )
}

/// Where the words start, after the mark.
const INSET: f32 = 14.0 + 20.0 + 12.0;

fn tool(
    icon: Drawing,
    name: &str,
    detail: &str,
    does: Offer<Do>,
    shells: &[&TerminalItem],
) -> El<Do> {
    if matches!(does, Offer::Hidden) {
        return nothing();
    }
    let (ink, name_ink) = match does.ready() {
        Some(_) => (SECONDARY, TEXT),
        None => (TERTIARY, SECONDARY),
    };
    let main = row([
        middle(mark(icon, 18.0, ink)).size(20.0, 20.0).stiff(),
        column([
            words(span(name.to_owned(), BODY.weight(MEDIUM), name_ink)).lines(1),
            words(span(detail.to_owned(), SMALL, SECONDARY)),
        ])
        .gap(2.0)
        .grow(),
    ])
    .gap(12.0)
    .pad_xy(14.0, 11.0)
    .name(name)
    .hover(HOVER)
    .held(PRESSED)
    .press(does);
    let more = match shells {
        [] => nothing(),
        shells => {
            let line = column([line_across()]).pads([0.0, 0.0, 0.0, INSET]);
            column([line].into_iter().chain(shells.iter().map(|it| shell(it))))
        }
    };
    column([main, more])
        .fill(CARD)
        .border(1.0, EDGE)
        .round(CARD_CORNER)
        .clip()
}

fn shell(shell: &TerminalItem) -> El<Do> {
    let standing = standing(shell);
    let name = words(span(shell.name.clone(), SMALL_CODE, TEXT)).lines(1);
    let said = match standing {
        Standing::Quiet => shell.name.clone(),
        Standing::Busy => format!("{}, running", shell.name),
        Standing::Failed(code) => format!("{}, {}", shell.name, say::exit(code)),
    };
    row([
        name.grow(),
        match standing {
            Standing::Busy => spinner("Running").stiff(),
            standing => failed(standing),
        },
    ])
    .gap(8.0)
    .height(32.0)
    .pads([0.0, 14.0, 0.0, INSET])
    .id(&shell.id)
    .name(said)
    .help("Show the terminal")
    .hover(HOVER)
    .held(PRESSED)
    .press(offer(&shell.show))
}

//! The tools beside a chat: a tab for each, and what the one in front shows.

mod file;
mod files;
mod folders;
mod lines;
mod listing;
mod page;
mod review;
mod review_files;
mod terminal;

use app_core::ChatPane;
use app_core::kit::ChatId;
use app_core::terminals::{TerminalItem, TerminalRunState};
use app_desk::{DeskIntent, DeskScreen, Shows, TabView, ToolsAct, ToolsView};
use gui::brush::Drawing;
use gui::el::{
    Align, Beside, El, Item, Offer, Opens, column, layers, mark, maybe, nothing, row, scroll,
    space, words,
};
use gui::list::{Go, RowId, Spot, To};
use gui::strip;
use gui::text::{Type, span};
use gui::window::Key;
use gui::window::accesskit::Role;

use crate::controls::{Tone, icon_button_in, line_across, small_button, spinner};
use crate::drawn::Drawn;
use crate::theme::*;
use crate::words::{offer, tools as say};
use crate::{Do, FromApp, icons, middle};

/// How wide a list of files is over what is read.
const LIST_OVER: f32 = 284.0;
const TAB_LEAST: f32 = 104.0;
const TAB_MOST: f32 = 200.0;

/// The tabs, in the window's own row over the tools.
pub fn strip(desk: &DeskScreen, pages: &Pages) -> El<Do> {
    let Some(tools) = open(desk) else {
        return nothing();
    };
    let chat = desk.chats.get(&tools.chat);
    let front = tools.tabs.iter().position(|tab| tab.front);
    let tabs = tools.tabs.iter().map(|it| {
        let title = match it.shows {
            Shows::Page(id) => pages.get(&(tools.chat.clone(), id)),
            _ => None,
        };
        tab(it, chat, title.map_or("", |page| &page.title))
    });
    let tabs = tabs.collect();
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

/// `title` is what a page in it calls itself.
fn tab(tab: &TabView, chat: Option<&ChatPane>, title: &str) -> El<Do> {
    let (icon, called) = named(&tab.shows);
    let names = [title, &*tab.name, called];
    let name = names.into_iter().find(|name| !name.is_empty());
    let name = name.unwrap_or(called);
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

/// What a tool is drawn from.
struct Of<'a> {
    desk: &'a DeskScreen,
    drawn: &'a Drawn,
    pages: &'a Pages,
    tools: &'a ToolsView,
    id: &'a ChatId,
    chat: &'a ChatPane,
    width: f32,
    /// Shortcuts are held with ⌘ here, not Ctrl.
    command: bool,
    dark: bool,
}

impl Of<'_> {
    fn tools_do(&self, act: ToolsAct) -> Do {
        Do::Core(DeskIntent::Tools(self.id.clone(), act))
    }

    fn keys(&self, keys: &str) -> String {
        crate::words::keys_said(keys, self.command)
    }
}

/// What the tab in front shows, as wide as the room it has.
pub fn panel(desk: &DeskScreen, app: &FromApp, width: f32) -> El<Do> {
    let front = open(desk).and_then(|tools| Some((tools, tools.tabs.iter().find(|it| it.front)?)));
    let Some((tools, tab)) = front else {
        return nothing();
    };
    let of = desk.chats.get(&tools.chat).map(|chat| Of {
        desk,
        drawn: app.drawn,
        pages: app.pages,
        tools,
        id: &tools.chat,
        chat,
        width,
        command: app.around.command,
        dark: app.around.dark,
    });
    let shown = match (&tab.shows, of) {
        (Shows::Choosing, _) => choosing(tools, desk.chats.get(&tools.chat)),
        (Shows::Review, Some(of)) => review::review(&of),
        (Shows::Terminal(view), Some(of)) => terminal::terminal(&of, *view),
        (Shows::Page(id), Some(of)) => page::page(&of, *id),
        (Shows::Files | Shows::File(_), Some(of)) => files::beside_chat(&of, &tab.shows),
        _ => nothing(),
    };
    layers([shown]).width(width).fill(CONTENT)
}

pub use files::of_device;
pub use page::{PageNow, Pages};
pub use review::asks;
pub use terminal::asks as terminal_asks;

/// The row at the head of a tool.
fn bar(kids: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    column([
        row(kids)
            .gap(6.0)
            .height(BAR - 1.0)
            .pads([0.0, 8.0, 0.0, 8.0]),
        line_across(),
    ])
}

/// How many lines came and went, and nothing for a side that has none.
fn counts(added: u32, removed: u32, set: Type) -> El<Do> {
    if (added, removed) == (0, 0) {
        return nothing();
    }
    let side = |sign, count: u32, ink| {
        maybe((count > 0).then_some(count), |count| {
            words(span(format!("{sign}{count}"), set.even_digits(), ink)).lines(1)
        })
    };
    row([side("+", added, ADDED), side("−", removed, REMOVED)])
        .gap(5.0)
        .stiff()
}

/// Why there is nothing to see, and what to do about it.
fn note(icon: Drawing, said: String, does: Option<(&str, Offer<Do>)>) -> El<Do> {
    column([
        mark(icon, 22.0, TERTIARY).side(Align::Middle),
        words(span(said, BODY, SECONDARY))
            .most_width(320.0)
            .side(Align::Middle),
        maybe(does, |(name, does)| {
            small_button(name, Tone::Quiet, does).side(Align::Middle)
        }),
    ])
    .gap(10.0)
}

/// A card over the foot of what is read: what is picked there, a way to let
/// it go, and what can be done with it.
fn foot_bar(said: String, away: Option<Do>, does: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    let away = maybe(away, |away| {
        middle(mark(icons::X, 13.0, SECONDARY))
            .size(24.0, 24.0)
            .stiff()
            .round(CONTROL)
            .hover(HOVER)
            .name("Cancel")
            .help("Cancel (Esc)")
            .key(Key::Escape)
            .press(Offer::Ready(away))
    });
    let words = words(span(said, SMALL, SECONDARY))
        .lines(1)
        .pad_xy(4.0, 0.0);
    let card = row([away, words].into_iter().chain(does))
        .gap(6.0)
        .pad(6.0)
        .fill(CARD)
        .border(1.0, LINE)
        .round(CARD_CORNER)
        .shadow(FLOATING)
        .side(Align::Middle);
    column([card]).pads([0.0, 8.0, 16.0, 8.0])
}

fn menu_button(icon: Drawing, name: &str, items: Vec<Item<Do>>) -> El<Do> {
    middle(mark(icon, 16.0, SECONDARY))
        .size(BUTTON, BUTTON)
        .stiff()
        .hover(HOVER)
        .held(PRESSED)
        .round(CONTROL)
        .name(name)
        .help(name)
        .menu(items)
}

/// Shows or hides the list of files that goes with what is read. Where it
/// has no room beside that it stands `over` it, until it is put `away`.
fn list_button(name: &str, on: bool, does: Do, away: Do, over: El<Do>) -> El<Do> {
    let ink = if on { TEXT } else { SECONDARY };
    let button = icon_button_in(ink, icons::LIST, name, "", Offer::Ready(does));
    let over = match over.is_nothing() {
        true => over,
        false => over
            .width(LIST_OVER)
            .fill(CARD)
            .border(1.0, LINE)
            .round(CARD_CORNER)
            .shadow(FLOATING)
            .clip(),
    };
    let beside = Opens::Beside(Beside {
        below: true,
        align: Align::End,
    });
    button.opens(beside, away, over)
}

/// In the middle of the room there is.
fn centre(what: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    column([
        space().grow_down(),
        column(what).gap(20.0).pad(24.0).side(Align::Middle),
        space().grow_down(),
    ])
    .grow_down()
}

/// Into sight, and once for each row that is asked for.
fn near(row: RowId) -> Go {
    let to = To::Row {
        row,
        at: Spot::Near,
        glides: false,
    };
    Go::once(row, to)
}

/// What stands over the whole window: the search for a file.
pub fn over(desk: &DeskScreen, command: bool) -> El<Do> {
    folders::go_to_file(desk, command)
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
            "Changes in the agent’s folder",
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
                say::terminal_detail(&terminals.new),
                offer(&terminals.new),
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
        column([space().grow_down(), rows, space().grow_down()]),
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

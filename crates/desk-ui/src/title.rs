//! The window's own row: getting about, and what is in front.

use std::rc::Rc;

use app_core::fleet::{AgentMenu, AgentView};
use app_core::kit::{ChatId, Offer as Offered};
use app_core::{FleetCard, Why};
use app_desk::{DeskIntent, DeskScreen, Rail};
use gui::el::{El, Item, Offer, column, mark, maybe, nothing, row, words};
use gui::text::span;
use gui::window::{Around, Shortcut};

use crate::agent_row::badge;
use crate::columns::Columns;
use crate::controls::{Controls, SLIDE, Tone, icon_button, icon_button_in, small_button};
use crate::does::Do;
use crate::screen::FromApp;
use crate::theme::*;
use crate::tile::tile;
use crate::words::fleet::{Stands, called, stands};
use crate::words::{self, keys_said, offer};
use crate::{icons, open_chat};

/// Its parts stand over the columns below them, and move with them. It keeps
/// clear of the system's own window buttons, wherever they are.
pub fn title_row(
    desk: &DeskScreen,
    app: &FromApp,
    around: &Around,
    columns: &Columns,
    opens: &OpensIn,
) -> El<Do> {
    let menu = &desk.frame.menu;
    let mac = around.command;
    let button = |icon, name: &str, keys: &str, does: &Offered<DeskIntent, Why>| {
        icon_button(icon, name, &keys_said(keys, mac), offer(does))
    };
    let shown = columns.sidebar > 0.0 || columns.stacked;
    let (sidebar, sidebar_name) = match shown {
        true => (icons::PANEL_LEFT_CLOSE, "Hide sidebar"),
        false => (icons::PANEL_LEFT_OPEN, "Show sidebar"),
    };
    let sidebar_keys = if mac { "⌃⌘S" } else { "⌘B" };
    let [left, right] = around.buttons.map(|room| room / around.scale);
    let (left, right) = (left.max(12.0), right.max(GAP));
    let about = [
        button(sidebar, sidebar_name, sidebar_keys, &menu.sidebar),
        button(icons::ARROW_LEFT, "Back", "⌘[", &menu.back),
        button(icons::ARROW_RIGHT, "Forward", "⌘]", &menu.forward),
    ];
    let taken = left + 3.0 * BUTTON + 2.0 * GAP + 8.0;
    // One with all the room has the title over it.
    let beside = if columns.alone { 0.0 } else { columns.sidebar };
    let starts = taken.max(RAIL_WIDTH + beside) + 9.0;
    let about = row(about)
        .gap(GAP)
        .pads([0.0, 0.0, 0.0, left])
        .width(starts)
        .slides(SLIDE, beside > 0.0)
        .stiff();
    // What the name has: up to the tools, or to the least of their tabs where
    // they are over the chat.
    let ends = match (columns.tools > 0.0, columns.wide) {
        (false, _) => right + EDGE_PAD + BUTTON,
        (true, true) => right + EDGE_PAD + BUTTON + TABS_LEAST,
        (true, false) => columns.tools + GAP,
    };
    let restarts = desk.pages.update.as_ref().map_or(0.0, |_| RESTART);
    let room = around.width as f32 / around.scale - starts - ends - restarts - 2.0 * GAP;
    let page = |name: &str| words(span(name.to_owned(), ROW.weight(MEDIUM), TEXT)).lines(1);
    let front = match (desk.frame.rail, open_chat(desk)) {
        (Rail::Agents, Some((id, chat))) => name(id, &chat.agent, columns.wide, room, opens),
        (Rail::Agents, None) => page("New Agent"),
        (Rail::Devices, _) => page("Devices"),
        (Rail::Usage, _) => page("Usage"),
        (Rail::Sandboxes, _) => page("Sandboxes"),
        (Rail::Secrets, _) => page("Secrets"),
    };
    let restart = maybe(desk.pages.update.as_ref(), |update| {
        small_button("Restart to Update", Tone::Accent, offer(&update.restart))
    });
    let (tools, wide, divided) = match columns.tools > 0.0 {
        true => {
            let (icon, name) = match columns.wide {
                true => (icons::MINIMIZE_2, "Show the chat"),
                false => (icons::MAXIMIZE_2, "Expand tools"),
            };
            let line = column([]).size(1.0, 16.0).fill(LINE).stiff();
            let wide = maybe(columns.beside.then_some(&menu.wide), |wide| {
                button(icon, name, "⇧⌥⌘I", wide)
            });
            (crate::tools::strip(desk, app.pages).grow(), wide, line)
        }
        false => (nothing(), nothing(), nothing()),
    };
    let tools_name = match menu.tools_shown {
        true => "Hide tools",
        false => "Show tools",
    };
    let tools = match (columns.tools > 0.0, columns.wide) {
        (false, _) => nothing(),
        (true, true) => row([divided, tools, wide]).grow(),
        // Its line stands over the line at the tools' edge.
        (true, false) => {
            let end = right + EDGE_PAD + BUTTON + 2.0;
            row([divided, tools, wide]).width(columns.tools + GAP - end)
        }
    };
    let front = match columns.wide {
        true => row([front]).most_width(420.0),
        false => row([front]).grow(),
    };
    let over = row([
        front,
        restart,
        tools.slides(SLIDE, columns.wide).comes_and_goes(SLIDE),
    ])
    .gap(6.0)
    .id(("title", &desk.frame.chat))
    .grow();
    // Dark while they are open, as the list button in them is.
    let ink = if menu.tools_shown { TEXT } else { SECONDARY };
    let keys = keys_said("⌥⌘I", mac);
    let toggle = icon_button_in(
        ink,
        16.0,
        icons::PANEL_RIGHT,
        tools_name,
        &keys,
        offer(&menu.tools),
    );
    row([about, over, toggle.stiff()])
        .gap(1.0)
        .pads([0.0, right + EDGE_PAD, 0.0, 0.0])
        .height(TITLE_ROW)
        .moves_window()
}

/// Between the last button and what is at the row's end.
const EDGE_PAD: f32 = 4.0;

/// The least of the tools' part of the row: a tab, the button for a new one,
/// and the one that gives them the chat's room.
const TABS_LEAST: f32 = 180.0;

/// About what the button that restarts the app takes.
const RESTART: f32 = 135.0;

/// The widest the device's name is beside the agent's, where a quarter of the
/// room is no more than that.
const DEVICE_MOST: f32 = 100.0;

/// `covered` while the chat is behind its tools, where only the name can say
/// that the agent needs the person. In too little room the place gives way
/// first, then the device goes, then the place, and then the name is cut: past
/// the end of the row are the window's own buttons.
fn name(chat: &ChatId, agent: &AgentView, covered: bool, room: f32, opens: &OpensIn) -> El<Do> {
    let quiet = |said: &str, ink| words(span(said.to_owned(), ROW, ink)).lines(1);
    let slash = || quiet("/", QUATERNARY).stiff();
    let card = agent.card.as_ref();
    let device = card.filter(|card| !card.host.is_empty() && room >= 260.0);
    let placed = card.filter(|_| room >= 160.0);
    let slashes = placed.map_or(0.0, |_| 50.0) + agent.parent.as_ref().map_or(0.0, |_| 35.0);
    let device_most = DEVICE_MOST.max(room / 4.0);
    let most = room - slashes - device.map_or(0.0, |_| device_most);
    let waits = card.filter(|_| covered).and_then(stands);
    let waits = waits.filter(|stands| *stands == Stands::NeedsYou);
    let place = |card: &FleetCard| {
        row([
            // As low as an icon beside words, to the eye in their middle.
            row([tile(card.repository.as_ref(), card.native, 16.0)]).pads([2.0, 0.0, 0.0, 0.0]),
            quiet(&card.place, SECONDARY),
            slash(),
        ])
        .gap(6.0)
    };
    let parent = agent.parent.as_ref().map(|parent| {
        let name = called(&parent.name);
        let to = ChatId {
            profile: chat.profile.clone(),
            agent: parent.agent.clone(),
        };
        row([
            quiet(name, SECONDARY)
                .help("Open the agent that started it")
                .press(Offer::Ready(DeskIntent::OpenChat(to).into())),
            slash(),
        ])
        .gap(6.0)
        .pads([0.0, 0.0, 0.0, 6.0])
    });
    let name = called(&agent.name);
    row([
        maybe(placed, place),
        maybe(parent, |parent| parent),
        row([
            words(span(name.to_owned(), ROW.weight(MEDIUM), TEXT)).lines(1),
            maybe(waits, badge),
            mark(icons::CHEVRON_DOWN, 12.0, TERTIARY),
        ])
        .gap(4.0)
        .height(BUTTON)
        .pad_xy(6.0, 0.0)
        .most_width(most.max(BUTTON))
        .stiff()
        .lights()
        .round(CONTROL)
        .menu(
            agent
                .menu
                .as_ref()
                .map_or_else(Vec::new, |menu| agent_menu(menu, opens, [None, None])),
        )
        .name(name),
        maybe(device, |card| {
            let tag = words(span(
                words::device(&card.host).to_owned(),
                CAPTION.weight(MEDIUM),
                SECONDARY,
            ));
            let tag = row([tag.lines(1)]).height(18.0).pad_xy(6.0, 0.0);
            row([tag.fill(WELL).round(TAG)])
                .pads([0.0, 0.0, 0.0, 10.0])
                .most_width(device_most)
                .stiff()
        }),
    ])
}

/// An app that opens a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Editor {
    /// What the system knows it by.
    pub id: String,
    pub name: String,
    /// It is where files are looked through, and edits none.
    pub files: bool,
}

/// What a folder of this device's is opened in.
#[derive(Clone, Debug, PartialEq)]
pub struct OpensIn {
    /// The editors here, the likeliest first, then where files are looked
    /// through.
    pub editors: Rc<[Editor]>,
    /// The one the person picked last, which may be gone since.
    pub picked: Option<String>,
    pub mac: bool,
}

impl OpensIn {
    /// The one picked, or else the likeliest.
    pub fn chosen(&self) -> Option<&Editor> {
        let picked = self.picked.as_ref();
        let picked = picked.and_then(|id| self.editors.iter().find(|it| it.id == *id));
        picked.or(self.editors.first())
    }

    /// Whether a folder is opened where showing it would.
    fn in_files(&self) -> bool {
        self.chosen().is_some_and(|it| it.files)
    }

    /// What opening a folder is called.
    pub fn said(&self) -> String {
        match self.chosen() {
            Some(editor) => format!("Open in {}", editor.name),
            None => "Open Folder".to_owned(),
        }
    }
}

/// What can be done with an agent, the same from its row, the title and the
/// menu bar. `keys` are those of its first two, where they are to be had.
pub fn agent_menu(menu: &AgentMenu, opens: &OpensIn, keys: [Option<Shortcut>; 2]) -> Vec<Item<Do>> {
    let editor = opens.said();
    let show = match opens.mac {
        true => "Show in Finder",
        false => "Show in Explorer",
    };
    // Opening it there shows it already.
    let reveal = match opens.in_files() {
        true => &Offered::Hidden,
        false => &menu.reveal_folder,
    };
    let [open_keys, show_keys] = keys;
    let groups = [
        vec![
            (&*editor, &menu.open_folder, open_keys),
            (show, reveal, show_keys),
        ],
        vec![
            ("Unpin", &menu.unpin, None),
            ("Pin", &menu.pin, None),
            ("Unsettle", &menu.put_back, None),
            ("Don’t Settle", &menu.cancel_settle, None),
            ("Settle", &menu.settle, None),
            ("Rename…", &menu.rename, None),
        ],
        vec![("Delete…", &menu.delete, None)],
    ];
    let mut items = Vec::new();
    for mut group in groups {
        group.retain(|(_, does, _)| **does != Offered::Hidden);
        if !items.is_empty() && !group.is_empty() {
            items.push(Item::Line);
        }
        items.extend(
            group
                .into_iter()
                .map(|(name, does, shortcut)| Item::new(name, offer(does)).keys(shortcut)),
        );
    }
    items
}

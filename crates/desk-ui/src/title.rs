//! The window's own row: getting about, and what is in front.

use app_core::fleet::{AgentMenu, AgentView};
use app_core::kit::{ChatId, Offer as Offered};
use app_core::{FleetCard, Reach, Why};
use app_desk::{DeskIntent, DeskScreen, Rail};
use gui::el::{El, Item, Offer, column, mark, maybe, nothing, row, words};
use gui::text::span;
use gui::window::Around;
use wire::RouteKind;

use crate::agent_row::badge;
use crate::columns::Columns;
use crate::controls::{SLIDE, Tone, icon_button, small_button};
use crate::does::Do;
use crate::theme::*;
use crate::tile::tile;
use crate::words::fleet::{self, status};
use crate::words::{keys_said, offer};
use crate::{icons, open_chat};

/// Its parts stand over the columns below them, and move with them. It keeps
/// clear of the system's own window buttons, wherever they are.
pub fn title_row(desk: &DeskScreen, around: &Around, columns: &Columns) -> El<Do> {
    let menu = &desk.frame.menu;
    let mac = around.command;
    let button = |icon, name: &str, keys: &str, does: &Offered<DeskIntent, Why>| {
        icon_button(icon, name, &keys_said(keys, mac), offer(does))
    };
    let shown = columns.sidebar > 0.0;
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
    let about = row(about)
        .gap(GAP)
        .pads([0.0, 0.0, 0.0, left])
        .width(taken.max(RAIL_WIDTH + columns.sidebar) + 9.0)
        .slides(SLIDE, shown)
        .stiff();
    let page = |name: &str| words(span(name.to_owned(), ROW.weight(MEDIUM), TEXT)).lines(1);
    let front = match (desk.frame.rail, open_chat(desk)) {
        (Rail::Agents, Some((id, chat))) => name(id, &chat.agent, columns.wide),
        (Rail::Agents, None) => page("New Agent"),
        (Rail::Devices, _) => page("Devices"),
        (Rail::Usage, _) => page("Usage"),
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
            let wide = button(icon, name, "⇧⌥⌘I", &menu.wide);
            (crate::tools::strip(desk).grow(), wide, line)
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
        true => row([front]).most_width(420.0).pads([0.0, 8.0, 0.0, 0.0]),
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
    let toggle = button(icons::PANEL_RIGHT, tools_name, "⌥⌘I", &menu.tools);
    row([about, over, toggle.stiff()])
        .gap(1.0)
        .pads([0.0, right + EDGE_PAD, 0.0, 0.0])
        .height(TITLE_ROW)
        .moves_window()
}

/// Between the last button and what is at the row's end.
const EDGE_PAD: f32 = 4.0;

/// `covered` while the chat is behind its tools, where only the name can say
/// that the agent needs the person.
fn name(chat: &ChatId, agent: &AgentView, covered: bool) -> El<Do> {
    let quiet = |said: &str, ink| words(span(said.to_owned(), ROW, ink)).lines(1);
    let slash = || quiet("/", QUATERNARY).stiff();
    let card = agent.card.as_ref();
    let elsewhere = card
        .filter(|card| !card.host.is_empty() && card.host_reach != Reach::Online(RouteKind::Local));
    let waits = card.filter(|_| covered).and_then(status);
    let waits = waits.filter(|status| status.needs_you);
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
        let name = match &*parent.name {
            "" => "New agent",
            name => name,
        };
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
    row([
        maybe(card, place),
        maybe(parent, |parent| parent),
        row([
            words(span(agent.name.clone(), ROW.weight(MEDIUM), TEXT)).lines(1),
            maybe(waits, badge),
            mark(icons::CHEVRON_DOWN, 12.0, TERTIARY),
        ])
        .gap(4.0)
        .height(BUTTON)
        .pad_xy(6.0, 0.0)
        .stiff()
        .hover(HOVER)
        .held(PRESSED)
        .round(CONTROL)
        .menu(agent.menu.as_ref().map(agent_menu).unwrap_or_default())
        .name(agent.name.clone()),
        maybe(elsewhere, |card| {
            let tag = words(span(
                fleet::device(&card.host).to_owned(),
                CAPTION.weight(MEDIUM),
                SECONDARY,
            ));
            let tag = row([tag.lines(1)]).height(18.0).pad_xy(6.0, 0.0);
            row([tag.fill(WELL).round(TAG)])
                .pads([0.0, 0.0, 0.0, 10.0])
                .stiff()
        }),
    ])
}

/// What can be done with an agent, the same from its row, the title and the
/// menu bar.
pub fn agent_menu(menu: &AgentMenu) -> Vec<Item<Do>> {
    let group = |items: &[(&str, &Offered<app_core::Act, Why>)]| -> Vec<_> {
        let shown = items.iter().filter(|(_, does)| **does != Offered::Hidden);
        shown
            .map(|(name, does)| Item::Do {
                name: (*name).to_owned(),
                offer: offer(does),
                ticked: false,
                shortcut: None,
            })
            .collect()
    };
    let groups = [
        group(&[
            ("Open Folder", &menu.open_folder),
            ("Show Folder", &menu.reveal_folder),
        ]),
        group(&[
            ("Unpin", &menu.unpin),
            ("Pin", &menu.pin),
            ("Unsettle", &menu.put_back),
            ("Don’t Settle", &menu.cancel_settle),
            ("Settle", &menu.settle),
            ("Rename…", &menu.rename),
        ]),
        group(&[("Delete…", &menu.delete)]),
    ];
    let mut items = Vec::new();
    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        if !items.is_empty() {
            items.push(Item::Line);
        }
        items.extend(group);
    }
    items
}

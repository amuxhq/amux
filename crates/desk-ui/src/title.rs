//! The window's own row: getting about, and what is in front.

use app_core::fleet::{AgentMenu, AgentView};
use app_core::kit::{ChatId, Offer as Offered};
use app_core::{FleetCard, Reach, Repository, Why};
use app_desk::{DeskIntent, DeskScreen, Rail};
use gui::color::Shade;
use gui::el::{El, Item, Offer, mark, maybe, row, space, words};
use gui::text::span;
use gui::window::Around;
use wire::RouteKind;

use crate::controls::icon_button;
use crate::does::Do;
use crate::theme::*;
use crate::words::offer;
use crate::{icons, middle, open_chat};

/// Keeps clear of the system's own window buttons, wherever they stand.
pub fn title_row(desk: &DeskScreen, around: &Around) -> El<Do> {
    let menu = &desk.frame.menu;
    let (sidebar, sidebar_name) = match menu.sidebar_shown {
        true => (icons::PANEL_LEFT_CLOSE, "Hide sidebar"),
        false => (icons::PANEL_LEFT_OPEN, "Show sidebar"),
    };
    let tools_name = match menu.tools_shown {
        true => "Hide tools",
        false => "Show tools",
    };
    let [left, right] = around
        .buttons
        .map(|room| (room / around.scale).max(GAP + 4.0));
    let about = row([
        icon_button(sidebar, sidebar_name, "⌃⌘S", offer(&menu.sidebar)),
        icon_button(icons::ARROW_LEFT, "Back", "⌘[", offer(&menu.back)),
        icon_button(icons::ARROW_RIGHT, "Forward", "⌘]", offer(&menu.forward)),
    ])
    .gap(GAP)
    .pads([0.0, 0.0, 0.0, left])
    .stiff();
    // The name stands over the chat, which the sidebar moves.
    let about = match menu.sidebar_shown {
        true => row([about]).width(RAIL_WIDTH + SIDEBAR_WIDTH + 11.0),
        false => row([about]).pads([0.0, 18.0, 0.0, 0.0]),
    };
    let page = |name: &str| words(span(name.to_owned(), ROW.weight(MEDIUM), TEXT)).lines(1);
    let front = match (desk.frame.rail, open_chat(desk)) {
        (Rail::Agents, Some((id, chat))) => name(id, &chat.agent),
        (Rail::Agents, None) => page("New Agent"),
        (Rail::Devices, _) => page("Devices"),
        (Rail::Usage, _) => page("Usage"),
    };
    let tools = icon_button(icons::PANEL_RIGHT, tools_name, "⌥⌘I", offer(&menu.tools));
    row([
        about.stiff(),
        front,
        crate::tools::strip(desk),
        space(),
        tools,
    ])
    .pads([0.0, right, 0.0, 0.0])
    .height(TITLE_ROW)
    .moves_window()
}

fn name(chat: &ChatId, agent: &AgentView) -> El<Do> {
    let quiet = |said: &str, ink| words(span(said.to_owned(), ROW, ink)).lines(1);
    let slash = || quiet("/", QUATERNARY).stiff();
    let card = agent.card.as_ref();
    let elsewhere = card
        .filter(|card| !card.host.is_empty() && card.host_reach != Reach::Online(RouteKind::Local));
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
            let tag = words(span(card.host.clone(), CAPTION.weight(MEDIUM), SECONDARY));
            let tag = row([tag.lines(1)]).height(18.0).pad_xy(6.0, 0.0);
            row([tag.fill(WELL).round(TAG)])
                .pads([0.0, 0.0, 0.0, 10.0])
                .stiff()
        }),
    ])
}

/// A repository by the ends of its name on its own colour; outside one, a
/// folder, or the agent another agent's program runs.
pub fn tile(repository: Option<&Repository>, native: bool, side: f32) -> El<Do> {
    let shown = match repository {
        Some(repository) => middle(words(span(
            repository.mark.to_uppercase(),
            BODY.weight(BOLD).sized((side / 2.0).max(7.0)),
            ON_COLOR,
        )))
        .fill(Shade::hex(repository.colour, repository.colour)),
        None => middle(mark(
            if native { icons::AGENT } else { icons::FOLDER },
            side / 2.0,
            SECONDARY,
        ))
        .fill(WELL),
    };
    shown.size(side, side).round(side / 4.0).stiff()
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

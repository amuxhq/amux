//! The window's own row: getting about, and what is in front.

use app_core::fleet::{AgentMenu, AgentView};
use app_core::kit::{ChatId, Offer as Offered};
use app_core::{FleetCard, Reach, Repository, Why};
use app_desk::{DeskIntent, DeskScreen, MenuView, Rail};
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{El, Item, Offer, mark, maybe, row, space, words};
use gui::text::span;
use wire::RouteKind;

use crate::theme::*;
use crate::words::offer;
use crate::{icons, middle, open_chat};

#[derive(Clone, PartialEq)]
pub struct Title {
    menu: MenuView,
    front: Front,
}

#[derive(Clone, PartialEq)]
enum Front {
    Page(&'static str),
    Agent(Box<(ChatId, AgentView)>),
}

impl Title {
    pub fn of(desk: &DeskScreen) -> Self {
        let front = match (desk.frame.rail, open_chat(desk)) {
            (Rail::Agents, Some((id, chat))) => {
                Front::Agent(Box::new((id.clone(), chat.agent.clone())))
            }
            (Rail::Agents, None) => Front::Page("New Agent"),
            (Rail::Devices, _) => Front::Page("Devices"),
            (Rail::Usage, _) => Front::Page("Usage"),
        };
        Self {
            menu: desk.frame.menu.clone(),
            front,
        }
    }
}

/// `buttons` is the room the system's own window buttons take at its left.
pub fn title_row(title: &Title) -> El<DeskIntent> {
    let menu = &title.menu;
    let (sidebar, sidebar_name) = match menu.sidebar_shown {
        true => (icons::PANEL_LEFT_CLOSE, "Hide sidebar"),
        false => (icons::PANEL_LEFT_OPEN, "Show sidebar"),
    };
    let tools_name = match menu.tools_shown {
        true => "Hide tools",
        false => "Show tools",
    };
    let about = row([
        button(sidebar, sidebar_name, "⌃⌘S", &menu.sidebar),
        button(icons::ARROW_LEFT, "Back", "⌘[", &menu.back),
        button(icons::ARROW_RIGHT, "Forward", "⌘]", &menu.forward),
    ])
    .gap(GAP)
    .stiff();
    // The name stands over the chat, which the sidebar moves.
    let beside = match menu.sidebar_shown {
        true => RAIL_WIDTH + SIDEBAR_WIDTH + 1.0,
        false => 184.0,
    };
    row([
        row([about])
            .width(beside + 10.0)
            .pads([0.0, 0.0, 0.0, WINDOW_BUTTONS])
            .stiff(),
        match &title.front {
            Front::Page(name) => words(span(*name, ROW.weight(MEDIUM), TEXT)).lines(1),
            Front::Agent(agent) => name(&agent.0, &agent.1),
        },
        space(),
        button(icons::PANEL_RIGHT, tools_name, "⌥⌘I", &menu.tools),
    ])
    .pads([0.0, GAP + 4.0, 0.0, 0.0])
    .height(TITLE_ROW)
    .moves_window()
}

/// Where the first button starts: past the system's window buttons.
const WINDOW_BUTTONS: f32 = 80.0;

fn button(
    icon: Drawing,
    name: &'static str,
    keys: &str,
    does: &Offered<DeskIntent, Why>,
) -> El<DeskIntent> {
    let does = offer(does);
    let help = match &does {
        Offer::Off(why) => format!("{name} ({keys}) · {why}"),
        _ => format!("{name} ({keys})"),
    };
    let fade = if does.ready().is_some() { 1.0 } else { 0.4 };
    middle(mark(icon, 16.0, SECONDARY).fade(fade))
        .size(BUTTON, 26.0)
        .stiff()
        .hover(HOVER)
        .held(PRESSED)
        .round(CONTROL)
        .name(name)
        .help(help)
        .press(does)
}

fn name(chat: &ChatId, agent: &AgentView) -> El<DeskIntent> {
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
                .press(Offer::Ready(DeskIntent::OpenChat(to))),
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
pub fn tile(repository: Option<&Repository>, native: bool, side: f32) -> El<DeskIntent> {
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
pub fn agent_menu(menu: &AgentMenu) -> Vec<Item<DeskIntent>> {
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

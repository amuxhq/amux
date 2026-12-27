//! An agent in the list: three lines, or one where it is at work, which is no
//! news until it stops.

use app_core::fleet::{AgentMenu, AgentRow};
use app_core::{Filing, SecondLine};
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{Align, El, Item, Offer, column, mark, maybe, nothing, rich, row, space, words};
use gui::text::span;
use ui_parts::fleet::{Stands, name, stands};
use ui_parts::look::SEMIBOLD;
use ui_parts::marks::provider_mark;
use ui_parts::said::{first_line, offer};
use ui_parts::tile::tile;
use ui_parts::{icons, middle};
use wire::{Said, Wants};

use crate::does::Do;
use crate::look::*;
use crate::rows::{Beside, swipes};

/// How large what leads a row is, and between it and the words after it.
pub const TILE: f32 = 16.0;
pub const LEADS: f32 = 8.0;

/// `line` is its own words, and whether they are a caution. `ruled` has a
/// line under it.
pub fn agent(look: &Look, it: &AgentRow, line: Option<&(String, bool)>, ruled: bool) -> El<Do> {
    let fleet = &it.row;
    let card = &fleet.card;
    let stands = stands(card);
    // One that needs the person, or stopped with something they have not
    // seen, reads bright.
    let needs = stands == Some(Stands::NeedsYou);
    let ink = match needs || card.unseen {
        true => INK,
        false => INK.alpha(191, 191),
    };
    let large = look.text >= 1.3;
    let pinned = card.filing == Filing::Pinned;
    let place = row([
        tile(&look.parts, card.repository.as_ref(), card.native, TILE),
        words(span(card.place_and_device.clone(), look.caption, MUTED)).cut_middle(),
        maybe(pinned.then_some(()), |()| {
            mark(icons::PIN, look.grown(12.0), FAINT).stiff()
        }),
        space(),
        maybe(stands, |stands| badge(look, stands)),
    ])
    .gap(6.0)
    .least(0.0, 22.0)
    // The badge is the wider: out by half of that, it is centred over the
    // provider's mark.
    .pads([
        0.0,
        MARGIN - (badge_side(look) - provider_side(look)) / 2.0,
        0.0,
        MARGIN,
    ]);
    let called = span(name(card).to_owned(), look.name, ink);
    let called = words(called).lines(if large { 2 } else { 1 });
    let called = row([called]).pad_xy(MARGIN, 0.0);
    let provider = match card.native {
        // Its parent's row names it.
        true => nothing(),
        false => provider_mark(&card.provider, provider_side(look), INK).unwrap_or_else(|| {
            words(span(card.provider_name.clone(), look.caption, FAINT)).lines(1)
        }),
    };
    let said = maybe(line, |(said, caution)| {
        let ink = if *caution { ACCENT } else { MUTED };
        own_words(look, &fleet.second_line, said, ink).lines(if needs || large { 2 } else { 1 })
    });
    let below = row([said, space(), provider.stiff()])
        .gap(4.0)
        .least(0.0, look.grown(19.0))
        .pad_xy(MARGIN, 0.0);
    let shown = column([place, called, below]).gap(3.0);
    let shown = shown.pad_xy(0.0, 12.0).least(0.0, 64.0);
    column([
        pressed(it, line.map(|(said, _)| said.clone()), shown),
        maybe(ruled.then_some(()), |()| {
            column([rule(look)]).pad_xy(MARGIN, 0.0)
        }),
    ])
}

pub fn at_work(look: &Look, it: &AgentRow, line: Option<&(String, bool)>) -> El<Do> {
    let card = &it.row.card;
    let shown = row([
        tile(&look.parts, card.repository.as_ref(), card.native, TILE).fade(0.5),
        words(span(name(card).to_owned(), look.body, MUTED)).lines(1),
    ])
    .gap(LEADS)
    .least(0.0, look.grown(48.0))
    .pad_xy(MARGIN, 0.0);
    pressed(it, line.map(|(said, _)| said.clone()), shown)
}

/// A row is pressed as a whole, and held or swiped for the rest.
fn pressed(it: &AgentRow, line: Option<String>, shown: El<Do>) -> El<Do> {
    let row_of = shown
        .held(SUNKEN)
        .name(spoken(it, line))
        .second_menu(agent_menu(&it.menu))
        .press(offer(&it.menu.open));
    let menu = &it.menu;
    let beside = |name, icon, fill, does| Beside {
        name,
        icon,
        fill,
        does: offer(does),
    };
    let before = vec![
        beside("Unpin", icons::PIN_OFF, SWIPED, &menu.unpin),
        beside("Pin", icons::PIN, SWIPED, &menu.pin),
    ];
    let after = vec![
        beside("Un-settle", icons::ARCHIVE_RESTORE, ACCENT, &menu.put_back),
        beside(DELETE, icons::TRASH, REMOVED, &menu.delete),
        beside("Cancel Settle", icons::UNDO_2, MUTED, &menu.cancel_settle),
        beside("Settle", icons::SETTLED, ACCENT, &menu.settle),
    ];
    swipes(row_of, before, after)
}

fn badge_side(look: &Look) -> f32 {
    look.grown(22.0).min(36.0)
}

fn provider_side(look: &Look) -> f32 {
    look.grown(13.0).min(20.0)
}

fn badge(look: &Look, stands: Stands) -> El<Do> {
    let ink = match stands {
        Stands::NeedsYou => ACCENT,
        Stands::Failed => REMOVED,
        Stands::Done => INK,
        Stands::Working | Stands::Starting | Stands::Offline | Stands::Draft => FAINT,
    };
    let needs = stands == Stands::NeedsYou;
    let side = badge_side(look);
    middle(mark(stands.icon(), side * 0.64, ink))
        .size(side, side)
        .round(side / 2.0)
        .fill(if needs { ink.faded(0.14) } else { Shade::CLEAR })
        .stiff()
}

/// The agent's own words, with what is code among them set as such.
fn own_words(look: &Look, line: &SecondLine, said: &str, ink: Shade) -> El<Do> {
    let code = match line {
        SecondLine::Said(Said::Ask { wants, .. }) => match wants {
            Wants::Run { command } => first_line(command),
            Wants::Change { path, files, .. } if *files <= 1 => path,
            _ => "",
        },
        SecondLine::Step(step) if step.code => first_line(&step.words),
        _ => "",
    };
    let at = said.find(code).filter(|_| !code.is_empty());
    let plain = |said: &str| span(said.to_owned(), look.detail, ink);
    match at {
        None => words(plain(said)),
        Some(at) => rich([
            plain(&said[..at]),
            span(code.to_owned(), look.mono, ink),
            plain(&said[at + code.len()..]),
        ]),
    }
}

/// All a row says, for who has it read out.
fn spoken(it: &AgentRow, line: Option<String>) -> String {
    let card = &it.row.card;
    let stands = stands(card).map(Stands::word);
    let said = [
        Some(name(card).to_owned()),
        (card.filing == Filing::Pinned).then(|| "pinned".to_owned()),
        card.unseen.then(|| "new".to_owned()),
        stands.map(str::to_owned),
        it.row
            .member_asks
            .then(|| "a subagent needs you".to_owned()),
        line,
        Some(card.place_and_device.clone()),
    ];
    said.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

const DELETE: &str = "Delete Agent";

/// What can be done to an agent, for the menu of its row and of its chat.
pub fn agent_menu(menu: &AgentMenu) -> Vec<Item<Do>> {
    let all = [
        ("Unpin", &menu.unpin),
        ("Pin", &menu.pin),
        ("Rename", &menu.rename),
        ("Settle", &menu.settle),
        ("Cancel Settle", &menu.cancel_settle),
        ("Un-settle", &menu.put_back),
        (DELETE, &menu.delete),
    ];
    let all = all.into_iter().map(|(name, does)| (name, offer(does)));
    let there = all.filter(|(_, does)| *does != Offer::Hidden);
    let items = there.map(|(name, offer)| Item::new(name, offer).warns(name == DELETE));
    items.collect()
}

/// A line that leads to other agents, or stands over them, with how many.
pub fn heads(look: &Look, icon: Drawing, said: &str, count: u32) -> El<Do> {
    let count = span(count.to_string(), look.caption.even_digits(), MUTED);
    row([
        mark(icon, look.grown(TILE), MUTED).stiff(),
        words(span(said.to_owned(), look.body, MUTED)).lines(1),
        space(),
        words(count).stiff(),
    ])
    .gap(LEADS)
    .pad_xy(MARGIN, 0.0)
}

/// Something to know over the list, with the one thing to do about it.
pub fn note(
    look: &Look,
    icon: Drawing,
    ink: Shade,
    [title, detail]: [String; 2],
    (action, does): (&str, Offer<Do>),
    away: El<Do>,
) -> El<Do> {
    let ready = matches!(does, Offer::Ready(_));
    let tall = look.grown(30.0);
    let act = span(
        action.to_owned(),
        look.caption.weight(SEMIBOLD),
        if ready { ON_ACCENT } else { FAINT },
    );
    let act = middle(words(act).lines(1))
        .height(tall)
        .pad_xy(12.0, 0.0)
        .round(tall / 2.0)
        .fill(if ready { ACCENT } else { HELD })
        .held(ACCENT.faded(0.8))
        .press(does);
    let said = column([
        words(span(title, look.body.weight(SEMIBOLD), INK)),
        maybe(Some(detail).filter(|it| !it.is_empty()), |detail| {
            words(span(detail, look.caption, MUTED))
        }),
    ])
    .gap(2.0);
    let icon = mark(icon, look.grown(22.0), ink).stiff();
    let card = match look.stacks() {
        true => row([
            icon,
            column([said, act]).gap(8.0).cross(Align::Start).grow(),
            away,
        ])
        .cross(Align::Start),
        false => row([icon, said.grow(), act.stiff(), away]).cross(Align::Middle),
    };
    let card = (card.gap(12.0).pad_xy(12.0, 8.0))
        .least(0.0, 60.0)
        .fill(SUNKEN)
        .round(CONTROL);
    column([card]).pad_xy(MARGIN, 4.0)
}

pub fn rule(look: &Look) -> El<Do> {
    column([]).height(look.hair).fill(LINE.faded(0.6))
}

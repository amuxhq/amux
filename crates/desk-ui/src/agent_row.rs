//! An agent in the list: a card of three lines, or one line where it is out
//! of the way.

use app_core::fleet::AgentRow;
use app_core::kit::Shared;
use gui::brush::Drawing;
use gui::el::{Align, El, column, layers, mark, maybe, nothing, row, space, words};
use gui::text::span;

use crate::controls::{Controls, listed};
use crate::marks::provider_mark;
use crate::theme::*;
use crate::tile::tile;
use crate::title::{OpensIn, agent_menu};
use crate::words::fleet::{self, Stands, name, stands};
use crate::words::offer;
use crate::{Do, icons, middle};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Where it works and how it stands, its name, its own words.
    Card,
    /// A line, for one that is settled.
    Settled,
    /// A line quieter still, for one at work, which is no news until it
    /// stops.
    Working,
}

#[derive(Clone, PartialEq)]
pub struct Listed {
    pub row: Shared<AgentRow>,
    /// Its chat is the one open.
    pub lit: bool,
    pub shape: Shape,
    /// Its own words, and whether they are a caution.
    pub line: Option<(String, bool)>,
    /// All there is to say of it, for the pointer resting on it.
    pub about: String,
    pub opens: OpensIn,
}

/// How tall the row of an agent at work is, and of a settled one.
pub const LINE_TALL: f32 = 28.0;
const SETTLED_TALL: f32 = 36.0;
/// Between one row and the next.
pub const APART: f32 = 2.0;

pub fn agent_row(it: &Listed) -> El<Do> {
    let fleet = &it.row.row;
    let card = &fleet.card;
    let shown = match it.shape {
        Shape::Card => tall(it),
        Shape::Settled | Shape::Working => slim(it),
    };
    let line = it.line.as_ref().map(|(words, _)| words.clone());
    let called = match card.unseen {
        true => format!("{}, new", name(card)),
        false => name(card).to_owned(),
    };
    let word = stands(card).map(|stands| stands.word().to_owned());
    let said = match it.shape {
        Shape::Card => [
            Some(card.place_and_device.clone()),
            Some(called),
            line,
            word,
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", "),
        Shape::Settled => match word {
            Some(word) => format!("{called}, {word}"),
            None => called,
        },
        // Its line shows no mark.
        Shape::Working => called,
    };
    let row = listed(shown, it.lit)
        .hover_group()
        .name(said)
        .help(it.about.clone())
        .second_menu(agent_menu(&it.row.menu, &it.opens, [None, None]))
        .press(offer(&it.row.menu.open));
    column([row]).pads([0.0, 0.0, APART, 0.0])
}

fn tall(it: &Listed) -> El<Do> {
    let fleet = &it.row.row;
    let card = &fleet.card;
    let quiet = |said: String, ink| words(span(said, SMALL, ink)).lines(1);
    // One that needs the person, or stopped with something they have not
    // seen, reads bright.
    let bright = card.unseen || stands(card) == Some(Stands::NeedsYou);
    let (weight, ink) = match bright {
        true => (MEDIUM, TEXT),
        false => (REGULAR, TEXT.alpha(191, 191)),
    };
    let pinned = card.filing == wire::Filing::Pinned;
    let place = row([
        // As low as an icon beside words, to the eye in their middle.
        row([tile(card.repository.as_ref(), card.native, 14.0)]).pads([2.0, 0.0, 0.0, 0.0]),
        quiet(card.place_and_device.clone(), SECONDARY),
        maybe(pinned.then_some(icons::PIN), |pin| {
            mark(pin, 11.0, TERTIARY)
        }),
        space(),
        marked(it, stands(card)),
    ])
    .gap(6.0)
    .height(16.0)
    .pads([0.0, 5.0, 0.0, 10.0]);
    let place = layers([place, quick(it)]).height(16.0);
    let provider = match card.native {
        // Its parent's row names it.
        true => nothing(),
        false => provider_mark(&card.provider, 12.0, TERTIARY)
            .unwrap_or_else(|| quiet(card.provider_name.clone(), TERTIARY)),
    };
    column([
        place,
        row([words(span(name(card).to_owned(), ROW.weight(weight), ink)).lines(1)])
            .height(20.0)
            .pad_xy(10.0, 0.0),
        row([
            maybe(it.line.clone(), |(words, caution)| {
                quiet(words, if caution { CAUTION } else { SECONDARY })
            }),
            space().least(4.0, 0.0),
            provider,
        ])
        .gap(6.0)
        .height(16.0)
        .pad_xy(10.0, 0.0),
    ])
    .gap(2.0)
    .pad_xy(0.0, 8.0)
}

fn slim(it: &Listed) -> El<Do> {
    let card = &it.row.row.card;
    let working = it.shape == Shape::Working;
    let (set, ink, tall) = match (working, it.lit) {
        (false, _) => (ROW, TEXT.alpha(191, 191), SETTLED_TALL),
        (true, true) => (BODY, TEXT, LINE_TALL),
        (true, false) => (BODY, SECONDARY, LINE_TALL),
    };
    let fade = if working { 0.7 } else { 1.0 };
    let said = row([
        tile(card.repository.as_ref(), card.native, 14.0).fade(fade),
        words(span(name(card).to_owned(), set, ink)).lines(1),
        space(),
        marked(it, stands(card).filter(|_| !working)),
    ])
    .gap(8.0)
    .height(tall)
    .pads([0.0, 5.0, 0.0, 10.0]);
    layers([said, quick(it)])
}

/// How the agent stands, at the end of its row, until the pointer is on it
/// and [`quick`] is there.
fn marked(it: &Listed, stands: Option<Stands>) -> El<Do> {
    let covered = quick_ones(it).next().is_some();
    maybe(stands, |stands| match covered {
        true => badge(stands).off_hover(),
        false => badge(stands),
    })
}

type Quick<'a> = (&'a app_core::Offer, Drawing, &'static str);

/// What is done to many agents one after another.
fn quick_ones(it: &Listed) -> impl Iterator<Item = Quick<'_>> {
    let menu = &it.row.menu;
    let all = [
        (&menu.unpin, icons::PIN_OFF, "Unpin"),
        (&menu.pin, icons::PIN, "Pin"),
        (&menu.put_back, icons::ARCHIVE_RESTORE, "Unsettle"),
        (&menu.settle, icons::SETTLED, "Settle"),
    ];
    all.into_iter().filter(|(does, ..)| does.ready().is_some())
}

/// The same as buttons under the pointer. They lie over the row's words, on
/// the row's own ground, so that the words have all the room without them.
fn quick(it: &Listed) -> El<Do> {
    let buttons: Vec<_> = quick_ones(it)
        .map(|(does, icon, name)| {
            middle(mark(icon, 13.0, SECONDARY).hover_ink(TEXT))
                .size(20.0, 18.0)
                .round(TAG)
                .name(name)
                .help(name)
                .pressable(offer(does))
        })
        .collect();
    if buttons.is_empty() {
        return nothing();
    }
    let ground = if it.lit { SELECTION } else { HOVER };
    let end = layers([row(buttons).pads([0.0, 4.0, 0.0, 4.0]).fill(ground)]);
    row([end.fill(SIDEBAR).on_hover().stiff()])
        .side(Align::End)
        .level(Align::Middle)
        // Clear of the line around the one that is open.
        .pads([0.0, 1.0, 0.0, 0.0])
}

/// The mark of how an agent stands, on a ground of its own while it needs
/// the person.
pub fn badge(stands: Stands) -> El<Do> {
    let ink = match stands {
        Stands::NeedsYou => YOU,
        Stands::Failed => FAILURE,
        Stands::Done => TEXT,
        Stands::Working | Stands::Starting | Stands::Offline | Stands::Draft => TERTIARY,
    };
    let ground = match stands {
        Stands::NeedsYou => ink.faded(0.14),
        _ => gui::color::Shade::CLEAR,
    };
    middle(mark(stands.icon(), 14.0, ink))
        .size(22.0, 22.0)
        .round(11.0)
        .fill(ground)
        .name(stands.word())
}

/// The same said of an agent wherever it is listed, by when it is.
pub fn about(row: &AgentRow, line: Option<String>, now_ms: i64) -> String {
    fleet::about(&row.row, line, now_ms / AGES * AGES)
}

/// How often ages are said anew.
pub const AGES: i64 = 10_000;

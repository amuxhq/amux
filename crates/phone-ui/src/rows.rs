//! What the pages that are lists and questions are made of: a page that
//! scrolls, rows that stand together, their headings, and a sheet's inside
//! with its buttons at the foot. Android stands a group of rows on a card; the
//! iPhone leaves it on the page.

use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{
    Align, El, Offer, column, layers, mark, maybe, nothing, row, scroll, space, swiped, words,
};
use gui::text::{Type, span};
use gui::window::accesskit::Role;
use ui_parts::look::{MEDIUM, SEMIBOLD};
use ui_parts::{icons, middle};

use crate::FromApp;
use crate::controls::{radio, switch};
use crate::does::Do;
use crate::look::*;

/// How wide what leads a row is, and between it and the words.
pub const LEAD: f32 = 20.0;
const BETWEEN: f32 = 14.0;
/// Between a row's ends and what is in it.
const PAD: f32 = 16.0;

/// Between one part of a page and the next.
pub fn between_parts(look: &Look) -> f32 {
    match look.system {
        System::Iphone => 16.0,
        System::Android => 24.0,
    }
}

/// A page of parts one under another, scrolled. Each part keeps its own
/// margin: a group and a paragraph do not stand alike.
#[track_caller]
pub fn page(app: &FromApp, key: &str, parts: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    let [top, right, bottom, left] = app.around.clear();
    let parts =
        column(parts)
            .gap(between_parts(app.look))
            .pads([top + 8.0, right, bottom + 24.0, left]);
    scroll(key, parts).fades(GROUND)
}

/// What a page says in words alone, in from the edge.
pub fn margin(what: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    column(what).gap(8.0).pad_xy(MARGIN, 0.0)
}

/// Rows one under another with a line between them, which starts `from` in,
/// where their words do.
pub fn group(look: &Look, from: f32, rows: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    group_on(look, RAISED, from, rows)
}

/// [`group`], its card of this colour where there is one. A card raised from
/// the ground has an edge.
pub fn group_on(
    look: &Look,
    card: Shade,
    from: f32,
    rows: impl IntoIterator<Item = El<Do>>,
) -> El<Do> {
    let rows: Vec<_> = rows.into_iter().filter(|one| !one.is_nothing()).collect();
    if rows.is_empty() {
        return nothing();
    }
    let ends = match look.system {
        System::Android => PAD,
        System::Iphone => 0.0,
    };
    let mut all = Vec::with_capacity(rows.len() * 2);
    for (at, one) in rows.into_iter().enumerate() {
        if at > 0 {
            let line = column([]).height(look.hair).fill(LINE).grow();
            all.push(row([
                column([]).width(from).stiff(),
                line,
                column([]).width(ends).stiff(),
            ]));
        }
        all.push(one);
    }
    let rows = column(all);
    let rows = match look.system {
        System::Android => {
            let edge = if card == RAISED { look.hair } else { 0.0 };
            rows.fill(card).border(edge, LINE).round(CARD).clip()
        }
        System::Iphone => rows,
    };
    column([rows]).pad_xy(MARGIN, 0.0)
}

/// Rows that each stand on a card of their own on Android, and together on
/// the iPhone, where no card is drawn.
pub fn apart(look: &Look, from: f32, rows: Vec<El<Do>>) -> El<Do> {
    match look.system {
        System::Iphone => group(look, from, rows),
        System::Android => column(rows.into_iter().map(|one| group(look, from, [one]))).gap(8.0),
    }
}

/// How far in the line between rows starts, under rows that are led by an
/// icon, and under those that are not.
pub const AFTER_LEAD: f32 = PAD + LEAD + BETWEEN;
pub const PLAIN: f32 = PAD;

/// A row of a group: what leads it, what it says, and what stands at its end.
/// Any of the three may be nothing.
#[track_caller]
pub fn line(look: &Look, lead: El<Do>, what: El<Do>, trail: El<Do>) -> El<Do> {
    line_in(look, PAD, lead, what, trail)
}

/// [`line`], its ends `inset` in from the group's.
#[track_caller]
pub fn line_in(look: &Look, inset: f32, lead: El<Do>, what: El<Do>, trail: El<Do>) -> El<Do> {
    let lead = match lead.is_nothing() {
        true => lead,
        false => middle(lead).width(LEAD).stiff(),
    };
    let trail = if trail.is_nothing() {
        trail
    } else {
        trail.stiff()
    };
    row([lead, what.grow(), trail])
        .gap(BETWEEN)
        .pad_xy(inset, 12.0)
        .least(0.0, look.grown(48.0))
}

/// A title, with a quieter line or two under it.
pub fn said(look: &Look, title: &str, set: Type, ink: Shade, under: Option<&str>) -> El<Do> {
    titled(title, set, ink, under, look.detail)
}

/// [`said`], what is under the title set as a note on it.
pub fn noted(look: &Look, title: &str, set: Type, ink: Shade, under: Option<&str>) -> El<Do> {
    titled(title, set, ink, under, look.caption)
}

fn titled(title: &str, set: Type, ink: Shade, under: Option<&str>, less: Type) -> El<Do> {
    let under = under.filter(|under| !under.is_empty());
    column([
        words(span(title.to_owned(), set, ink)),
        under.map_or_else(nothing, |under| {
            words(span(under.to_owned(), less, MUTED))
        }),
    ])
    .gap(2.0)
}

/// A row that names something and says what it is, with a chevron where it
/// opens something.
#[track_caller]
pub fn field(look: &Look, name: &str, value: &str, opens: bool) -> El<Do> {
    let (what, value) = valued(look, name, value, look.body);
    let end = row([
        value,
        match opens {
            true => chevron(look),
            false => nothing(),
        },
    ])
    .gap(6.0);
    line(look, nothing(), what, end)
}

/// A row with a switch at its end, which `under` says more of.
#[track_caller]
pub fn switched(look: &Look, name: &str, under: Option<&str>, on: bool, does: Offer<Do>) -> El<Do> {
    let what = noted(look, name, look.body, INK, under);
    let switch = switch(look, name, on, does);
    // Beside words read this large the switch leaves them a narrow column.
    if look.stacks() {
        let what = column([what, row([switch, space()])]).gap(8.0);
        return line(look, nothing(), what, nothing());
    }
    line(look, nothing(), what, switch)
}

/// One row of which one of several is picked, the whole of it pressed. `ink`
/// colours its name, which `under` says more of.
#[track_caller]
pub fn choice(
    look: &Look,
    name: &str,
    under: Option<&str>,
    ink: Shade,
    picked: bool,
    does: Offer<Do>,
) -> El<Do> {
    let set = match look.system {
        System::Android if picked => look.body.weight(SEMIBOLD),
        _ => look.body,
    };
    let what = said(look, name, set, ink, under);
    line(look, radio(look, picked), what, nothing())
        .held(HELD)
        .name(name.to_owned())
        .role(Role::RadioButton)
        .on(picked)
        .press(does)
}

/// A value at a row's end, or under its name where the person reads so large
/// that the two would not stand side by side.
pub fn valued(look: &Look, name: &str, value: &str, set: Type) -> (El<Do>, El<Do>) {
    let label = words(span(name.to_owned(), look.body, INK));
    let value = words(span(value.to_owned(), set, MUTED));
    match look.stacks() {
        true => (column([label, value]).gap(2.0), nothing()),
        false => (label, value.lines(1)),
    }
}

/// Says that a row opens something.
pub fn chevron(look: &Look) -> El<Do> {
    let chevron = |side| mark(icons::CHEVRON_RIGHT, side, FAINT);
    match look.system {
        System::Iphone => chevron(look.grown(16.0)),
        // Larger, and its ink ends where the rest of the row does: a third of
        // the drawing's side is blank after it.
        System::Android => {
            let side = look.grown(20.0);
            column([chevron(side)]).pads([0.0, -side / 3.0, 0.0, -side / 4.0])
        }
    }
}

/// A row that does one thing, said in the colour of what it does.
#[track_caller]
pub fn action(look: &Look, icon: Option<Drawing>, said: &str, ink: Shade) -> El<Do> {
    let lead = icon.map_or_else(nothing, |icon| mark(icon, look.grown(LEAD), ink));
    line(
        look,
        lead,
        words(span(said.to_owned(), look.body, ink)),
        nothing(),
    )
}

/// The page's own heading, on the iPhone. Android's bar says it.
pub fn heading(look: &Look, title: &str, under: Option<&str>) -> El<Do> {
    if look.system == System::Android {
        return nothing();
    }
    margin([said(look, title, look.title, INK, under)])
}

/// What the rows under it are, in capitals.
pub fn caps(look: &Look, said: &str) -> El<Do> {
    let set = look.caption.weight(SEMIBOLD);
    words(span(said.to_uppercase(), set, FAINT)).name(said.to_owned())
}

/// The same with something quieter at its other end, over a group.
pub fn section(look: &Look, said: &str, beside: Option<String>) -> El<Do> {
    let beside = beside.map_or_else(nothing, |beside| words(span(beside, look.caption, FAINT)));
    let both = match look.stacks() {
        true => column([caps(look, said), beside]).gap(2.0),
        false => row([caps(look, said).grow(), beside.lines(1).stiff()]).gap(8.0),
    };
    both.pad_xy(MARGIN, 0.0)
}

/// Something a swipe of a row shows, and does all the way.
pub struct Beside {
    pub name: &'static str,
    pub icon: Drawing,
    pub fill: Shade,
    pub does: Offer<Do>,
}

/// A row to be swiped, with what stands before it and after it: a button of
/// that colour on an iPhone, which says its name only to a screen reader, and
/// on Android what the row uncovers as it goes. What is hidden is not there.
pub fn swipes(look: &Look, row_of: El<Do>, before: Vec<Beside>, after: Vec<Beside>) -> El<Do> {
    let there = |all: Vec<Beside>, end: bool| {
        let all = all.into_iter().filter(|it| it.does != Offer::Hidden);
        all.map(|it| beside(look, it, end)).collect()
    };
    swiped(row_of, there(before, false), there(after, true))
}

fn beside(look: &Look, it: Beside, end: bool) -> El<Do> {
    let shown = match look.system {
        System::Iphone => {
            let ready = matches!(it.does, Offer::Ready(_));
            let fill = if ready { it.fill } else { FAINT };
            let icon = middle(mark(it.icon, 20.0, ON_ACCENT)).round(28.0);
            layers([icon.fill(fill).clip()])
                .width(78.0)
                .pad_xy(6.0, 8.0)
        }
        System::Android => {
            let icon = mark(it.icon, look.grown(20.0), MUTED).stiff();
            let said = words(span(it.name, look.detail, INK)).lines(1).stiff();
            let what = row([
                maybe(end.then_some(()), |()| space()),
                icon,
                said,
                maybe((!end).then_some(()), |()| space()),
            ]);
            what.gap(8.0).pad_xy(MARGIN, 0.0).fill(SUNKEN)
        }
    };
    shown.name(it.name).press(it.does)
}

/// What the rows under it are, in a phrase: "Ready to pair".
pub fn header(look: &Look, said: &str) -> El<Do> {
    let inset = match look.system {
        System::Iphone => MARGIN + 4.0,
        System::Android => MARGIN + PAD,
    };
    let set = look.detail.weight(SEMIBOLD);
    column([words(span(said.to_owned(), set, MUTED))]).pads([4.0, MARGIN, 0.0, inset])
}

/// A small word on a ground of its own at a row's end, to be pressed.
pub fn pill(look: &Look, said: &str) -> El<Do> {
    let word = words(span(said.to_owned(), look.detail.weight(SEMIBOLD), INK)).lines(1);
    middle(word)
        .height(look.grown(32.0).max(32.0))
        .pad_xy(14.0, 0.0)
        .round(look.grown(32.0) / 2.0)
        .fill(SUNKEN)
        .held(HELD)
}

/// A word to be pressed among words.
pub fn link(said: &str, set: Type) -> El<Do> {
    words(span(said.to_owned(), set.weight(MEDIUM), ACCENT))
        .lines(1)
        .pad_xy(4.0, 6.0)
        .round(6.0)
        .held(HELD)
        .name(said.to_owned())
        .stiff()
}

/// The dot that says something is new, or is under way.
pub fn dot(ink: Shade) -> El<Do> {
    column([]).size(8.0, 8.0).round(4.0).fill(ink).stiff()
}

/// An icon on a square of its own, over the middle of a sheet.
pub fn tile(look: &Look, icon: Drawing, ink: Shade) -> El<Do> {
    let side = look.grown(68.0).min(96.0);
    let tile = middle(mark(icon, side * 0.42, ink))
        .size(side, side)
        .round(side * 0.28)
        .fill(SUNKEN);
    layers([tile.side(Align::Middle)])
}

/// Words in the middle of the page's width.
pub fn centred(said: &str, set: Type, ink: Shade) -> El<Do> {
    words(span(said.to_owned(), set, ink)).lines_stand(Align::Middle)
}

/// Something under way, said with a dot, in the middle of the width.
pub fn waiting(look: &Look, said: &str) -> El<Do> {
    let set = look.detail.weight(SEMIBOLD);
    let words = words(span(said.to_owned(), set, MUTED));
    let line = row([dot(MUTED), words]).gap(8.0);
    column([line.side(Align::Middle)]).pads([12.0, 0.0, 4.0, 0.0])
}

/// A sheet's inside, or a page that asks for one thing: what it says down to
/// where the buttons are, which stay at the foot over the keyboard. Where the
/// text is so large that the foot would cover what is asked, it follows it
/// and scrolls with it instead.
#[track_caller]
pub fn asking(app: &FromApp, key: &str, content: Vec<El<Do>>, foot: Vec<El<Do>>) -> El<Do> {
    let [top, right, bottom, left] = app.around.clear();
    let content = column(content)
        .gap(12.0)
        .pads([top + 24.0, right + MARGIN, 16.0, left + MARGIN]);
    let foot = column(foot)
        .gap(10.0)
        .pads([0.0, right + MARGIN, bottom + 16.0, left + MARGIN]);
    if app.look.stacks() {
        let both = column([content, foot]);
        return scroll(key, both).fades(GROUND).grow_down();
    }
    column([scroll(key, content).fades(GROUND), foot]).grow_down()
}

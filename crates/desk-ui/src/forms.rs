//! Pages of facts and choices: groups of rows on cards, down a column.

use std::hash::Hash;

use gui::brush::Drawing;
use gui::el::{Align, El, Offer, column, layers, mark, maybe, nothing, row, scroll, space, words};
use gui::text::{Type, span};
use gui::window::accesskit::Role;

use crate::controls::line_across;
use crate::prose::COPIED;
use crate::theme::*;
use crate::{Do, icons, middle};

/// The widest a page of these is.
const WIDEST: f32 = 620.0;
/// From the edge of a card to what is in it.
const EDGE_IN: f32 = 14.0;

/// Read down, in the middle of its room. `key` is what the page is about:
/// another starts from its top.
#[track_caller]
pub fn page(key: impl Hash, parts: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    wide_page(key, WIDEST, parts)
}

/// The same, as wide as `widest`.
#[track_caller]
pub fn wide_page(key: impl Hash, widest: f32, parts: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    let parts = column(parts)
        .gap(26.0)
        .pads([24.0, GUTTER, 24.0, GUTTER])
        .grow()
        .most_width(widest + 2.0 * GUTTER)
        .side(Align::Middle);
    scroll(key, column([parts]))
}

#[track_caller]
pub fn heading(said: impl Into<String>) -> El<Do> {
    words(span(said.into(), HEADING.weight(SEMIBOLD), TEXT)).selects()
}

/// Rows on one card under a title, with a thin line between them, and a note
/// below where there is more to say.
#[track_caller]
pub fn group(title: &str, rows: impl IntoIterator<Item = El<Do>>, note: &str) -> El<Do> {
    let title = words(span(title.to_owned(), SMALL.weight(MEDIUM), SECONDARY));
    let note = maybe(Some(note).filter(|note| !note.is_empty()), |note| {
        column([aside(note)]).pads([2.0, 0.0, 0.0, 0.0])
    });
    column([title.lines(1).pad_xy(2.0, 0.0), card(rows), note]).gap(8.0)
}

/// Words beside a card, in line with its title.
#[track_caller]
pub fn aside(said: &str) -> El<Do> {
    column([words(span(said.to_owned(), SMALL, SECONDARY))]).pad_xy(2.0, 0.0)
}

#[track_caller]
pub fn card(rows: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    let mut shown = Vec::new();
    for row in rows.into_iter().filter(|row| !row.is_nothing()) {
        if !shown.is_empty() {
            shown.push(column([line_across()]).pads([0.0, 0.0, 0.0, EDGE_IN]));
        }
        shown.push(row);
    }
    column(shown)
        .fill(CARD)
        .border(1.0, LINE)
        .round(CARD_CORNER)
        .clip()
}

/// A row of a card: what it is of, and what is said or done about it at its
/// end.
#[track_caller]
pub fn line(said: El<Do>, end: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    let mut kids = vec![said, space().least(4.0, 0.0)];
    kids.extend(end);
    row(kids).gap(8.0).least(0.0, 36.0).pad_xy(EDGE_IN, 0.0)
}

/// A row of a card that says more under its name, with what it is set by at
/// its end.
#[track_caller]
pub fn noted(name: &str, note: &str, end: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    let note = maybe(Some(note).filter(|note| !note.is_empty()), |note| {
        words(span(note.to_owned(), SMALL, SECONDARY))
    });
    let said = column([words(span(name.to_owned(), BODY, TEXT)), note]);
    let mut kids = vec![said.gap(2.0).grow()];
    kids.extend(end);
    row(kids).gap(12.0).least(0.0, 44.0).pad_xy(EDGE_IN, 10.0)
}

/// A row with a picture before two lines of words, or before a field.
#[track_caller]
pub fn pictured(tile: El<Do>, said: El<Do>, end: El<Do>) -> El<Do> {
    row([tile, said.grow(), end])
        .gap(12.0)
        .pad_xy(EDGE_IN, 10.0)
}

/// A name over what more there is to say of it.
#[track_caller]
pub fn two_lines(name: impl Into<String>, more: impl Into<String>) -> El<Do> {
    column([
        words(span(name.into(), ROW.weight(MEDIUM), TEXT)).lines(1),
        words(span(more.into(), SMALL, SECONDARY)).lines(1),
    ])
    .gap(2.0)
}

/// A choice to make or leave, with what comes of it under its name.
#[track_caller]
pub fn tick(name: &str, detail: &str, on: bool, does: Offer<Do>) -> El<Do> {
    let fade = if does.ready().is_some() { 1.0 } else { 0.45 };
    let why = match &does {
        Offer::Off(why) => why.clone(),
        _ => String::new(),
    };
    let detail = match detail {
        "" => nothing(),
        detail => words(span(detail.to_owned(), SMALL, SECONDARY)),
    };
    row([
        column([check_square(on)])
            .pads([1.0, 0.0, 0.0, 0.0])
            .stiff(),
        column([words(span(name.to_owned(), BODY, TEXT)), detail]).gap(2.0),
    ])
    .gap(8.0)
    .cross(Align::Start)
    .side(Align::Start)
    .round(4.0)
    .fade(fade)
    .name(name)
    .help(why)
    .role(Role::CheckBox)
    .on(on)
    .press(does)
}

/// The box of a tick.
#[track_caller]
pub fn check_square(on: bool) -> El<Do> {
    let square = match on {
        true => middle(mark(icons::CHECK, 11.0, ON_PRIMARY)).fill(PRIMARY),
        false => layers([]).border(1.0, TEXT.alpha(77, 77)),
    };
    square.size(16.0, 16.0).round(4.0).stiff()
}

/// Words that lead somewhere, or do something small.
#[track_caller]
pub fn link(name: &str, set: Type, does: Offer<Do>) -> El<Do> {
    let fade = if does.ready().is_some() { 1.0 } else { 0.45 };
    let said = span(name.to_owned(), set, TEXT).under(QUATERNARY);
    words(said).lines(1).fade(fade).stiff().press(does)
}

/// Something to copy whole: an address, a command. It says for a moment that
/// it did.
#[track_caller]
pub fn copies(what: &str, name: &str) -> El<Do> {
    let icon = |icon: Drawing| middle(mark(icon, 16.0, SECONDARY)).size(BUTTON, BUTTON);
    layers([
        icon(icons::COPY).until_press(COPIED),
        icon(icons::CHECK).after_press(COPIED),
    ])
    .size(BUTTON, BUTTON)
    .stiff()
    .hover(HOVER)
    .held(PRESSED)
    .round(CONTROL)
    .name(name)
    .help(name)
    .press(Offer::Ready(Do::Copy(what.to_owned())))
}

/// A command to run elsewhere, on a ground of its own.
#[track_caller]
pub fn command(line: &str) -> El<Do> {
    row([
        words(span(line.to_owned(), SMALL_CODE, TEXT)).selects(),
        copies(line, "Copy command"),
    ])
    .gap(4.0)
    .pads([0.0, 0.0, 0.0, 8.0])
    .fill(INSET)
    .border(1.0, LINE)
    .round(CONTROL)
}

/// At the top of a sheet: what it asks, what comes of it, and `more` to
/// choose about it.
#[track_caller]
pub fn sheet_head(icon: Drawing, title: String, more: El<Do>, detail: String) -> El<Do> {
    let tile = middle(mark(icon, 18.0, SECONDARY))
        .size(36.0, 36.0)
        .round(CONTROL)
        .fill(QUIET)
        .stiff();
    let said = column([
        words(span(title, READING.weight(SEMIBOLD), TEXT)),
        words(span(detail, BODY, SECONDARY)),
    ]);
    row([tile, column([said.gap(6.0), more]).gap(14.0).grow()])
        .gap(14.0)
        .cross(Align::Start)
}

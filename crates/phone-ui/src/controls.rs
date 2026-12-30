//! What is pressed on a page, at a phone's sizes. Nothing here is larger than
//! it looks for the sake of a finger: the toolkit takes a press a little
//! beside a small control for its own.

use std::time::Duration;

use app_core::FieldId;
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{
    Align, El, Offer, by_hand, column, hosted, layers, mark, maybe, nothing, row, words,
};
use gui::geom::rect;
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::look::{MEDIUM, SEMIBOLD};
use ui_parts::{icons, middle};

use crate::does::Do;
use crate::fields::number;
use crate::look::*;

/// How large a round button is.
pub const ROUND: f32 = 34.0;
/// As large as the icon alone on a button grows: any larger and it lies over
/// what is beside the button.
const ICON: f32 = 30.0;

/// What is docked at an end of the page on a ground of its own. Its outline
/// is enough: only what floats has a [shadow](Look::floating).
pub fn panel(look: &Look, what: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    column(what)
        .fill(RAISED)
        .border(look.hair, LINE)
        .round(PANEL)
}

/// How loud a button is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// The one to press.
    First,
    Beside,
    /// What it does is not taken back.
    Undoes,
    /// The same, and it is the one to press.
    Destroys,
}

/// A button with a word on it. It is as wide as its word, or as it is told
/// to be with [`El::grow`].
pub fn button(look: &Look, said: &str, tone: Tone, does: Offer<Do>) -> El<Do> {
    if matches!(does, Offer::Hidden) {
        return nothing();
    }
    let ready = matches!(does, Offer::Ready(_));
    let ink = match (tone, ready) {
        (_, false) => FAINT,
        (Tone::First, _) => GROUND,
        (Tone::Destroys, _) => ON_ACCENT,
        (Tone::Beside, _) => INK,
        (Tone::Undoes, _) => FAILURE,
    };
    let word = words(span(said.to_owned(), look.body.weight(SEMIBOLD), ink))
        .lines(2)
        .lines_stand(Align::Middle);
    let shown = middle(word)
        .least(0.0, look.grown(44.0).max(44.0))
        .pad_xy(10.0, 8.0)
        .round(13.0);
    let shown = match (tone, ready) {
        (Tone::First, true) => shown.fill(INK).held(INK.alpha(200, 200)),
        (Tone::Destroys, true) => shown.fill(FAILURE).held(FAILURE.alpha(200, 200)),
        (Tone::First | Tone::Destroys, false) => shown.fill(SUNKEN),
        _ => shown.border(1.0, LINE).held(HELD),
    };
    shown.press(does)
}

/// A round button that is an icon alone.
pub fn round(look: &Look, name: &str, icon: El<Do>, fill: Shade) -> El<Do> {
    let side = look.grown(ROUND).clamp(ROUND, 52.0);
    middle(icon)
        .size(side, side)
        .stiff()
        .round(side / 2.0)
        .fill(fill)
        .held(HELD)
        .name(name)
}

/// An icon that is pressed, with nothing around it.
pub fn icon_button(
    look: &Look,
    icon: Drawing,
    name: &str,
    [wide, tall]: [f32; 2],
    does: Offer<Do>,
) -> El<Do> {
    let ink = match does {
        Offer::Hidden => return nothing(),
        Offer::Off(_) => FAINT,
        Offer::Ready(_) => MUTED,
    };
    // Side by side, each still has the room a finger needs.
    let [wide, tall] = [wide, tall].map(|side| side.max(look.least()));
    middle(mark(icon, look.grown(21.0).min(ICON), ink))
        .size(wide, tall)
        .stiff()
        .round(CONTROL)
        .held(HELD)
        .name(name)
        .press(does)
}

/// Puts away what it stands beside.
pub fn cross(look: &Look, name: &str, does: Offer<Do>) -> El<Do> {
    if matches!(does, Offer::Hidden) {
        return nothing();
    }
    middle(mark(icons::X, look.grown(13.0).min(20.0), MUTED))
        .size(24.0, 24.0)
        .stiff()
        .round(12.0)
        .held(HELD)
        .name(name)
        .press(does)
}

/// Buttons side by side, each as wide as the next, or one under another where
/// one's word needs more room than that.
pub fn buttons(look: &Look, all: Vec<El<Do>>) -> El<Do> {
    side_by_side(look, all, false)
}

/// [`buttons`] of which the last is the one to press: at the end of the row,
/// and on top where they stand one under another.
pub fn answers(look: &Look, all: Vec<El<Do>>) -> El<Do> {
    side_by_side(look, all, true)
}

fn side_by_side(look: &Look, all: Vec<El<Do>>, last_on_top: bool) -> El<Do> {
    const GAP: f32 = 10.0;
    let all: Vec<_> = all.into_iter().filter(|one| !one.is_nothing()).collect();
    if all.is_empty() {
        return nothing();
    }
    let stacks = look.stacks();
    by_hand(all, move |room| {
        let count = room.count();
        let each = (room.width - GAP * (count - 1) as f32) / count as f32;
        let stacks = stacks || (0..count).any(|one| room.natural(one) > each);
        let (wide, across) = match stacks {
            true => (room.width, 0.0),
            false => (each, each + GAP),
        };
        let (mut y, mut tall) = (0.0, 0.0_f32);
        for at in 0..count {
            let one = match stacks && last_on_top {
                true => count - 1 - at,
                false => at,
            };
            let height = room.height_at(one, wide);
            room.put(one, rect(across * one as f32, y, wide, height));
            if stacks {
                y += height + GAP;
            }
            tall = tall.max(height);
        }
        if stacks { y - GAP } else { tall }
    })
}

/// Turns on what `name` says, which stands beside it.
pub fn switch(look: &Look, name: &str, on: bool, does: Offer<Do>) -> El<Do> {
    const MOVES: Duration = Duration::from_millis(180);
    let ready = matches!(does, Offer::Ready(_));
    // How large it is, how far in the knob stands, and how large that is off
    // and on.
    let ([wide, tall], edge, off, knob_on) = match look.system {
        System::Iphone => ([64.0, 28.0], 2.0, [39.0, 24.0], [39.0, 24.0]),
        System::Android => ([52.0, 32.0], 4.0, [16.0, 16.0], [24.0, 24.0]),
    };
    let knob = if on { knob_on } else { off };
    let past = match (on, look.system) {
        (true, _) => wide - knob[0] - edge,
        (false, System::Iphone) => edge,
        (false, System::Android) => 8.0,
    };
    let shade = match (on, look.system) {
        (true, _) => GROUND,
        (false, System::Android) => FAINT,
        (false, System::Iphone) => ON_ACCENT,
    };
    let knob = layers([])
        .size(knob[0], knob[1])
        .round(knob[1] / 2.0)
        .fill(shade);
    let track = row([layers([]).width(past).eases(MOVES), knob])
        .size(wide, tall)
        .stiff()
        .round(tall / 2.0);
    let track = match (on, look.system) {
        (true, _) => track.fill(INK),
        (false, System::Iphone) => track.fill(FAINT.alpha(140, 140)),
        (false, System::Android) => track.fill(SUNKEN).border(2.0, LINE),
    };
    track
        .fade(if ready { 1.0 } else { 0.5 })
        .name(name)
        .role(Role::Switch)
        .on(on)
        .press(does)
}

/// Something more that what is about to be done can do, on or off: a switch
/// after its words on the iPhone, a box before them on Android.
pub fn tick(look: &Look, said: &str, under: &str, on: bool, does: Offer<Do>) -> El<Do> {
    let set = |said: &str, set, ink| words(span(said.to_owned(), set, ink));
    let more = maybe(Some(under).filter(|it| !it.is_empty()), |under| {
        set(under, look.caption, MUTED)
    });
    let what = column([set(said, look.body, INK), more]).gap(2.0);
    match look.system {
        // The switch says both, as the box's row does.
        System::Iphone => row([
            what.unsaid().grow(),
            switch(look, said, on, does).help(under),
        ])
        .gap(12.0),
        System::Android => {
            let side = look.grown(19.0);
            let square = if on {
                let check = mark(icons::CHECK, side - 4.0, GROUND);
                middle(check).fill(INK)
            } else {
                column([]).border(2.0, FAINT)
            };
            let square = square.size(side, side).round(4.0).stiff();
            row([square, what.grow()])
                .gap(12.0)
                .pad_xy(0.0, 6.0)
                .round(CONTROL)
                .held(HELD)
                .name(said.to_owned())
                .role(Role::CheckBox)
                .on(on)
                .press(does)
        }
    }
}

/// Whether this one of several is the one picked: a mark for the row that
/// is pressed.
pub fn radio(look: &Look, picked: bool) -> El<Do> {
    let side = look.grown(18.0);
    let ring = column([]).size(side, side).round(side / 2.0).stiff();
    let shade = if picked { INK } else { FAINT };
    let ring = ring.border(2.0, shade);
    match picked {
        true => {
            let inner = side - 8.0;
            let dot = column([]).size(inner, inner).round(inner / 2.0).fill(shade);
            layers([ring, middle(dot)]).size(side, side).stiff()
        }
        false => ring,
    }
}

/// One of two or three, side by side; `name` says what they are of.
pub fn segmented<'a>(
    look: &Look,
    name: &str,
    choices: impl IntoIterator<Item = (&'a str, bool, Offer<Do>)>,
) -> El<Do> {
    picker(look, name, choices, (THUMB, INK))
}

/// [`segmented`] for the end of a row, the one picked marked in ink: a white
/// thumb that small is lost among the rows around it.
pub fn pills<'a>(
    look: &Look,
    name: &str,
    choices: impl IntoIterator<Item = (&'a str, bool, Offer<Do>)>,
) -> El<Do> {
    picker(look, name, choices, (INK, GROUND))
}

fn picker<'a>(
    look: &Look,
    name: &str,
    choices: impl IntoIterator<Item = (&'a str, bool, Offer<Do>)>,
    (thumb, on_thumb): (Shade, Shade),
) -> El<Do> {
    const INSIDE: f32 = 2.0;
    let tall = look.grown(36.0);
    let round = tall / 2.0;
    let stacks = look.stacks();
    let choices = choices.into_iter().map(|(said, picked, does)| {
        let ink = if picked { on_thumb } else { INK };
        let word = span(said.to_owned(), look.detail.weight(MEDIUM), ink);
        let one = middle(words(word).lines(2).lines_stand(Align::Middle))
            .least(0.0, tall - 2.0 * INSIDE)
            .round(round - INSIDE)
            .name(said)
            .role(Role::RadioButton)
            .on(picked);
        let one = if picked { one.fill(thumb) } else { one };
        one.press(does).grow()
    });
    let choices: Vec<_> = choices.collect();
    let choices = if stacks {
        column(choices)
    } else {
        row(choices)
    };
    choices
        .pad(INSIDE)
        .fill(SUNKEN)
        .round(round)
        .role(Role::RadioGroup)
        .name(name)
}

/// Where words to search for are written, with the way out before them where
/// the search is one the person opened, and what clears them. One just
/// `opened` takes the keyboard.
pub fn search_field(
    look: &Look,
    field: &FieldId,
    opened: bool,
    out: Offer<Do>,
    clears: Offer<Do>,
) -> El<Do> {
    let number = number(field);
    let lead = match out {
        Offer::Hidden => middle(mark(icons::SEARCH, look.grown(18.0), MUTED))
            .least(40.0, 44.0)
            .pad_xy(8.0, 0.0),
        out => icon_button(look, icons::ARROW_LEFT, "Close Search", [44.0, 44.0], out),
    };
    row([
        lead.stiff(),
        hosted(number)
            .least(0.0, look.grown(22.0))
            .takes_keys(opened.then_some(number))
            .grow(),
        icon_button(look, icons::X, "Clear Search", [44.0, 44.0], clears),
    ])
    .gap(4.0)
    .least(0.0, look.grown(48.0))
    .pad_xy(2.0, 0.0)
    .fill(RAISED)
    .border(1.0, LINE)
    .round(CONTROL)
}

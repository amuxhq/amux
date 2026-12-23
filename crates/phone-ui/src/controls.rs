//! What is pressed on a page, at a phone's sizes. Nothing here is larger than
//! it looks for the sake of a finger: the toolkit takes a press a little
//! beside a small control for its own.

use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{El, Offer, column, mark, nothing, words};
use gui::text::span;
use ui_parts::look::SEMIBOLD;
use ui_parts::{icons, middle};

use crate::does::Do;
use crate::look::*;

/// How large a round button is.
pub const ROUND: f32 = 34.0;

/// What stands over the page on a ground of its own.
pub fn panel(look: &Look, what: impl IntoIterator<Item = El<Do>>) -> El<Do> {
    let panel = column(what)
        .fill(RAISED)
        .border(look.hair, LINE)
        .round(PANEL);
    match look.floating() {
        Some(shadow) => panel.shadow(shadow),
        None => panel,
    }
}

/// How loud a button is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// The one to press.
    First,
    Beside,
    /// What it does is not taken back.
    Undoes,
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
        (Tone::Beside, _) => INK,
        (Tone::Undoes, _) => REMOVED,
    };
    let word = words(span(said.to_owned(), look.body.weight(SEMIBOLD), ink)).lines(1);
    let shown = middle(word)
        .height(look.grown(44.0).max(44.0))
        .pad_xy(16.0, 0.0)
        .round(14.0);
    let shown = match (tone, ready) {
        (Tone::First, true) => shown.fill(INK).held(INK.alpha(200, 200)),
        (Tone::First, false) => shown.fill(WELL),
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
    middle(mark(icon, look.grown(21.0), ink))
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
    middle(mark(icons::X, look.grown(13.0), MUTED))
        .size(24.0, 24.0)
        .stiff()
        .round(12.0)
        .held(HELD)
        .name(name)
        .press(does)
}

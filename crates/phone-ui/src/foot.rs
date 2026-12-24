//! What floats over the end of a page that is read: a bar with the one thing
//! to do next, or something being written.

use gui::brush::Drawing;
use gui::el::{Align, El, Offer, by_hand, column, mark, nothing, row, words};
use gui::geom::rect;
use gui::text::span;
use ui_parts::{icons, middle};

use crate::FromApp;
use crate::controls::{Tone, button, icon_button, panel};
use crate::does::Do;
use crate::look::*;

/// Between what floats and what is under it.
const UNDER: f32 = 8.0;

/// How tall a bar at the foot is.
fn tall(look: &Look) -> f32 {
    look.grown(match look.system {
        System::Iphone => 50.0,
        System::Android => 56.0,
    })
}

/// A page with these over its end, one under another. It is given how far in
/// from its sides nothing covers what is read. Where one writes at the foot
/// the page ends there: under it is the keyboard, and what is written about
/// is to stay in sight.
pub fn over_foot(
    app: &FromApp,
    foot: impl IntoIterator<Item = Option<El<Do>>>,
    writes: bool,
    page: impl FnOnce([f32; 4]) -> El<Do>,
) -> El<Do> {
    let [top, right, bottom, left] = app.around.clear();
    let foot: Vec<_> = foot.into_iter().flatten().collect();
    let covers = match (foot.is_empty(), writes) {
        (true, _) => bottom + MARGIN,
        (_, true) => UNDER,
        (_, false) if app.look.stacks() => bottom + 2.0 * UNDER + 2.0 * tall(app.look),
        (_, false) => bottom + 2.0 * UNDER + tall(app.look),
    };
    let page = page([top, right, covers, left]);
    let foot = column(foot).gap(UNDER);
    by_hand([page, foot], move |room| {
        let Some(height) = room.height else {
            return 0.0;
        };
        let wide = room.width - left - right - 2.0 * MARGIN;
        let ends = height - bottom - UNDER;
        let foot = room.height_at(1, wide).min(ends - top);
        let page = if writes { ends - foot } else { height };
        room.put(0, rect(0.0, 0.0, room.width, page));
        room.put(1, rect(left + MARGIN, ends - foot, wide, foot));
        height
    })
    .grow()
}

/// Something on a ground of its own at the foot, one bar tall.
pub fn floats(look: &Look, what: El<Do>) -> El<Do> {
    let tall = tall(look);
    let bar = what
        .height(tall)
        .fill(RAISED)
        .border(look.hair, LINE)
        .round(tall / 2.0);
    match look.floating() {
        Some(shadow) => bar.shadow(shadow),
        None => bar,
    }
}

/// What a bar is about: how much there is of what, which the iPhone has an
/// icon for.
pub fn about(look: &Look, icon: Drawing, said: String) -> El<Do> {
    let icon = match look.system {
        System::Iphone => mark(icon, look.grown(20.0), ACCENT).stiff(),
        System::Android => nothing(),
    };
    let said = words(span(said, look.body, MUTED)).lines(1);
    row([icon, said]).gap(10.0).pads([0.0, 0.0, 0.0, 16.0])
}

/// What it is about, and the button for it.
#[track_caller]
pub fn bar(
    look: &Look,
    about: impl IntoIterator<Item = El<Do>>,
    name: &str,
    does: Offer<Do>,
) -> El<Do> {
    const EDGE: f32 = 5.0;
    let inside = tall(look) - 2.0 * EDGE;
    let button = button(look, name, Tone::First, does)
        .height(inside)
        .round(inside / 2.0);
    let about = row(about).gap(6.0).grow();
    if look.stacks() {
        return panel(
            look,
            [column([about, button]).pads([EDGE, EDGE, EDGE, EDGE])],
        );
    }
    let bar = row([about, button.stiff()]).gap(8.0);
    floats(look, bar.pads([0.0, EDGE, 0.0, EDGE]))
}

/// A bar that is one button.
#[track_caller]
pub fn whole_bar(look: &Look, name: &str, does: Offer<Do>) -> El<Do> {
    let button = button(look, name, Tone::Beside, does);
    floats(look, button.border(0.0, LINE).pad(0.0))
}

/// Shuts what it stands in.
pub fn shuts(look: &Look, name: &str, does: Offer<Do>) -> El<Do> {
    icon_button(look, icons::X, name, [44.0, 44.0], does)
}

/// Sends what is written beside it, or keeps it where it is changed.
pub fn send(look: &Look, name: &str, changes: bool, does: Offer<Do>) -> El<Do> {
    let ready = matches!(does, Offer::Ready(_));
    let icon = if changes {
        icons::CHECK
    } else {
        icons::ARROW_UP
    };
    let (fill, ink) = if ready {
        (INK, GROUND)
    } else {
        (SUNKEN, FAINT)
    };
    let side = look.grown(36.0).clamp(36.0, 52.0);
    let send = middle(mark(icon, side * 0.55, ink))
        .size(side, side)
        .stiff()
        .round(side / 2.0)
        .fill(fill)
        .name(name)
        .level(Align::End);
    match ready {
        true => send.held(INK.alpha(200, 200)).press(does),
        false => send.press(does),
    }
}

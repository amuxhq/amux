//! Small pictures that say whose something is: a repository's tile, a
//! program's, a device's.

use app_core::Repository;
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{El, mark, words};
use gui::text::span;

use crate::look::{BOLD, Look, SEMIBOLD};
use crate::marks::provider_mark;
use crate::{icons, middle};

/// A repository by the ends of its name on its own colour; outside one, a
/// folder, or the agent another agent's program runs.
#[track_caller]
pub fn tile<A>(look: &Look, repository: Option<&Repository>, native: bool, side: f32) -> El<A> {
    let shown = match repository {
        Some(repository) => middle(words(span(
            repository.mark.to_uppercase(),
            look.small.weight(BOLD).sized((side / 2.0).max(7.0)),
            Shade::hex(0xFFFFFF, 0xFFFFFF),
        )))
        .fill(Shade::hex(repository.colour, repository.colour)),
        None => middle(mark(
            if native { icons::AGENT } else { icons::FOLDER },
            side / 2.0,
            look.secondary,
        ))
        .fill(look.well),
    };
    shown.size(side, side).round(side / 4.0).stiff().aside()
}

/// A provider's mark on a plain tile, or its initial.
#[track_caller]
pub fn provider_tile<A>(look: &Look, provider: &str, name: &str, side: f32) -> El<A> {
    let initial = || initial(look, name, side, look.secondary);
    let shown = provider_mark(provider, side * 0.57, look.text).unwrap_or_else(initial);
    middle(shown)
        .size(side, side)
        .round(side * 0.3)
        .fill(look.inset)
        .border(1.0, look.line)
        .stiff()
}

/// A kind of device on a plain tile.
#[track_caller]
pub fn device_tile<A>(look: &Look, icon: Drawing, side: f32) -> El<A> {
    middle(mark(icon, side * 0.56, look.secondary))
        .size(side, side)
        .round(side * 0.3)
        .fill(look.inset)
        .border(1.0, look.line)
        .stiff()
}

/// Whose something is, by the first letter of their name, for a mark this
/// large around it.
pub fn initial<A>(look: &Look, name: &str, side: f32, ink: Shade) -> El<A> {
    let first = name.chars().next().unwrap_or('?');
    let set = look.small.weight(SEMIBOLD).sized(side * 0.42);
    words(span(first.to_uppercase().to_string(), set, ink))
}

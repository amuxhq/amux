//! Small pictures that say whose something is: a repository's tile, a
//! person's face.

use std::sync::Arc;

use app_core::Repository;
use gui::brush::Drawing;
use gui::color::Shade;
use gui::el::{El, mark, picture, words};
use gui::paint::Pixels;
use gui::text::span;

use crate::marks::provider_mark;
use crate::theme::*;
use crate::{Do, icons, middle};

/// A repository by the ends of its name on its own colour; outside one, a
/// folder, or the agent another agent's program runs.
#[track_caller]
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
    shown.size(side, side).round(side / 4.0).stiff().aside()
}

/// A provider's mark on a plain tile, or its initial.
#[track_caller]
pub fn provider_tile(provider: &str, name: &str, side: f32) -> El<Do> {
    let initial = || initial(name, side, SECONDARY);
    let shown = provider_mark(provider, side * 0.57, TEXT).unwrap_or_else(initial);
    middle(shown)
        .size(side, side)
        .round(side * 0.3)
        .fill(WELL)
        .border(1.0, LINE)
        .stiff()
}

/// A kind of device on a plain tile.
#[track_caller]
pub fn device_tile(icon: Drawing, side: f32) -> El<Do> {
    middle(mark(icon, side * 0.56, SECONDARY))
        .size(side, side)
        .round(side * 0.3)
        .fill(WELL)
        .border(1.0, LINE)
        .stiff()
}

/// Whose account it is, by its picture, or the first letter of their name
/// where there is none.
#[track_caller]
pub fn face(name: &str, shows: Option<&Arc<Pixels>>, side: f32) -> El<Do> {
    let shown = match shows {
        Some(pixels) => {
            let (wide, tall) = (pixels.width as f32, pixels.height as f32);
            let scale = side / wide.min(tall);
            picture(pixels.clone()).size(wide * scale, tall * scale)
        }
        None => initial(name, side, TEXT),
    };
    middle(shown)
        .clip()
        .size(side, side)
        .round(side / 2.0)
        .fill(RAISED)
        .border(1.0, LINE)
        .stiff()
}

fn initial(name: &str, side: f32, ink: Shade) -> El<Do> {
    let first = name.chars().next().unwrap_or('?');
    let set = BODY.weight(SEMIBOLD).sized(side * 0.42);
    words(span(first.to_uppercase().to_string(), set, ink))
}

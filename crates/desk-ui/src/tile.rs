//! Small pictures that say whose something is, as this app has them.

use std::sync::Arc;

use app_core::Repository;
use gui::brush::Drawing;
use gui::el::{El, picture};
use gui::paint::Pixels;
use ui_parts::tile::{self as parts, initial};

use crate::theme::*;
use crate::{Do, middle};

#[track_caller]
pub fn tile(repository: Option<&Repository>, native: bool, side: f32) -> El<Do> {
    parts::tile(&LOOK, repository, native, side)
}

#[track_caller]
pub fn provider_tile(provider: &str, name: &str, side: f32) -> El<Do> {
    parts::provider_tile(&LOOK, provider, name, side)
}

#[track_caller]
pub fn device_tile(icon: Drawing, side: f32) -> El<Do> {
    parts::device_tile(&LOOK, icon, side)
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
        None => initial(&LOOK, name, side, TEXT),
    };
    middle(shown)
        .clip()
        .size(side, side)
        .round(side / 2.0)
        .fill(RAISED)
        .border(1.0, LINE)
        .stiff()
}

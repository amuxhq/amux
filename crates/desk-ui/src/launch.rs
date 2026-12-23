//! The window before amux answers: the app's icon over a line saying what is
//! under way, or why amux cannot be reached and a way to try again.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use gui::el::{Align, El, Offer, column, layers, picture, row, words};
use gui::paint::Pixels;
use gui::text::span;

use crate::pictures::{Read, read};
use crate::theme::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Launch {
    Installing,
    Attaching,
    Failed(String),
}

/// The app's icon, as a PNG file.
pub const ICON_FILE: &[u8] = include_bytes!("../icon/128@2x.png");

pub fn app_icon() -> Arc<Pixels> {
    static ICON: LazyLock<Arc<Pixels>> = LazyLock::new(|| match read(ICON_FILE, 256) {
        Read::Picture(pixels) => pixels,
        _ => panic!("the app's own icon is a picture"),
    });
    ICON.clone()
}

/// `restart` starts a newer app that is here to take this one's place: where
/// amux cannot be reached, that may be what helps.
pub fn launch<A: Clone + 'static>(state: &Launch, again: A, restart: Offer<A>) -> El<A> {
    let says = match state {
        Launch::Installing => doing("Setting up amux…"),
        Launch::Attaching => doing("Connecting…"),
        Launch::Failed(why) => failed(why, again, restart),
    };
    let middle = column([picture(app_icon()).size(64.0, 64.0), says])
        .gap(14.0)
        .cross(Align::Middle)
        .most_width(440.0)
        .side(Align::Middle)
        .level(Align::Middle);
    column([
        row([]).height(TITLE_ROW).moves_window(),
        // A little above the middle, where the eye expects it.
        layers([middle])
            .grow_down()
            .pads([0.0, GUTTER, 48.0, GUTTER]),
    ])
    .fill(CONTENT)
}

fn doing<A>(what: &str) -> El<A> {
    let dot = column([])
        .size(6.0, 6.0)
        .round(3.0)
        .fill(SECONDARY)
        .breathes(Duration::from_millis(1600));
    row([dot, words(span(what.to_owned(), BODY, SECONDARY))])
        .gap(8.0)
        .cross(Align::Middle)
}

fn failed<A: Clone + 'static>(why: &str, again: A, restart: Offer<A>) -> El<A> {
    let button = |name: &'static str, fill, ink, does| {
        row([words(span(name, BODY.weight(MEDIUM), ink))])
            .pad_xy(14.0, 7.0)
            .round(CONTROL)
            .fill(fill)
            .press(does)
            .name(name)
    };
    let again = button("Try Again", PRIMARY, ON_PRIMARY, Offer::Ready(again));
    let restart = button("Restart to Finish Updating", QUIET, TEXT, restart);
    column([
        words(span("amux isn’t running", HEADING.weight(SEMIBOLD), TEXT)),
        words(span(why.to_owned(), BODY, SECONDARY)).lines(12),
        row([again, restart]).gap(8.0).side(Align::Middle),
    ])
    .gap(12.0)
    .cross(Align::Middle)
}

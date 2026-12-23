//! A pairing in front of the person, from reaching the device to how it
//! ended.

use std::time::Duration;

use app_core::devices::{AskView, Others, PairingStage, PairingView};
use app_core::name_taken_words;
use gui::el::{Align, El, column, layers, maybe, nothing, row, words};
use gui::text::{Type, span};
use gui::window::Key;

use crate::Do;
use crate::controls::{Tone, button};
use crate::forms::tick;
use crate::theme::*;
use crate::tile::device_tile;
use crate::words::{device, devices as said, offer};

pub fn pairing_page(pairing: &PairingView) -> El<Do> {
    let name = device(&pairing.name);
    let title = |said: String| centred(said, HEADING.weight(SEMIBOLD));
    let away = |name: &str| button(name, Tone::Quiet, offer(&pairing.put_away)).key(Key::Escape);
    let nothing_there = || {
        let said = format!("Nothing on {name}? Open amux there.");
        words(span(said, SMALL, TERTIARY))
    };
    let shown = match &pairing.stage {
        PairingStage::Asking => vec![
            title(format!("Connecting to {name}")),
            under_way("Getting a number to compare".to_owned()),
            away("Cancel"),
        ],
        PairingStage::Compare {
            number: shown,
            others,
            yes,
            no,
        } => vec![
            title(format!("Pairing with {name}")),
            maybe(shown.as_ref(), |it| number(it, NUMBER)),
            compare(name),
            asked_others(others),
            row([
                button("They Match", Tone::Primary, offer(yes)),
                button("Cancel", Tone::Quiet, offer(no)).key(Key::Escape),
            ])
            .gap(8.0),
            nothing_there(),
        ],
        PairingStage::Waiting { number: shown } => vec![
            title(format!("Pairing with {name}")),
            maybe(shown.as_ref(), |it| number(it, NUMBER)),
            waits_for(name),
            away("Cancel"),
            nothing_there(),
        ],
        PairingStage::Asked(ask) => asked(ask),
        PairingStage::Paired => vec![
            title(said::paired(name, &[])),
            maybe(pairing.name_taken.then_some(name), |name| {
                centred(name_taken_words(name), BODY)
                    .selects()
                    .most_width(380.0)
            }),
            button("Done", Tone::Primary, offer(&pairing.put_away)).key(Key::Enter),
        ],
        PairingStage::Ended {
            why,
            try_again,
            get_pro,
            add_over_ssh,
        } => vec![
            centred(said::ended(why, name), READING)
                .selects()
                .most_width(380.0),
            row([
                button("Get Pro", Tone::Primary, offer(get_pro)),
                button("Try Again", Tone::Primary, offer(try_again)),
                button("Add over SSH", Tone::Quiet, offer(add_over_ssh)),
                away("Back"),
            ])
            .gap(8.0),
        ],
    };
    let tile = device_tile(said::icon(pairing.platform), 56.0);
    let shown = column([tile].into_iter().chain(shown))
        .gap(16.0)
        .cross(Align::Middle)
        .pad(GUTTER)
        .side(Align::Middle)
        .level(Align::Middle);
    layers([shown]).grow_down()
}

/// The question a device asks this one, as a pairing begun here asks it.
fn asked(ask: &AskView) -> Vec<El<Do>> {
    let name = device(&ask.name);
    let title = centred(format!("{name} wants to pair"), HEADING.weight(SEMIBOLD));
    let mut shown = vec![title, number(&ask.number, NUMBER), compare(name)];
    match ask.waiting {
        true => shown.push(waits_for(name)),
        false => shown.extend([
            asked_others(&ask.others),
            row([
                button("They Match", Tone::Primary, offer(&ask.yes)),
                button("Not Now", Tone::Quiet, offer(&ask.no)),
            ])
            .gap(8.0),
        ]),
    }
    shown
}

fn centred(said: String, set: Type) -> El<Do> {
    words(span(said, set, TEXT)).lines_stand(Align::Middle)
}

fn compare(name: &str) -> El<Do> {
    let said = format!("Does {name} show the same number?\nConfirm on both.");
    centred(said, READING)
}

/// The number both devices show.
pub fn number(digits: &str, set: Type) -> El<Do> {
    words(span(digits.to_owned(), set.weight(SEMIBOLD), TEXT))
        .lines(1)
        .selects()
        .name(said::spoken(digits))
}

pub fn waits_for(name: &str) -> El<Do> {
    under_way(format!("Waiting for {name}"))
}

pub fn under_way(said: String) -> El<Do> {
    let dot = column([])
        .size(7.0, 7.0)
        .round(3.5)
        .fill(ACCENT)
        .breathes(Duration::from_millis(1600));
    row([dot, words(span(said, SMALL, SECONDARY))]).gap(8.0)
}

/// Whether the person's other devices pair with it too, where there are any.
pub fn asked_others(others: &Others) -> El<Do> {
    ticks_others(
        false,
        &others.names,
        others.on,
        [&others.turn_on, &others.turn_off],
    )
}

pub fn ticks_others(
    unpair: bool,
    names: &[String],
    on: bool,
    [turn_on, turn_off]: [&app_core::Offer; 2],
) -> El<Do> {
    if names.is_empty() {
        return nothing();
    }
    let (does, when) = said::others(unpair, names);
    tick(&does, &when, on, offer(if on { turn_off } else { turn_on }))
}

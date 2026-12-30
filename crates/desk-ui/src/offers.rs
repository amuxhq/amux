//! What setting up offers once it is over, at the foot of the list of
//! agents: to finish what was put off, where the first agent a phone started
//! came from, and what to try next.

use std::time::Duration;

use app_core::setup::SetupFinish;
use app_core::{HomeCard, SetupStep};
use app_desk::DeskScreen;
use gui::color::Shade;
use gui::el::{Align, El, Offer, column, layers, mark, maybe, nothing, picture, row, words};
use gui::text::span;
use ui_parts::pictures::app_icon;

use crate::controls::{Controls, Tone, button};
use crate::theme::*;
use crate::words::offer;
use crate::{Do, icons, middle};

/// A card has its picture where the list is this tall, and has room for a
/// few agents above it.
const PICTURED: f32 = 560.0;

pub fn home_offers(desk: &DeskScreen, tall: f32) -> El<Do> {
    let Some(setup) = &desk.pages.setup else {
        return nothing();
    };
    let home = &setup.home;
    let account = desk.pages.account.as_ref();
    let trial = account.map_or(Offer::Hidden, |it| offer(&it.account.get_pro));
    let started = home.started.as_ref().map(|started| {
        let said = format!("Started from {}", started.device);
        words(span(said, SMALL, SECONDARY)).pad_xy(10.0, 0.0)
    });
    // The trial comes last, and is what shows once it is offered, so leaving
    // the phone's alone never keeps it away.
    let card = home.cards.last().map(|it| {
        let card = card(&it.card, tall >= PICTURED, trial, offer(&it.dismiss));
        card.id(matches!(it.card, HomeCard::Trial { .. }))
            .comes_and_goes(Duration::from_millis(200))
    });
    let shown: Vec<_> = [home.finish.as_ref().map(finish), started, card]
        .into_iter()
        .flatten()
        .collect();
    // Kept when empty, so the last card to go still has somewhere to fade.
    column(shown).gap(8.0)
}

/// Until the steps left are done or it is put away: a row as any other, with
/// its way out under the pointer.
fn finish(it: &SetupFinish) -> El<Do> {
    let left = it.steps.iter().map(|step| step_left(*step));
    let mut left = left.collect::<Vec<_>>().join(", ");
    if let Some(first) = left.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    let away = middle(mark(icons::X, 12.0, SECONDARY))
        .size(20.0, 20.0)
        .round(TAG)
        .name("Don’t show again")
        .help("Don’t show again")
        .pressable(offer(&it.dismiss));
    let end = |what: El<Do>| what.side(Align::End).level(Align::Middle);
    row([
        middle(mark(icons::LIST_CHECKS, 15.0, SECONDARY)).size(18.0, 18.0),
        column([
            words(span("Finish setting up", ROW, TEXT)).lines(1),
            words(span(left, SMALL, TERTIARY)),
        ])
        .grow(),
        end(away.on_hover()).stiff(),
    ])
    .gap(8.0)
    .pads([6.0, 6.0, 6.0, 10.0])
    .hover_group()
    .lights()
    .round(CONTROL)
    .name("Finish setting up")
    .press(offer(&it.finish))
}

/// A step still to do, as the offer to finish lists it.
fn step_left(step: SetupStep) -> &'static str {
    match step {
        SetupStep::Welcome => "welcome",
        SetupStep::PairPhone => "your phone",
        SetupStep::KeepReachable => "staying reachable",
        SetupStep::SignIn => "your account",
        SetupStep::Repositories => "folders",
        SetupStep::FirstAgent => "a first agent",
    }
}

fn card(card: &HomeCard, pictured: bool, trial: Offer<Do>, away: Offer<Do>) -> El<Do> {
    let (picture, title, detail) = match card {
        HomeCard::TryFromPhone { phone } => (
            phone_starting(),
            format!("Start one from {phone}"),
            "Open amux there and tap\u{a0}+. The agent shows up in this list.",
        ),
        HomeCard::Trial { .. } => (
            phone_told(),
            "Take your agents with you".to_owned(),
            "Check in from your phone on any network, and get a notification when one needs you.",
        ),
    };
    let try_it = match (card, &trial) {
        (HomeCard::Trial { .. }, Offer::Hidden) | (HomeCard::TryFromPhone { .. }, _) => None,
        (HomeCard::Trial { days }, _) => Some(format!("Try Pro Free for {days} Days")),
    };
    let away = middle(mark(icons::X, 12.0, TERTIARY))
        .size(22.0, 22.0)
        .round(TAG)
        .name("Dismiss")
        .help("Dismiss")
        .pressable(away)
        .side(Align::End)
        .level(Align::Start);
    let (above, beside) = if pictured { (8.0, 0.0) } else { (11.0, 18.0) };
    layers([
        column([
            if pictured { picture } else { nothing() },
            column([
                words(span(title, BODY.weight(SEMIBOLD), TEXT)).pads([0.0, beside, 4.0, 0.0]),
                words(span(detail, SMALL, SECONDARY)),
                maybe(try_it, |name| {
                    column([
                        button(&name, Tone::Primary, trial),
                        words(span("Nothing is charged today.", CAPTION, TERTIARY))
                            .side(Align::Middle),
                    ])
                    .gap(7.0)
                    .pads([11.0, 0.0, 0.0, 0.0])
                }),
            ])
            .pads([above, 12.0, 12.0, 12.0]),
        ]),
        layers([away]).pad(5.0),
    ])
    .fill(RAISED)
    .border(1.0, LINE)
    .round(CARD_CORNER)
    .clip()
}

/// How much of a phone is in a picture; the rest of it fades away.
const SHOWN: f32 = 88.0;
const PHONE: f32 = 178.0;

fn phone(screen: El<Do>, foot: bool) -> El<Do> {
    let round = match foot {
        true => [0.0, 0.0, 24.0, 24.0],
        false => [24.0, 24.0, 0.0, 0.0],
    };
    let (above, below) = if foot { (0.0, 12.0) } else { (12.0, 0.0) };
    let clear = RAISED.faded(0.0);
    let (top, bottom) = if foot {
        (RAISED, clear)
    } else {
        (clear, RAISED)
    };
    let fades = column([])
        .height(SHOWN * 0.32)
        .fade_down(top, bottom)
        .level(if foot { Align::Start } else { Align::End });
    layers([
        layers([layers([screen])
            .width(PHONE)
            .side(Align::Middle)
            .fill(CONTENT)
            .border(1.5, QUATERNARY)
            .rounds(round)
            .clip()])
        .pads([above, 0.0, below, 0.0]),
        fades,
    ])
    .height(SHOWN)
}

/// The top of a phone, with what Pro sends come to it.
fn phone_told() -> El<Do> {
    let said = |said: &'static str, weight, ink: Shade| {
        words(span(said, CAPTION.sized(10.0).weight(weight), ink)).lines(1)
    };
    let icon = picture(app_icon()).size(22.0, 22.0);
    let told = row([
        icon.stiff(),
        column([
            said("An agent needs you", SEMIBOLD, TEXT),
            said("Tap to open its chat", REGULAR, SECONDARY),
        ])
        .gap(1.0),
    ])
    .gap(7.0)
    .pad_xy(7.0, 6.0)
    .round(11.0)
    .fill(WELL);
    let notch = column([])
        .size(38.0, 9.0)
        .round(4.5)
        .fill(WELL)
        .side(Align::Middle);
    phone(
        column([notch, told]).gap(8.0).pads([8.0, 8.0, 0.0, 8.0]),
        false,
    )
}

/// The foot of a phone's list of agents, and where to tap in it.
fn phone_starting() -> El<Do> {
    let agent = || column([]).height(24.0).round(7.0).fill(WELL);
    let plus = middle(mark(icons::PLUS, 15.0, ON_PRIMARY))
        .size(28.0, 28.0)
        .round(14.0)
        .fill(PRIMARY)
        .side(Align::End)
        .level(Align::End);
    phone(
        layers([
            column([agent(), agent(), row([agent().grow(), row([]).width(48.0)])])
                .gap(6.0)
                .pads([0.0, 10.0, 20.0, 10.0])
                .level(Align::End),
            layers([plus]).pads([0.0, 12.0, 12.0, 0.0]),
        ]),
        true,
    )
}

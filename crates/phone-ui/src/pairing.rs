//! Pairing with a device, on a sheet: the number both show, or why it came to
//! nothing.

use app_core::PairEnd;
use app_core::devices::{AskView, Others, PairingStage, PairingView};
use gui::el::{El, maybe, words};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::said::{device, offer};
use ui_parts::{devices as said, icons};
use wire::Platform;

use crate::FromApp;
use crate::controls::{Tone, button, tick};
use crate::does::Do;
use crate::look::*;
use crate::rows::*;

/// What the sheet is made of.
#[derive(Default)]
struct Sheet {
    content: Vec<El<Do>>,
    foot: Vec<El<Do>>,
}

pub fn pairing(view: &PairingView, app: &FromApp) -> El<Do> {
    let look = app.look;
    let name = device(&view.name);
    let mut sheet = Sheet::default();
    match &view.stage {
        PairingStage::Asking => {
            head(
                look,
                &mut sheet,
                view.platform,
                &format!("Pairing with {name}"),
            );
            sheet
                .content
                .push(waiting(look, "Getting a number to compare"));
            sheet
                .foot
                .push(button(look, "Cancel", Tone::Beside, offer(&view.put_away)));
        }
        PairingStage::Compare {
            number,
            others,
            yes,
            ..
        } => {
            let (title, detail, confirm) = match number {
                Some(_) => (format!("Pairing with {name}"), same(name), "They Match"),
                None => (
                    format!("Pair with {name}?"),
                    "You scanned its code. This phone can then run agents there as you.".to_owned(),
                    "Pair",
                ),
            };
            head(look, &mut sheet, view.platform, &title);
            sheet.content.extend(digits(look, number.as_deref()));
            sheet.content.push(centred(&detail, look.body, MUTED));
            sheet.foot.push(also(look, others));
            sheet
                .foot
                .push(button(look, confirm, Tone::First, offer(yes)));
            if number.is_some() {
                sheet.foot.push(nothing_there(look, name));
            }
        }
        PairingStage::Waiting { number } => {
            head(
                look,
                &mut sheet,
                view.platform,
                &format!("Pairing with {name}"),
            );
            sheet.content.extend(digits(look, number.as_deref()));
            if number.is_some() {
                sheet.content.push(centred(&same(name), look.body, MUTED));
            }
            sheet
                .content
                .push(waiting(look, &format!("Waiting for {name}")));
            sheet.foot.push(nothing_there(look, name));
        }
        PairingStage::Asked(ask) => asked(look, &mut sheet, ask),
        PairingStage::Paired => {
            let title = format!("Paired with {name}");
            sheet.content.push(tile(look, icons::CHECK, GOOD));
            sheet
                .content
                .push(centred(&title, look.title, INK).role(Role::Heading));
            let mut detail = "Its agents are on your phone now.".to_owned();
            if view.name_taken {
                detail = format!(
                    "{detail} You have another device called {name}. Renaming one, in its \
                     settings, tells them apart."
                );
            }
            sheet.content.push(centred(&detail, look.body, MUTED));
            sheet
                .foot
                .push(button(look, "Done", Tone::First, offer(&view.put_away)));
        }
        PairingStage::Ended {
            why,
            try_again,
            get_pro,
            ..
        } => {
            head(
                look,
                &mut sheet,
                view.platform,
                &format!("Not paired with {name}"),
            );
            let mut detail = said::ended(why, &view.name);
            if *why == PairEnd::Unreachable {
                detail = format!("{detail} Scan the code on {name} instead.");
            }
            sheet.content.push(centred(&detail, look.body, MUTED));
            let pro = offer(get_pro);
            let again = offer(try_again);
            let put_away = offer(&view.put_away);
            let beside = match pro {
                gui::el::Offer::Hidden => "Close",
                _ => "Not Now",
            };
            let first = match pro {
                gui::el::Offer::Hidden => button(look, "Try Again", Tone::First, again),
                pro => button(look, "Get Pro", Tone::First, pro),
            };
            sheet.foot.push(first);
            sheet
                .foot
                .push(button(look, beside, Tone::Beside, put_away));
        }
    }
    asking(app, "pairing", sheet.content, sheet.foot)
}

/// A device asks to pair with this phone, wherever the person is.
pub fn ask(view: &AskView, app: &FromApp) -> El<Do> {
    let mut sheet = Sheet::default();
    asked(app.look, &mut sheet, view);
    asking(app, "ask to pair", sheet.content, sheet.foot)
}

fn asked(look: &Look, sheet: &mut Sheet, ask: &AskView) {
    let name = device(&ask.name);
    head(look, sheet, ask.platform, &format!("{name} wants to pair"));
    if let Some(profile) = &ask.other_profile {
        sheet.content.push(centred(profile, look.detail, MUTED));
    }
    sheet.content.extend(digits(look, Some(&ask.number)));
    sheet.content.push(centred(&same(name), look.body, MUTED));
    if ask.waiting {
        sheet
            .content
            .push(waiting(look, &format!("Waiting for {name}")));
    }
    sheet.foot.push(also(look, &ask.others));
    sheet
        .foot
        .push(button(look, "They Match", Tone::First, offer(&ask.yes)));
    sheet
        .foot
        .push(button(look, "Not Now", Tone::Beside, offer(&ask.no)));
}

fn head(look: &Look, sheet: &mut Sheet, platform: Platform, title: &str) {
    sheet
        .content
        .push(tile(look, ui_parts::devices::icon(platform), INK));
    sheet
        .content
        .push(centred(title, look.title, INK).role(Role::Heading));
}

fn same(name: &str) -> String {
    format!("Does {name} show the same number? Confirm on both.")
}

/// The number, large, and read out digit by digit.
fn digits(look: &Look, number: Option<&str>) -> Option<El<Do>> {
    let number = number?;
    let set = look.title.sized(44.0);
    let one = words(span(number.to_owned(), set, INK))
        .lines_stand(gui::el::Align::Middle)
        .name(format!("Number, {}", said::spoken(number)));
    Some(one)
}

/// Whether to pair it with the person's other devices too.
fn also(look: &Look, others: &Others) -> El<Do> {
    let shown = (!others.names.is_empty()).then(|| {
        let (does, when) = said::others(false, &others.names);
        let turn = match others.on {
            true => &others.turn_off,
            false => &others.turn_on,
        };
        tick(look, &does, &when, others.on, offer(turn))
    });
    maybe(shown, |shown| shown)
}

fn nothing_there(look: &Look, name: &str) -> El<Do> {
    centred(
        &format!("Nothing on {name}? Open amux there."),
        look.detail,
        FAINT,
    )
}

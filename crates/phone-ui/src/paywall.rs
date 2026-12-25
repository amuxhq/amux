//! The page that sells Pro. The purchase itself is the store's sheet.

use app_core::buying::{BuyingStage, PlanLine, ProView, Unconfirmed};
use gui::el::{Align, El, Offer, column, maybe, nothing, row, words};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::look::SEMIBOLD;
use ui_parts::said::offer;

use crate::FromApp;
use crate::controls::{Tone, button, radio};
use crate::does::Do;
use crate::look::*;
use crate::rows::*;

const PRIVACY: &str = "https://amux.sh/privacy-policy/";
/// Apple's standard licence agreement: amux has no terms of its own, and
/// this is the one that governs an app that ships none.
const APPLE_TERMS: &str = "https://www.apple.com/legal/internet-services/itunes/dev/stdeula/";

pub fn paywall(pro: &ProView, app: &FromApp) -> El<Do> {
    let look = app.look;
    let entitled = pro.stage == BuyingStage::Pro;
    let unconfirmed = matches!(pro.stage, BuyingStage::Unconfirmed(_));
    // Once the store has the money the plans are no longer to be picked from.
    let settling = unconfirmed || pro.stage == BuyingStage::Confirming;
    let working = matches!(pro.stage, BuyingStage::Buying | BuyingStage::Confirming);

    let mut content = vec![
        words(span("Reach your agents anywhere", look.title, INK)).role(Role::Heading),
        words(span(
            "Pro relays connections when your phone and device aren’t on the same network. \
             Devices on the same network connect without it.",
            look.body,
            MUTED,
        )),
    ];
    if entitled {
        content.push(subscribed(look));
    } else if !settling {
        content.push(maybe(pro.plans.as_deref(), |listed| match listed {
            [] => unsold(look),
            listed => plans(look, listed, working),
        }));
        content.push(terms(look));
    }

    let mut foot = Vec::new();
    if entitled {
        let manage = match look.system {
            System::Iphone => "https://apps.apple.com/account/subscriptions",
            System::Android => "https://play.google.com/store/account/subscriptions",
        };
        let manage = Offer::Ready(Do::Open(manage.to_owned()));
        foot.push(button(look, "Manage Subscription", Tone::Beside, manage));
    } else {
        foot.push(maybe(trouble(look, &pro.stage), |note| note));
        let said = primary(look, pro);
        let does = offer(if unconfirmed { &pro.retry } else { &pro.buy });
        if working || pro.stage == BuyingStage::AwaitingApproval {
            foot.push(waiting(look, &said));
        } else {
            foot.push(button(look, &said, Tone::First, does));
        }
        foot.push(match offer(&pro.restore) {
            Offer::Hidden => nothing(),
            restore => {
                let word = link("Restore Purchases", look.body).press(restore);
                column([word.side(Align::Middle)])
            }
        });
    }
    asking(app, "pro", content, foot)
}

/// What the big button says.
fn primary(look: &Look, pro: &ProView) -> String {
    let store = match look.system {
        System::Iphone => "the App Store",
        System::Android => "Google Play",
    };
    match pro.stage {
        BuyingStage::Buying => return format!("Waiting for {store}…"),
        BuyingStage::AwaitingApproval => return "Waiting for approval".to_owned(),
        BuyingStage::Confirming => return "Confirming with amux.sh…".to_owned(),
        BuyingStage::Unconfirmed(_) => return "Retry".to_owned(),
        _ => {}
    }
    let listed = pro.plans.as_deref().unwrap_or_default();
    let chosen = listed.iter().find(|line| line.chosen).or(listed.first());
    let Some(line) = chosen else {
        return "Subscribe".to_owned();
    };
    let plan = &line.plan;
    // A store's price may already say how long it pays for.
    let period = match (plan.price.contains('/'), plan.yearly) {
        (true, _) => "",
        (false, true) => " a year",
        (false, false) => " a month",
    };
    format!("Subscribe · {}{period}", plan.price)
}

fn plans(look: &Look, listed: &[PlanLine], working: bool) -> El<Do> {
    let rows = listed.iter().map(|line| plan(look, line, working));
    let cards = group(look, PLAIN, rows);
    // The rows keep their own margin, which the page has given already.
    column([cards]).pad_xy(-MARGIN, 0.0)
}

fn plan(look: &Look, listed: &PlanLine, working: bool) -> El<Do> {
    let period = match listed.plan.yearly {
        true => "Yearly",
        false => "Monthly",
    };
    let price = column([
        words(span(
            listed.plan.price.clone(),
            look.body.weight(SEMIBOLD),
            INK,
        ))
        .lines_stand(Align::End),
        maybe(listed.plan.saving.as_deref(), |saving| {
            words(span(saving.to_owned(), look.caption, ACCENT)).lines_stand(Align::End)
        }),
    ])
    .gap(2.0);
    let what = words(span(period, look.body, INK));
    let choose = match offer(&listed.choose) {
        Offer::Ready(_) if working => Offer::Off(String::new()),
        choose => choose,
    };
    line(look, radio(look, listed.chosen), what, price)
        .held(HELD)
        .name(format!("{period} {}", listed.plan.price))
        .role(Role::RadioButton)
        .on(listed.chosen)
        .press(choose)
}

/// The store has nothing to sell this phone.
fn unsold(look: &Look) -> El<Do> {
    let store = match look.system {
        System::Iphone => "The App Store",
        System::Android => "Google Play",
    };
    note(
        look,
        "Subscribe on amux.sh",
        &format!(
            "{store} doesn’t sell Pro yet. Subscribe on amux.sh, and Pro carries over to this \
             phone."
        ),
    )
}

fn terms(look: &Look) -> El<Do> {
    let (said, terms) = match look.system {
        System::Iphone => (
            "Cancel any time in the App Store. A subscription bought on the web carries over.",
            Some(("Terms of Use", APPLE_TERMS)),
        ),
        System::Android => (
            "Cancel any time. A subscription bought on amux.sh carries over.",
            None,
        ),
    };
    let goes =
        |said: &str, to: &str| link(said, look.detail).press(Offer::Ready(Do::Open(to.to_owned())));
    let links = [
        maybe(terms, |(said, to)| goes(said, to)),
        goes("Privacy Policy", PRIVACY),
    ];
    // A link keeps some room around it for a finger; its words stand on the
    // page's edge.
    let links = row(links).gap(14.0).pad_xy(-4.0, 0.0);
    column([words(span(said, look.detail, FAINT)), links]).gap(4.0)
}

fn subscribed(look: &Look) -> El<Do> {
    let store = match look.system {
        System::Iphone => "the App Store",
        System::Android => "Google Play",
    };
    column([
        words(span(
            "Pro is on for this account",
            look.body.weight(SEMIBOLD),
            INK,
        )),
        words(span(
            format!(
                "A subscription bought in {store} or on amux.sh carries over across your devices."
            ),
            look.detail,
            MUTED,
        )),
        words(span(
            "Your other devices follow within a few minutes.",
            look.detail,
            MUTED,
        )),
    ])
    .gap(6.0)
    .pads([8.0, 0.0, 0.0, 0.0])
}

fn note(look: &Look, title: &str, detail: &str) -> El<Do> {
    column([
        words(span(title.to_owned(), look.body.weight(SEMIBOLD), INK)),
        words(span(detail.to_owned(), look.detail, MUTED)),
    ])
    .gap(4.0)
}

/// What the store or the account service had to say of the last try.
fn trouble(look: &Look, stage: &BuyingStage) -> Option<El<Do>> {
    let store = match look.system {
        System::Iphone => "the App Store",
        System::Android => "Google Play",
    };
    Some(match stage {
        BuyingStage::Failed(why) => note(look, "That did not go through", why),
        BuyingStage::NothingToRestore => note(
            look,
            "Nothing to restore",
            match look.system {
                System::Iphone => {
                    "No active App Store subscription was found for this Apple Account."
                }
                System::Android => {
                    "Google Play has no Pro subscription for this account to restore."
                }
            },
        ),
        BuyingStage::AwaitingApproval => note(
            look,
            "Waiting for approval",
            &format!("Your subscription starts when {store} approves your purchase."),
        ),
        BuyingStage::Unconfirmed(why) => {
            let (title, detail) = unconfirmed(why);
            note(look, title, &detail)
        }
        _ => return None,
    })
}

/// Why a purchase that went through is not this account's yet. One amux.sh
/// has taken is confirmed, and saying otherwise would tell somebody their
/// money went nowhere.
fn unconfirmed(why: &Unconfirmed) -> (&'static str, String) {
    let saved = "Your purchase is not confirmed yet";
    match why {
        Unconfirmed::Unreachable => (
            saved,
            "Your purchase is saved, and the app retries confirmation with amux.sh when it next \
             opens."
                .to_owned(),
        ),
        Unconfirmed::Refused(said) => {
            // Somebody else's sentence, which nothing makes them finish.
            let said = said.trim();
            let stop = if said.ends_with(['.', '!', '?']) {
                ""
            } else {
                "."
            };
            (
                saved,
                format!("Your purchase is saved, but amux.sh could not confirm it: {said}{stop}"),
            )
        }
        Unconfirmed::SwitchingOn => (
            "Your subscription is still switching on",
            "amux.sh has your purchase and is still turning your subscription on. Tap Retry in a \
             moment to check again."
                .to_owned(),
        ),
    }
}

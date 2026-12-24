//! The list of agents before any device is paired: what a phone finds on its
//! network, and the ways to pair where it finds nothing.

use app_core::devices::{DeviceRow, DevicesView};
use app_core::fleet::{AgentListView, NoAgents};
use app_core::network::{NetworkView, Sight};
use app_core::{DeviceLine, DevicePlace};
use app_phone::PhoneScreen;
use gui::el::{Align, El, Offer, column, mark, maybe, nothing, rich, row, words};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::devices;
use ui_parts::look::{MEDIUM, SEMIBOLD};
use ui_parts::said::{Now, device, offer};

use crate::controls::{Tone, button};
use crate::does::Do;
use crate::look::*;
use crate::rows::{AFTER_LEAD, group, line, link, margin, page, pill, said};
use crate::step::working;
use crate::{FromApp, HERE};

/// Whether this stands in for the list.
pub fn is(view: &AgentListView) -> bool {
    view.nothing == Some(NoAgents::None { paired: false })
}

pub fn first_run(screen: &PhoneScreen, app: &FromApp) -> El<Do> {
    let look = app.look;
    let pages = &screen.pages;
    let head = column([
        words(span("Pair your first device", look.title, INK)).role(Role::Heading),
        words(span(
            "amux runs agents on your devices. Pair one and its agents appear here.",
            look.detail,
            MUTED,
        )),
    ]);
    let ready = pages.devices.iter().flat_map(ready);
    let account = pages.account.as_ref().map(|it| &it.account);
    let pro = account.map_or(Offer::Hidden, |it| offer(&it.get_pro));
    let ready: Vec<_> = ready.map(|it| found(look, it, &pro, app.now)).collect();
    let sees = match ready.is_empty() {
        false => column([
            group(look, AFTER_LEAD, ready),
            looking(look, "Looking for more"),
        ])
        .gap(16.0),
        true => maybe(pages.network.as_ref(), |it| network(look, it)),
    };
    let account = account.map(|it| (offer(&it.sign_in), it.signing_in));
    let sign_in = maybe(account, |(does, underway)| match (does, underway) {
        (_, true) => looking(look, "Signing in…"),
        (Offer::Hidden, _) => nothing(),
        (does, _) => margin([asks(look, "Have an amux account?", "Sign In", does)]),
    });
    let kids = [
        margin([head.gap(8.0)]).pads([16.0, MARGIN, 8.0, MARGIN]),
        sees,
        sign_in,
    ];
    page(app, "first run", kids)
}

/// Those that could be paired with now.
fn ready(view: &DevicesView) -> impl Iterator<Item = &DeviceRow> {
    view.rows.iter().filter(|it| it.place == DevicePlace::Ready)
}

fn found(look: &Look, it: &DeviceRow, pro: &Offer<Do>, now: &Now) -> El<Do> {
    let name = device(&it.name);
    let under = devices::status(it, HERE, now);
    let what = said(look, name, look.name, INK, Some(&under));
    let (word, does) = match it.line {
        DeviceLine::NeedsPro => ("Get Pro", pro.clone()),
        _ => ("Pair", offer(&it.pair)),
    };
    let act = maybe((does != Offer::Hidden).then_some(does), |does| {
        pill(look, word).name(format!("{word} {name}")).press(does)
    });
    let icon = mark(devices::icon(it.platform), look.grown(20.0), MUTED);
    line(look, icon, what, act)
}

fn looking(look: &Look, said: &str) -> El<Do> {
    let said = words(span(said.to_owned(), look.detail, MUTED));
    margin([row([working(), said]).gap(12.0)])
}

/// What the phone sees of its network, where it has found no device on it.
fn network(look: &Look, view: &NetworkView) -> El<Do> {
    let (title, detail, action, does) = match &view.sight {
        Sight::Looking => {
            let other = maybe(view.found_nothing.then_some(()), |()| {
                other_ways(look, view)
            });
            return column([looking(look, "Looking on this network"), other]).gap(12.0);
        }
        Sight::Unexplained { look } => (
            "amux looks for your devices on this network",
            "It finds the computers running amux here, so you can pair with one without typing \
             anything.",
            "Look for Devices",
            look,
        ),
        Sight::Refused { open_settings } => (
            "amux can’t see this network",
            "amux isn’t allowed to look for devices on this network. Allow it in Settings.",
            "Open Settings",
            open_settings,
        ),
        Sight::NoNetwork { open_settings } => (
            "This phone isn’t on Wi-Fi",
            "Join the Wi-Fi your device is on, and amux looks for it there.",
            "Open Wi-Fi Settings",
            open_settings,
        ),
        Sight::Failed { look_again } => (
            "amux can’t see this network",
            "The system didn’t let amux look for devices on this network. Try again, or join \
             another Wi-Fi.",
            "Try Again",
            look_again,
        ),
    };
    let said = said(look, title, look.body.weight(SEMIBOLD), INK, Some(detail));
    margin([
        said,
        row([button(look, action, Tone::Beside, offer(does))]).pads([4.0, 0.0, 0.0, 0.0]),
    ])
}

/// The ways in that need no finding: a network can keep devices apart, and a
/// code carries the address this phone could not hear.
fn other_ways(look: &Look, view: &NetworkView) -> El<Do> {
    let plain = |said: &'static str| span(said, look.detail, MUTED);
    let how = rich([
        plain("On your computer, open amux and choose "),
        span("Show QR Code", look.detail.weight(SEMIBOLD), MUTED),
        plain(
            ", then scan it with this phone’s camera. That works on networks that keep devices \
             apart.",
        ),
    ]);
    let link = asks(
        look,
        "No amux there yet?",
        "Send yourself the link",
        offer(&view.send_link),
    );
    let title = words(span("Nothing found yet", look.body.weight(SEMIBOLD), INK));
    let said = column([title, how, link]).gap(8.0);
    group(look, 0.0, [said.pads([16.0, 16.0, 10.0, 16.0])])
}

/// A question with its answer after it, or under it where the person reads
/// large.
fn asks(look: &Look, question: &str, answer: &str, does: Offer<Do>) -> El<Do> {
    let question = words(span(question.to_owned(), look.detail, MUTED));
    let answer = link(look, answer, look.detail.weight(MEDIUM)).press(does);
    match look.stacks() {
        true => column([question, answer.side(Align::Start)]),
        false => row([question, answer]).gap(4.0),
    }
}

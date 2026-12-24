//! The Agents tab before anything is paired: what amux is for, the devices
//! that can be paired right here, and the other ways to one.

use app_core::accounts::{AccountView, Standing};
use app_core::devices::DevicesView;
use app_core::DevicePlace;
use app_core::network::{NetworkView, Sight};
use gui::el::{El, Offer, column, maybe, nothing, row, words};
use gui::text::span;
use ui_parts::look::SEMIBOLD;
use ui_parts::said::offer;

use crate::FromApp;
use crate::devices::listed;
use crate::does::Do;
use crate::look::*;
use crate::network::unseen;
use crate::rows::*;

pub fn first_run(
    devices: Option<&DevicesView>,
    network: Option<&NetworkView>,
    account: Option<&AccountView>,
    app: &FromApp,
) -> El<Do> {
    let look = app.look;
    let ready: Vec<_> = devices
        .iter()
        .flat_map(|view| &view.rows)
        .filter(|row| row.place == DevicePlace::Ready)
        .collect();
    let looking = network.is_some_and(|network| network.sight == Sight::Looking);
    let head = margin([
        words(span("Pair your first device", look.title, INK)),
        words(span(
            "amux runs agents on your devices. Pair one and its agents appear here.",
            look.detail,
            MUTED,
        )),
    ]);
    let mut parts = vec![head];
    if ready.is_empty() {
        parts.extend(nothing_found(look, network));
    } else {
        let rows = ready.iter().map(|row| listed(look, row, app.now));
        parts.push(group(look, AFTER_LEAD, rows));
        if looking {
            parts.push(looks(look, "Looking for more"));
        }
    }
    let signed_in = account.is_some_and(|account| {
        !matches!(
            account.account.standing,
            Standing::NoAccount | Standing::SignedOut
        )
    });
    if !signed_in {
        parts.push(maybe(account, |account| have_account(look, account)));
    }
    page(app, "first run", parts)
}

/// Something under way, at the page's edge.
fn looks(look: &Look, said: &str) -> El<Do> {
    let words = words(span(said.to_owned(), look.detail, MUTED));
    row([dot(MUTED), words.grow()])
        .gap(10.0)
        .pad_xy(MARGIN, 4.0)
}

fn nothing_found(look: &Look, network: Option<&NetworkView>) -> Vec<El<Do>> {
    let Some(network) = network else {
        return vec![looks(look, "Looking on this network")];
    };
    if let Some(unseen) = unseen(look, Some(network), false) {
        return vec![margin([unseen])];
    }
    let mut parts = vec![looks(look, "Looking on this network")];
    if network.found_nothing {
        parts.push(other_ways(look, offer(&network.send_link)));
    }
    parts
}

/// The ways to a device that looking has not found.
fn other_ways(look: &Look, send_link: Offer<Do>) -> El<Do> {
    let send = match send_link {
        Offer::Hidden => nothing(),
        send_link => {
            let ask = words(span("No amux there yet?", look.detail, MUTED)).lines(1);
            let link = link("Send yourself the link", look.detail).press(send_link);
            match look.stacks() {
                true => column([ask, link]).gap(4.0),
                false => row([ask.stiff(), link]).gap(4.0),
            }
        }
    };
    let what = column([
        words(span(
            "Nothing found yet",
            look.body.weight(SEMIBOLD),
            INK,
        )),
        words(span(
            "On your computer, open amux and choose Show QR Code, then scan it with this phone’s \
             camera. That works on networks that keep devices apart.",
            look.detail,
            MUTED,
        )),
        send,
    ])
    .gap(8.0)
    .pad(PLAIN);
    group(look, PLAIN, [what])
}

fn have_account(look: &Look, account: &AccountView) -> El<Do> {
    let prompt = words(span("Have an amux account?", look.detail, MUTED)).lines(1);
    let trail = if account.signing_in.is_some() {
        words(span("Signing in…", look.detail, INK)).lines(1)
    } else {
        link("Sign In", look.detail).press(offer(&account.account.sign_in))
    };
    let both = match look.stacks() {
        true => column([prompt, trail]).gap(4.0),
        false if look.system == System::Android => row([prompt, trail]).gap(16.0),
        false => row([prompt.grow(), trail]).gap(8.0),
    };
    margin([both])
}

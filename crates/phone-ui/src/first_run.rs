//! The Agents tab before anything is paired: what amux is for, the devices
//! that can be paired right here, the other ways to one, and the cloud for
//! somebody with none.

use app_core::DevicePlace;
use app_core::accounts::{AccountView, Standing};
use app_core::network::{NetworkView, Sight};
use app_phone::{PhoneIntent, PhoneScreen};
use gui::el::{Align, El, Offer, column, maybe, nothing, picture, row, scroll, words};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::look::SEMIBOLD;
use ui_parts::pictures::app_icon;
use ui_parts::said::offer;

use crate::FromApp;
use crate::controls::{Tone, button};
use crate::devices::nearby;
use crate::does::Do;
use crate::look::*;
use crate::network::unseen;
use crate::rows::*;

pub fn first_run(screen: &PhoneScreen, app: &FromApp) -> El<Do> {
    let look = app.look;
    let pages = &screen.pages;
    let network = pages.network.as_ref();
    let ready: Vec<_> = pages
        .devices
        .iter()
        .flat_map(|view| &view.rows)
        .filter(|row| row.place == DevicePlace::Ready)
        .collect();
    let looking = network.is_some_and(|network| network.sight == Sight::Looking);
    let centred = |said: &str, set, ink| {
        let said = words(span(said.to_owned(), set, ink));
        said.lines_stand(Align::Middle)
    };
    let head = column([
        picture(app_icon()).size(64.0, 64.0),
        centred("Run agents from here", look.title, INK).role(Role::Heading),
        centred(
            "On your computers, or on machines of their own in the cloud.",
            look.detail,
            MUTED,
        ),
    ]);
    let head = head.gap(10.0).cross(Align::Middle).pad_xy(MARGIN, 0.0);
    let mut parts = vec![head];
    if ready.is_empty() {
        parts.extend(nothing_found(look, network));
    } else {
        let rows = ready.iter().map(|row| nearby(look, row, app.now));
        let rows = group(look, AFTER_LEAD, rows);
        parts.push(column([section(look, "Nearby", None), rows]).gap(8.0));
        if looking {
            parts.push(looks(look, "Looking for more"));
        }
    }
    let ways = network.filter(|network| network.other_ways);
    parts.extend(ways.map(|network| other_ways(look, network)));
    let signed_in = pages.account.as_ref().is_some_and(|account| {
        !matches!(
            account.account.standing,
            Standing::NoAccount | Standing::SignedOut
        )
    });
    if !signed_in {
        parts.push(maybe(pages.account.as_ref(), |it| have_account(look, it)));
    }
    let [top, right, bottom, left] = app.around.clear();
    let parts = column(parts)
        .gap(BETWEEN_PARTS)
        .pads([top + 8.0, right, 24.0, left]);
    // Once they are shown there is nothing left for it to do.
    let another = network.filter(|network| !network.other_ways);
    let another = maybe(another, |network| {
        let show = offer(&network.show_other_ways);
        button(look, "Pair Another Way", Tone::First, show)
    });
    let cloud = pages.sandboxes_around.offered.then(|| {
        let does = Offer::Ready(Do::Core(PhoneIntent::UseTheCloud));
        column([
            button(look, "Use the Cloud Instead", Tone::Beside, does),
            centred("You can add the other later.", look.caption, FAINT),
        ])
        .gap(10.0)
    });
    let foot = column([another, cloud.unwrap_or_else(nothing)])
        .gap(10.0)
        .pads([10.0, right + MARGIN, bottom + 10.0, left + MARGIN]);
    column([scroll("first run", parts).fades(GROUND).grow_down(), foot]).grow_down()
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
    vec![looks(look, "Looking on this network")]
}

/// The ways to a device that looking has not found.
fn other_ways(look: &Look, network: &NetworkView) -> El<Do> {
    let send = match offer(&network.send_link) {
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
    let nothing_yet = network.found_nothing.then_some("Nothing found yet");
    let what = column([
        maybe(nothing_yet, |said| {
            words(span(said, look.body.weight(SEMIBOLD), INK))
        }),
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
        false => row([prompt.grow(), trail]).gap(8.0),
    };
    margin([both])
}

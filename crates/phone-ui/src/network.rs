//! Why nothing on this network can be found, and what to do about it. Each
//! system keeps the permission in its own place, so these sentences differ
//! between the two.

use app_core::network::{NetworkView, Sight};
use gui::el::{El, column, maybe, row, words};
use gui::text::span;
use gui::window::accesskit::Role;
use ui_parts::look::SEMIBOLD;
use ui_parts::said::offer;

use crate::controls::{Tone, button};
use crate::does::Do;
use crate::look::*;

/// What stands where devices would, while the phone cannot look for them;
/// nothing while it can and does. `large` heads it as the page's own.
pub fn unseen(look: &Look, network: Option<&NetworkView>, large: bool) -> Option<El<Do>> {
    let iphone = look.system == System::Iphone;
    let (title, explain, label, does) = match &network?.sight {
        Sight::Looking => return None,
        Sight::Unexplained { look: ask } => (
            "amux looks for your devices on this network",
            match iphone {
                true => {
                    "amux looks for your devices on this network, so iOS asks for local network \
                     access next."
                }
                false => {
                    "It finds the computers running amux here, so you can pair with one without \
                     typing anything."
                }
            },
            "Look for Devices",
            ask,
        ),
        Sight::Refused { open_settings } => (
            "amux can’t see this network",
            match iphone {
                true => {
                    "Nobody let amux look at the network this phone is on, so no device on it can \
                     be found. Turn on Local Network for amux in Settings."
                }
                false => {
                    "amux isn’t allowed to look for devices on this network. Allow it in Settings."
                }
            },
            "Open Settings",
            open_settings,
        ),
        Sight::NoNetwork { open_settings } => match iphone {
            true => (
                "No Wi-Fi connection",
                "Connect to Wi-Fi so amux can find devices on your local network.",
                "Open Settings",
                open_settings,
            ),
            false => (
                "This phone isn’t on Wi-Fi",
                "Join the Wi-Fi your device is on, and amux looks for it there.",
                "Open Wi-Fi Settings",
                open_settings,
            ),
        },
        Sight::Failed { look_again } => (
            "amux can’t see this network",
            match iphone {
                true => "Searching the local network failed. Try again.",
                false => {
                    "Android didn’t let amux look for devices on this network. Try again, or join \
                     another Wi-Fi."
                }
            },
            "Try Again",
            look_again,
        ),
    };
    // The iPhone's words before it asks say it all without a heading.
    let primer = iphone && matches!(network?.sight, Sight::Unexplained { .. });
    let set = if large {
        look.title
    } else {
        look.body.weight(SEMIBOLD)
    };
    let title = (!primer).then_some(title);
    let tone = match network?.sight {
        Sight::Unexplained { .. } => Tone::First,
        _ => Tone::Beside,
    };
    let does = offer(does);
    Some(
        column([
            maybe(title, |title| {
                words(span(title, set, INK)).role(Role::Heading)
            }),
            words(span(explain, look.detail, MUTED)),
            // As wide as its word, not the page.
            row([button(look, label, tone, does).stiff()]),
        ])
        .gap(10.0),
    )
}

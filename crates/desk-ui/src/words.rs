//! What the desktop app says about the core's values: here what more than
//! one screen says, and below it what each has to itself.

pub mod asks;
pub mod card;
pub mod chat;
pub mod composer;
pub mod devices;
pub mod files;
pub mod fleet;
pub mod new_agent;
pub mod notices;
pub mod page;
pub mod picker;
pub mod review;
pub mod settings;
pub mod terminal;
pub mod tools;
pub mod usage;

use app_core::devices::AskView;
use app_core::kit::Offer as Offered;
use app_core::{AwayReason, ComposerWait, Why};
use app_desk::DeskIntent;
use gui::el::Offer;
pub use ui_parts::said::{
    Now, bytes, capital, chip_icon, chip_words, count_of, device, duration, explored, facts,
    first_line, plural, state, verb, when, why_not,
};

use crate::does::Do;

/// What a control does, or why it cannot be used now.
pub fn offer<A: Clone + Into<DeskIntent>>(offered: &Offered<A, Why>) -> Offer<Do> {
    match offered {
        Offered::Hidden => Offer::Hidden,
        Offered::Disabled(why) => Offer::Off(why_not(why).to_owned()),
        Offered::Ready(act) => Offer::Ready(Do::Core(act.clone().into())),
    }
}

/// Keys written as they are held on the Mac, as this system has them: there
/// Control stands for Command, and Alt for a Control held beside it.
pub fn keys_said(keys: &str, mac: bool) -> String {
    if mac {
        return keys.to_owned();
    }
    let has = |sign| keys.contains(sign);
    let held = [
        (has('⌘'), "Ctrl"),
        (has('⌥') || has('⌃'), "Alt"),
        (has('⇧'), "Shift"),
    ];
    let held = held.into_iter().filter_map(|(on, name)| on.then_some(name));
    let key = match keys.trim_start_matches(['⌘', '⌥', '⌃', '⇧']) {
        "↩" | "⏎" => "Enter",
        key => key,
    };
    held.chain([key]).collect::<Vec<_>>().join("+")
}

/// What the system says of a device asking to pair while nobody looks at the
/// app: a heading and a line.
pub fn asks_to_pair(ask: &AskView) -> (String, String) {
    let mut line = format!("Check that {} shows {}.", ask.name, ask.number);
    if let Some(profile) = &ask.other_profile {
        line.push_str(&format!(" It asks your {profile} profile."));
    }
    (format!("{} wants to pair", ask.name), line)
}

/// What the message field says while nothing is written in it.
pub fn message_hint(wait: Option<&ComposerWait>, host: &str, working: bool, mac: bool) -> String {
    let why = match wait {
        None if working => return "Queue a message".to_owned(),
        None => return "Reply".to_owned(),
        Some(ComposerWait::CatchingUp) => "Catching up".to_owned(),
        Some(ComposerWait::Reconnecting) => "Reconnecting".to_owned(),
        Some(ComposerWait::HostAway { host: named, away }) => {
            let host = named.as_deref().unwrap_or(host);
            match away {
                AwayReason::DeviceRevoked => format!("{host} unpaired {}", devices::here(mac)),
                AwayReason::DeviceSignedOut => {
                    capital(&format!("{} is signed out", devices::here(mac)))
                }
                AwayReason::Offline | AwayReason::RelayNeedsPro => {
                    format!("{host} is out of reach")
                }
            }
        }
    };
    format!("{why} · your draft is kept")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_message_says_what_sending_would_do_or_why_it_waits() {
        let away = |away, host: Option<&str>| ComposerWait::HostAway {
            host: host.map(str::to_owned),
            away,
        };
        let hint = |wait: ComposerWait| message_hint(Some(&wait), "studio", true, true);
        let kept = [
            (ComposerWait::CatchingUp, "Catching up"),
            (away(AwayReason::Offline, None), "studio is out of reach"),
            (
                away(AwayReason::DeviceRevoked, Some("attic")),
                "attic unpaired this Mac",
            ),
            (
                away(AwayReason::DeviceSignedOut, None),
                "This Mac is signed out",
            ),
        ];
        for (wait, why) in kept {
            assert_eq!(hint(wait), format!("{why} · your draft is kept"));
        }
        assert_eq!(message_hint(None, "studio", false, true), "Reply");
        assert_eq!(message_hint(None, "studio", true, true), "Queue a message");
    }

    #[test]
    fn keys_are_said_as_each_system_has_them() {
        let said = ["↩", "⌘.", "⌥⌘↩", "⇧⌘N"].map(|keys| keys_said(keys, false));
        assert_eq!(said, ["Enter", "Ctrl+.", "Ctrl+Alt+Enter", "Ctrl+Shift+N"]);
        assert_eq!(keys_said("⌘.", true), "⌘.");
    }
}

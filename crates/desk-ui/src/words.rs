//! What the desktop app says about the core's values: here what more than
//! one screen says, and below it what each has to itself.

pub mod picker;
pub mod settings;
pub mod tools;

use app_core::Why;
use app_core::kit::Offer as Offered;
use app_desk::{DeskIntent, Noticed};
use gui::el::Offer;
pub use ui_parts::said::{
    Now, bytes, capital, chip_icon, chip_words, count_of, dated, device, duration, explored, facts,
    first_line, plural, state, verb, when, why_not,
};
pub use ui_parts::{
    around as chat, asking as asks, card, devices, files, fleet, new_agent, notices, page, review,
    terminal, usage, writing as composer,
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

/// The device this window is on.
pub fn here(mac: bool) -> &'static str {
    match mac {
        true => "this Mac",
        false => "this PC",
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

/// What the system says while nobody looks at the app: a heading and a line.
pub fn noticed(what: &Noticed) -> (String, String) {
    let ask = match what {
        Noticed::Command(command) => return (command.title.clone(), command.line.clone()),
        Noticed::Pairing(ask) => ask,
    };
    let mut line = format!("Check that {} shows {}.", ask.name, ask.number);
    if let Some(profile) = &ask.other_profile {
        line.push_str(&format!(" It asks your {profile} profile."));
    }
    (format!("{} wants to pair", ask.name), line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_said_as_each_system_has_them() {
        let said = ["↩", "⌘.", "⌥⌘↩", "⇧⌘N"].map(|keys| keys_said(keys, false));
        assert_eq!(said, ["Enter", "Ctrl+.", "Ctrl+Alt+Enter", "Ctrl+Shift+N"]);
        assert_eq!(keys_said("⌘.", true), "⌘.");
    }
}

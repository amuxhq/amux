//! What is said of the devices, and of pairing with them.

use app_core::devices::{
    AddFailed, AddStep, AddStepView, AddingView, DeviceRow, ListChange, SshOffer,
};
use app_core::{AddStepState, DeviceLine, DevicePlace, NotTaken, PairEnd};
use gui::brush::Drawing;
use jiff::civil::Date;
use jiff::{Timestamp, Zoned};
use wire::Platform;

use super::facts;
use super::fleet::device;
use crate::icons;

pub fn icon(platform: Platform) -> Drawing {
    match platform {
        Platform::Ios | Platform::Android => icons::PHONE,
        Platform::Linux | Platform::Windows => icons::SERVER,
        Platform::Macos | Platform::Unspecified => icons::LAPTOP,
    }
}

/// None when the device never said.
pub fn system(platform: Platform) -> Option<&'static str> {
    match platform {
        Platform::Macos => Some("macOS"),
        Platform::Linux => Some("Linux"),
        Platform::Windows => Some("Windows"),
        Platform::Ios => Some("iOS"),
        Platform::Android => Some("Android"),
        Platform::Unspecified => None,
    }
}

/// Agents run on computers, never on a phone.
fn runs_agents(platform: Platform) -> bool {
    !matches!(platform, Platform::Ios | Platform::Android)
}

/// The device this window is on.
pub fn here(mac: bool) -> &'static str {
    match mac {
        true => "this Mac",
        false => "this PC",
    }
}

fn sentence(words: &str) -> String {
    let mut letters = words.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

/// "today", "yesterday", else the date, with its year when that is not this
/// one.
fn day(at_ms: i64, now: &Zoned) -> String {
    let at = Timestamp::from_millisecond(at_ms).unwrap_or(now.timestamp());
    let (at, today): (Date, Date) = (at.to_zoned(now.time_zone().clone()).date(), now.date());
    if at >= today {
        "today".to_owned()
    } else if at.tomorrow().is_ok_and(|next| next == today) {
        "yesterday".to_owned()
    } else if at.year() == today.year() {
        at.strftime("%-d %b").to_string()
    } else {
        at.strftime("%-d %b %Y").to_string()
    }
}

/// A row's second line: "Connected · Local", "Offline · seen yesterday".
/// Until somebody has looked at a device another one brought along, which
/// one did stands before how it is reached.
pub fn status(row: &DeviceRow, mac: bool, now: &Zoned) -> String {
    let seen = || row.last_seen_ms.map(|at| format!("seen {}", day(at, now)));
    let words = |words: &str| words.to_owned();
    let (over, short) = match &row.line {
        DeviceLine::Local => ("Connected", words("Local")),
        DeviceLine::Direct => ("Connected", words("Direct")),
        DeviceLine::Ssh => ("Connected", words("over SSH")),
        DeviceLine::Relayed => ("Connected", words("Relayed")),
        DeviceLine::Offline => match seen() {
            Some(seen) => ("Offline", seen),
            None => ("", words("Offline")),
        },
        DeviceLine::ThisDevice => ("", sentence(here(mac))),
        DeviceLine::Online => ("", words("Connected")),
        DeviceLine::Connecting => ("", words("Connecting")),
        DeviceLine::Away => ("", words("Online, needs Pro")),
        DeviceLine::NotYet => ("", words("Hasn’t connected yet")),
        DeviceLine::SignedOut => ("", words("Offline · sign in to reach it")),
        DeviceLine::Unpaired => ("", format!("Unpaired {}", here(mac))),
        DeviceLine::OnAccount => ("", words("On your account")),
        DeviceLine::Nearby => ("", words("Nearby")),
        DeviceLine::Through { name } => ("", format!("Through {}", device(name))),
        DeviceLine::NeedsPro => ("", words("Needs Pro")),
        DeviceLine::NotAround => ("", words("Not around")),
    };
    match row.introduced_by.as_ref().filter(|_| row.new) {
        Some(by) => facts([format!("Added by {}", device(by)), short]),
        None => facts([over.to_owned(), short]),
    }
}

/// "Connected · Local · macOS · amux 0.11.0", over its own page.
pub fn summary(row: &DeviceRow, mac: bool, now: &Zoned) -> String {
    let version = row.version.as_ref().map(|it| format!("amux {it}"));
    let system = system(row.platform).map(str::to_owned);
    let status = Some(status(row, mac, now));
    facts([status, system, version].into_iter().flatten())
}

/// What being out of reach means for its agents, or for the two of them,
/// where the status has not said it all.
pub fn meaning(row: &DeviceRow, mac: bool) -> Option<String> {
    let said = match row.line {
        DeviceLine::Away => {
            "It’s online, but only a relayed connection reaches it, and relayed connections need \
             Pro."
        }
        DeviceLine::NotYet => "It hears about this the next time both are on. Nothing to do here.",
        DeviceLine::Unpaired => {
            let (name, here) = (device(&row.name), here(mac));
            return Some(format!(
                "{name} no longer trusts {here}. Pair again to reach it, or remove it from your \
                 list."
            ));
        }
        DeviceLine::Offline | DeviceLine::SignedOut if runs_agents(row.platform) => {
            "Its agents’ status updates when it’s back online."
        }
        _ => return None,
    };
    Some(said.to_owned())
}

/// None where no such day is kept, as for this device itself.
pub fn last_seen(row: &DeviceRow, now: &Zoned) -> Option<String> {
    match row.last_seen_ms {
        None => (row.line == DeviceLine::NotYet).then(|| "Not yet".to_owned()),
        Some(_) if row.reach.online() => Some("Now".to_owned()),
        Some(at) => Some(sentence(&day(at, now))),
    }
}

pub fn paired_on(row: &DeviceRow, now: &Zoned) -> Option<String> {
    row.paired_at_ms.map(|at| sentence(&day(at, now)))
}

/// Paired and there, or near enough to be: the rest are drawn quieter.
pub fn present(row: &DeviceRow) -> bool {
    match row.place {
        DevicePlace::ThisDevice | DevicePlace::Ready => true,
        DevicePlace::Paired => row.reach.online(),
        DevicePlace::Ignored => false,
    }
}

/// "a", "a and b", "a, b and c".
fn listed(names: &[String]) -> String {
    let names: Vec<_> = names.iter().map(|name| device(name)).collect();
    match &names[..] {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// What a tick does for the person's other devices as one is paired, or
/// unpaired, and when: each is told once it is connected, which may be now
/// or days away.
pub fn others(unpair: bool, names: &[String]) -> (String, String) {
    let all = listed(names);
    let does = match unpair {
        false => format!("Also pair it with {all}"),
        true => format!("Unpair it from {all} too"),
    };
    let when = match names {
        [_] => format!("When {all} is next on"),
        _ => "Each when it’s next on".to_owned(),
    };
    (does, when)
}

/// "Paired with studio", and who else will pair with it.
pub fn paired(name: &str, others: &[String]) -> String {
    let paired = format!("Paired with {}", device(name));
    let all = listed(others);
    match others {
        [] => paired,
        [_] => format!("{paired}. {all} will pair with it when it’s next on."),
        _ => format!("{paired}. {all} will pair with it when they’re next on."),
    }
}

/// Why a pairing came to nothing. A person who said not now and one who
/// ignores this device read the same, so being ignored is never given away.
pub fn ended(why: &PairEnd, name: &str) -> String {
    let name = device(name);
    match why {
        PairEnd::SaidNo => format!("{name} said no."),
        PairEnd::Busy => {
            format!("{name} is pairing with another device. Try again in a minute.")
        }
        PairEnd::Unanswered => format!("Nobody answered on {name}."),
        PairEnd::Unreachable => {
            format!("{name} isn’t answering. It may be asleep, or amux isn’t running there.")
        }
        PairEnd::TooOld => format!("Update amux on {name} to pair."),
        PairEnd::NeedsPro => {
            format!("Only a relayed connection reaches {name}, and relayed connections need Pro.")
        }
        PairEnd::AlreadyPaired { words } => words.clone(),
        PairEnd::CodeUsed => format!("That code no longer works. Show a new one on {name}."),
        PairEnd::ThisDevice => "That code is this device’s own.".to_owned(),
        PairEnd::Withdrawn => "The request was withdrawn.".to_owned(),
        PairEnd::Failed { words } if words.is_empty() => {
            format!("Pairing with {name} didn’t work.")
        }
        PairEnd::Failed { words } => format!("Pairing with {name} didn’t work: {words}."),
    }
}

/// A number as a screen reader is to say it: digit by digit, not as hundreds
/// of thousands.
pub fn spoken(digits: &str) -> String {
    let digits = digits.chars().filter(char::is_ascii_digit);
    digits.map(String::from).collect::<Vec<_>>().join(" ")
}

/// "Linux · Tailscale", "SSH config".
pub fn machine(machine: &SshOffer) -> String {
    let from = match machine.on_tailnet {
        true => "Tailscale",
        false => "SSH config",
    };
    let known = [system(machine.platform), Some(from)];
    facts(known.into_iter().flatten().map(str::to_owned))
}

/// What unpairing takes from the other device first, since a lost phone is
/// why most people are here.
pub fn unpairing(name: &str, platform: Platform, mac: bool) -> String {
    let (name, here) = (device(name), here(mac));
    let agents = match runs_agents(platform) {
        true => ", and its agents leave your list",
        false => "",
    };
    format!("{name} can no longer reach {here}{agents}. To undo this, pair again.")
}

pub fn still_paired(why: &NotTaken) -> String {
    let why = match why {
        NotTaken::NotRunning => "The device couldn’t be reached.",
        NotTaken::Lost => "The answer was lost, so it may have been done.",
        NotTaken::Said(words) => words,
    };
    format!("It’s still paired: {why}")
}

pub fn not_changed(change: ListChange, name: &str) -> String {
    let change = match change {
        ListChange::Ignore => "ignored",
        ListChange::Restore => "restored",
        ListChange::Remove => "removed",
    };
    format!("{} wasn’t {change}", device(name))
}

pub fn step(step: &AddStepView, adding: &AddingView) -> String {
    let done = step.state == AddStepState::Done;
    match (step.step, done) {
        (AddStep::Connect, true) if !adding.user.is_empty() => {
            format!("Connected over SSH as {}", adding.user)
        }
        (AddStep::Connect, true) => "Connected over SSH".to_owned(),
        (AddStep::Install, true) => match &adding.found {
            Some(found) if found.installed => format!("Installed amux {}", found.version),
            Some(found) => format!("amux {} was there already", found.version),
            None => "Installed amux".to_owned(),
        },
        (AddStep::Start, true) => "amux is running".to_owned(),
        (AddStep::Pair, true) => "Paired".to_owned(),
        (AddStep::SignIn, true) => match (&adding.own_account, &adding.account) {
            (Some(own), _) => format!("Already signed in as {own}"),
            (None, Some(account)) => format!("Signed in as {account}"),
            (None, None) => "Signed in".to_owned(),
        },
        (AddStep::SignIn, false) => match (&adding.own_account, &adding.account) {
            (None, Some(account)) => format!("Signing in as {account}"),
            _ => doing(step.step).to_owned(),
        },
        (_, false) => doing(step.step).to_owned(),
    }
}

fn doing(step: AddStep) -> &'static str {
    match step {
        AddStep::Connect => "Connecting over SSH",
        AddStep::Install => "Installing amux",
        AddStep::Start => "Starting amux",
        AddStep::Pair => "Pairing",
        AddStep::SignIn => "Signing in",
    }
}

pub fn not_added(why: &AddFailed, step: AddStep, name: &str) -> String {
    match why {
        AddFailed::TooOld => format!(
            "The amux on {name} is too old to be added. Run `amux update` there, then try again."
        ),
        AddFailed::ThisDevice => format!("{name} is this device."),
        AddFailed::Said(words) => format!("{} didn’t work: {words}.", doing(step)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_the_one_it_was_where_the_person_is() {
        let now: Zoned = "2026-03-02T00:30[Europe/Berlin]".parse().expect("a time");
        for (at, said) in [
            ("2026-03-02T00:10[Europe/Berlin]", "today"),
            ("2026-03-01T23:50[Europe/Berlin]", "yesterday"),
            ("2026-02-28T23:50[Europe/Berlin]", "28 Feb"),
            ("2025-12-31T12:00[Europe/Berlin]", "31 Dec 2025"),
        ] {
            let at: Zoned = at.parse().expect("a time");
            assert_eq!(day(at.timestamp().as_millisecond(), &now), said);
        }
    }

    #[test]
    fn devices_are_named_as_somebody_would_say_them() {
        let names = ["a.local", "b", "c"].map(str::to_owned);
        assert_eq!(listed(&names[..1]), "a");
        assert_eq!(listed(&names[..2]), "a and b");
        assert_eq!(listed(&names), "a, b and c");
        assert_eq!(spoken("042 700"), "0 4 2 7 0 0");
    }
}

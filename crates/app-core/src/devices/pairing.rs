//! Pairing as every client shows it: the number both screens carry, and why
//! an attempt came to nothing. The terminal client and the command line say
//! it in the words here; the apps word it in their own languages.

use serde::Serialize;
use wire::pairing_error::Reason;

/// The number two people compare, as every screen shows it: "482 913".
pub fn pairing_digits(number: u32) -> String {
    format!("{:03} {:03}", number / 1000 % 1000, number % 1000)
}

/// Names as a sentence lists them: "iPhone", "iPhone and winvm",
/// "iPhone, nova and winvm".
pub(crate) fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// What a person can have done for their other devices as they pair or
/// unpair one: the offer, and the line once they took it up. None of the
/// words is for no names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Others {
    /// Pair it with them too.
    Pair,
    /// Have them forget it too.
    Unpair,
}

impl Others {
    /// "Also pair it with iPhone and winvm".
    pub fn offer(self, names: &[String]) -> String {
        let names = listed(names);
        match self {
            Others::Pair => format!("Also pair it with {names}"),
            Others::Unpair => format!("Unpair it from {names} too"),
        }
    }

    /// When it happens: each is told once it is connected, which may be
    /// now or days away.
    pub fn when(names: &[String]) -> String {
        match names {
            [only] => format!("When {only} is next on"),
            _ => "Each when it’s next on".to_owned(),
        }
    }

    /// "iPhone and winvm will pair with it when they’re next on."
    pub fn will(self, names: &[String]) -> String {
        let when = match names {
            [_] => "it’s",
            _ => "they’re",
        };
        let names = listed(names);
        match self {
            Others::Pair => format!("{names} will pair with it when {when} next on."),
            Others::Unpair => format!("{names} will unpair it too when {when} next on."),
        }
    }
}

/// Why a pairing came to nothing, told apart where a person does something
/// different about it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, uniffi::Enum)]
pub enum PairEnd {
    /// Its person said not now, or ignores this device; which is never said.
    SaidNo,
    /// It is pairing with another device.
    Busy,
    /// Two minutes passed with nobody saying yes there.
    Unanswered,
    /// Nothing answered at any address.
    Unreachable,
    /// The amux there is too old to be asked.
    TooOld,
    /// Only the relay reaches it, which the free plan does not carry to.
    NeedsPro,
    /// It is already paired under another key; `words` says with whom.
    AlreadyPaired { words: String },
    /// The code was used, is no longer shown, or is another device's.
    CodeUsed,
    /// Both devices are this one.
    ThisDevice,
    /// The ask was withdrawn, here or there.
    Withdrawn,
    /// The daemon's own words.
    Failed { words: String },
}

impl PairEnd {
    pub fn of(error: &wire::PairingError) -> PairEnd {
        match error.reason() {
            Reason::Declined => PairEnd::SaidNo,
            Reason::Busy | Reason::Resting => PairEnd::Busy,
            Reason::Timeout => PairEnd::Unanswered,
            Reason::Unreachable | Reason::NotAdmitted | Reason::Crossed => PairEnd::Unreachable,
            Reason::NeedsPro => PairEnd::NeedsPro,
            Reason::AlreadyPaired => PairEnd::AlreadyPaired {
                words: error.detail.clone(),
            },
            Reason::BadInvitation => PairEnd::CodeUsed,
            Reason::SelfPairing => PairEnd::ThisDevice,
            Reason::Withdrawn => PairEnd::Withdrawn,
            // Each app says it inside a sentence of its own.
            Reason::Unspecified | Reason::ProtocolViolation => PairEnd::Failed {
                words: error.detail.trim_end_matches('.').to_owned(),
            },
        }
    }

    /// What the asking device says, `name` being the other one.
    pub fn words(&self, name: &str) -> String {
        match self {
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
                format!("{name} is only reachable through amux’s relay, which needs Pro.")
            }
            PairEnd::AlreadyPaired { words } => words.clone(),
            PairEnd::CodeUsed => {
                format!("That code no longer works. Show a new one on {name}.")
            }
            PairEnd::ThisDevice => "That’s this device.".to_owned(),
            PairEnd::Withdrawn => "The request was withdrawn.".to_owned(),
            PairEnd::Failed { words } if words.is_empty() => {
                format!("Pairing with {name} didn’t work.")
            }
            PairEnd::Failed { words } => format!("Pairing with {name} didn’t work: {words}."),
        }
    }
}

/// What is suggested of a device just paired whose name another has. The
/// terminal client and the Rust desktop app say it in these words.
pub fn name_taken_words(name: &str) -> String {
    format!(
        "You have another device called {}. Renaming one, in its settings, tells them apart.",
        wire::bare_device_name(name)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_six_digits_in_two_groups() {
        for (number, shown) in [
            (482_913, "482 913"),
            (731_006, "731 006"),
            (7, "000 007"),
            (0, "000 000"),
        ] {
            assert_eq!(pairing_digits(number), shown);
        }
    }

    /// Both lines read right for one device and for several.
    #[test]
    fn the_others_are_named_in_one_sentence() {
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let (one, two): (Vec<String>, Vec<String>) =
            (names(&["winvm"]), names(&["iPhone", "winvm"]));
        for (others, names, offer, will) in [
            (
                Others::Pair,
                &one,
                "Also pair it with winvm",
                "winvm will pair with it when it’s next on.",
            ),
            (
                Others::Pair,
                &two,
                "Also pair it with iPhone and winvm",
                "iPhone and winvm will pair with it when they’re next on.",
            ),
            (
                Others::Unpair,
                &one,
                "Unpair it from winvm too",
                "winvm will unpair it too when it’s next on.",
            ),
        ] {
            assert_eq!(others.offer(names), offer);
            assert_eq!(others.will(names), will);
        }
        assert_eq!(Others::when(&one), "When winvm is next on");
        assert_eq!(Others::when(&two), "Each when it’s next on");
    }

    /// The other side never tells an ignored device that it is ignored, and
    /// neither do the words.
    #[test]
    fn every_reason_reads_as_a_sentence_about_the_device() {
        for reason in (0..=14).filter_map(|value| Reason::try_from(value).ok()) {
            let words = PairEnd::of(&wire::PairingError {
                reason: reason as i32,
                detail: "Already paired with studio. Unpair it first.".to_owned(),
                wait_ms: 0,
            })
            .words("studio");
            assert!(words.ends_with('.'), "{reason:?}: {words}");
            assert!(!words.to_lowercase().contains("ignore"), "{words}");
        }
    }
}

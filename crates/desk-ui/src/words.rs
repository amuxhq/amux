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
use app_core::{
    AwayReason, CallPhase, ComposerWait, Decision, DecisionView, ExploreVerb, Gone, Why,
};
use app_desk::DeskIntent;
use gui::brush::Drawing;
use gui::el::Offer;
use jiff::{Timestamp, Zoned};
use ui_format::AttachmentView;
use ui_state::Waiting;
use wire::AgentNameProblem;

use crate::does::Do;
use crate::icons;

/// The moment a screen is drawn at, where the person is and as they write a
/// time.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub at: Zoned,
    /// The day is written in two halves: "3:04 PM" rather than "15:04".
    pub halves: bool,
}

impl Now {
    pub fn ms(&self) -> i64 {
        self.at.timestamp().as_millisecond()
    }

    /// Another moment, where the person is.
    pub fn there(&self, at_ms: i64) -> Zoned {
        let at = Timestamp::from_millisecond(at_ms).unwrap_or(self.at.timestamp());
        at.to_zoned(self.at.time_zone().clone())
    }

    pub fn clock(&self, at: &Zoned) -> String {
        let written = if self.halves { "%-I:%M %p" } else { "%H:%M" };
        at.strftime(written).to_string()
    }
}

/// When something was, as short as says it: "15:04", "Yesterday 15:04",
/// "Thu, 3 Dec", "3 Dec 2025".
pub fn when(at_ms: i64, now: &Now) -> String {
    let (at, today) = (now.there(at_ms), now.at.date());
    if at.date() >= today {
        now.clock(&at)
    } else if at.date().tomorrow().is_ok_and(|next| next == today) {
        format!("Yesterday {}", now.clock(&at))
    } else if at.year() == today.year() {
        at.strftime("%a, %-d %b").to_string()
    } else {
        at.strftime("%-d %b %Y").to_string()
    }
}

/// What a control does, or why it cannot be used now.
pub fn offer<A: Clone + Into<DeskIntent>>(offered: &Offered<A, Why>) -> Offer<Do> {
    match offered {
        Offered::Hidden => Offer::Hidden,
        Offered::Disabled(why) => Offer::Off(why_not(why).to_owned()),
        Offered::Ready(act) => Offer::Ready(Do::Core(act.clone().into())),
    }
}

pub fn why_not(why: &Why) -> &'static str {
    match why {
        Why::NothingWritten => "Nothing is written",
        Why::NoLine => "No line is picked",
        Why::StillAttaching => "Still attaching",
        Why::NotCurrent(Waiting::CatchingUp) => "Catching up",
        Why::NotCurrent(Waiting::Detached) => "Not following the agent",
        Why::NotCurrent(Waiting::Reconnecting) => "Reconnecting",
        Why::Starting => "The agent is starting",
        Why::Working => "Working on it",
        Why::NotConfirmed => "Not confirmed yet",
        Why::NothingAnswered => "Nothing is answered",
        Why::NotFilledIn => "Something is missing",
        Why::Gone(Gone::Deleted) => "The agent was deleted",
        Why::Gone(Gone::Unlinked) => "Its device is no longer paired",
        Why::NoDeviceSignedIn => "No device in reach is signed in",
        Why::NightlyNeedsIt => "Nightly builds need it on",
        Why::NotRunning => "amux is not running on this device",
        Why::NoDevice => "No device is chosen",
        Why::OutOfReach => "The device is out of reach",
        Why::NoTerminals => "The agent’s device runs no terminals",
        Why::NoFolder => "No folder is chosen",
        Why::NoAgent => "The device has not said which agents it runs",
        Why::NoImages => "The agent takes no images",
        Why::NeedsUpdate => "Needs a newer amux",
        Why::StartedAgain => "It was started again",
        Why::NotAName(AgentNameProblem::Empty) => "A name cannot be empty",
        Why::NotAName(AgentNameProblem::TooLong) => "A name is at most 64 characters",
        Why::NotAName(AgentNameProblem::Characters) => {
            "A name is lowercase letters, digits and hyphens, starting with a letter or digit"
        }
        Why::TakesNoMessage => "The agent takes no messages",
        Why::WindowShut => "The window is closed",
        Why::SettingUp => "Finish setting up first",
        Why::NothingInFront => "Nothing is open",
        Why::NowhereToGo => "There is nowhere to go",
        Why::NoPreview => "No device shows its pages",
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

/// "4s", "1m 42s", "2h": whole seconds, rounded up, so a step that ran at
/// all never claims it took nothing.
pub fn duration(ms: i64) -> String {
    let seconds = (ms.max(0) + 999) / 1000;
    let minutes = seconds / 60;
    match (minutes / 60, minutes % 60, seconds % 60) {
        (0, 0, seconds) => format!("{seconds}s"),
        (0, minutes, 0) => format!("{minutes}m"),
        (0, minutes, seconds) => format!("{minutes}m {seconds}s"),
        (hours, 0, _) => format!("{hours}h"),
        (hours, minutes, _) => format!("{hours}h {minutes}m"),
    }
}

/// "1 file", "3 files".
pub fn count_of(count: u32, one: &str) -> String {
    plural(count as usize, one, &format!("{one}s"))
}

/// The same of what takes more than an s.
pub fn plural(count: usize, one: &str, many: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        count => format!("{count} {many}"),
    }
}

/// A device by its name, without the `.local` a Mac adds to its own on its
/// network, which is on every one of them.
pub fn device(name: &str) -> &str {
    let bare = name.len().checked_sub(".local".len()).filter(|at| *at > 0);
    match bare.and_then(|at| name.split_at_checked(at)) {
        Some((bare, end)) if end.eq_ignore_ascii_case(".local") => bare,
        _ => name,
    }
}

pub fn first_line(words: &str) -> &str {
    words.lines().next().unwrap_or_default()
}

/// The facts after a step's words.
pub fn facts(facts: impl IntoIterator<Item = String>) -> String {
    let kept: Vec<_> = facts.into_iter().filter(|fact| !fact.is_empty()).collect();
    kept.join(" · ")
}

/// Where a call stands, for a row whose verb does not say it.
pub fn state(phase: CallPhase, decided: bool) -> &'static str {
    match phase {
        CallPhase::Running => "running",
        CallPhase::Failed => "failed",
        CallPhase::Asking | CallPhase::Pending if !decided => "waiting",
        CallPhase::Denied if !decided => "denied",
        CallPhase::Cancelled if !decided => "cancelled",
        _ => "",
    }
}

/// What happened to a call, as its row's first word.
pub fn verb(
    phase: CallPhase,
    decision: Option<&Decision>,
    [wants, doing, done]: [&'static str; 3],
) -> &'static str {
    match (phase, decision.map(|decision| &decision.outcome)) {
        (CallPhase::Denied, _) => "Denied",
        (CallPhase::Cancelled, _) => "Cancelled",
        (CallPhase::Asking, _) => wants,
        (CallPhase::Pending | CallPhase::Running, _) => doing,
        (CallPhase::Succeeded, Some(DecisionView::Allowed)) => "Allowed",
        (CallPhase::Succeeded, Some(DecisionView::AutoApproved)) => "Auto-approved",
        (CallPhase::Succeeded | CallPhase::Failed, _) => done,
    }
}

pub fn explored(verb: ExploreVerb) -> &'static str {
    match verb {
        ExploreVerb::Read => "Read",
        ExploreVerb::Search => "Searched",
        ExploreVerb::List => "Listed",
        ExploreVerb::Fetch => "Fetched",
        ExploreVerb::WebSearch => "Searched the web",
    }
}

/// What a file or anything else put among words is called, and how much of it
/// there is.
pub fn chip_words(view: &AttachmentView) -> (String, String) {
    match view {
        AttachmentView::Image(blob) | AttachmentView::Video(blob) | AttachmentView::File(blob) => {
            (blob.name.clone(), bytes(blob.size))
        }
        AttachmentView::Text { name, lines, .. } => {
            let number = name.strip_prefix("pasted-");
            let ours = number.is_some_and(|it| it.parse::<u32>().is_ok()) || name.is_empty();
            let name = if ours { "Pasted text" } else { name };
            (name.to_owned(), count_of(*lines, "line"))
        }
        AttachmentView::SentReview { comments, .. } => {
            ("Review".to_owned(), count_of(*comments, "comment"))
        }
        AttachmentView::Page {
            title, comments, ..
        } => (title.clone(), count_of(*comments, "comment")),
        AttachmentView::Terminal(card) => {
            let name = match card.command.as_str() {
                "" => card.name.clone(),
                command => format!("$ {command}"),
            };
            (name, chat::outcome(card))
        }
        AttachmentView::Empty => ("Attachment".to_owned(), String::new()),
    }
}

pub fn chip_icon(view: &AttachmentView) -> Drawing {
    match view {
        AttachmentView::Image(_) => icons::IMAGE,
        AttachmentView::Video(_) => icons::PLAY,
        AttachmentView::File(_) => icons::PAPERCLIP,
        AttachmentView::Text { .. } => icons::FILE_TEXT,
        AttachmentView::SentReview { .. } => icons::MESSAGE_SQUARE_TEXT,
        AttachmentView::Page { .. } => icons::GLOBE,
        AttachmentView::Terminal(_) => icons::TERMINAL,
        AttachmentView::Empty => icons::PAPERCLIP,
    }
}

/// The words with a capital first.
pub fn capital(words: &str) -> String {
    let mut letters = words.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => String::new(),
    }
}

/// "812 B", "24 KB", "1.4 MB".
pub fn bytes(size: u64) -> String {
    const MEGA: u64 = 1024 * 1024;
    match size {
        0..1024 => format!("{size} B"),
        1024..MEGA => format!("{} KB", size / 1024),
        _ => format!("{:.1} MB", size as f64 / MEGA as f64),
    }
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
    use jiff::civil::date;
    use jiff::tz::TimeZone;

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

    #[test]
    fn a_time_of_today_is_a_clock_s_and_an_older_one_a_day_s() {
        let at = |date: jiff::civil::Date, hour| {
            let at = date.at(hour, 4, 0, 0).to_zoned(TimeZone::UTC);
            at.expect("a moment")
        };
        let now = at(date(2026, 12, 23), 9);
        let mut now = Now {
            at: now,
            halves: true,
        };
        let says = |then: Zoned| when(then.timestamp().as_millisecond(), &now);
        assert_eq!(says(at(date(2026, 12, 23), 0)), "12:04 AM");
        assert_eq!(says(at(date(2026, 12, 22), 15)), "Yesterday 3:04 PM");
        now.halves = false;
        let says = |then: Zoned| when(then.timestamp().as_millisecond(), &now);
        assert_eq!(says(at(date(2026, 12, 23), 9)), "09:04");
        assert_eq!(says(at(date(2026, 12, 22), 15)), "Yesterday 15:04");
        assert_eq!(says(at(date(2026, 12, 3), 15)), "Thu, 3 Dec");
        assert_eq!(says(at(date(2025, 12, 3), 15)), "3 Dec 2025");
    }
}

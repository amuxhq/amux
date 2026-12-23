//! What the desktop app says about the core's values.

use app_core::devices::AskView;
use app_core::kit::Offer as Offered;
use app_core::{
    AwayReason, CallPhase, ComposerWait, Decision, DecisionView, ExploreVerb, Gone, Why,
};
use app_desk::DeskIntent;
use gui::el::Offer;
use ui_state::Waiting;
use wire::AgentNameProblem;

use crate::does::Do;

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
            "Lowercase letters, digits and hyphens, starting with a letter or digit"
        }
        Why::TakesNoMessage => "The agent takes no messages",
        Why::WindowShut => "The window is closed",
        Why::SettingUp => "Finish setting up first",
        Why::NothingInFront => "Nothing is open",
        Why::NowhereToGo => "There is nowhere to go",
        Why::NoPreview => "No device shows its pages",
    }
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

/// What the message field says while nothing is written in it.
pub fn message_hint(wait: Option<&ComposerWait>, host: &str, working: bool) -> String {
    let why = match wait {
        None if working => return "Queue a message".to_owned(),
        None => return "Reply".to_owned(),
        Some(ComposerWait::CatchingUp) => "Catching up".to_owned(),
        Some(ComposerWait::Reconnecting) => "Reconnecting".to_owned(),
        Some(ComposerWait::HostAway { host: named, away }) => {
            let host = named.as_deref().unwrap_or(host);
            match away {
                AwayReason::DeviceRevoked => format!("{host} unpaired this device"),
                AwayReason::DeviceSignedOut => "This device is signed out".to_owned(),
                AwayReason::Offline | AwayReason::RelayNeedsPro => {
                    format!("{host} is out of reach")
                }
            }
        }
    };
    format!("{why} · your draft is kept")
}

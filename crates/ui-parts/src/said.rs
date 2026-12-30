//! What is said in the same words wherever these parts are drawn: what a
//! chat's rows did and how it came out, times, sizes, and what a file is
//! called. What an app says of itself and of the device it is on is its own.

use app_core::kit::Offer as Offered;
use app_core::{
    AgentStanding, AnswerView, CallPhase, CompactionKind, Decision, DecisionView, ExploreVerb,
    Gone, Notice, NoticeReason, PermissionGrant, Resolution, RunClause, RunClauseKind, RunCount,
    Scope, StandingCount, TurnEnding, TurnLine, Why,
};
use gui::brush::Drawing;
use gui::el::Offer;
use jiff::{Timestamp, Zoned};
use ui_format::AttachmentView;
use ui_format::terminal::TerminalCard;
use ui_state::Waiting;
use wire::{AgentNameProblem, BoundaryKind, ReviewStatus};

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

/// When something may be, within a day or two: "15:04", "15:04 tomorrow".
pub fn from_when(at_ms: i64, now: &Now) -> String {
    let at = now.there(at_ms);
    let today = now.at.date();
    match at.date() > today {
        true if today.tomorrow().is_ok_and(|next| next < at.date()) => {
            format!("{} on {}", now.clock(&at), at.strftime("%A"))
        }
        true => format!("{} tomorrow", now.clock(&at)),
        false => now.clock(&at),
    }
}

/// A notice about sandboxes as it is drawn, with the time in it if it has one.
pub fn dated(notice: &Notice, now: &Now) -> Notice {
    notice.dated(|at| from_when(at, now))
}

/// What a control does, or why it cannot be used now.
pub fn offer<T: Clone, A: From<T>>(offered: &Offered<T, Why>) -> Offer<A> {
    match offered {
        Offered::Hidden => Offer::Hidden,
        Offered::Disabled(why) => Offer::Off(why_not(why).to_owned()),
        Offered::Ready(act) => Offer::Ready(act.clone().into()),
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
        Why::NoKeyChosen => "Choose which key",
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
        Why::NoVault => "Save the first one in the amux app on a Mac or a phone",
        Why::NoProvider => "Nothing is connected for sandboxes to run on",
        Why::NoRepository => "No repository is chosen",
        Why::NotPushed => "The branch isn’t pushed yet",
        Why::NoSuchBranch => "There is no such branch",
        Why::StillLooking => "Still looking for the files to copy",
        Why::ProviderInTrouble => "Something has to be mended first",
        Why::GettingReady => "Sandboxes aren’t ready yet",
        Why::NoPreview => "No device shows its pages",
    }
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
            (name, outcome(card))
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

/// "Read 3 files, edited 2 files, ran 4 commands".
pub fn run(clauses: &[RunClause]) -> String {
    let said: Vec<_> = clauses.iter().map(clause).collect();
    capital(&said.join(", "))
}

/// How often: "twice", "3 times", and nothing for once or where that is not
/// known.
pub fn often(count: RunCount) -> String {
    match count {
        RunCount::Uncounted | RunCount::Exact(0 | 1) => String::new(),
        RunCount::Exact(2) => " twice".to_owned(),
        RunCount::Exact(count) => format!(" {count} times"),
        RunCount::AtLeast(count) => format!(" {count}+ times"),
    }
}

fn clause(clause: &RunClause) -> String {
    use RunClauseKind::*;
    // What was done, what it was done to, and that of just one.
    let (did, many, one) = match clause.kind {
        Reads => ("read", "files", "file"),
        Edits => ("edited", "files", "file"),
        Commands => ("ran", "commands", "command"),
        Searches => ("searched", "times", ""),
        Lists => ("listed", "folders", "folder"),
        Fetches => ("fetched", "pages", "page"),
        OtherTools => ("used", "tools", "tool"),
        Subagents => ("started", "subagents", "subagent"),
        Asked => {
            let of = clause.of.as_deref().unwrap_or_default();
            return format!("asked {of}{}", often(clause.count));
        }
        Denied => ("denied", "steps", "step"),
        Steps => ("took", "steps", "step"),
    };
    match (clause.kind, clause.count) {
        (Searches, RunCount::Uncounted) => did.to_owned(),
        (Searches, RunCount::Exact(1)) => format!("{did} once"),
        (_, RunCount::Uncounted) => format!("{did} {many}"),
        (_, RunCount::AtLeast(count)) => format!("{did} {count}+ {many}"),
        (_, RunCount::Exact(1)) => format!("{did} 1 {one}"),
        (_, RunCount::Exact(count)) => format!("{did} {count} {many}"),
    }
}

/// The facts after a step's words, and the decision on it. `said` is the
/// phase its verb was chosen by, where that already says what was decided.
pub fn meta(
    known: impl IntoIterator<Item = String>,
    decision: Option<&Decision>,
    said: Option<CallPhase>,
) -> String {
    let decided = decision.map(|decision| {
        let outcome = match decision.outcome {
            DecisionView::Allowed => "allowed",
            DecisionView::Denied => "denied",
            DecisionView::AutoApproved => "auto-approved",
            DecisionView::Dismissed => "dismissed",
        };
        let says = match decision.outcome {
            DecisionView::Denied => said == Some(CallPhase::Denied),
            DecisionView::Allowed | DecisionView::AutoApproved => {
                said == Some(CallPhase::Succeeded)
            }
            DecisionView::Dismissed => false,
        };
        let outcome = if says { "" } else { outcome };
        let granted = decision.granted.as_ref().map(grant).unwrap_or_default();
        facts([outcome.to_owned(), granted])
    });
    facts(known.into_iter().chain(decided))
}

/// What was allowed beyond the one call.
fn grant(grant: &PermissionGrant) -> String {
    match grant {
        PermissionGrant::Claude {
            subjects,
            directories,
            mode_name,
            destination,
            ..
        } => {
            let place = scope(destination);
            if !subjects.is_empty() {
                format!("always {} {place}", subjects.join(", "))
            } else if !directories.is_empty() {
                format!("access to {} {place}", directories.join(", "))
            } else if !mode_name.is_empty() {
                format!("switched to {mode_name}")
            } else {
                format!("always {place}")
            }
        }
        PermissionGrant::Session => "this session".to_owned(),
        PermissionGrant::Always => "always, in every project".to_owned(),
        PermissionGrant::CommandPrefix { words } => {
            format!("commands starting with {}", words.join(" "))
        }
        PermissionGrant::NetworkHosts { hosts } if hosts.is_empty() => "network access".to_owned(),
        PermissionGrant::NetworkHosts { hosts } => {
            format!("network access to {}", hosts.join(", "))
        }
    }
}

/// How far something allowed reaches, within a sentence.
pub fn scope(scope: &Scope) -> &str {
    match scope {
        Scope::Session => "this session",
        Scope::Project => "in this project",
        Scope::ProjectShared => "in this project, for everyone",
        Scope::User => "in every project",
        Scope::Other(other) => other,
    }
}

pub fn thinking(open: bool, took: Option<i64>) -> String {
    match took {
        _ if open => "Thinking".to_owned(),
        Some(ms) => format!("Thought for {}", duration(ms)),
        None => "Thought".to_owned(),
    }
}

/// How something the agent left running came out.
pub fn background_task(state: CallPhase, description: &str) -> String {
    let ended = match state {
        CallPhase::Failed => "Background task failed",
        CallPhase::Cancelled | CallPhase::Denied => "Background task stopped",
        CallPhase::Asking | CallPhase::Pending | CallPhase::Running => "Background task running",
        CallPhase::Succeeded => "Background task finished",
    };
    match first_line(description) {
        "" => ended.to_owned(),
        what => format!("{ended}: {what}"),
    }
}

/// A finished turn, as it ended: "Worked for 1m 31s".
pub fn turn_line(line: &TurnLine) -> String {
    let (ended, after) = match line.outcome {
        TurnEnding::Completed => ("Worked", "for"),
        TurnEnding::Stopped => ("Stopped", "after"),
        TurnEnding::Failed => ("Failed", "after"),
        TurnEnding::Exited | TurnEnding::Ended => ("Ended", "after"),
    };
    match line.duration_ms {
        Some(ms) => format!("{ended} {after} {}", duration(ms)),
        None => ended.to_owned(),
    }
}

/// What a fold says while opening it is under way, or why it cannot be.
pub fn unfolding(unreachable: bool, failed: bool, loading: bool, device: &str) -> Option<String> {
    if unreachable {
        Some(format!("Can’t reach {device}"))
    } else if failed {
        Some("Couldn’t load this turn".to_owned())
    } else {
        loading.then(|| "Loading…".to_owned())
    }
}

pub fn boundary(kind: BoundaryKind, cause: &str) -> String {
    let word = match kind {
        BoundaryKind::Started => "Started",
        BoundaryKind::Cleared => "Cleared",
        BoundaryKind::Compacted => "Compacted",
        BoundaryKind::Resumed => "Resumed",
        BoundaryKind::Forked => "Forked",
        BoundaryKind::Restarted => "Restarted",
        BoundaryKind::Exited => "Ended",
        BoundaryKind::DaemonLost => "amux stopped",
        BoundaryKind::Unspecified => "Session",
    };
    facts([word.to_owned(), cause.to_owned()])
}

/// "Compacted · 148k → 22k".
pub fn compaction(before: Option<u64>, after: Option<u64>, kind: CompactionKind) -> String {
    let word = match kind {
        CompactionKind::Idle => "Compacted while idle",
        CompactionKind::Automatic | CompactionKind::Manual => "Compacted",
    };
    let sizes = before.zip(after);
    let sizes = sizes.map(|(before, after)| format!("{} → {}", tokens(before), tokens(after)));
    let by = match kind {
        CompactionKind::Automatic => "automatic",
        CompactionKind::Idle | CompactionKind::Manual => "",
    };
    facts([word.to_owned(), sizes.unwrap_or_default(), by.to_owned()])
}

/// "812", "148k", "1.2M".
pub fn tokens(count: u64) -> String {
    match count {
        0..1000 => count.to_string(),
        1000..1_000_000 => format!("{}k", count / 1000),
        _ => format!("{:.1}M", count as f64 / 1e6),
    }
}

pub fn answer(answer: &AnswerView) -> String {
    if answer.hidden {
        return "answered (hidden)".to_owned();
    }
    if answer.skipped {
        return "Skipped".to_owned();
    }
    let other = answer.other.iter().map(|other| format!("“{other}”"));
    let picked: Vec<_> = answer.picked.iter().cloned().chain(other).collect();
    picked.join(", ")
}

/// How something the agent asked for came out.
pub fn resolution(resolution: Resolution, answered: String) -> String {
    let word = match resolution {
        Resolution::Open => "Asking",
        Resolution::Answered => return answered,
        Resolution::Declined => "Declined",
        Resolution::Cancelled => "Cancelled",
        Resolution::Replied => "Replied instead",
        Resolution::Dismissed => "Dismissed",
    };
    word.to_owned()
}

pub fn auto_review(status: ReviewStatus, word: &str) -> String {
    match status {
        ReviewStatus::Approved => "Auto-approved".to_owned(),
        ReviewStatus::Denied => "Auto-denied".to_owned(),
        ReviewStatus::InProgress => "Auto-reviewing".to_owned(),
        ReviewStatus::Timeout => "Auto-review timed out".to_owned(),
        ReviewStatus::Abort => "Auto-review stopped".to_owned(),
        ReviewStatus::Unspecified => format!("Auto-reviewed {word}"),
    }
}

/// A notice's own title, else its words' first line, else what cut the turn
/// short; and what is left of its words.
pub fn notice(reason: NoticeReason, title: &str, text: &str) -> (String, String) {
    if !title.is_empty() {
        return (title.to_owned(), text.trim().to_owned());
    }
    if text.trim().is_empty() {
        let said = match reason {
            NoticeReason::Agent => "",
            NoticeReason::Refusal => "The model refused to continue",
            NoticeReason::MaxTokens => "The turn reached the model’s token limit",
            NoticeReason::MaxTurnRequests => "The turn reached its limit on model requests",
        };
        return (said.to_owned(), String::new());
    }
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    (first.to_owned(), rest.trim().to_owned())
}

/// How one agent this one started stands.
pub fn standing(standing: AgentStanding) -> &'static str {
    match standing {
        AgentStanding::Running => "running",
        AgentStanding::NeedsYou => "waiting on you",
        AgentStanding::Idle => "idle",
        AgentStanding::Done => "done",
        AgentStanding::Stopped => "stopped",
        AgentStanding::Failed => "failed",
    }
}

/// "2 running".
pub fn standing_count(part: &StandingCount) -> String {
    format!("{} {}", part.count, standing(part.standing))
}

/// How long something has gone on, in whole seconds that have passed, so
/// that it starts from nothing.
pub fn clock(since_ms: i64, now_ms: i64) -> String {
    duration((now_ms - since_ms).max(0) / 1000 * 1000)
}

/// How a command whose output was sent went: "exit 101 · 42s".
pub fn outcome(card: &TerminalCard) -> String {
    let exit = card.exit_code.filter(|code| *code != 0);
    let exit = exit.map(|code| format!("exit {code}"));
    let took = card.duration_ms.map(|ms| duration(ms as i64));
    facts([exit, took].into_iter().flatten())
}

/// Words with what to press between pairs of asterisks: each part, and
/// whether it is that.
pub fn pressed(said: &str) -> impl Iterator<Item = (String, bool)> {
    let parts = said.split("**").enumerate();
    parts.map(|(at, part)| (part.to_owned(), at % 2 == 1))
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use jiff::tz::TimeZone;

    use super::*;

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

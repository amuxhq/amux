//! What a chat's rows say, and what stands around them.

use app_core::feed::NotRead;
use app_core::kit::Older;
use app_core::{
    ActivityNotice, AgentExit, AgentStanding, AnswerView, AwayReason, CallPhase, ChatProblem,
    CompactionKind, Decision, DecisionView, Gone, NoticeReason, PermissionGrant, Resolution,
    RunClause, RunClauseKind, RunCount, Scope, StandingCount, TurnEnding, TurnLine, Underway,
};
use ui_format::terminal::TerminalCard;
use wire::{BoundaryKind, ReviewStatus};

use super::devices::here;
use super::{capital, count_of, duration, facts, first_line};

/// "Read 3 files, edited 2 files, ran 4 commands".
pub fn run(clauses: &[RunClause]) -> String {
    let said: Vec<_> = clauses.iter().map(clause).collect();
    capital(&said.join(", "))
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
            NoticeReason::Refusal => "The model refused to go on",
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

/// What the agent is doing: its words, and the clock beside them.
pub fn activity(notice: &ActivityNotice, now_ms: i64) -> (String, Option<String>) {
    let clock = |since: i64| (since > 0).then(|| clock(since, now_ms));
    match notice {
        ActivityNotice::Working { since_ms } => ("Working".to_owned(), clock(*since_ms)),
        ActivityNotice::Thinking { .. } => ("Thinking".to_owned(), None),
        ActivityNotice::Running { since_ms, .. } => ("Running".to_owned(), clock(*since_ms)),
        ActivityNotice::SubagentsWorking { since_ms, .. } => {
            ("Waiting on subagents".to_owned(), clock(*since_ms))
        }
        ActivityNotice::SubagentsWaiting { summary, since_ms } => {
            let parts = summary.parts.iter().map(standing_count);
            let who = count_of(summary.total, "subagent");
            (facts([who].into_iter().chain(parts)), clock(*since_ms))
        }
        ActivityNotice::BackgroundJobs { count, .. } => {
            let jobs = count_of(*count, "background job");
            (format!("{jobs} running"), None)
        }
        ActivityNotice::Compacting { .. } => ("Compacting".to_owned(), None),
        ActivityNotice::SafetyCheck { .. } => ("Running safety checks".to_owned(), None),
        ActivityNotice::Retrying {
            attempt,
            max_attempts,
            retry_at_ms,
            ..
        } => {
            let of = max_attempts.map(|most| format!(" of {most}"));
            let words = format!("Retrying · attempt {attempt}{}", of.unwrap_or_default());
            let left = retry_at_ms.map(|at| at - now_ms).filter(|left| *left > 0);
            (words, left.map(|left| format!("in {}", duration(left))))
        }
    }
}

/// How long the clock beside those words reads as it does; nothing where there
/// is none.
pub fn activity_stands_for(notice: &ActivityNotice, now_ms: i64) -> Option<i64> {
    activity(notice, now_ms).1?;
    let from = match notice {
        ActivityNotice::Retrying {
            retry_at_ms: Some(at),
            ..
        } => *at,
        _ => crate::feed::began(notice),
    };
    Some(1000 - (now_ms - from).rem_euclid(1000))
}

/// How long something has gone on, in whole seconds that have passed, so
/// that it starts from nothing.
pub fn clock(since_ms: i64, now_ms: i64) -> String {
    duration((now_ms - since_ms).max(0) / 1000 * 1000)
}

pub fn older(older: Older, device: &str) -> Option<String> {
    match older {
        Older::Idle => None,
        Older::Loading => Some("Loading older messages…".to_owned()),
        Older::Unreachable => Some(format!("Can’t reach {device} for older messages")),
        Older::Failed => Some("Older messages could not be read.".to_owned()),
    }
}

/// What keeps a message of the person's on its way; nothing while nothing
/// does.
pub fn underway(underway: Underway, device: &str) -> Option<String> {
    match underway {
        Underway::Sending { waiting: false } => None,
        Underway::Sending { waiting: true } => Some(format!("waiting for {device}…")),
        Underway::MayNotHaveArrived => Some("may not have arrived".to_owned()),
    }
}

/// Why nothing more comes of a chat.
pub fn gone(gone: Gone) -> &'static str {
    match gone {
        Gone::Deleted => "This agent was deleted.",
        Gone::Unlinked => "This agent’s device is no longer paired.",
    }
}

/// Why a chat is not current; nothing where the person knows it already.
/// `resumes` is whether a message starts its agent again.
pub fn problem(problem: &ChatProblem, resumes: bool, mac: bool) -> Option<String> {
    match problem {
        ChatProblem::ExitedAway { exit, host, away } => {
            let away = out_of_reach(host.as_deref(), *away, mac);
            Some(match exited(exit) {
                Some(exited) => format!("{exited} {away}"),
                None => away,
            })
        }
        ChatProblem::Exited(exit) => exited(exit).map(|said| match resumes {
            true => {
                let stop = if said.ends_with(['.', '!', '?']) {
                    ""
                } else {
                    "."
                };
                format!("{said}{stop} A message resumes it.")
            }
            false => said,
        }),
        ChatProblem::HostAway { host, away } => Some(out_of_reach(host.as_deref(), *away, mac)),
        ChatProblem::Detached { host } => {
            Some(out_of_reach(host.as_deref(), AwayReason::Offline, mac))
        }
        ChatProblem::Reconnecting => Some("Reconnecting…".to_owned()),
        ChatProblem::CatchingUp => Some("Catching up…".to_owned()),
        ChatProblem::Refreshing => Some("Refreshing…".to_owned()),
    }
}

fn exited(exit: &AgentExit) -> Option<String> {
    match exit {
        AgentExit::Failed { detail: None } => Some("The agent ended.".to_owned()),
        AgentExit::Failed {
            detail: Some(detail),
        } => Some(format!("The agent ended: {detail}")),
        AgentExit::Settled => None,
        AgentExit::Finished => Some("The agent finished.".to_owned()),
        AgentExit::Stopped => Some("The agent stopped.".to_owned()),
    }
}

fn out_of_reach(device: Option<&str>, why: AwayReason, mac: bool) -> String {
    let device = device.map_or("Its device", super::device);
    match why {
        AwayReason::Offline => format!("{device} can’t be reached."),
        AwayReason::RelayNeedsPro => {
            format!("{device} is reached only through the relay, which needs Pro.")
        }
        AwayReason::DeviceSignedOut => {
            super::capital(&format!("{} is signed out of its account.", here(mac)))
        }
        AwayReason::DeviceRevoked => format!("{device} no longer trusts {}.", here(mac)),
    }
}

pub fn not_read(why: &NotRead) -> String {
    match why {
        NotRead::Unreachable(device) => format!(
            "Only {} has that message, and it can’t be reached.",
            super::device(device)
        ),
        NotRead::Failed => "That message couldn’t be read.".to_owned(),
    }
}

/// How a command whose output was sent went: "exit 101 · 42s".
pub fn outcome(card: &TerminalCard) -> String {
    let exit = card.exit_code.filter(|code| *code != 0);
    let exit = exit.map(|code| format!("exit {code}"));
    let took = card.duration_ms.map(|ms| duration(ms as i64));
    facts([exit, took].into_iter().flatten())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_that_ended_says_that_a_message_resumes_it() {
        let ended = |exit, resumes| problem(&ChatProblem::Exited(exit), resumes, true);
        assert_eq!(
            ended(AgentExit::Stopped, true).as_deref(),
            Some("The agent stopped. A message resumes it.")
        );
        let failed = || AgentExit::Failed {
            detail: Some("could not start".to_owned()),
        };
        assert_eq!(
            ended(failed(), true).as_deref(),
            Some("The agent ended: could not start. A message resumes it.")
        );
        assert_eq!(
            ended(failed(), false).as_deref(),
            Some("The agent ended: could not start")
        );
        // The feed has said why.
        assert_eq!(
            ended(AgentExit::Failed { detail: None }, true).as_deref(),
            Some("The agent ended. A message resumes it.")
        );
    }

    #[test]
    fn a_clock_and_a_countdown_are_drawn_again_as_they_move_on() {
        let next = |notice: &ActivityNotice, now| {
            let after = activity_stands_for(notice, now)?;
            let clock = |at| activity(notice, at).1;
            assert_eq!(clock(now), clock(now + after - 1));
            assert_ne!(clock(now), clock(now + after));
            Some(after)
        };
        let working = ActivityNotice::Working { since_ms: 10_000 };
        assert_eq!(next(&working, 12_400), Some(600));
        assert_eq!(next(&working, 13_000), Some(1000));
        let retrying = |retry_at_ms| ActivityNotice::Retrying {
            attempt: 2,
            max_attempts: Some(5),
            retry_at_ms,
            since_ms: 10_000,
        };
        assert_eq!(next(&retrying(Some(20_000)), 17_500), Some(500));
        assert_eq!(next(&retrying(Some(20_000)), 19_000), Some(1000));
        assert_eq!(next(&retrying(Some(20_000)), 20_000), None);
        assert_eq!(next(&retrying(None), 17_500), None);
    }
}

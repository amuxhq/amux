//! What is said around a chat's rows: what the agent is at, why the chat is
//! not current, what was not read.

use app_core::feed::NotRead;
use app_core::kit::Older;
use app_core::{ActivityNotice, AgentExit, AwayReason, ChatProblem, Gone, Underway};

use crate::said::{self, capital, count_of, duration, facts, standing_count};

/// What the agent is doing: its words, and the clock beside them.
pub fn activity(notice: &ActivityNotice, now_ms: i64) -> (String, Option<String>) {
    let clock = |since: i64| (since > 0).then(|| said::clock(since, now_ms));
    match notice {
        ActivityNotice::Working { since_ms } => ("Working".to_owned(), clock(*since_ms)),
        ActivityNotice::StartingSandbox { since_ms, words } => (words.clone(), clock(*since_ms)),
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
/// `resumes` is whether a message starts its agent again, and `here` what the
/// device the person is on is called: "this Mac".
pub fn problem(problem: &ChatProblem, resumes: bool, here: &str) -> Option<String> {
    match problem {
        ChatProblem::ExitedAway { exit, host, away } => {
            let away = out_of_reach(host.as_deref(), *away, here);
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
        ChatProblem::HostAway { host, away } => Some(out_of_reach(host.as_deref(), *away, here)),
        ChatProblem::Detached { host } => {
            Some(out_of_reach(host.as_deref(), AwayReason::Offline, here))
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

fn out_of_reach(device: Option<&str>, why: AwayReason, here: &str) -> String {
    let device = device.map_or("Its device", said::device);
    match why {
        AwayReason::Offline => format!("{device} can’t be reached."),
        AwayReason::RelayNeedsPro => {
            format!("{device} is reached only through the relay, which needs Pro.")
        }
        AwayReason::DeviceSignedOut => capital(&format!("{} is signed out of its account.", here)),
        AwayReason::DeviceRevoked => format!("{device} no longer trusts {}.", here),
    }
}

pub fn not_read(why: &NotRead) -> String {
    match why {
        NotRead::Unreachable(device) => format!(
            "Only {} has that message, and it can’t be reached.",
            said::device(device)
        ),
        NotRead::Failed => "That message couldn’t be read.".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_that_ended_says_that_a_message_resumes_it() {
        let ended = |exit, resumes| problem(&ChatProblem::Exited(exit), resumes, "this Mac");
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

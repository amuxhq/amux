//! The words a chat says around its rows: how an agent ended, what stands
//! in the way of sending, and the notices over its composer.

use app_core::{AgentExit, FREE_PLAN_AWAY, Reach};
use ratatui::text::{Line, Span};
use ui_state::{Composer, JobStop};

use super::draw::{ROUNDED, framed};
use super::feed;
use crate::text::{self, push};
use crate::theme::Theme;

/// "finished", "stopped" or "ended": how an exited agent ended, as its
/// chat's header has it. None for one the person settled, which they know.
pub(crate) fn exit_words(exit: &AgentExit) -> Option<&'static str> {
    match exit {
        AgentExit::Failed { .. } => Some("ended"),
        AgentExit::Settled => None,
        AgentExit::Finished => Some("finished"),
        AgentExit::Stopped => Some("stopped"),
    }
}

/// A provider subagent's composer: no field, since it takes no messages,
/// only who runs it, and how its stop stands once one went (stopping, or
/// the provider's refusal).
pub(crate) fn native_box(
    who: &str,
    stop: &JobStop,
    controls: &app_core::ControlsSummary,
    width: usize,
    theme: Theme,
) -> Vec<Line<'static>> {
    const MARGIN: usize = 2;
    let inner = width.saturating_sub(2 * MARGIN + 4).max(1);
    let said = format!("{who} runs this subagent · it takes no messages");
    let mut body = vec![Line::from(Span::styled(
        text::ellipsize(&said, inner),
        theme.muted(),
    ))];
    match stop {
        JobStop::Stopping => body.push(Line::from(Span::styled("Stopping…", theme.faint()))),
        JobStop::Refused { error, .. } => {
            let words = format!("Could not stop it: {}", text::first_line(error));
            body.extend(
                text::wrap(&words, inner)
                    .into_iter()
                    .map(|line| Line::from(Span::styled(line, theme.error()))),
            );
        }
        JobStop::Offered { .. } | JobStop::Unavailable => {}
    }
    framed(body, theme.hairline(), &ROUNDED, controls, width, theme).0
}

/// The answer to an agent's start was lost.
pub(crate) const START_UNKNOWN: &str = "It isn’t known whether the agent started";

/// The notice above the composer of a new agent nobody here knows to have
/// started: what happened, and that the chat goes on by itself if it did,
/// so starting it again may make a second.
pub(crate) fn start_unknown_notice(host: &str, width: usize, theme: Theme) -> Vec<Line<'static>> {
    const INDENT: usize = 4;
    let mut head = Line::from(vec![
        Span::raw(" ".repeat(INDENT - 2)),
        Span::styled("● ", theme.attention()),
    ]);
    push(&mut head, START_UNKNOWN, theme.text(), width);
    let detail = format!(
        "The connection dropped before {host} answered. If it did start, this chat carries on."
    );
    let inner = width.saturating_sub(INDENT + 2).max(1);
    let detail = text::wrap(&detail, inner).into_iter().map(|part| {
        let mut line = Line::from(" ".repeat(INDENT));
        push(&mut line, part, theme.muted(), width);
        line
    });
    std::iter::once(head).chain(detail).collect()
}

/// Why the composer cannot send while the link to the agent's host is
/// down, for the box's edge; None when it can.
pub(crate) fn waiting_words(composer: &Composer, host: &str, reach: Reach) -> Option<String> {
    Some(
        match app_core::composer_wait(composer, reach, Some(host))? {
            app_core::ComposerWait::HostAway { host, away } => {
                let host = host.as_deref().unwrap_or("");
                match away {
                    app_core::AwayReason::DeviceRevoked => format!("{host} unpaired this device"),
                    app_core::AwayReason::DeviceSignedOut => {
                        format!("{host} is out of reach · this device is signed out")
                    }
                    app_core::AwayReason::RelayNeedsPro => {
                        format!("{host} is away · {FREE_PLAN_AWAY}")
                    }
                    app_core::AwayReason::Offline => format!("{host} is out of reach"),
                }
            }
            // The client talks only to this machine's daemon: reconnecting is
            // that daemon gone, never the agent's host, as home says it.
            app_core::ComposerWait::Reconnecting => "reconnecting to amux".to_owned(),
            app_core::ComposerWait::CatchingUp => "catching up".to_owned(),
        },
    )
}

/// In place of the composer once an agent that cannot be resumed has
/// exited: its program cannot reopen the conversation, so there is nothing
/// to type into, and nothing is passed off as a resume.
pub(crate) fn ended_box(
    who: &str,
    controls: &app_core::ControlsSummary,
    width: usize,
    theme: Theme,
) -> Vec<Line<'static>> {
    const MARGIN: usize = 2;
    let inner = width.saturating_sub(2 * MARGIN + 4).max(1);
    let said = format!("Ended · {who} can’t reopen this conversation");
    let body = text::wrap(&said, inner)
        .into_iter()
        .map(|line| Line::from(Span::styled(line, theme.muted())))
        .collect();
    framed(body, theme.hairline(), &ROUNDED, controls, width, theme).0
}

/// While the agent works, one quiet line that it is, and for how long at
/// `now_ms`, in whole seconds once there is one. What it is doing shows as
/// live steps in the feed, so a call in flight is the turn's work, timed
/// with the turn. While the agent waits on its subagents and one of them
/// waits on the person, the line says how they stand, as their group's row
/// does, from `live`: the subagents the chat's rows opened that are still
/// live.
pub(crate) fn quiet_activity(
    notice: &app_core::ActivityNotice,
    live: &app_core::GroupState,
    now_ms: i64,
    width: usize,
    theme: Theme,
) -> Line<'static> {
    let mut line = Line::from(Span::raw("    "));
    let (since, retry_at_ms) = match notice {
        app_core::ActivityNotice::SubagentsWaiting { since_ms, .. } => {
            for (at, (words, ink)) in feed::group_words(live, theme).into_iter().enumerate() {
                if at > 0 {
                    push(&mut line, " · ", theme.faint(), width);
                }
                push(&mut line, words, ink, width);
            }
            (*since_ms, None)
        }
        app_core::ActivityNotice::Running { turn_since_ms, .. } => {
            push(&mut line, "Working", theme.muted(), width);
            (*turn_since_ms, None)
        }
        app_core::ActivityNotice::Working { since_ms } => {
            push(&mut line, "Working", theme.muted(), width);
            (*since_ms, None)
        }
        app_core::ActivityNotice::StartingSandbox { since_ms, words } => {
            push(&mut line, words, theme.muted(), width);
            (*since_ms, None)
        }
        app_core::ActivityNotice::Thinking { since_ms } => {
            push(&mut line, "Thinking", theme.muted(), width);
            (*since_ms, None)
        }
        app_core::ActivityNotice::SubagentsWorking { count, since_ms } => {
            push(
                &mut line,
                format!(
                    "{count} subagent{} working",
                    if *count == 1 { "" } else { "s" }
                ),
                theme.muted(),
                width,
            );
            (*since_ms, None)
        }
        app_core::ActivityNotice::BackgroundJobs { count, since_ms } => {
            push(
                &mut line,
                format!(
                    "{count} background job{} running",
                    if *count == 1 { "" } else { "s" }
                ),
                theme.muted(),
                width,
            );
            (*since_ms, None)
        }
        app_core::ActivityNotice::Compacting { since_ms } => {
            push(&mut line, "Compacting", theme.muted(), width);
            (*since_ms, None)
        }
        app_core::ActivityNotice::SafetyCheck { since_ms } => {
            push(&mut line, "Running safety checks", theme.muted(), width);
            (*since_ms, None)
        }
        app_core::ActivityNotice::Retrying {
            attempt,
            max_attempts,
            retry_at_ms,
            since_ms,
        } => {
            let words = match max_attempts {
                Some(max) => format!("Retrying · attempt {attempt} of {max}"),
                None => format!("Retrying · attempt {attempt}"),
            };
            push(&mut line, words, theme.muted(), width);
            (*since_ms, Some(*retry_at_ms))
        }
    };
    if let Some(retry_at_ms) = retry_at_ms {
        // How long until the next attempt says more than how long since the
        // last.
        let left = retry_at_ms.map_or(0, |at| at - now_ms);
        if left >= 1_000 {
            let left = text::duration(left - left % 1_000);
            push(&mut line, format!(" · in {left}"), theme.faint(), width);
        }
    } else {
        // Nobody may know since when.
        let ms = if since > 0 { now_ms - since } else { 0 };
        if ms >= 1_000 {
            let elapsed = text::duration(ms - ms % 1_000);
            push(&mut line, format!(" · {elapsed}"), theme.faint(), width);
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use crate::theme::Theme;

    fn retrying(now_ms: i64, retry_at_ms: Option<i64>) -> String {
        let activity = ui_state::Activity {
            kind: ui_state::ActivityKind::Retrying {
                attempt: 6,
                max_attempts: 10,
                retry_at_ms,
            },
            since_ms: 1_000,
            turn_since_ms: 1_000,
        };
        let live = app_core::GroupState::default();
        let notice = app_core::activity_notice(&activity, &live);
        let line = super::quiet_activity(&notice, &live, now_ms, 80, Theme::default());
        let words: String = line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        words.trim().to_owned()
    }

    #[test]
    fn a_retry_says_when_the_next_attempt_is() {
        assert_eq!(
            retrying(3_000, Some(22_000)),
            "Retrying · attempt 6 of 10 · in 19s"
        );
        assert_eq!(retrying(22_000, Some(22_000)), "Retrying · attempt 6 of 10");
        assert_eq!(retrying(3_000, None), "Retrying · attempt 6 of 10");
    }
}

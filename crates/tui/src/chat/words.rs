//! The words a chat says around its rows: how an agent ended, what stands
//! in the way of sending, and the notices over its composer.

use app_core::{ExitCause, FREE_PLAN_AWAY, Reach, RowKind};
use ratatui::text::{Line, Span};
use ui_state::{Composer, JobStop};

use super::draw::{ROUNDED, framed};
use super::feed;
use crate::text::{self, push};
use crate::theme::Theme;

fn exit_badge_words(exit: &app_core::AgentExit) -> String {
    match exit {
        app_core::AgentExit::Failed { detail } => detail.clone(),
        app_core::AgentExit::Settled => "settled".to_owned(),
        app_core::AgentExit::Finished => "finished".to_owned(),
        app_core::AgentExit::Stopped => "stopped".to_owned(),
    }
}

/// "finished", "stopped", "settled", or why it failed ("Claude exited:
/// exit code 1"): how an exited agent's feed ends. An agent the person
/// settled says so, since that is what they did; why one failed outranks
/// it, and nobody stopped one that failed, so it is not said to be stopped.
pub(crate) fn exit_words(cause: &ExitCause, settled: bool) -> String {
    exit_badge_words(&app_core::AgentExit::of(cause, settled))
}

/// Whether the feed already says `words`, how the agent ended: the newest
/// turn closes with them, as a turn the provider exited under does
/// ("Claude exited: exit code 1").
pub(crate) fn ends_with_exit(rows: &[app_core::Row], words: &str) -> bool {
    rows.iter()
        .rev()
        .find_map(|row| match (&row.closing, &row.kind) {
            (Some(closing), _) => Some(closing.words == words),
            (None, RowKind::TurnLine(_) | RowKind::Prompt { .. }) => Some(false),
            _ => None,
        })
        .unwrap_or(false)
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

/// The notice for an agent whose account needs signing in: who, the
/// account and what went wrong, how to sign in, and that sending tries
/// again. Nothing here can sign in for you, so there are no choices; the
/// provider's next good answer takes the notice away.
pub(crate) fn sign_in_notice(
    host: &str,
    sign_in: &app_core::SignInView,
    width: usize,
    theme: Theme,
) -> Vec<Line<'static>> {
    // The notice's words line up with the composer's text below it.
    const INDENT: usize = 4;
    let inner = width.saturating_sub(INDENT + 2).max(1);
    let who = &sign_in.provider_name;
    let steps = sign_in_steps(who, &sign_in.hint);
    let indented = || Line::from(" ".repeat(INDENT));
    let mut lines = Vec::new();
    let mut head = Line::from(vec![
        Span::raw(" ".repeat(INDENT - 2)),
        Span::styled("● ", theme.attention()),
    ]);
    push(
        &mut head,
        format!("{who} needs you to sign in"),
        theme.text(),
        width,
    );
    lines.push(head);
    let what = match sign_in.state {
        wire::SignInState::Failed => "Sign-in failed",
        _ => "Signed out",
    };
    let mut status = indented();
    push(&mut status, what, theme.muted(), width);
    if !sign_in.account.is_empty() {
        push(
            &mut status,
            format!(" · {}", sign_in.account),
            theme.muted(),
            width,
        );
    }
    lines.push(status);
    for part in text::wrap(&sign_in.message, inner) {
        if part.is_empty() {
            continue;
        }
        let mut line = indented();
        push(&mut line, part, theme.faint(), width);
        lines.push(line);
    }
    let mut how = indented();
    for (words, code) in steps {
        push(
            &mut how,
            words,
            if code { theme.code() } else { theme.text() },
            width,
        );
    }
    push(&mut how, format!(" on {host}."), theme.text(), width);
    lines.push(how);
    let mut retry = indented();
    push(
        &mut retry,
        "Signed in elsewhere? Send a message to try again.",
        theme.muted(),
        width,
    );
    lines.push(retry);
    lines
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

/// How to sign in, in the provider's words as its host gives them, said on
/// the agent's host: its closing stop gives way to where. What the words
/// mark as code (`opencode auth login`) is drawn as code. Without any,
/// amux can only say to sign in.
fn sign_in_steps(who: &str, hint: &str) -> Vec<(String, bool)> {
    let hint = hint.trim().trim_end_matches('.');
    if hint.is_empty() {
        return vec![(format!("Sign in to {who}"), false)];
    }
    hint.split('`')
        .enumerate()
        .filter(|(_, part)| !part.is_empty())
        .map(|(at, part)| (part.to_owned(), at % 2 == 1))
        .collect()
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
                        format!("{host} is away · this device is signed out")
                    }
                    app_core::AwayReason::RelayNeedsPro => {
                        format!("{host} is away · {FREE_PLAN_AWAY}")
                    }
                    app_core::AwayReason::Offline => format!("{host} is away"),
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
    let said = format!("Ended · {who} can't reopen this conversation");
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
    activity: &ui_state::Activity,
    live: &app_core::GroupState,
    now_ms: i64,
    width: usize,
    theme: Theme,
) -> Line<'static> {
    let notice = app_core::activity_notice(activity, live);
    let mut line = Line::from(Span::raw("    "));
    let (since, retry_at_ms) = match &notice {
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
        let ms = (now_ms - since).max(0);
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
        let line = super::quiet_activity(&activity, &live, now_ms, 80, Theme::default());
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

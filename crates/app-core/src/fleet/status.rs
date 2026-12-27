//! Localization-ready semantic status enums for all clients.
//!
//! Every precedence rule (exit cause vs settled, host-away vs exit, composer
//! waiting, settle-warning combinations, activity escalation, reading state,
//! permission details, compaction kind, notice fallback) lives once here with **zero English strings**. Each client
//! maps these variants 1:1 to whole-sentence localized strings.

use serde::Serialize;
use ui_state::{
    Activity, ActivityKind, Composer, ExitCause, Key, PhaseView, SessionState, Waiting,
};
use wire::Filing;

use crate::feed::fold::exit_closing;
use crate::feed::rows::NoticeReason;
use crate::feed::subagents::{GroupState, SubagentGroupSummary};
use crate::fleet::projection::{Offline, Reach, SettleTurn, SettleWarning};
use crate::settings::choices::PermissionChoice;

/// Semantic emphasis / severity shared across TUI, Apple, and Android.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Tone {
    /// Secondary / subdued (catching up, refreshing, finished, settled).
    Quiet,
    /// Neutral muted (idle, resume hint, routine working).
    Muted,
    /// Needs the person's attention (open ask, subagent waiting on you).
    Attention,
    /// Degraded or cautionary (host away, detached, usage limit, revoked).
    Warning,
    /// Failure or refusal.
    Error,
}

/// How an exited agent ended, in strict precedence order:
/// `Failed` > `Settled` > `Finished` > `Stopped`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum AgentExit {
    /// Process or provider failed with its own diagnostic (opaque, not
    /// localized). None in a chat whose last turn closes with it: the feed
    /// has said why, and what stands around it is left to say what can be
    /// done.
    Failed { detail: Option<String> },
    /// Person settled the agent and it did not fail.
    Settled,
    /// Completed normally.
    Finished,
    /// Stopped or ended without failing or settling.
    Stopped,
}

impl AgentExit {
    pub fn of(cause: &ExitCause, settled: bool) -> Self {
        match cause {
            ExitCause::Failed(detail) => Self::Failed {
                detail: Some(detail.clone()),
            },
            _ if settled => Self::Settled,
            ExitCause::Finished => Self::Finished,
            ExitCause::Ended => Self::Stopped,
        }
    }

    pub fn tone(&self) -> Tone {
        match self {
            Self::Failed { .. } => Tone::Error,
            Self::Settled | Self::Finished | Self::Stopped => Tone::Quiet,
        }
    }
}

/// Why a host cannot be reached, with zero English strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum AwayReason {
    /// Host is unreachable (plain offline).
    Offline,
    /// Only reachable via relay, which requires Pro on the free plan.
    RelayNeedsPro,
    /// This client device is signed out of its account.
    DeviceSignedOut,
    /// The host unpaired / revoked this client device.
    DeviceRevoked,
}

impl AwayReason {
    pub fn of(reach: Reach) -> Option<Self> {
        match reach {
            Reach::Online(_) => None,
            Reach::Away => Some(Self::RelayNeedsPro),
            Reach::Offline(Offline::Plain) => Some(Self::Offline),
            Reach::Offline(Offline::SignedOut) => Some(Self::DeviceSignedOut),
            Reach::Offline(Offline::Revoked) => Some(Self::DeviceRevoked),
        }
    }
}

/// What the chat header or status line reports when there is a problem or
/// non-live standing (`None` when live and current).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ChatProblem {
    /// Agent exited AND its host is away (whole-sentence variants per client).
    ExitedAway {
        exit: AgentExit,
        host: Option<String>,
        away: AwayReason,
    },
    /// Agent exited while its host is reachable. Never one that is settled:
    /// the person did that, so there is nothing to tell them.
    Exited(AgentExit),
    /// Host is away / offline while the agent is not exited.
    HostAway {
        host: Option<String>,
        away: AwayReason,
    },
    /// Stream detached even though host currently reports online.
    Detached {
        host: Option<String>,
    },
    Reconnecting,
    CatchingUp,
    Refreshing,
}

impl ChatProblem {
    pub fn tone(&self) -> Tone {
        match self {
            Self::Exited(exit) => exit.tone(),
            Self::ExitedAway { .. }
            | Self::HostAway { .. }
            | Self::Detached { .. }
            | Self::Reconnecting => Tone::Warning,
            Self::CatchingUp | Self::Refreshing => Tone::Quiet,
        }
    }
}

/// Resolves the chat status problem in strict precedence order for a session.
pub fn chat_problem(state: &SessionState, reach: Reach, host: Option<&str>) -> Option<ChatProblem> {
    let host = host.filter(|h| !h.is_empty()).map(str::to_owned);
    let settled = state.agent().filing() == Filing::Closed;
    if let PhaseView::Exited { cause } = state.phase() {
        let mut exit = AgentExit::of(&cause, settled);
        if let AgentExit::Failed { detail } = &mut exit
            && *detail == exit_closing(state)
        {
            *detail = None;
        }
        return match AwayReason::of(reach) {
            Some(away) => Some(ChatProblem::ExitedAway { exit, host, away }),
            None if exit == AgentExit::Settled => None,
            None => Some(ChatProblem::Exited(exit)),
        };
    }
    match state.composer() {
        Composer::Waiting(Waiting::Detached) => match AwayReason::of(reach) {
            Some(away) => Some(ChatProblem::HostAway { host, away }),
            None => Some(ChatProblem::Detached { host }),
        },
        Composer::Waiting(Waiting::Reconnecting) => Some(ChatProblem::Reconnecting),
        Composer::Waiting(Waiting::CatchingUp) => Some(ChatProblem::CatchingUp),
        _ if state.reset_pending() => Some(ChatProblem::Refreshing),
        _ => None,
    }
}

/// Why the composer is waiting for a link before sending.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ComposerWait {
    HostAway {
        host: Option<String>,
        away: AwayReason,
    },
    Reconnecting,
    CatchingUp,
}

/// Resolves composer waiting state, mapping `Waiting::Detached` onto the host's
/// reach reason (`AwayReason::Offline` fallback when detached while online).
pub fn composer_wait(
    composer: &Composer,
    reach: Reach,
    host: Option<&str>,
) -> Option<ComposerWait> {
    let host = host.filter(|h| !h.is_empty()).map(str::to_owned);
    match composer {
        Composer::Waiting(Waiting::Detached) => Some(ComposerWait::HostAway {
            host,
            away: AwayReason::of(reach).unwrap_or(AwayReason::Offline),
        }),
        Composer::Waiting(Waiting::Reconnecting) => Some(ComposerWait::Reconnecting),
        Composer::Waiting(Waiting::CatchingUp) => Some(ComposerWait::CatchingUp),
        Composer::Send | Composer::Resume | Composer::Native { .. } | Composer::Ended => None,
    }
}

/// Closed set of what settling an agent cuts short, with zero fragment glue
/// (no `" and "` concatenation across locales). Each client maps each variant
/// directly to one complete localized sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum SettleCuts {
    Working,
    WorkingAndJobs { jobs: u32 },
    WorkingAndSubagents { subagents: u32 },
    WorkingAndBoth { jobs: u32, subagents: u32 },
    NeedsYou,
    NeedsYouAndJobs { jobs: u32 },
    NeedsYouAndSubagents { subagents: u32 },
    NeedsYouAndBoth { jobs: u32, subagents: u32 },
    Jobs { jobs: u32 },
    Subagents { subagents: u32 },
    JobsAndSubagents { jobs: u32, subagents: u32 },
}

/// Computes the closed [`SettleCuts`] variant from raw warning fields.
pub fn settle_cuts(turn: Option<SettleTurn>, jobs: u32, subagents: u32) -> Option<SettleCuts> {
    match (turn, jobs > 0, subagents > 0) {
        (Some(SettleTurn::Working), false, false) => Some(SettleCuts::Working),
        (Some(SettleTurn::Working), true, false) => Some(SettleCuts::WorkingAndJobs { jobs }),
        (Some(SettleTurn::Working), false, true) => {
            Some(SettleCuts::WorkingAndSubagents { subagents })
        }
        (Some(SettleTurn::Working), true, true) => {
            Some(SettleCuts::WorkingAndBoth { jobs, subagents })
        }
        (Some(SettleTurn::NeedsYou), false, false) => Some(SettleCuts::NeedsYou),
        (Some(SettleTurn::NeedsYou), true, false) => Some(SettleCuts::NeedsYouAndJobs { jobs }),
        (Some(SettleTurn::NeedsYou), false, true) => {
            Some(SettleCuts::NeedsYouAndSubagents { subagents })
        }
        (Some(SettleTurn::NeedsYou), true, true) => {
            Some(SettleCuts::NeedsYouAndBoth { jobs, subagents })
        }
        (None, true, false) => Some(SettleCuts::Jobs { jobs }),
        (None, false, true) => Some(SettleCuts::Subagents { subagents }),
        (None, true, true) => Some(SettleCuts::JobsAndSubagents { jobs, subagents }),
        (None, false, false) => None,
    }
}

impl SettleWarning {
    /// The structured combination of live work that settling cuts short.
    pub fn cuts_summary(&self) -> Option<SettleCuts> {
        settle_cuts(self.turn, self.background_jobs, self.subagents)
    }
}

/// What an active agent is doing, with subagent escalation (`live.needs_you`),
/// `max_attempts == 0` normalization, and elapsed-clock timestamp resolved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ActivityNotice {
    Working {
        since_ms: i64,
    },
    /// A message has waited a while for the sandbox its agent is in, or that
    /// is being set up: `words` say which. Nobody may know since when, which
    /// is 0 then.
    StartingSandbox {
        since_ms: i64,
        words: String,
    },
    Thinking {
        since_ms: i64,
    },
    Running {
        key: Key,
        since_ms: i64,
        turn_since_ms: i64,
    },
    SubagentsWorking {
        count: u32,
        since_ms: i64,
    },
    SubagentsWaiting {
        summary: SubagentGroupSummary,
        since_ms: i64,
    },
    BackgroundJobs {
        count: u32,
        since_ms: i64,
    },
    Compacting {
        since_ms: i64,
    },
    SafetyCheck {
        since_ms: i64,
    },
    Retrying {
        attempt: u32,
        max_attempts: Option<u32>,
        retry_at_ms: Option<i64>,
        since_ms: i64,
    },
}

/// Resolves an [`Activity`] + live subagent [`GroupState`] into a semantic
/// [`ActivityNotice`].
pub fn activity_notice(activity: &Activity, live: &GroupState) -> ActivityNotice {
    let elapsed_since = match &activity.kind {
        ActivityKind::Working | ActivityKind::Running { .. } => activity.turn_since_ms,
        _ => activity.since_ms,
    };
    match &activity.kind {
        ActivityKind::Working => ActivityNotice::Working {
            since_ms: elapsed_since,
        },
        ActivityKind::Thinking => ActivityNotice::Thinking {
            since_ms: elapsed_since,
        },
        ActivityKind::Running { key } => ActivityNotice::Running {
            key: key.clone(),
            since_ms: activity.since_ms,
            turn_since_ms: activity.turn_since_ms,
        },
        ActivityKind::Subagents { count } => {
            if live.needs_you > 0 {
                ActivityNotice::SubagentsWaiting {
                    summary: live.summary.clone(),
                    since_ms: elapsed_since,
                }
            } else {
                ActivityNotice::SubagentsWorking {
                    count: *count,
                    since_ms: elapsed_since,
                }
            }
        }
        ActivityKind::Background { jobs } => ActivityNotice::BackgroundJobs {
            count: *jobs,
            since_ms: elapsed_since,
        },
        ActivityKind::Compacting => ActivityNotice::Compacting {
            since_ms: elapsed_since,
        },
        ActivityKind::SafetyCheck => ActivityNotice::SafetyCheck {
            since_ms: elapsed_since,
        },
        ActivityKind::Retrying {
            attempt,
            max_attempts,
            retry_at_ms,
        } => ActivityNotice::Retrying {
            attempt: *attempt,
            max_attempts: (*max_attempts > 0).then_some(*max_attempts),
            retry_at_ms: *retry_at_ms,
            since_ms: elapsed_since,
        },
    }
}

/// Precedence for loading/failure state of an opened turn or earlier work:
/// `Unreachable` > `Failed` > `Loading`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ReadingState {
    Unreachable,
    Failed,
    Loading,
}

pub fn reading_state(unreachable: bool, failed: bool, loading: bool) -> Option<ReadingState> {
    if unreachable {
        Some(ReadingState::Unreachable)
    } else if failed {
        Some(ReadingState::Failed)
    } else if loading {
        Some(ReadingState::Loading)
    } else {
        None
    }
}

/// Why a permission option carries explanatory detail, in strict precedence:
/// `Unlisted` > `NeverAsks` > `NotSettable`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum PermissionDetail {
    Unlisted,
    NeverAsks,
    NotSettable,
}

pub fn permission_detail(choice: &PermissionChoice) -> Option<PermissionDetail> {
    if choice.unlisted {
        Some(PermissionDetail::Unlisted)
    } else if choice.never_asks {
        Some(PermissionDetail::NeverAsks)
    } else if !choice.settable {
        Some(PermissionDetail::NotSettable)
    } else {
        None
    }
}

/// How a notice row's headline & remaining body split:
/// non-empty `title` > non-empty first line of `text` > `NoticeReason`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum NoticeDisplay {
    Title { title: String, rest: Option<String> },
    Text { head: String, rest: Option<String> },
    Reason(NoticeReason),
}

pub fn notice_display(reason: NoticeReason, title: &str, text: &str) -> NoticeDisplay {
    let title = title.trim();
    let trimmed = text.trim();
    if !title.is_empty() {
        return NoticeDisplay::Title {
            title: title.to_owned(),
            rest: (!trimmed.is_empty()).then(|| trimmed.to_owned()),
        };
    }
    if trimmed.is_empty() {
        return NoticeDisplay::Reason(reason);
    }
    match trimmed.split_once('\n') {
        Some((head, tail)) => {
            let rest = tail.trim();
            NoticeDisplay::Text {
                head: head.trim().to_owned(),
                rest: (!rest.is_empty()).then(|| rest.to_owned()),
            }
        }
        None => NoticeDisplay::Text {
            head: trimmed.to_owned(),
            rest: None,
        },
    }
}

/// Kind of context compaction, without `" · "` fragment gluing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum CompactionKind {
    Idle,
    Automatic,
    Manual,
}

pub fn compaction_kind(idle: bool, automatic: bool) -> CompactionKind {
    if idle {
        CompactionKind::Idle
    } else if automatic {
        CompactionKind::Automatic
    } else {
        CompactionKind::Manual
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::subagents::{AgentStanding, StandingCount};

    #[test]
    fn agent_exit_precedence_failed_outranks_settled() {
        assert_eq!(
            AgentExit::of(&ExitCause::Failed("boom".into()), true),
            AgentExit::Failed {
                detail: Some("boom".into())
            }
        );
        assert_eq!(
            AgentExit::of(&ExitCause::Finished, true),
            AgentExit::Settled
        );
        assert_eq!(
            AgentExit::of(&ExitCause::Finished, false),
            AgentExit::Finished
        );
        assert_eq!(AgentExit::of(&ExitCause::Ended, false), AgentExit::Stopped);
    }

    #[test]
    fn settle_cuts_covers_all_eleven_non_empty_combinations() {
        assert_eq!(settle_cuts(None, 0, 0), None);
        assert_eq!(
            settle_cuts(Some(SettleTurn::Working), 0, 0),
            Some(SettleCuts::Working)
        );
        assert_eq!(
            settle_cuts(Some(SettleTurn::Working), 2, 0),
            Some(SettleCuts::WorkingAndJobs { jobs: 2 })
        );
        assert_eq!(
            settle_cuts(Some(SettleTurn::Working), 0, 3),
            Some(SettleCuts::WorkingAndSubagents { subagents: 3 })
        );
        assert_eq!(
            settle_cuts(Some(SettleTurn::Working), 2, 3),
            Some(SettleCuts::WorkingAndBoth {
                jobs: 2,
                subagents: 3
            })
        );
        assert_eq!(
            settle_cuts(Some(SettleTurn::NeedsYou), 1, 2),
            Some(SettleCuts::NeedsYouAndBoth {
                jobs: 1,
                subagents: 2
            })
        );
        assert_eq!(
            settle_cuts(None, 1, 2),
            Some(SettleCuts::JobsAndSubagents {
                jobs: 1,
                subagents: 2
            })
        );
    }

    #[test]
    fn activity_notice_escalates_subagents_when_one_needs_you() {
        let activity = Activity {
            kind: ActivityKind::Subagents { count: 3 },
            since_ms: 100,
            turn_since_ms: 50,
        };
        let idle_group = GroupState::default();
        assert_eq!(
            activity_notice(&activity, &idle_group),
            ActivityNotice::SubagentsWorking {
                count: 3,
                since_ms: 100
            }
        );

        let waiting_group = GroupState {
            agents: 3,
            running: 2,
            needs_you: 1,
            summary: SubagentGroupSummary {
                total: 3,
                parts: vec![
                    StandingCount {
                        standing: AgentStanding::Running,
                        count: 2,
                    },
                    StandingCount {
                        standing: AgentStanding::NeedsYou,
                        count: 1,
                    },
                ],
                standing: AgentStanding::NeedsYou,
            },
            ..GroupState::default()
        };
        assert_eq!(
            activity_notice(&activity, &waiting_group),
            ActivityNotice::SubagentsWaiting {
                summary: waiting_group.summary.clone(),
                since_ms: 100,
            }
        );
    }
}

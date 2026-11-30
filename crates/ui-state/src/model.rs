//! The plain values the amux views and the phone bridge share, re-exported
//! at the crate root.
//!
//! The session model computes them, the views put them in what they return,
//! and the bridge hands them to Swift, whose mirrors are generated from
//! these definitions through their schemas, so there is one definition of
//! each. Nothing here is protobuf, does I/O or knows an agent's kind; the
//! constructors that read wire records live beside the session model.

#[cfg(feature = "schema")]
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// An item key: the row id, which never moves.
pub type Key = String;

pub type HostId = Vec<u8>;

/// A client-generated input id.
pub type InputId = Vec<u8>;

/// An agent is named by its host and its id: a parent may live elsewhere.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct AgentKey {
    pub host: HostId,
    pub agent: Vec<u8>,
}

/// How loudly an agent asks for the person, quietest first. A family is as
/// loud as its loudest member.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum Attention {
    Exited,
    Idle,
    Starting,
    Working,
    NeedsYou,
}

/// The client's connection to its local runtime, as the driver reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum Connection {
    #[default]
    Connecting,
    Live,
    /// The stream ended; the driver is re-tailing.
    Reconnecting,
}

/// An attachment's bytes in the driver's cache; rows hold a placeholder from
/// the reference's name, type and size until they are ready.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum BlobStatus {
    #[default]
    Missing,
    Fetching,
    Ready,
    Failed(String),
}

/// What the composer offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum Composer {
    Send,
    /// The agent has exited: the draft goes through ResumeAgent as the new
    /// incarnation's first prompt, one tap.
    Resume,
    /// The agent has exited and its program cannot reopen its
    /// conversation, so nothing resumes it: there is no text box. A fresh
    /// conversation would be another agent, never this one resumed.
    Ended,
    /// The chat is not current. Drafting continues; a send is refused at
    /// once and the draft stays in the composer, which says why.
    Waiting(Waiting),
    /// A subagent its parent's provider runs (Claude's Agent tool, a Codex
    /// child thread): neither provider lets anyone but the parent's model
    /// talk to it, so there is no text box, only what says so and, where
    /// the provider stops one subagent on request, its Stop. `stop` is the
    /// subagent's own job as its snapshot lists it; an ask in its chat is
    /// answered as any ask is.
    Native {
        stop: JobStop,
    },
}

/// Stopping one background job, which leaves the agent running. Only a kind
/// whose provider stops one job on request offers it: terminal Claude
/// cannot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum JobStop {
    /// This job cannot be stopped on its own.
    Unavailable,
    /// The person can stop it; the key names it in the stop input.
    Offered { key: String },
    /// A stop was sent and the provider has not yet said the job ended.
    Stopping,
    /// The provider refused the last stop, in its words; the person can
    /// try again.
    Refused { key: String, error: String },
}

impl JobStop {
    /// The key a stop sends now, when one can go: offered, or refused and
    /// worth trying again.
    pub fn key(&self) -> Option<&str> {
        match self {
            JobStop::Offered { key } | JobStop::Refused { key, .. } => Some(key),
            JobStop::Unavailable | JobStop::Stopping => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum Waiting {
    /// Rows are painted but the origin has not been reached yet.
    CatchingUp,
    /// The origin is not being followed; rows may be stale.
    Detached,
    /// The local runtime is being reconnected.
    Reconnecting,
}

/// The header's phase: lifecycle from the entry, the rest from the snapshot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum PhaseView {
    Starting,
    Idle,
    Working,
    NeedsYou,
    Exited { cause: ExitCause },
}

/// How an agent ended, as every client tells it: it said it was done (a
/// one-shot agent whose turn ended), it was stopped or exited cleanly, or
/// it ended some other way, with the host's own account of why, to show as
/// it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum ExitCause {
    Finished,
    Ended,
    Failed(String),
}

/// The line above the composer while the agent works. Not a row; timed
/// against item timestamps with the caller's clock.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Activity {
    pub kind: ActivityKind,
    pub since_ms: i64,
    pub elapsed_ms: i64,
    /// How long the turn has run, whatever the kind times: a client that
    /// words a call in flight as the turn's work times the turn.
    pub turn_elapsed_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum ActivityKind {
    /// Busy and nothing more specific applies.
    Working,
    /// A thinking block is open.
    Thinking,
    /// A tool is in flight; the key names the call.
    Running {
        key: Key,
    },
    /// The agent waits on its subagents.
    Subagents {
        count: u32,
    },
    /// Nothing is under way but work the agent started in the background:
    /// how many jobs its snapshot lists.
    Background {
        jobs: u32,
    },
    Compacting,
    /// The provider holds the answer for a slower safety check.
    SafetyCheck,
    Retrying {
        attempt: u32,
        max_attempts: u32,
        retry_at_ms: Option<i64>,
    },
}

/// An input as the client that sent it observes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum InputState {
    /// In flight, or accepted and waiting for its reflection. The optimistic
    /// row exists.
    Sent,
    /// Accepted into the agent's queue; listed by every snapshot until it is
    /// submitted or withdrawn.
    Queued,
    /// Accepted and, for a prompt, reflected by an item.
    Settled,
    Rejected(Refusal),
    /// The connection dropped before a reply. Resolved only at CaughtUp from
    /// the snapshot's queue and the items; one found in neither stays here
    /// and the person decides. Nothing is resent on its own: it may have
    /// reached the agent, and agents do not drop a person's input sent twice.
    Uncertain,
}

/// Why the agent or its host refused an input, as every client tells it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub struct Refusal {
    pub reason: RefusalReason,
    /// The agent's or its provider's own words, when it has any; a client
    /// says them in place of the reason's.
    pub detail: Option<String>,
}

impl Refusal {
    /// A refusal that has no words of its own.
    pub fn of(reason: impl Into<RefusalReason>) -> Self {
        Self {
            reason: reason.into(),
            detail: None,
        }
    }
}

/// Why an input was refused: what the agent or its host answered, as the
/// wire's refusals say it, or that the input never left this client because
/// the agent's host could not be reached, which only the client knows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(JsonSchema))]
pub enum RefusalReason {
    #[default]
    Unspecified,
    ClosedAsk,
    NotQueued,
    Unsupported,
    Draining,
    Exiting,
    Exited,
    AgentClosed,
    /// The input never left: the agent's host could not be reached.
    HostUnreachable,
    ConversationElsewhere,
    TooLong,
}

impl RefusalReason {
    /// The host's word for this reason; none for one only a client says.
    pub fn wire(self) -> Option<wire::Refusal> {
        use wire::Refusal as R;
        Some(match self {
            Self::Unspecified => R::Unspecified,
            Self::ClosedAsk => R::ClosedAsk,
            Self::NotQueued => R::NotQueued,
            Self::Unsupported => R::Unsupported,
            Self::Draining => R::Draining,
            Self::Exiting => R::Exiting,
            Self::Exited => R::Exited,
            Self::AgentClosed => R::AgentClosed,
            Self::HostUnreachable => return None,
            Self::ConversationElsewhere => R::ConversationElsewhere,
            Self::TooLong => R::TooLong,
        })
    }
}

impl From<wire::Refusal> for RefusalReason {
    fn from(refusal: wire::Refusal) -> Self {
        use wire::Refusal as R;
        match refusal {
            R::Unspecified => Self::Unspecified,
            R::ClosedAsk => Self::ClosedAsk,
            R::NotQueued => Self::NotQueued,
            R::Unsupported => Self::Unsupported,
            R::Draining => Self::Draining,
            R::Exiting => Self::Exiting,
            R::Exited => Self::Exited,
            R::AgentClosed => Self::AgentClosed,
            R::ConversationElsewhere => Self::ConversationElsewhere,
            R::TooLong => Self::TooLong,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "schema")]
    #[test]
    fn every_shared_value_has_a_schema_for_the_swift_mirrors() {
        let schema = schemars::schema_for!((
            AgentKey, Attention, Connection, BlobStatus, Composer, PhaseView, ExitCause, Activity,
            InputState, Refusal
        ));
        let text = serde_json::to_string(&schema).unwrap();
        for name in [
            "AgentKey",
            "Attention",
            "Composer",
            "Waiting",
            "ActivityKind",
        ] {
            assert!(text.contains(name), "{name} is missing from {text}");
        }
    }

    #[test]
    fn values_round_trip_through_their_serialized_form() {
        let values = vec![
            Composer::Waiting(Waiting::Detached),
            Composer::Resume,
            Composer::Send,
            Composer::Native {
                stop: JobStop::Refused {
                    key: "a1".into(),
                    error: "no such task".into(),
                },
            },
        ];
        let text = serde_json::to_string(&values).unwrap();
        let back: Vec<Composer> = serde_json::from_str(&text).unwrap();
        assert_eq!(back, values);
        let activity = Activity {
            kind: ActivityKind::Retrying {
                attempt: 2,
                max_attempts: 5,
                retry_at_ms: None,
            },
            since_ms: 10,
            elapsed_ms: 3,
            turn_elapsed_ms: 8,
        };
        let text = serde_json::to_string(&activity).unwrap();
        assert_eq!(serde_json::from_str::<Activity>(&text).unwrap(), activity);
    }
}

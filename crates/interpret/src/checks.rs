//! The checks every interpreter's conclusions meet after every step,
//! whatever its kind. They are judged in [`crate::Shared`], which every kind
//! steps through, and a step that breaks one carries the violation on its
//! [`crate::Stepped`]: the agent core reports it as it reports its own, with
//! a dump of the agent's record.
//!
//! Each is a property of what the interpreter concluded, not of the
//! provider's words: a provider that misbehaves is still owed an
//! interpreter that leaves no spinner turning and answers nothing twice.

use std::collections::{HashSet, VecDeque};

pub use core_ring::{Check, Violation};
use serde::{Deserialize, Serialize};

pub const TOOL_RESULT_WITHOUT_CALL: Check = Check {
    id: "agent.tool_result_without_call",
    sentence: "every tool result answers a call the interpreter saw",
};
pub const EXIT_LEFT_OPEN: Check = Check {
    id: "agent.exit_left_open",
    sentence: "the provider's exit leaves no turn open and no item streaming",
};
pub const CLOSED_ASK_ANSWERED: Check = Check {
    id: "agent.closed_ask_answered",
    sentence: "an ask that closed is never answered later",
};
pub const ITEM_BEFORE_OPEN: Check = Check {
    id: "agent.item_before_open",
    sentence: "every item key is opened before it is updated or closed, and never reopened",
};

pub const SUBAGENT_RUN: Check = Check {
    id: "agent.subagent_run",
    sentence: "a provider subagent's parts come between its start and its end, \
               and it ends with no item streaming",
};
pub const TURN_ITEM_AFTER_END: Check = Check {
    id: "agent.turn_item_after_end",
    sentence: "an item of a finished turn never changes after the turn ends",
};
pub const TURN_OPENER_FIRST: Check = Check {
    id: "agent.turn_opener_first",
    sentence: "whatever opened a turn is its first item",
};

/// Every check an interpreter's step is judged by.
pub const CHECKS: &[Check] = &[
    TOOL_RESULT_WITHOUT_CALL,
    EXIT_LEFT_OPEN,
    CLOSED_ASK_ANSWERED,
    ITEM_BEFORE_OPEN,
    SUBAGENT_RUN,
    TURN_ITEM_AFTER_END,
    TURN_OPENER_FIRST,
];

/// The kinds whose interpreters keep the turn contract: each turn's opener
/// is its first item and is named on its record, as its steers and its
/// answer are; nothing is written into a turn after it ended; background
/// work is final when its turn ends and its result opens a turn of its own.
/// Only these kinds are judged by the turn checks, here and in every golden
/// run. A kind joins this list in the change that brings its interpreter to
/// the contract; once every kind has, the list and [`keeps_turns`] go and
/// every kind is judged.
pub const KEEPS_TURNS: &[wire::Kind] = &[
    wire::Kind::Acp,
    wire::Kind::ClaudePty,
    wire::Kind::ClaudeSdk,
    wire::Kind::Codex,
    // The test kind, which the daemon's and the agent process's own tests
    // run on.
    wire::Kind::Unspecified,
];

/// Whether the kind numbered `kind` is judged by the turn checks.
pub fn keeps_turns(kind: i32) -> bool {
    KEEPS_TURNS.iter().any(|keeps| *keeps as i32 == kind) || judging_every_kind()
}

#[cfg(test)]
thread_local! {
    static EVERY_KIND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Judges every kind by the turn checks on this thread, so the checks' own
/// tests see them fire whichever kinds keep the contract.
#[cfg(test)]
pub(crate) fn judge_every_kind() {
    EVERY_KIND.with(|every| every.set(true));
}

fn judging_every_kind() -> bool {
    #[cfg(test)]
    return EVERY_KIND.with(std::cell::Cell::get);
    #[cfg(not(test))]
    false
}

/// How many keys the checks remember: closed items, so a key opened again
/// after its final item is seen, and items of ended turns, so one written
/// again after its turn ended is seen. Either is almost always the next
/// fact or two after the close or the end; older keys are forgotten rather
/// than carried in every checkpoint without end.
const REMEMBERED: usize = 1024;

/// The newest [`REMEMBERED`] keys, oldest forgotten first; checkpointed as
/// the list of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Recent {
    order: VecDeque<String>,
    set: HashSet<String>,
}

impl Recent {
    pub(crate) fn remember(&mut self, key: &str) {
        if self.set.contains(key) {
            return;
        }
        if self.order.len() == REMEMBERED
            && let Some(oldest) = self.order.pop_front()
        {
            self.set.remove(&oldest);
        }
        self.order.push_back(key.to_owned());
        self.set.insert(key.to_owned());
    }

    pub(crate) fn contains(&self, key: &str) -> bool {
        self.set.contains(key)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.order.is_empty()
    }
}

impl Serialize for Recent {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.order.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Recent {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let order = VecDeque::<String>::deserialize(deserializer)?;
        Ok(Recent {
            set: order.iter().cloned().collect(),
            order,
        })
    }
}

/// What the checks watch: the step in progress, and the keys closed lately.
/// The keys closed are checkpointed with the rest of the interpreter's
/// state, so an item closed before a checkpoint and opened again after it
/// breaks its check in a replay from that checkpoint as it did live. The
/// step in progress is empty between steps, where checkpoints are taken.
#[derive(Clone, Debug, Default)]
pub(crate) struct Watch {
    /// The first violation in the step in progress.
    pub(crate) broken: Option<Violation>,
    /// The provider exited, or the incarnation ended, in this step.
    pub(crate) exited: bool,
    /// The answers this step took, by input id, and whether each one's ask
    /// was open when it arrived.
    pub(crate) answers: Vec<(Vec<u8>, bool)>,
    closed: Recent,
}

impl PartialEq for Watch {
    fn eq(&self, other: &Self) -> bool {
        self.closed == other.closed
    }
}

impl Serialize for Watch {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.closed.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Watch {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Watch {
            closed: Recent::deserialize(deserializer)?,
            ..Watch::default()
        })
    }
}

impl Watch {
    /// Notes the first violation of the step.
    pub(crate) fn broke(&mut self, check: Check, detail: impl Into<String>) {
        self.broken.get_or_insert_with(|| Violation {
            invariant: check,
            detail: detail.into(),
        });
    }

    pub(crate) fn closed(&mut self, key: &str) {
        self.closed.remember(key);
    }

    pub(crate) fn was_closed(&self, key: &str) -> bool {
        self.closed.contains(key)
    }

    /// The step's verdict; what was watched for this step starts over.
    pub(crate) fn finish(&mut self) -> Option<Violation> {
        self.exited = false;
        self.answers.clear();
        self.broken.take()
    }
}

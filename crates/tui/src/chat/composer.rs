//! The words of the queue over the composer, and when a usage limit resets.

use app_core::QueuedRow;
use ui_format::Segment;

/// When a limit resets: the time today, else the weekday.
pub(crate) fn resets(at_ms: i64, now_ms: i64) -> String {
    let Some(at) = super::feed::local_time(at_ms) else {
        return String::new();
    };
    if at_ms - now_ms < 20 * 3_600_000 {
        at.strftime("%H:%M").to_string()
    } else {
        at.strftime("%a").to_string()
    }
}

/// One entry of the queue block above the composer.
#[derive(Clone, Debug, PartialEq)]
pub enum QueueEntry {
    /// A prompt in the agent's queue.
    Queued(QueuedRow),
    /// This client's prompt on its way into the queue, drawn at once.
    /// `waiting` names the host while the link to it is down.
    Sending {
        input_id: Vec<u8>,
        text: Vec<Segment>,
        waiting: Option<String>,
    },
    /// This client's prompt whose connection dropped before a reply and
    /// that catching up found neither queued nor in the transcript: it may
    /// not have arrived, and only the person can say whether to send it
    /// again.
    Unconfirmed {
        input_id: Vec<u8>,
        text: Vec<Segment>,
    },
}

impl QueueEntry {
    pub fn hint(&self) -> &'static [(&'static str, &'static str)] {
        const QUEUED: (&str, &str) = ("↑/↓", "queued");
        const BACK: (&str, &str) = ("esc", "back");
        match self {
            QueueEntry::Queued(row) if row.can_send_now && row.can_withdraw => &[
                ("enter", "send now"),
                ("backspace", "withdraw"),
                QUEUED,
                BACK,
            ],
            QueueEntry::Queued(row) if row.can_withdraw => {
                &[("backspace", "withdraw"), QUEUED, BACK]
            }
            QueueEntry::Unconfirmed { .. } => {
                &[("enter", "resend"), ("backspace", "discard"), QUEUED, BACK]
            }
            QueueEntry::Queued(_) | QueueEntry::Sending { .. } => &[QUEUED, BACK],
        }
    }

    pub fn text(&self) -> &[Segment] {
        match self {
            QueueEntry::Queued(row) => &row.text,
            QueueEntry::Sending { text, .. } | QueueEntry::Unconfirmed { text, .. } => text,
        }
    }

    /// What it says at its right: how it waits.
    pub fn state_words(&self) -> String {
        match self {
            QueueEntry::Queued(row) if row.steered => "sending into this turn".to_owned(),
            QueueEntry::Queued(row) => match &row.from_agent {
                Some(agent) => format!("queued from {agent}"),
                None => "queued".to_owned(),
            },
            QueueEntry::Sending {
                waiting: Some(host),
                ..
            } => format!("waiting for {host}…"),
            QueueEntry::Sending { .. } => "queued".to_owned(),
            QueueEntry::Unconfirmed { .. } => "may not have arrived".to_owned(),
        }
    }

    /// Its controls, in order: what Enter does first, what Backspace does
    /// second.
    pub fn controls(&self) -> Vec<&'static str> {
        match self {
            QueueEntry::Queued(row) => {
                let mut out = Vec::new();
                if row.can_send_now {
                    out.push("[Send Now]");
                }
                if row.can_withdraw {
                    out.push("[Withdraw]");
                }
                out
            }
            QueueEntry::Sending { .. } => Vec::new(),
            QueueEntry::Unconfirmed { .. } => vec!["[Resend]", "[Discard]"],
        }
    }
}

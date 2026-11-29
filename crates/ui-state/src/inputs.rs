//! What this client sent and what became of each input: the one thing only
//! the sender can know.

use wire::{Attachment, Input, Rejected, SendInputResponse};

pub use crate::model::{InputId, InputState, Refusal, RefusalReason};

/// Why an input was refused, from its `Rejected` reply.
pub fn refusal(rejected: &Rejected) -> Refusal {
    Refusal {
        reason: rejected.refusal().into(),
        detail: rejected.detail.clone(),
    }
}

/// What became of a SendInput call.
#[derive(Clone, Debug, PartialEq)]
pub enum InputOutcome {
    Reply(SendInputResponse),
    /// The transport failed before a reply.
    Lost,
    /// The input never left: the agent's host could not be reached, for
    /// the reason `detail` says when it is not just that.
    NotSent {
        detail: Option<String>,
    },
}

/// What an input asked for, as far as the model needs it.
#[derive(Clone, Debug, PartialEq)]
pub enum InputWhat {
    Prompt {
        text: String,
        attachments: Vec<Attachment>,
    },
    Answer {
        ask_key: String,
    },
    Withdraw {
        target: InputId,
    },
    SendNow {
        target: InputId,
    },
    Interrupt,
    /// The permission-mode cycle, settings, clear.
    Other,
}

impl InputWhat {
    pub fn of(input: &Input) -> InputWhat {
        use wire::{
            KindInput, acp_input as acp, claude_pty_input as pty, claude_sdk_input as sdk,
            codex_input as codex,
        };
        let prompt = |prompt: &wire::PromptInput| InputWhat::Prompt {
            text: prompt.text.clone(),
            attachments: prompt.attachments.clone(),
        };
        let answer = |ask_key: &str| InputWhat::Answer {
            ask_key: ask_key.to_owned(),
        };
        let withdraw = |withdraw: &wire::WithdrawQueued| InputWhat::Withdraw {
            target: withdraw.queued_input_id.clone(),
        };
        let send_now = |now: &wire::SendQueuedNow| InputWhat::SendNow {
            target: now.queued_input_id.clone(),
        };
        match &input.decode_body() {
            Some(KindInput::ClaudePty(input)) => match &input.of {
                Some(pty::Of::Prompt(p)) => prompt(p),
                Some(pty::Of::Answer(a)) => answer(&a.ask_key),
                Some(pty::Of::Withdraw(w)) => withdraw(w),
                Some(pty::Of::SendNow(n)) => send_now(n),
                Some(pty::Of::Interrupt(_)) => InputWhat::Interrupt,
                Some(
                    pty::Of::CyclePermissionMode(_) | pty::Of::Clear(_) | pty::Of::SwitchBack(_),
                )
                | None => InputWhat::Other,
            },
            Some(KindInput::ClaudeSdk(input)) => match &input.of {
                Some(sdk::Of::Prompt(p)) => prompt(p),
                Some(sdk::Of::Answer(a)) => answer(&a.ask_key),
                Some(sdk::Of::Withdraw(w)) => withdraw(w),
                Some(sdk::Of::SendNow(n)) => send_now(n),
                Some(sdk::Of::Interrupt(_)) => InputWhat::Interrupt,
                Some(
                    sdk::Of::Permission(_)
                    | sdk::Of::Mode(_)
                    | sdk::Of::Model(_)
                    | sdk::Of::Clear(_)
                    | sdk::Of::Effort(_)
                    | sdk::Of::StopJob(_),
                )
                | None => InputWhat::Other,
            },
            Some(KindInput::Codex(input)) => match &input.of {
                Some(codex::Of::Prompt(p)) => prompt(p),
                Some(codex::Of::Answer(a)) => answer(&a.ask_key),
                Some(codex::Of::Withdraw(w)) => withdraw(w),
                Some(codex::Of::SendNow(n)) => send_now(n),
                Some(codex::Of::Interrupt(_)) => InputWhat::Interrupt,
                Some(
                    codex::Of::Permission(_)
                    | codex::Of::Mode(_)
                    | codex::Of::Model(_)
                    | codex::Of::Effort(_)
                    | codex::Of::StopJob(_),
                )
                | None => InputWhat::Other,
            },
            Some(KindInput::Acp(input)) => match &input.of {
                Some(acp::Of::Prompt(p)) => prompt(p),
                Some(acp::Of::Answer(a)) => answer(&a.ask_key),
                Some(acp::Of::Withdraw(w)) => withdraw(w),
                Some(acp::Of::SendNow(n)) => send_now(n),
                Some(acp::Of::Interrupt(_)) => InputWhat::Interrupt,
                Some(
                    acp::Of::Mode(_)
                    | acp::Of::Permission(_)
                    | acp::Of::Model(_)
                    | acp::Of::Effort(_),
                )
                | None => InputWhat::Other,
            },
            None => InputWhat::Other,
        }
    }
}

/// One input this client sent.
#[derive(Clone, Debug, PartialEq)]
pub struct SentInput {
    pub id: InputId,
    pub what: InputWhat,
    pub state: InputState,
    /// The input as sent, so a person can resend it under a new id.
    pub input: Input,
    /// A snapshot has listed it in the queue; leaving the queue after that
    /// means it was submitted or withdrawn.
    pub(crate) seen_queued: bool,
    /// Sent to an idle agent with nothing queued: a prompt on
    /// its way draws at the feed's end rather than in the queue, and keeps
    /// that place as the agent starts on it.
    pub in_feed: bool,
}

/// Every input this client sent during this open, in sending order. Nothing
/// is kept between opens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inputs {
    sent: Vec<SentInput>,
}

impl Inputs {
    pub(crate) fn restore(sent: Vec<SentInput>) -> Inputs {
        Inputs { sent }
    }

    pub fn get(&self, id: &[u8]) -> Option<&SentInput> {
        self.sent.iter().find(|sent| sent.id == id)
    }

    pub(crate) fn get_mut(&mut self, id: &[u8]) -> Option<&mut SentInput> {
        self.sent.iter_mut().find(|sent| sent.id == id)
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &SentInput> {
        self.sent.iter()
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut SentInput> {
        self.sent.iter_mut()
    }

    pub(crate) fn push(&mut self, input: Input) -> bool {
        if self.get(&input.input_id).is_some() {
            return false;
        }
        self.sent.push(SentInput {
            id: input.input_id.clone(),
            what: InputWhat::of(&input),
            state: InputState::Sent,
            input,
            seen_queued: false,
            in_feed: false,
        });
        true
    }

    pub(crate) fn remove(&mut self, id: &[u8]) -> bool {
        let before = self.sent.len();
        self.sent.retain(|sent| sent.id != id);
        before != self.sent.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A value the wire does not have reads as unspecified, and the refusal's
    /// own words come along with any reason.
    #[test]
    fn an_unknown_refusal_reads_as_unspecified_with_its_words() {
        let rejected = Rejected {
            refusal: 99,
            detail: Some("rate limited".into()),
        };
        assert_eq!(
            refusal(&rejected),
            Refusal {
                reason: RefusalReason::Unspecified,
                detail: Some("rate limited".into()),
            }
        );
        let closed = Rejected {
            refusal: wire::Refusal::ClosedAsk as i32,
            detail: None,
        };
        assert_eq!(refusal(&closed), Refusal::of(wire::Refusal::ClosedAsk));
    }
}

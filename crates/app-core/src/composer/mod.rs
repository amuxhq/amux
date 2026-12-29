//! Writing to an agent.
//!
//! Nothing a person wrote is lost, sent twice, sent to another agent, or
//! sent later behind their back:
//!
//! - What is being written is kept with this device's daemon shortly after
//!   each change, and read back when the chat opens.
//! - Words leave the field only once something else holds them: the message
//!   on its way, which the chat draws, or the agent.
//! - Words that were refused or taken back return ahead of what is written
//!   since, files with their own words, once.
//! - A message whose answer was lost may have arrived. It is looked for once
//!   the chat is current, and only the person sends it again.
//!
//! `rules` is what happens, `view` is what is shown.

mod rules;
pub mod session;
mod view;

pub(crate) use rules::{accepted, say, show_prompt};
use ui_state::InputId;
pub use view::{CommandOffer, ComposerKeys, ComposerView, QueuedView, SendOrStop, UnderwayView};
use wire::{Attachment, ByteKey, PromptInput};

use crate::ReviewChip;
use crate::act::Gone;
use crate::kit::{ChatId, Memo, Ms, Outcome, Told, Words};
use crate::message::{Message, MessageAct, NotAttached};
pub use crate::{ClientCommand, Lands, Underway};

/// What a person does in a chat's composer.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ComposerAct {
    Write(MessageAct),
    /// Sends what is written, or starts an exited agent again with it.
    Send,
    /// The same, once every file has been attached: for a client with no
    /// button to grey out meanwhile.
    SendOnceAttached,
    /// Starts an exited agent again with nothing to say to it.
    Restart,
    /// Takes a waiting message back.
    Withdraw(ByteKey),
    /// Sends a waiting message into the turn under way.
    SendNow(ByteKey),
    /// A message that may not have arrived, sent again.
    Resend(ByteKey),
    /// The same, given up.
    Discard(ByteKey),
    /// Ends the turn under way, and the agent stays.
    Stop,
    /// The caret left the end of the words, or something in them was
    /// selected; or it is back there with nothing selected. Told by the
    /// client's field whenever it is not as [`ComposerView::caret_away`]
    /// has it.
    CaretAway(bool),
    /// The arrows went to this one of the commands offered.
    Light(String),
    /// Writes the chat's last message again, to send or change.
    Recall,
    Dictate,
    StopDictating,
    /// To where the person allows what dictation was refused.
    OpenSettings,
    PutAwayNotice,
}

/// Where dictation stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum Dictation {
    #[default]
    Off,
    /// The platform was asked to listen: it may be asking the person.
    Starting,
    Listening,
    Denied,
    Unavailable,
}

/// What an act here means to the rest of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposerNews {
    /// A message went: a reader in the chat's history goes to the newest.
    Sent,
    /// `/model` or `/effort` with no value opens its picker.
    Pick(crate::ClientCommand),
    /// `/rename` with no name asks for one.
    AskName,
    /// The field takes the keys, for the reply to a quote.
    TakeKeys,
}

/// What the composer says above the field until the next send.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Notice {
    /// A message, or what was asked of one, was not taken.
    NotSent(ui_state::Refusal),
    NotAttached(NotAttached),
    /// An answer that came after its question was lost: the agent goes on
    /// without it.
    AnswerTooLate,
    /// Withdrawn or sent now too late: the agent had started on it.
    NoLongerWaiting,
    /// A command whose answer was lost.
    NotConfirmed,
    /// The agent runs no such command; `hint` is how it takes what was
    /// meant.
    NoSuchCommand {
        command: String,
        offered: Vec<String>,
        hint: Option<String>,
    },
    /// The agent offers no such model or effort.
    NoSuchValue {
        command: crate::ClientCommand,
        value: String,
        offered: Vec<String>,
    },
    /// The agent must be running for this.
    NotRunning(crate::ClientCommand),
    NotRenamed(String),
    NotRestarted(String),
}

/// The newest turn there is, by its number; zero before the first.
fn newest_turn(state: &ui_state::SessionState) -> u64 {
    let mut turns = state.transcript().turns();
    turns.next_back().map_or(0, |turn| turn.record.id)
}

impl Composer {
    /// Its agent's `program` was signed in from here.
    pub(crate) fn signed_in(&mut self, chat: &ChatId, program: &str, told: &Told) {
        let state = told.session(chat).map(|session| session.state());
        if let Some(state) = state.filter(|state| state.agent().provider == program) {
            self.signed_in_after = Some(newest_turn(state));
        }
    }

    /// Bytes of an attachment currently held in the composer draft or in a
    /// waiting parcel for a starting agent, by hash.
    pub fn blob(&self, hash: &[u8]) -> Option<std::sync::Arc<[u8]>> {
        self.message
            .blob(hash)
            .or_else(|| self.parcels.iter().find_map(|p| p.message.blob(hash)))
    }
}

/// Review comments waiting to go with the next message.
#[derive(Clone, Debug, PartialEq)]
pub struct Comments {
    pub chip: ReviewChip,
    /// What carries them in a message, once they have been read.
    pub attachment: Option<Attachment>,
}

/// What the rest of the chat is, as the composer needs to know it.
#[derive(Clone, Debug, Default)]
pub struct Around {
    /// The person has the chat open.
    pub open: bool,
    /// Something stands where the field would be, such as a question.
    pub covered: bool,
    pub gone: Option<Gone>,
    /// The computer of the person's its sandbox is on, by name, while that is
    /// offline: asleep like that, it is woken by nothing.
    pub offline: Option<String>,
    pub comments: Option<Comments>,
}

#[derive(Debug, Default)]
pub struct Composer {
    message: Message,
    draft: Draft,
    /// The messages sent and not gone yet, oldest first. They are part of the
    /// draft until they go.
    waiting: Vec<wire::PromptInput>,
    /// Messages to an agent still being started, oldest first. They go once
    /// it is there, after the files they carry.
    parcels: Vec<Parcel>,
    restarting: Option<Restarting>,
    /// Its agent was signed in from here since this turn, the newest then.
    signed_in_after: Option<u64>,
    commanding: Option<Commanding>,
    /// Waiting messages being taken back, with what they say.
    withdrawing: Vec<Withdrawing>,
    /// Stops, and waiting messages sent now, not answered yet.
    asked: Vec<InputId>,
    /// The review comments that went with a message, hidden until the
    /// agent's host says what became of them.
    carried: Option<Carried>,
    once_attached: bool,
    dictation: Dictation,
    /// While the person speaks.
    dictated: Option<Dictated>,
    notice: Option<Notice>,
    /// When something was last put in or taken out by the person.
    typed: Option<Ms>,
    /// The command the arrows went to last, for as long as it is offered.
    lit: Option<String>,
    caret_away: bool,
    lists: Memo<view::From, view::Lists>,
}

/// What this device keeps of the message being written.
#[derive(Debug, Default)]
struct Draft {
    /// What the daemon holds, once that is known.
    kept: Option<wire::Draft>,
    reading: Option<crate::kit::Asked<wire::GetDraftResponse>>,
    saving: Option<(wire::Draft, Outcome<wire::UpdateDraftResponse>)>,
    /// When the next change goes to the daemon.
    save_at: Option<Ms>,
    /// The last attempt failed, so leaving does not try at once.
    failed: bool,
}

#[derive(Debug)]
struct Parcel {
    id: InputId,
    message: Message,
    comments: Option<Comments>,
}

#[derive(Debug)]
struct Restarting {
    with: Option<First>,
    outcome: Outcome<wire::ResumeAgentResponse>,
}

/// The message an agent is started again with.
#[derive(Debug)]
struct First {
    id: InputId,
    prompt: PromptInput,
    /// The words it was made of, which stay in the field until it has gone;
    /// none for one sent again, whose words are only here.
    typed: Option<Words>,
}

#[derive(Debug)]
struct Dictated {
    /// What was written when the person began to speak.
    onto: Words,
    /// That and what was heard since.
    with: Words,
}

#[derive(Debug)]
enum Commanding {
    Setting {
        id: InputId,
        typed: Words,
    },
    Renaming {
        outcome: Outcome<wire::RenameAgentResponse>,
        typed: Words,
    },
}

#[derive(Debug)]
struct Carried {
    /// The message they went with.
    id: InputId,
    comments: Comments,
    /// The turn under way when it went, which a message sent to a busy
    /// agent waits behind.
    turn: Option<u64>,
}

#[derive(Debug)]
struct Withdrawing {
    /// The input that takes it back.
    id: InputId,
    target: InputId,
    text: String,
    attachments: Vec<Attachment>,
    /// The turn it waited behind.
    turn: Option<u64>,
    /// The answer was lost and it still waits: it may yet be taken back, or
    /// the person may ask again.
    unsure: bool,
    /// They did, so that it waits no longer may be the first one's doing.
    again: bool,
}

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
mod view;

use ui_state::InputId;
use wire::Attachment;

use crate::kit::{Memo, Ms, Outcome, Shared, Words};
use crate::message::{Message, MessageAct, NotAttached};

pub use view::{ComposerView, QueuedView, UnderwayView};

/// What a person does in a chat's composer.
#[derive(Clone, Debug, PartialEq)]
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
    Withdraw(InputId),
    /// Sends a waiting message into the turn under way.
    SendNow(InputId),
    /// A message that may not have arrived, sent again.
    Resend(InputId),
    /// The same, given up.
    Discard(InputId),
    /// Ends the turn under way. The agent stays.
    Stop,
    Dictate,
    StopDictating,
    /// The platform's word on listening.
    Hearing(Hearing),
    PutAwayNotice,
}

/// What the platform says of listening.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hearing {
    Started,
    /// The whole of what it has heard so far, corrections included.
    Heard(String),
    Ended,
    /// The person allowed no microphone or no speech recognition.
    Denied,
    Unavailable,
}

/// Where dictation stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
    Pick(ui_view::ClientCommand),
    /// `/rename` with no name asks for one.
    AskName,
    /// The field takes the keys, for the reply to a quote.
    TakeKeys,
}

/// What the composer says above the field until the next send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    /// A message, or what was asked of one, was not taken.
    NotSent(ui_state::Refusal),
    NotAttached(NotAttached),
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
        command: ui_view::ClientCommand,
        value: String,
        offered: Vec<String>,
    },
    /// The agent must be running for this.
    NotRunning(ui_view::ClientCommand),
    NotRenamed(String),
    NotRestarted(String),
}

/// Review comments waiting to go with the next message.
#[derive(Clone, Debug, PartialEq)]
pub struct Comments {
    pub count: u32,
    /// What carries them in a message.
    pub attachment: Attachment,
}

/// What the rest of the chat is, as the composer needs to know it.
#[derive(Clone, Debug, Default)]
pub struct Around {
    /// The person has the chat open.
    pub open: bool,
    /// Something stands where the field would be, such as a question.
    pub covered: bool,
    pub comments: Option<Comments>,
}

#[derive(Debug, Default)]
pub struct Composer {
    message: Message,
    draft: Draft,
    /// Messages to an agent still being started, oldest first. They go once
    /// it is there, after the files they carry.
    parcels: Vec<Parcel>,
    restarting: Option<Restarting>,
    commanding: Option<Commanding>,
    /// Waiting messages being taken back, with what they say.
    withdrawing: Vec<Withdrawing>,
    /// Stops, and waiting messages sent now, not answered yet.
    asked: Vec<InputId>,
    /// The review comments that went with a message, hidden until the
    /// agent's host says what became of them.
    carried: Option<(InputId, Attachment)>,
    once_attached: bool,
    dictation: Dictation,
    /// What was written when the person began to speak.
    dictated_onto: Option<Words>,
    notice: Option<Notice>,
    parts: Memo<(u64, Vec<InputId>), (Shared<Vec<QueuedView>>, Shared<Vec<UnderwayView>>)>,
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
    comments: Option<Attachment>,
}

#[derive(Debug)]
struct Restarting {
    /// The message it starts with, and its words as they were written.
    with: Option<(InputId, Words)>,
    outcome: Outcome<wire::ResumeAgentResponse>,
}

#[derive(Debug)]
enum Commanding {
    Setting { id: InputId, typed: Words },
    Renaming { outcome: Outcome<wire::RenameAgentResponse>, typed: Words },
}

#[derive(Debug)]
struct Withdrawing {
    /// The input that takes it back.
    id: InputId,
    target: InputId,
    text: String,
    attachments: Vec<Attachment>,
}

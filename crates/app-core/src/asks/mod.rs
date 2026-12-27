//! Answering what an agent asks: permissions, questions, plans, forms and
//! sign-ins.
//!
//! The first ask an agent has open stands where its message would be
//! written, or over it. It is answered once, by the person, and never by
//! accident:
//!
//! - Whatever is done names the ask it was done to, so nothing reaches the
//!   one that took its place.
//! - Return and Escape answer only an ask that has been there to read, and
//!   not while the person writes a message: words in it, or typed a moment
//!   ago, mean that the next key is for it too. Whoever turns to the ask,
//!   with Tab, an arrow or a click, means the keys for the ask.
//! - What was entered stays while the ask is open, also after an answer that
//!   was refused or that may not have arrived, and goes with it.
//!
//! What each kind of ask takes, and how its questions and forms are filled
//! in, is `ui_view`'s; `rules` is what happens here, `view` what is shown.

pub mod ask;
pub mod draft;
pub mod form;
mod rules;
mod view;

use std::collections::BTreeMap;

use ui_state::InputId;
pub use view::{
    AnswerOffer, AsksView, FormEntry, FormFieldView, LinkView, NoteView, PickOffer, QuestionOffers,
    QuestionsView, ReplyView, SwitchView,
};
use wire::ByteKey;

use crate::approvals::answering::Answering;
use crate::kit::{Edit, Field, Memo, Ms, Outcome, Shared};
use crate::secrets::SecretLine;
use crate::{AskCard, AskDraft, AskEvent};

/// An answer on its way.
#[derive(Debug)]
struct Given {
    ask: String,
    input: InputId,
    /// What the person wrote in it.
    words: String,
}

/// An answer that was not taken, whose ask has gone.
#[derive(Debug, PartialEq)]
pub(crate) enum NotTaken {
    Refused(ui_state::Refusal),
    /// The sandbox's machine lost what its agent was asking before the
    /// answer came: the agent goes on without it, and these words were
    /// written for it.
    TooLate(String),
}

/// How an app puts the questions of one ask.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Questions {
    /// One after another, with a look at all the answers before they go. A
    /// lone plain question is answered by picking.
    #[default]
    OneByOne,
    /// All on one card, with what the agent recommends picked. Picking only
    /// picks: the answers go together.
    Together,
}

/// What a person does to an ask. Each names the ask it is done to.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum AsksAct {
    /// Something was pressed on the keyboard, whatever it was for. An app
    /// says so for as long as the ask takes no keys.
    KeyPressed,
    /// A key nothing else on screen had a use for.
    Key {
        ask: String,
        key: AnswerKey,
    },
    /// The person turned from their message to the ask: its keys are for it.
    TurnTo {
        ask: String,
    },
    /// An arrow, which turns to it too. In a question of one answer it picks
    /// the option after or before, as among radio buttons.
    Arrow {
        ask: String,
        /// The question it is pressed in; none for the one last answered in.
        question: Option<u32>,
        back: bool,
    },
    Do {
        ask: String,
        event: AskEvent,
    },
    /// Turns it down this way, asking first for the note that goes with it
    /// where one may.
    Refuse {
        ask: String,
        choice: u32,
    },
    Typed {
        ask: String,
        field: AskField,
        edit: Edit,
    },
    OpenLink {
        ask: String,
    },
    /// An answer that may not have arrived, sent again.
    Resend {
        ask: String,
    },
    /// The same, given up: the ask is open again.
    Discard {
        ask: String,
    },
    /// Turns to every saved key there is to choose from, or back.
    ChooseKey {
        ask: String,
        slot: u32,
    },
    /// Which saved key it is to be.
    PickKey {
        ask: String,
        slot: u32,
        secret: ByteKey,
    },
    /// Keeps what the card offers to keep, or no longer.
    TickKey {
        ask: String,
    },
    /// Opens the page where such a key is made.
    GetKey {
        ask: String,
        slot: u32,
    },
    /// The agent reads nothing with a key any more. It is not about an ask.
    StopKeys,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AnswerKey {
    /// The expected answer.
    Return,
    /// The way out: back, or the first refusal.
    Escape,
}

/// Where words are written on an ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, uniffi::Enum)]
pub enum AskField {
    /// Why it was turned down.
    Note,
    /// The person's own words in place of an answer.
    Reply,
    /// A question's answer that is none of its options.
    Other(u32),
    QuestionNote(u32),
    Form(u32),
    /// A key that is pasted, or what it is saved under.
    Key(u32, SecretLine),
}

#[derive(Debug, Default)]
pub struct Asks {
    entered: Option<Entered>,
    /// The last answer sent, until it is known what became of it, and the
    /// ask it is to.
    given: Option<Given>,
    card: Memo<u64, Option<Shared<AskCard>>>,
    /// The last answer to a setup the agent proposed.
    set_up: Option<SetUpGiven>,
    /// A key the agent asks for.
    using: Answering,
}

/// An answer to a proposed setup, which this device's daemon keeps.
#[derive(Debug)]
struct SetUpGiven {
    ask: String,
    came: SetUpCame,
}

#[derive(Debug)]
enum SetUpCame {
    /// On its way, with what the agent is told once it is kept.
    Sending(Outcome<wire::AnswerSetUpResponse>, Option<String>),
    /// Kept: the card goes as soon as the daemon says so to everybody.
    Kept,
    NotKept(String),
}

/// What was entered on the ask that stands, until it closes.
#[derive(Debug)]
struct Entered {
    /// Names the ask.
    draft: AskDraft,
    /// What it held before anybody touched it.
    fresh: AskDraft,
    fields: BTreeMap<AskField, Field>,
    /// The refusal the note goes with.
    refusing: Option<u32>,
    keys: Keys,
    /// The person turned to it from their message.
    turned: bool,
    /// The question an option was last picked in.
    question: u32,
}

/// What the person is writing to the agent as it asks.
#[derive(Clone, Copy, Debug, Default)]
pub struct Writing {
    /// There is something to send.
    pub words: bool,
    /// When something was last typed.
    pub typed: Option<Ms>,
}

/// Whether the ask takes keys. Somebody typing as it opens has not read it
/// yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keys {
    /// Nobody is looking at it.
    Away,
    /// It has been there since then with no key pressed.
    Quiet(Ms),
    Taken,
}

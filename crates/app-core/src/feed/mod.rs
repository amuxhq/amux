//! Reading what an agent said and did.
//!
//! The rows hold still while somebody reads back and keep up while they
//! watch. What they opened stays open. Where the list is scrolled to is the
//! native list's own; it says where the reader is each time they move it.
//!
//! `rules` is what happens, `messages` going back to something the person
//! said, `view` what is shown.

pub mod fold;
pub mod inputs;
pub mod live;
mod messages;
pub mod rows;
mod rules;
pub mod run;
pub mod subagents;
mod view;

use std::cell::RefCell;

pub use messages::{Jump, MessageCard, MessageMark, RulerView};
pub(crate) use rules::opens;
use ui_state::{AgentKey, Key};
pub(crate) use view::reach;
pub use view::{AgentGo, BytesView, FeedMoved, FeedRows, FeedView, LeftAt, bytes};
use wire::{BlobRef, ByteKey};

use crate::kit::{Memo, Ms};
use crate::{ChatAgents, FoldState, Offer};

/// Where a reader is in a chat's history.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Spot {
    /// The row at the line they read from, near the top of what they see.
    pub row: Key,
    /// How far below that line the row begins, in the client's own units:
    /// less than nothing when part of it is above.
    pub below: i32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum FeedAct {
    /// Opens or folds a turn by its line, or the running turn's earlier
    /// work by its row.
    Turn(u64),
    /// Opens or folds the run of steps this one is in.
    Run(Key),
    /// Opens or folds the calls that opened agents beside this one.
    Group(Key),
    /// Opens or folds one row's detail.
    Detail(Key),
    /// The reader moved their list: whether they are at its newest row, and
    /// where they are.
    Reading {
        newest: bool,
        at: Option<Spot>,
    },
    /// The list is somewhere else, though they did not move it: it went
    /// where it was told to, or rows came.
    Shows {
        newest: bool,
        at: Option<Spot>,
    },
    /// Back to the newest row and following it.
    ToNewest,
    /// They came to the oldest row held.
    Older,
    /// To one of the person's messages, however far back.
    Message(u64),
    /// Back to the message being answered, then a message at a time.
    PreviousMessage,
    /// On a message at a time, then to the end of the last one's answer.
    NextMessage,
    /// They look over the person's messages, at this one.
    LookAt(u64),
    LookAway,
    /// To one step, opening what hides it.
    Step(Key),
    /// A picture or file came on screen: its bytes are wanted.
    Fetch(ByteKey),
    /// To open a picture or file, once it is here.
    Open(BlobRef),
    /// They no longer want the one being opened.
    DropOpening,
    /// A link an agent wrote.
    Link(String),
    /// To the chat of an agent a row opened.
    GoTo(AgentKey),
}

/// Why the reader was not taken where they asked.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NotRead {
    /// Only this device has the older messages, and it cannot be reached.
    Unreachable(String),
    Failed,
}

/// A picture or file the person asked to see. It opens once it is here, for
/// as long as they are still where they asked.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Opening {
    pub file: BlobRef,
    /// Why it could not be brought here.
    pub failed: Option<String>,
    pub again: Offer,
    pub put_away: Offer,
}

#[derive(Debug, Default)]
pub struct Feed {
    fold: FoldState,
    /// Moves with every change to the fold.
    folded: u64,
    /// When the chat was opened with nothing to show.
    empty_since: Option<Ms>,
    slow: bool,
    /// Moves each time the list must go to its newest row, wherever it is.
    to_newest: u64,
    at: Option<Spot>,
    messages: messages::Messages,
    opening: Option<Opening>,
    built: RefCell<view::Built>,
    agents: Memo<(u64, u64), ChatAgents>,
}

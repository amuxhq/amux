//! Reading what an agent said and did.
//!
//! The rows hold still while somebody reads back and keep up while they
//! watch. What they opened stays open. Where the list is scrolled to is the
//! native list's own; it says only whether the reader is at the newest row.

mod rules;
mod view;

use std::cell::RefCell;

use ui_state::Key;
use ui_view::FoldState;

use crate::kit::Ms;

pub use view::{FeedMoved, FeedRows, FeedView};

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
    /// Whether the reader is at the newest row, as their list says.
    AtNewest(bool),
    /// Back to the newest row and following it.
    ToNewest,
    /// They came to the oldest row held.
    Older,
}

/// What an act here means to the rest of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedNews {}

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
    built: RefCell<view::Built>,
}

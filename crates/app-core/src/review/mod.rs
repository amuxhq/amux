//! Reading what an agent changed, and writing comments on it.
//!
//! The review lives on the agent's device, where every device of the
//! person's reads and changes the same one. What is kept here:
//!
//! - The page never changes under its reader. It shows one snapshot of the
//!   agent's work until the person looks again or asks for a newer one, and
//!   that takes its place once as much of it is loaded.
//! - What another device writes appears as it is saved, as long as it is of
//!   the snapshot shown.
//! - A half-written comment is dropped only by Cancel. It holds the code it
//!   was begun on, and is saved on that code wherever it is by then.
//! - Words leave the field once the device has them. A save whose answer was
//!   lost is made again under the same name, so there is never a second
//!   comment.
//!
//! `rules` is what happens, `writing` what becomes of a comment being
//! written, `round` the reading of one that was sent, `view` what is shown.
//! `sheet` is one snapshot with its rows.

pub mod diff_rows;
pub mod find;
mod keep;
pub mod page;
mod place;
mod round;
mod rows;
mod rules;
mod sheet;
mod summaries;
mod view;
mod writing;

use std::collections::BTreeMap;
use std::sync::Arc;

pub use keep::forget;
use place::Stretch;
pub use rows::{ReviewMoved, ReviewRows};
use sheet::Sheet;
use ui_format::SentReviewRef;
use view::Seat;
pub use view::{
    ReviewCode, ReviewCommentOffers, ReviewFresh, ReviewHere, ReviewJump, ReviewMap, ReviewMapFile,
    ReviewPageView, ReviewPicked, ReviewQuestion, ReviewRoundView, ReviewShown, ReviewTrouble,
    ReviewWritingView, SeatAt, SharedFound, TextInstead, WrittenOf,
};
use wire::{ByteKey, EditReviewResponse, OpenReviewResponse, ReviewSummary};
use writing::Writing;

use crate::composer::Comments;
use crate::fleet::NotDone;
use crate::kit::{Edit, Field, Memo, Ms, Outcome};
use crate::{ReviewChip, ReviewFound, ReviewView};
pub use crate::{ReviewRow, ReviewRowOf};

/// What a person does to a review.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ReviewAct {
    /// Brings the review up, at a place in it when one is given.
    Open(Option<ReviewPlace>),
    /// Brings up the round a message in the chat sent, or the text of it
    /// when the review no longer has the round.
    OpenRound {
        sent: SentReviewRef,
        text: String,
    },
    /// Shows what the agent has changed since, drafts moved onto it.
    Refresh,
    /// What the person is looking at, as the native list reports it when it
    /// comes to rest: the row at the top, and the files on screen. `jump` is
    /// the last [`ReviewJump::n`] it has gone to.
    Reading {
        at: Option<ReviewSpot>,
        files: Vec<String>,
        jump: u64,
    },
    /// The row at the top while the page still moves, for what says which
    /// file and function that is in. [`ReviewAct::Reading`] follows once it
    /// rests.
    Passing(String),
    View(ReviewView),
    Fold {
        path: String,
        folded: bool,
    },
    /// Marks a file read, and goes on to the next that is not.
    Read {
        path: String,
        read: bool,
    },
    /// Opens hidden lines, as a break offers them.
    Lines {
        path: String,
        start: u32,
        end: u32,
    },
    /// Folds away every line opened in a file.
    OnlyChanges(String),
    /// Opens a folded outdated comment, or folds it again.
    Toggle(ByteKey),
    /// Goes to a file, or a row in it, as the map and a search name them.
    GoTo {
        path: String,
        row: Option<String>,
    },
    NextChange,
    PreviousChange,
    /// To the head of the file after the one being read, or before it, in
    /// the page's order.
    NextFile,
    PreviousFile,
    /// Brings the map up over the page, or puts it away, where there is no
    /// room for it beside. Going to anything from it puts it away.
    Map(bool),
    /// Opens or shuts what the map lists of a file, which then stays so.
    Outline {
        path: String,
        open: bool,
    },
    Search(Edit),
    /// Looks for these words, which the field then shows.
    SearchFor(String),
    /// Takes away the words searched for, from the field too.
    ClearSearch,
    /// Chooses the next of what the search found, or the one before.
    Choose(bool),
    /// Goes to the one chosen, or the first.
    GoToFound,
    /// Chooses the next of what the search found, or the one before, and
    /// goes to it.
    StepFound(bool),

    // Rows, each by its key.
    Select(String),
    /// Stretches what is picked to this row, within its file.
    Extend(String),
    /// Picks the next line or file's head by the keyboard, or the one
    /// before, or stretches what is picked to it, and brings it into sight.
    Step {
        on: bool,
        stretch: bool,
    },
    /// What a tap does where there is no drag: picks a row, stretches to
    /// another, and lets go of the only one.
    Tap(String),
    Unselect,
    /// Words typed with rows picked and no field to go to: they begin a
    /// comment on what is picked, or go on with the one begun.
    Write(String),
    /// Begins a comment on what is picked.
    Comment,
    /// The same, on one row: a file's head is the whole file.
    CommentOn(String),
    /// Begins to change the words of a comment.
    Edit(ByteKey),
    Typed(Edit),
    Save,
    /// Drops what is being written, which nothing else does.
    Cancel,
    /// Asks whether to delete a comment, which nothing brings back.
    Delete(ByteKey),

    AskDiscard,
    AskStartOver,
    /// Yes to what was asked.
    GoAhead,
    /// No to it.
    PutAway,
    /// On to the message that sends the comments.
    ToMessage,
}

/// A place in a file, from outside the review.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ReviewPlace {
    pub path: String,
    /// A line of the file as it is now.
    pub line: Option<u32>,
}

/// Where a reader is: a row, and how far below the top of the page it is.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ReviewSpot {
    pub row: String,
    pub below: i32,
}

/// What a comment's seat is worked out from: the rows made, the comment and
/// the lines picked.
type SeatKey = (u64, Vec<u8>, (bool, Option<(u32, u32)>));

#[derive(Debug, Default)]
pub struct Review {
    /// The review's entry on the agent's row, as last seen.
    mark: Option<Mark>,
    newest: Newest,
    link: Link,
    page: Page,
    round: Option<round::Round>,
    /// The review was on screen when last settled.
    up: bool,
    /// The map is over the page.
    map: bool,
    writing: Option<Writing>,
    keeping: keep::Keeping,
    /// The comment's words. One field for every comment, so that a native
    /// one is told of each change of what is written.
    words: Field,
    search: Field,
    /// Which of what it found is chosen: files, then definitions, then
    /// lines.
    chosen: Option<usize>,
    question: Option<Question>,
    doing: Vec<(Doing, Outcome<EditReviewResponse>)>,
    trouble: Option<(Doing, NotDone)>,
    /// The comments that go with the next message.
    pub waiting: Option<Comments>,
    /// What those were made from.
    waiting_of: (Option<Mark>, Option<ReviewChip>, u64),
    /// Counts up whenever rows are made, for what is worked out from them.
    drawn: u64,
    found: Memo<(u64, String), ReviewFound>,
    seat: Memo<SeatKey, Seat>,
    here: Memo<(u64, String), Option<ReviewHere>>,
}

/// A review and how often it has changed, which starts again with each
/// review.
type Version = (Vec<u8>, u64);

/// What an agent's row says of its review.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Mark {
    version: Version,
    /// The agent's files changed since the newest snapshot.
    moved: bool,
}

/// The review as the agent's device last gave it, whatever the page shows.
#[derive(Debug, Default)]
struct Newest {
    summary: Option<Arc<ReviewSummary>>,
    /// The version it was asked for at, so that it is at least as new. Of a
    /// call the device refused, too: the same would be refused again.
    version: Option<Version>,
    reading: Option<(Version, Outcome<OpenReviewResponse>)>,
    /// How many times it was given.
    taken: u64,
}

impl Newest {
    /// Whether what was read is at least as new as the row's `version`: of
    /// the same review, at its counter or later. An answer to this device's
    /// own edit can be ahead of the row.
    fn covers(&self, version: &Version) -> bool {
        self.version
            .as_ref()
            .is_some_and(|(id, at)| *id == version.0 && *at >= version.1)
    }
}

/// Whether the agent's device can be asked anything.
#[derive(Debug, Default)]
struct Link {
    online: bool,
    /// A call did not get there or back, and when to try again should the
    /// device seem in reach all along.
    cut: Option<Ms>,
}

#[derive(Debug, Default)]
struct Page {
    shown: bool,
    /// A look the person has taken and the device has not been asked for.
    look: Option<Look>,
    asking: Option<(Look, Outcome<OpenReviewResponse>)>,
    sheet: Option<Sheet>,
    /// A newer snapshot, on its way to take the place of the one shown.
    next: Option<Next>,
    /// The agent's work, or the review, has moved on from what is shown.
    behind: bool,
    /// Why the last look came to nothing.
    failed: Option<Unseen>,
    /// The view shown, and the one the person picked.
    view: Option<ReviewView>,
    picked: Option<ReviewView>,
    folds: BTreeMap<String, bool>,
    opened: Vec<Vec<u8>>,
    marks: BTreeMap<String, Marking>,
    at: Option<ReviewSpot>,
    /// The row at the top, while the page moves.
    passing: Option<String>,
    /// The file last gone to, which is the one read until the reader leaves
    /// where that brought them: its head cannot always reach the top.
    led: Option<Led>,
    /// Whether the map lists what changed in a file, where the person said.
    outlines: BTreeMap<String, bool>,
    /// Hidden lines asked for, whose rows are fresh once they are here.
    opening: Option<(String, u32, u32)>,
    fresh: Option<ReviewFresh>,
    /// The files on screen.
    files: Vec<String>,
    going: Option<Going>,
    jump: Option<ReviewJump>,
    jumps: u64,
    picked_rows: Option<Picked>,
    /// The last row of those a comment was begun on, and where the reader
    /// was: the arrows go on from it.
    left: Option<(String, Option<ReviewSpot>)>,
    /// Something the rows are made of moved.
    stale: bool,
    /// It has moved on since a comment lost the code it was begun on.
    turned: bool,
}

#[derive(Clone, Debug)]
struct Led {
    path: String,
    /// The row at the top once the page had gone there.
    row: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct Look {
    /// Asks for a new snapshot even with drafts on the old one.
    refresh: bool,
    /// The comment being written when it was asked for. The page may move
    /// under that one, and under no other.
    over: Option<Vec<u8>>,
    /// The version the review was at when the device was asked.
    of: Option<Version>,
}

#[derive(Debug)]
struct Next {
    sheet: Sheet,
    over: Option<Vec<u8>>,
    /// What is read of the one shown, which is read of this one first.
    load: Vec<(ReviewView, Vec<String>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Unseen {
    NoRepository,
    Refused(String),
}

/// A file being marked read, or unread, at the agent's device.
#[derive(Debug)]
struct Marking {
    /// What the person wants, and what the device was asked for.
    read: bool,
    asked: bool,
    outcome: Outcome<EditReviewResponse>,
}

/// Where the page is to be, until the rows for it are there.
#[derive(Clone, Debug)]
struct Going {
    path: String,
    to: To,
    below: i32,
    /// The jump that brought its file up, while its lines load.
    by: Option<u64>,
    /// The person asked for this file, so it opens if it is folded.
    opens: bool,
}

#[derive(Clone, Debug)]
enum To {
    Head,
    Row(String),
    /// A line of the file as the snapshot has it.
    Line(u32),
    /// The same code, wherever it is now.
    Code(Stretch),
}

/// Rows picked, the first and the last of them in the order picked.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Picked {
    path: String,
    from: String,
    to: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Question {
    Discard,
    StartOver,
    Delete(ByteKey),
}

/// Something asked of the review, beside saving a comment.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Doing {
    /// Marking a file read, or unread.
    Mark(String),
    /// Reading lines of a file left out at a break.
    Lines(String),
    Delete(ByteKey),
    Discard,
    StartOver,
    /// Reading the comments that go with the next message.
    Comments,
}

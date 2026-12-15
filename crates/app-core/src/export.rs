//! How the kit's values look to Swift and Kotlin, where that is not how they
//! are written here: a value shared between screens crosses as itself, and
//! a generic one under the name of what it holds.

use ui_state::AgentKey;
use ui_view::{
    AskCard, ChatAgents, FilesFound, FolderRow, MarkedLines, ReviewCodeLine, ReviewFound,
    ReviewRow, Row, UsageView,
};
use wire::ByteKey;

use crate::act::{Act, Offer, Why};
use crate::card::RunsOn;
use crate::composer::{QueuedView, UnderwayView};
use crate::feed::{FeedMoved, MessageCard, MessageMark};
use crate::files::FoldersMoved;
use crate::fleet::{AgentRow, AgentsMoved};
use crate::kit::{ChatId, FileId, Given, RowsMoved, Shared, Words, Zone};
use crate::review::{ReviewCode, ReviewMap, ReviewMapFile, ReviewMoved, SharedFound};
use crate::terminals::{TerminalLine, TerminalLinesMoved};
use crate::usage::ActivityPage;

uniffi::custom_newtype!(FileId, u32);

uniffi::custom_type!(Zone, String, {
    lower: |zone| zone.0.iana_name().unwrap_or("UTC").to_owned(),
    try_lift: |name| Ok(Zone::named(&name)),
});

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatIdView {
    pub profile: ByteKey,
    pub agent: AgentKey,
}

uniffi::custom_type!(ChatId, ChatIdView, {
    lower: |id| ChatIdView {
        profile: ByteKey(id.profile),
        agent: id.agent,
    },
    try_lift: |view| Ok(ChatId {
        profile: view.profile.0,
        agent: view.agent,
    }),
});

/// Something a person can do, or why they cannot. What is ready is done by
/// handing it back as it is.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum OfferView {
    Hidden,
    Disabled(Why),
    Ready(Act),
}

uniffi::custom_type!(Offer, OfferView, {
    lower: |offer| match offer {
        Offer::Hidden => OfferView::Hidden,
        Offer::Disabled(why) => OfferView::Disabled(why),
        Offer::Ready(act) => OfferView::Ready(act),
    },
    try_lift: |view| Ok(match view {
        OfferView::Hidden => Offer::Hidden,
        OfferView::Disabled(why) => Offer::Disabled(why),
        OfferView::Ready(act) => Offer::Ready(act),
    }),
});

/// What a native text field shows: it takes the words when it comes on
/// screen and when `rev` moves, and at no other time.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GivenView {
    pub rev: u64,
    pub words: Words,
}

uniffi::custom_type!(Given, GivenView, {
    lower: |given| GivenView {
        rev: given.rev,
        words: (*given.words).clone(),
    },
    try_lift: |view| Ok(Given {
        rev: view.rev,
        words: Shared::new(view.words),
    }),
});

pub type QueuedViews = Shared<Vec<QueuedView>>;
uniffi::custom_type!(QueuedViews, Vec<QueuedView>, {
    lower: |rows| (*rows).clone(),
    try_lift: |rows| Ok(Shared::new(rows)),
});

pub type MessageMarks = Shared<Vec<MessageMark>>;
uniffi::custom_type!(MessageMarks, Vec<MessageMark>, {
    lower: |marks| (*marks).clone(),
    try_lift: |marks| Ok(Shared::new(marks)),
});

pub type MessageCards = Shared<Vec<MessageCard>>;
uniffi::custom_type!(MessageCards, Vec<MessageCard>, {
    lower: |cards| (*cards).clone(),
    try_lift: |cards| Ok(Shared::new(cards)),
});

pub type SharedAgents = Shared<ChatAgents>;
uniffi::custom_type!(SharedAgents, ChatAgents, {
    lower: |agents| (*agents).clone(),
    try_lift: |agents| Ok(Shared::new(agents)),
});

pub type CardRunsOn = Shared<RunsOn>;
uniffi::custom_type!(CardRunsOn, RunsOn, {
    lower: |runs| (*runs).clone(),
    try_lift: |runs| Ok(Shared::new(runs)),
});

pub type SharedAsk = Shared<AskCard>;
uniffi::custom_type!(SharedAsk, AskCard, {
    lower: |ask| (*ask).clone(),
    try_lift: |ask| Ok(Shared::new(ask)),
});

pub type AgentSettings = Shared<ui_view::SettingsView>;
uniffi::custom_type!(AgentSettings, ui_view::SettingsView, {
    lower: |settings| (*settings).clone(),
    try_lift: |settings| Ok(Shared::new(settings)),
});

pub type UnderwayViews = Shared<Vec<UnderwayView>>;
uniffi::custom_type!(UnderwayViews, Vec<UnderwayView>, {
    lower: |rows| (*rows).clone(),
    try_lift: |rows| Ok(Shared::new(rows)),
});

pub type AgentKeys = Shared<Vec<AgentKey>>;
uniffi::custom_type!(AgentKeys, Vec<AgentKey>, {
    lower: |agents| (*agents).clone(),
    try_lift: |agents| Ok(Shared::new(agents)),
});

/// How a chat's rows moved: those that went, those that came, then those
/// that changed where they are, each place counted as the list stands at
/// that moment.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FeedMovedView {
    pub removed: Vec<u32>,
    pub inserted: Vec<PlacedRow>,
    pub changed: Vec<PlacedRow>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PlacedRow {
    pub at: u32,
    pub row: Row,
}

/// How the list of agents moved, read as [`FeedMovedView`] is.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AgentsMovedView {
    pub removed: Vec<u32>,
    pub inserted: Vec<PlacedAgent>,
    pub changed: Vec<PlacedAgent>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PlacedAgent {
    pub at: u32,
    pub row: AgentRow,
}

fn placed<T: Clone, P>(rows: Vec<(usize, Shared<T>)>, place: fn(u32, T) -> P) -> Vec<P> {
    let rows = rows.into_iter();
    rows.map(|(at, row)| place(at as u32, (*row).clone()))
        .collect()
}

fn lifted<T, P>(rows: Vec<P>, of: fn(P) -> (u32, T)) -> Vec<(usize, Shared<T>)> {
    let rows = rows.into_iter().map(of);
    rows.map(|(at, row)| (at as usize, Shared::new(row)))
        .collect()
}

uniffi::custom_type!(FeedMoved, FeedMovedView, {
    lower: |moved| FeedMovedView {
        removed: moved.removed.iter().map(|at| *at as u32).collect(),
        inserted: placed(moved.inserted, |at, row| PlacedRow { at, row }),
        changed: placed(moved.changed, |at, row| PlacedRow { at, row }),
    },
    try_lift: |view| Ok(RowsMoved {
        removed: view.removed.iter().map(|at| *at as usize).collect(),
        inserted: lifted(view.inserted, |one| (one.at, one.row)),
        changed: lifted(view.changed, |one| (one.at, one.row)),
    }),
});

uniffi::custom_type!(AgentsMoved, AgentsMovedView, {
    lower: |moved| AgentsMovedView {
        removed: moved.removed.iter().map(|at| *at as u32).collect(),
        inserted: placed(moved.inserted, |at, row| PlacedAgent { at, row }),
        changed: placed(moved.changed, |at, row| PlacedAgent { at, row }),
    },
    try_lift: |view| Ok(RowsMoved {
        removed: view.removed.iter().map(|at| *at as usize).collect(),
        inserted: lifted(view.inserted, |one| (one.at, one.row)),
        changed: lifted(view.changed, |one| (one.at, one.row)),
    }),
});

/// How the lines of a terminal on screen moved, read as [`FeedMovedView`]
/// is: a line that did not change is not sent again.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TerminalLinesMovedView {
    pub removed: Vec<u32>,
    pub inserted: Vec<PlacedLine>,
    pub changed: Vec<PlacedLine>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PlacedLine {
    pub at: u32,
    pub line: TerminalLine,
}

uniffi::custom_type!(TerminalLinesMoved, TerminalLinesMovedView, {
    lower: |moved| TerminalLinesMovedView {
        removed: moved.removed.iter().map(|at| *at as u32).collect(),
        inserted: placed(moved.inserted, |at, line| PlacedLine { at, line }),
        changed: placed(moved.changed, |at, line| PlacedLine { at, line }),
    },
    try_lift: |view| Ok(RowsMoved {
        removed: view.removed.iter().map(|at| *at as usize).collect(),
        inserted: lifted(view.inserted, |one| (one.at, one.line)),
        changed: lifted(view.changed, |one| (one.at, one.line)),
    }),
});

/// How the rows of a folder moved, read as [`FeedMovedView`] is.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FoldersMovedView {
    pub removed: Vec<u32>,
    pub inserted: Vec<PlacedFolder>,
    pub changed: Vec<PlacedFolder>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PlacedFolder {
    pub at: u32,
    pub row: FolderRow,
}

uniffi::custom_type!(FoldersMoved, FoldersMovedView, {
    lower: |moved| FoldersMovedView {
        removed: moved.removed.iter().map(|at| *at as u32).collect(),
        inserted: placed(moved.inserted, |at, row| PlacedFolder { at, row }),
        changed: placed(moved.changed, |at, row| PlacedFolder { at, row }),
    },
    try_lift: |view| Ok(RowsMoved {
        removed: view.removed.iter().map(|at| *at as usize).collect(),
        inserted: lifted(view.inserted, |one| (one.at, one.row)),
        changed: lifted(view.changed, |one| (one.at, one.row)),
    }),
});

pub type Found = Shared<FilesFound>;
uniffi::custom_type!(Found, FilesFound, {
    lower: |found| (*found).clone(),
    try_lift: |found| Ok(Shared::new(found)),
});

pub type LinesMarked = Shared<Vec<MarkedLines>>;
uniffi::custom_type!(LinesMarked, Vec<MarkedLines>, {
    lower: |lines| (*lines).clone(),
    try_lift: |lines| Ok(Shared::new(lines)),
});

pub type AccountsLeft = Shared<UsageView>;
uniffi::custom_type!(AccountsLeft, UsageView, {
    lower: |left| (*left).clone(),
    try_lift: |left| Ok(Shared::new(left)),
});

pub type SharedActivity = Shared<ActivityPage>;
uniffi::custom_type!(SharedActivity, ActivityPage, {
    lower: |page| (*page).clone(),
    try_lift: |page| Ok(Shared::new(page)),
});

/// How a review's rows moved, read as [`FeedMovedView`] is.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReviewMovedView {
    pub removed: Vec<u32>,
    pub inserted: Vec<PlacedReviewRow>,
    pub changed: Vec<PlacedReviewRow>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PlacedReviewRow {
    pub at: u32,
    pub row: ReviewRow,
}

uniffi::custom_type!(ReviewMoved, ReviewMovedView, {
    lower: |moved| ReviewMovedView {
        removed: moved.removed.iter().map(|at| *at as u32).collect(),
        inserted: placed(moved.inserted, |at, row| PlacedReviewRow { at, row }),
        changed: placed(moved.changed, |at, row| PlacedReviewRow { at, row }),
    },
    try_lift: |view| Ok(RowsMoved {
        removed: view.removed.iter().map(|at| *at as usize).collect(),
        inserted: lifted(view.inserted, |one| (one.at, one.row)),
        changed: lifted(view.changed, |one| (one.at, one.row)),
    }),
});

uniffi::custom_type!(ReviewMap, Vec<ReviewMapFile>, {
    lower: |files| (*files).clone(),
    try_lift: |files| Ok(Shared::new(files)),
});

uniffi::custom_type!(ReviewCode, Vec<ReviewCodeLine>, {
    lower: |lines| (*lines).clone(),
    try_lift: |lines| Ok(Shared::new(lines)),
});

uniffi::custom_type!(SharedFound, ReviewFound, {
    lower: |found| (*found).clone(),
    try_lift: |found| Ok(Shared::new(found)),
});

use std::sync::Arc;

use super::round::{At, Round};
use super::rows::ReviewRows;
use super::sheet::Drawn;
use super::{Doing, Question, Review, ReviewAct};
use crate::act::{Act, Gone, Offer, Why};
use crate::files::LineRange;
use crate::fleet::NotDone;
use crate::kit::{ChatId, Given, Shared, memos_off};
use crate::{
    FileStatus, ReviewBanner, ReviewCodeLine, ReviewEmpty, ReviewFileHead, ReviewFound,
    ReviewHeader, ReviewOutline, ReviewPageComposer, ReviewPageState, ReviewRow, ReviewRowOf,
};

pub type ReviewMap = Shared<Vec<ReviewMapFile>>;
pub type ReviewCode = Shared<Vec<ReviewCodeLine>>;
pub type SharedFound = Shared<ReviewFound>;

/// A review on screen, and what is said of one wherever its chat is. Its
/// rows follow on their own, and so does its map.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReviewShown {
    /// Asks before the comments that go with the next message are deleted.
    pub discard: Offer,
    pub question: Option<ReviewQuestion>,
    /// What could not be done, until the next thing is.
    pub trouble: Option<ReviewTrouble>,
    pub page: Option<ReviewPageView>,
    /// In place of the page: a round that was sent.
    pub round: Option<ReviewRoundView>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ReviewQuestion {
    /// Deletes every comment not sent.
    Discard {
        comments: u32,
        confirm: Offer,
        cancel: Offer,
    },
    /// Deletes the review, those and the sent ones.
    StartOver {
        comments: u32,
        confirm: Offer,
        cancel: Offer,
    },
    /// Deletes one comment.
    Delete { confirm: Offer, cancel: Offer },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReviewTrouble {
    pub what: Doing,
    pub why: NotDone,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReviewPageView {
    /// Nothing has been read of it yet.
    pub opening: bool,
    pub header: Option<ReviewHeader>,
    pub banners: Vec<ReviewBanner>,
    pub empty: Option<ReviewEmpty>,
    /// Shows what the agent has changed since, or tries again.
    pub refresh: Offer,
    pub start_over: Offer,
    /// While comments wait to go with it.
    pub to_message: Offer,
    pub search: Given,
    pub found: SharedFound,
    /// Which of what was found is chosen by the keyboard, counted through
    /// the files, then the definitions, then the lines.
    pub chosen: Option<u32>,
    pub picked: Option<ReviewPicked>,
    pub writing: Option<ReviewWritingView>,
    pub jump: Option<ReviewJump>,
    /// What is being read.
    pub here: Option<ReviewHere>,
    /// The map is over the page ([`ReviewAct::Map`]).
    pub map: bool,
    /// The files whose changed functions and types the map lists: the one
    /// the page rests on, and those the person opened.
    pub outlines: Vec<String>,
    /// Rows to show the eye once.
    pub fresh: Option<ReviewFresh>,
    /// What each comment on the page offers, by its id, as its row names it.
    pub comments: Vec<ReviewCommentOffers>,
}

/// What a comment's row offers.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReviewCommentOffers {
    pub id: wire::ByteKey,
    /// Its words in the field, to change; hidden while they are.
    pub edit: Offer,
    pub delete: Offer,
}

/// Rows picked to comment on, the first and last by where they are on the
/// page.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReviewPicked {
    pub first: String,
    pub last: String,
    /// Where the first stands among all the rows of the page, and how many
    /// there are.
    pub at: u32,
    pub rows: u32,
    /// The lines they are, unless it is the whole file.
    pub lines: Option<LineRange>,
    pub comment: Offer,
}

/// The file being read, and where in it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ReviewHere {
    pub path: String,
    /// The definitions around it, outermost first.
    pub scope: Vec<String>,
    /// The nearest line from there on that the file still has.
    pub line: Option<u32>,
}

/// Lines just opened, or a change just gone to, once for each `n`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ReviewFresh {
    pub n: u64,
    pub rows: Vec<String>,
}

/// The list goes to this row and stands it so far below the top, once for
/// each `n`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ReviewJump {
    pub n: u64,
    pub row: String,
    pub below: i32,
    /// No further than brings it into sight, wherever that is.
    #[uniffi(default = false)]
    pub near: bool,
}

/// What the words being written are.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum WrittenOf {
    New,
    /// A comment not sent yet.
    Draft,
    /// One that was: the agent has the words as they were, and is not told
    /// of these.
    Sent {
        round: u32,
    },
    /// One sent while its words were being changed. These are saved as a
    /// comment of their own, for the next message.
    SentMeanwhile {
        round: u32,
    },
    /// One deleted while its words were being changed. Saving puts it back.
    Deleted,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReviewWritingView {
    pub of: WrittenOf,
    pub field: Given,
    /// Its file, and the lines of it; none for the whole file.
    pub path: String,
    pub first: Option<u32>,
    pub last: Option<u32>,
    /// The row it stands under; none when its file is not on the page.
    pub under: Option<String>,
    pub at: SeatAt,
    /// The code it was begun on, to show where its lines are not.
    pub code: ReviewCode,
    pub save: Offer,
    pub cancel: Offer,
    pub delete: Offer,
    /// Why it is not saved.
    pub failed: Option<NotDone>,
    /// The device no longer has the code it was begun on: refreshing finds
    /// its lines again.
    pub lost: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SeatAt {
    /// Under its lines, or at the head of the file it is on.
    Lines,
    /// Its lines are not drawn just now.
    Hidden,
    /// Its lines have changed since, or are gone.
    Changed,
}

/// Where a comment's field stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Seat {
    pub row: Option<String>,
    pub at: SeatAt,
}

/// A file of the change, as a list of them shows it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReviewMapFile {
    pub path: String,
    pub old_path: Option<String>,
    pub status: FileStatus,
    pub added: u32,
    pub removed: u32,
    pub read: bool,
    /// False for one listed only for the comments on it.
    pub in_change: bool,
    pub comments: u32,
    /// The functions and types changed in it.
    pub outline: ReviewOutline,
}

impl ReviewMapFile {
    pub(super) fn of(head: &ReviewFileHead) -> Self {
        Self {
            path: head.path.clone(),
            old_path: head.old_path.clone(),
            status: head.status,
            added: head.added,
            removed: head.removed,
            read: head.read,
            in_change: head.in_change,
            comments: head.comments,
            outline: head.outline.clone(),
        }
    }
}

/// A round that was sent, read and not changed.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ReviewRoundView {
    /// Which it is, as the message expected until it is found.
    pub number: u32,
    pub opening: bool,
    pub header: Option<ReviewHeader>,
    pub banners: Vec<ReviewBanner>,
    /// What the agent read, when that is all there is to show, and why.
    pub text: Option<String>,
    pub why: Option<TextInstead>,
    /// On to the review as it is now.
    pub to_review: Offer,
}

/// Why a round is shown as the text the agent read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TextInstead {
    /// The device is out of reach, and none of it was read before.
    Unreachable,
    /// The review was started over, or its comments were changed before the
    /// agent took them.
    NotHeld,
}

impl Review {
    pub fn view(&self, chat: &ChatId, gone: Option<Gone>) -> Option<ReviewShown> {
        let act = |act: ReviewAct| Act::Review(chat.clone(), act);
        let ready = |one: ReviewAct| match gone {
            Some(gone) => Offer::Disabled(Why::Gone(gone)),
            None => Offer::Ready(act(one)),
        };
        let busy = |doing: &Doing| self.doing.iter().any(|(under_way, _)| under_way == doing);
        let drafts = self.waiting.as_ref().map(|waiting| waiting.chip.comments);
        let discard = match drafts {
            None => Offer::Hidden,
            Some(_) if busy(&Doing::Discard) => Offer::Disabled(Why::Working),
            Some(_) => ready(ReviewAct::AskDiscard),
        };
        let (confirm, cancel) = (ready(ReviewAct::GoAhead), ready(ReviewAct::PutAway));
        let question = self.question.as_ref().map(|question| match question {
            Question::Discard => ReviewQuestion::Discard {
                comments: drafts.unwrap_or_default(),
                confirm,
                cancel,
            },
            Question::StartOver => ReviewQuestion::StartOver {
                comments: drafts.unwrap_or_default(),
                confirm,
                cancel,
            },
            Question::Delete(_) => ReviewQuestion::Delete { confirm, cancel },
        });
        let trouble = self.trouble.as_ref();
        let shown = ReviewShown {
            question,
            trouble: trouble.map(|(what, why)| ReviewTrouble {
                what: what.clone(),
                why: why.clone(),
            }),
            page: self.page.shown.then(|| self.page_view(&ready)),
            round: self.round.as_ref().map(|round| {
                let to_review = ready(ReviewAct::Open(None));
                round_view(round, to_review)
            }),
            discard,
        };
        let nothing = shown.discard == Offer::Hidden
            && shown.question.is_none()
            && shown.trouble.is_none()
            && shown.page.is_none()
            && shown.round.is_none();
        (!nothing).then_some(shown)
    }

    /// The rows on screen, of the page or of the round in its place.
    pub fn rows(&self) -> ReviewRows {
        self.on_screen(|drawn| drawn.rows.clone())
    }

    pub fn map(&self) -> ReviewMap {
        self.on_screen(|drawn| drawn.map.clone())
    }

    fn on_screen<T: Default>(&self, read: impl FnOnce(&Drawn) -> T) -> T {
        if let Some(round) = &self.round {
            return match &round.at {
                At::Shown(sheet) if memos_off() => read(&round.anew(sheet)),
                At::Shown(sheet) => read(sheet.drawn(crate::ReviewView::All)),
                _ => T::default(),
            };
        }
        match self.page.drawn().filter(|_| self.page.shown) {
            Some((sheet, view, _)) if memos_off() => {
                read(&sheet.anew(&self.page.choices(&self.link, view)))
            }
            Some((.., drawn)) => read(drawn),
            None => T::default(),
        }
    }

    fn page_view(&self, ready: &impl Fn(ReviewAct) -> Offer) -> ReviewPageView {
        let page = &self.page;
        let meta = match page.drawn() {
            Some(_) => self.on_screen(|drawn| drawn.meta.clone()),
            None => {
                let state = ReviewPageState {
                    notices: page.notices(&self.link),
                    ..Default::default()
                };
                ReviewPageComposer::new().compose(None, |_| Vec::new(), &[], &state)
            }
        };
        let starting_over = self
            .doing
            .iter()
            .any(|(doing, _)| *doing == Doing::StartOver);
        let drafts = meta.header.as_ref().is_some_and(|header| header.drafts > 0);
        ReviewPageView {
            opening: meta.opening,
            refresh: match page.asking.is_some() || page.next.is_some() {
                true => Offer::Disabled(Why::Working),
                false => ready(ReviewAct::Refresh),
            },
            start_over: match &meta.header {
                None => Offer::Hidden,
                Some(_) if starting_over => Offer::Disabled(Why::Working),
                Some(_) => ready(ReviewAct::AskStartOver),
            },
            to_message: match drafts {
                true => ready(ReviewAct::ToMessage),
                false => Offer::Hidden,
            },
            header: meta.header,
            banners: meta.banners,
            empty: meta.empty,
            search: self.search.given(),
            found: self.find(),
            chosen: self.chosen.map(|at| at as u32),
            picked: self.picked(ready),
            writing: self.writing_view(ready),
            jump: page.jump.clone(),
            here: self.here(),
            map: self.map,
            outlines: self.outlines(),
            fresh: page.fresh.clone(),
            comments: self.comment_offers(ready),
        }
    }

    fn here(&self) -> Option<ReviewHere> {
        let page = &self.page;
        let (.., drawn) = page.drawn()?;
        let at = (page.passing.as_ref()).or(page.at.as_ref().map(|at| &at.row))?;
        let here = self.here.get((self.drawn, at.clone()), || {
            let (path, rows, index) = drawn.rows.find(at)?;
            let lines = || {
                rows[index..].iter().filter_map(|row| match &row.of {
                    ReviewRowOf::Line(line) => Some(line),
                    _ => None,
                })
            };
            let scope = lines().next().and_then(|line| line.scope);
            let head = rows.iter().find_map(|row| match &row.of {
                ReviewRowOf::File(head) => Some(head),
                _ => None,
            });
            let scope = scope.zip(head).map(|(at, head)| &head.scopes[at as usize]);
            Some(ReviewHere {
                path: path.to_owned(),
                scope: scope.map_or(Vec::new(), |scope| scope.labels.clone()),
                line: lines().find_map(|line| line.new_line),
            })
        });
        match &page.led {
            Some(led) if Some(&led.path) != here.as_ref().as_ref().map(|here| &here.path) => {
                Some(ReviewHere {
                    path: led.path.clone(),
                    scope: Vec::new(),
                    line: None,
                })
            }
            _ => (*here).clone(),
        }
    }

    fn outlines(&self) -> Vec<String> {
        let page = &self.page;
        let rests = page.led.as_ref().map(|led| led.path.as_str()).or_else(|| {
            let (.., drawn) = page.drawn()?;
            Some(drawn.rows.find(&page.at.as_ref()?.row)?.0)
        });
        let rests = rests.filter(|path| !page.outlines.contains_key(*path));
        let opened = page.outlines.iter().filter(|(_, open)| **open);
        let opened = opened.map(|(path, _)| path.as_str());
        opened.chain(rests).map(str::to_owned).collect()
    }

    /// Each comment of the review can be changed, unless its words are in
    /// the field already, and deleted.
    fn comment_offers(&self, ready: &impl Fn(ReviewAct) -> Offer) -> Vec<ReviewCommentOffers> {
        let Some((sheet, ..)) = self.page.drawn() else {
            return Vec::new();
        };
        let writing = self.writing.as_ref().map(|writing| &writing.id);
        let comments = sheet.summary.comments.iter();
        let offers = comments.map(|comment| {
            let id = wire::ByteKey(comment.id.clone());
            let deleting = Doing::Delete(id.clone());
            let deleting = self.doing.iter().any(|(doing, _)| *doing == deleting);
            ReviewCommentOffers {
                edit: match writing == Some(&comment.id) {
                    true => Offer::Hidden,
                    false => ready(ReviewAct::Edit(id.clone())),
                },
                delete: match deleting {
                    true => Offer::Disabled(Why::Working),
                    false => ready(ReviewAct::Delete(id.clone())),
                },
                id,
            }
        });
        offers.collect()
    }

    /// What the search finds, in the files read so far.
    pub(super) fn find(&self) -> SharedFound {
        let words = self.search.words().text.trim().to_owned();
        let Some((sheet, view, drawn)) = self.page.drawn().filter(|_| !words.is_empty()) else {
            return SharedFound::default();
        };
        self.found.get((self.drawn, words.clone()), || {
            let files = drawn.rows.files();
            let heads = files.filter_map(|(_, rows)| crate::file_head(rows));
            crate::find_in_change(&words, heads, sheet.read(view))
        })
    }

    fn picked(&self, ready: &impl Fn(ReviewAct) -> Offer) -> Option<ReviewPicked> {
        let picked = self.page.picked_rows.as_ref()?;
        let (.., drawn) = self.page.drawn()?;
        let rows = drawn.rows.file(&picked.path)?;
        let is_end = |row: &Arc<ReviewRow>| row.key == picked.from || row.key == picked.to;
        let first = rows.iter().position(is_end)?;
        let last = rows.iter().rposition(is_end)?;
        let line = |at: usize| match &rows[at].of {
            ReviewRowOf::Line(line) => line.new_line.or(line.old_line),
            _ => None,
        };
        Some(ReviewPicked {
            first: rows[first].key.clone(),
            last: rows[last].key.clone(),
            at: (drawn.rows.before(&picked.path) + first) as u32,
            rows: (last - first + 1) as u32,
            lines: line(first).map(|first| LineRange {
                first,
                last: line(last).unwrap_or(first),
            }),
            comment: match self.page.spot() {
                Some(_) => ready(ReviewAct::Comment),
                None => Offer::Disabled(Why::NoLine),
            },
        })
    }

    pub(super) fn seat(&self) -> Option<Shared<Seat>> {
        let writing = self.writing.as_ref()?;
        let (sheet, view, drawn) = self.page.drawn()?;
        let on = (writing.removed, writing.lines());
        let key = (self.drawn, writing.id.clone(), on);
        Some(self.seat.get(key, || {
            writing.seat(sheet, drawn, sheet.waits_for(view, &writing.path))
        }))
    }

    fn writing_view(&self, ready: &impl Fn(ReviewAct) -> Offer) -> Option<ReviewWritingView> {
        let writing = self.writing.as_ref()?;
        let seat = self.seat();
        let lines = writing.lines();
        let saving = writing.saving.is_some();
        let id = wire::ByteKey(writing.id.clone());
        Some(ReviewWritingView {
            of: writing.of.clone(),
            field: self.words.given(),
            path: writing.path.clone(),
            first: lines.map(|(first, _)| first),
            last: lines.map(|(_, last)| last),
            under: seat.as_ref().and_then(|seat| seat.row.clone()),
            at: seat.map_or(SeatAt::Hidden, |seat| seat.at),
            code: writing.code.clone(),
            save: match saving {
                true => Offer::Disabled(Why::Working),
                false if self.words.words().text.trim().is_empty() => {
                    Offer::Disabled(Why::NothingWritten)
                }
                false => ready(ReviewAct::Save),
            },
            cancel: ready(ReviewAct::Cancel),
            delete: match writing.of {
                WrittenOf::Draft | WrittenOf::Sent { .. } => {
                    let doing = Doing::Delete(id.clone());
                    match self.doing.iter().any(|(under_way, _)| *under_way == doing) {
                        true => Offer::Disabled(Why::Working),
                        false => ready(ReviewAct::Delete(id)),
                    }
                }
                _ => Offer::Hidden,
            },
            failed: writing.failed.clone(),
            lost: writing.lost,
        })
    }
}

fn round_view(round: &Round, to_review: Offer) -> ReviewRoundView {
    let meta = match &round.at {
        At::Shown(sheet) => sheet.drawn(crate::ReviewView::All).meta.clone(),
        _ => Default::default(),
    };
    let why = match &round.at {
        At::Text(why) => Some(*why),
        _ => None,
    };
    ReviewRoundView {
        number: round.number.unwrap_or(round.sent.round),
        opening: matches!(round.at, At::Finding(_) | At::Listing { .. }),
        header: meta.header,
        banners: meta.banners,
        text: why.map(|_| round.text.clone()),
        why,
        to_review,
    }
}

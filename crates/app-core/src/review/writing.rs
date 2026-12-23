//! A comment being written: the code it was begun on, and what became of
//! its saves.

use std::sync::Arc;

use ui_format::LineKind;
use wire::{
    EditReviewResponse, ReviewAnchor, ReviewComment, ReviewLine, ReviewLineKind, ReviewPlacement,
    ReviewPutComment, ReviewSummary, review_edit, review_placement,
};

use super::To;
use super::place::{self, Stretch};
use super::rules::edit;
use super::sheet::{Drawn, Sheet};
use super::view::{ReviewCode, Seat, SeatAt, WrittenOf};
use crate::fleet::NotDone;
use crate::kit::{ChatId, Cx, Outcome, Shared};
use crate::{ReviewCodeLine, ReviewHeader, ReviewRow, ReviewRowOf, file_head};

#[derive(Debug)]
pub(super) struct Writing {
    /// The comment's name, chosen as writing begins, so that however often
    /// it is saved there is one of it.
    pub id: Vec<u8>,
    pub of: WrittenOf,
    /// Its file, as the page names it.
    pub path: String,
    /// Where it was begun, and so where it is saved.
    anchor: ReviewAnchor,
    /// It is on lines that were taken out.
    pub removed: bool,
    /// The lines themselves, to find them in later code; none for a comment
    /// on the whole file.
    stretch: Option<Stretch>,
    pub code: ReviewCode,
    /// The words it began with.
    pub begun: String,
    pub saving: Option<(String, Outcome<EditReviewResponse>)>,
    /// What was saved last by a save that may or may not have landed.
    pub tried: Option<String>,
    /// The device no longer has the code it was begun on: it is put on the
    /// same lines of the next snapshot.
    pub lost: bool,
    pub failed: Option<NotDone>,
}

/// One as it outlives the app.
#[derive(Clone, PartialEq, prost::Message)]
pub(super) struct Kept {
    /// With the words written so far.
    #[prost(message, optional, tag = "1")]
    comment: Option<ReviewComment>,
    #[prost(string, tag = "2")]
    begun: String,
    /// The review has none of it.
    #[prost(bool, tag = "3")]
    new: bool,
}

/// Where a comment on the rows picked goes.
#[derive(Debug)]
pub(super) struct Spot {
    path: String,
    anchor: ReviewAnchor,
    removed: bool,
    stretch: Option<Stretch>,
    code: ReviewCode,
}

fn code(rows: &[Arc<ReviewRow>]) -> impl Iterator<Item = &ReviewCodeLine> {
    rows.iter().filter_map(|row| match &row.of {
        ReviewRowOf::Line(line) => Some(line),
        _ => None,
    })
}

impl Spot {
    /// The lines between two rows of one file, or the whole file for its
    /// head alone; none when there is no line between them.
    pub fn of(
        header: &ReviewHeader,
        path: &str,
        rows: &[Arc<ReviewRow>],
        (from, to): (usize, usize),
    ) -> Option<Self> {
        let (from, to) = (from.min(to), from.max(to));
        let anchor = crate::anchor_in_rows(header, rows, from, to)?;
        let removed = anchor.commit != header.snapshot;
        let picked = code(&rows[from..=to]);
        Some(Self {
            path: path.to_owned(),
            stretch: Stretch::of(code(rows), removed, anchor.start, anchor.end),
            code: Shared::new(picked.cloned().collect()),
            anchor: anchor.to_wire(),
            removed,
        })
    }
}

impl Writing {
    pub fn new(id: Vec<u8>, spot: Spot) -> Self {
        Self {
            id,
            of: WrittenOf::New,
            path: spot.path,
            anchor: spot.anchor,
            removed: spot.removed,
            stretch: spot.stretch,
            code: spot.code,
            begun: String::new(),
            saving: None,
            tried: None,
            lost: false,
            failed: None,
        }
    }

    /// Changes the words of a comment the review has.
    pub fn change(comment: &ReviewComment) -> Self {
        let anchor = comment.anchor.clone().unwrap_or_default();
        let placed = comment.placement.as_ref();
        let path = placed.map(|placed| placed.path.clone());
        let path = path.filter(|path| !path.is_empty());
        let path = path.unwrap_or_else(|| anchor.path.clone());
        let at = placed.and_then(|placed| placed.at.as_ref());
        let removed = matches!(at, Some(review_placement::At::Compared(_)));
        let code = crate::comment_code(&path, comment);
        let lines = anchor.lines.unwrap_or_default();
        Self {
            of: match comment.round {
                Some(round) => WrittenOf::Sent { round },
                None => WrittenOf::Draft,
            },
            stretch: Stretch::of(code.iter(), removed, lines.start, lines.end),
            begun: comment.text.clone(),
            ..Self::new(
                comment.id.clone(),
                Spot {
                    path,
                    anchor,
                    removed,
                    stretch: None,
                    code: Shared::new(code),
                },
            )
        }
    }

    pub fn kept(&self, words: &str) -> Kept {
        let lines = self.anchor.lines.unwrap_or_default();
        let at = match self.removed {
            true => review_placement::At::Compared(Default::default()),
            false => review_placement::At::Lines(lines),
        };
        let snippet = self.code.iter().map(|line| ReviewLine {
            kind: match line.kind {
                LineKind::Added => ReviewLineKind::Added,
                LineKind::Removed => ReviewLineKind::Removed,
                LineKind::Context => ReviewLineKind::Context,
            } as i32,
            old_line: line.old_line.unwrap_or_default(),
            new_line: line.new_line.unwrap_or_default(),
            text: line.text.clone(),
            runs: Vec::new(),
        });
        Kept {
            comment: Some(ReviewComment {
                id: self.id.clone(),
                anchor: Some(self.anchor.clone()),
                text: words.to_owned(),
                snippet: snippet.collect(),
                round: match self.of {
                    WrittenOf::Sent { round } => Some(round),
                    _ => None,
                },
                placement: Some(ReviewPlacement {
                    at: Some(at),
                    path: self.path.clone(),
                    ..ReviewPlacement::default()
                }),
                ..ReviewComment::default()
            }),
            begun: self.begun.clone(),
            new: matches!(self.of, WrittenOf::New | WrittenOf::SentMeanwhile { .. }),
        }
    }

    /// One that was kept, and its words; none when none was.
    pub fn of_kept(kept: Kept) -> Option<(Self, String)> {
        let mut writing = Self::change(&kept.comment?);
        let words = std::mem::replace(&mut writing.begun, kept.begun);
        if kept.new {
            writing.of = WrittenOf::New;
        }
        Some((writing, words))
    }

    /// Where the page goes to show it.
    pub fn place(&self) -> To {
        self.stretch.clone().map_or(To::Head, To::Code)
    }

    pub fn is_new(&self) -> bool {
        self.of == WrittenOf::New
    }

    /// Moves a comment on its way to its first save to other lines.
    pub fn move_to(&mut self, spot: Spot) {
        (self.path, self.anchor, self.removed) = (spot.path, spot.anchor, spot.removed);
        (self.stretch, self.code) = (spot.stretch, spot.code);
        self.lost = false;
    }

    pub fn save(&mut self, chat: &ChatId, words: &str, cx: &mut Cx<'_>) {
        let put = ReviewPutComment {
            id: self.id.clone(),
            anchor: Some(self.anchor.clone()),
            text: words.to_owned(),
        };
        let outcome = edit(chat, review_edit::Of::Put(put), cx);
        self.saving = Some((words.to_owned(), outcome));
        self.failed = None;
    }

    /// Holds what is written against the review as it now is. Says whether
    /// the last save has landed after all.
    pub fn heed(&mut self, now: &ReviewSummary, cx: &mut Cx<'_>) -> bool {
        let held = now.comments.iter().find(|held| held.id == self.id);
        match (&self.of, held) {
            (_, Some(held)) if self.tried.as_ref() == Some(&held.text) => {
                self.landed(held);
                return true;
            }
            // The agent has the words as they were. These were meant for it
            // too, so they are a comment of their own.
            (WrittenOf::Draft, Some(held)) if let Some(round) = held.round => {
                self.id = cx.new_id();
                self.of = WrittenOf::SentMeanwhile { round };
            }
            (WrittenOf::Draft | WrittenOf::Sent { .. }, None) => self.of = WrittenOf::Deleted,
            (WrittenOf::Deleted, Some(held)) => self.landed(held),
            _ => {}
        }
        false
    }

    /// The review has it, in these words.
    pub fn landed(&mut self, held: &ReviewComment) {
        self.of = match held.round {
            Some(round) => WrittenOf::Sent { round },
            None => WrittenOf::Draft,
        };
        self.begun = held.text.clone();
        self.tried = None;
        self.failed = None;
        self.lost = false;
    }

    /// The page has moved on and the device no longer has the old code: it
    /// is on the same lines of the new, or on its file.
    pub fn find_again(&mut self, drawn: &Drawn) {
        let Some((header, rows)) = drawn.header().zip(drawn.rows.file(&self.path)) else {
            return;
        };
        let found = self.stretch.as_ref().and_then(|lines| lines.find(rows));
        if let Some((start, lines)) = found.zip(self.anchor.lines) {
            self.anchor.commit = match self.removed {
                true => header.compared_with.clone(),
                false => header.snapshot.clone(),
            };
            let end = start + lines.end - lines.start;
            self.anchor.lines = Some(wire::ReviewLineRange { start, end });
        } else if let Some(whole) = Spot::of(header, &self.path, rows, (0, 0)) {
            (self.anchor, self.removed) = (whole.anchor, whole.removed);
        }
        self.lost = false;
    }

    /// Where its field stands on the page.
    pub fn seat(&self, sheet: &Sheet, drawn: &Drawn, waits: bool) -> Seat {
        let own = format!("c/{}", hex(&self.id));
        if drawn.rows.find(&own).is_some() {
            return Seat {
                row: Some(own),
                at: SeatAt::Lines,
            };
        }
        // On the newest code its lines have not changed: this view only
        // leaves them out.
        let newest = match self.removed {
            true => &sheet.summary.base_commit,
            false => &sheet.summary.snapshot,
        };
        let unseen = match self.anchor.commit == *newest {
            true => SeatAt::Hidden,
            false => SeatAt::Changed,
        };
        let (Some(header), Some(rows)) = (drawn.header(), drawn.rows.file(&self.path)) else {
            return Seat {
                row: None,
                at: unseen,
            };
        };
        let head = rows.first().map(|row| row.key.clone());
        let at_head = |at| Seat {
            row: head.clone(),
            at,
        };
        let lines = self.anchor.lines.filter(|lines| lines.start > 0);
        let Some(lines) = lines else {
            // A comment that was on lines is on its file once they cannot be
            // found.
            return at_head(match self.stretch {
                None => SeatAt::Lines,
                Some(_) => SeatAt::Changed,
            });
        };
        if waits || file_head(rows).is_none_or(|head| head.folded) {
            return at_head(SeatAt::Hidden);
        }
        let commit = match self.removed {
            true => &header.compared_with,
            false => &header.snapshot,
        };
        let same = self.anchor.commit == *commit;
        let start = match &self.stretch {
            Some(stretch) if !same => stretch.find(rows),
            _ => Some(lines.start),
        };
        let last = start.map(|start| start + lines.end - lines.start);
        let row = last.and_then(|last| place::line(rows, self.removed, last));
        match row {
            Some(row) => Seat {
                row: Some(row.key.clone()),
                at: SeatAt::Lines,
            },
            None if same => at_head(SeatAt::Hidden),
            None => at_head(unseen),
        }
    }

    /// The first and last line it is on, on its side of the code; none for
    /// the whole file.
    pub fn lines(&self) -> Option<(u32, u32)> {
        let lines = self.anchor.lines.filter(|lines| lines.start > 0)?;
        Some((lines.start, lines.end))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

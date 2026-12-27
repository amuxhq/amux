//! A round that was sent, read whole and changed by nothing.

use std::collections::BTreeMap;
use std::sync::Arc;

use ui_format::SentReviewRef;
use wire::{ChangedFile, GetReviewFilesResponse, OpenReviewResponse, ReviewSummary};

use super::rules::look;
use super::sheet::{self, Choices, Sheet};
use super::summaries::round_of;
use super::view::TextInstead;
use crate::kit::{ChatId, Cx, Failure, Listening, Outcome};
use crate::{ReviewNotice, ReviewView};

#[derive(Debug)]
pub(super) struct Round {
    pub sent: SentReviewRef,
    /// What the agent read, for when the review has no such round.
    pub text: String,
    /// Its number, once it is found.
    pub number: Option<u32>,
    pub at: At,
    /// The device cannot be reached, so this is what was here already.
    cut: bool,
    folds: BTreeMap<String, bool>,
    /// Something its rows are made of moved.
    stale: bool,
}

#[derive(Debug)]
pub(super) enum At {
    Finding(Outcome<OpenReviewResponse>),
    Listing {
        round: Box<ReviewSummary>,
        files: Vec<ChangedFile>,
        stream: Listening<GetReviewFilesResponse>,
    },
    Shown(Box<Sheet>),
    Text(TextInstead),
}

impl Round {
    pub fn new(chat: &ChatId, sent: SentReviewRef, text: String, cx: &mut Cx<'_>) -> Self {
        Self {
            sent,
            text,
            number: None,
            at: At::Finding(look(chat, false, true, cx)),
            cut: false,
            folds: BTreeMap::new(),
            stale: false,
        }
    }

    pub fn let_go(self, cx: &mut Cx<'_>) {
        if let At::Finding(outcome) = self.at {
            cx.let_go(outcome);
        }
    }

    fn choices(&self) -> Choices<'_> {
        let notices = match self.cut {
            true => vec![ReviewNotice::Unreachable],
            false => Vec::new(),
        };
        Choices {
            view: ReviewView::All,
            folds: &self.folds,
            opened: &[],
            marks: Vec::new(),
            notices,
        }
    }

    pub fn anew(&self, sheet: &Sheet) -> sheet::Drawn {
        sheet.anew(&self.choices())
    }

    /// Reads on. `held` is the review as it was last read here, and `page`
    /// the one the person was last shown. Says whether its rows were made
    /// again.
    pub fn settle(
        &mut self,
        chat: &ChatId,
        held: Option<&ReviewSummary>,
        page: Option<&Sheet>,
        cx: &mut Cx<'_>,
    ) -> bool {
        if let At::Finding(outcome) = &mut self.at {
            let Some(answer) = cx.heard(outcome) else {
                return false;
            };
            let answer = answer.map(|answer| answer.review.unwrap_or_default());
            self.found(chat, answer, held, page, cx);
        }
        if let At::Listing {
            round,
            files,
            stream,
        } = &mut self.at
        {
            while let Some(answer) = cx.next(stream) {
                files.extend(answer.changed);
            }
            let Some(ended) = cx.ended(stream) else {
                return false;
            };
            round.files = std::mem::take(files);
            let mut sheet = Sheet::new(Arc::new(std::mem::take(&mut **round)));
            if let Some(why) = ended {
                self.fell(&mut sheet, &why);
            }
            self.show(sheet);
        }
        let mut at = std::mem::replace(&mut self.at, At::Text(TextInstead::NotHeld));
        let mut drew = false;
        if let At::Shown(sheet) = &mut at {
            let (heard, lost) = sheet.hear(cx);
            self.stale |= heard;
            for lost in lost {
                if let sheet::Lost::Files(_, why) = lost {
                    self.fell(sheet, &why);
                }
            }
            if self.stale {
                (drew, self.stale) = (true, sheet.draw(&self.choices(), &[]));
            }
            if self.stale {
                cx.wake(cx.now);
            }
            if !self.cut {
                sheet.fetch(chat, ReviewView::All, &[], cx);
            }
        }
        self.at = at;
        drew
    }

    /// The device can be reached again.
    pub fn back(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        if !std::mem::take(&mut self.cut) {
            return;
        }
        self.ask_again(chat, cx);
    }

    pub fn ask_again(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        self.stale = true;
        if let At::Text(_) = self.at {
            self.at = At::Finding(look(chat, false, true, cx));
        }
    }

    fn found(
        &mut self,
        chat: &ChatId,
        answer: Result<ReviewSummary, Failure>,
        held: Option<&ReviewSummary>,
        page: Option<&Sheet>,
        cx: &mut Cx<'_>,
    ) {
        let (id, input) = (&self.sent.review_id.0, &self.sent.input_id.0);
        self.cut = answer.as_ref().is_err_and(Failure::may_pass);
        let found = match &answer {
            Ok(now) => round_of(now, id, input),
            Err(_) if self.cut => held.and_then(|held| round_of(held, id, input)),
            Err(_) => None,
        };
        let Some((number, round)) = found else {
            self.at = At::Text(match self.cut {
                true => TextInstead::Unreachable,
                false => TextInstead::NotHeld,
            });
            return;
        };
        self.number = Some(number);
        let mut sheet = Sheet::new(Arc::new(round));
        if let Some(page) = page {
            sheet.borrow(page);
        }
        if self.cut || !sheet.summary.files.is_empty() {
            return self.show(sheet);
        }
        self.at = At::Listing {
            stream: sheet::list(chat, &sheet.summary, cx),
            files: Vec::new(),
            round: Box::new((*sheet.summary).clone()),
        };
    }

    /// Every file is open: it is read to see what was sent.
    fn show(&mut self, sheet: Sheet) {
        let files = sheet.summary.files.iter();
        self.folds = files.map(|file| (file.path.clone(), false)).collect();
        self.at = At::Shown(Box::new(sheet));
        self.stale = true;
    }

    fn fell(&mut self, sheet: &mut Sheet, why: &Failure) {
        self.stale = true;
        match why.may_pass() {
            true => self.cut = true,
            // Its comments are shown with the code they were written on.
            false => sheet.short = Some((ReviewView::All, ReviewNotice::RoundGone)),
        }
    }
}

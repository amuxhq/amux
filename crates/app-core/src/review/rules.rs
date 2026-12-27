use std::collections::BTreeSet;
use std::sync::Arc;

use ui_format::LineKind;
use wire::{
    EditReviewRequest, EditReviewResponse, ErrorCode, OpenReviewRequest, OpenReviewResponse,
    ReviewEdit, ReviewMarkFile, ReviewSummary, review_edit,
};

use super::place::{self, Stretch};
use super::round::Round;
use super::sheet::{Choices, Drawn, Lost, Sheet};
use super::view::{ReviewFresh, ReviewJump, WrittenOf};
use super::writing::{Spot, Writing};
use super::{
    Doing, Going, Led, Link, Look, Mark, Marking, Next, Page, Picked, Question, Review, ReviewAct,
    ReviewSpot, To, Unseen, summaries,
};
use crate::body::News;
use crate::composer::{Comments, ComposerNews};
use crate::fleet::NotDone;
use crate::kit::{ChatId, Cx, Failure, Ms, Outcome, Told, Words};
use crate::pane::Tool;
use crate::{ReviewChip, ReviewNotice, ReviewRow, ReviewRowOf, ReviewView, file_head};

/// How long after a call that did not get through the device is asked again,
/// when it seems in reach all along. One that went out of reach is asked
/// once it is back.
const AGAIN_MS: Ms = 5_000;

pub(super) fn look(
    chat: &ChatId,
    refresh: bool,
    read_only: bool,
    cx: &mut Cx<'_>,
) -> Outcome<OpenReviewResponse> {
    cx.agent(chat).change(OpenReviewRequest {
        refresh,
        read_only,
        ..Default::default()
    })
}

pub(super) fn edit(
    chat: &ChatId,
    of: review_edit::Of,
    cx: &mut Cx<'_>,
) -> Outcome<EditReviewResponse> {
    cx.agent(chat).change(EditReviewRequest {
        edits: vec![ReviewEdit { of: Some(of) }],
        ..Default::default()
    })
}

/// What an agent's row says of its review.
#[derive(Default)]
struct Row {
    /// Its parent runs it: what it changes is in its parent's review.
    native: bool,
    mark: Option<Mark>,
    chip: Option<ReviewChip>,
    online: bool,
}

impl Row {
    /// None while the agent is not known.
    fn of(chat: &ChatId, told: &Told) -> Option<Self> {
        let fleet = told.fleet_so_far(&chat.profile)?;
        let agent = fleet.agent(&chat.agent)?;
        let here = fleet.here().map_or(&[][..], wire::HostEntry::host_id);
        let entry = agent.review.as_ref();
        Some(Self {
            native: agent.native.is_some(),
            mark: entry.map(|entry| Mark {
                version: (entry.review_id.clone(), entry.counter),
                moved: entry.moved,
            }),
            chip: crate::review_chip(agent),
            online: crate::reach(fleet, here, &chat.agent.host).online(),
        })
    }
}

impl Page {
    /// The view shown, the page as it was drawn last in it, and its files.
    pub(super) fn drawn(&self) -> Option<(&Sheet, ReviewView, &Drawn)> {
        let sheet = self.sheet.as_ref()?;
        let view = sheet.view(self.view);
        Some((sheet, view, sheet.drawn(view)))
    }

    pub(super) fn choices(&self, link: &Link, view: ReviewView) -> Choices<'_> {
        let mut notices = self.notices(link);
        if self.behind {
            notices.push(ReviewNotice::Moved);
        }
        let marks = self.marks.iter();
        Choices {
            view,
            folds: &self.folds,
            opened: &self.opened,
            marks: marks
                .map(|(path, mark)| (path.as_str(), mark.read))
                .collect(),
            notices,
        }
    }

    /// What is wrong, whether or not there is anything to show.
    pub(super) fn notices(&self, link: &Link) -> Vec<ReviewNotice> {
        let failed = self.failed.iter().map(|why| match why {
            Unseen::NoRepository => ReviewNotice::NotARepository,
            Unseen::Refused(words) => ReviewNotice::SnapshotFailed {
                message: words.clone(),
            },
        });
        let cut = link.cut.map(|_| ReviewNotice::Unreachable);
        failed.chain(cut).collect()
    }

    /// The rows picked, as what a comment on them is on.
    pub(super) fn spot(&self) -> Option<Spot> {
        let picked = self.picked_rows.as_ref()?;
        let (.., drawn) = self.drawn()?;
        let rows = drawn.rows.file(&picked.path)?;
        let at = |key: &str| rows.iter().position(|row| row.key == key);
        let ends = (at(&picked.from)?, at(&picked.to)?);
        Spot::of(drawn.header()?, &picked.path, rows, ends)
    }

    pub(super) fn go(&mut self, path: String, to: To) {
        self.going = Some(Going {
            path,
            to,
            below: 0,
            opens: true,
            by: None,
        });
    }

    fn jump(&mut self, row: String, below: i32) -> u64 {
        self.jumps += 1;
        let n = self.jumps;
        self.at = Some(ReviewSpot {
            row: row.clone(),
            below,
        });
        self.passing = None;
        self.jump = Some(ReviewJump {
            n,
            row,
            below,
            near: false,
        });
        n
    }

    /// Brings a row into sight, which leaves the reader where they are.
    fn show(&mut self, row: String) {
        self.jumps += 1;
        self.jump = Some(ReviewJump {
            n: self.jumps,
            row,
            below: 0,
            near: true,
        });
    }

    fn freshen(&mut self, rows: Vec<String>) {
        let n = self.fresh.as_ref().map_or(0, |fresh| fresh.n) + 1;
        self.fresh = Some(ReviewFresh { n, rows });
    }

    /// Where the reader is, to be found again among other rows.
    fn place(&self) -> Option<Going> {
        let at = self.at.as_ref()?;
        let (.., drawn) = self.drawn()?;
        let (path, rows, index) = drawn.rows.find(&at.row)?;
        let to = match &rows[index].of {
            ReviewRowOf::File(_) => To::Head,
            ReviewRowOf::Comment(_) => To::Row(at.row.clone()),
            _ => {
                let code = rows[index..].iter().find_map(|row| match &row.of {
                    ReviewRowOf::Line(line) => Some(line),
                    _ => None,
                });
                code.and_then(|line| {
                    let removed = line.kind == LineKind::Removed;
                    let number = if removed {
                        line.old_line
                    } else {
                        line.new_line
                    }?;
                    let all = rows.iter().filter_map(|row| match &row.of {
                        ReviewRowOf::Line(line) => Some(line),
                        _ => None,
                    });
                    Stretch::of(all, removed, number, number)
                })
                .map_or(To::Head, To::Code)
            }
        };
        Some(Going {
            path: path.to_owned(),
            to,
            below: at.below,
            opens: false,
            by: None,
        })
    }

    /// Goes where the person is going, as far as the rows are there. Says
    /// whether the rows must be made again first.
    fn arrive(&mut self) -> bool {
        let Some(mut going) = self.going.take() else {
            return false;
        };
        let Some((sheet, view, drawn)) = self.drawn() else {
            self.going = Some(going);
            return false;
        };
        // A file asked for that has not changed since the last round, though it
        // may be listed for its comments, is among all the changes. A place
        // only kept while the view changes is not asked for.
        let listed = |files: &[wire::ChangedFile]| files.iter().any(|file| file.path == going.path);
        if going.opens
            && view == ReviewView::SinceLast
            && !listed(&sheet.summary.since_last)
            && listed(&sheet.summary.files)
        {
            self.pick_view(ReviewView::All);
            self.going = Some(going);
            return true;
        }
        let Some(rows) = drawn.rows.file(&going.path) else {
            return false;
        };
        let head = rows[0].key.clone();
        let folded = file_head(rows).is_some_and(|head| head.folded);
        if folded && going.opens {
            self.folds.insert(going.path.clone(), false);
            self.stale = true;
            self.going = Some(going);
            return true;
        }
        let found = match &going.to {
            To::Head => Some(&head),
            To::Row(key) => rows.iter().map(|row| &row.key).find(|row| *row == key),
            To::Line(line) => place::line(rows, false, *line).map(|row| &row.key),
            To::Code(code) => code.row(rows).map(|row| &row.key),
        };
        if let Some(row) = found.cloned() {
            if going.opens {
                // A change is shown with all of it that follows.
                let changed = |row: &&Arc<ReviewRow>| match &row.of {
                    ReviewRowOf::Line(line) => line.kind != LineKind::Context,
                    _ => false,
                };
                let from = rows.iter().skip_while(|it| it.key != row);
                let fresh: Vec<_> = from.take_while(changed).map(|it| it.key.clone()).collect();
                if !fresh.is_empty() {
                    self.freshen(fresh);
                }
                self.led = Some(Led {
                    path: going.path.clone(),
                    row: None,
                });
            }
            self.jump(row, going.below);
            return false;
        }
        if !folded && sheet.waits_for(view, &going.path) {
            // The file is in sight while its lines load.
            if going.by.is_none() {
                going.by = Some(self.jump(head, 0));
            }
            self.going = Some(going);
            return false;
        }
        let near = match &going.to {
            To::Line(line) => Some(*line),
            To::Code(code) => Some(code.start()),
            To::Head | To::Row(_) => None,
        };
        let near = near.and_then(|line| place::nearest(rows, line));
        let row = near.map_or(head, |row| row.key.clone());
        self.jump(row, going.below);
        false
    }

    fn pick_view(&mut self, view: ReviewView) {
        (self.view, self.picked) = (Some(view), Some(view));
        self.picked_rows = None;
        self.stale = true;
    }
}

impl Review {
    /// Chooses the next of what the search found, or the one before.
    fn choose(&mut self, on: bool) {
        let found = self.find();
        let count = found.files.len() + found.definitions.len() + found.lines.len();
        self.chosen = match (self.chosen, on) {
            _ if count == 0 => None,
            (None, true) => Some(0),
            (None, false) => Some(count - 1),
            (Some(at), true) => Some((at + 1).min(count - 1)),
            (Some(at), false) => Some(at.saturating_sub(1)),
        };
    }

    /// Goes to the one chosen, or the first.
    fn go_to_found(&mut self) {
        let found = self.find();
        let files = found.files.iter().map(|file| (&file.path, None));
        let definitions = found.definitions.iter();
        let definitions = definitions.map(|it| (&it.path, Some(&it.target)));
        let lines = found.lines.iter().map(|it| (&it.path, Some(&it.target)));
        let mut all = files.chain(definitions).chain(lines);
        if let Some((path, row)) = all.nth(self.chosen.unwrap_or(0)) {
            let to = row.map_or(To::Head, |row| To::Row(row.clone()));
            self.map = false;
            self.page.go(path.clone(), to);
        }
    }

    pub fn act(&mut self, chat: &ChatId, act: ReviewAct, cx: &mut Cx<'_>) -> Vec<News> {
        let mut news = Vec::new();
        if let ReviewAct::Typed(edit) = act {
            // Whatever becomes of the agent, what was written can be copied.
            if self.writing.is_some() {
                self.words.edit(edit);
            }
            return news;
        }
        // A chat may be asked for its review before its agent is known.
        let row = Row::of(chat, cx.told()).unwrap_or_default();
        if row.native {
            return news;
        }
        let reading = matches!(
            act,
            ReviewAct::Reading { .. }
                | ReviewAct::Passing(_)
                | ReviewAct::Map(_)
                | ReviewAct::Search(_)
                | ReviewAct::SearchFor(_)
                | ReviewAct::ClearSearch
        );
        if !reading {
            self.trouble = None;
        }
        match act {
            ReviewAct::Open(place) => {
                self.leave_round(cx);
                if let Some(place) = place {
                    let to = place.line.map_or(To::Head, To::Line);
                    self.page.go(place.path, to);
                }
                news.push(News::OpenReview(chat.clone()));
            }
            ReviewAct::OpenRound { sent, text } => {
                self.leave_round(cx);
                self.round = Some(Round::new(chat, sent, text, cx));
                news.push(News::OpenReview(chat.clone()));
            }
            ReviewAct::Refresh => {
                let asking = self.page.asking.as_ref();
                if !asking.is_some_and(|(look, _)| look.refresh) {
                    self.look(true);
                }
            }
            ReviewAct::Reading { at, files, jump } => self.reading(at, files, jump),
            ReviewAct::Passing(row) => self.passing(row),
            ReviewAct::Map(open) => self.show_map(open),
            ReviewAct::Outline { path, open } => {
                self.page.outlines.insert(path, open);
            }
            ReviewAct::View(view) => {
                if self.page.going.is_none() {
                    self.page.going = self.page.place();
                }
                self.page.pick_view(view);
            }
            ReviewAct::Fold { path, folded } => {
                self.page.folds.insert(path, folded);
                self.page.stale = true;
            }
            ReviewAct::Read { path, read } => self.read(chat, path, read, cx),
            ReviewAct::Lines { path, start, end } => {
                let view = self.page.drawn().map(|(_, view, _)| view);
                if let Some((view, sheet)) = view.zip(self.page.sheet.as_mut()) {
                    sheet.open_lines(chat, view, &path, (start, end), cx);
                    self.page.opening = Some((path, start, end));
                    self.page.stale = true;
                }
            }
            ReviewAct::OnlyChanges(path) => {
                if let Some(sheet) = &mut self.page.sheet {
                    sheet.only_changes(&path);
                    self.page.stale = true;
                }
            }
            ReviewAct::Toggle(id) => {
                let opened = &mut self.page.opened;
                match opened.iter().position(|opened| *opened == id.0) {
                    Some(at) => drop(opened.remove(at)),
                    None => opened.push(id.0),
                }
                self.page.stale = true;
            }
            ReviewAct::GoTo { path, row } => {
                self.map = false;
                self.page.go(path, row.map_or(To::Head, To::Row));
            }
            ReviewAct::NextChange => self.change(true),
            ReviewAct::NextFile => self.file(true),
            ReviewAct::PreviousFile => self.file(false),
            ReviewAct::PreviousChange => self.change(false),
            ReviewAct::Search(edit) => {
                self.search.edit(edit);
                self.chosen = None;
            }
            ReviewAct::ClearSearch => {
                self.search.clear();
                self.chosen = None;
            }
            ReviewAct::SearchFor(words) => {
                self.search.give(Words::plain(words));
                self.chosen = None;
            }
            ReviewAct::Choose(on) => self.choose(on),
            ReviewAct::GoToFound => self.go_to_found(),
            ReviewAct::StepFound(on) => {
                self.choose(on);
                self.go_to_found();
            }
            ReviewAct::Select(row) => self.select(&row),
            ReviewAct::Extend(row) => self.extend(&row),
            ReviewAct::Tap(row) => self.tap(&row),
            ReviewAct::Step { on, stretch } => self.step(on, stretch),
            ReviewAct::Unselect => self.page.picked_rows = None,
            ReviewAct::Comment => self.begin(cx),
            ReviewAct::CommentOn(row) => {
                if !self.busy_writing() {
                    self.select(&row);
                }
                self.begin(cx);
            }
            ReviewAct::Write(words) => self.write(&words, cx),
            ReviewAct::Edit(id) => self.change_words(&id.0),
            ReviewAct::Typed { .. } => {}
            ReviewAct::Save => self.save(chat, cx),
            ReviewAct::Cancel => self.stop_writing(cx),
            ReviewAct::Delete(id) => self.question = Some(Question::Delete(id)),
            ReviewAct::AskDiscard => {
                self.question = row.chip.map(|_| Question::Discard);
            }
            ReviewAct::AskStartOver => {
                self.question = self.page.sheet.as_ref().map(|_| Question::StartOver);
            }
            ReviewAct::GoAhead => match self.question.take() {
                Some(Question::Discard) => {
                    let discard = review_edit::Of::DiscardDrafts(wire::Empty {});
                    self.ask(chat, Doing::Discard, discard, cx);
                }
                Some(Question::StartOver) => {
                    let over = review_edit::Of::StartOver(wire::Empty {});
                    self.ask(chat, Doing::StartOver, over, cx);
                }
                Some(Question::Delete(id)) => {
                    let delete = review_edit::Of::Delete(id.0.clone());
                    self.ask(chat, Doing::Delete(id), delete, cx);
                }
                None => {}
            },
            ReviewAct::PutAway => self.question = None,
            ReviewAct::ToMessage => {
                news.push(News::Composer(chat.clone(), ComposerNews::TakeKeys));
            }
        }
        news
    }

    /// What its device refused is asked for again: it can answer now.
    pub fn ask_again(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        if self.page.failed.take().is_some() {
            self.look(false);
        }
        if let Some(round) = &mut self.round {
            round.ask_again(chat, cx);
        }
    }

    fn look(&mut self, refresh: bool) {
        self.link.cut = None;
        self.page.stale = true;
        self.page.look = Some(Look {
            refresh,
            over: self.writing.as_ref().map(|writing| writing.id.clone()),
            of: None,
        });
    }

    fn ask(&mut self, chat: &ChatId, doing: Doing, of: review_edit::Of, cx: &mut Cx<'_>) {
        if !self.doing.iter().any(|(under_way, _)| *under_way == doing) {
            self.doing.push((doing, edit(chat, of, cx)));
        }
    }

    fn reading(&mut self, at: Option<ReviewSpot>, files: Vec<String>, jump: u64) {
        let page = &mut self.page;
        if page.jump.as_ref().is_some_and(|last| jump < last.n) {
            // It has not gone there yet, so this is where it was before.
            return;
        }
        // They went elsewhere while the lines of it loaded.
        let left = |going: &Going| going.by.is_some() && !files.contains(&going.path);
        if page.going.as_ref().is_some_and(left) {
            page.going = None;
        }
        let row = at.as_ref().map(|at| &at.row);
        if let Some(led) = &mut page.led
            && led.row.is_none()
        {
            led.row = row.cloned();
        }
        page.led.take_if(|led| led.row.as_ref() != row);
        (page.at, page.files, page.passing) = (at, files, None);
    }

    fn passing(&mut self, row: String) {
        let page = &mut self.page;
        // Before it has gone where it was sent, or on its way there.
        let settled = |led: &Led| led.row.is_some();
        if page.led.as_ref().is_none_or(settled) {
            page.led.take_if(|led| led.row.as_ref() != Some(&row));
            page.passing = Some(row);
        }
    }

    // --- getting about ----------------------------------------------------

    /// Marks a file read or unread. It folds or opens with its mark,
    /// whatever it did before.
    fn read(&mut self, chat: &ChatId, path: String, read: bool, cx: &mut Cx<'_>) {
        let Some((sheet, _, drawn)) = self.page.drawn() else {
            return;
        };
        let snapshot = sheet.summary.snapshot.clone();
        let next = drawn.map.iter().filter(|file| {
            let marking = self.page.marks.get(&file.path);
            file.in_change && file.path != path && !marking.map_or(file.read, |mark| mark.read)
        });
        // The map is in the order of the page: on from here, then round to
        // those passed over.
        let here = drawn.map.iter().position(|file| file.path == path);
        let below = |file: &&super::ReviewMapFile| {
            let at = drawn.map.iter().position(|one| one.path == file.path);
            at > here
        };
        let next = next.clone().find(below).or_else(|| next.clone().next());
        let next = next.map(|file| file.path.clone()).filter(|_| read);
        match self.page.marks.get_mut(&path) {
            Some(marking) => marking.read = read,
            None => {
                let marking = mark(chat, &path, &snapshot, read, cx);
                self.page.marks.insert(path.clone(), marking);
            }
        }
        self.page.folds.remove(&path);
        self.page.stale = true;
        if let Some(next) = next {
            self.page.go(next, To::Head);
            if let Some(going) = &mut self.page.going {
                going.opens = false;
            }
        }
    }

    /// On to the next lines changed together, or back to those before.
    fn change(&mut self, on: bool) {
        let Some((.., drawn)) = self.page.drawn() else {
            return;
        };
        let rows: Vec<(&str, &Arc<ReviewRow>)> = (drawn.rows.files())
            .flat_map(|(path, rows)| rows.iter().map(move |row| (path, row)))
            .collect();
        let at = self.page.at.as_ref();
        let here = at.and_then(|at| rows.iter().position(|(_, row)| row.key == at.row));
        let stops = |at: &usize| starts_change(&rows, *at);
        let found = match (on, here) {
            (true, None) => (0..rows.len()).find(stops),
            (true, Some(here)) => (here + 1..rows.len()).find(stops),
            (false, here) => (0..here.unwrap_or(0)).rev().find(stops),
        };
        if let Some(at) = found {
            let (path, row) = rows[at];
            let (path, to) = (path.to_owned(), To::Row(row.key.clone()));
            self.page.go(path, to);
        }
    }

    /// To the head of the file after the one being read, or before it; from
    /// the top of the page, the first.
    fn file(&mut self, on: bool) {
        let Some((.., drawn)) = self.page.drawn() else {
            return;
        };
        let files: Vec<&str> = drawn.rows.files().map(|(path, _)| path).collect();
        let at = self.page.at.as_ref();
        let reading = at.and_then(|at| drawn.rows.find(&at.row));
        let here = reading.and_then(|(path, ..)| files.iter().position(|file| *file == path));
        let to = match (on, here) {
            (true, None) => Some(0),
            (true, Some(here)) => Some(here + 1),
            (false, here) => here.and_then(|here| here.checked_sub(1)),
        };
        if let Some(path) = to.and_then(|to| files.get(to)) {
            let path = (*path).to_owned();
            self.page.go(path, To::Head);
        }
    }

    // --- picking rows -----------------------------------------------------

    fn select(&mut self, key: &str) {
        let Some((.., drawn)) = self.page.drawn() else {
            return;
        };
        let Some((path, rows, at)) = drawn.rows.find(key) else {
            return;
        };
        if !matches!(rows[at].of, ReviewRowOf::Line(_) | ReviewRowOf::File(_)) {
            return;
        }
        self.page.picked_rows = Some(Picked {
            path: path.to_owned(),
            from: key.to_owned(),
            to: key.to_owned(),
        });
        self.follow_picked();
    }

    fn extend(&mut self, key: &str) {
        let found = (self.page.drawn()).and_then(|(.., drawn)| drawn.rows.find(key));
        let path = found.map(|(path, ..)| path.to_owned());
        if let Some(picked) = &mut self.page.picked_rows
            && path.as_ref() == Some(&picked.path)
        {
            picked.to = key.to_owned();
            self.follow_picked();
        }
    }

    fn tap(&mut self, key: &str) {
        let Some(picked) = &self.page.picked_rows else {
            return self.select(key);
        };
        let found = (self.page.drawn()).and_then(|(.., drawn)| drawn.rows.find(key));
        let same_file = found.is_some_and(|(path, ..)| path == picked.path);
        if picked.from == key && picked.to == key {
            self.page.picked_rows = None;
        } else if same_file {
            self.extend(key);
        } else {
            self.select(key);
        }
    }

    fn step(&mut self, on: bool, stretch: bool) {
        let Some((.., drawn)) = self.page.drawn() else {
            return;
        };
        let rows: Vec<&Arc<ReviewRow>> = drawn.rows.shared().collect();
        let stands = |key: &str| rows.iter().position(|row| row.key == key);
        let takes =
            |at: &usize| matches!(rows[*at].of, ReviewRowOf::Line(_) | ReviewRowOf::File(_));
        let picked = (self.page.picked_rows.as_ref()).and_then(|picked| stands(&picked.to));
        let left = self
            .page
            .left
            .as_ref()
            .filter(|(_, at)| *at == self.page.at);
        let left = left.and_then(|(row, _)| stands(row));
        let found = match picked.or(left) {
            Some(at) if on => (at + 1..rows.len()).find(takes),
            Some(at) => (0..at).rev().find(takes),
            // With nothing picked, the first there is to see.
            None => {
                let at = self.page.at.as_ref().and_then(|at| stands(&at.row));
                (at.unwrap_or(0)..rows.len()).find(takes)
            }
        };
        let Some(key) = found.map(|at| rows[at].key.clone()) else {
            return;
        };
        match stretch && picked.is_some() {
            true => self.extend(&key),
            false => self.select(&key),
        }
        // A stretch goes no further than its file.
        if (self.page.picked_rows.as_ref()).is_some_and(|picked| picked.to == key) {
            self.page.show(key);
        }
    }

    /// A comment on its way to its first save goes with the rows picked:
    /// that is how a person corrects the line they picked.
    fn follow_picked(&mut self) {
        if let Some(writing) = &mut self.writing
            && writing.is_new()
            && writing.saving.is_none()
            && let Some(spot) = self.page.spot()
        {
            writing.move_to(spot);
        }
    }

    // --- writing ----------------------------------------------------------

    /// Whether what is written would be lost by writing another.
    fn busy_writing(&self) -> bool {
        self.writing.as_ref().is_some_and(|writing| {
            writing.saving.is_some()
                || (!writing.is_new() && self.words.words().text != writing.begun)
        })
    }

    fn begin(&mut self, cx: &mut Cx<'_>) {
        if self.busy_writing() {
            return self.back_to_writing();
        }
        if self.writing.as_ref().is_some_and(Writing::is_new) {
            // The field is on the rows picked already.
            return;
        }
        if let Some(spot) = self.page.spot() {
            self.writing = Some(Writing::new(cx.new_id(), spot));
            self.words.clear();
        }
    }

    fn write(&mut self, words: &str, cx: &mut Cx<'_>) {
        let begun = self.writing.as_ref().is_some_and(Writing::is_new);
        if !begun && words.trim().is_empty() {
            return;
        }
        self.begin(cx);
        let writing = self.writing.as_ref();
        if writing.is_some_and(|writing| writing.is_new() && writing.saving.is_none()) {
            let so_far = &self.words.words().text;
            self.words.give(Words::plain(format!("{so_far}{words}")));
        }
    }

    fn change_words(&mut self, id: &[u8]) {
        let same = |writing: &Writing| writing.id == id;
        let half_written = |writing: &Writing| {
            writing.saving.is_some() || self.words.words().text != writing.begun
        };
        if let Some(writing) = &self.writing
            && (same(writing) || half_written(writing))
        {
            return self.back_to_writing();
        }
        let sheet = self.page.sheet.as_ref();
        let comments = sheet.map(|sheet| &sheet.summary.comments);
        let comment = comments
            .into_iter()
            .flatten()
            .find(|comment| comment.id == id);
        if let Some(comment) = comment {
            let writing = Writing::change(comment);
            self.words.give(Words::plain(&writing.begun));
            self.writing = Some(writing);
            self.page.picked_rows = None;
        }
    }

    /// Brings the field back in sight: it has words that would be lost.
    fn back_to_writing(&mut self) {
        let seat = self.seat().and_then(|seat| seat.row.clone());
        if let Some((row, writing)) = seat.zip(self.writing.as_ref()) {
            self.page.go(writing.path.clone(), To::Row(row));
        }
    }

    fn save(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let words = self.words.words().text.trim().to_owned();
        let Some(writing) = &mut self.writing else {
            return;
        };
        if writing.saving.is_some() || words.is_empty() {
            return;
        }
        let unchanged = matches!(writing.of, WrittenOf::Draft | WrittenOf::Sent { .. })
            && writing.begun == words
            && writing.tried.is_none();
        match unchanged {
            true => self.stop_writing(cx),
            false => writing.save(chat, &words, cx),
        }
    }

    fn stop_writing(&mut self, cx: &mut Cx<'_>) {
        if let Some((_, outcome)) = self.writing.take().and_then(|writing| writing.saving) {
            cx.let_go(outcome);
        }
        self.words.clear();
        if let Some(picked) = self.page.picked_rows.take() {
            self.page.left = Some((picked.to, self.page.at.clone()));
        }
    }

    fn hear_save(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let Some(writing) = &mut self.writing else {
            return;
        };
        let Some((words, outcome)) = &mut writing.saving else {
            return;
        };
        let Some(answer) = cx.heard(outcome) else {
            return;
        };
        let words = std::mem::take(words);
        writing.saving = None;
        match answer {
            Ok(answer) => {
                let now = answer.review.unwrap_or_default();
                let held = now.comments.iter().find(|held| held.id == writing.id);
                let sent = held.is_some_and(|held| held.round.is_some());
                let was_sent = matches!(writing.of, WrittenOf::Sent { .. });
                if sent && !was_sent {
                    // It went to the agent as it was while this was on its
                    // way, so the agent has yet to see these words.
                    writing.heed(&now, cx);
                    writing.save(chat, &words, cx);
                } else if self.words.words().text.trim() == words {
                    self.stop_writing(cx);
                } else if let Some(held) = held {
                    writing.landed(held);
                }
                self.take(now, true, cx);
            }
            Err(why) => {
                let gone = ErrorCode::FailedPrecondition;
                writing.lost = matches!(&why, Failure::Refused(no) if no.code() == gone);
                self.page.turned = false;
                if let Failure::Unsure(_) = why {
                    writing.tried = Some(words);
                    // The review says whether it landed.
                    self.newest.version = None;
                }
                self.fell(&why, cx.now);
                if let Some(writing) = &mut self.writing {
                    writing.failed = Some(NotDone::of(why));
                }
            }
        }
    }

    // --- what the device says ---------------------------------------------

    /// A call did not get there or back: whatever else is asked waits until
    /// the device can be reached. Says whether that is why it failed.
    fn fell(&mut self, why: &Failure, now: Ms) -> bool {
        let cut = why.may_pass();
        if cut {
            self.link.cut = Some(now + AGAIN_MS);
            self.page.stale = true;
        }
        cut
    }

    /// The review as its device has it now. The page takes what is of the
    /// code it shows; `edited`, an answer to something done here, brings its
    /// comments whatever code it is of.
    fn take(&mut self, now: ReviewSummary, edited: bool, cx: &mut Cx<'_>) {
        // A summary that names the row's counter it covers spares reading
        // the review again when the row reaches that counter, as it does
        // after every open or edit of this device's own.
        if let Some(counter) = now.counter {
            let newer = match &self.newest.version {
                Some((id, at)) if *id == now.id => counter >= *at,
                _ => true,
            };
            if newer {
                self.newest.version = Some((now.id.clone(), counter));
            }
        }
        let now = Arc::new(now);
        self.newest.summary = Some(now.clone());
        self.newest.taken += 1;
        if let Some(writing) = &mut self.writing
            && writing.saving.is_none()
            && writing.heed(&now, cx)
        {
            self.stop_writing(cx);
        }
        let page = &mut self.page;
        page.stale = true;
        let shown = page.sheet.as_mut();
        let later = page.next.as_mut().map(|next| &mut next.sheet);
        for (sheet, view) in [(shown, page.view), (later, None)] {
            let Some(sheet) = sheet else { continue };
            let held = &sheet.summary;
            if summaries::same_code(held, &now) {
                let mut now = (*now).clone();
                now.moved_drafts = held.moved_drafts;
                if sheet.view(view) == ReviewView::SinceLast && view.is_some() {
                    // A round sent meanwhile empties this list, which is not
                    // done under its reader.
                    now.rounds.clone_from(&held.rounds);
                    now.since_last.clone_from(&held.since_last);
                }
                sheet.summary = Arc::new(now);
            } else if held.id == now.id {
                if edited {
                    let now = summaries::with_comments(held, now.comments.clone());
                    sheet.summary = Arc::new(now);
                }
                page.behind = true;
            }
        }
    }

    /// The review was begun anew, here or on another device: the page is of
    /// one that is no more.
    fn over_again(&mut self) {
        let page = &mut self.page;
        (page.sheet, page.next) = (None, None);
        (page.at, page.going, page.picked_rows) = (None, None, None);
        (page.view, page.picked, page.behind) = (None, None, false);
        if let Some(writing) = &mut self.writing {
            writing.lost = true;
        }
        if self.page.shown {
            self.look(false);
        }
    }

    /// Whether the page may move on to an answer asked for while `over` was
    /// being written: never under a comment begun since.
    fn may_move(&self, over: Option<&Vec<u8>>) -> bool {
        let writing = self.writing.as_ref();
        writing.is_none_or(|writing| Some(&writing.id) == over)
    }

    fn looked(&mut self, look: Look, answer: Result<OpenReviewResponse, Failure>, cx: &mut Cx<'_>) {
        self.page.stale = true;
        let summary = match answer {
            Ok(answer) => answer.review.unwrap_or_default(),
            Err(why) => {
                if self.fell(&why, cx.now) {
                    // What is here is read meanwhile. A page with nothing on
                    // it still waits for its first look.
                    self.newest.version = None;
                    self.page.look = self.page.sheet.is_none().then_some(look);
                } else if let Failure::Refused(no) = why {
                    self.page.failed = Some(match no.code() {
                        ErrorCode::FailedPrecondition => Unseen::NoRepository,
                        _ => Unseen::Refused(no.message),
                    });
                }
                return;
            }
        };
        self.page.failed = None;
        if !self.may_move(look.over.as_ref()) {
            return self.take(summary, false, cx);
        }
        let held = self.page.sheet.take();
        self.take(summary.clone(), false, cx);
        let summary = Arc::new(summary);
        match held {
            None => self.install(Sheet::new(summary)),
            Some(mut sheet) if summaries::same_code(&sheet.summary, &summary) => {
                sheet.summary = summary;
                sheet.short = None;
                (self.page.behind, self.page.turned) = (false, true);
                self.page.view = Some(sheet.view(self.page.picked));
                self.page.sheet = Some(sheet);
            }
            Some(sheet) => {
                let load = match sheet.summary.id == summary.id {
                    true => sheet.read_of(&summary),
                    false => Vec::new(),
                };
                self.page.sheet = Some(sheet);
                self.page.next = Some(Next {
                    sheet: Sheet::new(summary),
                    over: look.over,
                    load,
                });
            }
        }
    }

    /// Reads as much of the next snapshot as is read of this one, and then
    /// turns the page to it.
    fn turn(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let Some(mut next) = self.page.next.take() else {
            return;
        };
        if !self.may_move(next.over.as_ref()) {
            self.page.behind = true;
            self.page.stale = true;
            return;
        }
        if let Some(lost) = next.sheet.hear(cx).1.into_iter().next() {
            let (Lost::Files(_, why) | Lost::Lines(_, why)) = lost;
            // The page that was there stays, and can be asked to move again.
            self.page.behind = true;
            self.page.stale = true;
            if !self.fell(&why, cx.now) {
                self.page.failed = Some(Unseen::Refused(why.to_string()));
            }
            return;
        }
        let here =
            (next.load.iter()).all(|(view, paths)| next.sheet.fetch_these(chat, *view, paths, cx));
        if here {
            next.sheet.stop();
            let view = next.sheet.view(self.page.picked);
            let choices = self.page.choices(&self.link, view);
            if !next.sheet.draw(&choices, &self.page.files) {
                return self.install(next.sheet);
            }
            cx.wake(cx.now);
        }
        self.page.next = Some(next);
    }

    fn install(&mut self, sheet: Sheet) {
        let page = &mut self.page;
        if page.going.is_none() {
            page.going = page.place();
        }
        page.view = Some(sheet.view(page.picked));
        page.sheet = Some(sheet);
        (page.behind, page.picked_rows) = (false, None);
        (page.stale, page.turned) = (true, true);
    }
}

impl Review {
    pub fn settle(&mut self, chat: &ChatId, tools: &BTreeSet<Tool>, open: bool, cx: &mut Cx<'_>) {
        let row = Row::of(chat, cx.told()).filter(|row| !row.native);
        let Some(row) = row else {
            return;
        };
        self.hear_link(chat, &row, cx);
        self.hear_save(chat, cx);
        self.hear_doing(cx);
        self.hear_marks(chat, cx);
        self.hear_review(cx);
        self.follow(&row);
        // A review stays open beside its chat, and is in sight with it.
        self.show(open && tools.contains(&Tool::Review), cx);
        self.read_kept(chat, cx);
        self.keep(chat, cx);
        if self.link.cut.is_none() {
            self.read_review(chat, &row, open, cx);
        }
        if let Some(round) = &mut self.round {
            let held = self.newest.summary.as_deref();
            if round.settle(chat, held, self.page.sheet.as_ref(), cx) {
                self.drawn += 1;
            }
        }
        if self.page.shown {
            self.hear_files(cx);
            self.turn(chat, cx);
            self.draw(cx);
            self.fetch(chat, cx);
        }
        self.wait(&row);
    }

    fn hear_link(&mut self, chat: &ChatId, row: &Row, cx: &mut Cx<'_>) {
        let came_back = row.online && !self.link.online;
        self.link.online = row.online;
        let Some(again) = self.link.cut.filter(|_| row.online) else {
            return;
        };
        if came_back || again <= cx.now {
            self.link.cut = None;
            self.page.stale = true;
            if let Some(round) = &mut self.round {
                round.back(chat, cx);
            }
        } else {
            cx.wake(again);
        }
    }

    fn hear_doing(&mut self, cx: &mut Cx<'_>) {
        let doing = std::mem::take(&mut self.doing);
        for (doing, mut outcome) in doing {
            let Some(answer) = cx.heard(&mut outcome) else {
                self.doing.push((doing, outcome));
                continue;
            };
            let now = match answer {
                Ok(answer) => answer.review.unwrap_or_default(),
                Err(why) => {
                    self.fell(&why, cx.now);
                    self.trouble = Some((doing, NotDone::of(why)));
                    continue;
                }
            };
            if let Doing::Delete(id) = &doing
                && (self.writing.as_ref()).is_some_and(|writing| writing.id == id.0)
            {
                self.stop_writing(cx);
            }
            self.take(now, true, cx);
            if doing == Doing::StartOver {
                self.over_again();
            }
        }
    }

    fn hear_marks(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        for (path, mut marking) in std::mem::take(&mut self.page.marks) {
            let Some(answer) = cx.heard(&mut marking.outcome) else {
                self.page.marks.insert(path, marking);
                continue;
            };
            self.page.stale = true;
            match answer {
                Ok(answer) => {
                    self.take(answer.review.unwrap_or_default(), true, cx);
                    let Some(sheet) = &mut self.page.sheet else {
                        continue;
                    };
                    // Nor does a page held on older code forget what was
                    // read of it.
                    let summary = Arc::make_mut(&mut sheet.summary);
                    summaries::mark(summary, &path, marking.asked);
                    if marking.read != marking.asked {
                        let snapshot = summary.snapshot.clone();
                        let again = mark(chat, &path, &snapshot, marking.read, cx);
                        self.page.marks.insert(path, again);
                    }
                }
                Err(why) => {
                    self.fell(&why, cx.now);
                    self.trouble = Some((Doing::Mark(path), NotDone::of(why)));
                }
            }
        }
    }

    fn hear_review(&mut self, cx: &mut Cx<'_>) {
        if let Some((look, mut outcome)) = self.page.asking.take() {
            match cx.heard(&mut outcome) {
                None => self.page.asking = Some((look, outcome)),
                Some(answer) => {
                    self.newest.version.clone_from(&look.of);
                    self.looked(look, answer, cx);
                }
            }
        }
        if let Some((version, mut outcome)) = self.newest.reading.take() {
            match cx.heard(&mut outcome) {
                None => self.newest.reading = Some((version, outcome)),
                Some(Ok(answer)) => {
                    self.newest.version = Some(version);
                    self.take(answer.review.unwrap_or_default(), false, cx);
                }
                Some(Err(why)) => {
                    if !self.fell(&why, cx.now) {
                        self.newest.version = Some(version);
                        self.trouble = Some((Doing::Comments, NotDone::of(why)));
                    }
                }
            }
        }
    }

    /// What the agent's row says of its review: that there is another now,
    /// or that the agent's work has moved on.
    fn follow(&mut self, row: &Row) {
        if self.mark == row.mark {
            return;
        }
        let was = std::mem::replace(&mut self.mark, row.mark.clone());
        let Some(sheet) = &self.page.sheet else {
            return;
        };
        let of = |mark: &Option<Mark>| {
            let mark = mark.as_ref();
            mark.is_some_and(|mark| mark.version.0 == sheet.summary.id)
        };
        let over = of(&was) && !of(&row.mark);
        if over && self.writing.is_none() {
            self.over_again();
        } else if over || row.mark.as_ref().is_some_and(|mark| mark.moved) {
            (self.page.behind, self.page.stale) = (true, true);
        }
    }

    fn show(&mut self, on: bool, cx: &mut Cx<'_>) {
        // The review is put on screen only after what asked for it, so a
        // round goes once the review was on screen and is no longer.
        if self.up && !on {
            self.leave_round(cx);
        }
        self.up = on;
        self.map &= on;
        let shown = on && self.round.is_none();
        if shown == self.page.shown {
            return;
        }
        self.page.shown = shown;
        if shown {
            self.page.jump = None;
            if let Some(at) = self.page.at.clone().filter(|_| self.page.sheet.is_some()) {
                self.page.jump(at.row, at.below);
            }
            // The page stays as it is under a comment begun on it.
            if self.page.sheet.is_none() || self.writing.is_none() {
                self.look(false);
            }
            return;
        }
        if let Some((_, outcome)) = self.page.asking.take() {
            cx.let_go(outcome);
        }
        (self.page.look, self.page.next) = (None, None);
        self.page.files.clear();
        if let Some(sheet) = &mut self.page.sheet {
            sheet.stop();
        }
    }

    /// It comes up whole, whatever was searched for the last time.
    fn show_map(&mut self, open: bool) {
        self.map = open && self.page.sheet.is_some();
        self.search.clear();
        self.chosen = None;
    }

    /// Whether the map is over the page.
    pub fn map_over(&self) -> bool {
        self.map
    }

    /// Whether rows are picked, and nothing being written of them.
    pub fn picks(&self) -> bool {
        self.page.picked_rows.is_some() && self.writing.is_none()
    }

    fn leave_round(&mut self, cx: &mut Cx<'_>) {
        if let Some(round) = self.round.take() {
            round.let_go(cx);
        }
    }

    /// Asks for the review: as the person looks at it, or as it has become,
    /// for the page and for the comments that go with the next message.
    fn read_review(&mut self, chat: &ChatId, row: &Row, open: bool, cx: &mut Cx<'_>) {
        let version = row.mark.as_ref().map(|mark| mark.version.clone());
        if let Some(mut owed) = self.page.look.take_if(|_| self.page.shown) {
            if let Some((_, before)) = self.page.asking.take() {
                cx.let_go(before);
            }
            owed.of.clone_from(&version);
            let asked = look(chat, owed.refresh, false, cx);
            self.page.asking = Some((owed, asked));
        }
        let wanted = (self.page.shown && self.page.sheet.is_some()) || (open && row.chip.is_some());
        // An edit of this device's own answers with the review as it left
        // it, usually at the counter the row moves to meanwhile.
        let editing = (self.writing.as_ref()).is_some_and(|writing| writing.saving.is_some())
            || !self.doing.is_empty()
            || !self.page.marks.is_empty();
        let busy = self.newest.reading.is_some() || self.page.asking.is_some() || editing;
        if let Some(version) = version
            && wanted
            && !busy
            && !self.newest.covers(&version)
        {
            self.newest.reading = Some((version, look(chat, false, true, cx)));
        }
    }

    fn hear_files(&mut self, cx: &mut Cx<'_>) {
        let Some(sheet) = &mut self.page.sheet else {
            return;
        };
        let (moved, lost) = sheet.hear(cx);
        self.page.stale |= moved;
        for lost in lost {
            match lost {
                Lost::Files(view, why) if !self.fell(&why, cx.now) => {
                    let code = match &why {
                        Failure::Refused(no) => Some(no.code()),
                        _ => None,
                    };
                    let gone = matches!(code, Some(ErrorCode::NotFound | ErrorCode::DataLoss));
                    let short = match gone && view == ReviewView::SinceLast {
                        true => ReviewNotice::RoundGone,
                        false => ReviewNotice::SnapshotFailed {
                            message: why.to_string(),
                        },
                    };
                    if let Some(sheet) = &mut self.page.sheet {
                        sheet.short = Some((view, short));
                    }
                    self.page.stale = true;
                }
                Lost::Files(..) => {}
                Lost::Lines(path, why) => {
                    self.fell(&why, cx.now);
                    self.trouble = Some((Doing::Lines(path), NotDone::of(why)));
                }
            }
        }
    }

    /// Makes the rows of the page, and goes to where the person is going.
    fn draw(&mut self, cx: &mut Cx<'_>) {
        // Without a comparison there is nothing to draw until one comes.
        self.page.stale &= self.page.sheet.is_some();
        loop {
            if self.page.stale
                && let Some(mut sheet) = self.page.sheet.take()
            {
                let view = sheet.view(self.page.view);
                let choices = self.page.choices(&self.link, view);
                let going = self.page.going.as_ref().map(|going| &going.path);
                let first: Vec<String> =
                    going.into_iter().chain(&self.page.files).cloned().collect();
                self.page.stale = sheet.draw(&choices, &first);
                self.page.sheet = Some(sheet);
                self.drawn += 1;
                self.keep_level();
            }
            if !self.page.arrive() {
                break;
            }
        }
        if self.page.stale {
            cx.wake(cx.now);
        }
    }

    /// What is held by its rows, after they have moved.
    fn keep_level(&mut self) {
        let Some((sheet, view, drawn)) = self.page.drawn() else {
            return;
        };
        if let Some(writing) = &mut self.writing
            && writing.lost
            && self.page.turned
            && !sheet.waits_for(view, &writing.path)
        {
            writing.find_again(drawn);
        }
        let fresh = self.page.opening.as_ref().map(|(path, start, end)| {
            let rows = drawn.rows.file(path).unwrap_or_default().iter();
            let rows = rows.filter(|row| match &row.of {
                ReviewRowOf::Line(line) => {
                    let within = |at| (*start..=*end).contains(&at);
                    line.extra && line.new_line.is_some_and(within)
                }
                _ => false,
            });
            rows.map(|row| row.key.clone()).collect::<Vec<_>>()
        });
        if let Some(picked) = &self.page.picked_rows {
            let rows = drawn.rows.file(&picked.path).unwrap_or_default();
            let there = |key: &str| rows.iter().any(|row| row.key == key);
            if !there(&picked.from) || !there(&picked.to) {
                self.page.picked_rows = None;
            }
        }
        if let Some(fresh) = fresh.filter(|fresh| !fresh.is_empty()) {
            self.page.opening = None;
            self.page.freshen(fresh);
        }
    }

    /// Reads on what the page lacks, what is looked at first.
    fn fetch(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let view = self.page.drawn().map(|(_, view, _)| view);
        let Some((view, sheet)) = view.zip(self.page.sheet.as_mut()) else {
            return;
        };
        if self.link.cut.is_some() || self.page.next.is_some() {
            return sheet.stop();
        }
        let going = self.page.going.as_ref().map(|going| &going.path);
        let first: Vec<String> = going.into_iter().chain(&self.page.files).cloned().collect();
        sheet.fetch(chat, view, &first, cx);
    }

    /// The comments that go with the next message: every one not sent, as
    /// the device has them.
    fn wait(&mut self, row: &Row) {
        let of = (row.mark.clone(), row.chip.clone(), self.newest.taken);
        if self.waiting_of == of {
            return;
        }
        self.waiting_of = of;
        let version = row.mark.as_ref().map(|mark| &mark.version);
        let level = version.is_some_and(|version| self.newest.covers(version));
        let newest = self.newest.summary.as_ref().filter(|_| level);
        let attachment = newest.and_then(|now| {
            let drafts = now.comments.iter();
            let drafts = drafts.filter(|comment| comment.round.is_none());
            let drafts: Vec<_> = drafts.cloned().collect();
            (!drafts.is_empty()).then(|| ui_format::sent_review::attachment(now, &drafts))
        });
        self.waiting = row.chip.clone().map(|chip| Comments { chip, attachment });
    }

    /// The comments that go with the next message.
    pub fn comments(&self) -> Option<Comments> {
        self.waiting.clone()
    }

    // --- leaving ------------------------------------------------------------

    /// The person closed the page, rather than left it behind something
    /// else: it opens the next time as it does the first. A comment half
    /// written stays, and the page where it was with it.
    pub fn close(&mut self) {
        let page = &mut self.page;
        (page.view, page.picked) = (None, None);
        page.folds.clear();
        page.opened.clear();
        page.picked_rows = None;
        self.search.clear();
        if let Some(sheet) = &mut page.sheet {
            sheet.fold_lines();
        }
        if self.writing.is_none() {
            page.at = None;
        }
    }

    /// Whether a comment is being written, in its field.
    pub fn writes(&self) -> bool {
        self.writing.is_some()
    }

    /// Whether the person has begun a comment, or changed one, that its
    /// device does not have.
    pub fn half_written(&self) -> bool {
        self.writing.as_ref().is_some_and(|writing| {
            writing.saving.is_some() || self.words.words().text.trim() != writing.begun
        })
    }

    /// Whether letting the chat go would lose something.
    pub fn holds(&self) -> bool {
        self.half_written() || !self.doing.is_empty() || !self.page.marks.is_empty()
    }

    /// Nobody is left to hear what becomes of what was asked.
    pub fn let_go(&mut self, cx: &mut Cx<'_>) {
        self.leave_round(cx);
        let save = self.writing.as_mut();
        if let Some((_, outcome)) = save.and_then(|writing| writing.saving.take()) {
            cx.let_go(outcome);
        }
        for (_, outcome) in self.doing.drain(..) {
            cx.let_go(outcome);
        }
        for (_, marking) in std::mem::take(&mut self.page.marks) {
            cx.let_go(marking.outcome);
        }
        let looking = self.page.asking.take().map(|(_, outcome)| outcome);
        let reading = self.newest.reading.take().map(|(_, outcome)| outcome);
        for outcome in looking.into_iter().chain(reading) {
            cx.let_go(outcome);
        }
    }
}

/// Whether a row is the first of lines changed together.
fn starts_change(rows: &[(&str, &Arc<ReviewRow>)], at: usize) -> bool {
    let changed = |at: usize| matches!(&rows[at].1.of, ReviewRowOf::Line(line) if line.kind != LineKind::Context);
    // Comments stand among the lines they are on.
    let mut above = (0..at).rev();
    let above = above.find(|at| !matches!(rows[*at].1.of, ReviewRowOf::Comment(_)));
    changed(at) && !above.is_some_and(changed)
}

fn mark(chat: &ChatId, path: &str, snapshot: &str, read: bool, cx: &mut Cx<'_>) -> Marking {
    let mark = ReviewMarkFile {
        path: path.to_owned(),
        snapshot: snapshot.to_owned(),
        read,
    };
    Marking {
        read,
        asked: read,
        outcome: edit(chat, review_edit::Of::Mark(mark), cx),
    }
}

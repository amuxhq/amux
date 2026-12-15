//! One snapshot of an agent's work as its review shows it: what the agent's
//! device said of it, the files and lines read so far, and the rows made of
//! them.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

use ui_view::{
    ReviewContextAsk, ReviewHeader, ReviewNotice, ReviewPageComposer, ReviewPageMeta,
    ReviewPageState, ReviewView, file_head,
};
use wire::{
    ErrorCode, GetReviewFilesRequest, GetReviewFilesResponse, ReviewFileDiff, ReviewFileRequest,
    ReviewLine, ReviewLineRange, ReviewSummary,
};

use super::rows::ReviewRows;
use super::summaries;
use super::view::{ReviewMap, ReviewMapFile};
use crate::kit::{ChatId, Cx, Failure, Listening, Shared};

/// How many files are asked for first. A device compares and reads all the
/// files of a call before it answers any, so the first call is small for the
/// first files to be read soon.
const FIRST_FILES: usize = 16;

/// How many each later call asks for, the most a device answers: a call costs
/// it the same few git processes whatever it asks for.
const BATCH_FILES: usize = 64;

/// How many lines of code, and definitions a change touches, are made into
/// rows at a time. What is left is made in steps of its own, so that nobody
/// waits for all of a large change: a step holds the core, which the screen
/// waits for. A file larger than this is made over several steps and shown
/// once all of it is.
const LINES_A_STEP: usize = 400;

/// One comparison of two commits, with everything its files depend on: the
/// same one always reads the same.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Comparison {
    view: wire::ReviewView,
    from: String,
    snapshot: String,
    /// For what changed since the last round, the commits each of the two
    /// was shown against; else empty.
    base: String,
    from_base: String,
}

impl Comparison {
    fn shown(summary: &ReviewSummary, view: ReviewView) -> Self {
        let since = match view {
            ReviewView::SinceLast => summary.rounds.last(),
            ReviewView::All => None,
        };
        let snapshot = summary.snapshot.clone();
        match since {
            Some(last) => Self {
                view: wire::ReviewView::SinceLast,
                from: last.snapshot.clone(),
                snapshot,
                base: summary.base_commit.clone(),
                from_base: last.base_commit.clone(),
            },
            None => Self {
                view: wire::ReviewView::All,
                from: summary.base_commit.clone(),
                snapshot,
                base: String::new(),
                from_base: String::new(),
            },
        }
    }

    fn request(&self, files: Vec<ReviewFileRequest>) -> GetReviewFilesRequest {
        GetReviewFilesRequest {
            snapshot: self.snapshot.clone(),
            view: self.view as i32,
            from: self.from.clone(),
            base: self.base.clone(),
            from_base: self.from_base.clone(),
            files,
            ..Default::default()
        }
    }
}

/// Asks for every file `round`, a round as a review of its own, changed.
pub(super) fn list(
    chat: &ChatId,
    round: &ReviewSummary,
    cx: &mut Cx<'_>,
) -> Listening<GetReviewFilesResponse> {
    let request = GetReviewFilesRequest {
        list: true,
        ..Comparison::shown(round, ReviewView::All).request(Vec::new())
    };
    cx.agent(chat).listen(request)
}

/// Files on their way.
#[derive(Debug)]
struct Fetching {
    of: Comparison,
    /// Those that have not come, in the order they will.
    coming: VecDeque<String>,
    landed: bool,
    stream: Listening<GetReviewFilesResponse>,
}

/// How the person wants it shown.
#[derive(Clone, Debug)]
pub(super) struct Choices<'a> {
    pub view: ReviewView,
    pub folds: &'a BTreeMap<String, bool>,
    pub opened: &'a [Vec<u8>],
    /// Files being marked read, or unread, and not yet so at the device.
    pub marks: Vec<(&'a str, bool)>,
    pub notices: Vec<ReviewNotice>,
}

/// One view of it, as far as it has been made into rows.
#[derive(Debug, Default)]
pub(super) struct Drawn {
    composer: ReviewPageComposer,
    of: Option<Comparison>,
    /// The files the rows are made of.
    given: BTreeMap<String, Arc<ReviewFileDiff>>,
    pub meta: ReviewPageMeta,
    pub rows: ReviewRows,
    pub map: ReviewMap,
}

#[derive(Debug)]
pub(super) struct Sheet {
    pub summary: Arc<ReviewSummary>,
    bodies: HashMap<Comparison, BTreeMap<String, Arc<ReviewFileDiff>>>,
    fetching: Option<Fetching>,
    /// Lines asked for out of the breaks, those that came, and those on
    /// their way.
    asked: Vec<ReviewContextAsk>,
    context: Vec<(ReviewContextAsk, Vec<ReviewLine>)>,
    lines: Vec<(ReviewContextAsk, Listening<GetReviewFilesResponse>)>,
    /// Why the rest of one view cannot be read.
    pub short: Option<(ReviewView, ReviewNotice)>,
    all: Drawn,
    since: Drawn,
}

/// Why something of a sheet did not come.
#[derive(Debug)]
pub(super) enum Lost {
    Files(ReviewView, Failure),
    Lines(String, Failure),
}

impl Sheet {
    pub fn new(summary: Arc<ReviewSummary>) -> Self {
        Self {
            summary,
            bodies: HashMap::new(),
            fetching: None,
            asked: Vec::new(),
            context: Vec::new(),
            lines: Vec::new(),
            short: None,
            all: Drawn::default(),
            since: Drawn::default(),
        }
    }

    /// The view the person last picked, or the one a look starts on: what
    /// changed since the last round, once there is one.
    pub fn view(&self, picked: Option<ReviewView>) -> ReviewView {
        match picked {
            _ if self.summary.rounds.is_empty() => ReviewView::All,
            Some(view) => view,
            None => ReviewView::SinceLast,
        }
    }

    pub fn drawn(&self, view: ReviewView) -> &Drawn {
        match view {
            ReviewView::All => &self.all,
            ReviewView::SinceLast => &self.since,
        }
    }

    fn body(&self, of: &Comparison, path: &str) -> Option<&Arc<ReviewFileDiff>> {
        self.bodies.get(of)?.get(path)
    }

    /// The files read so far, for a search of the change.
    pub fn read(&self, view: ReviewView) -> impl Iterator<Item = &ReviewFileDiff> {
        let of = Comparison::shown(&self.summary, view);
        let held = self.bodies.get(&of).into_iter().flatten();
        held.map(|(_, file)| &**file)
    }

    /// Whether a file of the view has yet to be made into rows.
    pub fn waits_for(&self, view: ReviewView, path: &str) -> bool {
        let drawn = self.drawn(view);
        !self.falls_short(view) && drawn.meta.to_fetch.iter().any(|file| file == path)
    }

    fn falls_short(&self, view: ReviewView) -> bool {
        self.short.as_ref().is_some_and(|(of, _)| *of == view)
    }

    /// The files of each view read so far that `later`, another snapshot of
    /// the same review, lists too.
    pub fn read_of(&self, later: &ReviewSummary) -> Vec<(ReviewView, Vec<String>)> {
        let lists = [
            (ReviewView::All, &later.files),
            (ReviewView::SinceLast, &later.since_last),
        ];
        let read = lists.into_iter().map(|(view, listed)| {
            let of = Comparison::shown(&self.summary, view);
            let listed = listed.iter().map(|file| &file.path);
            let read = listed.filter(|path| self.body(&of, path).is_some());
            (view, read.cloned().collect::<Vec<_>>())
        });
        read.filter(|(_, paths)| !paths.is_empty()).collect()
    }

    /// Takes what `other` read, when it is of the same two commits.
    pub fn borrow(&mut self, other: &Sheet) {
        let of = Comparison::shown(&self.summary, ReviewView::All);
        if of == Comparison::shown(&other.summary, ReviewView::All) {
            let files = other.summary.files.clone();
            Arc::make_mut(&mut self.summary).files = files;
            let held = other.bodies.get(&of).cloned().unwrap_or_default();
            self.bodies.insert(of, held);
        }
    }

    // --- reading ------------------------------------------------------------

    /// Takes what came, and says what did not.
    pub fn hear(&mut self, cx: &mut Cx<'_>) -> (bool, Vec<Lost>) {
        let (mut moved, mut lost) = (false, Vec::new());
        if let Some(mut fetching) = self.fetching.take() {
            let held = self.bodies.entry(fetching.of.clone()).or_default();
            while let Some(answer) = cx.next(&mut fetching.stream) {
                for file in answer.files {
                    fetching.coming.retain(|path| *path != file.path);
                    held.insert(file.path.clone(), Arc::new(file));
                    (moved, fetching.landed) = (true, true);
                }
            }
            match cx.ended(&fetching.stream) {
                None => self.fetching = Some(fetching),
                Some(None) if fetching.landed => {}
                Some(why) => {
                    let view = match fetching.of.view {
                        wire::ReviewView::SinceLast => ReviewView::SinceLast,
                        _ => ReviewView::All,
                    };
                    lost.push(Lost::Files(view, why.unwrap_or_else(nothing_came)));
                }
            }
        }
        let mut waiting = Vec::new();
        for (ask, mut stream) in std::mem::take(&mut self.lines) {
            if let Some(answer) = cx.next(&mut stream) {
                let files = answer.files.into_iter();
                let lines = files.flat_map(|file| file.context).collect();
                self.context.push((ask, lines));
                moved = true;
            } else if let Some(why) = cx.ended(&stream) {
                self.asked.retain(|asked| *asked != ask);
                lost.push(Lost::Lines(ask.path, why.unwrap_or_else(nothing_came)));
                moved = true;
            } else {
                waiting.push((ask, stream));
            }
        }
        self.lines = waiting;
        (moved, lost)
    }

    /// Reads on what `view` still lacks, `first` before the rest.
    pub fn fetch(&mut self, chat: &ChatId, view: ReviewView, first: &[String], cx: &mut Cx<'_>) {
        let of = Comparison::shown(&self.summary, view);
        let lacks = &self.drawn(view).meta.to_fetch;
        let lacks = lacks.iter().filter(|path| self.body(&of, path).is_none());
        let lacks: Vec<&String> = lacks.collect();
        let soon = first.iter().filter(|path| lacks.contains(path));
        let rest = lacks.iter().copied().filter(|path| !first.contains(path));
        let wanted: Vec<String> = soon.chain(rest).cloned().collect();
        match self.falls_short(view) {
            true => self.fetching = None,
            false => self.fetch_files(chat, of, wanted, cx),
        }
    }

    /// Reads these files of a view, whether or not it needs them yet. Says
    /// whether all of them are here.
    pub fn fetch_these(
        &mut self,
        chat: &ChatId,
        view: ReviewView,
        paths: &[String],
        cx: &mut Cx<'_>,
    ) -> bool {
        let of = Comparison::shown(&self.summary, view);
        let lacks = paths.iter().filter(|path| self.body(&of, path).is_none());
        let wanted: Vec<String> = lacks.cloned().collect();
        let here = wanted.is_empty();
        if !here {
            self.fetch_files(chat, of, wanted, cx);
        }
        here
    }

    fn fetch_files(
        &mut self,
        chat: &ChatId,
        of: Comparison,
        mut wanted: Vec<String>,
        cx: &mut Cx<'_>,
    ) {
        let Some(soonest) = wanted.first() else {
            self.fetching = None;
            return;
        };
        // What is on its way stays so, unless it is of something else or
        // leaves out what is wanted soonest.
        let coming = self.fetching.as_ref();
        if coming.is_some_and(|coming| coming.of == of && coming.coming.contains(soonest)) {
            return;
        }
        let batch = match self.bodies.get(&of) {
            None => FIRST_FILES,
            Some(_) => BATCH_FILES,
        };
        wanted.truncate(batch);
        let files = wanted.iter().map(|path| ReviewFileRequest {
            path: path.clone(),
            ..Default::default()
        });
        let request = of.request(files.collect());
        self.fetching = Some(Fetching {
            of,
            coming: wanted.into(),
            landed: false,
            stream: cx.agent(chat).listen(request),
        });
    }

    /// Nothing more of it is read until it is asked for again.
    pub fn stop(&mut self) {
        self.fetching = None;
    }

    /// Opens hidden lines of a file that is read.
    pub fn open_lines(
        &mut self,
        chat: &ChatId,
        view: ReviewView,
        path: &str,
        (start, end): (u32, u32),
        cx: &mut Cx<'_>,
    ) {
        let of = Comparison::shown(&self.summary, view);
        let Some(body) = self.body(&of, path) else {
            return;
        };
        let (start, end) = ui_view::lines_to_show(body, &self.asked, start, end);
        let ask = ReviewContextAsk {
            path: path.to_owned(),
            commit: of.snapshot.clone(),
            start,
            end,
        };
        if self.asked.contains(&ask) {
            return;
        }
        self.asked.push(ask.clone());
        if self.context.iter().any(|(held, _)| *held == ask) {
            return;
        }
        let file = ReviewFileRequest {
            path: path.to_owned(),
            context: vec![ReviewLineRange { start, end }],
        };
        let stream = cx.agent(chat).listen(of.request(vec![file]));
        self.lines.push((ask, stream));
    }

    pub fn only_changes(&mut self, path: &str) {
        self.asked.retain(|ask| ask.path != path);
        self.lines.retain(|(ask, _)| ask.path != path);
    }

    /// The same, of every file.
    pub fn fold_lines(&mut self) {
        self.asked.clear();
        self.lines.clear();
    }

    // --- rows ---------------------------------------------------------------

    /// Brings the rows of one view level with everything they are made of,
    /// the files in `first` before the rest. Says whether there are files
    /// left to make rows of, for a later step.
    pub fn draw(&mut self, choices: &Choices<'_>, first: &[String]) -> bool {
        let of = Comparison::shown(&self.summary, choices.view);
        let mut drawn = match choices.view {
            ReviewView::All => std::mem::take(&mut self.all),
            ReviewView::SinceLast => std::mem::take(&mut self.since),
        };
        if drawn.of.as_ref() != Some(&of) {
            drawn.given.clear();
            drawn.of = Some(of.clone());
        }
        let mut room = LINES_A_STEP;
        let mut composed = false;
        let more = loop {
            let wanted = first.iter().chain(&drawn.meta.to_fetch);
            let ready = wanted.filter(|path| !drawn.given.contains_key(*path));
            let ready = ready.filter_map(|path| self.body(&of, path));
            let ready: Vec<Arc<ReviewFileDiff>> = ready.cloned().collect();
            let (some, full) = (!ready.is_empty(), room == 0);
            if composed && (!some || full) {
                break some;
            }
            for file in ready {
                if room == 0 {
                    break;
                }
                let size = size(&file);
                if size > room {
                    let (summary, context, asked) = (&self.summary, &self.context, &self.asked);
                    let snapshot = &summary.snapshot;
                    let composer = &mut drawn.composer;
                    match composer.prepare(&file, snapshot, context, asked, room) {
                        Some(left) => room = left,
                        None => {
                            room = 0;
                            break;
                        }
                    }
                } else {
                    room -= size;
                }
                drawn.given.insert(file.path.clone(), file);
            }
            drawn.meta = self.compose(&mut drawn.composer, &drawn.given, choices);
            composed = true;
        };
        if drawn.rows.level(&drawn.composer) {
            drawn.map = map(&drawn.rows);
        }
        match choices.view {
            ReviewView::All => self.all = drawn,
            ReviewView::SinceLast => self.since = drawn,
        }
        more
    }

    /// One view of it made from nothing, as [`draw`](Self::draw) left it.
    pub fn anew(&self, choices: &Choices<'_>) -> Drawn {
        let given = self.drawn(choices.view).given.clone();
        let mut drawn = Drawn::default();
        drawn.meta = self.compose(&mut drawn.composer, &given, choices);
        drawn.rows.level(&drawn.composer);
        drawn.map = map(&drawn.rows);
        drawn
    }

    fn compose(
        &self,
        composer: &mut ReviewPageComposer,
        given: &BTreeMap<String, Arc<ReviewFileDiff>>,
        choices: &Choices<'_>,
    ) -> ReviewPageMeta {
        let mut summary = Cow::Borrowed(&*self.summary);
        for (path, read) in &choices.marks {
            summaries::mark(summary.to_mut(), path, *read);
        }
        let short = self.short.iter().filter(|(view, _)| *view == choices.view);
        let short = short.map(|(_, notice)| notice);
        let state = ReviewPageState {
            view: Some(choices.view),
            folds: choices.folds.clone(),
            opened_comments: choices.opened.to_vec(),
            asked: self.asked.clone(),
            notices: short.chain(&choices.notices).cloned().collect(),
        };
        let files = |_| given.values().cloned().collect();
        composer.compose(Some(&summary), files, &self.context, &state)
    }
}

impl Drawn {
    pub fn header(&self) -> Option<&ReviewHeader> {
        self.meta.header.as_ref()
    }
}

/// What making a file's rows costs: its lines, and the definitions its
/// change touches.
fn size(file: &ReviewFileDiff) -> usize {
    let lines: usize = file.hunks.iter().map(|hunk| hunk.lines.len()).sum();
    lines + file.outline.len()
}

fn map(rows: &ReviewRows) -> ReviewMap {
    let heads = rows.files().filter_map(|(_, rows)| file_head(rows));
    Shared::new(heads.map(ReviewMapFile::of).collect())
}

fn nothing_came() -> Failure {
    let code = ErrorCode::ResourceExhausted;
    Failure::Refused(wire::Error::new(
        code,
        "the device answered none of the files asked for",
    ))
}

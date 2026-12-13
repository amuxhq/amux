//! The review page open on a chat, as an app draws it: the agent's review
//! read and edited through the shared runtime's [`Review`], composed into
//! the shared view's [`ReviewPage`] with the person's own choices, and
//! following the agent's row so the page changes when the review does.
//!
//! The page is handed over whole whenever it moves, and an anchor's row
//! indices count the rows of the page handed over last, so a selection
//! always names the lines the person saw.

use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use tokio::sync::{Notify, oneshot, watch};
use tokio::task::JoinHandle;
use ui_runtime::review::{Comparison, Followed, Review, ReviewError, RowMark};
use ui_view::{
    ReviewAnchor, ReviewComposed, ReviewContextAsk, ReviewNotice, ReviewPage, ReviewPageComposer,
    ReviewPageState, ReviewView,
};
use wire::{ErrorCode, ReviewEdit, ReviewLineRange, ReviewPutComment, ReviewSummary, review_edit};

use crate::coalesce::WakeFn;
use crate::values::{ReviewChange, ReviewChoice, ReviewOutcome};

/// The agent's row as following the review reads it: only its entries.
pub(crate) type RowFn = Arc<dyn Fn() -> wire::Agent + Send + Sync>;

/// A review page open on a chat.
pub struct ReviewSession {
    review: Arc<Review>,
    held: Mutex<Held>,
    /// Something the page draws from changed since it was last composed.
    moved: AtomicBool,
    /// The agent's row has been followed once, before the first open.
    began: AtomicBool,
    /// Wakes the single per-session fetch worker when paths are queued.
    fetch_notify: Arc<Notify>,
    /// Bumped when [`Self::prioritize_files`] reorders the fetch queue or
    /// [`Self::close`] shuts the session down, cancelling the active stream.
    fetch_preempt: watch::Sender<u64>,
    row: RowFn,
    wake: WakeFn,
    follower: Mutex<Option<JoinHandle<()>>>,
    fetcher: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Default)]
struct Held {
    /// Set by [`ReviewSession::close`] so no new fetches start after close.
    closed: bool,
    /// The person's choices; notices are kept apart, in `notices`.
    choices: ReviewPageState,
    /// What calls that failed taught the page.
    notices: Vec<ReviewNotice>,
    /// Ordered queue of files waiting to be fetched by the single fetch loop.
    fetch_queue: VecDeque<(Comparison, ReviewView, String)>,
    /// Files currently streaming inside the single fetch loop (owned solely by
    /// `fetch_loop`, so preemption never races with bookkeeping).
    in_flight: HashSet<(Comparison, String)>,
    /// Callers awaiting [`ReviewSession::files`] completion or failure.
    fetch_waiters: Vec<oneshot::Sender<ReviewOutcome>>,
    /// Stateful per-file composer that caches composed rows and emits
    /// incremental per-file patches.
    composer: ReviewPageComposer,
}

/// Which call failed, for what the page learns of it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Call {
    Open,
    Files(ReviewView),
    Other,
}

impl ReviewSession {
    /// A page on `review`, following the agent's row: `rows` is marked
    /// whenever it may have changed and `row` reads it. `wake` tells the
    /// chat's host the page moved.
    pub(crate) fn start(
        review: Arc<Review>,
        rows: watch::Receiver<()>,
        row: RowFn,
        wake: WakeFn,
    ) -> Arc<ReviewSession> {
        let changed = review.changed();
        let fetch_notify = Arc::new(Notify::new());
        let (fetch_preempt, _) = watch::channel(0u64);
        let session = Arc::new(ReviewSession {
            review,
            held: Mutex::new(Held::default()),
            moved: AtomicBool::new(true),
            began: AtomicBool::new(false),
            fetch_notify: fetch_notify.clone(),
            fetch_preempt,
            row: row.clone(),
            wake,
            follower: Mutex::new(None),
            fetcher: Mutex::new(None),
        });
        // Read now, so a change to the row from here on is followed however
        // late the follower first runs.
        let followed = RowMark::of(&row());
        let follower = tokio::spawn(follow(
            Arc::downgrade(&session),
            changed,
            rows,
            row,
            followed,
        ));
        *session
            .follower
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(follower);
        let fetcher = tokio::spawn(fetch_loop(Arc::downgrade(&session), fetch_notify));
        *session
            .fetcher
            .lock()
            .unwrap_or_else(|poison| poison.into_inner()) = Some(fetcher);
        session
    }

    /// Stops following and cancels any in-flight file stream immediately.
    pub(crate) fn close(&self) {
        let waiters = {
            let mut held = self.held();
            held.closed = true;
            held.fetch_queue.clear();
            held.in_flight.clear();
            std::mem::take(&mut held.fetch_waiters)
        };
        let next = self.fetch_preempt.borrow().wrapping_add(1);
        let _ = self.fetch_preempt.send(next);
        self.fetch_notify.notify_one();
        for tx in waiters {
            let _ = tx.send(ReviewOutcome::Done);
        }
        if let Some(fetcher) = self
            .fetcher
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take()
        {
            fetcher.abort();
        }
        if let Some(follower) = self
            .follower
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take()
        {
            follower.abort();
        }
    }

    /// The review the page reads, which a send takes its drafts from.
    pub fn review(&self) -> &Arc<Review> {
        &self.review
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn mark(&self) {
        self.moved.store(true, Ordering::SeqCst);
        (self.wake)();
    }

    /// Opens the review at the agent's host: begun on a first look, on a
    /// new snapshot when the tree changed and no drafts wait. `base_branch`
    /// picks the base anew; `refresh` takes a snapshot even with drafts,
    /// moving them onto it.
    pub async fn open(&self, base_branch: Option<String>, refresh: bool) -> ReviewOutcome {
        // The row the page opens from is where following starts, so the
        // open's own answer is not read again.
        if !self.began.swap(true, Ordering::SeqCst) {
            let answer = self.review.follow(&(self.row)()).await;
            self.followed(answer);
        }
        let answer = self.review.open(base_branch, refresh).await.map(drop);
        self.answered(Call::Open, answer)
    }

    /// Composes only the current header and pending `to_fetch` paths without
    /// cloning all composed rows.
    fn meta(&self) -> (Option<ui_view::ReviewHeader>, Vec<String>) {
        self.with_inputs(|composer, summary, files, context, state| {
            composer.meta(summary, files, context, state)
        })
    }

    /// Fetches the bodies of `paths` for the view the page shows, or with
    /// none given every file the page still needs; those already on their
    /// way are not asked for again. The page moves as each batch lands.
    pub async fn files(&self, paths: Vec<String>) -> ReviewOutcome {
        let (header, to_fetch) = self.meta();
        let Some(header) = header else {
            return ReviewOutcome::Done;
        };
        let comparison = Comparison::of_page(&header);
        let view = header.view;
        let paths = if paths.is_empty() { to_fetch } else { paths };
        let rx = {
            let mut held = self.held();
            if held.closed {
                return ReviewOutcome::Done;
            }
            let mut added = false;
            for path in paths {
                let key = (comparison.clone(), path.clone());
                if held.in_flight.contains(&key)
                    || held
                        .fetch_queue
                        .iter()
                        .any(|(c, _, p)| *c == comparison && *p == path)
                {
                    continue;
                }
                held.fetch_queue.push_back((comparison.clone(), view, path));
                added = true;
            }
            if !added {
                return ReviewOutcome::Done;
            }
            let (tx, rx) = oneshot::channel();
            held.fetch_waiters.push(tx);
            rx
        };
        self.fetch_notify.notify_one();
        rx.await.unwrap_or(ReviewOutcome::Done)
    }

    /// Reorders the session's fetch queue so `paths` stream first, cancelling
    /// any active stream on the host immediately without dropping error
    /// reporting or racing on in-flight bookkeeping.
    pub fn prioritize_files(self: &Arc<Self>, paths: Vec<String>) {
        if paths.is_empty() {
            return;
        }
        let (header, to_fetch) = self.meta();
        let Some(header) = header else {
            return;
        };
        let comparison = Comparison::of_page(&header);
        let view = header.view;
        let wanted: HashSet<String> = to_fetch.into_iter().collect();
        {
            let mut held = self.held();
            if held.closed {
                return;
            }
            let mut reordered: VecDeque<(Comparison, ReviewView, String)> = VecDeque::new();
            let mut seen: HashSet<(Comparison, String)> = HashSet::new();
            for path in paths {
                if !wanted.contains(&path) {
                    continue;
                }
                let key = (comparison.clone(), path.clone());
                if seen.insert(key) {
                    reordered.push_back((comparison.clone(), view, path));
                }
            }
            if reordered.is_empty() {
                return;
            }
            // Keep any previously queued or in-flight paths behind the new
            // priority front so background streaming completes smoothly.
            for (comp, path) in held.in_flight.iter() {
                if *comp == comparison && !wanted.contains(path) {
                    continue;
                }
                let key = (comp.clone(), path.clone());
                if seen.insert(key) {
                    reordered.push_back((comp.clone(), view, path.clone()));
                }
            }
            for (comp, item_view, path) in held.fetch_queue.drain(..) {
                if comp == comparison && !wanted.contains(&path) {
                    continue;
                }
                let key = (comp.clone(), path.clone());
                if seen.insert(key) {
                    reordered.push_back((comp, item_view, path));
                }
            }
            held.fetch_queue = reordered;
        }
        let next = self.fetch_preempt.borrow().wrapping_add(1);
        let _ = self.fetch_preempt.send(next);
        self.fetch_notify.notify_one();
    }

    /// Shows the lines of `path` from `start` to `end`, as one of its breaks
    /// offers; the break says it is loading until they arrive.
    pub async fn lines(&self, path: &str, start: u32, end: u32) -> ReviewOutcome {
        let Some(comparison) = self.meta().0.as_ref().map(Comparison::of_page) else {
            return ReviewOutcome::Failed("the review has not been opened".into());
        };
        let Some(diff) = self.review.file_held(&comparison, path) else {
            return ReviewOutcome::Failed(format!("{path} has not been read"));
        };
        let ask = {
            let mut held = self.held();
            let asked = &mut held.choices.asked;
            // What was asked of an older snapshot is of no more use.
            asked.retain(|ask| ask.commit == comparison.snapshot);
            let (start, end) = ui_view::lines_to_show(&diff, asked, start, end);
            let ask = ReviewContextAsk {
                path: path.to_owned(),
                commit: comparison.snapshot.clone(),
                start,
                end,
            };
            if !asked.contains(&ask) {
                asked.push(ask.clone());
            }
            ask
        };
        self.mark();
        let lines = ReviewLineRange {
            start: ask.start,
            end: ask.end,
        };
        let answer = self.review.context(&comparison, path, lines).await;
        if answer.is_err() {
            self.held().choices.asked.retain(|asked| *asked != ask);
        }
        self.answered(Call::Other, answer.map(drop))
    }

    /// Makes `changes` at the agent's host, all of them or none; a read mark
    /// goes on its own.
    pub async fn edit(&self, changes: Vec<ReviewChange>) -> ReviewOutcome {
        let (marks, changes): (Vec<_>, Vec<_>) = changes
            .into_iter()
            .partition(|change| matches!(change, ReviewChange::Read { .. }));
        for mark in marks {
            let ReviewChange::Read { path, read } = mark else {
                continue;
            };
            // The file folds or opens with its mark, whatever it did before.
            self.held().choices.folds.remove(&path);
            let answer = self.review.mark(&path, read).await;
            let outcome = self.answered(Call::Other, answer);
            if outcome != ReviewOutcome::Done {
                return outcome;
            }
        }
        if changes.is_empty() {
            return ReviewOutcome::Done;
        }
        let edits = match edits(&self.review, changes) {
            Ok(edits) => edits,
            Err(failed) => return failed,
        };
        let answer = self.review.edit(edits).await.map(drop);
        self.answered(Call::Other, answer)
    }

    /// Takes a choice the person made on the page.
    pub fn choose(&self, choice: ReviewChoice) {
        {
            let mut held = self.held();
            match choice {
                ReviewChoice::View(view) => held.choices.view = Some(view),
                ReviewChoice::Fold { path, folded } => {
                    held.choices.folds.insert(path, folded);
                }
                ReviewChoice::OnlyChanges(path) => {
                    held.choices.asked.retain(|ask| ask.path != path);
                }
                ReviewChoice::ToggleComment(id) => held.choices.toggle_comment(&id),
            }
        }
        self.mark();
    }

    /// Runs `f` with the current summary, fetched file lookup, context lines,
    /// and page state, reusing the per-file composer inside `Held`.
    fn with_inputs<R>(
        &self,
        f: impl FnOnce(
            &mut ReviewPageComposer,
            Option<&ReviewSummary>,
            &dyn Fn(ReviewView) -> Vec<Arc<wire::ReviewFileDiff>>,
            &[(ReviewContextAsk, Vec<wire::ReviewLine>)],
            &ReviewPageState,
        ) -> R,
    ) -> R {
        let summary = self.review.summary();
        let mut state = {
            let held = self.held();
            let mut state = held.choices.clone();
            state.notices = held.notices.clone();
            state
        };
        if self.review.not_a_repository() {
            state.notices.push(ReviewNotice::NotARepository);
        }
        let files = |view| {
            summary
                .as_deref()
                .and_then(|summary| Comparison::shown(summary, wire_view(view)))
                .map(|comparison| self.review.fetched(&comparison).into_values().collect())
                .unwrap_or_default()
        };
        let context: Vec<_> = state
            .asked
            .iter()
            .filter_map(|ask| {
                let lines = ReviewLineRange {
                    start: ask.start,
                    end: ask.end,
                };
                let held = self.review.context_held(&ask.commit, &ask.path, lines)?;
                Some((ask.clone(), held.to_vec()))
            })
            .collect();
        let mut held = self.held();
        f(
            &mut held.composer,
            summary.as_deref(),
            &files,
            &context,
            &state,
        )
    }

    /// The page as it stands, composed from what was fetched.
    pub fn page(&self) -> ReviewPage {
        self.with_inputs(|composer, summary, files, context, state| {
            composer.snapshot(summary, files, context, state)
        })
    }

    /// The page update to hand over: whole on open or view/snapshot/file-list
    /// change, or an incremental per-file [`ui_view::ReviewPagePatch`] when
    /// only a subset of files changed.
    pub fn hand_over(&self, whole: bool) -> ReviewComposed {
        if !self.moved.swap(false, Ordering::SeqCst) && !whole {
            return ReviewComposed::Unchanged;
        }
        self.with_inputs(|composer, summary, files, context, state| {
            composer.hand_over(summary, files, context, state, whole)
        })
    }

    /// The page as it stands, handed over from now.
    pub fn read(&self) -> ReviewPage {
        self.moved.store(false, Ordering::SeqCst);
        self.with_inputs(|composer, summary, files, context, state| {
            composer.read(summary, files, context, state)
        })
    }

    /// What searching the page handed over last for `words` finds.
    pub fn find(&self, words: &str) -> ui_view::ReviewFound {
        let comparison = (self.held().composer.header()).map(Comparison::of_page);
        let files = comparison.map(|comparison| self.review.fetched(&comparison));
        let files = files.unwrap_or_default();
        let held = self.held();
        held.composer
            .find(words, files.values().map(|file| &**file))
    }

    /// The lines a selection of the handed page's rows, from one index to
    /// another in either order, would be commented on; none for a
    /// selection with no line, or across files.
    pub fn anchor(&self, from: usize, to: usize) -> Option<ReviewAnchor> {
        let held = self.held();
        held.composer.anchor(from, to)
    }

    /// What a call's answer teaches the page, and what it came to. The
    /// page is marked moved before the call is answered, so the delta that
    /// carries what it moved comes before its answer.
    fn answered(&self, call: Call, answer: Result<(), ReviewError>) -> ReviewOutcome {
        let outcome = outcome(&answer);
        {
            let mut held = self.held();
            let notices = &mut held.notices;
            match &answer {
                Ok(()) => {
                    notices.retain(|notice| *notice != ReviewNotice::Unreachable);
                    if matches!(call, Call::Open | Call::Files(_)) {
                        notices.retain(|notice| {
                            !matches!(
                                notice,
                                ReviewNotice::SnapshotFailed { .. } | ReviewNotice::RoundGone
                            )
                        });
                    }
                }
                Err(ReviewError::Rpc(error)) => {
                    let notice = if error.not_sent().is_some() || error.uncertain() {
                        Some(ReviewNotice::Unreachable)
                    } else if call == Call::Open {
                        notices.retain(|notice| {
                            !matches!(notice, ReviewNotice::SnapshotFailed { .. })
                        });
                        Some(ReviewNotice::SnapshotFailed {
                            message: error.to_string(),
                        })
                    } else if call == Call::Files(ReviewView::SinceLast)
                        && matches!(
                            error.code(),
                            Some(ErrorCode::NotFound | ErrorCode::DataLoss)
                        )
                    {
                        Some(ReviewNotice::RoundGone)
                    } else {
                        None
                    };
                    if let Some(notice) = notice
                        && !notices.contains(&notice)
                    {
                        notices.push(notice);
                    }
                }
                Err(_) => {}
            }
        }
        self.mark();
        outcome
    }

    /// What following the row came to.
    fn followed(&self, answer: Result<Followed, ReviewError>) {
        match answer {
            Ok(Followed::Reread) => {
                self.answered(Call::Other, Ok(()));
            }
            Ok(_) => {}
            Err(error) => {
                self.answered(Call::Other, Err(error));
            }
        }
    }
}

impl Drop for ReviewSession {
    fn drop(&mut self) {
        if let Some(fetcher) = self
            .fetcher
            .get_mut()
            .unwrap_or_else(|poison| poison.into_inner())
            .take()
        {
            fetcher.abort();
        }
        if let Some(follower) = self
            .follower
            .get_mut()
            .unwrap_or_else(|poison| poison.into_inner())
            .take()
        {
            follower.abort();
        }
    }
}

/// Single-owner fetch worker for one [`ReviewSession`]. Pulls ordered batches
/// from `held.fetch_queue`, restarts immediately when [`ReviewSession::prioritize_files`]
/// bumps `fetch_preempt`, and delivers completion or errors to any awaiting
/// `files()` callers (or records a notice when no caller is awaiting).
async fn fetch_loop(session: Weak<ReviewSession>, fetch_notify: Arc<Notify>) {
    loop {
        let notified = fetch_notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();

        let next = {
            let Some(session) = session.upgrade() else {
                return;
            };
            let mut held = session.held();
            if held.closed {
                return;
            }
            if let Some((comp, view, first_path)) = held.fetch_queue.pop_front() {
                let mut batch = vec![first_path];
                while let Some((c, _, _)) = held.fetch_queue.front() {
                    if *c != comp {
                        break;
                    }
                    if let Some((_, _, p)) = held.fetch_queue.pop_front() {
                        batch.push(p);
                    }
                }
                held.in_flight.clear();
                for path in &batch {
                    held.in_flight.insert((comp.clone(), path.clone()));
                }
                let preempt = session.fetch_preempt.subscribe();
                Some((session.clone(), comp, view, batch, preempt))
            } else {
                let waiters = std::mem::take(&mut held.fetch_waiters);
                drop(held);
                for tx in waiters {
                    let _ = tx.send(ReviewOutcome::Done);
                }
                None
            }
        };

        let Some((session, comparison, view, batch, mut preempt)) = next else {
            // Release strong Arc before sleeping so dropping the session stops
            // the worker cleanly.
            notified.await;
            continue;
        };

        let result = tokio::select! {
            biased;
            _ = preempt.changed() => None,
            res = session.review.files(&comparison, &batch) => Some(res.map(drop)),
        };

        let Some(answer) = result else {
            let waiters = {
                let mut held = session.held();
                held.in_flight.clear();
                if held.closed {
                    std::mem::take(&mut held.fetch_waiters)
                } else {
                    Vec::new()
                }
            };
            if !waiters.is_empty() {
                for tx in waiters {
                    let _ = tx.send(ReviewOutcome::Done);
                }
                return;
            }
            if session.held().closed {
                return;
            }
            continue;
        };

        let outcome = session.answered(Call::Files(view), answer);
        let is_err = !matches!(outcome, ReviewOutcome::Done);
        let waiters = {
            let mut held = session.held();
            held.in_flight.clear();
            if is_err {
                held.fetch_queue.retain(|(c, _, _)| *c != comparison);
            }
            if is_err || held.fetch_queue.is_empty() {
                std::mem::take(&mut held.fetch_waiters)
            } else {
                Vec::new()
            }
        };
        if is_err
            && waiters.is_empty()
            && let ReviewOutcome::Failed(message) = &outcome
        {
            let mut held = session.held();
            let notice = ReviewNotice::SnapshotFailed {
                message: message.clone(),
            };
            if !held.notices.contains(&notice) {
                held.notices.push(notice);
            }
            drop(held);
            session.mark();
        }
        for tx in waiters {
            let _ = tx.send(outcome.clone());
        }
    }
}

/// Follows the review and the agent's row for the page until it closes:
/// anything the review fetched or learned moves the page, and a change to
/// the review's entry on the row is followed.
async fn follow(
    session: Weak<ReviewSession>,
    mut changed: watch::Receiver<()>,
    mut rows: watch::Receiver<()>,
    row: RowFn,
    mut followed: Option<RowMark>,
) {
    loop {
        tokio::select! {
            moved = changed.changed() => {
                if moved.is_err() {
                    return;
                }
                let Some(session) = session.upgrade() else {
                    return;
                };
                session.mark();
            }
            moved = rows.changed() => {
                if moved.is_err() {
                    return;
                }
                let agent = row();
                let mark = RowMark::of(&agent);
                if mark == followed {
                    continue;
                }
                followed = mark;
                let Some(session) = session.upgrade() else {
                    return;
                };
                let answer = session.review.follow(&agent).await;
                session.followed(answer);
            }
        }
    }
}

/// `changes` as the review's edits. A new comment's id is made here; a
/// reworded one keeps where it was written, from the summary last read.
fn edits(review: &Review, changes: Vec<ReviewChange>) -> Result<Vec<ReviewEdit>, ReviewOutcome> {
    let summary = review.summary();
    changes
        .into_iter()
        .map(|change| {
            let of = match change {
                ReviewChange::Comment { anchor, text } => review_edit::Of::Put(ReviewPutComment {
                    id: ui_runtime::inputs::input_id(),
                    anchor: Some(anchor.to_wire()),
                    text,
                }),
                ReviewChange::Reword { id, text } => {
                    let written = summary
                        .as_deref()
                        .and_then(|summary| {
                            summary.comments.iter().find(|comment| comment.id == id)
                        })
                        .ok_or_else(|| {
                            ReviewOutcome::Failed("the review has no such comment".into())
                        })?;
                    review_edit::Of::Put(ReviewPutComment {
                        id: id.0,
                        anchor: written.anchor.clone(),
                        text,
                    })
                }
                ReviewChange::Delete(id) => review_edit::Of::Delete(id.0),
                ReviewChange::Read { .. } => {
                    return Err(ReviewOutcome::Failed("no review page is open".into()));
                }
                ReviewChange::DiscardDrafts => review_edit::Of::DiscardDrafts(wire::Empty {}),
                ReviewChange::StartOver => review_edit::Of::StartOver(wire::Empty {}),
            };
            Ok(ReviewEdit { of: Some(of) })
        })
        .collect()
}

/// Makes `changes` on the agent's review with no page open on the chat:
/// the chip's ✕ discarding its drafts.
pub(crate) async fn edit_closed(review: &Review, changes: Vec<ReviewChange>) -> ReviewOutcome {
    match edits(review, changes) {
        Ok(edits) => outcome(&review.edit(edits).await.map(drop)),
        Err(failed) => failed,
    }
}

/// The page of the round of the review `review_id` that the input
/// `input_id` closed, the message holding the sent review: its whole diff,
/// every file open, with the comments it sent, read from the agent's host
/// as any look at it is; with the host out of reach, from what this process
/// loaded of it, and the page says so. With the host out of reach and none
/// of the round loaded, a page with nothing but that to say. None when the
/// input closed no round or the host holds none of it, and the chat shows
/// the text the agent read instead.
pub(crate) async fn round_page(
    review: &Review,
    review_id: &[u8],
    input_id: &[u8],
) -> Option<ReviewPage> {
    let round = match review.round(review_id, input_id).await {
        Ok(round) => round?,
        Err(error) if ui_runtime::review::unreachable(&error) => {
            let state = ReviewPageState {
                notices: vec![ReviewNotice::Unreachable],
                ..ReviewPageState::default()
            };
            return Some(ui_view::review_page(None, &[], &[], &state));
        }
        Err(_) => return None,
    };
    Some(ui_view::review_page(
        Some(&round.summary),
        &round.files,
        &[],
        &round.state,
    ))
}

/// What a call came to, as the app hears it.
fn outcome(answer: &Result<(), ReviewError>) -> ReviewOutcome {
    match answer {
        Ok(()) => ReviewOutcome::Done,
        Err(ReviewError::NotARepository) => ReviewOutcome::Unavailable,
        Err(ReviewError::Rpc(error)) if error.not_sent().is_some() => ReviewOutcome::Unreachable,
        Err(ReviewError::Rpc(error)) if error.uncertain() => ReviewOutcome::NotConfirmed,
        Err(error) => ReviewOutcome::Failed(error.to_string()),
    }
}

fn wire_view(view: ReviewView) -> wire::ReviewView {
    match view {
        ReviewView::All => wire::ReviewView::All,
        ReviewView::SinceLast => wire::ReviewView::SinceLast,
    }
}

/// The text attachment that sends the drafts of `summary`, naming exactly
/// those; none while it holds no drafts.
pub fn sent_review(summary: &ReviewSummary) -> Option<wire::Attachment> {
    let drafts: Vec<_> = summary
        .comments
        .iter()
        .filter(|comment| comment.round.is_none())
        .cloned()
        .collect();
    (!drafts.is_empty()).then(|| ui_view::sent_review::attachment(summary, &drafts))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    use client::RpcError;
    use tonic::{Request, Response, Status};
    use ui_runtime::review::ReviewCache;
    use ui_view::{ReviewBanner, ReviewRowOf};
    use wire::review_service_server::ReviewService;
    use wire::{
        AgentReview, EditReviewRequest, GetReviewFilesRequest, GetReviewFilesResponse,
        OpenReviewRequest, ReviewComment, ReviewFileDiff, ReviewHunk, ReviewLine, ReviewLineKind,
        ReviewPlacement, ReviewRound, review_placement,
    };

    use super::*;

    const SNAPSHOT: &str = "5555555555555555555555555555555555555555";
    const BASE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const PATIENCE: Duration = Duration::from_secs(5);

    /// The agent's host as the review sees it: what it answers, and the
    /// calls it was asked.
    #[derive(Default)]
    struct Host {
        summary: ReviewSummary,
        files: BTreeMap<String, ReviewFileDiff>,
        /// Every call is answered with this while it is set.
        failing: Option<RpcError>,
        opens: usize,
        /// Of `opens`, those that read without changing the review.
        reads: usize,
        gets: Vec<GetReviewFilesRequest>,
        edits: Vec<EditReviewRequest>,
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<Host>>);

    impl Fake {
        fn host(&self) -> MutexGuard<'_, Host> {
            self.0.lock().unwrap()
        }

        fn failing(&self) -> Result<(), Status> {
            match self.host().failing.clone() {
                Some(error) => Err(error.into_status()),
                None => Ok(()),
            }
        }
    }

    #[tonic::async_trait]
    impl ReviewService for Fake {
        async fn get_changes(
            &self,
            _: Request<wire::GetChangesRequest>,
        ) -> Result<Response<wire::GetChangesResponse>, Status> {
            unimplemented!("get_changes")
        }

        async fn open_review(
            &self,
            request: Request<OpenReviewRequest>,
        ) -> Result<Response<wire::OpenReviewResponse>, Status> {
            self.failing()?;
            let mut host = self.host();
            host.opens += 1;
            host.reads += usize::from(request.into_inner().read_only);
            Ok(Response::new(wire::OpenReviewResponse {
                review: Some(host.summary.clone()),
            }))
        }

        type GetReviewFilesStream =
            futures_util::stream::Once<std::future::Ready<Result<GetReviewFilesResponse, Status>>>;

        async fn get_review_files(
            &self,
            request: Request<GetReviewFilesRequest>,
        ) -> Result<Response<Self::GetReviewFilesStream>, Status> {
            self.failing()?;
            let request = request.into_inner();
            let mut host = self.host();
            let files = request
                .files
                .iter()
                .filter_map(|asked| {
                    let mut file = host.files.get(&asked.path)?.clone();
                    file.context = asked
                        .context
                        .iter()
                        .flat_map(|range| range.start..=range.end)
                        .map(|line| ReviewLine {
                            kind: ReviewLineKind::Context as i32,
                            old_line: line,
                            new_line: line,
                            text: format!("read at {line}"),
                            ..ReviewLine::default()
                        })
                        .collect();
                    Some(file)
                })
                .collect();
            // The fake's one comparison lists what its summary does.
            let changed = match request.list {
                true => host.summary.files.clone(),
                false => Vec::new(),
            };
            host.gets.push(request);
            Ok(Response::new(futures_util::stream::once(
                std::future::ready(Ok(GetReviewFilesResponse { files, changed })),
            )))
        }

        async fn edit_review(
            &self,
            request: Request<EditReviewRequest>,
        ) -> Result<Response<wire::EditReviewResponse>, Status> {
            self.failing()?;
            let request = request.into_inner();
            let mut host = self.host();
            for edit in &request.edits {
                match edit.of.clone() {
                    Some(review_edit::Of::Put(put)) => {
                        let lines = put.anchor.as_ref().and_then(|anchor| anchor.lines);
                        let comment = ReviewComment {
                            id: put.id.clone(),
                            anchor: put.anchor,
                            text: put.text,
                            placement: Some(ReviewPlacement {
                                at: lines.map(review_placement::At::Lines),
                                changed_near: false,
                                path: "src/lib.rs".into(),
                            }),
                            ..ReviewComment::default()
                        };
                        let comments = &mut host.summary.comments;
                        match comments.iter_mut().find(|held| held.id == put.id) {
                            Some(held) => *held = comment,
                            None => comments.push(comment),
                        }
                    }
                    Some(review_edit::Of::Delete(id)) => {
                        host.summary.comments.retain(|comment| comment.id != id);
                    }
                    Some(review_edit::Of::DiscardDrafts(_)) => {
                        host.summary
                            .comments
                            .retain(|comment| comment.round.is_some());
                    }
                    Some(review_edit::Of::Mark(mark)) => {
                        let read = &mut host.summary.read_files;
                        read.retain(|path| *path != mark.path);
                        if mark.read {
                            read.push(mark.path);
                        }
                    }
                    Some(review_edit::Of::StartOver(_)) | None => {}
                }
            }
            host.edits.push(request);
            Ok(Response::new(wire::EditReviewResponse {
                review: Some(host.summary.clone()),
            }))
        }
    }

    fn line(kind: ReviewLineKind, old_line: u32, new_line: u32, text: &str) -> ReviewLine {
        ReviewLine {
            kind: kind as i32,
            old_line,
            new_line,
            text: text.into(),
            ..ReviewLine::default()
        }
    }

    /// A review of one changed file, `src/lib.rs`, whose second line was
    /// rewritten, at line 40 of a longer file.
    fn reviewed() -> Fake {
        let fake = Fake::default();
        {
            let mut host = fake.host();
            host.summary = ReviewSummary {
                id: b"review-1".to_vec(),
                base_branch: "main".into(),
                base_commit: BASE.into(),
                snapshot: SNAPSHOT.into(),
                files: vec![wire::ChangedFile {
                    path: "src/lib.rs".into(),
                    added: 1,
                    removed: 1,
                    ..wire::ChangedFile::default()
                }],
                objects: "/agents/a/review/objects".into(),
                root: "/work/repo".into(),
                ..ReviewSummary::default()
            };
            host.files.insert(
                "src/lib.rs".into(),
                ReviewFileDiff {
                    path: "src/lib.rs".into(),
                    hunks: vec![ReviewHunk {
                        old_start: 40,
                        new_start: 40,
                        lines: vec![
                            line(ReviewLineKind::Context, 40, 40, "fn open() {"),
                            line(ReviewLineKind::Removed, 41, 0, "    let a = 1;"),
                            line(ReviewLineKind::Added, 0, 41, "    let a = 2;"),
                            line(ReviewLineKind::Context, 42, 42, "}"),
                        ],
                    }],
                    lines: 90,
                    ..ReviewFileDiff::default()
                },
            );
        }
        fake
    }

    /// The test's end of a page: the agent's row it follows, and the wakes
    /// it gave.
    struct Opened {
        page: Arc<ReviewSession>,
        row: Arc<Mutex<wire::Agent>>,
        rows: watch::Sender<()>,
        wakes: Arc<AtomicUsize>,
    }

    impl Opened {
        /// Puts the review's entry on the agent's row, as its host would.
        fn entry(&self, drafts: u32, counter: u64, moved: bool) {
            let entry = AgentReview {
                drafts,
                counter,
                moved,
                review_id: b"review-1".to_vec(),
            };
            self.row.lock().unwrap().review = Some(entry.clone());
            self.rows.send_replace(());
        }
    }

    /// A page on the review `fake` answers, not yet opened.
    fn page(fake: &Fake) -> Opened {
        let routes = tonic::service::Routes::default()
            .add_service(wire::review_service_server(fake.clone()));
        let client = client::Client::in_memory(routes, client::Surface::Ios);
        let agent = client.agent(&wire::AgentRef {
            host_id: vec![7; 16],
            agent_id: b"agent-1".to_vec(),
        });
        let review = Arc::new(Review::with_cache(agent, ReviewCache::new(1 << 20)));
        let row = Arc::new(Mutex::new(wire::Agent::default()));
        let (rows, watched) = watch::channel(());
        let wakes = Arc::new(AtomicUsize::new(0));
        let page = ReviewSession::start(
            review,
            watched,
            {
                let row = row.clone();
                Arc::new(move || row.lock().unwrap().clone())
            },
            {
                let wakes = wakes.clone();
                Arc::new(move || {
                    wakes.fetch_add(1, Ordering::SeqCst);
                })
            },
        );
        Opened {
            page,
            row,
            rows,
            wakes,
        }
    }

    /// Waits until `check` holds of the page.
    async fn until(page: &ReviewSession, what: &str, check: impl Fn(&ReviewPage) -> bool) {
        tokio::time::timeout(PATIENCE, async {
            while !check(&page.page()) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the page never showed {what}"));
    }

    fn index(page: &ReviewPage, wanted: impl Fn(&ReviewRowOf) -> bool) -> usize {
        page.rows
            .iter()
            .position(|row| wanted(&row.of))
            .expect("the row is on the page")
    }

    fn apply_composed(
        current: &mut Option<ReviewPage>,
        composed: ReviewComposed,
    ) -> Option<ReviewPage> {
        match composed {
            ReviewComposed::Unchanged => None,
            ReviewComposed::Whole(page) => {
                *current = Some(page.clone());
                Some(page)
            }
            ReviewComposed::Patch(patch) => {
                let page = current.as_mut().expect("patch follows a whole page");
                page.header = patch.header;
                page.banners = patch.banners;
                page.empty = patch.empty;
                page.to_fetch = patch.to_fetch;
                page.opening = patch.opening;
                let replacements: std::collections::HashMap<String, Vec<ui_view::ReviewRow>> =
                    patch
                        .files
                        .into_iter()
                        .map(|file| (file.path, file.rows))
                        .collect();
                let mut rebuilt = Vec::with_capacity(page.rows.len());
                let mut i = 0;
                while i < page.rows.len() {
                    if let ReviewRowOf::File(head) = &page.rows[i].of {
                        let path = head.path.clone();
                        let mut end = i + 1;
                        while end < page.rows.len()
                            && !matches!(page.rows[end].of, ReviewRowOf::File(_))
                        {
                            end += 1;
                        }
                        if let Some(rows) = replacements.get(&path) {
                            rebuilt.extend(rows.iter().cloned());
                        } else {
                            rebuilt.extend(page.rows[i..end].iter().cloned());
                        }
                        i = end;
                    } else {
                        rebuilt.push(page.rows[i].clone());
                        i += 1;
                    }
                }
                page.rows = rebuilt;
                Some(page.clone())
            }
        }
    }

    /// Opening draws the page from the summary first and the bodies as they
    /// arrive; a selection of the handed page's rows is the anchor a new
    /// comment is written on, and the comment the host then holds is on
    /// the page.
    #[tokio::test]
    async fn a_page_opens_fetches_its_files_and_comments_on_a_selection() {
        let fake = reviewed();
        let opened = page(&fake);
        let page = &opened.page;
        let mut shown = None;
        assert_eq!(page.open(None, false).await, ReviewOutcome::Done);
        let first =
            apply_composed(&mut shown, page.hand_over(false)).expect("the open moved the page");
        assert_eq!(first.to_fetch, vec!["src/lib.rs".to_owned()]);
        assert!(
            first
                .rows
                .iter()
                .any(|row| matches!(row.of, ReviewRowOf::Loading { .. })),
            "{first:#?}"
        );
        assert!(opened.wakes.load(Ordering::SeqCst) > 0);

        assert_eq!(page.files(Vec::new()).await, ReviewOutcome::Done);
        assert_eq!(fake.host().gets.len(), 1);
        let composed = page.hand_over(false);
        assert!(
            matches!(composed, ReviewComposed::Patch(_)),
            "bodies land as an incremental patch"
        );
        let drawn = apply_composed(&mut shown, composed).expect("the bodies moved the page");
        assert!(drawn.to_fetch.is_empty());
        assert_eq!(
            page.hand_over(false),
            ReviewComposed::Unchanged,
            "nothing moved since"
        );
        // Asking again asks the host for nothing: the bodies are held.
        assert_eq!(
            page.files(vec!["src/lib.rs".into()]).await,
            ReviewOutcome::Done
        );
        assert_eq!(fake.host().gets.len(), 1);

        let added = index(
            &drawn,
            |of| matches!(of, ReviewRowOf::Line(line) if line.new_line == Some(41) && line.old_line.is_none()),
        );
        let closing = index(
            &drawn,
            |of| matches!(of, ReviewRowOf::Line(line) if line.new_line == Some(42)),
        );
        let anchor = page.anchor(closing, added).expect("lines are selected");
        assert_eq!(
            anchor,
            ReviewAnchor {
                commit: SNAPSHOT.into(),
                path: "src/lib.rs".into(),
                start: 41,
                end: 42,
            }
        );
        let removed = index(
            &drawn,
            |of| matches!(of, ReviewRowOf::Line(line) if line.old_line == Some(41) && line.new_line.is_none()),
        );
        assert_eq!(
            page.anchor(removed, removed).map(|anchor| anchor.commit),
            Some(BASE.to_owned()),
            "a removed line is the compared commit's"
        );

        let comment = ReviewChange::Comment {
            anchor: anchor.clone(),
            text: "Keep it at one.".into(),
        };
        assert_eq!(page.edit(vec![comment]).await, ReviewOutcome::Done);
        let edit = fake.host().edits.remove(0);
        let Some(review_edit::Of::Put(put)) = edit.edits[0].of.clone() else {
            panic!("a put: {edit:?}");
        };
        assert_eq!(put.anchor, Some(anchor.to_wire()));
        assert_eq!(put.id.len(), 16, "a new comment's id is made here");
        let composed = page.hand_over(false);
        assert!(
            matches!(composed, ReviewComposed::Patch(_)),
            "a comment edit lands as a patch"
        );
        let commented = apply_composed(&mut shown, composed).expect("the comment moved the page");
        assert!(
            commented.rows.iter().any(|row| matches!(
                &row.of,
                ReviewRowOf::Comment(comment) if comment.text == "Keep it at one."
            )),
            "{commented:#?}"
        );
        assert_eq!(
            commented.header.as_ref().map(|header| header.drafts),
            Some(1)
        );

        // New words keep where the comment was written.
        let reword = ReviewChange::Reword {
            id: put.id.clone().into(),
            text: "Keep it at one, please.".into(),
        };
        assert_eq!(page.edit(vec![reword]).await, ReviewOutcome::Done);
        let edit = fake.host().edits.remove(0);
        let Some(review_edit::Of::Put(again)) = edit.edits[0].of.clone() else {
            panic!("a put: {edit:?}");
        };
        assert_eq!((again.id, again.anchor), (put.id, put.anchor));
        let nobody = ReviewChange::Reword {
            id: b"nobody".to_vec().into(),
            text: "?".into(),
        };
        assert!(matches!(
            page.edit(vec![nobody]).await,
            ReviewOutcome::Failed(_)
        ));
        assert!(fake.host().edits.is_empty(), "nothing asked of the host");
    }

    /// Following the agent's row: a change counter that moved reads the
    /// review again, and a tree that only moved says so without a call.
    #[tokio::test]
    async fn the_page_follows_the_reviews_entry_on_the_agents_row() {
        let fake = reviewed();
        let opened = page(&fake);
        let page = &opened.page;
        opened.entry(0, 1, false);
        page.open(None, false).await;
        assert_eq!(fake.host().opens, 1);

        fake.host().summary.comments.push(ReviewComment {
            id: b"c1".to_vec(),
            anchor: Some(
                ReviewAnchor {
                    commit: SNAPSHOT.into(),
                    path: "src/lib.rs".into(),
                    start: 41,
                    end: 41,
                }
                .to_wire(),
            ),
            text: "from another client".into(),
            ..ReviewComment::default()
        });
        opened.entry(1, 2, false);
        until(page, "the other client's draft", |page| {
            page.header
                .as_ref()
                .is_some_and(|header| header.drafts == 1)
        })
        .await;
        assert_eq!(fake.host().opens, 2);
        assert_eq!(fake.host().reads, 1, "following reads, changing nothing");

        opened.entry(1, 2, true);
        until(page, "the tree moving", |page| {
            page.banners.contains(&ReviewBanner::ChangedSinceYouStarted)
        })
        .await;
        assert_eq!(fake.host().opens, 2, "a moved tree alone asks nothing");
    }

    /// What a failed call teaches the page: a folder that is in no
    /// repository, a host that cannot be reached until it can, and a
    /// snapshot that could not be taken.
    #[tokio::test]
    async fn the_page_says_what_failed_calls_taught_it() {
        let fake = reviewed();
        let opened = page(&fake);
        let page = &opened.page;

        fake.host().failing = Some(RpcError::Refused(wire::Error::new(
            wire::ErrorCode::Internal,
            "a file vanished while the snapshot was taken",
        )));
        assert!(matches!(
            page.open(None, false).await,
            ReviewOutcome::Failed(_)
        ));
        assert_eq!(
            page.page().banners,
            vec![ReviewBanner::SnapshotFailed {
                message: "a file vanished while the snapshot was taken".into()
            }]
        );

        fake.host().failing = None;
        assert_eq!(page.open(None, false).await, ReviewOutcome::Done);
        assert!(page.page().banners.is_empty());

        fake.host().failing = Some(RpcError::Refused(wire::Error::because(
            wire::ErrorReason::HostUnreachable,
            "the desk is away",
        )));
        let discard = vec![ReviewChange::DiscardDrafts];
        assert_eq!(page.edit(discard.clone()).await, ReviewOutcome::Unreachable);
        let away = page.page();
        assert_eq!(away.banners, vec![ReviewBanner::Unreachable]);
        assert!(away.header.is_some(), "what was loaded still reads");

        fake.host().failing = None;
        assert_eq!(page.edit(discard).await, ReviewOutcome::Done);
        assert!(page.page().banners.is_empty());

        // A folder in no repository says so until it is in one.
        fake.host().failing = Some(RpcError::Refused(wire::Error::new(
            wire::ErrorCode::FailedPrecondition,
            "not a git repository",
        )));
        assert_eq!(page.open(None, false).await, ReviewOutcome::Unavailable);
        assert_eq!(page.page().banners, vec![ReviewBanner::NotARepository]);

        fake.host().failing = None;
        assert_eq!(page.open(None, false).await, ReviewOutcome::Done);
        assert!(page.page().banners.is_empty());
    }

    /// Lines a break offers are read from the snapshot shown, drawn where
    /// the break was once they arrive, and put away again on request.
    #[tokio::test]
    async fn the_lines_a_break_offers_are_read_and_drawn_and_put_away() {
        let fake = reviewed();
        let opened = page(&fake);
        let page = &opened.page;
        page.open(None, false).await;
        page.files(Vec::new()).await;
        let drawn = page.read();
        let up = drawn
            .rows
            .iter()
            .find_map(|row| match &row.of {
                ReviewRowOf::Break(offered) => offered.up.clone(),
                _ => None,
            })
            .expect("the break above the change reads on upward");
        assert_eq!((up.start, up.end), (20, 39));
        let lines = page.lines("src/lib.rs", up.start, up.end).await;
        assert_eq!(lines, ReviewOutcome::Done);
        let asked = fake.host().gets.last().cloned().unwrap();
        assert_eq!(asked.snapshot, SNAPSHOT);
        assert_eq!(
            asked.files[0].context,
            [ReviewLineRange { start: 20, end: 39 }]
        );
        let shown = |page: &ReviewPage| {
            let lines = page.rows.iter();
            lines
                .filter(|row| {
                    matches!(
                        &row.of,
                        ReviewRowOf::Line(line) if line.text.starts_with("read at")
                    )
                })
                .count()
        };
        let read = page.page();
        assert_eq!(shown(&read), 20, "{read:#?}");
        page.choose(ReviewChoice::OnlyChanges("src/lib.rs".into()));
        assert_eq!(shown(&page.page()), 0);
    }

    /// A read mark goes to the host, folds its file and counts in the
    /// header; taking it back opens the file again.
    #[tokio::test]
    async fn a_file_marked_read_folds_until_the_mark_is_taken_back() {
        let fake = reviewed();
        let opened = page(&fake);
        let page = &opened.page;
        page.open(None, false).await;
        page.files(Vec::new()).await;
        let head = |page: &ReviewPage| match &page.rows[0].of {
            ReviewRowOf::File(head) => (head.read, head.folded),
            other => panic!("a file first: {other:?}"),
        };
        assert_eq!(head(&page.page()), (false, false));
        for read in [true, false] {
            let mark = ReviewChange::Read {
                path: "src/lib.rs".into(),
                read,
            };
            assert_eq!(page.edit(vec![mark]).await, ReviewOutcome::Done);
            assert_eq!(head(&page.page()), (read, read));
            assert_eq!(fake.host().summary.read_files.len(), usize::from(read));
        }
    }

    /// The person's choices fold a file and switch the view.
    #[tokio::test]
    async fn choices_are_drawn_at_once() {
        let fake = reviewed();
        fake.host().summary.rounds.push(ReviewRound {
            snapshot: "4444444444444444444444444444444444444444".into(),
            base_commit: BASE.into(),
            input_id: b"the prompt".to_vec(),
        });
        let opened = page(&fake);
        let page = &opened.page;
        page.open(None, false).await;
        let view = |page: &ReviewPage| page.header.as_ref().map(|header| header.view);
        let mut shown = Some(page.read());
        assert_eq!(view(shown.as_ref().unwrap()), Some(ReviewView::SinceLast));
        let woken = opened.wakes.load(Ordering::SeqCst);
        page.choose(ReviewChoice::View(ReviewView::All));
        assert!(opened.wakes.load(Ordering::SeqCst) > woken);
        let all =
            apply_composed(&mut shown, page.hand_over(false)).expect("the switch moved the page");
        assert_eq!(view(&all), Some(ReviewView::All));
        page.choose(ReviewChoice::Fold {
            path: "src/lib.rs".into(),
            folded: true,
        });
        let composed = page.hand_over(false);
        assert!(
            matches!(composed, ReviewComposed::Patch(_)),
            "folding 1 file sends a patch"
        );
        let folded = apply_composed(&mut shown, composed).expect("the fold moved the page");
        assert!(matches!(
            &folded.rows[0].of,
            ReviewRowOf::File(head) if head.folded
        ));
        assert_eq!(
            folded.to_fetch,
            ["src/lib.rs"],
            "the map of the change still lists what it touches"
        );
    }

    /// A sent review names exactly the drafts its text holds, never a
    /// comment sent before.
    #[test]
    fn a_sent_review_names_exactly_the_drafts() {
        let comment = |id: &[u8], round: Option<u32>| ReviewComment {
            id: id.to_vec(),
            text: format!("comment {}", String::from_utf8_lossy(id)),
            round,
            anchor: Some(wire::ReviewAnchor {
                commit: SNAPSHOT.into(),
                path: "src/lib.rs".into(),
                lines: Some(ReviewLineRange { start: 41, end: 41 }),
            }),
            ..ReviewComment::default()
        };
        let mut summary = reviewed().host().summary.clone();
        summary.comments = vec![comment(b"sent", Some(1)), comment(b"one", None)];
        summary.rounds.push(ReviewRound::default());
        assert_eq!(
            sent_review(&ReviewSummary {
                comments: vec![comment(b"sent", Some(1))],
                ..summary.clone()
            }),
            None,
            "no drafts, nothing to send"
        );
        summary.comments.push(comment(b"two", None));
        let attachment = sent_review(&summary).expect("drafts to send");
        let entry = attachment.review.clone().unwrap();
        assert_eq!(
            entry
                .comments
                .iter()
                .map(|comment| comment.id.clone())
                .collect::<Vec<_>>(),
            vec![b"one".to_vec(), b"two".to_vec()]
        );
        assert_eq!(entry.round, 2);
        let Some(wire::attachment::Of::Text(text)) = attachment.of else {
            panic!("a text attachment");
        };
        assert!(text.text.contains("comment one") && text.text.contains("comment two"));
        assert!(!text.text.contains("comment sent"));
    }

    /// A sent review opens its round from the agent's host: its whole diff,
    /// listed and fetched from the round's base to its snapshot, with the
    /// comments it sent that are still on the review on the lines they were
    /// written on; with the host out of reach, from what was loaded, saying
    /// so, or with nothing loaded only that; and nothing once the review
    /// holds none of it.
    #[tokio::test]
    async fn a_sent_review_opens_its_round() {
        let fake = reviewed();
        let opened = page(&fake);
        let review = opened.page.review().clone();
        {
            let mut host = fake.host();
            host.summary.rounds.push(ReviewRound {
                snapshot: SNAPSHOT.into(),
                base_commit: BASE.into(),
                input_id: b"the prompt".to_vec(),
            });
            host.summary.comments.push(ReviewComment {
                id: b"sent".to_vec(),
                anchor: Some(wire::ReviewAnchor {
                    commit: SNAPSHOT.into(),
                    path: "src/lib.rs".into(),
                    lines: Some(ReviewLineRange { start: 41, end: 41 }),
                }),
                text: "why two".into(),
                snippet: vec![line(ReviewLineKind::Added, 0, 41, "    let a = 2;")],
                round: Some(1),
                placement: Some(ReviewPlacement {
                    at: Some(review_placement::At::Outdated(wire::Empty {})),
                    changed_near: false,
                    path: "src/lib.rs".into(),
                }),
                revision: 1,
                sent_revision: Some(1),
                ..ReviewComment::default()
            });
        }
        let sent = b"the prompt";

        // With the host out of reach before anything was loaded, the page
        // says only that.
        fake.host().failing = Some(RpcError::Refused(wire::Error::because(
            wire::ErrorReason::HostUnreachable,
            "the desk is away",
        )));
        let unloaded = round_page(&review, b"review-1", sent)
            .await
            .expect("a page saying the host is away");
        assert_eq!(unloaded.banners, vec![ReviewBanner::Unreachable]);
        assert!(unloaded.header.is_none());
        fake.host().failing = None;

        let round = round_page(&review, b"review-1", sent)
            .await
            .expect("the host holds the round");
        assert!(round.banners.is_empty(), "{:?}", round.banners);
        let header = round.header.as_ref().expect("a header");
        assert_eq!(header.snapshot, SNAPSHOT);
        assert_eq!(header.compared_with, BASE);
        assert_eq!((header.sent, header.drafts, header.rounds), (1, 0, 0));
        let gets = fake.host().gets.clone();
        assert!(gets[0].list && gets[0].files.is_empty(), "{gets:?}");
        assert_eq!(
            (gets[0].from.as_str(), gets[0].snapshot.as_str()),
            (BASE, SNAPSHOT)
        );
        assert_eq!(gets[1].files[0].path, "src/lib.rs");
        assert!(
            round.rows.iter().any(|row| matches!(
                &row.of,
                ReviewRowOf::Line(line) if line.text == "    let a = 2;"
            )),
            "its whole diff: {round:#?}"
        );
        let comment = round
            .rows
            .iter()
            .find_map(|row| match &row.of {
                ReviewRowOf::Comment(comment) => Some(comment),
                _ => None,
            })
            .expect("the comment it sent");
        assert_eq!(
            comment.at,
            ui_view::ReviewCommentAt::Lines { start: 41, end: 41 }
        );
        assert!(comment.snippet.is_empty(), "drawn under its line");
        assert!(round.to_fetch.is_empty(), "its files were fetched");

        fake.host().failing = Some(RpcError::Refused(wire::Error::because(
            wire::ErrorReason::HostUnreachable,
            "the desk is away",
        )));
        let away = round_page(&review, b"review-1", sent)
            .await
            .expect("what was loaded still reads");
        assert_eq!(away.banners, vec![ReviewBanner::Unreachable]);
        assert!(away.to_fetch.is_empty(), "its files were kept");

        fake.host().failing = None;
        assert_eq!(
            round_page(&review, b"review-2", sent).await,
            None,
            "the review was started over"
        );
        fake.host()
            .summary
            .comments
            .retain(|comment| comment.id != b"sent");
        assert_eq!(
            round_page(&review, b"review-1", sent).await,
            None,
            "every comment it sent is deleted"
        );
    }

    /// A priority fetch that fails with a non-unreachable error surfaces as a
    /// notice on the page instead of leaving files stuck on "Loading…", clears
    /// when a later fetch succeeds, and `close()` cancels the fetch worker so
    /// closing the review stops downloads promptly.
    #[tokio::test]
    async fn priority_fetch_error_surfaces_and_close_stops_worker() {
        let fake = reviewed();
        let opened = page(&fake);
        assert_eq!(opened.page.open(None, false).await, ReviewOutcome::Done);
        assert_eq!(opened.page.read().to_fetch, vec!["src/lib.rs".to_string()]);

        // Trigger a standalone priority fetch while the host returns an
        // internal error (not HostUnreachable / RoundGone).
        fake.host().failing = Some(RpcError::Refused(wire::Error::because(
            wire::ErrorReason::Unspecified,
            "highlight failed",
        )));
        opened.page.prioritize_files(vec!["src/lib.rs".into()]);

        // Wait until the failure notice appears on the page.
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let snap = opened.page.read();
                if snap
                    .banners
                    .iter()
                    .any(|b| matches!(b, ReviewBanner::SnapshotFailed { message } if message.contains("highlight failed")))
                {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("priority fetch failure should surface as a notice");

        // Recovery via files() clears the notice and loads the file.
        fake.host().failing = None;
        assert_eq!(
            opened.page.files(vec!["src/lib.rs".into()]).await,
            ReviewOutcome::Done
        );
        let loaded = opened.page.read();
        assert!(
            loaded.banners.is_empty(),
            "notice cleared on recovery: {:?}",
            loaded.banners
        );
        assert!(loaded.to_fetch.is_empty(), "file loaded on recovery");

        // Explicit close cancels the worker cleanly and subsequent prioritize_files is a no-op.
        opened.page.close();
        opened.page.prioritize_files(vec!["src/lib.rs".into()]);
    }
}

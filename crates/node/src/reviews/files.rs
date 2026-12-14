//! The bodies of a review's files: hunks between two commits, highlighted
//! from each side's whole file, where each hunk sits in the code, each
//! file's outline, and more context read from a commit on request. And the
//! snippet a comment is stored with, worked out the same way.
//!
//! A hunk highlighted alone is coloured wrongly whenever it starts inside a
//! block comment or a string, so each side's whole file is highlighted and
//! its definitions found, and the hunk's lines take their runs from it.
//! That work is the slow part, so what it gives is kept by the file's
//! object id (a review's snapshots share most of their files), and done on
//! a blocking pool a few files at a time, so a host's other work and its
//! other callers are not held up behind a large change. A file too large
//! to show is never highlighted.
//!
//! A call names the comparison it reads: the snapshot shown, the commit
//! compared against, and for what changed since a round the base each of
//! the two was shown against. Each must be one the review handed out, and
//! the review keeps every base a snapshot it keeps was shown against, so a
//! page reads exactly what its summary described, whatever the review's
//! base has become since, and a request answers the same each time.
//!
//! An answer holds at most [`MOST_FILES`] files and [`MOST_BYTES`]
//! encoded; the files past either are left out, for the client to ask for
//! again.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
#[cfg(any(test, feature = "testing"))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use futures_util::StreamExt as _;
use git_facts::compare::{self, DiffLine, FileHunks, LineKind, Shown};
use git_facts::objects::ObjectStore;
use highlight::{Definitions, Language, TokenKind};
use prost::Message as _;
use store::AgentRow;
use store::reviews::{Review, Taken};
use tokio::sync::mpsc;
use tonic::Status;
use wire::{
    ErrorCode, GetReviewFilesRequest, GetReviewFilesResponse, ReviewAnchor, ReviewDefinition,
    ReviewFileDiff, ReviewFileRequest, ReviewHunk, ReviewLine, ReviewLineKind, ReviewOutlineEntry,
    ReviewRun, ReviewSide, ReviewTokenKind, ReviewView,
};

use crate::grpc::{status, wire_error};
use crate::runtime::{AgentId, ProfileRuntime};

/// Most files one answer holds. A client asks in smaller batches than
/// this, so the cap only bounds a client that asks for everything at once.
pub(crate) const MOST_FILES: usize = 64;

/// Most bytes of files one streamed chunk holds, encoded: well under what a
/// channel carries in one message, and small enough that the first files
/// of a large change reach a phone over a relay before the rest are done.
pub(crate) const MOST_BYTES: usize = 8 << 20;

/// Most lines of more context one file's answer reads, all its ranges
/// together: a long definition whole, and nothing like a whole generated
/// file.
pub(crate) const MOST_CONTEXT_LINES: u32 = 2_000;

/// Lines of unchanged code around each change in a hunk, as git shows.
pub(super) const HUNK_CONTEXT: u32 = 3;

/// Lines above a comment's own that its snippet shows, so it reads in
/// context once its lines are gone.
const SNIPPET_ABOVE: u32 = 3;

/// Most lines a snippet holds; a longer one keeps its start and its end,
/// the middle given as one marker line.
pub(crate) const MOST_SNIPPET_LINES: usize = 60;

/// Most bytes of one snippet line's text; a longer line, a minified file's,
/// keeps its start and ends with the marker.
pub(crate) const MOST_SNIPPET_LINE_BYTES: usize = 256;

/// What the marker standing for a snippet's elided middle says.
const ELIDED: &str = "…";

/// Bytes of text, highlighting and definitions kept by object id, across
/// every review this process serves. A 5,000-line file takes under a
/// megabyte, so this keeps a large change's files and
/// those of its earlier rounds.
pub(crate) const CACHE_BYTES: usize = 64 << 20;

/// Number of files flushed in the first streamed chunk so the client paints
/// the viewport immediately instead of waiting for a full batch.
const FIRST_CHUNK_FILES: usize = 2;

/// Target number of files per subsequent streamed chunk (also bounded by
/// [`MOST_BYTES`]).
const STREAM_CHUNK_FILES: usize = 8;

/// Most files one answer highlights at once, each on a thread of its own.
const HIGHLIGHTED_AT_ONCE: usize = 4;

/// A git diff's unified context wide enough that a file's diff is one hunk
/// holding every line of both sides: what a snippet is cut from.
const WHOLE_FILE: u32 = 1 << 24;

/// ReviewService.GetReviewFiles: streams the files asked for of a comparison the
/// review of `row`'s agent handed out, in requested order as highlighting
/// completes. Validation and git diff errors return before the stream starts;
/// dropping the receiver cancels any remaining highlight work.
pub(crate) async fn get_files(
    runtime: &Arc<ProfileRuntime>,
    row: AgentRow,
    mut request: GetReviewFilesRequest,
) -> Result<mpsc::Receiver<Result<GetReviewFilesResponse, Status>>, Status> {
    let asked: Vec<ReviewFileRequest> = std::mem::take(&mut request.files)
        .into_iter()
        .take(MOST_FILES)
        .collect();
    let repo = Repo::of(runtime, &row)?;
    let review = review_of(runtime, &row).await?;
    let view = request.view();
    let (taken, since) = comparison(&review, view, &request)?;
    let snapshot = taken.commit.clone();
    let from = request.from.clone();

    let changed = if request.list {
        match since {
            Some((last, now)) => {
                let all = super::listed(&repo.cwd, &repo.store, taken, now.base).await?;
                super::listed_since(&repo.cwd, &repo.store, last, now, &taken.omitted, &all).await?
            }
            None => super::listed(&repo.cwd, &repo.store, taken, &from).await?,
        }
    } else {
        Vec::new()
    };

    // A file the snapshot left out for its size holds only what the index
    // had, so it is not shown at all.
    let shown: Vec<String> = asked
        .iter()
        .map(|file| file.path.clone())
        .filter(|path| !taken.omitted.iter().any(|omitted| omitted == path))
        .collect();
    let shown_refs: Vec<&str> = shown.iter().map(String::as_str).collect();
    let diffed = match since {
        _ if shown_refs.is_empty() => Vec::new(),
        Some((last, now)) => compare::since_last(
            &repo.cwd,
            &repo.store,
            last,
            now,
            Some(&shown_refs),
            HUNK_CONTEXT,
        )
        .await
        .map_err(super::compare_refused)?,
        None => compare::hunks(
            &repo.cwd,
            &repo.store,
            &from,
            &snapshot,
            &shown_refs,
            HUNK_CONTEXT,
        )
        .await
        .map_err(super::compare_refused)?,
    };
    let diffed: HashMap<String, FileHunks> = diffed
        .into_iter()
        .map(|file| (file.path.clone(), file))
        .collect();

    // Every whole file the answer colours from, collected in requested file
    // order so the first visible files are highlighted and streamed first.
    let mut wanted: Vec<(String, String)> = Vec::new();
    let mut context_blobs: HashMap<String, String> = HashMap::new();
    for file in &asked {
        let is_shown = shown.iter().any(|path| path == &file.path);
        if !is_shown {
            continue;
        }
        if let Some(hunks) = diffed.get(&file.path)
            && !hunks.binary
        {
            if let Some(blob) = &hunks.old_blob {
                wanted.push((blob.clone(), old_path(hunks).to_owned()));
            }
            if let Some(blob) = &hunks.new_blob {
                wanted.push((blob.clone(), hunks.path.clone()));
            }
        }
        if !file.context.is_empty() {
            let blob = match diffed.get(&file.path) {
                Some(hunks) => hunks.new_blob.clone(),
                None => blob_at(&repo, &snapshot, &file.path).await?,
            };
            if let Some(blob) = blob {
                wanted.push((blob.clone(), file.path.clone()));
                context_blobs.insert(file.path.clone(), blob);
            }
        }
    }

    let (tx, rx) = mpsc::channel(8);
    if asked.is_empty() {
        let _ = tx
            .send(Ok(GetReviewFilesResponse {
                files: Vec::new(),
                changed,
            }))
            .await;
        return Ok(rx);
    }

    tokio::spawn(async move {
        stream_files(
            tx,
            repo,
            asked,
            shown,
            diffed,
            context_blobs,
            wanted,
            changed,
        )
        .await;
    });
    Ok(rx)
}

/// Producer task for [`get_files`]: reads missing blobs in one batch,
/// highlights each file's blobs on demand in requested order, and flushes
/// chunks while respecting [`MOST_BYTES`] and client cancellation.
#[allow(clippy::too_many_arguments)]
async fn stream_files(
    tx: mpsc::Sender<Result<GetReviewFilesResponse, Status>>,
    repo: Repo,
    asked: Vec<ReviewFileRequest>,
    shown: Vec<String>,
    diffed: HashMap<String, FileHunks>,
    context_blobs: HashMap<String, String>,
    wanted: Vec<(String, String)>,
    changed: Vec<wire::ChangedFile>,
) {
    let mut found = Bodies::default();
    let mut missing: Vec<(Key, String)> = Vec::new();
    {
        let mut cache = cache();
        for (blob, path) in wanted {
            let key = Key::of(&blob, &path);
            if found.0.contains_key(&key) || missing.iter().any(|(kept, _)| *kept == key) {
                continue;
            }
            match cache.get(&key) {
                Some(body) => {
                    found.0.insert(key, body);
                }
                None => missing.push((key, path)),
            }
        }
    }

    let mut pending_blobs: HashMap<Key, (String, Vec<u8>)> = HashMap::new();
    if !missing.is_empty() {
        let ids: Vec<&str> = missing.iter().map(|(key, _)| key.blob.as_str()).collect();
        let read = tokio::select! {
            biased;
            () = tx.closed() => return,
            res = compare::blobs(&repo.cwd, &repo.store, &ids) => match res {
                Ok(read) => read,
                Err(error) => {
                    let _ = tx.send(Err(super::compare_refused(error))).await;
                    return;
                }
            },
        };
        for ((key, path), bytes) in missing.into_iter().zip(read) {
            if let Some(bytes) = bytes {
                pending_blobs.insert(key, (path, bytes));
            }
        }
    }

    let mut chunk = GetReviewFilesResponse {
        files: Vec::new(),
        changed,
    };
    let mut bytes = chunk.encoded_len();
    let mut first_chunk = true;
    let shown_set: std::collections::HashSet<&str> = shown.iter().map(String::as_str).collect();

    // What each file asked for still needs highlighted, in their order, so
    // each is sent as soon as it and those before it are done.
    let mut needed = Vec::with_capacity(asked.len());
    for file in &asked {
        let mut blobs = Vec::new();
        if shown_set.contains(file.path.as_str()) {
            if let Some(hunks) = diffed.get(&file.path)
                && !hunks.binary
            {
                blobs.extend(hunks.old_blob.as_ref().map(|blob| (blob, old_path(hunks))));
                blobs.extend(hunks.new_blob.as_ref().map(|blob| (blob, &*hunks.path)));
            }
            if let Some(blob) = context_blobs.get(&file.path) {
                blobs.push((blob, &*file.path));
            }
        }
        let mut work = Vec::with_capacity(blobs.len());
        for (blob, path) in blobs {
            let key = Key::of(blob, path);
            if let Some((path, raw)) = pending_blobs.remove(&key) {
                work.push((key, path, raw));
            }
        }
        needed.push(work);
    }
    let mut highlighting = futures_util::stream::iter(needed)
        .map(|work| async move {
            if work.is_empty() {
                return Ok(Vec::new());
            }
            tokio::task::spawn_blocking(move || {
                work.into_iter()
                    .map(|(key, path, raw)| (key, Arc::new(highlighted(&path, &raw))))
                    .collect::<Vec<_>>()
            })
            .await
        })
        .buffered(HIGHLIGHTED_AT_ONCE);

    for file in &asked {
        if tx.is_closed() {
            return;
        }
        let done = tokio::select! {
            biased;
            () = tx.closed() => return,
            done = highlighting.next() => done,
        };
        match done {
            Some(Ok(done)) => {
                let mut cache = cache();
                for (key, body) in done {
                    cache.put(key.clone(), body.clone());
                    found.0.insert(key, body);
                }
            }
            Some(Err(error)) => {
                let _ = tx
                    .send(Err(refused(
                        ErrorCode::Internal,
                        format!("highlighting a file: {error}"),
                    )))
                    .await;
                return;
            }
            None => {}
        }

        let mut diff = ReviewFileDiff {
            path: file.path.clone(),
            ..ReviewFileDiff::default()
        };
        if shown_set.contains(file.path.as_str()) {
            if let Some(hunks) = diffed.get(&file.path) {
                fill(&mut diff, hunks, &found);
            }
            if let Some(blob) = context_blobs.get(&file.path)
                && let Some(body) = found.get(blob, &file.path)
            {
                diff.context = context(&file.context, &body);
            }
        }

        let size = diff.encoded_len() + 6;
        if bytes + size > MOST_BYTES && (!chunk.files.is_empty() || !chunk.changed.is_empty()) {
            if tx.send(Ok(std::mem::take(&mut chunk))).await.is_err() {
                return;
            }
            first_chunk = false;
            bytes = 0;
        }
        bytes += size;
        chunk.files.push(diff);

        let target = if first_chunk {
            FIRST_CHUNK_FILES
        } else {
            STREAM_CHUNK_FILES
        };
        if chunk.files.len() >= target {
            if tx.send(Ok(std::mem::take(&mut chunk))).await.is_err() {
                return;
            }
            first_chunk = false;
            bytes = 0;
        }
    }

    if !chunk.files.is_empty() || !chunk.changed.is_empty() {
        let _ = tx.send(Ok(chunk)).await;
    }
}

/// What changed since a round, as since-last compares it: the round's
/// snapshot and the base it was shown against, then the snapshot shown and
/// its base.
type SinceLast<'a> = (Shown<'a>, Shown<'a>);

/// The comparison a GetFiles call names, checked against what the review
/// handed out: the snapshot shown, one the review keeps; and for what
/// changed since a round, that round and the snapshot, each with the base
/// it was shown against, as since-last compares them.
fn comparison<'a>(
    review: &'a Review,
    view: ReviewView,
    request: &'a GetReviewFilesRequest,
) -> Result<(&'a Taken, Option<SinceLast<'a>>), Status> {
    let (from, snapshot) = (request.from.as_str(), request.snapshot.as_str());
    let Some(taken) = review.snapshot(snapshot) else {
        return Err(refused(
            ErrorCode::NotFound,
            format!("{snapshot} is not a snapshot of this agent's review"),
        ));
    };
    match view {
        // From a base the snapshot has been shown against, or for a
        // round's snapshot the base that round records (one of those, as
        // the round took it from the snapshot when it closed).
        ReviewView::All => {
            let base = from == taken.base_commit
                || taken.bases.iter().any(|base| base == from)
                || review
                    .rounds
                    .iter()
                    .any(|round| round.snapshot == snapshot && round.base_commit == from);
            match base {
                true => Ok((taken, None)),
                false => Err(refused(
                    ErrorCode::InvalidArgument,
                    format!("all changes of {snapshot} run from its base commit, not {from}"),
                )),
            }
        }
        ReviewView::SinceLast => {
            let base = request.base.as_str();
            if base != taken.base_commit && !taken.bases.iter().any(|shown| shown == base) {
                return Err(refused(
                    ErrorCode::InvalidArgument,
                    format!("{snapshot} has not been shown against the base commit {base:?}"),
                ));
            }
            match review
                .rounds
                .iter()
                .find(|round| round.snapshot == from && round.base_commit == request.from_base)
            {
                Some(round) => Ok((
                    taken,
                    Some((
                        Shown {
                            base: &round.base_commit,
                            snapshot: &round.snapshot,
                        },
                        Shown {
                            base,
                            snapshot: &taken.commit,
                        },
                    )),
                )),
                None if review.rounds.is_empty() => Err(refused(
                    ErrorCode::InvalidArgument,
                    "no round has been sent, so nothing has changed since the last one",
                )),
                None => Err(refused(
                    ErrorCode::InvalidArgument,
                    format!(
                        "{from} shown against {:?} is not a round to compare {snapshot} with",
                        request.from_base
                    ),
                )),
            }
        }
        ReviewView::Unspecified => Err(refused(
            ErrorCode::InvalidArgument,
            "a view is needed: all changes, or since the last round",
        )),
    }
}

/// The snippet a comment on `anchor` is stored with, and the definitions
/// enclosing its lines, outermost first: the commented lines and up to
/// three above them in diff form, as the comparison it was written in
/// shows them, highlighted. A comment on a line of one of the review's
/// snapshots was written comparing it with that snapshot's base commit; one
/// on any other commit, on a removed line comparing that commit with the
/// latest snapshot. A comment on the whole file, or on a file too large or
/// not text, has neither.
pub(crate) async fn snippet(
    runtime: &Arc<ProfileRuntime>,
    row: &AgentRow,
    review: &Review,
    anchor: &ReviewAnchor,
) -> Result<(Vec<ReviewLine>, Vec<ReviewDefinition>), Status> {
    let (Some(lines), Some(latest)) = (anchor.lines, review.latest()) else {
        return Ok((Vec::new(), Vec::new()));
    };
    if lines.start == 0 {
        return Ok((Vec::new(), Vec::new()));
    }
    let (start, end) = (lines.start, lines.end.max(lines.start));
    let repo = Repo::of(runtime, row)?;
    match review.snapshot(&anchor.commit) {
        Some(taken) => cut(&repo, &taken.base_commit, &taken.commit, anchor, start, end).await,
        None => cut(&repo, &anchor.commit, &latest.commit, anchor, start, end).await,
    }
}

/// The snippet of lines `start` to `end` of `anchor`'s file at its commit,
/// as the comparison from `from` to the snapshot `to` shows them, and the
/// definitions enclosing them: [`snippet`] once the comparison is known.
async fn cut(
    repo: &Repo,
    from: &str,
    to: &str,
    anchor: &ReviewAnchor,
    start: u32,
    end: u32,
) -> Result<(Vec<ReviewLine>, Vec<ReviewDefinition>), Status> {
    let on_snapshot = anchor.commit == to;
    let file = compare::hunks(
        &repo.cwd,
        &repo.store,
        from,
        to,
        &[&anchor.path],
        WHOLE_FILE,
    )
    .await
    .map_err(super::compare_refused)?;
    // On the snapshot the anchor names the file by its path there; on the
    // commit compared against, by its path at that commit, which a rename
    // since then makes its old path.
    let file = match on_snapshot {
        true => file.into_iter().find(|file| file.path == anchor.path),
        false => file
            .into_iter()
            .find(|candidate| old_path(candidate) == anchor.path),
    };
    if file.as_ref().is_some_and(|file| file.binary) {
        return Ok((Vec::new(), Vec::new()));
    }

    // The anchored side's whole file, and the other side's where the
    // snippet shows lines of it too.
    let mut wanted = Vec::new();
    let side_path = match (&file, on_snapshot) {
        (Some(file), false) => old_path(file).to_owned(),
        _ => anchor.path.clone(),
    };
    let side_blob = match (&file, on_snapshot) {
        (Some(file), true) => file.new_blob.clone(),
        (Some(file), false) => file.old_blob.clone(),
        (None, _) => blob_at(repo, &anchor.commit, &anchor.path).await?,
    };
    if let Some(blob) = &side_blob {
        wanted.push((blob.clone(), side_path.clone()));
    }
    if let Some(file) = &file {
        if let Some(blob) = &file.old_blob {
            wanted.push((blob.clone(), old_path(file).to_owned()));
        }
        if let Some(blob) = &file.new_blob {
            wanted.push((blob.clone(), file.path.clone()));
        }
    }
    let bodies = bodies(repo, wanted).await?;
    let Some(side) = side_blob.and_then(|blob| bodies.get(&blob, &side_path)) else {
        return Ok((Vec::new(), Vec::new()));
    };
    let Body::Code { definitions, .. } = side.as_ref() else {
        return Ok((Vec::new(), Vec::new()));
    };
    let scope_side = match on_snapshot {
        true => ReviewSide::Snapshot,
        false => ReviewSide::Compared,
    };
    let scope = chain(
        &definitions.enclosing(highlight::LineRange::new(start, end)),
        scope_side,
    );

    let first = start.saturating_sub(SNIPPET_ABOVE).max(1);
    let side_number = |line: &DiffLine| match on_snapshot {
        true => line.new_line,
        false => line.old_line,
    };
    let mut snippet: Vec<ReviewLine> = match &file {
        // One hunk holds the whole file: the lines from the first one on
        // the anchored side to the last, with the other side's lines that
        // fall between them.
        Some(file) => {
            let lines: Vec<&DiffLine> = file.hunks.iter().flat_map(|hunk| &hunk.lines).collect();
            let within = |line: &&DiffLine| {
                let number = side_number(line);
                number >= first && number <= end
            };
            match (
                lines.iter().position(within),
                lines.iter().rposition(within),
            ) {
                (Some(at), Some(to)) => lines[at..=to]
                    .iter()
                    .map(|line| {
                        let body = match line.kind {
                            LineKind::Removed => {
                                file.old_blob.as_ref().map(|blob| (blob, old_path(file)))
                            }
                            _ => file
                                .new_blob
                                .as_ref()
                                .map(|blob| (blob, file.path.as_str())),
                        };
                        let body = body.and_then(|(blob, path)| bodies.get(blob, path));
                        review_line(line, body.as_deref())
                    })
                    .collect(),
                _ => Vec::new(),
            }
        }
        // The file is the same on both sides: every line is context.
        None => (first..=end)
            .map_while(|number| context_line(side.as_ref(), number, number))
            .collect(),
    };
    if snippet.len() > MOST_SNIPPET_LINES {
        let tail = snippet.split_off(snippet.len() - (MOST_SNIPPET_LINES - 1) / 2);
        snippet.truncate(MOST_SNIPPET_LINES - 1 - tail.len());
        snippet.push(ReviewLine {
            kind: ReviewLineKind::Unspecified as i32,
            text: ELIDED.to_owned(),
            ..ReviewLine::default()
        });
        snippet.extend(tail);
    }
    for line in &mut snippet {
        clipped(line);
    }
    Ok((snippet, scope))
}

/// `line` with its text cut to [`MOST_SNIPPET_LINE_BYTES`], ending with the
/// marker, its runs cut with it.
fn clipped(line: &mut ReviewLine) {
    if line.text.len() <= MOST_SNIPPET_LINE_BYTES {
        return;
    }
    let mut cut = MOST_SNIPPET_LINE_BYTES - ELIDED.len();
    while !line.text.is_char_boundary(cut) {
        cut -= 1;
    }
    line.text.truncate(cut);
    let mut left = cut as u32;
    line.runs.retain_mut(|run| {
        let keep = left > 0;
        run.len = run.len.min(left);
        left -= run.len;
        keep
    });
    line.text.push_str(ELIDED);
    if !line.runs.is_empty() {
        line.runs.push(ReviewRun {
            kind: ReviewTokenKind::Plain as i32,
            len: ELIDED.len() as u32,
        });
    }
}

/// Whole files this process has highlighted, each file's every side and
/// every read counted once: what the cache by object id saves shows as
/// this not moving.
#[cfg(any(test, feature = "testing"))]
pub fn files_highlighted() -> u64 {
    HIGHLIGHTED.load(Ordering::Relaxed)
}

#[cfg(any(test, feature = "testing"))]
static HIGHLIGHTED: AtomicU64 = AtomicU64::new(0);

/// Where an agent's review reads git: the agent's folder, with its
/// snapshot store as an alternate.
struct Repo {
    cwd: PathBuf,
    store: ObjectStore,
}

impl Repo {
    fn of(runtime: &ProfileRuntime, row: &AgentRow) -> Result<Repo, Status> {
        let id = AgentId::from_slice(&row.agent.agent)
            .map_err(|_| refused(ErrorCode::NotFound, "no agent with that id"))?;
        Ok(Repo {
            cwd: PathBuf::from(&row.folder),
            store: ObjectStore::at(daemon_core::reviews::objects(&runtime.agent_dir(id))),
        })
    }
}

async fn review_of(runtime: &ProfileRuntime, row: &AgentRow) -> Result<Review, Status> {
    let agent = row.agent.agent.clone();
    runtime
        .read_rows(move |store| store.review(&agent))
        .await
        .map_err(|error| refused(ErrorCode::Internal, format!("the store: {error}")))?
        .ok_or_else(|| {
            refused(
                ErrorCode::FailedPrecondition,
                "this agent has no review yet: open it first",
            )
        })
}

/// The object id of the file `path` at `commit`, None where the commit has
/// no file there.
async fn blob_at(repo: &Repo, commit: &str, path: &str) -> Result<Option<String>, Status> {
    compare::files_at(&repo.cwd, &repo.store, commit, &[path])
        .await
        .map(|mut held| held.remove(path))
        .map_err(super::compare_refused)
}

fn refused(code: ErrorCode, message: impl Into<String>) -> Status {
    status(wire_error(code, message))
}

fn old_path(file: &FileHunks) -> &str {
    file.old_path.as_deref().unwrap_or(&file.path)
}

/// One file's hunks, each line with its runs and each hunk with where its
/// changes sit, and the outline of what its changes touch on either side.
fn fill(diff: &mut ReviewFileDiff, file: &FileHunks, bodies: &Bodies) {
    if file.binary {
        return;
    }
    let old = file
        .old_blob
        .as_ref()
        .and_then(|blob| bodies.get(blob, old_path(file)));
    let new = file
        .new_blob
        .as_ref()
        .and_then(|blob| bodies.get(blob, &file.path));
    let unshown = |body: &Option<Arc<Body>>| matches!(body.as_deref(), Some(Body::Unshown));
    if unshown(&old) || unshown(&new) {
        return;
    }
    let none = Definitions::default();
    let definitions = |body: &'_ Option<Arc<Body>>| match body.as_deref() {
        Some(Body::Code { definitions, .. }) => definitions.clone(),
        _ => none.clone(),
    };
    let (old_definitions, new_definitions) = (definitions(&old), definitions(&new));
    let total = new.as_deref().map_or(0, Body::lines);
    let mut added = Vec::new();
    let mut removed = Vec::new();
    for stretch in stretches(&file.hunks, &new_definitions, total) {
        let changed = || stretch.hunks.iter().flat_map(|hunk| &hunk.lines);
        added.extend(spans(changed(), LineKind::Added, |line| line.new_line));
        removed.extend(spans(changed(), LineKind::Removed, |line| line.old_line));
        let lines = stretch.lines(old.as_deref(), new.as_deref());
        let first = |number: fn(&ReviewLine) -> u32, start: u32| {
            lines
                .first()
                .map(number)
                .filter(|line| *line > 0)
                .unwrap_or(start)
        };
        diff.hunks.push(ReviewHunk {
            old_start: first(|line| line.old_line, stretch.hunks[0].old_start),
            new_start: first(|line| line.new_line, stretch.hunks[0].new_start),
            lines,
        });
    }
    diff.outline = outline(&new_definitions, &added, &old_definitions, &removed);
    diff.definitions = new_definitions
        .all()
        .iter()
        .map(|definition| review_definition(definition, definition.parent, ReviewSide::Snapshot))
        .collect();
    diff.lines = total;
}

/// How near its function's start or its definition's end a change is shown
/// from or to there, and the fewest lines worth hiding: a break that hid
/// fewer would take more of the page than the lines do.
const NEAR: u32 = 10;

/// One unbroken stretch of a file as the page first shows it: the hunks in
/// it, and the lines of the snapshot from `start` to `end`, the unchanged
/// ones around and between the hunks among them.
struct Stretch<'a> {
    hunks: &'a [compare::Hunk],
    start: u32,
    end: u32,
}

/// The stretches `hunks`, in order, are shown in, in a file of `total`
/// lines holding `definitions`. Each hunk starts where the function its
/// first lines are in starts, and ends where its last change's definition
/// ends, when that is within [`NEAR`] lines; and where fewer than [`NEAR`]
/// lines would stay hidden, between two hunks or at either end of the file,
/// they are shown too.
fn stretches<'a>(
    hunks: &'a [compare::Hunk],
    definitions: &Definitions,
    total: u32,
) -> Vec<Stretch<'a>> {
    let innermost = |line: u32| {
        definitions
            .enclosing(highlight::LineRange::line(line))
            .last()
            .copied()
    };
    let mut stretches: Vec<Stretch<'a>> = Vec::with_capacity(hunks.len());
    let mut begun = 0;
    for (index, hunk) in hunks.iter().enumerate() {
        let (top, bottom) = (first_new(hunk), first_new(hunk) + hunk.new_count - 1);
        let (first, last) = changed_lines(hunk);
        let (mut start, mut end) = (top, bottom);
        for definition in [innermost(top), innermost(first)].into_iter().flatten() {
            // With its comment, or without one too long to be near.
            let begins = [definition.lines.start, definition.named]
                .into_iter()
                .find(|begins| top.saturating_sub(*begins) <= NEAR);
            if let Some(begins) = begins
                && is_function(definition.kind)
            {
                start = start.min(begins);
            }
        }
        if let Some(definition) = innermost(last)
            && definition.lines.end.saturating_sub(bottom) <= NEAR
        {
            end = end.max(definition.lines.end);
        }
        if start <= NEAR {
            start = 1;
        }
        if total.saturating_sub(end) < NEAR {
            end = total.max(end);
        }
        match stretches.last_mut() {
            Some(above) if start <= above.end.saturating_add(NEAR) => {
                above.end = above.end.max(end);
                above.hunks = &hunks[begun..=index];
            }
            _ => {
                begun = index;
                stretches.push(Stretch {
                    hunks: &hunks[index..=index],
                    start,
                    end,
                });
            }
        }
    }
    stretches
}

fn is_function(kind: highlight::DefinitionKind) -> bool {
    use highlight::DefinitionKind::{Constructor, Function, Method};
    matches!(kind, Function | Method | Constructor)
}

/// The first line of each side of `hunk`: where its lines start, or for a
/// side it has none on, which git numbers by the line before, where they
/// would.
fn first_new(hunk: &compare::Hunk) -> u32 {
    hunk.new_start + u32::from(hunk.new_count == 0)
}

fn first_old(hunk: &compare::Hunk) -> u32 {
    hunk.old_start + u32::from(hunk.old_count == 0)
}

/// The first and last lines of the snapshot `hunk` changed; where it only
/// removed lines, the line that now stands in their place.
fn changed_lines(hunk: &compare::Hunk) -> (u32, u32) {
    let mut at = first_new(hunk);
    let last = at + hunk.new_count - 1;
    let mut changed: Option<(u32, u32)> = None;
    for line in &hunk.lines {
        if line.kind != LineKind::Context {
            let here = at.min(last);
            changed = Some((changed.map_or(here, |(first, _)| first), here));
        }
        at += u32::from(line.kind != LineKind::Removed);
    }
    changed.unwrap_or((first_new(hunk), last))
}

impl Stretch<'_> {
    /// Its lines: the hunks' own, and the unchanged ones around them, which
    /// the snapshot's whole file `new` holds.
    fn lines(&self, old: Option<&Body>, new: Option<&Body>) -> Vec<ReviewLine> {
        let mut lines = Vec::new();
        let unchanged = |lines: &mut Vec<ReviewLine>, from: u32, to: u32, shift: Option<i64>| {
            let Some(new) = new else { return };
            lines.extend((from..=to).map_while(|number| {
                let old = shift
                    .and_then(|shift| u32::try_from(i64::from(number) + shift).ok())
                    .unwrap_or(0);
                context_line(new, old, number)
            }));
        };
        let mut next = self.start;
        let mut below: Option<i64> = None;
        for hunk in self.hunks {
            // How far apart the two sides' numbers are just above this
            // hunk. Since the last round some changes between two hunks are
            // not the agent's and so not shown, and the numbers they leave
            // disagree: the lines between are then numbered on the snapshot
            // alone.
            let above = i64::from(first_old(hunk)) - i64::from(first_new(hunk));
            let shift = Some(above).filter(|above| below.is_none_or(|below| below == *above));
            unchanged(&mut lines, next, first_new(hunk) - 1, shift);
            next = first_new(hunk) + hunk.new_count;
            lines.extend(hunk.lines.iter().map(|line| {
                let body = match line.kind {
                    LineKind::Removed => old,
                    _ => new,
                };
                review_line(line, body)
            }));
            below = Some(above + i64::from(hunk.old_count) - i64::from(hunk.new_count));
        }
        unchanged(&mut lines, next, self.end, below);
        lines
    }
}

/// Line `number` of the snapshot's whole file `body`, unchanged from line
/// `old`; none past the file's end.
fn context_line(body: &Body, old: u32, number: u32) -> Option<ReviewLine> {
    let text = body.text(number)?;
    Some(ReviewLine {
        kind: ReviewLineKind::Context as i32,
        old_line: old,
        new_line: number,
        text: text.to_owned(),
        runs: runs_of(Some(body), number, text),
    })
}

/// The runs of consecutive `kind` lines in a hunk, numbered by `number`.
fn spans<'a>(
    lines: impl Iterator<Item = &'a DiffLine>,
    kind: LineKind,
    number: impl Fn(&DiffLine) -> u32,
) -> Vec<highlight::LineRange> {
    let mut spans: Vec<highlight::LineRange> = Vec::new();
    for line in lines.filter(|line| line.kind == kind) {
        let at = number(line);
        match spans.last_mut() {
            Some(span) if span.end + 1 == at => span.end = at,
            _ => spans.push(highlight::LineRange::line(at)),
        }
    }
    spans
}

/// The definitions the change touches, each with its own lines added and
/// removed, in the order the snapshot holds them, parents before their
/// children: those the lines `added` fall in, and those the lines `removed`
/// fell in. One the removed lines touched that the snapshot still holds
/// under the same parents is the snapshot's; one it does not, such as a
/// function deleted whole, keeps its lines where it was, says so, and
/// follows what its parent still holds.
fn outline(
    new: &Definitions,
    added: &[highlight::LineRange],
    old: &Definitions,
    removed: &[highlight::LineRange],
) -> Vec<ReviewOutlineEntry> {
    let within = |lines: highlight::LineRange, changed: &[highlight::LineRange]| -> u32 {
        changed
            .iter()
            .filter(|span| span.overlaps(lines))
            .map(|span| span.end.min(lines.end) - span.start.max(lines.start) + 1)
            .sum()
    };
    // Each old definition's place among the snapshot's, or none.
    let mut kept: Vec<Option<usize>> = Vec::with_capacity(old.all().len());
    let mut taken = vec![false; new.all().len()];
    for definition in old.all() {
        let parent = definition.parent.map(|parent| kept[parent]);
        let same = match parent {
            // Its parent is gone, and it with it.
            Some(None) => None,
            _ => new.all().iter().enumerate().position(|(index, now)| {
                !taken[index]
                    && now.kind == definition.kind
                    && now.label == definition.label
                    && now.parent == parent.flatten()
            }),
        };
        if let Some(same) = same {
            taken[same] = true;
        }
        kept.push(same);
    }
    let mut counts: Vec<(u32, u32)> = new
        .all()
        .iter()
        .map(|definition| (within(definition.lines, added), 0))
        .collect();
    let mut gone: Vec<(usize, u32)> = Vec::new();
    for (index, definition) in old.all().iter().enumerate() {
        let lines = within(definition.lines, removed);
        match kept[index] {
            Some(now) => counts[now].1 += lines,
            None if lines > 0 => gone.push((index, lines)),
            None => {}
        }
    }
    let mut entries: Vec<ReviewOutlineEntry> = Vec::new();
    let mut at: Vec<Option<usize>> = vec![None; new.all().len()];
    let mut gone_at: HashMap<usize, usize> = HashMap::new();
    let mut gone_under = |entries: &mut Vec<ReviewOutlineEntry>, under: Option<(usize, usize)>| {
        for (index, lines) in &gone {
            let definition = &old.all()[*index];
            if gone_at.contains_key(index) {
                continue;
            }
            let parent = match definition.parent {
                None if under.is_none() => None,
                None => continue,
                Some(parent) => match (gone_at.get(&parent), kept[parent], under) {
                    (Some(entry), _, _) => Some(*entry),
                    (None, Some(now), Some((held, entry))) if now == held => Some(entry),
                    _ => continue,
                },
            };
            gone_at.insert(*index, entries.len());
            entries.push(ReviewOutlineEntry {
                definition: Some(review_definition(definition, parent, ReviewSide::Compared)),
                added: 0,
                removed: *lines,
            });
        }
    };
    // Definitions in the order they start come out parents first, and each
    // one's children before its next sibling, so what a parent lost is put
    // after the last of them.
    let mut open: Vec<usize> = Vec::new();
    for (index, definition) in new.all().iter().enumerate() {
        while let Some(last) = open.last().copied()
            && Some(last) != definition.parent
        {
            open.pop();
            if let Some(entry) = at[last] {
                gone_under(&mut entries, Some((last, entry)));
            }
        }
        open.push(index);
        let (added, removed) = counts[index];
        if added + removed > 0 {
            at[index] = Some(entries.len());
            let parent = definition.parent.and_then(|parent| at[parent]);
            entries.push(ReviewOutlineEntry {
                definition: Some(review_definition(definition, parent, ReviewSide::Snapshot)),
                added,
                removed,
            });
        }
    }
    for last in open.into_iter().rev() {
        if let Some(entry) = at[last] {
            gone_under(&mut entries, Some((last, entry)));
        }
    }
    gone_under(&mut entries, None);
    entries
}

/// A chain of definitions on `side`, outermost first, as the protocol lists
/// one: each one's parent the one before it.
fn chain(chain: &[&highlight::Definition], side: ReviewSide) -> Vec<ReviewDefinition> {
    chain
        .iter()
        .enumerate()
        .map(|(index, definition)| review_definition(definition, index.checked_sub(1), side))
        .collect()
}

fn review_definition(
    definition: &highlight::Definition,
    parent: Option<usize>,
    side: ReviewSide,
) -> ReviewDefinition {
    ReviewDefinition {
        // The protocol's numbers are the highlight crate's own.
        kind: definition.kind as i32,
        name: definition.name.clone(),
        label: definition.label.clone(),
        start_line: definition.lines.start,
        end_line: definition.lines.end,
        parent: parent.map(|parent| parent as u32),
        side: side as i32,
    }
}

fn review_line(line: &DiffLine, body: Option<&Body>) -> ReviewLine {
    let (kind, number) = match line.kind {
        LineKind::Context => (ReviewLineKind::Context, line.new_line),
        LineKind::Added => (ReviewLineKind::Added, line.new_line),
        LineKind::Removed => (ReviewLineKind::Removed, line.old_line),
    };
    ReviewLine {
        kind: kind as i32,
        old_line: line.old_line,
        new_line: line.new_line,
        text: line.text.clone(),
        runs: runs_of(body, number, &line.text),
    }
}

/// The runs of line `number` of a highlighted file, when they cover
/// `text` exactly; none, drawing it plain, when they do not.
fn runs_of(body: Option<&Body>, number: u32, text: &str) -> Vec<ReviewRun> {
    let Some(body) = body else {
        return Vec::new();
    };
    let Some(runs) = number
        .checked_sub(1)
        .and_then(|index| body.line_runs(index as usize))
    else {
        return Vec::new();
    };
    let covered: usize = runs.iter().map(|run| run.len as usize).sum();
    match covered == text.len() {
        true => runs.to_vec(),
        false => Vec::new(),
    }
}

/// The lines of the snapshot's whole file `body` that `asked` covers, each
/// numbered there; none of a file too large to show or not text.
fn context(asked: &[wire::ReviewLineRange], body: &Body) -> Vec<ReviewLine> {
    context_ranges(asked)
        .into_iter()
        .flat_map(|range| {
            (range.start..=range.end).map_while(|number| context_line(body, 0, number))
        })
        .collect()
}

/// The ranges of more context asked for, merged where they overlap or
/// touch, in order, and cut so that together they read at most
/// [`MOST_CONTEXT_LINES`]: however a client splits its ask, one file's
/// answer holds no more. Zero to zero, the whole file, reads from its
/// start.
fn context_ranges(asked: &[wire::ReviewLineRange]) -> Vec<compare::LineRange> {
    let mut ranges: Vec<(u32, u32)> = asked
        .iter()
        .filter(|range| range.start == 0 || range.start <= range.end)
        .map(|range| match range.start {
            0 => (1, MOST_CONTEXT_LINES),
            start => (start, range.end),
        })
        .collect();
    ranges.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1.saturating_add(1) => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    let mut left = MOST_CONTEXT_LINES;
    let mut cut = Vec::with_capacity(merged.len());
    for (start, end) in merged {
        if left == 0 {
            break;
        }
        let end = end.min(start.saturating_add(left - 1));
        left -= end - start + 1;
        cut.push(compare::LineRange::new(start, end));
    }
    cut
}

/// What is kept of one whole file, by its object id.
enum Body {
    /// Text: every line's runs packed into one flat slice with `line_starts`
    /// offsets (length `lines + 1`; empty slice for a line drawn plain), and
    /// the definitions it holds.
    Code {
        runs: Box<[ReviewRun]>,
        line_starts: Box<[u32]>,
        /// Every line's text, without its ending.
        text: Box<[Box<str>]>,
        definitions: Definitions,
    },
    /// Too large to show, or not text: nothing of it is shown.
    Unshown,
}

impl Body {
    fn line_runs(&self, index: usize) -> Option<&[ReviewRun]> {
        let Body::Code {
            runs, line_starts, ..
        } = self
        else {
            return None;
        };
        let start = *line_starts.get(index)? as usize;
        let end = *line_starts.get(index + 1)? as usize;
        Some(&runs[start..end])
    }

    /// How many lines it has.
    fn lines(&self) -> u32 {
        match self {
            Body::Code { text, .. } => text.len() as u32,
            Body::Unshown => 0,
        }
    }

    /// The text of line `number`, from 1.
    fn text(&self, number: u32) -> Option<&str> {
        let Body::Code { text, .. } = self else {
            return None;
        };
        text.get(number.checked_sub(1)? as usize).map(AsRef::as_ref)
    }

    /// Roughly what it holds in memory, for the cache's bound.
    fn bytes(&self) -> usize {
        match self {
            Body::Code {
                runs,
                line_starts,
                text,
                definitions,
            } => {
                let text: usize =
                    size_of_val(&**text) + text.iter().map(|line| line.len()).sum::<usize>();
                let definitions: usize = definitions
                    .all()
                    .iter()
                    .map(|definition| {
                        size_of::<highlight::Definition>()
                            + definition.name.len()
                            + definition.label.len()
                    })
                    .sum();
                size_of_val(&**runs)
                    + size_of_val(&**line_starts)
                    + text
                    + definitions
                    + size_of::<Body>()
            }
            Body::Unshown => size_of::<Body>(),
        }
    }
}

/// A whole file's highlighting is kept by its object id and the language
/// its path names: one object at two paths can be two languages.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    blob: String,
    language: Option<Language>,
}

impl Key {
    fn of(blob: &str, path: &str) -> Key {
        Key {
            blob: blob.to_owned(),
            language: Language::from_path(path),
        }
    }
}

/// The whole files an answer colours from.
#[derive(Default)]
struct Bodies(HashMap<Key, Arc<Body>>);

impl Bodies {
    fn get(&self, blob: &str, path: &str) -> Option<Arc<Body>> {
        self.0.get(&Key::of(blob, path)).cloned()
    }
}

/// The whole files `wanted` names by object id and path, from the cache or
/// read and highlighted now on the blocking pool.
async fn bodies(repo: &Repo, wanted: Vec<(String, String)>) -> Result<Bodies, Status> {
    let mut found = Bodies::default();
    let mut missing: Vec<(Key, String)> = Vec::new();
    {
        let mut cache = cache();
        for (blob, path) in wanted {
            let key = Key::of(&blob, &path);
            if found.0.contains_key(&key) || missing.iter().any(|(kept, _)| *kept == key) {
                continue;
            }
            match cache.get(&key) {
                Some(body) => {
                    found.0.insert(key, body);
                }
                None => missing.push((key, path)),
            }
        }
    }
    if missing.is_empty() {
        return Ok(found);
    }
    let ids: Vec<&str> = missing.iter().map(|(key, _)| key.blob.as_str()).collect();
    let read = compare::blobs(&repo.cwd, &repo.store, &ids)
        .await
        .map_err(super::compare_refused)?;
    let to_highlight: Vec<(Key, String, Vec<u8>)> = missing
        .into_iter()
        .zip(read)
        .filter_map(|((key, path), bytes)| Some((key, path, bytes?)))
        .collect();
    if !to_highlight.is_empty() {
        let done = tokio::task::spawn_blocking(move || {
            to_highlight
                .into_iter()
                .map(|(key, path, bytes)| (key, Arc::new(highlighted(&path, &bytes))))
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|error| refused(ErrorCode::Internal, format!("highlighting a file: {error}")))?;
        let mut cache = cache();
        for (key, body) in done {
            cache.put(key.clone(), body.clone());
            found.0.insert(key, body);
        }
    }
    Ok(found)
}

/// A whole file highlighted and its definitions found in one pass.
fn highlighted(path: &str, bytes: &[u8]) -> Body {
    // git's own test for a binary file: a zero byte near the start.
    let binary = bytes[..bytes.len().min(8000)].contains(&0);
    if binary || bytes.len() as u64 > git_facts::LARGE_FILE_BYTES {
        return Body::Unshown;
    }
    #[cfg(any(test, feature = "testing"))]
    HIGHLIGHTED.fetch_add(1, Ordering::Relaxed);
    let text = String::from_utf8_lossy(bytes);
    let language = Language::from_file(path, &text);
    let analysis = highlight::analyze(&text, language);
    let mut runs = Vec::with_capacity(analysis.lines.all_spans().len());
    let mut line_starts = Vec::with_capacity(analysis.lines.len() + 1);
    line_starts.push(0);
    for line in analysis.lines.iter() {
        if !line.iter().all(|span| span.kind == TokenKind::Plain) {
            runs.extend(line.iter().map(|span| ReviewRun {
                kind: token_kind(span.kind) as i32,
                len: span.len() as u32,
            }));
        }
        line_starts.push(runs.len() as u32);
    }
    Body::Code {
        runs: runs.into_boxed_slice(),
        line_starts: line_starts.into_boxed_slice(),
        text: compare::split_lines(bytes)
            .map(|line| compare::line_text(line).into_boxed_str())
            .collect(),
        definitions: analysis.definitions,
    }
}

fn token_kind(kind: TokenKind) -> ReviewTokenKind {
    match kind {
        TokenKind::Plain => ReviewTokenKind::Plain,
        TokenKind::Keyword => ReviewTokenKind::Keyword,
        TokenKind::String => ReviewTokenKind::String,
        TokenKind::Number => ReviewTokenKind::Number,
        TokenKind::Type => ReviewTokenKind::Type,
        TokenKind::Function => ReviewTokenKind::Function,
        TokenKind::Comment => ReviewTokenKind::Comment,
        TokenKind::Variable => ReviewTokenKind::Variable,
        TokenKind::Parameter => ReviewTokenKind::Parameter,
        TokenKind::Property => ReviewTokenKind::Property,
        TokenKind::Module => ReviewTokenKind::Module,
        TokenKind::Constant => ReviewTokenKind::Constant,
        TokenKind::Receiver => ReviewTokenKind::Receiver,
        TokenKind::Attribute => ReviewTokenKind::Attribute,
        TokenKind::Tag => ReviewTokenKind::Tag,
        TokenKind::Escape => ReviewTokenKind::Escape,
        TokenKind::Operator => ReviewTokenKind::Operator,
        TokenKind::Punctuation => ReviewTokenKind::Punctuation,
        TokenKind::Inserted => ReviewTokenKind::Inserted,
        TokenKind::Deleted => ReviewTokenKind::Deleted,
    }
}

/// Whole files' highlighting kept by object id, the least recently used
/// going first once the whole is over [`CACHE_BYTES`].
#[derive(Default)]
struct Cache {
    entries: HashMap<Key, Kept>,
    /// Each entry by when it was last used, oldest first.
    used: BTreeMap<u64, Key>,
    bytes: usize,
    clock: u64,
}

struct Kept {
    body: Arc<Body>,
    used: u64,
    bytes: usize,
}

impl Cache {
    fn get(&mut self, key: &Key) -> Option<Arc<Body>> {
        self.clock += 1;
        let kept = self.entries.get_mut(key)?;
        self.used.remove(&kept.used);
        kept.used = self.clock;
        self.used.insert(self.clock, key.clone());
        Some(kept.body.clone())
    }

    fn put(&mut self, key: Key, body: Arc<Body>) {
        self.clock += 1;
        let bytes = body.bytes() + key.blob.len() + size_of::<Kept>();
        if let Some(old) = self.entries.remove(&key) {
            self.used.remove(&old.used);
            self.bytes -= old.bytes;
        }
        while self.bytes + bytes > CACHE_BYTES {
            let Some((_, oldest)) = self.used.pop_first() else {
                break;
            };
            if let Some(gone) = self.entries.remove(&oldest) {
                self.bytes -= gone.bytes;
            }
        }
        self.used.insert(self.clock, key.clone());
        self.entries.insert(
            key,
            Kept {
                body,
                used: self.clock,
                bytes,
            },
        );
        self.bytes += bytes;
    }
}

fn cache() -> MutexGuard<'static, Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(lines: usize) -> Arc<Body> {
        let runs: Vec<ReviewRun> = (0..lines)
            .map(|_| ReviewRun {
                kind: ReviewTokenKind::Keyword as i32,
                len: 2,
            })
            .collect();
        let line_starts: Vec<u32> = (0..=lines).map(|i| i as u32).collect();
        Arc::new(Body::Code {
            runs: runs.into_boxed_slice(),
            line_starts: line_starts.into_boxed_slice(),
            text: Box::default(),
            definitions: Definitions::default(),
        })
    }

    fn key(blob: &str) -> Key {
        Key::of(blob, "a.rs")
    }

    #[test]
    fn the_cache_lets_the_least_recently_used_go_past_its_bound() {
        let mut cache = Cache::default();
        // Each takes a little over a tenth of the bound.
        let lines = CACHE_BYTES / 10 / (size_of::<u32>() + size_of::<ReviewRun>());
        for n in 0..12 {
            cache.put(key(&format!("{n:02}")), code(lines));
            assert!(cache.bytes <= CACHE_BYTES, "{} bytes kept", cache.bytes);
        }
        assert!(cache.get(&key("00")).is_none(), "the first went");
        assert!(cache.get(&key("11")).is_some(), "the last stays");
        // Within the bound, nothing goes.
        let mut small = Cache::default();
        small.put(key("a"), code(1));
        small.put(key("b"), code(1));
        assert!(small.get(&key("a")).is_some());
        assert_eq!(small.entries.len(), 2);
    }

    #[test]
    fn a_body_over_the_bound_evicts_the_oldest_first() {
        let mut cache = Cache::default();
        // Each takes a little over a third of the bound.
        let lines = CACHE_BYTES / 3 / (size_of::<u32>() + size_of::<ReviewRun>());
        cache.put(key("a"), code(lines));
        cache.put(key("b"), code(lines));
        // Using a makes b the oldest.
        assert!(cache.get(&key("a")).is_some());
        cache.put(key("c"), code(lines));
        assert!(cache.bytes <= CACHE_BYTES, "{} bytes kept", cache.bytes);
        assert!(cache.get(&key("a")).is_some());
        assert!(cache.get(&key("b")).is_none(), "b went first");
        assert!(cache.get(&key("c")).is_some());
    }

    #[test]
    fn one_object_at_two_paths_is_kept_twice_by_language() {
        assert_ne!(Key::of("abc", "x.rs"), Key::of("abc", "x.py"));
        assert_eq!(Key::of("abc", "x.rs"), Key::of("abc", "y/z.rs"));
    }

    #[test]
    fn a_file_too_large_or_not_text_is_never_highlighted() {
        let before = files_highlighted();
        let large = vec![b'a'; git_facts::LARGE_FILE_BYTES as usize + 1];
        assert!(matches!(highlighted("big.rs", &large), Body::Unshown));
        assert!(matches!(highlighted("x.bin", b"\0\x01\x02"), Body::Unshown));
        let body = highlighted("a.rs", b"/* one\ntwo */ fn x() {}\n");
        let line1 = body.line_runs(1).expect("text is highlighted");
        assert!(files_highlighted() > before);
        // The second line starts inside a block comment, and is coloured so.
        assert_eq!(line1[0].kind, ReviewTokenKind::Comment as i32);
        assert_eq!(line1.iter().map(|run| run.len).sum::<u32>(), 16);
    }

    #[test]
    fn runs_that_do_not_cover_the_line_are_dropped() {
        let body = code(2);
        assert_eq!(runs_of(Some(&body), 1, "fn").len(), 1);
        assert!(runs_of(Some(&body), 1, "fn x").is_empty());
        assert!(runs_of(Some(&body), 3, "fn").is_empty());
        assert!(runs_of(Some(&body), 0, "fn").is_empty());
        assert!(runs_of(None, 1, "fn").is_empty());
    }

    fn git(cwd: &std::path::Path, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=amux",
                "-c",
                "user.email=amux@example.invalid",
            ])
            .args(["-c", "commit.gpgsign=false", "-c", "core.fsmonitor=false"])
            .args(args)
            .current_dir(cwd)
            .output()
            .expect("git runs");
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    /// A repository with `before` committed, then `after`: both commits.
    fn two_commits(
        dir: &std::path::Path,
        path: &str,
        before: &str,
        after: &str,
    ) -> (Repo, String, String) {
        git(dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join(path), before).unwrap();
        git(dir, &["add", "."]);
        git(dir, &["commit", "-q", "-m", "before"]);
        let from = git(dir, &["rev-parse", "HEAD"]);
        std::fs::write(dir.join(path), after).unwrap();
        git(dir, &["commit", "-q", "--allow-empty", "-am", "after"]);
        let to = git(dir, &["rev-parse", "HEAD"]);
        let repo = Repo {
            cwd: dir.to_owned(),
            store: ObjectStore::at(dir.join("no-store")),
        };
        (repo, from, to)
    }

    fn anchor(commit: &str, path: &str, start: u32, end: u32) -> ReviewAnchor {
        ReviewAnchor {
            commit: commit.to_owned(),
            path: path.to_owned(),
            lines: Some(wire::ReviewLineRange { start, end }),
        }
    }

    fn shown(lines: &[ReviewLine]) -> Vec<(char, u32, u32, &str)> {
        lines
            .iter()
            .map(|line| {
                let mark = match line.kind() {
                    ReviewLineKind::Added => '+',
                    ReviewLineKind::Removed => '-',
                    ReviewLineKind::Context => ' ',
                    ReviewLineKind::Unspecified => '?',
                };
                (mark, line.old_line, line.new_line, line.text.as_str())
            })
            .collect()
    }

    const BEFORE: &str = "impl Store {\n    fn open() {\n        let a = 1;\n        let b = 2;\n        let c = 3;\n        let d = 4;\n    }\n}\n";
    const AFTER: &str = "impl Store {\n    fn open() {\n        let a = 1;\n        let b = 2;\n        let c = 3;\n        let d = 40;\n        let e = 5;\n    }\n}\n";

    #[tokio::test]
    async fn a_snippet_holds_the_lines_and_three_above_in_diff_form_with_its_scope() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, from, to) = two_commits(dir.path(), "a.rs", BEFORE, AFTER);

        // On the snapshot's lines 6 and 7, compared with the base.
        let (lines, scope) = cut(&repo, &from, &to, &anchor(&to, "a.rs", 6, 7), 6, 7)
            .await
            .unwrap();
        assert_eq!(
            shown(&lines),
            [
                (' ', 3, 3, "        let a = 1;"),
                (' ', 4, 4, "        let b = 2;"),
                (' ', 5, 5, "        let c = 3;"),
                ('-', 6, 0, "        let d = 4;"),
                ('+', 0, 6, "        let d = 40;"),
                ('+', 0, 7, "        let e = 5;"),
            ]
        );
        // Highlighted from the whole file: `let` is a keyword on every side.
        for line in &lines {
            assert!(
                line.runs
                    .iter()
                    .any(|run| run.kind() == ReviewTokenKind::Keyword),
                "{line:?}"
            );
        }
        let labels: Vec<(&str, Option<u32>)> = scope
            .iter()
            .map(|definition| (definition.label.as_str(), definition.parent))
            .collect();
        assert_eq!(labels, [("impl Store", None), ("fn open", Some(0))]);
        assert_eq!((scope[1].start_line, scope[1].end_line), (2, 8));

        // On the base's removed line 6: the old side, scoped in the base.
        let (lines, scope) = cut(&repo, &from, &to, &anchor(&from, "a.rs", 6, 6), 6, 6)
            .await
            .unwrap();
        assert_eq!(
            shown(&lines),
            [
                (' ', 3, 3, "        let a = 1;"),
                (' ', 4, 4, "        let b = 2;"),
                (' ', 5, 5, "        let c = 3;"),
                ('-', 6, 0, "        let d = 4;"),
            ]
        );
        assert_eq!((scope[1].start_line, scope[1].end_line), (2, 7));

        // Near the top there are fewer lines above.
        let (lines, _) = cut(&repo, &from, &to, &anchor(&to, "a.rs", 2, 2), 2, 2)
            .await
            .unwrap();
        assert_eq!(
            shown(&lines),
            [(' ', 1, 1, "impl Store {"), (' ', 2, 2, "    fn open() {")]
        );
    }

    #[tokio::test]
    async fn a_snippet_of_an_unchanged_file_is_context_and_a_long_one_is_cut_in_the_middle() {
        let dir = tempfile::tempdir().unwrap();
        let long: String = (1..=100).map(|n| format!("line {n}\n")).collect();
        let (repo, from, to) = two_commits(dir.path(), "notes.txt", &long, &long);
        std::fs::write(dir.path().join("other.txt"), "x\n").unwrap();

        let (lines, scope) = cut(&repo, &from, &to, &anchor(&to, "notes.txt", 10, 90), 10, 90)
            .await
            .unwrap();
        assert!(scope.is_empty(), "plain text has no definitions");
        assert_eq!(lines.len(), MOST_SNIPPET_LINES);
        assert_eq!(shown(&lines[..1]), [(' ', 7, 7, "line 7")]);
        assert_eq!(shown(&lines[30..31]), [('?', 0, 0, ELIDED)]);
        assert_eq!(shown(&lines[29..30]), [(' ', 36, 36, "line 36")]);
        assert_eq!(shown(&lines[59..]), [(' ', 90, 90, "line 90")]);
    }

    #[test]
    fn the_outline_keeps_a_definition_deleted_whole() {
        let new = "impl Store {\n    fn open() {}\n}\n";
        let old = "impl Store {\n    fn open() {}\n    fn close() {}\n}\n";
        let new = Definitions::of(new, Some(Language::Rust));
        let old = Definitions::of(old, Some(Language::Rust));
        let outline = outline(
            &new,
            &[highlight::LineRange::line(2)],
            &old,
            &[highlight::LineRange::line(3)],
        );
        let entries: Vec<(&str, Option<u32>, u32, u32)> = outline
            .iter()
            .map(|entry| {
                let definition = entry.definition.as_ref().unwrap();
                let label = definition.label.as_str();
                (label, definition.parent, entry.added, entry.removed)
            })
            .collect();
        assert_eq!(
            entries,
            [
                ("impl Store", None, 1, 1),
                ("fn open", Some(0), 1, 0),
                ("fn close", Some(0), 0, 1)
            ]
        );
    }

    /// `count` numbered statements, with `edited` ones changed.
    fn statements(count: u32, edited: &[u32]) -> String {
        (1..=count)
            .map(|n| match edited.contains(&n) {
                true => format!("    changed({n});\n"),
                false => format!("    step({n});\n"),
            })
            .collect()
    }

    /// The first and last line of the snapshot of each stretch a page first
    /// shows of a file that went from `before` to `after`.
    async fn first_shown(before: &str, after: &str) -> Vec<(u32, u32)> {
        let dir = tempfile::tempdir().unwrap();
        let (repo, from, to) = two_commits(dir.path(), "a.rs", before, after);
        let hunks = compare::hunks(&repo.cwd, &repo.store, &from, &to, &["a.rs"], HUNK_CONTEXT)
            .await
            .unwrap();
        let wanted = [&hunks[0].old_blob, &hunks[0].new_blob]
            .into_iter()
            .flatten()
            .map(|blob| (blob.clone(), "a.rs".to_owned()))
            .collect();
        let found = bodies(&repo, wanted).await.unwrap();
        let mut diff = ReviewFileDiff::default();
        fill(&mut diff, &hunks[0], &found);
        diff.hunks
            .iter()
            .map(|hunk| {
                let numbers = || {
                    hunk.lines
                        .iter()
                        .map(|line| line.new_line)
                        .filter(|n| *n > 0)
                };
                (numbers().min().unwrap(), numbers().max().unwrap())
            })
            .collect()
    }

    /// A change near the start of its function is shown from there, and one
    /// near its end to there; one further in keeps to its few lines around.
    #[tokio::test]
    async fn a_change_near_either_end_of_its_function_is_shown_to_that_end() {
        let file = |edited: &[u32]| {
            let blank = "\n".repeat(30);
            let body = statements(60, edited);
            format!("{blank}fn long() {{\n{body}}}\n{blank}")
        };
        // The function's own lines are 31 to 92; statement n is on 31 + n.
        for (edited, shown) in [
            // Three lines of context reach statement 10, ten lines under the
            // start, which is then the first line shown.
            (13, (31, 47)),
            (14, (42, 48)),
            (47, (75, 81)),
            // Context to statement 51 leaves ten to the closing brace.
            (48, (76, 92)),
        ] {
            assert_eq!(
                first_shown(&file(&[]), &file(&[edited])).await,
                [shown],
                "statement {edited}"
            );
        }
        // Under a comment too long to show, it is shown from its own line.
        let documented = |edited: &[u32]| {
            let comment = "/// Words.\n".repeat(30);
            format!("{comment}fn long() {{\n{}}}\n", statements(60, edited))
        };
        assert_eq!(
            first_shown(&documented(&[]), &documented(&[13])).await,
            [(31, 47)]
        );
        let short = documented(&[]).replacen(&"/// Words.\n".repeat(27), &"\n".repeat(27), 1);
        assert_eq!(
            first_shown(&short, &short.replace("step(10)", "changed(10)")).await,
            [(28, 44)]
        );
    }

    /// Fewer than ten unchanged lines are never hidden: not between two
    /// changes, nor at either end of the file.
    #[tokio::test]
    async fn fewer_than_ten_lines_are_never_hidden() {
        let text = |edited: &[u32]| statements(100, edited);
        for (edited, shown) in [
            // Nine lines between the two stretches, and then ten.
            (vec![40, 56], vec![(37, 59)]),
            (vec![40, 57], vec![(37, 43), (54, 60)]),
            // Nine lines above the first stretch, and then ten.
            (vec![13], vec![(1, 16)]),
            (vec![14], vec![(11, 17)]),
            // The same below the last.
            (vec![88], vec![(85, 100)]),
            (vec![87], vec![(84, 90)]),
        ] {
            assert_eq!(
                first_shown(&text(&[]), &text(&edited)).await,
                shown,
                "{edited:?}"
            );
        }
    }
}

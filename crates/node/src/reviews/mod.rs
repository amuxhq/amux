//! Reviews on the agent's host: a person's review of one of
//! this host's agents' working trees, round by round. Opening it takes a
//! snapshot when the tree has moved and no drafts wait, and answers what the
//! snapshot holds; editing puts, deletes and discards comments, or starts the
//! review over. The rows are the core's, written through it; the snapshots
//! are git's, in a store in the agent's directory.
//!
//! Only a person reaches these, for an own agent: each call checks both
//! before anything else.
//!
//! One call at a time works on an agent's review. A second Open waits for
//! the first and then finds the tree as the first's snapshot left it, so two
//! opens at once take one snapshot, and an edit never lands between a
//! refresh reading the drafts and moving them.

pub(crate) mod files;
mod place;

use std::collections::{BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::{Duration, SystemTime};

use daemon_core::payload::{CallError, ClientRequest, Response};
use daemon_core::reviews::{Change, Put, Refusal, Write, Written};
pub use files::get_files;
use git_facts::compare::{self, CompareError, Shown};
use git_facts::objects::ObjectStore;
use git_facts::snapshot::{self, Limits};
use git_facts::{GitError, UsedBase};
use highlight::Language;
use prost::Message as _;
use store::AgentRow;
use store::reviews::{Review, Taken};
use wire::{
    ChangedFile, EditReviewRequest, EditReviewResponse, Error, ErrorCode, FileFlag, FileStatus,
    OpenReviewRequest, OpenReviewResponse, ReviewAnchor, ReviewComment, ReviewLineRange,
    ReviewRound, ReviewSummary, review_edit,
};

use self::place::{Maps, Views};
use crate::api::Caller;
use crate::changes::own_agent;
use crate::grpc::wire_error as refused;
use crate::handle::Host;
use crate::runtime::{AgentId, core_agent};
use crate::spec;

/// The most comments a review holds, drafts and sent together: far past
/// what a person writes on one change, and short of a summary too large to
/// carry.
pub(crate) const MAX_COMMENTS: usize = 500;

/// The most bytes of words one comment holds.
pub(crate) const MAX_WORDS: usize = 16 * 1024;

/// The most bytes a review's comments take encoded, words, snippets and
/// scopes together: what keeps a summary well inside one message a channel
/// carries, whatever the comments hold. Checked before an edit is made.
pub(crate) const MAX_COMMENT_BYTES: usize = 4 << 20;

/// The most bytes a client's id for a comment takes; clients make UUIDs.
const MAX_COMMENT_ID: usize = 64;

/// The agent whose review a person asks for, one of this host's own:
/// refused for an agent, for an agent this host only holds a copy of, and
/// for a provider's subagent.
async fn reviewed(host: &impl Host, caller: &Caller, agent: &[u8]) -> Result<AgentRow, Error> {
    if let Caller::Agent { .. } = caller {
        return Err(refused(
            ErrorCode::PermissionDenied,
            "reviews are written by people",
        ));
    }
    let row = own_agent(host, agent).await?;
    // A provider's subagent works in its parent's folder, so its changes
    // are its parent's review's. It has no directory of its own either:
    // the daemon's startup sweep counts none for it and removes one made
    // under its id, which would strand the review's rows.
    if row.native.is_some() {
        return Err(refused(
            ErrorCode::FailedPrecondition,
            "a provider's subagent works in its parent's folder, so its changes are in its parent's review",
        ));
    }
    Ok(row)
}

/// ReviewService.OpenReview: an agent's review as a person opens it.
pub async fn open(
    host: &impl Host,
    caller: &Caller,
    request: OpenReviewRequest,
) -> Result<OpenReviewResponse, Error> {
    let row = reviewed(host, caller, &request.agent_id).await?;
    let review = opened(host, row, request).await?;
    Ok(OpenReviewResponse {
        review: Some(review),
    })
}

async fn opened(
    host: &impl Host,
    row: AgentRow,
    request: OpenReviewRequest,
) -> Result<ReviewSummary, Error> {
    if request.base_branch.as_deref() == Some("") {
        return Err(refused(
            ErrorCode::InvalidArgument,
            "a base branch to compare with has a name",
        ));
    }
    if request.read_only {
        if request.base_branch.is_some() || request.refresh {
            return Err(refused(
                ErrorCode::InvalidArgument,
                "a read-only open neither picks a base nor refreshes",
            ));
        }
        return read_only(host, &row).await;
    }
    let tree = Tree::of(host, &row).await?;
    let turn = tree.turn();
    let _turn = turn.lock().await;
    let review = tree.review(host).await?;

    let mut changes = Vec::new();
    let (chosen, began_at, known_head) = match &review {
        None => {
            let head = tree.head().await?;
            changes.push(Change::Begin {
                review: host.new_id().as_bytes().to_vec(),
                base_branch: request.base_branch.clone().unwrap_or_default(),
                began_at: head.clone().unwrap_or_default(),
                common_dir: tree.common_dir.clone(),
            });
            (request.base_branch.clone(), head.clone(), Some(head))
        }
        Some(review) => {
            if let Some(branch) = &request.base_branch
                && *branch != review.base_branch
            {
                changes.push(Change::Base {
                    base_branch: branch.clone(),
                });
            }
            let chosen = request
                .base_branch
                .clone()
                .or_else(|| Some(review.base_branch.clone()).filter(|branch| !branch.is_empty()));
            let began_at = Some(review.began_at.clone()).filter(|commit| !commit.is_empty());
            (chosen, began_at, None)
        }
    };
    // The base is found anew only here, when a person opens the review: a
    // snapshot taken now records it, and the latest is compared against it
    // from now on. Every other read uses what a snapshot recorded.
    // Checking whether the tree moved since `latest` is independent of
    // resolving the base, so both run together.
    let latest = review.as_ref().and_then(Review::latest).cloned();
    let drafts = review.as_ref().map_or(0, |review| review.drafts().count());
    let (base, moved) = tokio::try_join!(
        base(
            host,
            tree.agent,
            &tree.root,
            known_head.as_ref().map(|head| head.as_deref()),
            chosen.as_deref(),
            began_at.as_deref(),
        ),
        async {
            match &latest {
                Some(latest) => snapshot::moved(
                    &tree.root,
                    &tree.store,
                    &Limits::default(),
                    &latest.commit,
                    &latest.omitted,
                )
                .await
                .map_err(git_refused),
                None => Ok(true),
            }
        },
    )?;
    let take = latest.is_none() || (moved && (drafts == 0 || request.refresh));
    let mut moved_drafts = 0;
    if take {
        tree.make_folder()?;
        let taken_at = SystemTime::UNIX_EPOCH
            + Duration::from_millis(u64::try_from(host.now_ms()).unwrap_or(0));
        let taken = snapshot::take(&tree.root, &tree.store, &Limits::default(), taken_at)
            .await
            .map_err(git_refused)?;
        let onto = taken.commit.clone();
        changes.push(Change::Snapshot {
            commit: taken.commit,
            base_commit: base.commit.clone(),
            base_name: base.branch.clone(),
            omitted: taken.omitted,
            merging: taken.merging,
        });
        if let (Some(review), Some(latest)) = (&review, &latest)
            && drafts > 0
        {
            let maps = Maps::read(
                &tree.root,
                &tree.store,
                &onto,
                review.drafts().map(|draft| &draft.anchor),
            )
            .await
            .map_err(compare_refused)?;
            let compared = compared(review, &base.commit);
            let moving = place::moved_drafts(review, &latest.commit, &onto, &compared, &maps);
            moved_drafts = moving.len() as u32;
            if !moving.is_empty() {
                changes.push(Change::DraftsMoved { drafts: moving });
            }
        }
        // A file marked read is read as long as it stays as it was then.
        if let Some(review) = &review
            && !review.read_files.is_empty()
        {
            let paths: Vec<&str> = review.read_files.keys().map(String::as_str).collect();
            let now = tree.contents(&onto, &paths).await?;
            changes.extend(
                review
                    .read_files
                    .iter()
                    .filter(|(path, read)| now.get(path.as_str()) != Some(read))
                    .map(|(path, _)| Change::Mark {
                        path: path.clone(),
                        content: None,
                    }),
            );
        }
    } else if let Some(latest) = &latest {
        changes.push(Change::Rebased {
            snapshot: latest.commit.clone(),
            base_commit: base.commit.clone(),
            base_name: base.branch.clone(),
        });
        // Waiting drafts keep the page on their snapshot; the row says
        // the tree has moved under it.
        let told = row.review.clone().is_some_and(|entry| entry.moved);
        if told != moved {
            changes.push(Change::Moved {
                snapshot: latest.commit.clone(),
                moved,
            });
        }
    }

    let (review, entry) = match changes.is_empty() {
        true => (review, row.review.clone()),
        false => {
            let written = write(host, tree.agent, changes).await?;
            (written.review, written.entry)
        }
    };
    let review = review.ok_or_else(|| {
        refused(
            ErrorCode::Aborted,
            "the review was started over while it was opened",
        )
    })?;
    let counter = counter_of(entry.as_ref(), &review);
    let summary = if take {
        let (_, summary) = tokio::join!(
            tree.drop_unkept(&review),
            summary(&tree, &review, moved && !take, moved_drafts),
        );
        summary
    } else {
        summary(&tree, &review, moved && !take, moved_drafts).await
    };
    summary.map(|summary| ReviewSummary { counter, ..summary })
}

/// The counter of the row's `entry` that `review`, as read, covers at
/// least: the entry a write left, or one read before the review was. None
/// when the entry is of another review.
fn counter_of(entry: Option<&wire::AgentReview>, review: &Review) -> Option<u64> {
    entry
        .filter(|entry| entry.review_id == review.id)
        .map(|entry| entry.counter)
}

/// A read-only Open: the review as it stands, changing nothing, and an
/// empty summary for an agent with none. It waits for no other call on the
/// review, so a client following the row is never held behind a snapshot
/// another is taking; what it reads is one store read, whole. The base is
/// named as it was when the snapshot was shown against it, so a base
/// branch deleted or rewritten since never stops the review being read.
async fn read_only(host: &impl Host, row: &AgentRow) -> Result<ReviewSummary, Error> {
    let tree = Tree::of(host, row).await?;
    let Some(review) = tree.review(host).await? else {
        return Ok(tree.empty());
    };
    if review.latest().is_none() {
        return Ok(tree.empty());
    }
    let stale = row.review.clone().is_some_and(|entry| entry.moved);
    let counter = counter_of(row.review.as_ref(), &review);
    let summary = summary(&tree, &review, stale, 0).await?;
    Ok(ReviewSummary { counter, ..summary })
}

/// ReviewService.EditReview: a person's edits to an agent's review, all of
/// them or none.
pub async fn edit(
    host: &impl Host,
    caller: &Caller,
    request: EditReviewRequest,
) -> Result<EditReviewResponse, Error> {
    let row = reviewed(host, caller, &request.agent_id).await?;
    let review = edited(host, row, request).await?;
    Ok(EditReviewResponse {
        review: Some(review),
    })
}

async fn edited(
    host: &impl Host,
    row: AgentRow,
    request: EditReviewRequest,
) -> Result<ReviewSummary, Error> {
    let tree = Tree::of(host, &row).await?;
    let turn = tree.turn();
    let _turn = turn.lock().await;
    let Some(review) = tree.review(host).await? else {
        return without_review(&tree, &request);
    };
    let Some(latest) = review.latest().map(|latest| latest.commit.clone()) else {
        return Err(refused(ErrorCode::Internal, "the review holds no snapshot"));
    };
    let handed = handed_out(&review);

    // Every edit is checked, and what the review would hold counted,
    // before any snippet is read.
    let mut held: BTreeSet<&[u8]> = review
        .comments
        .iter()
        .map(|comment| comment.id.as_slice())
        .collect();
    let mut drafts: BTreeSet<&[u8]> = review
        .drafts()
        .map(|comment| comment.id.as_slice())
        .collect();
    let mut started_over = false;
    for edit in &request.edits {
        match &edit.of {
            None => {
                return Err(refused(
                    ErrorCode::InvalidArgument,
                    "an edit says what it does",
                ));
            }
            Some(review_edit::Of::Put(put)) => {
                let anchor = checked(&put.id, put.anchor.as_ref(), &put.text)?;
                let unmoved = review
                    .comments
                    .iter()
                    .any(|comment| comment.id == put.id && same_anchor(&comment.anchor, anchor));
                if !unmoved && !handed.contains(anchor.commit.as_str()) {
                    return Err(refused(
                        ErrorCode::FailedPrecondition,
                        "the comment's lines are in a commit the review no longer shows; \
                         open the review again",
                    ));
                }
                if held.insert(&put.id) {
                    drafts.insert(&put.id);
                }
            }
            Some(review_edit::Of::Delete(comment)) => {
                held.remove(comment.as_slice());
                drafts.remove(comment.as_slice());
            }
            Some(review_edit::Of::DiscardDrafts(_)) => {
                for draft in std::mem::take(&mut drafts) {
                    held.remove(draft);
                }
            }
            Some(review_edit::Of::StartOver(_)) => {
                held.clear();
                drafts.clear();
                started_over = true;
            }
            Some(review_edit::Of::Mark(mark)) => {
                if mark.path.is_empty() {
                    return Err(refused(
                        ErrorCode::InvalidArgument,
                        "a mark names the file it is on",
                    ));
                }
                if mark.read && review.snapshot(&mark.snapshot).is_none() {
                    return Err(refused(
                        ErrorCode::FailedPrecondition,
                        "the file was read at a snapshot the review no longer keeps; \
                         open the review again",
                    ));
                }
            }
        }
    }
    if held.len() > MAX_COMMENTS {
        return Err(too_much(format!(
            "a review holds at most {MAX_COMMENTS} comments"
        )));
    }

    let held: BTreeSet<Vec<u8>> = held.into_iter().map(<[u8]>::to_vec).collect();
    let mut changes = Vec::with_capacity(request.edits.len());
    // What each comment the review would hold takes, by id: the review's
    // own, replaced by each put as it comes.
    let mut sizes: HashMap<Vec<u8>, usize> = review
        .comments
        .iter()
        .map(|comment| {
            (
                comment.id.clone(),
                comment_bytes(&comment.text, &comment.snippet, &comment.scope),
            )
        })
        .collect();
    for of in request.edits.into_iter().filter_map(|edit| edit.of) {
        changes.push(match of {
            review_edit::Of::Put(put) => {
                let anchor = put.anchor.unwrap_or_default();
                // Words changed on lines already read keep what was read.
                let unmoved = review
                    .comments
                    .iter()
                    .find(|comment| comment.id == put.id && same_anchor(&comment.anchor, &anchor));
                let (snippet, scope) = match unmoved {
                    Some(comment) => (comment.snippet.clone(), comment.scope.clone()),
                    None => files::snippet(host, &row, &review, &anchor).await?,
                };
                sizes.insert(put.id.clone(), comment_bytes(&put.text, &snippet, &scope));
                Change::Put(Box::new(Put {
                    comment: put.id,
                    anchor: core_anchor(&anchor),
                    text: put.text,
                    snippet,
                    scope,
                }))
            }
            review_edit::Of::Delete(comment) => {
                sizes.remove(&comment);
                Change::Delete { comment }
            }
            review_edit::Of::DiscardDrafts(_) => {
                sizes.retain(|id, _| !review.drafts().any(|draft| draft.id == *id));
                Change::DiscardDrafts
            }
            review_edit::Of::StartOver(_) => {
                sizes.clear();
                Change::StartOver
            }
            review_edit::Of::Mark(mark) if mark.read => {
                let read = tree.content(&mark.snapshot, &mark.path).await?;
                // A file that changed between the snapshot it was read at and
                // the latest is not read there.
                if mark.snapshot != latest && tree.content(&latest, &mark.path).await? != read {
                    continue;
                }
                Change::Mark {
                    path: mark.path,
                    content: Some(read),
                }
            }
            review_edit::Of::Mark(mark) => Change::Mark {
                path: mark.path,
                content: None,
            },
        });
    }
    let total: usize = sizes
        .iter()
        .filter(|(id, _)| held.contains(*id))
        .map(|(_, bytes)| bytes)
        .sum();
    if total > MAX_COMMENT_BYTES {
        return Err(too_much(format!(
            "a review's comments take at most {} MiB, their code with them",
            MAX_COMMENT_BYTES >> 20
        )));
    }

    let written = match changes.is_empty() {
        true => None,
        false => Some(write(host, tree.agent, changes).await?),
    };
    let (review, entry) = match written {
        Some(written) => (written.review, written.entry),
        None => (Some(review), row.review.clone()),
    };
    let Some(review) = review else {
        if started_over {
            tree.remove_store();
        }
        return Ok(tree.empty());
    };
    // The turn-end check keeps the row's word on whether the tree moved;
    // an edit does not look again, nor at the base branch: what the edit
    // made is answered from the store alone, so a save that landed is
    // never reported failed.
    let counter = counter_of(entry.as_ref(), &review);
    let stale = entry.is_some_and(|entry| entry.moved);
    let summary = summary(&tree, &review, stale, 0).await?;
    Ok(ReviewSummary { counter, ..summary })
}

/// What one comment takes in a summary, encoded.
fn comment_bytes(
    text: &str,
    snippet: &[wire::ReviewLine],
    scope: &[wire::ReviewDefinition],
) -> usize {
    text.len()
        + snippet
            .iter()
            .map(|line| line.encoded_len() + 2)
            .sum::<usize>()
        + scope
            .iter()
            .map(|definition| definition.encoded_len() + 2)
            .sum::<usize>()
        + MAX_COMMENT_ID
}

/// An Edit of an agent with no review: deleting and discarding find
/// nothing to remove, starting over has nothing to start over, and a
/// comment or a mark has no review to go in.
fn without_review(tree: &Tree, request: &EditReviewRequest) -> Result<ReviewSummary, Error> {
    let puts = request.edits.iter().any(|edit| {
        matches!(
            &edit.of,
            Some(review_edit::Of::Put(_) | review_edit::Of::Mark(_))
        )
    });
    if puts {
        return Err(refused(
            ErrorCode::FailedPrecondition,
            "the agent has no review yet; open it first",
        ));
    }
    if request
        .edits
        .iter()
        .any(|edit| matches!(edit.of, Some(review_edit::Of::StartOver(_))))
    {
        tree.remove_store();
    }
    Ok(tree.empty())
}

/// The anchor of a comment a client puts, checked: an id within bounds,
/// words within bounds, a path, and lines from 1 or the whole file.
fn checked<'a>(
    id: &[u8],
    anchor: Option<&'a ReviewAnchor>,
    text: &str,
) -> Result<&'a ReviewAnchor, Error> {
    let invalid = |words: String| Err(refused(ErrorCode::InvalidArgument, words));
    if id.is_empty() || id.len() > MAX_COMMENT_ID {
        return invalid(format!(
            "a comment's id is 1 to {MAX_COMMENT_ID} bytes long"
        ));
    }
    // A cap, answered as every cap on what a review holds is.
    if text.len() > MAX_WORDS {
        return Err(too_much(format!(
            "a comment holds at most {MAX_WORDS} bytes of words"
        )));
    }
    let Some(anchor) = anchor.filter(|anchor| !anchor.commit.is_empty() && !anchor.path.is_empty())
    else {
        return invalid("a comment names the commit and file its lines are in".to_owned());
    };
    let lines = anchor.lines.unwrap_or_default();
    if lines.start == 0 && lines.end != 0 {
        return invalid("a comment's lines start from line 1, or are the whole file".to_owned());
    }
    if lines.start > 0 && lines.end != 0 && lines.end < lines.start {
        return invalid("a comment's lines end where they start or after".to_owned());
    }
    Ok(anchor)
}

/// A cap on what a review holds was reached.
fn too_much(words: String) -> Error {
    refused(ErrorCode::ResourceExhausted, words)
}

fn core_anchor(anchor: &ReviewAnchor) -> daemon_core::reviews::Anchor {
    let lines = anchor.lines.unwrap_or_default();
    daemon_core::reviews::Anchor {
        commit: anchor.commit.clone(),
        path: anchor.path.clone(),
        start: lines.start,
        end: match lines.start {
            0 => 0,
            start => lines.end.max(start),
        },
    }
}

fn same_anchor(stored: &store::reviews::Anchor, anchor: &ReviewAnchor) -> bool {
    let anchor = core_anchor(anchor);
    stored.commit == anchor.commit
        && stored.path == anchor.path
        && stored.start == anchor.start
        && stored.end == anchor.end
}

/// Every commit the review has handed a client lines of: each snapshot it
/// keeps, and every base commit each has been shown against. A comment is
/// put on one of these; GetFiles diffs between them.
fn handed_out(review: &Review) -> BTreeSet<&str> {
    review
        .snapshots
        .iter()
        .flat_map(|taken| {
            std::iter::once(taken.commit.as_str())
                .chain(std::iter::once(taken.base_commit.as_str()))
                .chain(taken.bases.iter().map(String::as_str))
        })
        .collect()
}

/// The commits a view of `review`'s latest snapshot compares it against:
/// `base`, the commit its all changes run from, and the last round's
/// snapshot for what changed since it.
fn compared<'a>(review: &'a Review, base: &'a str) -> Vec<&'a str> {
    std::iter::once(base)
        .chain(review.rounds.last().map(|round| round.snapshot.as_str()))
        .collect()
}

/// The last round as since-last compares against it: its snapshot and the
/// base that snapshot ran from.
fn last_shown(review: &Review) -> Option<Shown<'_>> {
    review.rounds.last().map(|round| Shown {
        base: &round.base_commit,
        snapshot: &round.snapshot,
    })
}

/// The review as of its latest snapshot, its comments placed there, its
/// base named as it was found with the base commit.
async fn summary(
    tree: &Tree,
    review: &Review,
    stale: bool,
    moved_drafts: u32,
) -> Result<ReviewSummary, Error> {
    let latest = review
        .latest()
        .ok_or_else(|| refused(ErrorCode::Internal, "the review holds no snapshot"))?;
    let snapshot = latest.commit.as_str();
    let (root, store) = (tree.root.as_path(), &tree.store);

    let (wire_files, index, maps) = tokio::join!(
        listed(root, store, latest, &latest.base_commit),
        tree.index_of(snapshot),
        Maps::read(
            root,
            store,
            snapshot,
            review.comments.iter().map(|comment| &comment.anchor),
        ),
    );
    let wire_files = wire_files?;
    let maps = maps.map_err(compare_refused)?;
    let since_last = match last_shown(review) {
        Some(last) => {
            let now = Shown {
                base: &latest.base_commit,
                snapshot: &latest.commit,
            };
            match listed_since(root, store, last, now, &latest.omitted, &wire_files).await {
                Ok(since) => since,
                // The last round's snapshot can no longer be read: nothing
                // is said of what changed since it.
                Err(error) if error.code == ErrorCode::DataLoss as i32 => Vec::new(),
                Err(error) => return Err(error),
            }
        }
        None => Vec::new(),
    };

    let compared = compared(review, &latest.base_commit);
    let views = Views {
        target: snapshot,
        compared: &compared,
    };
    let comments = review
        .comments
        .iter()
        .zip(place::placements(review, &views, &maps))
        .map(|(comment, placement)| ReviewComment {
            id: comment.id.clone(),
            anchor: Some(ReviewAnchor {
                commit: comment.anchor.commit.clone(),
                path: comment.anchor.path.clone(),
                lines: Some(ReviewLineRange {
                    start: comment.anchor.start,
                    end: comment.anchor.end,
                }),
            }),
            text: comment.text.clone(),
            snippet: comment.snippet.clone(),
            scope: comment.scope.clone(),
            round: comment.round,
            placement: Some(placement),
            revision: comment.revision,
            sent_revision: comment.sent_revision,
        })
        .collect();

    let read_files = wire_files
        .iter()
        .chain(&since_last)
        .map(|file| &file.path)
        .filter(|path| review.read_files.contains_key(*path))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .cloned()
        .collect();

    Ok(ReviewSummary {
        id: review.id.clone(),
        base_branch: latest.base_name.clone(),
        base_commit: latest.base_commit.clone(),
        snapshot: snapshot.to_owned(),
        stale,
        rounds: review
            .rounds
            .iter()
            .map(|round| ReviewRound {
                snapshot: round.snapshot.clone(),
                base_commit: round.base_commit.clone(),
                input_id: round.input_id.clone(),
            })
            .collect(),
        files: wire_files,
        since_last,
        comments,
        merge_in_progress: latest.merging,
        objects: tree.store.dir().to_string_lossy().into_owned(),
        root: tree.root.to_string_lossy().into_owned(),
        moved_drafts,
        index,
        read_files,
        // Which of the row's counters this covers is known only to the
        // caller, who read the row or wrote the review.
        counter: None,
    })
}

/// Every file that changed from `from` to the snapshot `taken`, as the
/// summary lists all changes and GetFiles lists a comparison: renames
/// followed, flagged, each with its language; a file the snapshot left out
/// for its size listed as large.
pub(super) async fn listed(
    root: &Path,
    store: &ObjectStore,
    taken: &Taken,
    from: &str,
) -> Result<Vec<ChangedFile>, Error> {
    let snapshot = taken.commit.as_str();
    let mut files = compare::files(root, store, from, snapshot)
        .await
        .map_err(compare_refused)?;
    // A file left out of the snapshot for its size is listed as large: its
    // change is not in the snapshot to be counted or shown.
    let listed: BTreeSet<String> = files.iter().map(|file| file.path.clone()).collect();
    let unlisted: Vec<&str> = taken
        .omitted
        .iter()
        .map(String::as_str)
        .filter(|path| !listed.contains(*path))
        .collect();
    // Whether each was there at the base, from the base's tree: the file is
    // large by definition, and its bytes are not needed to know it existed.
    let at_base = compare::files_at(root, store, from, &unlisted)
        .await
        .unwrap_or_default();
    for path in unlisted {
        files.push(git_facts::ChangedFile {
            path: path.to_owned(),
            old_path: None,
            status: match at_base.contains_key(path) {
                true => git_facts::Status::Changed,
                false => git_facts::Status::Created,
            },
            added: 0,
            removed: 0,
            binary: false,
            flags: git_facts::Flags::default(),
        });
    }
    for file in &mut files {
        if taken.omitted.contains(&file.path) {
            file.flags.large = true;
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let languages = languages(root, store, snapshot, &files).await;
    Ok(files
        .into_iter()
        .zip(languages)
        .map(|(file, language)| changed_file(file, language))
        .collect())
}

/// Every file that changed since the `last` round to `now`, a snapshot
/// shown against its base, limited as since-last's hunks are and counted
/// from them: renames followed, flagged as all changes `all` flags them. A
/// file the agent put back as it was, or made and then deleted, is here
/// though all changes no longer lists it; one the snapshot left out for its
/// size, `omitted`, is not.
pub(super) async fn listed_since(
    root: &Path,
    store: &ObjectStore,
    last: Shown<'_>,
    now: Shown<'_>,
    omitted: &[String],
    all: &[ChangedFile],
) -> Result<Vec<ChangedFile>, Error> {
    let since = match compare::since_last(root, store, last, now, None, files::HUNK_CONTEXT).await {
        Ok(since) => since,
        Err(error) => return Err(compare_refused(error)),
    };
    let flagged: HashMap<&str, &ChangedFile> =
        all.iter().map(|file| (file.path.as_str(), file)).collect();
    let mut listed = Vec::with_capacity(since.len());
    // Not in all changes, so not flagged: one the agent put back is shown
    // open, as the undo it is. Its language is read with the others'.
    let mut unlisted = Vec::new();
    for file in since {
        if omitted.contains(&file.path) {
            continue;
        }
        let (added, removed) = file.counts();
        let changed = git_facts::ChangedFile {
            path: file.path.clone(),
            old_path: file.old_path.clone(),
            status: file.status,
            added,
            removed,
            binary: file.binary,
            flags: git_facts::Flags::default(),
        };
        match flagged.get(file.path.as_str()) {
            Some(all) => listed.push(ChangedFile {
                flags: all.flags.clone(),
                ..changed_file(changed, all.language.clone())
            }),
            None => unlisted.push(changed),
        }
    }
    let languages = languages(root, store, now.snapshot, &unlisted).await;
    listed.extend(
        unlisted
            .into_iter()
            .zip(languages)
            .map(|(file, language)| changed_file(file, language)),
    );
    listed.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(listed)
}

/// The language each of `files` is coloured by, in order, by the one rule
/// every client uses: its path, then for a script its `#!` line, read from
/// the snapshot. A summary is made on every open, edit and list, so the
/// `#!` lines of every file its path does not name are read with one git
/// process, and what they said is kept by snapshot and path, which name
/// the same bytes for good: a summary of a snapshot read before runs none.
async fn languages(
    root: &Path,
    store: &ObjectStore,
    snapshot: &str,
    files: &[git_facts::ChangedFile],
) -> Vec<String> {
    let mut named: Vec<Option<String>> = files
        .iter()
        .map(|file| {
            if let Some(language) = Language::from_path(&file.path) {
                return Some(language.name().to_owned());
            }
            let readable =
                !file.binary && !file.flags.large && file.status != git_facts::Status::Deleted;
            match readable {
                true => sniffed(snapshot, &file.path),
                false => Some(String::new()),
            }
        })
        .collect();
    let unread: Vec<&str> = files
        .iter()
        .zip(&named)
        .filter(|(_, language)| language.is_none())
        .map(|(file, _)| file.path.as_str())
        .collect();
    if !unread.is_empty() {
        // A file that cannot be read is drawn plain, as one with no `#!`
        // line is, and asked about again by the next summary.
        if let Ok(heads) = compare::heads(root, store, snapshot, &unread, SHEBANG_BYTES).await {
            let read: HashMap<&str, String> = unread
                .iter()
                .zip(heads)
                .map(|(path, head)| {
                    let language = head
                        .and_then(|head| Language::from_file(path, &String::from_utf8_lossy(&head)))
                        .map_or_else(String::new, |language| language.name().to_owned());
                    remember_sniffed(snapshot, path, &language);
                    (*path, language)
                })
                .collect();
            for (file, language) in files.iter().zip(&mut named) {
                if language.is_none() {
                    *language = read.get(file.path.as_str()).cloned();
                }
            }
        }
    }
    named.into_iter().map(Option::unwrap_or_default).collect()
}

/// How much of a file's start holds the `#!` line it is named by.
const SHEBANG_BYTES: usize = 256;

/// The most files whose `#!` lines [`languages`] keeps what it read of: a
/// few large changes' worth, a few hundred kilobytes at most.
const SNIFFED_FILES: usize = 4096;

/// What [`languages`] read of files their paths name no language for, by
/// snapshot and path.
static SNIFFED: LazyLock<Mutex<HashMap<(String, String), String>>> =
    LazyLock::new(Default::default);

/// The language the `#!` line of `path` at `snapshot` named, when read
/// before.
fn sniffed(snapshot: &str, path: &str) -> Option<String> {
    SNIFFED
        .lock()
        .unwrap()
        .get(&(snapshot.to_owned(), path.to_owned()))
        .cloned()
}

fn remember_sniffed(snapshot: &str, path: &str, language: &str) {
    let mut sniffed = SNIFFED.lock().unwrap();
    // Past the bound it starts afresh: the next summaries read again.
    if sniffed.len() >= SNIFFED_FILES {
        sniffed.clear();
    }
    sniffed.insert((snapshot.to_owned(), path.to_owned()), language.to_owned());
}

fn changed_file(file: git_facts::ChangedFile, language: String) -> ChangedFile {
    let status = match file.status {
        git_facts::Status::Changed => FileStatus::Changed,
        git_facts::Status::Created => FileStatus::Created,
        git_facts::Status::Deleted => FileStatus::Deleted,
        git_facts::Status::Renamed => FileStatus::Renamed,
    };
    let flags = [
        (file.flags.generated, FileFlag::Generated),
        (file.flags.lockfile, FileFlag::Lockfile),
        (file.flags.vendored, FileFlag::Vendored),
        (file.flags.large, FileFlag::Large),
    ]
    .into_iter()
    .filter_map(|(set, flag)| set.then_some(flag as i32))
    .collect();
    ChangedFile {
        path: file.path,
        old_path: file.old_path,
        status: status as i32,
        added: file.added,
        removed: file.removed,
        binary: file.binary,
        language,
        flags,
        changes: Vec::new(),
    }
}

/// The base a review's all changes run from.
pub(super) struct Base {
    /// As the summary names it: on the base branch itself, the upstream it
    /// ran from; else the base branch; empty when none was found.
    pub(super) branch: String,
    /// The commit, or before the first commit the empty tree.
    pub(super) commit: String,
}

/// The base all changes run from, by the review's rule: the base branch
/// `chosen`, else the one the agent's spec recorded, else the repository's
/// default; on a base branch with no upstream, `began_at`, the commit HEAD
/// was at when the review began; before the first commit, the empty tree.
async fn base(
    host: &impl Host,
    agent: AgentId,
    cwd: &Path,
    known_head: Option<Option<&str>>,
    chosen: Option<&str>,
    began_at: Option<&str>,
) -> Result<Base, Error> {
    let recorded = match spec::newest(&host.roots().agent(agent)) {
        Ok(spec) => spec.and_then(|spec| spec.base_branch),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => {
            return Err(refused(
                ErrorCode::Internal,
                format!("reading the agent's spec: {error}"),
            ));
        }
    };
    let UsedBase {
        branch,
        upstream,
        commit,
    } = compare::base_for_review_in(cwd, known_head, recorded.as_deref(), chosen, began_at)
        .await
        .map_err(git_refused)?;
    let commit = match commit {
        Some(commit) => commit,
        None => compare::empty_tree(cwd).await.map_err(git_refused)?,
    };
    Ok(Base {
        branch: upstream.or(branch).unwrap_or_default(),
        commit,
    })
}

/// An own agent's working tree and review store, as one call uses them.
struct Tree {
    agent: AgentId,
    dir: PathBuf,
    /// The repository's top folder, where every git call runs.
    root: PathBuf,
    /// The repository's common git directory, absolute.
    common_dir: String,
    store: ObjectStore,
}

impl Tree {
    /// The tree of `row`'s agent; refused when its folder is gone or is not
    /// a repository.
    async fn of(host: &impl Host, row: &AgentRow) -> Result<Self, Error> {
        let agent = AgentId::from_slice(&row.agent.agent)
            .map_err(|_| refused(ErrorCode::InvalidArgument, "an agent id is 16 bytes"))?;
        let cwd = PathBuf::from(&row.folder);
        if !cwd.is_dir() {
            return Err(refused(
                ErrorCode::FailedPrecondition,
                "the agent's folder is gone, so it has nothing to review",
            ));
        }
        let parsed = rev_parse(
            &cwd,
            &[
                "--show-toplevel",
                "--path-format=absolute",
                "--git-common-dir",
            ],
        )
        .await?
        .ok_or_else(|| git_refused(GitError::NotARepository))?;
        let mut lines = parsed.lines();
        let root = lines
            .next()
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| git_refused(GitError::NotARepository))?;
        let common_dir = lines
            .next()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| git_refused(GitError::NotARepository))?;
        let dir = host.roots().agent(agent);
        let store = ObjectStore::at(daemon_core::reviews::objects(&dir));
        Ok(Self {
            agent,
            dir,
            root,
            common_dir,
            store,
        })
    }

    /// What one call at a time on this agent's review holds.
    fn turn(&self) -> Arc<tokio::sync::Mutex<()>> {
        turn(&self.dir)
    }

    /// Makes the review's folder for a snapshot to be taken into, but only
    /// inside the agent's directory as it stands. A deleted agent's
    /// directory is gone, and an open that read its row before the delete
    /// must not make it again: the snapshot would leave a copy of the
    /// tree's untracked files in the profile, which nothing removes until
    /// the next start's sweep.
    fn make_folder(&self) -> Result<(), Error> {
        match std::fs::create_dir(self.folder()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err(refused(ErrorCode::NotFound, "no agent with that id"))
            }
            Err(error) => Err(refused(
                ErrorCode::Internal,
                format!("making the review's folder: {error}"),
            )),
        }
    }

    async fn review(&self, host: &impl Host) -> Result<Option<Review>, Error> {
        let agent = self.agent.as_bytes().to_vec();
        host.read(move |store| store.review(&agent))
            .await
            .map_err(|error| refused(ErrorCode::Internal, format!("the store: {error}")))
    }

    /// The commit HEAD is at; none before the first commit.
    async fn head(&self) -> Result<Option<String>, Error> {
        rev_parse(&self.root, &["--verify", "--quiet", "HEAD^{commit}"]).await
    }

    /// What `snapshot` holds at each of `paths`, as a read mark keeps it:
    /// the file's object id, empty where it holds none.
    async fn contents<'a>(
        &self,
        snapshot: &str,
        paths: &[&'a str],
    ) -> Result<HashMap<&'a str, String>, Error> {
        let mut held = compare::files_at(&self.root, &self.store, snapshot, paths)
            .await
            .map_err(compare_refused)?;
        Ok(paths
            .iter()
            .map(|path| (*path, held.remove(*path).unwrap_or_default()))
            .collect())
    }

    async fn content(&self, snapshot: &str, path: &str) -> Result<String, Error> {
        Ok(self
            .contents(snapshot, &[path])
            .await?
            .remove(path)
            .unwrap_or_default())
    }

    /// Removes from the store every snapshot `review` no longer keeps, and
    /// the index of each: every name in the index folder that is not a
    /// kept snapshot's. An index being made is written outside that folder
    /// ([`Tree::making`]), so a read-only open making one meanwhile, which
    /// holds no lock, never loses it here. A failure leaves them, to go
    /// with the next.
    async fn drop_unkept(&self, review: &Review) {
        let keep = review.snapshots.iter().map(|taken| taken.commit.as_str());
        if let Err(error) = snapshot::drop(&self.root, &self.store, keep).await {
            tracing::warn!(%error, "dropping a review's unkept snapshots failed");
        }
        let kept: BTreeSet<&str> = review
            .snapshots
            .iter()
            .map(|taken| taken.commit.as_str())
            .collect();
        let Ok(indexes) = std::fs::read_dir(self.indexes()) else {
            return;
        };
        for entry in indexes.flatten() {
            let name = entry.file_name();
            if !kept.contains(name.to_string_lossy().as_ref()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// The review's folder, holding the snapshot store and the indexes.
    fn folder(&self) -> PathBuf {
        self.dir.join(daemon_core::reviews::REVIEW)
    }

    /// The folder holding an index of each snapshot.
    fn indexes(&self) -> PathBuf {
        self.folder().join(daemon_core::reviews::INDEXES)
    }

    /// Where an index of `snapshot` is written before it is moved into
    /// [`Tree::indexes`]: in the review's folder, beside the index folder
    /// rather than in it, which [`Tree::drop_unkept`] sweeps; so a half
    /// written index is never read, and never swept from under its writer.
    fn making(&self, snapshot: &str) -> PathBuf {
        self.folder()
            .join(format!(".index.{snapshot}.{}", uuid::Uuid::new_v4()))
    }

    /// The index of `snapshot`, made now if it is not there yet: what the
    /// agent's diff command reads the snapshot's files through, so that
    /// git compares the working tree with the snapshot, untracked files
    /// and all, without an index of the repository's own. Empty when it
    /// cannot be made, and the agent's text then names none; so too when
    /// the review's folder is gone, as after starting over while a
    /// read-only open was answering: that folder is made only by taking a
    /// snapshot, never by reading one.
    async fn index_of(&self, snapshot: &str) -> String {
        let index = self.indexes().join(snapshot);
        if index.is_file() {
            return index.to_string_lossy().into_owned();
        }
        match std::fs::create_dir(self.indexes()) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return String::new(),
            Err(error) => {
                tracing::warn!(%error, "making a review's index folder failed");
                return String::new();
            }
        }
        // Written under another name and moved into place, so a diff the
        // agent runs meanwhile never reads half an index.
        let making = self.making(snapshot);
        let mut read_tree = self.store.reading(&self.root, &["read-tree", snapshot]);
        read_tree.env("GIT_INDEX_FILE", &making);
        match os::process::finished(read_tree, None).await {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                tracing::warn!(
                    stderr = %String::from_utf8_lossy(&output.stderr),
                    "making a snapshot's index failed"
                );
                let _ = std::fs::remove_file(&making);
                return String::new();
            }
            Err(error) => {
                tracing::warn!(%error, "making a snapshot's index failed");
                return String::new();
            }
        }
        match std::fs::rename(&making, &index) {
            Ok(()) => index.to_string_lossy().into_owned(),
            Err(error) => {
                tracing::warn!(%error, "making a snapshot's index failed");
                let _ = std::fs::remove_file(&making);
                String::new()
            }
        }
    }

    /// Removes the review's folder, its snapshot store with it: nothing
    /// names its objects once the review is gone. Never follows a link out
    /// of the agent's directory.
    fn remove_store(&self) {
        if let Err(error) = remove(&self.dir) {
            tracing::warn!(%error, "removing a review's snapshot store failed");
        }
    }

    /// The answer for an agent with no review: only where it would be.
    fn empty(&self) -> ReviewSummary {
        ReviewSummary {
            objects: self.store.dir().to_string_lossy().into_owned(),
            root: self.root.to_string_lossy().into_owned(),
            ..ReviewSummary::default()
        }
    }
}

/// Removes the review folder of the agent whose directory is `agent_dir`,
/// answering whether there was one. A link in its place is removed itself:
/// nothing it points at is touched.
fn remove(agent_dir: &Path) -> io::Result<bool> {
    let folder = agent_dir.join(daemon_core::reviews::REVIEW);
    compare::evict_store_cache(&folder.join("objects"));
    match std::fs::symlink_metadata(&folder) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&folder).map(|()| true),
        // A link is removed as a file; Windows removes a link to a
        // directory as a directory, and doing so leaves what it names.
        Ok(meta) if meta.is_symlink() => std::fs::remove_file(&folder)
            .or_else(|error| std::fs::remove_dir(&folder).map_err(|_| error))
            .map(|()| true),
        Ok(_) => std::fs::remove_file(&folder).map(|()| true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// What one call at a time on the review of the agent whose directory is
/// `dir` holds. Removing that directory holds it too, so a delete waits for
/// a snapshot being taken into it rather than removing the folder under
/// git's writes, which fails the removal halfway or leaves what git writes
/// after it.
pub(crate) fn turn(dir: &Path) -> Arc<tokio::sync::Mutex<()>> {
    type Turns = Mutex<HashMap<PathBuf, Weak<tokio::sync::Mutex<()>>>>;
    static TURNS: LazyLock<Turns> = LazyLock::new(Default::default);
    let mut turns = TURNS.lock().unwrap();
    turns.retain(|_, turn| turn.strong_count() > 0);
    if let Some(turn) = turns.get(dir).and_then(Weak::upgrade) {
        return turn;
    }
    let turn = Arc::new(tokio::sync::Mutex::new(()));
    turns.insert(dir.to_owned(), Arc::downgrade(&turn));
    turn
}

/// What `git rev-parse args` answers in `cwd`; none when git refuses.
async fn rev_parse(cwd: &Path, args: &[&str]) -> Result<Option<String>, Error> {
    let mut git = tokio::process::Command::new(git_facts::program());
    git.args(["-c", "core.fsmonitor=false", "rev-parse"])
        .args(args)
        .current_dir(cwd)
        .kill_on_drop(true);
    let output = os::process::finished(git, None)
        .await
        .map_err(|error| git_refused(GitError::Spawn(error)))?;
    let answer = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Ok((output.status.success() && !answer.is_empty()).then_some(answer))
}

/// Makes `changes` to the review of the own agent `agent` through the
/// core, all of them or none.
async fn write(host: &impl Host, agent: AgentId, changes: Vec<Change>) -> Result<Written, Error> {
    let request = ClientRequest::Review(Box::new(Write {
        agent: core_agent(agent),
        changes,
    }));
    match host.ask(request).await {
        Ok(Some(Response::Review(written))) => Ok(*written),
        Ok(Some(other)) => Err(refused(
            ErrorCode::Internal,
            format!("a review write was answered with {other:?}"),
        )),
        Ok(None) => Err(refused(
            ErrorCode::Unavailable,
            "the profile is no longer running",
        )),
        Err(error) => Err(core_refused(error)),
    }
}

/// Carries out a reviews job of the core's.
pub async fn carried_out(job: daemon_core::reviews::Job) -> daemon_core::reviews::Done {
    use daemon_core::reviews::{Done, Job};
    match job {
        // Whether the tree moved since the review's latest snapshot,
        // writing nothing: what the row tells every client at a turn end.
        Job::Moved {
            agent,
            folder,
            objects,
            snapshot,
            omitted,
        } => {
            let store = ObjectStore::at(objects);
            let moved = snapshot::moved(&folder, &store, &Limits::default(), &snapshot, &omitted)
                .await
                .map_err(|error| error.to_string());
            Done::Moved {
                agent,
                snapshot,
                moved,
            }
        }
    }
}

/// A git failure as the caller is told it. Open's FAILED_PRECONDITION
/// means the folder is no repository, so nothing else answers with it.
fn git_refused(error: GitError) -> Error {
    let code = match &error {
        GitError::NotARepository => ErrorCode::FailedPrecondition,
        // The base branch, picked or recorded, shares no history with the
        // agent's: another can be picked.
        GitError::NoForkPoint(_) => ErrorCode::InvalidArgument,
        // Something in the folder keeps making and deleting files: trying
        // again later may well succeed.
        GitError::Vanished { .. } => ErrorCode::Aborted,
        GitError::TooManyPaths { .. } => ErrorCode::ResourceExhausted,
        GitError::Spawn(_) | GitError::Failed { .. } | GitError::Scratch(_) => ErrorCode::Internal,
    };
    refused(code, error.to_string())
}

/// A comparison's failure, from Open and GetFiles alike: a commit the
/// review needs can no longer be read (its snapshot store removed, the
/// repository cloned again, or a rebase's old commits collected), which is
/// data lost; or git failed, as any git failure is told.
pub(super) fn compare_refused(error: CompareError) -> Error {
    match error {
        CompareError::Missing(_) => refused(
            ErrorCode::DataLoss,
            format!("{error}; start the review over to begin again"),
        ),
        CompareError::Git(error) => git_refused(error),
    }
}

/// The core's refusal of a review write.
fn core_refused(error: CallError) -> Error {
    match error {
        CallError::Review(Refusal::NoReview) => refused(
            ErrorCode::FailedPrecondition,
            "the agent has no review to change; open it first",
        ),
        CallError::Review(Refusal::Begun) => refused(
            ErrorCode::Aborted,
            "the agent's review began meanwhile; open it again",
        ),
        CallError::Review(Refusal::Taken(_)) => refused(
            ErrorCode::AlreadyExists,
            "another review holds a comment with that id",
        ),
        CallError::NoAgent => refused(ErrorCode::NotFound, "no agent with that id"),
        CallError::Store(words) => refused(ErrorCode::Internal, format!("the store: {words}")),
        other => refused(ErrorCode::Internal, format!("{other:?}")),
    }
}

#[cfg(test)]
mod tests {
    use daemon_core::reviews::{Done, Job};

    use super::*;

    #[test]
    fn a_link_inside_the_review_folder_is_removed_not_followed() {
        let root = tempfile::tempdir().unwrap();
        let agent = root.path().join("agent");
        let folder = agent.join(daemon_core::reviews::REVIEW);
        let elsewhere = root.path().join("elsewhere");
        std::fs::create_dir_all(folder.join("objects")).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("kept"), "kept").unwrap();
        // A junction on Windows, which takes no privilege.
        provider_fakes::faults::link_dir(&elsewhere, &folder.join("objects").join("info")).unwrap();

        assert!(remove(&agent).unwrap());
        assert!(!folder.exists());
        assert!(agent.is_dir(), "the agent's directory stays");
        assert_eq!(std::fs::read(elsewhere.join("kept")).unwrap(), b"kept");
    }

    fn git(cwd: &Path, args: &[&str]) {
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
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    async fn moved(work: &Path, objects: &Path, snapshot: &str) -> Result<bool, String> {
        let agent = daemon_core::AgentId([7; 16]);
        let job = Job::Moved {
            agent,
            folder: work.to_owned(),
            objects: objects.to_owned(),
            snapshot: snapshot.to_owned(),
            omitted: Vec::new(),
        };
        let Done::Moved {
            agent: told,
            snapshot: of,
            moved,
        } = carried_out(job).await;
        assert_eq!((told, of.as_str()), (agent, snapshot));
        moved
    }

    /// A summary is made on every open, edit and list: the `#!` lines of
    /// the files their paths name no language for are read once for a
    /// snapshot, all in one batch, and kept, so the next summary of it reads
    /// none, here with the snapshot store gone from under it.
    #[tokio::test]
    async fn languages_by_shebang_are_read_once_per_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("readme.md"), "# hi\n").unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "-q", "-m", "first"]);
        std::fs::write(work.join("tool"), "#!/usr/bin/env python3\nprint(1)\n").unwrap();
        std::fs::write(work.join("run"), "#!/bin/sh\necho hi\n").unwrap();
        std::fs::write(work.join("notes"), "just words\n").unwrap();
        std::fs::write(work.join("lib.rs"), "fn main() {}\n").unwrap();
        let objects = root.path().join("objects");
        let store = ObjectStore::at(&objects);
        let taken = snapshot::take(&work, &store, &Limits::default(), SystemTime::now())
            .await
            .unwrap();
        let changed = |path: &str| git_facts::ChangedFile {
            path: path.to_owned(),
            old_path: None,
            status: git_facts::Status::Created,
            added: 1,
            removed: 0,
            binary: false,
            flags: git_facts::Flags::default(),
        };
        let files: Vec<_> = ["lib.rs", "notes", "run", "tool"]
            .into_iter()
            .map(changed)
            .collect();
        let expected = ["rust", "", "bash", "python"];
        assert_eq!(
            languages(&work, &store, &taken.commit, &files).await,
            expected
        );
        std::fs::remove_dir_all(&objects).unwrap();
        assert_eq!(
            languages(&work, &store, &taken.commit, &files).await,
            expected,
            "read once: the next summary asks git nothing"
        );
    }

    /// The snapshot folders follow one rule against the opens that take
    /// no lock: an index is written beside the index folder and moved in,
    /// so the sweep of unkept indexes never removes one being made; and
    /// reading never makes the review's folder, so a read-only open that
    /// answers after a start over leaves it gone.
    #[tokio::test]
    async fn indexes_are_made_outside_the_swept_folder_and_never_remake_a_removed_review() {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("notes.txt"), "one\n").unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "-q", "-m", "first"]);
        let dir = root.path().join("agent");
        let tree = Tree {
            agent: AgentId::from_slice(&[7; 16]).unwrap(),
            store: ObjectStore::at(daemon_core::reviews::objects(&dir)),
            dir,
            root: work.clone(),
            common_dir: work.join(".git").to_string_lossy().into_owned(),
        };
        let taken = snapshot::take(&work, &tree.store, &Limits::default(), SystemTime::now())
            .await
            .unwrap();

        let making = tree.making(&taken.commit);
        assert_eq!(making.parent(), Some(tree.folder().as_path()));
        assert_ne!(making.parent(), Some(tree.indexes().as_path()));
        let index = tree.index_of(&taken.commit).await;
        assert_eq!(PathBuf::from(&index), tree.indexes().join(&taken.commit));
        // An index another call is writing, and a stray in the index folder.
        std::fs::write(&making, b"half an index").unwrap();
        std::fs::write(tree.indexes().join("stray"), b"").unwrap();
        let review = Review {
            id: vec![1],
            agent_id: vec![7; 16],
            base_branch: String::new(),
            began_at: String::new(),
            common_dir: String::new(),
            created_ms: 0,
            snapshots: vec![Taken {
                commit: taken.commit.clone(),
                base_commit: String::new(),
                base_name: String::new(),
                bases: Vec::new(),
                taken_ms: 0,
                omitted: Vec::new(),
                merging: false,
            }],
            rounds: Vec::new(),
            comments: Vec::new(),
            read_files: Default::default(),
        };
        tree.drop_unkept(&review).await;
        assert!(
            making.is_file(),
            "the index being made is left to its writer"
        );
        assert!(!tree.indexes().join("stray").exists());
        assert!(std::path::Path::new(&index).is_file());

        // Started over: the review's folder is gone, and a read answering
        // late makes none.
        std::fs::remove_dir_all(tree.folder()).unwrap();
        assert_eq!(tree.index_of(&taken.commit).await, "");
        assert!(
            !tree.folder().exists(),
            "reading never makes the review's folder"
        );
    }

    #[tokio::test]
    async fn the_moved_job_tells_whether_the_tree_moved_since_the_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("notes.txt"), "one\n").unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "-q", "-m", "first"]);
        let objects = root.path().join("objects");
        let taken = snapshot::take(
            &work,
            &ObjectStore::at(&objects),
            &Limits::default(),
            SystemTime::now(),
        )
        .await
        .unwrap();

        assert_eq!(moved(&work, &objects, &taken.commit).await, Ok(false));
        std::fs::write(work.join("new.txt"), "untracked\n").unwrap();
        assert_eq!(moved(&work, &objects, &taken.commit).await, Ok(true));
        std::fs::remove_file(work.join("new.txt")).unwrap();
        assert_eq!(moved(&work, &objects, &taken.commit).await, Ok(false));
        std::fs::write(work.join("notes.txt"), "one\ntwo\n").unwrap();
        assert_eq!(moved(&work, &objects, &taken.commit).await, Ok(true));

        let elsewhere = root.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        assert!(moved(&elsewhere, &objects, &taken.commit).await.is_err());
    }
}

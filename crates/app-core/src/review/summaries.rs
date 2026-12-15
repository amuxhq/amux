//! What one answer about a review says to a page that shows another: the
//! review goes on changing on its agent's device while somebody reads it.

use wire::{
    ReviewAnchor, ReviewComment, ReviewComparedLines, ReviewPlacement, ReviewSummary,
    review_placement,
};

/// Whether two answers are of the same review and the same code.
pub(super) fn same_code(a: &ReviewSummary, b: &ReviewSummary) -> bool {
    a.id == b.id && a.snapshot == b.snapshot
}

/// `held` with the comments another answer has: each that `held` had already
/// keeps where it sat, and any other sits on the lines it was written on.
pub(super) fn with_comments(held: &ReviewSummary, comments: Vec<ReviewComment>) -> ReviewSummary {
    let placed = comments.into_iter().map(|mut comment| {
        let before = (held.comments.iter())
            .find(|seen| seen.id == comment.id && seen.anchor == comment.anchor);
        comment.placement = match before {
            Some(before) => before.placement.clone(),
            None => (comment.anchor.as_ref())
                .map(|anchor| written_on(anchor, placed_in(&comment), &held.snapshot)),
        };
        comment
    });
    ReviewSummary {
        comments: placed.collect(),
        ..held.clone()
    }
}

pub(super) fn mark(summary: &mut ReviewSummary, path: &str, read: bool) {
    summary.read_files.retain(|held| held != path);
    if read {
        summary.read_files.push(path.to_owned());
    }
}

/// A comment on the lines `anchor` names, as it sits on `snapshot`: on the
/// snapshot's lines when they are its, on the lines of the commit compared
/// against when they are that commit's, and on its file when it names none.
/// On a compared commit, where a renamed file has its old name, the file is
/// the one the device placed the comment in.
fn written_on(anchor: &ReviewAnchor, placed: Option<&str>, snapshot: &str) -> ReviewPlacement {
    let on_snapshot = anchor.commit == snapshot;
    let at = match anchor.lines.filter(|lines| lines.start > 0) {
        None => review_placement::At::File(wire::Empty {}),
        Some(lines) if on_snapshot => review_placement::At::Lines(lines),
        Some(lines) => review_placement::At::Compared(ReviewComparedLines {
            commit: anchor.commit.clone(),
            lines: Some(lines),
        }),
    };
    let path = match (on_snapshot, placed) {
        (false, Some(placed)) => placed,
        _ => anchor.path.as_str(),
    };
    ReviewPlacement {
        at: Some(at),
        changed_near: false,
        path: path.to_owned(),
    }
}

/// The file the device placed `comment` in; none when it could not tell.
fn placed_in(comment: &ReviewComment) -> Option<&str> {
    let placement = comment.placement.as_ref()?;
    Some(placement.path.as_str()).filter(|path| !path.is_empty())
}

/// The round that the message `input_id` closed, as a review of its own, and
/// its number from 1: its snapshot against the commit it was recorded with,
/// and the comments sent in it, each on the lines it was written on. None
/// when the review is another now, as after starting over; when the message
/// closed no round, its comments sent or changed before the agent took it;
/// or when none of the round's comments are left.
///
/// Two messages waiting at once may carry the same comments, so a round is
/// found by the message that closed it and never by its comments.
pub(super) fn round_of(
    summary: &ReviewSummary,
    review_id: &[u8],
    input_id: &[u8],
) -> Option<(u32, ReviewSummary)> {
    if summary.id != review_id || review_id.is_empty() || input_id.is_empty() {
        return None;
    }
    let mut rounds = (1..).zip(&summary.rounds);
    let (number, round) = rounds.find(|(_, round)| round.input_id == input_id)?;
    let sent = summary.comments.iter();
    let sent = sent.filter(|comment| comment.round == Some(number));
    let comments: Vec<ReviewComment> = sent
        .map(|comment| ReviewComment {
            placement: (comment.anchor.as_ref())
                .map(|anchor| written_on(anchor, placed_in(comment), &round.snapshot)),
            ..comment.clone()
        })
        .collect();
    if comments.is_empty() {
        return None;
    }
    let round = ReviewSummary {
        id: summary.id.clone(),
        base_branch: summary.base_branch.clone(),
        base_commit: round.base_commit.clone(),
        snapshot: round.snapshot.clone(),
        comments,
        ..ReviewSummary::default()
    };
    Some((number, round))
}

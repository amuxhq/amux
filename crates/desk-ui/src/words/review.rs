//! What a review says of itself.

use app_core::review::{ReviewPicked, ReviewWritingView, SeatAt, TextInstead, WrittenOf};
use app_core::{
    FileStatus, ReviewBanner, ReviewBreak, ReviewCommentAt, ReviewCommentRow, ReviewCommentState,
    ReviewEmpty, ReviewFileFlag, ReviewFileHead, ReviewHeader, ReviewNoLines, ReviewRow,
    ReviewRowOf, ReviewView, ReviewWhole, ReviewWholeOf,
};
use ui_format::LineKind;

use super::fleet::count_of;

pub const OPENING: &str = "Opening the review…";
pub const SEARCH: &str = "Search the changes";
pub const NOTHING_FOUND: &str = "Nothing in this change matches.";
pub const ONLY_CHANGES: &str = "Show only the changes";
pub const WHOLE_FILE: &str = "Open the whole file";
pub const MORE_BELOW: &str = "Show more below";
pub const MORE_ABOVE: &str = "Show more above";
pub const COMMENT_ON_FILE: &str = "Comment on the file";

pub fn view(view: ReviewView) -> &'static str {
    match view {
        ReviewView::All => "All changes",
        ReviewView::SinceLast => "Since your last review",
    }
}

/// What the view shown is compared with, where there is no other.
pub fn against(header: &ReviewHeader) -> String {
    match (header.view, &*header.base_branch) {
        (ReviewView::SinceLast, _) => view(ReviewView::SinceLast).to_owned(),
        (ReviewView::All, "") => "Uncommitted".to_owned(),
        (ReviewView::All, base) => format!("Since {base}"),
    }
}

pub fn counts(header: &ReviewHeader) -> String {
    let mut parts = vec![
        count_of(header.files, "file"),
        format!("+{} −{}", header.added, header.removed),
    ];
    if header.drafts > 0 {
        parts.push(count_of(header.drafts, "draft"));
    }
    if header.sent > 0 {
        parts.push(format!("{} sent", header.sent));
    }
    parts.join(" · ")
}

pub fn read(header: &ReviewHeader) -> String {
    format!("{} of {} read", header.read, header.files)
}

pub fn banner(banner: &ReviewBanner) -> String {
    match banner {
        ReviewBanner::ChangedSinceYouStarted => {
            "Changed since you started. Refreshing moves your drafts to the code as it is now."
        }
        ReviewBanner::ChangedSince => "The agent changed code since this snapshot.",
        ReviewBanner::MovedDrafts { count: 1 } => {
            "Refreshing moved 1 draft. If its lines were edited, it is now on its file."
        }
        ReviewBanner::MovedDrafts { count } => {
            return format!(
                "Refreshing moved {count} drafts. Any whose lines were edited are now on their files."
            );
        }
        ReviewBanner::MergeUnderway => {
            "A merge or rebase was under way, so conflicted files hold their markers."
        }
        ReviewBanner::NotARepository => {
            "This agent’s folder isn’t a git repository, so it has no review."
        }
        ReviewBanner::RoundGone => {
            "The round’s snapshot is gone from the agent’s device. Its comments show with the code saved with them."
        }
        ReviewBanner::SnapshotFailed { message } => {
            return format!("Couldn’t take a snapshot of the working tree: {message}");
        }
        ReviewBanner::Unreachable => {
            "This agent’s device can’t be reached. What was loaded still reads, but comments can’t be saved until it’s back."
        }
    }
    .to_owned()
}

/// What there is to do about it.
pub fn banner_action(banner: &ReviewBanner) -> Option<&'static str> {
    match banner {
        ReviewBanner::ChangedSinceYouStarted | ReviewBanner::ChangedSince => Some("Refresh"),
        ReviewBanner::SnapshotFailed { .. } => Some("Try Again"),
        _ => None,
    }
}

/// In place of what is compared, when there is no review to show.
pub fn unopened(banners: &[ReviewBanner]) -> &'static str {
    match banners.first() {
        Some(ReviewBanner::NotARepository) => "Not a git repository",
        Some(ReviewBanner::Unreachable) => "The device can’t be reached",
        Some(ReviewBanner::SnapshotFailed { .. }) => "No snapshot of the changes",
        _ => "No review",
    }
}

pub fn empty(empty: ReviewEmpty) -> &'static str {
    match empty {
        ReviewEmpty::Nothing => "Nothing to review: no changes and no comments.",
        ReviewEmpty::NothingSince => "Nothing changed since your last review.",
    }
}

pub fn no_lines(why: ReviewNoLines) -> &'static str {
    match why {
        ReviewNoLines::Binary => "A binary file, with no lines to show",
        ReviewNoLines::TooLarge => "Too large a change to show here",
    }
}

pub fn mark(read: bool) -> &'static str {
    match read {
        true => "Mark as unread",
        false => "Mark as read",
    }
}

/// What a file says of itself after its name. `since` when the page can say
/// what changed since the last round.
pub fn about(file: &ReviewFileHead, since: bool) -> String {
    let mut parts = Vec::new();
    if let Some(old) = &file.old_path {
        parts.push(format!("Renamed from {old}"));
    }
    let flag = |flag: &ReviewFileFlag| match flag {
        ReviewFileFlag::Generated => "Generated",
        ReviewFileFlag::Lockfile => "Lock file",
        ReviewFileFlag::Vendored => "Vendored",
        ReviewFileFlag::Large => "Large",
    };
    parts.extend(file.flags.iter().map(|it| flag(it).to_owned()));
    if !file.in_change {
        parts.push("No longer part of the change".to_owned());
    } else if since && file.changed_since_last {
        parts.push("Changed since your last review".to_owned());
    }
    parts.join(" · ")
}

/// What a file's row shows without letters.
pub fn state(
    status: FileStatus,
    (added, removed): (u32, u32),
    comments: u32,
    read: bool,
) -> String {
    let mut parts = Vec::new();
    match status {
        FileStatus::Added => parts.push("new file".to_owned()),
        FileStatus::Deleted => parts.push("deleted".to_owned()),
        FileStatus::Modified | FileStatus::Renamed => {}
    }
    if added > 0 {
        parts.push(format!("{added} added"));
    }
    if removed > 0 {
        parts.push(format!("{removed} removed"));
    }
    if comments > 0 {
        parts.push(count_of(comments, "comment"));
    }
    if read {
        parts.push("read".to_owned());
    }
    parts.join(", ")
}

pub fn show(hidden: &ReviewBreak) -> String {
    format!("Show {}", count_of(hidden.hidden, "line"))
}

pub fn whole(whole: &ReviewWhole) -> &'static str {
    match whole.of {
        ReviewWholeOf::Function => "Whole function",
        ReviewWholeOf::Type => "Whole type",
        ReviewWholeOf::Value => "Whole value",
    }
}

pub fn lines(first: u32, last: u32) -> String {
    match first == last {
        true => format!("Line {first}"),
        false => format!("Lines {first}–{last}"),
    }
}

/// What is picked, from its first row and its last.
pub fn picked<'a>(picked: &ReviewPicked, rows: impl Iterator<Item = &'a ReviewRow>) -> String {
    let ends: Vec<_> = rows
        .filter(|row| row.key == picked.first || row.key == picked.last)
        .map(|row| match &row.of {
            ReviewRowOf::Line(line) => line.new_line.or(line.old_line),
            _ => None,
        })
        .collect();
    match (
        ends.first().copied().flatten(),
        ends.last().copied().flatten(),
    ) {
        (Some(first), last) => lines(first, last.unwrap_or(first)),
        _ => "The whole file".to_owned(),
    }
}

/// In the empty field of a comment.
pub fn comment_on(first: Option<u32>, last: Option<u32>) -> String {
    match (first, last) {
        (Some(first), Some(last)) if first < last => {
            format!("Comment on {} lines", last - first + 1)
        }
        (Some(first), _) if first > 0 => format!("Comment on line {first}"),
        _ => COMMENT_ON_FILE.to_owned(),
    }
}

/// Over a comment's words.
pub fn comment(comment: &ReviewCommentRow) -> String {
    let mut parts = vec![match comment.state {
        ReviewCommentState::Draft => "Draft".to_owned(),
        ReviewCommentState::Sent { round } => format!("Sent in round {round}"),
    }];
    match comment.at {
        ReviewCommentAt::File => parts.push("On the file".to_owned()),
        ReviewCommentAt::Outdated => parts.push("Outdated".to_owned()),
        ReviewCommentAt::Lines { start, end } if !comment.snippet.is_empty() => {
            parts.push(lines(start, end));
        }
        ReviewCommentAt::Lines { .. } => {}
    }
    if comment.changed_near {
        parts.push("The code near it changed".to_owned());
    }
    parts.join(" · ")
}

/// What became of a comment, or of its lines, while it is written.
pub fn writing(writing: &ReviewWritingView) -> String {
    let mut said = Vec::new();
    match &writing.of {
        WrittenOf::New | WrittenOf::Draft => {}
        WrittenOf::Sent { round } => said.push(format!(
            "Sent in round {round}: the agent has the words as they were."
        )),
        WrittenOf::SentMeanwhile { round } => said.push(format!(
            "Sent in round {round} while you changed it: these words are saved as a comment of their own."
        )),
        WrittenOf::Deleted => {
            said.push("Deleted while you changed it: saving puts it back.".to_owned());
        }
    }
    match writing.at {
        SeatAt::Lines => {}
        SeatAt::Hidden => said.push("Its lines aren’t shown just now.".to_owned()),
        SeatAt::Changed => said.push("Its lines have changed since.".to_owned()),
    }
    if writing.lost {
        said.push(
            "The device no longer has the code this was begun on: refreshing finds its lines again."
                .to_owned(),
        );
    }
    said.join(" ")
}

pub fn round(number: u32) -> String {
    format!("Round {number}")
}

pub fn instead(why: TextInstead) -> &'static str {
    match why {
        TextInstead::NotHeld => {
            "The agent’s device no longer holds this round, so this is what the agent read."
        }
        TextInstead::Unreachable => {
            "The agent’s device can’t be reached and none of this round was loaded, so this is what the agent read."
        }
    }
}

/// A line's side, for somebody who cannot see its colour.
pub fn side(kind: LineKind) -> &'static str {
    match kind {
        LineKind::Added => "Added",
        LineKind::Removed => "Removed",
        LineKind::Context => "Line",
    }
}

pub fn discard(comments: u32) -> String {
    format!("Discard {}?", count_of(comments, "draft"))
}

pub const DISCARD_DETAIL: &str = "Comments not yet sent are deleted. Sent comments stay.";
pub const START_OVER: &str = "Start the review over?";
pub const START_OVER_DETAIL: &str = "Every comment on it is deleted, sent or not, and the next look is a first look. The chat keeps what was sent.";

//! The review page: an agent's changes as one snapshot of its working tree
//! shows them, with the person's comments placed on their lines, composed
//! once here so the terminal, the Mac and the iPhone draw the same rows.
//!
//! The page is a function of the review's summary as its host answered it,
//! the file bodies and extra lines fetched for it, and the person's own
//! choices ([`ReviewPageState`]). Highlighting arrives with the file bodies,
//! worked out on the host from whole files; changed words are worked out
//! here. A page is drawn as it comes: the rows are in reading order, and a
//! selection of them becomes a comment's anchor through [`anchor`].

use std::borrow::Borrow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use wire::{ReviewComment, ReviewFileDiff, ReviewLine, ReviewSummary};

use ui_format::code::{LineKind, TokenKind};
use crate::card::overview::FileStatus;
use crate::review::diff_rows::{Body, CodeRows, FileMaking, Place, outline};
use ui_format::scopes::CodeScope;

/// Which comparison the page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum)]
pub enum ReviewView {
    /// Everything on the branch: from the base commit to the snapshot.
    All,
    /// From the last round's snapshot to this one, limited to what is
    /// still part of the agent's change.
    SinceLast,
}

/// The person's own choices on a page, which the client keeps and hands
/// back each time the page is composed. Everything else comes from the
/// agent's host.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewPageState {
    /// The view switched to; none for the one a look opens on: since your
    /// last review once a round has been sent, all changes before.
    pub view: Option<ReviewView>,
    /// Files the person folded (true) or opened (false), by path. Others
    /// start as they come: folded when read, or generated, a lock file,
    /// vendored or large, and open otherwise.
    pub folds: BTreeMap<String, bool>,
    /// Outdated comments the person opened, by id; they start folded.
    pub opened_comments: Vec<Vec<u8>>,
    /// The lines asked for out of the breaks, answered or not.
    pub asked: Vec<ReviewContextAsk>,
    /// What the client learned that the summary does not say.
    pub notices: Vec<ReviewNotice>,
}

impl ReviewPageState {
    /// Opens a folded outdated comment or folds an opened one.
    pub fn toggle_comment(&mut self, id: &[u8]) {
        match self.opened_comments.iter().position(|opened| opened == id) {
            Some(at) => {
                self.opened_comments.remove(at);
            }
            None => self.opened_comments.push(id.to_owned()),
        }
    }
}

/// Something the client learned about the review that its summary does not
/// carry: from the agent's row, or from a call that failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewNotice {
    /// The working tree changed after the summary was read: the agent's
    /// row says so, or a newer summary was held back so the page does not
    /// change under the reader.
    Moved,
    /// The agent's folder is not a git repository, so it has no review.
    NotARepository,
    /// A round's commits can no longer be read on the agent's host, as
    /// after a rebase and garbage collection: since your last review, or the
    /// round's own page, shows each comment with the code stored with it
    /// instead.
    RoundGone,
    /// A snapshot of the working tree could not be taken; what the host
    /// said.
    SnapshotFailed { message: String },
    /// The agent's host cannot be reached: the page reads what was loaded,
    /// and changes wait for the host.
    Unreachable,
}

/// One file section's complete rows (`File` head followed by its body rows),
/// carried in an incremental [`ReviewPagePatch`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewFilePatch {
    pub path: String,
    pub rows: Vec<ReviewRow>,
}

/// Incremental update to an open [`ReviewPage`]: carries updated page metadata
/// plus only the file sections whose rows changed since the last hand-over.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewPagePatch {
    #[uniffi(default = None)]
    pub header: Option<ReviewHeader>,
    pub banners: Vec<ReviewBanner>,
    #[uniffi(default = None)]
    pub empty: Option<ReviewEmpty>,
    pub to_fetch: Vec<String>,
    pub opening: bool,
    pub files: Vec<ReviewFilePatch>,
}

/// One file's rows on a composed page: its head, then its body's. A row that
/// reads as it did is the same one after the page moves.
pub type ReviewFileRows = Arc<[Arc<ReviewRow>]>;

/// What a [`ReviewPageComposer`] hands over on each update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewComposed {
    /// Nothing moved since the last hand-over.
    Unchanged,
    /// Full replacement (opening, view switch, snapshot change, or file list change).
    Whole(ReviewPage),
    /// Incremental per-file patch (batch arrival, file fold, comment edit, or context load).
    Patch(ReviewPagePatch),
}

/// The review page, in reading order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewPage {
    /// None until the review has opened, and where there is none.
    #[uniffi(default = None)]
    pub header: Option<ReviewHeader>,
    /// Said above the files, in order.
    pub banners: Vec<ReviewBanner>,
    pub rows: Vec<ReviewRow>,
    /// Set when the view shown has nothing to review. Since your last
    /// review can be empty of changes and still list earlier comments.
    #[uniffi(default = None)]
    pub empty: Option<ReviewEmpty>,
    /// The files whose bodies the page still needs for its view: the open
    /// ones first, each kind in page order. A folded file's body says which
    /// functions its change touches and is searched, so it is needed too; one
    /// flagged to be passed over is not until it is opened. A client asks for
    /// them in batches and composes the page again as each answer arrives.
    pub to_fetch: Vec<String>,
    /// The review is still being opened: there is no summary yet and
    /// nothing went wrong.
    pub opening: bool,
}

/// What the page is of, and what can be done to it as a whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewHeader {
    /// The branch the change is counted against; empty when none was found
    /// and the change is the uncommitted work alone.
    pub base_branch: String,
    /// The commit all changes are compared against.
    pub base_commit: String,
    /// The snapshot the page shows: every line number on it is the
    /// snapshot's, but a removed line's, which is the compared commit's.
    pub snapshot: String,
    pub view: ReviewView,
    /// The commit the view shown compares the snapshot against: the base
    /// commit, or the last round's snapshot.
    pub compared_with: String,
    /// For since your last review, the base commit the last round's
    /// snapshot was shown against, which with `base_commit` decides what of
    /// the change since is the agent's; empty for all changes.
    pub compared_base: String,
    /// The views the person can switch between, in order: since your last
    /// review is offered once a round has been sent.
    pub views: Vec<ReviewViewTab>,
    /// Rounds sent so far.
    pub rounds: u32,
    /// The files the view shown lists as changed, and their lines.
    pub files: u32,
    pub added: u32,
    pub removed: u32,
    /// Of `files`, how many are marked read.
    pub read: u32,
    /// Comments not yet sent.
    pub drafts: u32,
    /// Sent comments still on the review.
    pub sent: u32,
    /// Discarding drafts is offered: there are some.
    pub discard_drafts: bool,
    /// Starting over, which deletes the review, is offered.
    pub start_over: bool,
}

/// One of the views, as the switch between them shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewViewTab {
    pub view: ReviewView,
    /// The changed files it lists.
    pub files: u32,
}

/// Something said above the files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ReviewBanner {
    /// Drafts hold the page on the snapshot they were written on, and the
    /// tree has changed since: refreshing moves them onto a new snapshot.
    ChangedSinceYouStarted,
    /// The agent changed code since this snapshot: refreshing shows it.
    ChangedSince,
    /// The refresh that took this snapshot moved this many drafts onto it;
    /// those whose lines were edited are now comments on their files.
    MovedDrafts {
        count: u32,
    },
    /// A merge or rebase was under way when the snapshot was taken, so
    /// conflicted files hold their markers as content.
    MergeUnderway,
    NotARepository,
    /// The round's snapshot is gone from the agent's host: its comments
    /// show with the code stored with them.
    RoundGone,
    SnapshotFailed {
        message: String,
    },
    Unreachable,
}

/// Why the view shown has nothing in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ReviewEmpty {
    /// Nothing is left to review: no change and no comment.
    Nothing,
    /// Nothing changed since the last round; all changes still has the
    /// change.
    NothingSince,
}

/// One row of the page, with a key that names it across compositions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewRow {
    pub key: String,
    pub of: ReviewRowOf,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ReviewRowOf {
    /// A file's head; its rows follow until the next head.
    File(ReviewFileHead),
    Comment(ReviewCommentRow),
    Line(ReviewCodeLine),
    /// Lines of the snapshot not shown, and what showing more of them offers.
    Break(ReviewBreak),
    /// The file's body is still being fetched.
    Loading {
        path: String,
    },
    /// The file's change has no lines to show.
    NoLines {
        path: String,
        why: ReviewNoLines,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ReviewNoLines {
    Binary,
    /// Over the size the host shows without asking.
    TooLarge,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewFileHead {
    /// From the repository's top.
    pub path: String,
    /// Where a renamed file was before.
    #[uniffi(default = None)]
    pub old_path: Option<String>,
    pub status: FileStatus,
    /// Its lines added and removed in the view shown.
    pub added: u32,
    pub removed: u32,
    pub binary: bool,
    /// The language its code is highlighted as ("rust", "tsx"); empty when
    /// none is known for it.
    pub language: String,
    pub flags: Vec<ReviewFileFlag>,
    /// Its body is folded away; its head still counts its comments.
    pub folded: bool,
    /// Marked read, at the content the page shows.
    pub read: bool,
    /// Lines were opened out of its breaks, so showing only its changes again
    /// is offered.
    pub opened: bool,
    /// It changed since the last round's snapshot; false before the first.
    pub changed_since_last: bool,
    /// False for a file no longer part of the change, listed only for the
    /// comments on it.
    pub in_change: bool,
    /// Comments on the file, on its lines or on it whole.
    pub comments: u32,
    /// The functions, types and values its change touches, on either side, so
    /// a deleted one still shows: the innermost, without those around them.
    /// Empty until its body is fetched.
    pub outline: ReviewOutline,
    /// Where the lines shown of it sit in the code, which each names by its
    /// place here ([`ReviewCodeLine::scope`]).
    pub scopes: Vec<CodeScope>,
}

/// What a reader may want to pass over; a flagged file starts folded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ReviewFileFlag {
    Generated,
    Lockfile,
    Vendored,
    Large,
}

/// The definitions a file's change touches, shared by every head and list
/// of files that shows them: a file of thousands of functions is not copied
/// each time a comment is written in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewOutline(Arc<Vec<ReviewOutlineEntry>>);

impl From<Vec<ReviewOutlineEntry>> for ReviewOutline {
    fn from(entries: Vec<ReviewOutlineEntry>) -> Self {
        Self(Arc::new(entries))
    }
}

impl std::ops::Deref for ReviewOutline {
    type Target = [ReviewOutlineEntry];

    fn deref(&self) -> &[ReviewOutlineEntry] {
        &self.0
    }
}

impl Serialize for ReviewOutline {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

uniffi::custom_type!(ReviewOutline, Vec<ReviewOutlineEntry>, {
    lower: |outline| (*outline.0).clone(),
    try_lift: |entries| Ok(ReviewOutline::from(entries)),
});

/// A definition a file's change touches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewOutlineEntry {
    /// What it is, in the language's words ("fn", "impl Display for"), and
    /// its name, which its label is put together from; the first is empty for
    /// a label of one word.
    pub word: String,
    pub name: String,
    /// Its label and those around it, outermost first.
    pub scope: Vec<String>,
    /// The change's lines in it.
    pub added: u32,
    pub removed: u32,
    /// The change deleted it.
    pub gone: bool,
    /// The key of the row its change starts at, once its file is open.
    pub target: String,
}

/// One line of code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewCodeLine {
    pub path: String,
    pub kind: LineKind,
    /// Its number in the compared commit, for a removed or context line.
    #[uniffi(default = None)]
    pub old_line: Option<u32>,
    /// Its number in the snapshot, for an added or context line.
    #[uniffi(default = None)]
    pub new_line: Option<u32>,
    /// Without its line ending.
    pub text: String,
    /// The text in order, each run one token kind and either changed or
    /// not: on a line edited rather than written anew, the words that
    /// differ from its partner on the other side are changed.
    pub runs: Vec<ReviewRun>,
    /// A comment placed on the page covers this line.
    pub commented: bool,
    /// Opened out of a break, outside the change's hunks.
    pub extra: bool,
    /// Where it sits: an index into its file's [`ReviewFileHead::scopes`];
    /// none outside every definition.
    #[uniffi(default = None)]
    pub scope: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewRun {
    /// Byte length in UTF-8 of this run inside [`ReviewCodeLine::text`].
    pub len: u32,
    pub kind: TokenKind,
    pub changed: bool,
}

impl ReviewCodeLine {
    /// Iterates the line's runs as slices of [`Self::text`], clamping cleanly
    /// to valid UTF-8 character boundaries.
    pub fn run_slices(&self) -> Vec<(&str, TokenKind, bool)> {
        let mut out = Vec::with_capacity(self.runs.len());
        let mut at = 0usize;
        for run in &self.runs {
            let mut end = (at + run.len as usize).min(self.text.len());
            while end < self.text.len() && !self.text.is_char_boundary(end) {
                end += 1;
            }
            if end > at {
                out.push((&self.text[at..end], run.kind, run.changed));
                at = end;
            }
        }
        out
    }
}

/// Lines of the snapshot between what is shown, hidden away. It says where
/// the code beside it sits, and what opening more of it offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewBreak {
    pub path: String,
    /// How many lines it hides.
    pub hidden: u32,
    /// The definitions around the code below it (above it, at the file's
    /// end), outermost first, when their start or end is hidden here: what
    /// the reader can no longer see. Empty otherwise, and the count says
    /// enough.
    pub scope: Vec<String>,
    /// All of it at once, the only offer of a short one.
    #[uniffi(default = None)]
    pub all: Option<ReviewLines>,
    /// The whole function, type or value the code beside it is in.
    #[uniffi(default = None)]
    pub whole: Option<ReviewWhole>,
    /// The lines before the code below it.
    #[uniffi(default = None)]
    pub up: Option<ReviewLines>,
    /// The lines after the code above it.
    #[uniffi(default = None)]
    pub down: Option<ReviewLines>,
    /// Lines of it were asked for and have not come yet.
    pub loading: bool,
}

/// Lines a break offers to show, both ends included, from 1.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Record)]
pub struct ReviewLines {
    pub start: u32,
    pub end: u32,
    /// The key of the row that stays where it is on screen as they open: the
    /// code the reader had beside the break.
    pub hold: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewWhole {
    pub lines: ReviewLines,
    pub of: ReviewWholeOf,
    /// How long it is.
    pub count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ReviewWholeOf {
    Function,
    Type,
    Value,
}

/// Lines of a file asked for out of its breaks.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReviewContextAsk {
    pub path: String,
    /// The snapshot they are read from.
    pub commit: String,
    /// Both ends included, from 1.
    pub start: u32,
    pub end: u32,
}

/// A comment, where the page places it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewCommentRow {
    pub id: wire::ByteKey,
    /// The file it is on in the snapshot.
    pub path: String,
    pub text: String,
    pub state: ReviewCommentState,
    pub at: ReviewCommentAt,
    /// A sent comment whose code nearby changed since the round it was
    /// sent in.
    pub changed_near: bool,
    /// Where its lines sat in the code, outermost first.
    pub scope: Vec<String>,
    /// The code it was written on, as stored when it was saved, when it is
    /// not drawn under its lines: outdated, moved to its file, on lines the
    /// view shown does not reach, or on a file not yet fetched. Empty for a
    /// comment drawn under its lines and for one written on a whole file.
    pub snippet: Vec<ReviewCodeLine>,
    /// Folded to one line: an outdated comment until the person opens it.
    pub folded: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ReviewCommentState {
    Draft,
    /// Sent in the round numbered, from 1.
    Sent {
        round: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum ReviewCommentAt {
    /// On these lines: the snapshot's numbers, or the compared commit's for
    /// a comment on removed lines.
    Lines { start: u32, end: u32 },
    /// On the whole file: written so, or a draft whose lines were edited.
    File,
    /// A sent comment whose lines were edited or deleted since.
    Outdated,
}

/// Where a new comment goes: the commit holding its lines, the file and
/// the lines, both ends included; zero to zero for the whole file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct ReviewAnchor {
    pub commit: String,
    pub path: String,
    pub start: u32,
    pub end: u32,
}

impl ReviewAnchor {
    /// As the review's edit takes it.
    pub fn to_wire(&self) -> wire::ReviewAnchor {
        wire::ReviewAnchor {
            commit: self.commit.clone(),
            path: self.path.clone(),
            lines: Some(wire::ReviewLineRange {
                start: self.start,
                end: self.end,
            }),
        }
    }
}

/// The review chip an agent's composer shows while its review holds
/// drafts: "Review · 3 comments".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct ReviewChip {
    /// Drafts it would send.
    pub comments: u32,
    /// The tree has changed since the drafts' snapshot.
    pub moved: bool,
}

/// The chip, from the review's entry on the agent's row; none while the
/// agent has no review or its review holds no drafts.
pub fn review_chip(agent: &wire::Agent) -> Option<ReviewChip> {
    let entry = agent.review.clone()?;
    (entry.drafts > 0).then_some(ReviewChip {
        comments: entry.drafts,
        moved: entry.moved,
    })
}

/// Stateful per-file review page composer that caches composed file rows across
/// progressive batches, file folds, comment edits, and context loads, emitting
/// incremental [`ReviewPagePatch`]es when the file order and snapshot stay
/// unchanged.
impl std::fmt::Debug for ReviewPageComposer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReviewPageComposer")
            .field("sections", &self.sections.len())
            .finish()
    }
}

#[derive(Default)]
pub struct ReviewPageComposer {
    next_version: u64,
    files: HashMap<String, CachedFile>,
    /// Current composed page metadata and ordered file sections (used both for
    /// [`Self::read`] and O(log F) [`Self::anchor`]).
    header: Option<ReviewHeader>,
    banners: Vec<ReviewBanner>,
    empty: Option<ReviewEmpty>,
    to_fetch: Vec<String>,
    opening: bool,
    sections: Vec<ComposedSection>,
    /// Last handed-over state, used both to emit incremental patches and to
    /// resolve [`Self::anchor`] against the page currently displayed.
    handed: Option<Handed>,
    /// Files being made ahead of being composed ([`Self::prepare`]).
    preparing: HashMap<String, Preparing>,
}

/// A file being made in steps, and what its rows are made from beside its
/// body: made from other lines asked for, they are made again.
struct Preparing {
    diff: Arc<ReviewFileDiff>,
    snapshot: String,
    asked: Vec<(ReviewContextAsk, bool)>,
    making: FileMaking,
}

struct Handed {
    basis: Option<HandedBasis>,
    meta: ReviewPageMeta,
    versions: HashMap<String, u64>,
    sections: Vec<(usize, ReviewFileRows)>,
}

struct CachedFile {
    input: CachedInput,
    code: Option<CachedCode>,
    version: u64,
    rows: ReviewFileRows,
}

/// What a file's body alone says, kept apart so that a comment written
/// beside its lines, or its folding, costs only that.
struct CachedCode {
    /// Retains the diff `Arc` so pointer equality never suffers ABA reuse.
    diff: Arc<ReviewFileDiff>,
    outline: ReviewOutline,
    /// None until the file is open.
    rows: Option<CodeRows>,
}

/// Everything but its body that one file section's rows are composed from.
#[derive(PartialEq)]
struct CachedInput {
    snapshot: String,
    compared: String,
    /// None for a file no longer part of the change, listed for its comments.
    file: Option<wire::ChangedFile>,
    folded: bool,
    read: bool,
    in_view: bool,
    changed_since_last: bool,
    snippets_only: bool,
    comments: Vec<(ReviewComment, bool)>,
    /// The lines asked for, and whether they came.
    asked: Vec<(ReviewContextAsk, bool)>,
}

struct ComposedSection {
    path: String,
    row_offset: usize,
    version: u64,
    rows: ReviewFileRows,
}

#[derive(PartialEq, Eq)]
struct HandedBasis {
    snapshot: String,
    view: ReviewView,
    compared_with: String,
    file_order: Vec<String>,
}

/// A composed page but its rows; each as [`ReviewPage`] has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewPageMeta {
    pub header: Option<ReviewHeader>,
    pub banners: Vec<ReviewBanner>,
    pub empty: Option<ReviewEmpty>,
    pub to_fetch: Vec<String>,
    pub opening: bool,
}

impl ReviewPageComposer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes the rows of a file not yet composed, about `room` of its lines
    /// and definitions at a time, so that a file of thousands of lines is
    /// made over several short steps. Says how much room is left once all
    /// are made; none while some are left. Composed once made, the file
    /// costs only the placing of its rows.
    pub fn prepare(
        &mut self,
        diff: &Arc<ReviewFileDiff>,
        snapshot: &str,
        context: &[(ReviewContextAsk, Vec<ReviewLine>)],
        asked: &[ReviewContextAsk],
        room: usize,
    ) -> Option<usize> {
        let opened = HashSet::new();
        let place = Place {
            snapshot,
            compared: "",
            context,
            asked,
            opened: &opened,
        };
        let path = &diff.path;
        let asked: Vec<_> = place
            .asked_of(path)
            .map(|ask| (ask.clone(), place.answer(ask).is_some()))
            .collect();
        let made_of = |preparing: &Preparing| {
            Arc::ptr_eq(&preparing.diff, diff)
                && preparing.snapshot == snapshot
                && preparing.asked == asked
        };
        let mut preparing = match self.preparing.remove(path) {
            Some(preparing) if made_of(&preparing) => preparing,
            _ => Preparing {
                diff: diff.clone(),
                snapshot: snapshot.to_owned(),
                asked,
                making: FileMaking::of(diff),
            },
        };
        let left = preparing.making.make(&place, path, diff, room);
        let done = preparing.making.done(diff);
        self.preparing.insert(path.clone(), preparing);
        done.then_some(left)
    }

    /// Composes the latest state into the cache and returns what changed since
    /// the last hand-over (or a [`ReviewComposed::Whole`] when `whole` is true
    /// or the snapshot/view/file-list changed).
    pub fn hand_over(
        &mut self,
        summary: Option<&ReviewSummary>,
        files: impl FnOnce(ReviewView) -> Vec<Arc<ReviewFileDiff>>,
        context: &[(ReviewContextAsk, Vec<ReviewLine>)],
        state: &ReviewPageState,
        whole: bool,
    ) -> ReviewComposed {
        let meta = self.compose(summary, files, context, state);
        let basis = self.header.as_ref().map(|h| HandedBasis {
            snapshot: h.snapshot.clone(),
            view: h.view,
            compared_with: h.compared_with.clone(),
            file_order: self.sections.iter().map(|s| s.path.clone()).collect(),
        });

        let can_patch = !whole
            && basis.is_some()
            && self
                .handed
                .as_ref()
                .is_some_and(|handed| handed.basis.is_some() && handed.basis == basis);

        if can_patch {
            let handed = self.handed.as_ref().expect("checked above");
            let mut changed_files = Vec::new();
            for section in &self.sections {
                if handed.versions.get(&section.path).copied() != Some(section.version) {
                    changed_files.push(ReviewFilePatch {
                        path: section.path.clone(),
                        rows: section.rows.iter().map(|row| (**row).clone()).collect(),
                    });
                }
            }
            if changed_files.is_empty() && handed.meta == meta {
                return ReviewComposed::Unchanged;
            }
            self.record_handed(basis, meta.clone());
            return ReviewComposed::Patch(ReviewPagePatch {
                header: meta.header,
                banners: meta.banners,
                empty: meta.empty,
                to_fetch: meta.to_fetch,
                opening: meta.opening,
                files: changed_files,
            });
        }

        if !whole
            && basis.is_none()
            && self
                .handed
                .as_ref()
                .is_some_and(|handed| handed.basis.is_none() && handed.meta == meta)
        {
            return ReviewComposed::Unchanged;
        }

        let page = self.materialize();
        self.record_handed(basis, meta);
        ReviewComposed::Whole(page)
    }

    /// Brings the page level with what it is composed from, for a client that
    /// reads its rows where they are ([`Self::files`]).
    pub fn compose(
        &mut self,
        summary: Option<&ReviewSummary>,
        files: impl FnOnce(ReviewView) -> Vec<Arc<ReviewFileDiff>>,
        context: &[(ReviewContextAsk, Vec<ReviewLine>)],
        state: &ReviewPageState,
    ) -> ReviewPageMeta {
        self.compose_into_state(summary, files, context, state);
        ReviewPageMeta {
            header: self.header.clone(),
            banners: self.banners.clone(),
            empty: self.empty,
            to_fetch: self.to_fetch.clone(),
            opening: self.opening,
        }
    }

    /// The files of the page composed last, in page order, each with its
    /// path.
    pub fn files(&self) -> impl Iterator<Item = (&str, &ReviewFileRows)> {
        let sections = self.sections.iter();
        sections.map(|section| (section.path.as_str(), &section.rows))
    }

    fn record_handed(&mut self, basis: Option<HandedBasis>, meta: ReviewPageMeta) {
        let mut versions = HashMap::with_capacity(self.sections.len());
        let mut sections = Vec::with_capacity(self.sections.len());
        for section in &self.sections {
            versions.insert(section.path.clone(), section.version);
            sections.push((section.row_offset, section.rows.clone()));
        }
        self.handed = Some(Handed {
            basis,
            meta,
            versions,
            sections,
        });
    }

    /// Composes the current state and returns a full [`ReviewPage`], updating
    /// the handed-over baseline so subsequent [`Self::hand_over`] calls can
    /// send incremental patches.
    pub fn read(
        &mut self,
        summary: Option<&ReviewSummary>,
        files: impl FnOnce(ReviewView) -> Vec<Arc<ReviewFileDiff>>,
        context: &[(ReviewContextAsk, Vec<ReviewLine>)],
        state: &ReviewPageState,
    ) -> ReviewPage {
        match self.hand_over(summary, files, context, state, true) {
            ReviewComposed::Whole(page) => page,
            _ => unreachable!("whole=true always returns Whole"),
        }
    }

    /// Composes the current state into a [`ReviewPage`] without advancing the
    /// handed-over baseline (for callers that only inspect `page()`).
    pub fn snapshot(
        &mut self,
        summary: Option<&ReviewSummary>,
        files: impl FnOnce(ReviewView) -> Vec<Arc<ReviewFileDiff>>,
        context: &[(ReviewContextAsk, Vec<ReviewLine>)],
        state: &ReviewPageState,
    ) -> ReviewPage {
        self.compose_into_state(summary, files, context, state);
        self.materialize()
    }

    /// Returns only the composed header and pending `to_fetch` paths without
    /// cloning all composed rows (used by fetch and context callers).
    pub fn meta(
        &mut self,
        summary: Option<&ReviewSummary>,
        files: impl FnOnce(ReviewView) -> Vec<Arc<ReviewFileDiff>>,
        context: &[(ReviewContextAsk, Vec<ReviewLine>)],
        state: &ReviewPageState,
    ) -> (Option<ReviewHeader>, Vec<String>) {
        self.compose_into_state(summary, files, context, state);
        (self.header.clone(), self.to_fetch.clone())
    }

    /// Anchor for a selection of rows `[from..=to]` in the last handed-over
    /// page, resolved directly over the cached per-file sections without
    /// flattening.
    pub fn anchor(&self, from: usize, to: usize) -> Option<ReviewAnchor> {
        let handed = self.handed.as_ref()?;
        let header = handed.meta.header.as_ref()?;
        let (from, to) = (from.min(to), from.max(to));
        let total = handed
            .sections
            .last()
            .map_or(0, |(offset, rows)| offset + rows.len());
        if to >= total {
            return None;
        }
        let sec_from = handed
            .sections
            .partition_point(|(offset, rows)| offset + rows.len() <= from);
        let sec_to = handed
            .sections
            .partition_point(|(offset, rows)| offset + rows.len() <= to);
        // Selections across files never produce an anchor.
        if sec_from != sec_to {
            return None;
        }
        let (row_offset, rows) = handed.sections.get(sec_from)?;
        let local_from = from - row_offset;
        let local_to = to - row_offset;
        anchor_in_rows(header, rows, local_from, local_to)
    }

    /// The header of the page handed over last.
    pub fn header(&self) -> Option<&ReviewHeader> {
        self.handed.as_ref()?.meta.header.as_ref()
    }

    /// The heads of the files the page handed over last lists, in page order.
    pub(crate) fn heads(&self) -> impl Iterator<Item = &ReviewFileHead> {
        let sections = self.handed.iter().flat_map(|handed| &handed.sections);
        sections.filter_map(|(_, rows)| file_head(rows))
    }

    fn materialize(&self) -> ReviewPage {
        let total = self
            .sections
            .last()
            .map_or(0, |s| s.row_offset + s.rows.len());
        let mut rows = Vec::with_capacity(total);
        for section in &self.sections {
            rows.extend(section.rows.iter().map(|row| (**row).clone()));
        }
        ReviewPage {
            header: self.header.clone(),
            banners: self.banners.clone(),
            rows,
            empty: self.empty,
            to_fetch: self.to_fetch.clone(),
            opening: self.opening,
        }
    }

    fn compose_into_state(
        &mut self,
        summary: Option<&ReviewSummary>,
        files: impl FnOnce(ReviewView) -> Vec<Arc<ReviewFileDiff>>,
        context: &[(ReviewContextAsk, Vec<ReviewLine>)],
        state: &ReviewPageState,
    ) {
        self.banners.clear();
        self.to_fetch.clear();
        self.sections.clear();
        self.empty = None;
        self.header = None;
        self.opening = false;

        let noticed = |notice: &ReviewNotice| state.notices.contains(notice);
        let failures = state.notices.iter().filter_map(|notice| {
            Some(match notice {
                ReviewNotice::Moved => return None,
                ReviewNotice::NotARepository => ReviewBanner::NotARepository,
                ReviewNotice::RoundGone => ReviewBanner::RoundGone,
                ReviewNotice::SnapshotFailed { message } => ReviewBanner::SnapshotFailed {
                    message: message.clone(),
                },
                ReviewNotice::Unreachable => ReviewBanner::Unreachable,
            })
        });
        let Some(summary) = summary else {
            self.banners.extend(failures);
            self.opening = self.banners.is_empty();
            return;
        };
        let drafts = summary
            .comments
            .iter()
            .filter(|comment| comment.round.is_none())
            .count() as u32;
        if summary.stale || noticed(&ReviewNotice::Moved) {
            self.banners.push(if drafts > 0 {
                ReviewBanner::ChangedSinceYouStarted
            } else {
                ReviewBanner::ChangedSince
            });
        }
        if summary.moved_drafts > 0 {
            self.banners.push(ReviewBanner::MovedDrafts {
                count: summary.moved_drafts,
            });
        }
        if summary.merge_in_progress {
            self.banners.push(ReviewBanner::MergeUnderway);
        }
        self.banners.extend(failures);

        let view = match state.view {
            _ if summary.rounds.is_empty() => ReviewView::All,
            Some(view) => view,
            None => ReviewView::SinceLast,
        };
        let (compared_with, compared_base) = match view {
            ReviewView::All => (summary.base_commit.clone(), String::new()),
            ReviewView::SinceLast => summary
                .rounds
                .last()
                .map(|round| (round.snapshot.clone(), round.base_commit.clone()))
                .unwrap_or_default(),
        };
        let since: BTreeMap<&str, &wire::ChangedFile> = summary
            .since_last
            .iter()
            .map(|file| (file.path.as_str(), file))
            .collect();
        let changed_since = |path: &str| since.contains_key(path);

        let mut by_file: BTreeMap<String, Vec<&ReviewComment>> = BTreeMap::new();
        for comment in &summary.comments {
            let path = comment
                .placement
                .as_ref()
                .map(|placement| placement.path.as_str())
                .filter(|path| !path.is_empty())
                .or_else(|| comment.anchor.as_ref().map(|anchor| anchor.path.as_str()))
                .unwrap_or_default();
            by_file.entry(path.to_owned()).or_default().push(comment);
        }

        let listed: Vec<&wire::ChangedFile> =
            match view {
                ReviewView::All => summary.files.iter().collect(),
                ReviewView::SinceLast => {
                    let mut listed: Vec<&wire::ChangedFile> = summary.since_last.iter().collect();
                    listed.extend(summary.files.iter().filter(|file| {
                        !changed_since(&file.path) && by_file.contains_key(&file.path)
                    }));
                    listed.sort_by(|a, b| a.path.cmp(&b.path));
                    listed
                }
            };
        let outside: Vec<String> = by_file
            .keys()
            .filter(|path| !listed.iter().any(|file| file.path == **path))
            .cloned()
            .collect();

        let fetched_list = files(view);
        let fetched: HashMap<&str, &Arc<ReviewFileDiff>> = fetched_list
            .iter()
            .map(|file| (file.path.as_str(), file))
            .collect();
        let opened: HashSet<&[u8]> = state.opened_comments.iter().map(Vec::as_slice).collect();
        let snippets_only = view == ReviewView::SinceLast && noticed(&ReviewNotice::RoundGone);
        let place = Place {
            snapshot: &summary.snapshot,
            compared: &compared_with,
            context,
            asked: &state.asked,
            opened: &opened,
        };
        let marked: HashSet<&str> = summary.read_files.iter().map(String::as_str).collect();

        let (mut files_shown, mut read_shown) = (0u32, 0u32);
        let (mut added, mut removed) = (0u32, 0u32);
        let mut row_offset = 0usize;
        let mut later = Vec::new();

        let sections = listed
            .into_iter()
            .map(|file| (file.path.as_str(), Some(file)))
            .chain(outside.iter().map(|path| (path.as_str(), None)));
        let mut kept_paths: HashSet<String> = HashSet::new();
        for (path, file) in sections {
            kept_paths.insert(path.to_owned());
            let comments = by_file.get(path).map_or(&[][..], Vec::as_slice);
            let flags = file.map(flags).unwrap_or_default();
            let read = file.is_some() && marked.contains(path);
            let folded = (state.folds.get(path).copied()).unwrap_or(read || !flags.is_empty());
            let in_view = file.is_some() && (view == ReviewView::All || changed_since(path));
            if in_view && let Some(file) = file {
                files_shown += 1;
                read_shown += u32::from(read);
                added += file.added;
                removed += file.removed;
            }
            let large = flags.contains(&ReviewFileFlag::Large);
            let has_lines =
                in_view && !snippets_only && !large && file.is_some_and(|file| !file.binary);
            let diff = has_lines
                .then(|| fetched.get(path).copied().cloned())
                .flatten();
            if has_lines && diff.is_none() {
                match folded {
                    false => self.to_fetch.push(path.to_owned()),
                    true if flags.is_empty() => later.push(path.to_owned()),
                    true => {}
                }
            }
            let input = CachedInput {
                snapshot: summary.snapshot.clone(),
                compared: compared_with.clone(),
                file: file.cloned(),
                folded,
                read,
                in_view,
                changed_since_last: changed_since(path),
                snippets_only,
                comments: comments
                    .iter()
                    .map(|&comment| (comment.clone(), opened.contains(comment.id.as_slice())))
                    .collect(),
                asked: place
                    .asked_of(path)
                    .map(|ask| (ask.clone(), place.answer(ask).is_some()))
                    .collect(),
            };
            let cached = self.files.remove(path);
            let code = cached.as_ref().and_then(|cached| cached.code.as_ref());
            let same_body = match (code, &diff) {
                (Some(code), Some(diff)) => Arc::ptr_eq(&code.diff, diff),
                (None, None) => true,
                _ => false,
            };
            let cached = match cached {
                Some(cached) if same_body && cached.input == input => cached,
                cached => {
                    // The lines asked for are all that a file's code is
                    // composed from beside its body.
                    let same_code = |cached: &CachedFile| {
                        same_body
                            && cached.input.asked == input.asked
                            && cached.input.snapshot == input.snapshot
                    };
                    let code = cached.filter(same_code).and_then(|cached| cached.code);
                    // Made ahead in steps, of this body and what it is
                    // placed among.
                    let made = |preparing: &Preparing, diff: &Arc<ReviewFileDiff>| {
                        Arc::ptr_eq(&preparing.diff, diff)
                            && preparing.snapshot == input.snapshot
                            && preparing.asked == input.asked
                            && preparing.making.done(diff)
                    };
                    let prepared = match &diff {
                        Some(diff) if self.preparing.get(path).is_some_and(|p| made(p, diff)) => {
                            self.preparing.remove(path)
                        }
                        _ => None,
                    };
                    let mut code = code.or_else(|| {
                        let diff = diff.clone()?;
                        Some(match prepared {
                            Some(prepared) => {
                                let (outline, rows) = prepared.making.made();
                                CachedCode {
                                    outline: outline.into(),
                                    diff,
                                    rows: Some(rows),
                                }
                            }
                            None => CachedCode {
                                outline: outline(path, &diff).into(),
                                diff,
                                rows: None,
                            },
                        })
                    });
                    let mut head = head(path, file, flags, &input);
                    let body = match &mut code {
                        _ if !in_view || snippets_only => Body::CommentsOnly,
                        _ if file.is_some_and(|file| file.binary) => {
                            Body::NoLines(ReviewNoLines::Binary)
                        }
                        _ if large => Body::NoLines(ReviewNoLines::TooLarge),
                        Some(code) => {
                            head.outline = code.outline.clone();
                            if !folded && code.rows.is_none() {
                                code.rows = Some(place.code_rows(path, &code.diff));
                            }
                            code.rows.as_ref().map_or(Body::Loading, Body::Code)
                        }
                        None => Body::Loading,
                    };
                    self.next_version += 1;
                    let rows = place.section(head, comments, body).into();
                    CachedFile {
                        input,
                        code,
                        version: self.next_version,
                        rows,
                    }
                }
            };
            let (version, rows) = (cached.version, cached.rows.clone());
            self.files.insert(path.to_owned(), cached);
            let len = rows.len();
            self.sections.push(ComposedSection {
                path: path.to_owned(),
                row_offset,
                version,
                rows,
            });
            row_offset += len;
        }
        self.to_fetch.append(&mut later);
        self.files.retain(|path, _| kept_paths.contains(path));
        self.preparing.retain(|path, _| kept_paths.contains(path));

        let mut views = vec![ReviewViewTab {
            view: ReviewView::All,
            files: summary.files.len() as u32,
        }];
        if !summary.rounds.is_empty() {
            views.push(ReviewViewTab {
                view: ReviewView::SinceLast,
                files: summary.since_last.len() as u32,
            });
        }
        let total_rows = row_offset;
        self.empty = match view {
            _ if summary.files.is_empty() && total_rows == 0 => Some(ReviewEmpty::Nothing),
            ReviewView::SinceLast if files_shown == 0 => Some(ReviewEmpty::NothingSince),
            _ => None,
        };
        self.header = Some(ReviewHeader {
            base_branch: summary.base_branch.clone(),
            base_commit: summary.base_commit.clone(),
            snapshot: summary.snapshot.clone(),
            view,
            compared_with,
            compared_base,
            views,
            rounds: summary.rounds.len() as u32,
            files: files_shown,
            added,
            removed,
            read: read_shown,
            drafts,
            sent: summary.comments.len() as u32 - drafts,
            discard_drafts: drafts > 0,
            start_over: true,
        });
    }
}

/// The head that starts one file's rows.
pub fn file_head(rows: &[Arc<ReviewRow>]) -> Option<&ReviewFileHead> {
    match &rows.first()?.of {
        ReviewRowOf::File(head) => Some(head),
        _ => None,
    }
}

/// A file's head, before its body has said what its change touches.
fn head(
    path: &str,
    file: Option<&wire::ChangedFile>,
    flags: Vec<ReviewFileFlag>,
    input: &CachedInput,
) -> ReviewFileHead {
    let (added, removed) = match file {
        Some(file) if input.in_view => (file.added, file.removed),
        _ => (0, 0),
    };
    ReviewFileHead {
        path: path.to_owned(),
        old_path: file.and_then(|file| file.old_path.clone()),
        status: match file.map(wire::ChangedFile::status) {
            Some(wire::FileStatus::Created) => FileStatus::Added,
            Some(wire::FileStatus::Deleted) => FileStatus::Deleted,
            Some(wire::FileStatus::Renamed) => FileStatus::Renamed,
            _ => FileStatus::Modified,
        },
        added,
        removed,
        binary: file.is_some_and(|file| file.binary),
        language: file.map(|file| file.language.clone()).unwrap_or_default(),
        flags,
        folded: input.folded,
        read: input.read,
        opened: !input.folded && !input.asked.is_empty(),
        changed_since_last: input.changed_since_last,
        in_change: file.is_some(),
        comments: input.comments.len() as u32,
        outline: ReviewOutline::default(),
        scopes: Vec::new(),
    }
}

fn flags(file: &wire::ChangedFile) -> Vec<ReviewFileFlag> {
    file.flags()
        .filter_map(|flag| match flag {
            wire::FileFlag::Generated => Some(ReviewFileFlag::Generated),
            wire::FileFlag::Lockfile => Some(ReviewFileFlag::Lockfile),
            wire::FileFlag::Vendored => Some(ReviewFileFlag::Vendored),
            wire::FileFlag::Large => Some(ReviewFileFlag::Large),
            wire::FileFlag::Unspecified => None,
        })
        .collect()
}

/// The page, from the review's summary (none until it opens, or where
/// there is none), the bodies fetched for the view the page shows, the
/// answers to asks for more context, and the person's choices.
pub fn review_page(
    summary: Option<&ReviewSummary>,
    files: &[ReviewFileDiff],
    context: &[(ReviewContextAsk, Vec<ReviewLine>)],
    state: &ReviewPageState,
) -> ReviewPage {
    review_page_of(
        summary,
        |_| files.iter().cloned().map(std::sync::Arc::new).collect(),
        context,
        state,
    )
}

/// [`review_page`], with the bodies asked for once the page has decided
/// which view it shows: `files` answers those a client fetched for it. The
/// view is the one the person switched to, or the one a look opens on, and
/// the page's header says which ([`ReviewHeader::view`]).
pub fn review_page_of(
    summary: Option<&ReviewSummary>,
    files: impl FnOnce(ReviewView) -> Vec<std::sync::Arc<ReviewFileDiff>>,
    context: &[(ReviewContextAsk, Vec<ReviewLine>)],
    state: &ReviewPageState,
) -> ReviewPage {
    ReviewPageComposer::new().snapshot(summary, files, context, state)
}

/// The commit and lines a selection of rows, from one row to another in
/// either order, would be commented on: a file's head alone is the whole
/// file; otherwise the lines of one file among the rows. Added and context
/// lines are the snapshot's, so a selection holding any is on the
/// snapshot's lines among them; one of removed lines alone is on those
/// lines of the commit the view compares against, in the file as that
/// commit names it: a renamed file's old path. None for a selection with no
/// line, or across files.
pub fn anchor(page: &ReviewPage, from: usize, to: usize) -> Option<ReviewAnchor> {
    let header = page.header.as_ref()?;
    anchor_in_rows(header, &page.rows, from, to)
}

/// [`anchor`], for rows of one page wherever they are held.
pub fn anchor_in_rows<R: Borrow<ReviewRow>>(
    header: &ReviewHeader,
    all_rows: &[R],
    from: usize,
    to: usize,
) -> Option<ReviewAnchor> {
    let (from, to) = (from.min(to), from.max(to));
    let rows = all_rows.get(from..=to)?;
    if let [only] = rows
        && let ReviewRowOf::File(head) = &only.borrow().of
    {
        let commit = if head.status == FileStatus::Deleted {
            &header.compared_with
        } else {
            &header.snapshot
        };
        return Some(ReviewAnchor {
            commit: commit.clone(),
            path: head.path.clone(),
            start: 0,
            end: 0,
        });
    }
    // What the compared commit names the file: its old path when the view
    // shows it renamed.
    let mut old_path = all_rows[..from]
        .iter()
        .rev()
        .find_map(|row| match &row.borrow().of {
            ReviewRowOf::File(head) => Some(head.old_path.as_deref()),
            _ => None,
        });
    let mut path: Option<&str> = None;
    // The first and last line selected on each side, both included.
    let mut new: Option<(u32, u32)> = None;
    let mut old: Option<(u32, u32)> = None;
    let widen = |lines: &mut Option<(u32, u32)>, line: u32| {
        *lines = Some(match *lines {
            Some((first, last)) => (first.min(line), last.max(line)),
            None => (line, line),
        });
    };
    for row in rows {
        match &row.borrow().of {
            ReviewRowOf::File(head) => {
                if path.is_some_and(|path| path != head.path) {
                    return None;
                }
                path = Some(&head.path);
                old_path = Some(head.old_path.as_deref());
            }
            ReviewRowOf::Line(line) => {
                if path.is_some_and(|path| path != line.path) {
                    return None;
                }
                path = Some(&line.path);
                match (line.kind, line.new_line, line.old_line) {
                    (LineKind::Removed, _, Some(number)) => widen(&mut old, number),
                    (_, Some(number), _) => widen(&mut new, number),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    let path = path?;
    let (commit, path, (start, end)) = match (new, old) {
        (Some(lines), _) => (&header.snapshot, path, lines),
        (None, Some(lines)) => (
            &header.compared_with,
            old_path.flatten().unwrap_or(path),
            lines,
        ),
        _ => return None,
    };
    Some(ReviewAnchor {
        commit: commit.clone(),
        path: path.to_owned(),
        start,
        end,
    })
}

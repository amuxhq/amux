//! Reading what an agent changed, and writing comments on it.

use std::ops::{Deref, DerefMut};

use app_core::kit::Kind;
use app_core::review::{
    ReviewAct, ReviewMapFile, ReviewPageView, ReviewQuestion, ReviewShown, ReviewSpot,
    ReviewWritingView, SeatAt, WrittenOf,
};
use app_core::{Act, FieldId, Offer, Why};
use app_desk::DeskIntent;
use app_world::{Machine, World};
use ui_view::{LineKind, ReviewBanner, ReviewCommentState, ReviewRow, ReviewRowOf, ReviewView};

use super::support::Desk;

/// Somebody with the chat of an agent open that works in a repository.
struct Reader {
    desk: Desk,
}

impl Deref for Reader {
    type Target = Desk;

    fn deref(&self) -> &Desk {
        &self.desk
    }
}

impl DerefMut for Reader {
    fn deref_mut(&mut self) -> &mut Desk {
        &mut self.desk
    }
}

const FOLDER: &str = "code";

/// Numbered lines, some of them in other words.
fn numbered(lines: u32, changed: &[u32]) -> String {
    let line = |at| match changed.contains(&at) {
        true => format!("changed {at}\n"),
        false => format!("line {at}\n"),
    };
    (1..=lines).map(line).collect()
}

/// The person's device, and an agent on it that has changed three files:
/// the middle of a.txt, one line of b.txt, and c.txt, which is new.
fn at_the_desk() -> Reader {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    Reader::start(w, studio, studio)
}

/// The same, with the agent on another device.
fn far_away() -> Reader {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    Reader::start(w, studio, laptop)
}

impl Reader {
    fn start(w: World, studio: Machine, here: Machine) -> Self {
        studio.write("code/a.txt", &numbered(60, &[]));
        studio.write("code/b.txt", "one\ntwo\n");
        studio.repo(FOLDER);
        studio.write("code/a.txt", &numbered(60, &[30]));
        studio.write("code/b.txt", "one\nTWO\n");
        studio.write("code/c.txt", "new\n");
        let agent = studio.agent_in("fix-login", "~/code");
        Self {
            desk: Desk::open_at(w, studio, here, agent),
        }
    }

    fn does(&mut self, act: ReviewAct) {
        self.does_now(act);
        self.w.settle();
    }

    /// The same, and nothing has happened since.
    fn does_now(&mut self, act: ReviewAct) {
        let act = Act::Review(self.chat.clone(), act);
        self.app.press_stale(act);
    }

    fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    /// Looks at the review.
    fn opens(&mut self) {
        self.does(ReviewAct::Open(None));
    }

    /// Shuts the review's tab.
    fn shuts(&mut self) {
        let chat = self.chat.clone();
        self.app.press_stale(DeskIntent::CloseReview(chat));
        self.w.settle();
    }

    /// The agent writes a file and ends its turn.
    fn agent_writes(&mut self, path: &str, text: &str) {
        self.studio.write(&format!("{FOLDER}/{path}"), text);
        self.agent_says("done");
    }

    fn shown(&self) -> &ReviewShown {
        self.pane()
            .parts
            .review
            .as_ref()
            .expect("there is a review")
    }

    fn page(&self) -> &ReviewPageView {
        self.shown().page.as_ref().expect("the page is on screen")
    }

    fn banners(&self) -> &[ReviewBanner] {
        &self.page().banners
    }

    fn rows(&self) -> Vec<&ReviewRow> {
        self.pane().review.iter().collect()
    }

    /// What the page reads, a line a row.
    fn reads(&self) -> Vec<String> {
        self.rows().into_iter().map(|row| said(&row.of)).collect()
    }

    /// The rows of one file.
    fn file(&self, path: &str) -> Vec<String> {
        let reads = self.reads();
        let start = reads.iter().position(|row| *row == format!("# {path}"));
        let rows = reads[start.expect("the file is listed")..].iter();
        let rest = rows.clone().skip(1);
        let end = rest.take_while(|row| !row.starts_with('#')).count();
        rows.take(end + 1).cloned().collect()
    }

    /// The key of the only row that reads so.
    fn row(&self, reads: &str) -> String {
        let rows = self.rows().into_iter();
        let mut rows = rows.filter(|row| said(&row.of) == reads);
        let row = rows.next();
        let row = row.unwrap_or_else(|| panic!("{reads:?} is not in {:#?}", self.reads()));
        assert!(rows.next().is_none(), "{reads:?} is there twice");
        row.key.clone()
    }

    fn map(&self) -> &[ReviewMapFile] {
        &self.pane().parts.review_map
    }

    fn jumped_to(&self) -> String {
        let jump = self.page().jump.as_ref().expect("the list goes somewhere");
        let mut rows = self.rows().into_iter();
        let row = rows.find(|row| row.key == jump.row);
        said(&row.expect("it goes to a row there is").of)
    }

    /// The reader has this row at the top.
    fn looks_at(&mut self, reads: &str) {
        let row = self.row(reads);
        let path = row
            .split('/')
            .nth(1)
            .expect("a key names its file")
            .to_owned();
        let jump = self.page().jump.as_ref().map_or(0, |jump| jump.n);
        self.does(ReviewAct::Reading {
            at: Some(ReviewSpot { row, below: 4 }),
            files: vec![path],
            jump,
        });
    }

    fn writing(&self) -> &ReviewWritingView {
        self.page()
            .writing
            .as_ref()
            .expect("a comment is being written")
    }

    fn field(&self) -> FieldId {
        FieldId::ReviewComment(self.chat.clone())
    }

    fn words(&self) -> String {
        self.app.written(&self.field()).text
    }

    /// Begins a comment on the row that reads so, and types it.
    fn writes(&mut self, on: &str, words: &str) {
        let row = self.row(on);
        self.does(ReviewAct::CommentOn(row));
        let field = self.field();
        self.app.type_into(&field, words);
    }

    fn saves(&mut self) {
        let save = self.writing().save.clone();
        self.press(&save);
    }

    /// Writes a comment and saves it.
    fn comments(&mut self, on: &str, words: &str) {
        self.writes(on, words);
        self.saves();
    }

    /// The comments on the page, by their words.
    fn notes(&self) -> Vec<String> {
        let rows = self.reads().into_iter();
        rows.filter(|row| row.starts_with('"')).collect()
    }
}

/// A row as these tests read it: a file's head after a #, a folded one's
/// after ##, a line after its sign, a comment in quotation marks with its
/// round when it was sent, and a break as how much it hides.
fn said(row: &ReviewRowOf) -> String {
    match row {
        ReviewRowOf::File(head) if head.folded => format!("## {}", head.path),
        ReviewRowOf::File(head) => format!("# {}", head.path),
        ReviewRowOf::Line(line) => {
            let sign = match line.kind {
                LineKind::Added => '+',
                LineKind::Removed => '-',
                LineKind::Context => ' ',
            };
            format!("{sign}{}", line.text)
        }
        ReviewRowOf::Comment(comment) => {
            let round = match comment.state {
                ReviewCommentState::Draft => String::new(),
                ReviewCommentState::Sent { round } => format!(" ({round})"),
            };
            format!("\"{}\"{round}", comment.text)
        }
        ReviewRowOf::Break(hidden) => format!("... {}", hidden.hidden),
        ReviewRowOf::Loading { .. } => "loading".to_owned(),
        ReviewRowOf::NoLines { .. } => "no lines".to_owned(),
    }
}

#[test]
fn a_first_look_says_it_is_opening_and_then_shows_everything_changed() {
    let mut on = at_the_desk();
    on.does_now(ReviewAct::Open(None));
    assert!(on.page().opening);
    on.w.settle();
    assert!(!on.page().opening);
    assert_eq!(on.file("b.txt"), ["# b.txt", " one", "-two", "+TWO"]);
    assert_eq!(on.file("c.txt"), ["# c.txt", "+new"]);
    let header = on.page().header.as_ref().unwrap();
    assert_eq!((header.files, header.read), (3, 0));
}

#[test]
fn a_comment_goes_on_the_line_picked_and_the_page_shows_it() {
    let mut on = at_the_desk();
    on.opens();
    on.comments("+TWO", "why capitals?");
    let read = ["# b.txt", " one", "-two", "+TWO", "\"why capitals?\""];
    assert_eq!(on.file("b.txt"), read);
    assert!(on.page().writing.is_none());
    assert_eq!(on.composer().comments, Some(1));
}

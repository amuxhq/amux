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

/// An agent that has made more files than are read at once.
fn with_many_files() -> Reader {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    studio.repo(FOLDER);
    for at in 0..80 {
        studio.write(&format!("code/f{at:02}.txt"), &format!("{at}\n"));
    }
    let agent = studio.agent_in("fix-login", "~/code");
    Reader {
        desk: Desk::open_at(w, studio, studio, agent),
    }
}

/// The agent was sent a comment on c.txt, and has changed b.txt since.
fn after_a_round() -> Reader {
    let mut on = at_the_desk();
    on.opens();
    on.comments("+new", "say more");
    on.press_send();
    on.w.settle();
    on.shuts();
    on.agent_writes("b.txt", "one\nTWO\nthree\n");
    on.opens();
    on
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

    fn refreshes(&mut self) {
        let refresh = self.page().refresh.clone();
        self.press(&refresh);
    }

    fn goes_away(&mut self) {
        let (studio, here) = (self.studio, self.here);
        self.w.cut(studio, here);
    }

    fn comes_back(&mut self) {
        let (studio, here) = (self.studio, self.here);
        self.w.mend(studio, here);
        self.w.advance(10_000);
    }

    /// How many calls of a kind were made so far.
    fn calls(&self, kind: &str) -> usize {
        let story = self.w.story().join("\n");
        story.matches(&format!("request: {kind}(")).count()
    }

    /// Opens every line of the first break offered.
    fn opens_the_first_break(&mut self) {
        let rows = self.rows().into_iter();
        let hidden = rows.filter_map(|row| match &row.of {
            ReviewRowOf::Break(hidden) => Some(hidden.clone()),
            _ => None,
        });
        let hidden = hidden.clone().next().expect("some lines are hidden");
        self.does(ReviewAct::Lines {
            path: hidden.path,
            start: 1,
            end: hidden.hidden,
        });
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

#[test]
fn a_review_asked_for_before_its_chat_has_opened_comes_up_with_it() {
    let on = far_away();
    let chat = on.chat.clone();
    let mut on = Reader {
        desk: on.desk.quit(),
    };
    on.app.press_stale(DeskIntent::OpenChat(chat));
    on.opens();
    assert_eq!(on.file("c.txt"), ["# c.txt", "+new"]);
}

#[test]
fn a_review_left_before_its_chat_has_opened_is_never_begun() {
    let on = far_away();
    let chat = on.chat.clone();
    let mut on = Reader {
        desk: on.desk.quit(),
    };
    on.app.press_stale(DeskIntent::OpenChat(chat));
    on.does_now(ReviewAct::Open(None));
    on.shuts();
    assert_eq!(on.calls("OpenReview"), 0);
}

#[test]
fn a_folder_that_is_no_repository_says_so_until_it_is_one() {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    studio.write("code/notes.txt", "one\n");
    let agent = studio.agent_in("fix-login", "~/code");
    let mut on = Reader {
        desk: Desk::open_at(w, studio, studio, agent),
    };
    on.opens();
    assert_eq!(on.banners(), [ReviewBanner::NotARepository]);
    assert!(on.rows().is_empty());
    on.studio.repo(FOLDER);
    on.studio.write("code/notes.txt", "two\n");
    on.refreshes();
    assert_eq!(on.banners(), []);
    assert_eq!(on.file("notes.txt"), ["# notes.txt", "-one", "+two"]);
}

#[test]
fn a_subagent_its_provider_runs_has_no_review_of_its_own() {
    let mut desk = super::support::while_it_works();
    desk.agent_does(&[super::support::provider_subagent()]);
    let mut agents = desk.studio.agents().into_iter();
    let native = agents.find(|agent| *agent != desk.agent).unwrap();
    desk.chat = desk.here.chat(&native);
    let chat = desk.chat.clone();
    desk.open(&chat);
    let mut on = Reader { desk };
    on.opens();
    assert!(on.pane().parts.review.is_none());
}

#[test]
fn what_was_read_before_still_reads_with_the_device_away() {
    let mut on = far_away();
    on.opens();
    let read = on.reads();
    on.shuts();
    on.goes_away();
    on.opens();
    assert_eq!(on.reads(), read);
    assert_eq!(on.banners(), [ReviewBanner::Unreachable]);
    on.comes_back();
    assert_eq!(on.banners(), []);
}

#[test]
fn a_first_look_at_a_device_out_of_reach_says_why_and_comes_up_once_it_is_back() {
    let mut on = far_away();
    on.goes_away();
    on.opens();
    assert_eq!(on.banners(), [ReviewBanner::Unreachable]);
    assert!(on.page().refresh.ready().is_some());
    on.comes_back();
    assert_eq!(on.banners(), []);
    assert_eq!(on.file("c.txt"), ["# c.txt", "+new"]);
}

#[test]
fn a_refresh_the_device_cannot_do_leaves_the_page_and_says_why() {
    let mut on = at_the_desk();
    on.opens();
    let read = on.reads();
    on.studio.write("code/c.txt", "newer\n");
    // The device's git can no longer read what is staged.
    let index = on.studio.home().join("code/.git/index");
    let staged = std::fs::read(&index).unwrap();
    std::fs::write(&index, "not an index").unwrap();
    on.refreshes();
    assert_eq!(on.reads(), read);
    let failed = |banner: &ReviewBanner| matches!(banner, ReviewBanner::SnapshotFailed { .. });
    assert!(on.banners().iter().any(failed), "{:?}", on.banners());
    std::fs::write(&index, staged).unwrap();
    on.refreshes();
    assert_eq!(on.banners(), []);
    assert_eq!(on.file("c.txt"), ["# c.txt", "+newer"]);
}

#[test]
fn the_file_looked_at_loads_before_the_rest() {
    let mut on = with_many_files();
    let held = on.hold_request(Kind::GetReviewFiles);
    on.does_now(ReviewAct::Open(None));
    on.w.until_held(&held);
    let going = on.hold_reply(Kind::GetReviewFiles);
    on.does(ReviewAct::Reading {
        at: None,
        files: vec!["f39.txt".to_owned()],
        jump: 0,
    });
    on.w.until_held(&going);
    on.w.release(going);
    let after = on.hold_reply(Kind::GetReviewFiles);
    on.w.until_held(&after);
    assert_eq!(on.file("f39.txt"), ["# f39.txt", "+39"]);
    assert_eq!(
        on.file("f00.txt"),
        ["# f00.txt", "+0"],
        "the same call had room"
    );
    assert_eq!(on.file("f70.txt"), ["# f70.txt", "loading"]);
    on.w.release(after);
    on.w.settle();
    assert_eq!(on.file("f70.txt"), ["# f70.txt", "+70"]);
}

#[test]
fn files_that_did_not_come_are_asked_for_once_more_when_the_device_is_back() {
    let mut on = far_away();
    let held = on.hold_reply(Kind::GetReviewFiles);
    on.does_now(ReviewAct::Open(None));
    on.w.until_held(&held);
    on.w.lose(held);
    on.goes_away();
    assert_eq!(on.file("c.txt"), ["# c.txt", "loading"]);
    assert_eq!(on.banners(), [ReviewBanner::Unreachable]);
    on.w.advance(60_000);
    let asked = on.calls("GetReviewFiles");
    on.w.advance(60_000);
    assert_eq!(
        on.calls("GetReviewFiles"),
        asked,
        "nobody is asked out of reach"
    );
    on.comes_back();
    assert_eq!(on.file("c.txt"), ["# c.txt", "+new"]);
    assert_eq!(on.banners(), []);
}

#[test]
fn a_long_read_keeps_the_chat_under_it_open() {
    let mut on = at_the_desk();
    on.opens();
    on.w.advance(60 * 60_000);
    assert_eq!(on.file("c.txt"), ["# c.txt", "+new"]);
    on.say("thanks");
    assert_eq!(on.heard(), ["thanks"]);
}

#[test]
fn an_answer_to_a_review_that_was_shut_changes_nothing() {
    let mut on = at_the_desk();
    on.opens();
    on.shuts();
    on.agent_writes("c.txt", "newer\n");
    let held = on.hold_reply(Kind::OpenReview);
    on.does_now(ReviewAct::Open(None));
    on.w.until_held(&held);
    on.shuts();
    on.w.release(held);
    on.w.settle();
    let asked = on.hold_reply(Kind::OpenReview);
    on.does_now(ReviewAct::Open(None));
    assert_eq!(on.file("c.txt"), ["# c.txt", "+new"], "as it was left");
    on.w.release(asked);
    on.w.settle();
    assert_eq!(
        on.file("c.txt"),
        ["# c.txt", "+newer"],
        "and looked at afresh"
    );
}

// --- when the code or the review changes ------------------------------------

#[test]
fn nothing_moves_while_the_agent_goes_on_changing_code() {
    let mut on = at_the_desk();
    on.opens();
    let read = on.reads();
    on.agent_writes("c.txt", "newer\n");
    assert_eq!(on.reads(), read);
    assert_eq!(on.banners(), [ReviewBanner::ChangedSince]);
    on.refreshes();
    assert_eq!(on.file("c.txt"), ["# c.txt", "+newer"]);
    assert_eq!(on.banners(), []);
}

#[test]
fn a_refresh_changes_the_page_at_once_when_all_of_it_is_here() {
    let mut on = at_the_desk();
    on.opens();
    let read = on.reads();
    on.agent_writes("c.txt", "newer\n");
    let files = on.hold_reply(Kind::GetReviewFiles);
    let refresh = on.page().refresh.clone();
    on.app.press(&refresh);
    on.w.until_held(&files);
    assert_eq!(on.reads(), read);
    assert_eq!(on.page().refresh, Offer::Disabled(Why::Working));
    on.w.release(files);
    on.w.settle();
    let now = on.reads();
    assert!(now.contains(&"+newer".to_owned()) && !now.contains(&"loading".to_owned()));
}

#[test]
fn a_refresh_moves_the_comments_waiting_to_where_their_lines_are_now() {
    let mut on = at_the_desk();
    on.opens();
    on.comments("+TWO", "why capitals?");
    on.comments("+new", "say more");
    on.studio.write("code/b.txt", "zero\none\nTWO\n");
    on.agent_writes("c.txt", "newer\n");
    assert_eq!(on.banners(), [ReviewBanner::ChangedSinceYouStarted]);
    on.refreshes();
    assert_eq!(on.banners(), [ReviewBanner::MovedDrafts { count: 2 }]);
    let moved = [
        "# b.txt",
        "+zero",
        " one",
        "-two",
        "+TWO",
        "\"why capitals?\"",
    ];
    assert_eq!(on.file("b.txt"), moved);
    // The line it was on was edited, so it is on the file, with that line.
    assert_eq!(on.file("c.txt"), ["# c.txt", "\"say more\"", "+newer"]);
    let key = on.row("\"say more\"");
    let row = on.rows().into_iter().find(|row| row.key == key).unwrap();
    let ReviewRowOf::Comment(comment) = &row.of else {
        panic!("{row:?}");
    };
    assert_eq!(comment.snippet[0].text, "new");
}

#[test]
fn a_review_with_comments_waiting_opens_on_the_code_they_were_written_on() {
    let mut on = at_the_desk();
    on.opens();
    on.comments("+new", "say more");
    on.shuts();
    on.agent_writes("c.txt", "newer\n");
    on.opens();
    assert_eq!(on.file("c.txt"), ["# c.txt", "+new", "\"say more\""]);
    assert_eq!(on.banners(), [ReviewBanner::ChangedSinceYouStarted]);
    assert!(on.page().refresh.ready().is_some());
}

#[test]
fn a_review_come_back_to_moves_on_with_the_reader_where_they_were() {
    let mut on = at_the_desk();
    on.opens();
    on.looks_at("+changed 30");
    on.leave();
    let text = format!("a line more\n{}", numbered(60, &[30]));
    on.agent_writes("a.txt", &text);
    let chat = on.chat.clone();
    on.open(&chat);
    assert_eq!(on.banners(), []);
    assert!(on.file("a.txt").contains(&"+a line more".to_owned()));
    assert_eq!(on.jumped_to(), "+changed 30");
    assert_eq!(on.page().jump.as_ref().unwrap().below, 4);
}

#[test]
fn the_page_stays_under_a_comment_begun_before_a_look_came_back() {
    let mut on = at_the_desk();
    on.opens();
    on.leave();
    on.agent_writes("c.txt", "newer\n");
    let look = on.hold_reply(Kind::OpenReview);
    let chat = on.chat.clone();
    on.app.press_stale(DeskIntent::OpenChat(chat));
    on.w.until_held(&look);
    on.writes("+new", "say more");
    on.w.release(look);
    on.w.settle();
    assert_eq!(on.file("c.txt"), ["# c.txt", "+new"]);
    assert_eq!(on.banners(), [ReviewBanner::ChangedSince]);
    // Saving does not move it either.
    on.saves();
    assert_eq!(on.file("c.txt"), ["# c.txt", "+new", "\"say more\""]);
    assert_eq!(on.banners(), [ReviewBanner::ChangedSinceYouStarted]);
    assert!(on.page().refresh.ready().is_some());
}

#[test]
fn a_refresh_on_another_device_leaves_this_page_where_it_is() {
    let mut on = at_the_desk();
    on.opens();
    let read = on.reads();
    on.agent_writes("c.txt", "newer\n");
    let mut other = on.another();
    let look = Act::Review(on.chat.clone(), ReviewAct::Open(None));
    other.press_stale(look);
    on.w.settle();
    assert_eq!(on.reads(), read);
    assert_eq!(on.banners(), [ReviewBanner::ChangedSince]);
    assert!(on.page().refresh.ready().is_some());
}

#[test]
fn what_one_device_does_shows_on_another() {
    let mut on = at_the_desk();
    on.opens();
    let mut other = on.another();
    let act = |act| Act::Review(on.chat.clone(), act);
    other.press_stale(act(ReviewAct::Open(None)));
    on.w.settle();
    on.comments("+new", "say more");
    on.does(ReviewAct::Read {
        path: "b.txt".to_owned(),
        read: true,
    });
    let there = other.screen().chats[&on.chat].review.iter();
    let there: Vec<String> = there.map(|row| said(&row.of)).collect();
    assert_eq!(there, on.reads());
    assert!(there.contains(&"\"say more\"".to_owned()));
    assert!(there.contains(&"## b.txt".to_owned()));
}

#[test]
fn folds_and_the_view_picked_hold_over_a_refresh_and_opened_lines_do_not() {
    let mut on = after_a_round();
    on.does(ReviewAct::View(ReviewView::All));
    on.does(ReviewAct::Fold {
        path: "b.txt".to_owned(),
        folded: true,
    });
    on.opens_the_first_break();
    assert!(on.file("a.txt").contains(&" line 1".to_owned()));
    on.agent_writes("c.txt", "newer\n");
    on.refreshes();
    assert_eq!(on.page().header.as_ref().unwrap().view, ReviewView::All);
    assert!(on.reads().contains(&"## b.txt".to_owned()));
    assert!(!on.file("a.txt").contains(&" line 1".to_owned()));
}

//! Reading what an agent changed, and writing comments on it.

use std::ops::{Deref, DerefMut};

use app_core::files::LineRange;
use app_core::kit::{ChatId, Effect, HostNews, KeysTarget, Kind};
use app_core::review::{
    Doing, ReviewAct, ReviewMapFile, ReviewPageView, ReviewPlace, ReviewQuestion, ReviewShown,
    ReviewSpot, ReviewWritingView, SeatAt, TextInstead, WrittenOf,
};
use app_core::{
    Act, FieldId, Offer, ReviewBanner, ReviewCommentState, ReviewHeader, ReviewRow, ReviewRowOf,
    ReviewView, Why,
};
use app_desk::{DeskCore, DeskIntent, Shows};
use app_test::TestApp;
use app_world::{Machine, World};
use ui_format::{LineKind, SentReviewRef};
use wire::ByteKey;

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

/// The app just started again, with the agent's chat open, and has yet to
/// hear of the agent.
fn before_the_chat_opens() -> Reader {
    let mut desk = far_away().desk;
    desk.app = desk.w.relaunch(desk.app);
    let chat = desk.chat.clone();
    desk.app.press_stale(DeskIntent::OpenChat(chat));
    Reader { desk }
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

/// The same, and a Rust file with a function changed.
fn in_rust() -> Reader {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let before = "fn check(name: &str) -> bool {\n    name.is_empty()\n}\n";
    studio.write("code/login.rs", before);
    let on = Reader::start(w, studio, studio);
    let after = "fn check(name: &str) -> bool {\n    !name.is_empty()\n}\n";
    on.studio.write("code/login.rs", after);
    on
}

/// A comment on c.txt sent to a busy agent, which then took it, and what
/// the message that sent it names.
fn sent_while_busy(mut on: Reader) -> (Reader, SentReviewRef) {
    on.say("start");
    on.opens();
    on.comments("+new", "say more");
    on.press_send();
    on.w.settle();
    let input_id = on.queued()[0].row.input_id.clone();
    on.agent_says("done");
    let review = on.studio.row_of(&on.agent).review.expect("it has a review");
    let sent = SentReviewRef {
        review_id: ByteKey(review.review_id),
        round: 1,
        input_id,
    };
    (on, sent)
}

/// What another device's page reads.
fn reads_on(app: &TestApp<DeskCore>, chat: &ChatId) -> Vec<String> {
    let rows = app.screen().chats[chat].review.iter();
    rows.map(|row| said(&row.of)).collect()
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
        let frame = &self.app.screen().frame;
        let tabs = &frame.tools.as_ref().expect("the chat is on screen").tabs;
        let tab = tabs.iter().find(|tab| tab.shows == Shows::Review);
        let close = tab.expect("the review is open").close.clone();
        self.app.press(&close);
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

    fn marks(&mut self, path: &str, read: bool) {
        let path = path.to_owned();
        self.does(ReviewAct::Read { path, read });
    }

    fn folds(&mut self, path: &str, folded: bool) {
        let path = path.to_owned();
        self.does(ReviewAct::Fold { path, folded });
    }

    fn searches(&mut self, words: &str) {
        let field = FieldId::ReviewSearch(self.chat.clone());
        self.app.write_over(&field, words);
        self.w.settle();
    }

    fn comment_id(&self, words: &str) -> ByteKey {
        let rows = self.rows().into_iter();
        let mut ids = rows.filter_map(|row| match &row.of {
            ReviewRowOf::Comment(comment) if comment.text == words => Some(comment.id.clone()),
            _ => None,
        });
        ids.next().expect("the comment is on the page")
    }

    /// How many comments the message box says wait.
    fn chip(&self) -> Option<u32> {
        self.composer().comments.as_ref().map(|chip| chip.comments)
    }

    fn header(&self) -> &ReviewHeader {
        self.page().header.as_ref().expect("the page has a head")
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
    assert_eq!(on.chip(), Some(1));
}

#[test]
fn a_review_asked_for_before_its_chat_has_opened_comes_up_with_it() {
    let mut on = before_the_chat_opens();
    on.does(ReviewAct::Open(None));
    assert_eq!(on.file("c.txt"), ["# c.txt", "+new"]);
}

#[test]
fn a_review_left_before_its_chat_has_opened_is_never_begun() {
    let mut on = before_the_chat_opens();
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
fn the_card_brings_up_the_review_of_an_agent_in_a_repository() {
    let mut on = at_the_desk();
    let card = on.pane().card.clone().expect("the chat has a card");
    on.press(&card.works_in.review);
    let frame = &on.app.screen().frame;
    let tabs = &frame.tools.as_ref().expect("the chat is on screen").tabs;
    assert!(
        tabs.iter()
            .any(|tab| tab.shows == Shows::Review && tab.front)
    );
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
    let card = desk.pane().card.clone().expect("the chat has a card");
    assert_eq!(card.works_in.review, Offer::Hidden);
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
fn a_search_finds_lines_in_files_that_arrive_after_it_was_typed() {
    let mut on = with_many_files();
    let first = on.hold_reply(Kind::GetReviewFiles);
    on.does_now(ReviewAct::Open(None));
    on.w.until_held(&first);
    let after = on.hold_reply(Kind::GetReviewFiles);
    on.w.release(first);
    on.w.until_held(&after);
    on.searches("70");
    assert_eq!(on.file("f70.txt"), ["# f70.txt", "loading"]);
    assert_eq!(on.page().found.count, 0);
    on.w.release(after);
    on.w.settle();
    assert_eq!(on.page().found.count, 1);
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

#[test]
fn what_changed_since_the_last_round_is_shown_from_a_file_that_did_not() {
    let mut on = after_a_round();
    on.does(ReviewAct::View(ReviewView::All));
    on.looks_at("+changed 30");
    on.does(ReviewAct::View(ReviewView::SinceLast));
    assert_eq!(on.header().view, ReviewView::SinceLast);
    assert!(!on.reads().contains(&"# a.txt".to_owned()));
}

// --- finding the way ----------------------------------------------------------

#[test]
fn a_file_marked_read_folds_at_once_on_every_device_and_the_next_one_comes_up() {
    let mut on = at_the_desk();
    on.opens();
    let mut other = on.another();
    other.press_stale(Act::Review(on.chat.clone(), ReviewAct::Open(None)));
    on.w.settle();
    let held = on.hold_request(Kind::EditReview);
    on.does_now(ReviewAct::Read {
        path: "a.txt".to_owned(),
        read: true,
    });
    assert!(on.reads().contains(&"## a.txt".to_owned()));
    assert_eq!(on.header().read, 1);
    assert_eq!(on.jumped_to(), "# b.txt");
    on.w.release(held);
    on.w.settle();
    assert!(reads_on(&other, &on.chat).contains(&"## a.txt".to_owned()));
}

#[test]
fn the_last_file_marked_read_goes_round_to_one_above_and_stays_once_all_are() {
    let mut on = at_the_desk();
    on.opens();
    on.marks("c.txt", true);
    assert_eq!(on.jumped_to(), "# a.txt");
    on.marks("a.txt", true);
    assert_eq!(on.jumped_to(), "# b.txt");
    let jumps = on.page().jump.as_ref().unwrap().n;
    on.marks("b.txt", true);
    assert_eq!(on.page().jump.as_ref().unwrap().n, jumps);
    assert_eq!(on.header().read, 3);
}

#[test]
fn a_read_mark_the_device_does_not_take_goes_again_and_says_why() {
    let mut on = far_away();
    on.opens();
    on.goes_away();
    on.marks("a.txt", true);
    assert!(on.reads().contains(&"# a.txt".to_owned()));
    assert_eq!(on.header().read, 0);
    let trouble = on.shown().trouble.as_ref().expect("it says why");
    assert_eq!(trouble.what, Doing::Mark("a.txt".to_owned()));
}

#[test]
fn a_file_changed_after_it_was_read_is_not_read_any_more() {
    let mut on = at_the_desk();
    on.opens();
    on.marks("a.txt", true);
    on.marks("b.txt", true);
    on.agent_writes("b.txt", "one\nTWO\nthree\n");
    on.refreshes();
    assert!(on.reads().contains(&"## a.txt".to_owned()));
    assert!(on.reads().contains(&"# b.txt".to_owned()));
    assert_eq!(on.header().read, 1);
}

#[test]
fn a_file_unmarked_or_opened_unfolds_and_stays_as_it_is_left() {
    let mut on = at_the_desk();
    on.opens();
    on.marks("a.txt", true);
    on.folds("a.txt", false);
    assert!(on.reads().contains(&"# a.txt".to_owned()));
    assert_eq!(on.header().read, 1, "still read");
    on.folds("a.txt", true);
    on.marks("a.txt", false);
    assert!(on.reads().contains(&"# a.txt".to_owned()));
    assert_eq!(on.header().read, 0);
}

#[test]
fn folding_a_file_changes_only_that_file_and_the_reader_stays_put() {
    let mut on = at_the_desk();
    on.opens();
    on.looks_at("+TWO");
    let (b, c) = (on.file("b.txt"), on.file("c.txt"));
    let jump = on.page().jump.clone();
    on.folds("a.txt", true);
    assert_eq!(on.reads()[0], "## a.txt");
    assert_eq!((on.file("b.txt"), on.file("c.txt")), (b, c));
    assert_eq!(on.page().jump, jump);
}

#[test]
fn the_map_lists_each_file_with_what_changed_in_it_what_is_read_and_its_comments() {
    let mut on = in_rust();
    on.opens();
    on.comments("+new", "say more");
    on.marks("b.txt", true);
    let map = on.map();
    let paths: Vec<&str> = map.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["a.txt", "b.txt", "c.txt", "login.rs"]);
    let read: Vec<bool> = map.iter().map(|file| file.read).collect();
    assert_eq!(read, [false, true, false, false]);
    let comments: Vec<u32> = map.iter().map(|file| file.comments).collect();
    assert_eq!(comments, [0, 0, 1, 0]);
    let outline = map[3].outline.iter().map(|entry| entry.name.as_str());
    assert!(outline.clone().any(|name| name == "check"), "{map:#?}");
}

#[test]
fn a_folded_file_picked_from_the_map_opens_there() {
    let mut on = at_the_desk();
    on.opens();
    on.marks("a.txt", true);
    on.does(ReviewAct::GoTo {
        path: "a.txt".to_owned(),
        row: None,
    });
    assert_eq!(on.jumped_to(), "# a.txt");
    assert!(on.file("a.txt").contains(&"+changed 30".to_owned()));
    assert!(on.map()[0].read, "it stays read");
}

#[test]
fn a_search_finds_files_functions_and_changed_lines() {
    let mut on = in_rust();
    on.opens();
    on.searches("check");
    let found = &on.page().found;
    let files: Vec<&str> = found.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(files, [""; 0]);
    let names = found.definitions.iter().map(|found| found.path.as_str());
    assert_eq!(names.collect::<Vec<_>>(), ["login.rs"]);
    assert_eq!(found.count, 0);
    on.searches("is_empty");
    assert_eq!(on.page().found.count, 2);
    on.searches("login");
    let files = on.page().found.files.iter().map(|file| file.path.clone());
    assert_eq!(files.collect::<Vec<_>>(), ["login.rs"]);
}

#[test]
fn words_selected_are_searched_for_and_what_was_found_is_stepped_through() {
    let mut on = at_the_desk();
    on.agent_writes("two.txt", "two\n");
    on.opens();
    on.searches("one");
    on.does(ReviewAct::SearchFor("two".to_owned()));
    assert_eq!(on.page().search.words.text, "two");
    on.does(ReviewAct::StepFound(true));
    assert_eq!(on.jumped_to(), "# two.txt");
    on.does(ReviewAct::StepFound(false));
    assert_eq!(on.page().chosen, Some(0), "it is the first");
    for _ in 0..3 {
        on.does(ReviewAct::StepFound(true));
    }
    assert_eq!(on.page().chosen, Some(3));
}

#[test]
fn a_search_cleared_leaves_nothing_in_its_field() {
    let mut on = in_rust();
    on.opens();
    on.searches("check");
    on.does(ReviewAct::ClearSearch);
    let field = FieldId::ReviewSearch(on.chat.clone());
    assert_eq!(on.app.written(&field).text, "");
    on.searches("login");
    assert_eq!(on.page().search.words.text, "login");
}

#[test]
fn the_arrows_choose_among_all_that_was_found_and_the_first_is_gone_to_with_none_chosen() {
    let mut on = at_the_desk();
    on.agent_writes("two.txt", "two\n");
    on.opens();
    on.searches("two");
    let found = &on.page().found;
    assert_eq!((found.files.len(), found.lines.len()), (1, 3), "{found:?}");
    on.does(ReviewAct::GoToFound);
    assert_eq!(on.jumped_to(), "# two.txt");
    on.does(ReviewAct::Choose(false));
    assert_eq!(on.page().chosen, Some(3));
    on.does(ReviewAct::Choose(false));
    on.does(ReviewAct::GoToFound);
    assert_eq!(on.jumped_to(), "+TWO");
    on.does(ReviewAct::Choose(true));
    on.does(ReviewAct::Choose(true));
    assert_eq!(on.page().chosen, Some(3), "it is the last");
    on.searches("tw");
    assert_eq!(on.page().chosen, None);
}

#[test]
fn a_line_found_in_a_folded_file_opens_it_and_comes_into_view() {
    let mut on = at_the_desk();
    on.opens();
    on.folds("a.txt", true);
    on.searches("changed");
    let line = on.page().found.lines[0].clone();
    on.does(ReviewAct::GoTo {
        path: line.path,
        row: Some(line.target),
    });
    assert_eq!(on.jumped_to(), "+changed 30");
    assert!(on.reads().contains(&"# a.txt".to_owned()));
}

#[test]
fn a_break_opens_where_it_is_and_only_the_changes_folds_it_away_again() {
    let mut on = at_the_desk();
    on.opens();
    let before = on.file("a.txt");
    assert_eq!(before[1], "... 26");
    let ReviewRowOf::Break(hidden) = &on.rows()[1].of else {
        panic!("{:?}", on.rows()[1]);
    };
    let up = hidden
        .up
        .clone()
        .expect("it offers the lines above the change");
    on.does(ReviewAct::Lines {
        path: "a.txt".to_owned(),
        start: up.start,
        end: up.end,
    });
    let now = on.file("a.txt");
    assert!(now.contains(&format!(" line {}", up.start)));
    assert_eq!(now[now.len() - 8..], before[before.len() - 8..]);
    on.does(ReviewAct::OnlyChanges("a.txt".to_owned()));
    assert_eq!(on.file("a.txt"), before);
}

#[test]
fn a_review_opened_from_a_file_starts_at_its_line() {
    let mut on = at_the_desk();
    on.does(ReviewAct::Open(Some(ReviewPlace {
        path: "b.txt".to_owned(),
        line: Some(2),
    })));
    assert_eq!(on.jumped_to(), "+TWO");
}

#[test]
fn a_review_opened_from_a_file_not_changed_since_the_last_round_shows_every_change() {
    let mut on = after_a_round();
    assert_eq!(on.header().view, ReviewView::SinceLast);
    on.shuts();
    on.does(ReviewAct::Open(Some(ReviewPlace {
        path: "c.txt".to_owned(),
        line: Some(1),
    })));
    assert_eq!(on.header().view, ReviewView::All);
    assert_eq!(on.jumped_to(), "+new");
}

#[test]
fn the_next_change_is_found_across_files() {
    let mut on = at_the_desk();
    on.opens();
    on.looks_at("+changed 30");
    on.does(ReviewAct::NextChange);
    assert_eq!(on.jumped_to(), "-two");
    on.looks_at("-two");
    on.does(ReviewAct::NextChange);
    assert_eq!(on.jumped_to(), "+new");
    on.looks_at("+new");
    on.does(ReviewAct::PreviousChange);
    assert_eq!(on.jumped_to(), "-two");
}

#[test]
fn the_next_and_previous_file_go_through_the_files_in_the_pages_order() {
    let mut on = at_the_desk();
    on.opens();
    on.looks_at("+changed 30");
    on.does(ReviewAct::NextFile);
    assert_eq!(on.jumped_to(), "# b.txt");
    on.looks_at("+TWO");
    on.does(ReviewAct::NextFile);
    assert_eq!(on.jumped_to(), "# c.txt");
    on.looks_at("+new");
    on.does(ReviewAct::PreviousFile);
    assert_eq!(on.jumped_to(), "# b.txt");
}

/// The file being read, and those whose changed functions the map lists.
fn read(on: &Reader) -> (Option<String>, Vec<String>) {
    let here = on.page().here.as_ref().map(|here| here.path.clone());
    (here, on.page().outlines.clone())
}

#[test]
fn what_is_read_changes_as_the_page_passes_and_the_map_unfolds_once_it_rests() {
    let mut on = at_the_desk();
    on.opens();
    on.looks_at("+changed 30");
    let a = "a.txt".to_owned();
    assert_eq!(read(&on), (Some(a.clone()), vec![a.clone()]));
    on.does(ReviewAct::Passing(on.row("+TWO")));
    let b = "b.txt".to_owned();
    assert_eq!(read(&on), (Some(b.clone()), vec![a.clone()]));
    on.looks_at("+TWO");
    assert_eq!(read(&on), (Some(b.clone()), vec![b.clone()]));
    let (path, open) = (a.clone(), true);
    on.does(ReviewAct::Outline { path, open });
    let (path, open) = (b.clone(), false);
    on.does(ReviewAct::Outline { path, open });
    assert_eq!(read(&on), (Some(b), vec![a]), "as the person left them");
}

#[test]
fn a_file_gone_to_is_the_one_read_until_the_reader_moves_though_it_cannot_reach_the_top() {
    let mut on = at_the_desk();
    on.opens();
    let path = "c.txt".to_owned();
    on.does(ReviewAct::GoTo { path, row: None });
    on.looks_at("+TWO");
    assert_eq!(read(&on).0.as_deref(), Some("c.txt"));
    on.looks_at("+TWO");
    assert_eq!(read(&on).0.as_deref(), Some("c.txt"), "a file came in");
    on.does(ReviewAct::Passing(on.row(" one")));
    assert_eq!(read(&on).0.as_deref(), Some("b.txt"));
}

#[test]
fn the_line_to_open_a_file_at_is_the_next_it_still_has() {
    let mut on = at_the_desk();
    on.opens();
    on.looks_at("-two");
    let here = on.page().here.as_ref().expect("something is read");
    assert_eq!((&*here.path, here.line), ("b.txt", Some(2)));
}

#[test]
fn the_arrows_pick_the_next_line_stretch_over_it_and_stay_in_a_stretchs_file() {
    let mut on = at_the_desk();
    on.opens();
    on.looks_at(" one");
    let step = |on: &mut Reader, down, stretch| {
        on.does(ReviewAct::Step { on: down, stretch });
        let picked = on.page().picked.clone().expect("lines are picked");
        (picked.first, picked.last)
    };
    let (head, one) = (on.row("# b.txt"), on.row(" one"));
    let (was, now, next) = (on.row("-two"), on.row("+TWO"), on.row("# c.txt"));
    assert_eq!(step(&mut on, true, false), (one.clone(), one.clone()));
    let jump = on.page().jump.clone().expect("it comes into sight");
    assert_eq!((&jump.row, jump.near), (&one, true));
    assert_eq!(step(&mut on, true, true), (one.clone(), was.clone()));
    assert_eq!(step(&mut on, true, true), (one.clone(), now.clone()));
    assert_eq!(step(&mut on, true, true), (one.clone(), now.clone()));
    assert_eq!(step(&mut on, true, false), (next.clone(), next));
    assert_eq!(step(&mut on, false, false), (now.clone(), now));
    on.does(ReviewAct::Select(one));
    assert_eq!(step(&mut on, false, false), (head.clone(), head));
}

#[test]
fn a_change_gone_to_and_lines_opened_are_fresh_once() {
    let mut on = at_the_desk();
    on.opens();
    on.looks_at("# b.txt");
    on.does(ReviewAct::NextChange);
    let fresh = on.page().fresh.clone().expect("the change is shown");
    assert_eq!(fresh.rows, [on.row("-two"), on.row("+TWO")]);
    let path = "a.txt".to_owned();
    let (start, end) = (20, 21);
    on.does(ReviewAct::Lines { path, start, end });
    let opened = on.page().fresh.clone().expect("the lines are shown");
    assert_eq!(opened.rows, [on.row(" line 20"), on.row(" line 21")]);
    assert_ne!(opened.n, fresh.n);
    on.looks_at("+TWO");
    assert_eq!(on.page().fresh, Some(opened));
}

// --- writing comments ---------------------------------------------------------

#[test]
fn lines_picked_stay_those_lines_or_are_let_go_as_the_page_moves_under_them() {
    let mut on = at_the_desk();
    on.opens();
    let line = on.row("+changed 30");
    on.does(ReviewAct::Tap(line));
    let picked = |on: &Reader| {
        let picked = on.page().picked.as_ref()?;
        let rows = on.rows();
        Some(said(&rows[picked.at as usize].of))
    };
    assert_eq!(picked(&on).as_deref(), Some("+changed 30"));
    // Another changed line now has its number.
    let text = format!("one\ntwo\n{}", numbered(60, &[28, 30]));
    on.agent_writes("a.txt", &text);
    on.refreshes();
    assert!(on.reads().contains(&"+changed 28".to_owned()));
    let now = picked(&on);
    assert!(
        now.as_deref().is_none_or(|it| it == "+changed 30"),
        "{now:?}"
    );
}

#[test]
fn lines_picked_together_take_one_comment_and_only_within_one_file() {
    let mut on = at_the_desk();
    on.opens();
    let (one, two, new) = (on.row(" one"), on.row("+TWO"), on.row("+new"));
    on.does(ReviewAct::Select(one));
    on.does(ReviewAct::Extend(new));
    on.does(ReviewAct::Extend(two));
    let picked = on.page().picked.clone().expect("lines are picked");
    let rows = &on.rows()[picked.at as usize..][..picked.rows as usize];
    let ends = [&rows[0].key, &rows[rows.len() - 1].key];
    assert_eq!(ends, [&picked.first, &picked.last]);
    assert_eq!(picked.lines, Some(LineRange { first: 1, last: 2 }));
    on.press(&picked.comment);
    assert_eq!((on.writing().first, on.writing().last), (Some(1), Some(2)));
    let field = on.field();
    on.app.type_into(&field, "both");
    on.saves();
    let read = ["# b.txt", " one", "-two", "+TWO", "\"both\""];
    assert_eq!(on.file("b.txt"), read);
    assert_eq!(on.notes(), ["\"both\""]);
}

#[test]
fn a_comment_on_a_removed_line_of_a_renamed_file_goes_on_its_old_side() {
    let mut on = at_the_desk();
    on.studio.git(FOLDER, &["mv", "b.txt", "d.txt"]);
    on.agent_says("moved");
    on.opens();
    on.comments("-two", "why go?");
    let read = ["# d.txt", " one", "-two", "\"why go?\"", "+TWO"];
    assert_eq!(on.file("d.txt"), read);
}

#[test]
fn a_comment_on_a_files_head_is_on_the_whole_file() {
    let mut on = at_the_desk();
    on.opens();
    on.writes("# c.txt", "a new file?");
    assert_eq!((on.writing().first, on.writing().last), (None, None));
    on.saves();
    assert_eq!(on.file("c.txt"), ["# c.txt", "\"a new file?\"", "+new"]);
}

#[test]
fn the_words_stay_with_their_lines_as_rows_above_them_come_and_go() {
    let mut on = at_the_desk();
    on.opens();
    on.writes("+TWO", "half");
    let under = on.writing().under.clone();
    on.opens_the_first_break();
    on.folds("a.txt", true);
    assert_eq!(on.writing().under, under);
    assert_eq!(on.words(), "half");
    on.saves();
    assert_eq!(on.file("b.txt").last().unwrap(), "\"half\"");
}

#[test]
fn a_file_too_long_to_make_at_once_opens_whole() {
    let mut on = at_the_desk();
    on.agent_writes("long.txt", &numbered(1500, &[]));
    on.opens();
    let long = on.file("long.txt");
    assert_eq!(long.len(), 1501);
    assert_eq!(long[1500], "+line 1500");
    on.comments("+line 1500", "the end");
    assert_eq!(on.notes(), ["\"the end\""]);
}

#[test]
fn a_comment_begun_takes_the_keys_and_gives_them_back_once_saved() {
    let mut on = at_the_desk();
    on.opens();
    let row = on.row("+new");
    on.does(ReviewAct::CommentOn(row));
    assert_eq!(on.app.keys(), Some(KeysTarget::Field(on.field())));
    let field = on.field();
    on.app.type_into(&field, "say more");
    on.saves();
    let message = FieldId::Message(on.chat.clone());
    assert_eq!(on.app.keys(), Some(KeysTarget::Field(message)));
}

#[test]
fn words_typed_on_a_line_picked_begin_its_comment_and_go_on_in_it() {
    let mut on = at_the_desk();
    on.opens();
    let row = on.row("+new");
    on.does(ReviewAct::Tap(row));
    on.does(ReviewAct::Write(" ".to_owned()));
    assert_eq!(on.page().writing, None, "a space alone says nothing");
    on.does_now(ReviewAct::Write("s".to_owned()));
    // Typed before the field had the keys.
    on.does(ReviewAct::Write("ay".to_owned()));
    assert_eq!(on.words(), "say");
    assert_eq!(on.app.keys(), Some(KeysTarget::Field(on.field())));
    on.saves();
    assert_eq!(on.notes(), ["\"say\""]);
}

#[test]
fn a_review_read_with_the_arrows_has_the_keys_again_after_each_comment() {
    let mut on = at_the_desk();
    // On the button that opens it.
    on.app.click_into(Some(KeysTarget::Other));
    on.opens();
    let review = KeysTarget::Review(on.chat.clone());
    assert_eq!(on.app.keys(), Some(review.clone()));
    on.looks_at(" one");
    let step = ReviewAct::Step {
        on: true,
        stretch: false,
    };
    on.does(step.clone());
    let comment = on.page().picked.clone().expect("a line is picked").comment;
    on.press(&comment);
    assert_eq!(on.app.keys(), Some(KeysTarget::Field(on.field())));
    let field = on.field();
    on.app.type_into(&field, "say more");
    on.saves();
    assert_eq!(on.app.keys(), Some(review.clone()));
    on.does(step);
    let picked = on.page().picked.clone().expect("a line is picked");
    assert_eq!(picked.first, on.row("-two"), "on from the line before");

    // Saved, and deleted, with a button among the lines come to by Tab, which
    // goes with the comment.
    on.press(&picked.comment);
    on.app.type_into(&field, "and this");
    let with_a_button = |on: &mut Reader, act: ReviewAct| {
        on.app.keys_wait(true);
        on.app.click_into(Some(review.clone()));
        on.does(act);
        on.app.click_into(None);
        on.app.keys_wait(false);
        assert_eq!(on.app.keys(), Some(review.clone()));
    };
    with_a_button(&mut on, ReviewAct::Save);
    let id = on.comment_id("and this");
    on.does(ReviewAct::Delete(id));
    with_a_button(&mut on, ReviewAct::GoAhead);
}

#[test]
fn a_comment_begun_before_a_refresh_follows_its_code_not_its_line_number() {
    let mut on = at_the_desk();
    on.opens();
    on.writes("+changed 30", "why?");
    let text = format!("a line more\n{}", numbered(60, &[30]));
    on.agent_writes("a.txt", &text);
    on.refreshes();
    assert_eq!(on.writing().under, Some(on.row("+changed 30")));
    assert_eq!(on.writing().at, SeatAt::Lines);
    on.saves();
    let a = on.file("a.txt");
    let at = a.iter().position(|row| row == "+changed 30").unwrap();
    assert_eq!(a[at + 1], "\"why?\"");
}

#[test]
fn a_comment_on_code_the_device_no_longer_keeps_follows_its_code_not_its_line_number() {
    let mut on = at_the_desk();
    on.opens();
    on.writes("+changed 30", "why?");
    // Two refreshes elsewhere, and the device keeps only the code they
    // took: this page's is gone.
    let mut other = on.another();
    other.press_stale(Act::Review(on.chat.clone(), ReviewAct::Open(None)));
    on.w.settle();
    for above in ["one line more\n", "two lines more\nand another\n"] {
        on.agent_writes("a.txt", &format!("{above}{}", numbered(60, &[30])));
        other.press_stale(Act::Review(on.chat.clone(), ReviewAct::Refresh));
        on.w.settle();
    }
    on.saves();
    assert!(on.writing().lost);
    on.refreshes();
    assert_eq!(on.writing().under, Some(on.row("+changed 30")));
    assert_eq!(on.writing().at, SeatAt::Lines);
    on.saves();
    let a = on.file("a.txt");
    let at = a.iter().position(|row| row == "+changed 30").unwrap();
    assert_eq!(a[at + 1], "\"why?\"");
    drop(other.effects());
}

#[test]
fn a_new_comment_the_device_cannot_take_keeps_its_words_and_says_why() {
    let mut on = far_away();
    on.opens();
    on.goes_away();
    on.writes("+new", "say more");
    on.saves();
    assert_eq!(on.words(), "say more");
    assert!(on.writing().failed.is_some());
    assert_eq!(on.notes(), [""; 0]);
    on.comes_back();
    on.saves();
    assert!(on.page().writing.is_none());
    assert_eq!(on.notes(), ["\"say more\""]);
}

#[test]
fn changed_words_the_device_cannot_take_stay_in_the_field() {
    let mut on = far_away();
    on.opens();
    on.comments("+new", "say more");
    let id = on.comment_id("say more");
    on.does(ReviewAct::Edit(id));
    assert_eq!(on.words(), "say more");
    let field = on.field();
    on.app.write_over(&field, "say much more");
    on.goes_away();
    on.saves();
    assert_eq!(on.words(), "say much more");
    assert!(on.writing().failed.is_some());
    on.comes_back();
    on.saves();
    assert_eq!(on.notes(), ["\"say much more\""]);
}

#[test]
fn a_save_whose_answer_was_lost_is_not_confirmed_and_never_makes_two_comments() {
    let mut on = far_away();
    on.opens();
    on.writes("+new", "say more");
    let held = on.hold_reply(Kind::EditReview);
    let save = on.writing().save.clone();
    on.app.press(&save);
    on.w.until_held(&held);
    on.goes_away();
    on.w.lose(held);
    on.w.settle();
    assert!(on.writing().failed.is_some());
    assert_eq!(on.words(), "say more");
    on.saves();
    assert_eq!(on.words(), "say more", "away, it fails again");
    // Back in reach, the device is found to have it.
    on.comes_back();
    assert!(on.page().writing.is_none());
    assert_eq!(on.notes(), ["\"say more\""]);
}

#[test]
fn save_pressed_twice_makes_one_comment() {
    let mut on = at_the_desk();
    on.opens();
    on.writes("+new", "say more");
    let save = on.writing().save.clone();
    on.app.press(&save);
    on.app.press(&save);
    on.w.settle();
    assert_eq!(on.calls("EditReview"), 1);
    assert_eq!(on.notes(), ["\"say more\""]);
}

#[test]
fn an_open_or_a_save_is_not_followed_by_reading_the_review_again() {
    let mut on = at_the_desk();
    on.opens();
    on.comments("+new", "say more");
    assert_eq!(on.calls("OpenReview"), 1);
    assert_eq!(on.notes(), ["\"say more\""]);
}

#[test]
fn a_device_that_does_not_say_what_its_answer_covers_is_read_again() {
    let mut on = at_the_desk();
    on.studio.names_no_review_counter();
    on.opens();
    let opened = on.calls("OpenReview");
    on.comments("+new", "say more");
    assert_eq!(on.calls("OpenReview"), opened + 1);
    assert_eq!(on.notes(), ["\"say more\""]);
}

#[test]
fn blank_words_save_nothing_and_the_field_stays() {
    let mut on = at_the_desk();
    on.opens();
    on.writes("+new", "  ");
    assert!(on.writing().save.ready().is_none());
    on.does(ReviewAct::Save);
    assert!(on.page().writing.is_some());
    assert_eq!(on.calls("EditReview"), 0);
}

#[test]
fn cancelled_words_are_dropped_and_never_turn_up_again() {
    let mut on = at_the_desk();
    on.opens();
    on.writes("+new", "never mind");
    let cancel = on.writing().cancel.clone();
    on.press(&cancel);
    assert!(on.page().writing.is_none());
    on.writes("+TWO", "");
    assert_eq!(on.words(), "");
}

#[test]
fn a_comment_half_written_moves_with_a_line_picked_and_stays_when_nothing_is() {
    let mut on = at_the_desk();
    on.opens();
    on.writes("+new", "half");
    let two = on.row("+TWO");
    on.does(ReviewAct::Tap(two.clone()));
    assert_eq!(on.writing().under, Some(two));
    on.does(ReviewAct::Unselect);
    assert_eq!(on.words(), "half");
    assert_eq!(on.writing().path, "b.txt");
}

#[test]
fn a_comment_half_written_waits_while_the_person_is_elsewhere() {
    let mut on = at_the_desk();
    on.opens();
    on.writes("+new", "half");
    on.shuts();
    on.leave();
    on.w.advance(10 * 60_000);
    let chat = on.chat.clone();
    on.open(&chat);
    on.opens();
    assert_eq!(on.words(), "half");
    assert_eq!(on.writing().under, Some(on.row("+new")));
}

#[test]
fn a_comment_half_written_is_there_again_after_the_app_was_quit() {
    let mut on = far_away();
    on.opens();
    on.writes("+TWO", "say");
    let field = on.field();
    on.app.type_into(&field, " mo");
    on.app.host(HostNews::Active(false));
    on.w.settle();
    on.w.advance(1_000);
    let starts_again = |on: Reader| {
        let mut desk = on.desk;
        desk.app = desk.w.relaunch(desk.app);
        let chat = desk.chat.clone();
        desk.app.press_stale(DeskIntent::OpenChat(chat));
        let mut on = Reader { desk };
        on.opens();
        on
    };
    on = starts_again(on);
    assert_eq!(on.words(), "say mo");
    let seat = on.row("+TWO");
    assert_eq!(on.writing().under.as_ref(), Some(&seat));
    on.saves();
    assert_eq!(on.notes(), ["\"say mo\""]);

    // So are other words for one the review has.
    let id = on.comment_id("say mo");
    on.does(ReviewAct::Edit(id));
    on.app.write_over(&field, "say more");
    on.w.advance(1_000);
    on = starts_again(on);
    assert_eq!(
        (on.words(), &on.writing().of),
        ("say more".to_owned(), &WrittenOf::Draft)
    );
    on.does(ReviewAct::Cancel);
    on = starts_again(on);
    assert_eq!(on.page().writing, None);
    assert_eq!(on.notes(), ["\"say mo\""]);
}

#[test]
fn a_comment_on_a_file_the_view_leaves_out_has_lines_out_of_sight_not_changed() {
    let mut on = after_a_round();
    on.does(ReviewAct::View(ReviewView::All));
    for line in ["+changed 30", "-line 30"] {
        on.writes(line, "why?");
        on.does(ReviewAct::View(ReviewView::SinceLast));
        assert!(!on.reads().contains(&"# a.txt".to_owned()));
        assert_eq!(on.writing().at, SeatAt::Hidden, "{line}");
        on.does(ReviewAct::View(ReviewView::All));
        assert_eq!(on.writing().at, SeatAt::Lines, "{line}");
    }
}

#[test]
fn a_comment_whose_lines_are_gone_keeps_its_words_and_can_be_saved_on_its_code() {
    let mut on = at_the_desk();
    on.opens();
    on.writes("+new", "say more");
    on.agent_writes("c.txt", "other\n");
    on.refreshes();
    assert_eq!(on.writing().at, SeatAt::Changed);
    assert_eq!(on.words(), "say more");
    on.saves();
    assert!(on.page().writing.is_none());
    assert_eq!(on.notes(), ["\"say more\""]);
}

#[test]
fn changed_words_of_a_draft_deleted_elsewhere_put_it_back() {
    let mut on = at_the_desk();
    on.opens();
    on.comments("+new", "say more");
    let id = on.comment_id("say more");
    on.does(ReviewAct::Edit(id.clone()));
    let field = on.field();
    on.app.write_over(&field, "say much more");
    let mut other = on.another();
    other.press_stale(Act::Review(on.chat.clone(), ReviewAct::Open(None)));
    on.w.settle();
    other.press_stale(Act::Review(on.chat.clone(), ReviewAct::Delete(id)));
    other.press_stale(Act::Review(on.chat.clone(), ReviewAct::GoAhead));
    on.w.settle();
    assert_eq!(on.writing().of, WrittenOf::Deleted);
    on.saves();
    assert_eq!(on.notes(), ["\"say much more\""]);
}

#[test]
fn changed_words_of_a_comment_sent_meanwhile_become_a_comment_of_their_own() {
    let mut on = at_the_desk();
    on.opens();
    on.comments("+new", "say more");
    let id = on.comment_id("say more");
    on.does(ReviewAct::Edit(id));
    let field = on.field();
    on.app.write_over(&field, "say much more");
    on.press_send();
    on.w.settle();
    assert_eq!(on.writing().of, WrittenOf::SentMeanwhile { round: 1 });
    on.saves();
    assert_eq!(on.notes(), ["\"say more\" (1)", "\"say much more\""]);
}

#[test]
fn a_comment_on_the_page_offers_to_change_and_delete_it() {
    let mut on = at_the_desk();
    on.opens();
    on.comments("+new", "say more");
    let id = on.comment_id("say more");
    let offers = |on: &Reader| {
        let comments = on.page().comments.iter();
        let mut of = comments.filter(|offers| offers.id == id);
        of.next().cloned().expect("the comment has offers")
    };
    on.press(&offers(&on).edit);
    assert_eq!(on.words(), "say more");
    assert_eq!(offers(&on).edit, Offer::Hidden);
    on.does(ReviewAct::Cancel);
    on.press(&offers(&on).delete);
    let asked = |on: &Reader| match on.shown().question.clone() {
        Some(ReviewQuestion::Delete { confirm, cancel }) => (confirm, cancel),
        other => panic!("it asks first, not {other:?}"),
    };
    let (_, cancel) = asked(&on);
    on.press(&cancel);
    assert_eq!(on.shown().question, None);
    assert_eq!(on.notes(), ["\"say more\""]);
    on.press(&offers(&on).delete);
    let (confirm, _) = asked(&on);
    on.press(&confirm);
    assert_eq!(on.notes(), [""; 0]);
    assert!(on.page().comments.is_empty());
}

#[test]
fn a_deleted_comment_goes_from_every_device() {
    let mut on = after_a_round();
    let mut other = on.another();
    other.press_stale(Act::Review(on.chat.clone(), ReviewAct::Open(None)));
    on.does(ReviewAct::View(ReviewView::All));
    let id = on.comment_id("say more");
    on.does(ReviewAct::Delete(id));
    on.does(ReviewAct::GoAhead);
    assert_eq!(on.notes(), [""; 0]);
    assert!(
        !reads_on(&other, &on.chat)
            .iter()
            .any(|row| row.contains("say more"))
    );
}

#[test]
fn the_words_of_a_sent_comment_can_change() {
    let mut on = after_a_round();
    on.does(ReviewAct::View(ReviewView::All));
    let id = on.comment_id("say more");
    on.does(ReviewAct::Edit(id));
    assert_eq!(on.writing().of, WrittenOf::Sent { round: 1 });
    let field = on.field();
    on.app.write_over(&field, "said more");
    on.saves();
    assert_eq!(on.notes(), ["\"said more\" (1)"]);
    assert_eq!(on.chip(), None);
}

#[test]
fn discarding_drafts_and_starting_over_ask_first() {
    let mut on = at_the_desk();
    on.opens();
    on.comments("+new", "say more");
    on.comments("+TWO", "why?");
    on.does(ReviewAct::AskDiscard);
    let Some(ReviewQuestion::Discard {
        comments, cancel, ..
    }) = on.shown().question.clone()
    else {
        panic!("{:?}", on.shown().question);
    };
    assert_eq!(comments, 2);
    on.press(&cancel);
    assert_eq!(on.notes().len(), 2);
    on.does(ReviewAct::AskDiscard);
    on.does(ReviewAct::GoAhead);
    assert_eq!(on.notes(), [""; 0]);
    on.marks("a.txt", true);
    on.does(ReviewAct::AskStartOver);
    assert!(matches!(
        on.shown().question,
        Some(ReviewQuestion::StartOver { .. })
    ));
    on.does(ReviewAct::GoAhead);
    assert_eq!(on.header().read, 0);
    assert!(on.reads().contains(&"# a.txt".to_owned()));
}

#[test]
fn a_sent_comment_whose_lines_changed_folds_away_with_its_code() {
    let mut on = after_a_round();
    on.agent_writes("c.txt", "other\n");
    on.refreshes();
    on.does(ReviewAct::View(ReviewView::All));
    let c = on.file("c.txt");
    assert_eq!(c, ["# c.txt", "\"say more\" (1)", "+other"]);
    let key = on.row("\"say more\" (1)");
    let row = on.rows().into_iter().find(|row| row.key == key).unwrap();
    let ReviewRowOf::Comment(comment) = &row.of else {
        panic!("{row:?}");
    };
    assert!(comment.folded);
    assert_eq!(comment.snippet[0].text, "new");
}

// --- sending, and looking back -----------------------------------------------

#[test]
fn the_message_box_on_every_device_counts_the_comments_waiting() {
    let mut on = at_the_desk();
    let mut other = on.another();
    on.opens();
    on.comments("+new", "say more");
    on.comments("+TWO", "why?");
    assert_eq!(on.chip(), Some(2));
    on.w.settle();
    let there = &other.screen().chats[&on.chat].composer;
    assert_eq!(there.comments.as_ref().map(|chip| chip.comments), Some(2));
    drop(other.effects());
}

#[test]
fn the_page_leads_to_the_message_while_comments_wait() {
    let mut on = at_the_desk();
    on.opens();
    assert_eq!(on.page().to_message, Offer::Hidden);
    on.comments("+new", "say more");
    let to_message = Act::Review(on.chat.clone(), ReviewAct::ToMessage);
    assert_eq!(on.page().to_message, Offer::Ready(to_message));
}

#[test]
fn the_comments_waiting_are_dropped_only_once_the_person_says_yes() {
    let mut on = far_away();
    on.opens();
    on.comments("+new", "say more");
    on.shuts();
    let discard = on.shown().discard.clone();
    on.press(&discard);
    on.does(ReviewAct::PutAway);
    assert_eq!(on.chip(), Some(1));
    on.goes_away();
    on.press(&discard);
    on.does(ReviewAct::GoAhead);
    let trouble = on.shown().trouble.as_ref().expect("it says why");
    assert_eq!(trouble.what, Doing::Discard);
    assert_eq!(on.chip(), Some(1));
    on.comes_back();
    on.press(&discard);
    assert!(matches!(
        on.shown().question,
        Some(ReviewQuestion::Discard { comments: 1, .. })
    ));
    on.does(ReviewAct::GoAhead);
    assert_eq!(on.chip(), None);
}

#[test]
fn a_message_carries_every_comment_once_and_then_they_are_sent() {
    let mut on = at_the_desk();
    on.opens();
    on.comments("+new", "say more");
    on.say("please");
    assert_eq!(on.heard(), ["please\u{fffc}"]);
    assert_eq!(on.chip(), None);
    assert_eq!(on.notes(), ["\"say more\" (1)"]);
}

#[test]
fn comments_sent_alone_to_a_busy_agent_and_taken_back_on_another_device_wait_again() {
    let mut on = at_the_desk();
    on.say("start");
    on.opens();
    on.comments("+new", "say more");
    on.press_send();
    on.w.settle();
    assert_eq!(on.chip(), None);
    let mut other = on.another();
    let there = &other.screen().chats[&on.chat].composer;
    let back = there.queue[0].withdraw.clone();
    other.press(&back);
    on.w.settle();
    assert_eq!(on.chip(), Some(1));
    assert_eq!(on.notes(), ["\"say more\""]);
    drop(other.effects());
}

#[test]
fn a_comment_changed_before_the_agent_took_it_waits_for_the_next_message() {
    let mut on = at_the_desk();
    on.say("start");
    on.opens();
    on.comments("+new", "say more");
    on.press_send();
    on.w.settle();
    let id = on.comment_id("say more");
    on.does(ReviewAct::Edit(id));
    let field = on.field();
    on.app.write_over(&field, "say much more");
    on.saves();
    on.agent_says("done");
    assert_eq!(on.notes(), ["\"say much more\""]);
    assert_eq!(on.chip(), Some(1));
}

#[test]
fn an_open_page_keeps_its_list_once_sent_and_the_next_look_starts_since_then() {
    let mut on = at_the_desk();
    on.opens();
    on.comments("+new", "say more");
    on.say("please");
    assert_eq!(on.header().view, ReviewView::All);
    assert_eq!(on.notes(), ["\"say more\" (1)"]);
    on.shuts();
    on.agent_writes("b.txt", "one\nTWO\nthree\n");
    on.opens();
    assert_eq!(on.header().view, ReviewView::SinceLast);
}

#[test]
fn a_sent_round_opens_whole_and_read_only_with_a_way_to_the_review_now() {
    let (mut on, sent) = sent_while_busy(at_the_desk());
    on.agent_writes("b.txt", "one\nTWO\nthree\n");
    on.does(ReviewAct::OpenRound {
        sent,
        text: "what the agent read".to_owned(),
    });
    let round = on.shown().round.clone().expect("the round is up");
    assert_eq!((round.number, round.text), (1, None));
    assert!(on.reads().contains(&"\"say more\" (1)".to_owned()));
    assert!(!on.reads().contains(&"+three".to_owned()), "as it was sent");
    on.press(&round.to_review);
    assert!(on.shown().round.is_none());
    assert!(on.reads().contains(&"+three".to_owned()));
}

#[test]
fn a_round_the_review_no_longer_holds_shows_the_text_the_agent_read() {
    let (mut on, sent) = sent_while_busy(at_the_desk());
    on.does(ReviewAct::AskStartOver);
    on.does(ReviewAct::GoAhead);
    on.does(ReviewAct::OpenRound {
        sent,
        text: "what the agent read".to_owned(),
    });
    let round = on.shown().round.clone().expect("the round is up");
    assert_eq!(round.text.as_deref(), Some("what the agent read"));
    assert_eq!(round.why, Some(TextInstead::NotHeld));
}

#[test]
fn a_round_from_a_device_out_of_reach_shows_the_text_and_says_why() {
    let (mut on, sent) = sent_while_busy(far_away());
    on.shuts();
    on.leave();
    on.w.advance(10 * 60_000);
    on.goes_away();
    let chat = on.chat.clone();
    on.open(&chat);
    on.does(ReviewAct::OpenRound {
        sent,
        text: "what the agent read".to_owned(),
    });
    let round = on.shown().round.clone().expect("the round is up");
    assert_eq!(round.text.as_deref(), Some("what the agent read"));
    assert_eq!(round.why, Some(TextInstead::Unreachable));
}

#[test]
fn a_round_left_with_its_chat_is_not_raised_again() {
    let (mut on, sent) = sent_while_busy(at_the_desk());
    on.does(ReviewAct::OpenRound {
        sent,
        text: "what the agent read".to_owned(),
    });
    on.leave();
    let chat = on.chat.clone();
    on.open(&chat);
    let round = on
        .pane()
        .parts
        .review
        .as_ref()
        .and_then(|shown| shown.round.as_ref());
    assert!(round.is_none());
}

// --- what else goes on ----------------------------------------------------------

#[test]
fn a_half_written_comment_holds_a_restart_back_until_it_is_saved() {
    let mut on = at_the_desk();
    on.app.host(HostNews::Update(Some("0.12.0".to_owned())));
    on.opens();
    on.writes("+new", "half");
    on.app.host(HostNews::Active(false));
    drop(on.app.effects());
    on.w.advance(60 * 60_000);
    let restarts = |on: &mut Reader| {
        let effects = on.app.effects().into_iter();
        effects
            .filter(|effect| matches!(effect, Effect::Restart { .. }))
            .count()
    };
    assert_eq!(restarts(&mut on), 0);
    on.saves();
    on.w.advance(10 * 60_000);
    assert_eq!(restarts(&mut on), 1);
}

#[test]
fn the_words_of_a_comment_outlive_its_agent_and_nothing_more_is_asked() {
    let mut on = at_the_desk();
    on.opens();
    on.writes("+new", "say more");
    let agent = on.agent.clone();
    on.studio.delete(&agent);
    on.w.settle();
    assert!(matches!(on.writing().save, Offer::Disabled(Why::Gone(_))));
    assert_eq!(on.words(), "say more");
    on.does(ReviewAct::Save);
    assert_eq!(on.calls("EditReview"), 0);
}

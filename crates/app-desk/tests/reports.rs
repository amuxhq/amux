//! Telling the people who make amux that something is wrong.

use app_core::accounts::AccountsAct;
use app_core::kit::{Effect, FileBytes, Input, KeysTarget, Kind, Output, Request};
use app_core::reports::{
    Area, FrameSize, Frozen, OpenReport, Picture, Records, ReportStanding, ReportView, ReportsAct,
};
use app_core::{Act, FieldId, NotTaken, Offer, Page, Why};
use app_desk::{DeskConfig, DeskCore, DeskIntent};
use app_test::TestApp;
use app_world::{Machine, SentReport, Service, World};
use serde_json::Value;
use wire::ByteKey;

use crate::support::at_the_desk;

struct Person {
    w: World,
    laptop: Machine,
    app: TestApp<DeskCore>,
}

/// The screen as it was, in the picture the platform numbered this.
pub fn a_frozen_screen(source: u64) -> Frozen {
    Frozen {
        size: FrameSize::Points {
            width: 800.0,
            height: 600.0,
            scale: 2,
        },
        pictures: vec![Picture {
            name: "frame.png".to_owned(),
            source,
        }],
        detail: Some("in a chat".to_owned()),
        build: "1.0".to_owned(),
        git_sha: String::new(),
    }
}

const AREA: Area = Area {
    x: 10.0,
    y: 20.0,
    width: 30.5,
    height: 40.0,
};

fn person() -> Person {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    let app = w.attach::<DeskCore>(laptop);
    let mut p = Person { w, laptop, app };
    p.in_front(p.laptop.profile());
    p
}

/// A report just opened, its records gathered.
fn reporting() -> Person {
    let mut p = person();
    p.act(ReportsAct::Begin(a_frozen_screen(1)));
    p
}

impl Person {
    fn in_front(&mut self, profile: Vec<u8>) {
        let front = AccountsAct::Switch(ByteKey(profile));
        self.app.press_stale(Act::Accounts(front));
        self.w.settle();
    }

    fn act(&mut self, act: ReportsAct) {
        self.app.press_stale(Act::Reports(act));
        self.w.settle();
    }

    fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    fn on_screen(&self) -> Option<&ReportView> {
        self.app.screen().pages.report.as_ref()
    }

    fn report(&self) -> &OpenReport {
        match self.on_screen() {
            Some(ReportView::Open(report)) => report,
            other => panic!("no report is open: {other:?}"),
        }
    }

    fn write(&mut self, note: &str) {
        self.app.write_over(&FieldId::ReportNote, note);
        self.w.settle();
    }

    /// Presses Send; the pictures are still to be read.
    fn press_send(&mut self) {
        let send = self.report().send.clone();
        self.press(&send);
    }

    /// The platform has read the picture it numbered this.
    fn picture_is(&mut self, source: u64, read: Result<&[u8], &str>) {
        let read = read.map(|bytes| FileBytes::of(bytes.to_vec()));
        let read = read.map_err(str::to_owned);
        self.app.step(Input::FileRead { source, read });
        self.w.settle();
    }

    fn send(&mut self) {
        self.press_send();
        self.picture_is(1, Ok(b"pixels"));
    }

    /// The one report the account service took.
    fn sent(&self) -> SentReport {
        let sent = self.w.sent_reports();
        assert_eq!(sent.len(), 1, "one report");
        sent[0].clone()
    }

    fn header(&self) -> Value {
        serde_json::from_str(&self.sent().header()).expect("it is JSON")
    }
}

// --- the offer ----------------------------------------------------------

#[test]
fn a_screenshot_offers_a_report_and_a_no_keeps_nothing() {
    let mut p = person();
    p.act(ReportsAct::Offer(a_frozen_screen(1)));
    let Some(ReportView::Offered { no, .. }) = p.on_screen().cloned() else {
        panic!("it is offered");
    };
    p.press(&no);
    assert_eq!(p.on_screen(), None);
    assert!(p.w.sent_reports().is_empty());
}

#[test]
fn a_second_screenshot_leaves_the_first_offered() {
    let mut p = person();
    p.act(ReportsAct::Offer(a_frozen_screen(1)));
    p.act(ReportsAct::Offer(a_frozen_screen(2)));
    let Some(ReportView::Offered { take, .. }) = p.on_screen().cloned() else {
        panic!("it is offered");
    };
    p.press(&take);
    p.app.effects();
    p.press_send();
    let read = Effect::ReadPicture {
        source: 1,
        hidden: Vec::new(),
    };
    assert_eq!(p.app.effects(), [read]);
}

#[test]
fn asking_to_report_a_problem_takes_the_place_of_an_offer() {
    let mut p = person();
    p.act(ReportsAct::Offer(a_frozen_screen(1)));
    p.act(ReportsAct::Begin(a_frozen_screen(2)));
    assert_eq!(p.report().standing, ReportStanding::Writing);
}

// --- writing one --------------------------------------------------------

#[test]
fn the_report_shows_the_screen_as_it_froze_to_mark_on() {
    let p = reporting();
    let frozen = a_frozen_screen(1);
    assert_eq!(p.report().size, frozen.size);
    assert_eq!(p.report().pictures, frozen.pictures);
}

#[test]
fn a_report_goes_with_what_was_written_and_marked() {
    let mut p = reporting();
    p.write("  the list jumps  ");
    p.act(ReportsAct::Mark(AREA));
    let mark = p.report().marks[0].id;
    p.app.write_over(&FieldId::ReportMark(mark), "here");
    p.send();
    let header = p.header();
    assert_eq!(header["note"], "the list jumps");
    assert_eq!(header["marks"][0]["note"], "here");
    assert_eq!(header["marks"][0]["width"], 30.5);
    assert_eq!(header["detail"], "in a chat");
    assert_eq!(header["image_frame"]["scale"], 2);
    let sent = p.sent();
    assert_eq!(sent.files["frame.png"], b"pixels");
    assert!(sent.records);
    let ReportStanding::Sent { reference } = &p.report().standing else {
        panic!("it was sent");
    };
    assert_eq!(reference, "report-1");
}

#[test]
fn what_is_wrong_with_a_part_just_marked_is_typed_at_once() {
    let mut p = reporting();
    for part in 0..2 {
        p.act(ReportsAct::Mark(AREA));
        let mark = FieldId::ReportMark(p.report().marks[part].id);
        assert_eq!(p.app.keys(), Some(KeysTarget::Field(mark)));
    }
}

#[test]
fn a_mark_is_taken_off_with_what_was_written_on_it() {
    let mut p = reporting();
    p.act(ReportsAct::Mark(AREA));
    p.act(ReportsAct::Mark(AREA));
    let first = p.report().marks[0].clone();
    p.app.write_over(&FieldId::ReportMark(first.id), "here");
    p.press(&first.remove);
    p.send();
    let marks = p.header()["marks"].clone();
    assert_eq!(marks.as_array().expect("a list").len(), 1);
    assert_eq!(marks[0]["note"], "");
}

#[test]
fn an_area_hidden_is_blacked_out_of_the_picture_read() {
    let mut p = reporting();
    p.act(ReportsAct::Mark(AREA));
    let hide = p.report().marks[0].hide.clone();
    p.press(&hide);
    p.app.effects();
    p.press_send();
    let read = Effect::ReadPicture {
        source: 1,
        hidden: vec![AREA],
    };
    assert_eq!(p.app.effects(), [read]);
}

#[test]
fn a_report_is_frozen_with_the_records_of_that_moment() {
    let mut p = person();
    let held = p.w.hold_request(&p.app, Kind::Dump, p.laptop);
    p.act(ReportsAct::Begin(a_frozen_screen(1)));
    p.w.until_held(&held);
    assert_eq!(p.report().records, Records::OnTheirWay);
    p.w.release(held);
    p.w.settle();
    assert_eq!(p.report().records, Records::Here);
}

#[test]
fn a_reports_records_hold_no_word_of_the_chats_open() {
    let mut desk = at_the_desk();
    desk.say("count the zebras");
    desk.agent_says("one zebra");
    let begin = ReportsAct::Begin(a_frozen_screen(1));
    desk.app.press_stale(Act::Reports(begin));
    let chats = desk.app.asked().iter().find_map(|output| match output {
        Output::Call {
            request: Request::Dump(dump),
            ..
        } => Some(dump.sessions.clone()),
        _ => None,
    });
    let chats = chats.expect("the records are asked for");
    assert_eq!(chats.len(), 1);
    let word = |bytes: &[u8]| bytes.windows(5).any(|at| at == b"zebra");
    assert!(!word(&chats[0]));
}

#[test]
fn closing_a_report_asks_only_where_something_was_written() {
    let mut p = reporting();
    let close = p.report().close.clone();
    p.press(&close);
    assert_eq!(p.on_screen(), None);

    p.act(ReportsAct::Begin(a_frozen_screen(1)));
    p.write("the list jumps");
    p.press(&close);
    let question = p.report().question.clone().expect("it asks");
    p.press(&question.no);
    assert_eq!(p.app.written(&FieldId::ReportNote).text, "the list jumps");
    p.press(&close);
    p.press(&question.yes);
    assert_eq!(p.on_screen(), None);
}

// --- sending it ---------------------------------------------------------

#[test]
fn a_report_that_did_not_go_keeps_everything_and_goes_when_sent_again() {
    let mut p = reporting();
    p.write("the list jumps");
    p.w.reports_go_to(Service::Refuses("too many today".to_owned()));
    p.send();
    let ReportStanding::NotSent(NotTaken::Said(why)) = &p.report().standing else {
        panic!("it says why: {:?}", p.report().standing);
    };
    assert!(why.contains("too many today"), "{why}");
    assert_eq!(p.app.written(&FieldId::ReportNote).text, "the list jumps");
    p.w.reports_go_to(Service::Takes);
    p.send();
    assert_eq!(p.header()["note"], "the list jumps");
    assert!(p.sent().records, "its records go with it still");
}

#[test]
fn a_report_whose_answer_was_lost_is_not_thrown_away() {
    let mut p = reporting();
    p.write("the list jumps");
    let held = p.w.hold_request(&p.app, Kind::SubmitReport, p.laptop);
    p.send();
    p.w.lose(held);
    p.w.settle();
    let lost = ReportStanding::NotSent(NotTaken::Lost);
    assert_eq!(p.report().standing, lost);
    p.send();
    assert_eq!(p.header()["note"], "the list jumps");
}

#[test]
fn a_report_is_sent_once_however_often_send_is_pressed() {
    let mut p = reporting();
    let Offer::Ready(send) = p.report().send.clone() else {
        panic!("it can be sent");
    };
    for _ in 0..2 {
        p.app.press_stale(send.clone());
    }
    assert_eq!(p.report().send, Offer::Disabled(Why::Working));
    let held = p.w.hold_request(&p.app, Kind::SubmitReport, p.laptop);
    p.picture_is(1, Ok(b"pixels"));
    p.w.until_held(&held);
    p.app.press_stale(send);
    p.picture_is(1, Ok(b"pixels"));
    p.w.release(held);
    p.w.settle();
    p.sent();
}

#[test]
fn a_report_closed_before_it_has_gone_is_not_sent() {
    let mut p = reporting();
    p.press_send();
    let close = p.report().close.clone();
    p.press(&close);
    p.picture_is(1, Ok(b"pixels"));
    p.w.advance(60_000);
    assert!(p.w.sent_reports().is_empty());

    p.act(ReportsAct::Begin(a_frozen_screen(2)));
    assert_eq!(p.report().standing, ReportStanding::Writing);
    assert!(matches!(p.report().send, Offer::Ready(_)));
}

#[test]
fn a_report_waits_while_the_person_is_asked_whether_to_throw_it_away() {
    let mut p = reporting();
    p.write("the list jumps");
    p.press_send();
    let close = p.report().close.clone();
    p.press(&close);
    p.picture_is(1, Ok(b"pixels"));
    assert!(p.w.sent_reports().is_empty());
    let question = p.report().question.clone().expect("it asks");
    p.press(&question.no);
    assert_eq!(p.header()["note"], "the list jumps");
}

#[test]
fn a_report_goes_without_records_that_do_not_come_and_says_so() {
    let mut p = person();
    let _held = p.w.hold_request(&p.app, Kind::Dump, p.laptop);
    p.act(ReportsAct::Begin(a_frozen_screen(1)));
    p.send();
    assert!(p.w.sent_reports().is_empty());
    p.w.advance(30_000);
    assert_eq!(p.report().records, Records::Missing);
    assert!(!p.sent().records);
    let why = &p.header()["parts"]["dump"]["absent"]["reason"];
    assert_eq!(why, "the records took too long to gather");
}

#[test]
fn a_report_goes_without_a_picture_that_cannot_be_read_and_says_so() {
    let mut p = reporting();
    p.press_send();
    p.picture_is(1, Err("the file is gone"));
    assert!(!p.sent().files.contains_key("frame.png"));
    let why = &p.header()["parts"]["frame"]["absent"]["reason"];
    assert_eq!(why, "the file is gone");
}

#[test]
fn a_report_goes_as_whoever_it_was_frozen_under() {
    let mut p = reporting();
    p.write("the list jumps");
    let work = p.laptop.add_profile("work");
    p.in_front(work.profile());
    let whose = p.report().of_another.clone();
    assert_eq!(whose, Some(ByteKey(p.laptop.profile())));
    p.send();
    assert_ne!(work.host_id(), p.laptop.host_id());
    assert_eq!(p.sent().from, p.laptop.host_id());
}

#[test]
fn a_report_begun_with_no_profile_goes_once_there_is_one() {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    let (app, profiles) = w.attach_holding(laptop, DeskConfig::default(), Kind::Profiles);
    let mut p = Person { w, laptop, app };
    p.act(ReportsAct::Begin(a_frozen_screen(1)));
    p.write("nothing opens");
    assert_eq!(p.report().send, Offer::Disabled(Why::NotRunning));
    p.w.release(profiles);
    p.w.settle();
    p.send();
    let why = &p.header()["parts"]["dump"]["absent"]["reason"];
    assert_eq!(why, "nothing was running to gather them from");
}

// --- exporting the records ----------------------------------------------

#[test]
fn exporting_the_records_hands_one_file_to_the_system() {
    let mut p = person();
    p.app.press_stale(DeskIntent::OpenPage(Page::Settings));
    p.w.settle();
    p.app.effects();
    let held = p.w.hold_request(&p.app, Kind::Dump, p.laptop);
    let page = |p: &Person| p.app.screen().pages.export.clone().expect("it is open");
    let export = page(&p).export;
    p.press(&export);
    assert_eq!(page(&p).export, Offer::Disabled(Why::Working));
    p.app.press_stale(Act::Reports(ReportsAct::Export));
    p.w.release(held);
    p.w.settle();
    let effects = p.app.effects();
    assert!(
        matches!(effects.as_slice(), [Effect::Share(_)]),
        "{effects:?}"
    );
    assert!(matches!(page(&p).export, Offer::Ready(_)));
}

#[test]
fn an_export_that_failed_says_so() {
    let mut p = person();
    p.app.press_stale(DeskIntent::OpenPage(Page::Settings));
    p.w.settle();
    let held = p.w.hold_request(&p.app, Kind::Dump, p.laptop);
    p.act(ReportsAct::Export);
    p.w.lose(held);
    p.w.settle();
    let page = p.app.screen().pages.export.clone().expect("it is open");
    assert_eq!(page.failed, Some(NotTaken::Lost));
}

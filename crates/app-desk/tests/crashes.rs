//! What becomes of the app's own crash, which the system tells it of once it
//! is opened again.

use app_core::crashes::CrashesView;
use app_core::kit::{HostNews, Kind};
use app_core::{NotTaken, Offer};
use app_desk::{DeskConfig, DeskCore};
use app_test::TestApp;
use app_world::{Held, Machine, Service, World};
use wire::UpdateSettingsRequest;

struct Person {
    w: World,
    laptop: Machine,
    app: TestApp<DeskCore>,
    /// Kept from the app until a profile is to be in front.
    profiles: Option<Held>,
}

/// An app just opened, with no profile in front yet.
fn just_opened() -> Person {
    let mut w = World::new(1);
    let laptop = w.machine("laptop");
    let (app, profiles) = w.attach_holding(laptop, DeskConfig::default(), Kind::Profiles);
    Person::start(w, laptop, app, profiles)
}

/// The same a moment later, the app having crashed the last time.
fn after_a_crash() -> Person {
    let mut p = just_opened();
    p.open_a_profile();
    p.crashed_at(1);
    p
}

impl Person {
    fn start(mut w: World, laptop: Machine, app: TestApp<DeskCore>, profiles: Held) -> Self {
        w.settle();
        Person {
            w,
            laptop,
            app,
            profiles: Some(profiles),
        }
    }

    fn open_a_profile(&mut self) {
        let profiles = self.profiles.take().expect("none is in front yet");
        self.w.release(profiles);
        self.w.settle();
    }

    /// The system tells the app that it crashed, at this place in it.
    fn crashed_at(&mut self, offset: u64) {
        self.app.host(HostNews::Crashed(diagnostic(offset)));
        self.w.settle();
    }

    fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    fn asked(&self) -> Option<CrashesView> {
        self.app.screen().pages.crashes.clone()
    }

    /// Asked whether these may be sent: how many, and yes, always and no.
    fn question(&self) -> (u32, [Offer; 3]) {
        match self.asked() {
            Some(CrashesView::MaySend {
                crashes,
                send,
                always_send,
                dont_send,
            }) => (crashes, [send, always_send, dont_send]),
            other => panic!("it asks nothing: {other:?}"),
        }
    }

    /// Told that some did not go: why, and the two answers.
    fn not_sent(&self) -> (NotTaken, [Offer; 2]) {
        match self.asked() {
            Some(CrashesView::NotSent {
                why,
                try_again,
                dont_send,
            }) => (why, [try_again, dont_send]),
            other => panic!("it says nothing of them: {other:?}"),
        }
    }

    /// Quits the app and opens it again.
    fn quit(self) -> Self {
        let Person {
            mut w, laptop, app, ..
        } = self;
        let (app, profiles) = w.relaunch_holding(app, Kind::Profiles);
        Person::start(w, laptop, app, profiles)
    }

    fn sent(&self) -> usize {
        self.w.sent_reports().len()
    }
}

/// What the system writes of a crash, as short as it can be.
fn diagnostic(offset: u64) -> Vec<u8> {
    let frame = format!(r#"{{"binaryName":"amux","offsetIntoBinaryTextSegment":{offset}}}"#);
    let stack = format!(r#"{{"threadAttributed":true,"callStackRootFrames":[{frame}]}}"#);
    let tree = format!(r#"{{"callStacks":[{stack}]}}"#);
    let about = r#"{"appVersion":"1.0"}"#;
    format!(r#"{{"callStackTree":{tree},"diagnosticMetaData":{about}}}"#).into_bytes()
}

#[test]
fn a_crash_is_sent_once_the_person_says_so() {
    let mut p = after_a_crash();
    let (crashes, [send, ..]) = p.question();
    assert_eq!((crashes, p.sent()), (1, 0));
    p.press(&send);
    assert_eq!(p.sent(), 1);
    assert_eq!(p.asked(), None);
}

#[test]
fn a_no_sends_nothing_and_is_not_asked_again() {
    let mut p = after_a_crash();
    let (_, [.., no]) = p.question();
    p.press(&no);
    assert_eq!(p.asked(), None);
    let mut p = p.quit();
    p.open_a_profile();
    assert_eq!((p.asked(), p.sent()), (None, 0));
}

#[test]
fn always_sending_sends_this_one_and_asks_about_no_other() {
    let mut p = after_a_crash();
    let (_, [_, always, _]) = p.question();
    p.press(&always);
    assert_eq!(p.sent(), 1);
    assert!(p.laptop.settings().auto_reports);
    p.crashed_at(2);
    p.w.advance(60_000);
    assert_eq!((p.asked(), p.sent()), (None, 2));
}

#[test]
fn a_crash_goes_by_itself_where_reports_do() {
    let mut p = just_opened();
    p.laptop.change_settings(&UpdateSettingsRequest {
        auto_reports: Some(true),
        ..UpdateSettingsRequest::default()
    });
    p.open_a_profile();
    p.crashed_at(1);
    assert_eq!((p.asked(), p.sent()), (None, 1));
}

#[test]
fn a_crash_heard_of_before_there_is_a_profile_waits_for_one() {
    let mut p = just_opened();
    p.crashed_at(1);
    assert_eq!(p.asked(), None);
    p.open_a_profile();
    assert_eq!(p.question().0, 1);
}

#[test]
fn a_crash_outlives_an_app_quit_before_there_was_a_profile() {
    let mut p = just_opened();
    p.crashed_at(1);
    let mut p = p.quit();
    p.open_a_profile();
    assert_eq!(p.question().0, 1);
}

#[test]
fn several_crashes_are_one_question_and_one_answer() {
    let mut p = just_opened();
    p.crashed_at(1);
    p.crashed_at(2);
    p.open_a_profile();
    let (crashes, [send, ..]) = p.question();
    assert_eq!(crashes, 2);
    p.press(&send);
    assert_eq!((p.asked(), p.sent()), (None, 2));
}

#[test]
fn a_yes_answers_only_for_the_crashes_it_was_asked_about() {
    let mut p = after_a_crash();
    let (_, [send, ..]) = p.question();
    p.crashed_at(2);
    p.press(&send);
    assert_eq!(p.sent(), 1);
    assert_eq!(p.question().0, 1);
}

#[test]
fn a_crash_that_did_not_go_says_why_and_goes_when_tried_again() {
    let mut p = just_opened();
    p.open_a_profile();
    p.crashed_at(1);
    p.crashed_at(2);
    let (_, [send, ..]) = p.question();
    let held = p.w.hold_request(&p.app, Kind::SendCrash, p.laptop);
    p.press(&send);
    // The reports go one after the other: the second is stopped on its way
    // while the service changes its mind.
    let second = p.w.hold_request(&p.app, Kind::SendCrash, p.laptop);
    p.w.release(held);
    p.w.settle();
    assert!(p.w.holds(&second));
    assert_eq!(p.w.sent_reports().len(), 1);
    p.w.reports_go_to(Service::Refuses("the service is full".to_owned()));
    p.w.release(second);
    p.w.settle();
    let (why, [again, _]) = p.not_sent();
    assert!(matches!(why, NotTaken::Said(said) if said.contains("the service is full")));
    p.w.reports_go_to(Service::Takes);
    p.press(&again);
    assert_eq!((p.asked(), p.sent()), (None, 2), "each went once");
}

#[test]
fn a_crash_that_did_not_go_can_be_given_up() {
    let mut p = after_a_crash();
    p.w.reports_go_to(Service::Away);
    let (_, [send, ..]) = p.question();
    p.press(&send);
    let (_, [_, no]) = p.not_sent();
    p.press(&no);
    p.w.reports_go_to(Service::Takes);
    p.w.advance(60_000);
    assert_eq!((p.asked(), p.sent()), (None, 0));
}

#[test]
fn nothing_is_asked_where_there_is_nowhere_to_send() {
    let mut p = just_opened();
    p.w.reports_go_to(Service::Nowhere);
    p.open_a_profile();
    p.crashed_at(1);
    assert_eq!(p.asked(), None);
}

#[test]
fn a_crash_that_stops_the_app_again_as_it_is_read_does_so_once() {
    let mut p = just_opened();
    p.crashed_at(1);
    let held = p.w.hold_request(&p.app, Kind::ReportCrash, p.laptop);
    p.open_a_profile();
    p.w.until_held(&held);
    let mut p = p.quit();
    let again = p.w.hold_request(&p.app, Kind::ReportCrash, p.laptop);
    p.open_a_profile();
    let story = p.w.story().join("\n");
    assert_eq!(story.matches("ReportCrash(").count(), 1, "{story}");
    drop(again);
}

#[test]
fn a_crash_nothing_could_take_is_handed_over_again() {
    let mut p = just_opened();
    p.open_a_profile();
    let held = p.w.hold_request(&p.app, Kind::ReportCrash, p.laptop);
    p.crashed_at(1);
    p.w.lose(held);
    p.w.settle();
    assert_eq!(p.asked(), None);
    p.w.advance(5_000);
    assert_eq!(p.question().0, 1);
}

#[test]
fn at_most_ten_crashes_wait() {
    let mut p = just_opened();
    for offset in 1..=12 {
        p.crashed_at(offset);
    }
    p.open_a_profile();
    assert_eq!(p.question().0, 10);
}

#[test]
fn a_crash_holds_none_of_the_systems_own_words() {
    let mut p = just_opened();
    p.open_a_profile();
    let said = String::from_utf8(diagnostic(1)).expect("it is text");
    let said = said.replace(
        r#""appVersion":"1.0""#,
        r#""appVersion":"1.0","terminationReason":"typed: secret words""#,
    );
    p.app.host(HostNews::Crashed(said.into_bytes()));
    p.w.settle();
    let (_, [send, ..]) = p.question();
    p.press(&send);
    let sent = p.w.sent_reports();
    assert!(!format!("{}{:?}", sent[0].header(), sent[0].files).contains("secret"));
}

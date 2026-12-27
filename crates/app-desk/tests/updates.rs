//! Starting again as a newer amux, without costing the person anything.

use app_core::accounts::AccountsAct;
use app_core::asks::AskField;
use app_core::fleet::FleetAct;
use app_core::kit::{Effect, HostNews, Ms};
use app_core::reports::{Area, ReportsAct};
use app_core::{Act, FieldId, Page};
use app_desk::DeskIntent;
use wire::ByteKey;

use crate::asks::three_questions;
use crate::reports::a_frozen_screen;
use crate::support::{Desk, at_the_desk, while_it_works};

const MINUTE: Ms = 60_000;

/// At a chat, with a newer amux in place.
fn with_an_update() -> Desk {
    let mut desk = at_the_desk();
    desk.app.host(HostNews::Update(Some("0.12.0".to_owned())));
    desk.app.effects();
    desk
}

impl Desk {
    /// How the app restarted since this was last asked: quietly behind
    /// other apps, or not.
    fn restarts(&mut self) -> Vec<bool> {
        let effects = self.app.effects().into_iter();
        effects
            .filter_map(|effect| match effect {
                Effect::Restart { quietly } => Some(quietly),
                _ => None,
            })
            .collect()
    }

    fn goes_behind(&mut self) {
        self.app.host(HostNews::Active(false));
    }
}

#[test]
fn an_update_restarts_the_app_once_it_is_left_alone_behind_others() {
    let mut desk = with_an_update();
    desk.goes_behind();
    desk.w.advance(10 * MINUTE - 1);
    assert!(desk.restarts().is_empty());
    desk.w.advance(1);
    assert_eq!(desk.restarts(), [true]);
}

#[test]
fn an_update_never_restarts_the_app_in_front_of_the_person() {
    let mut desk = with_an_update();
    desk.w.advance(60 * MINUTE);
    assert!(desk.restarts().is_empty());
    let update = desk.app.screen().pages.update.clone();
    assert_eq!(update.expect("it is offered").version, "0.12.0");
}

#[test]
fn an_update_restarts_the_app_in_front_behind_a_locked_screen() {
    let mut desk = with_an_update();
    desk.app.host(HostNews::Locked(true));
    desk.w.advance(10 * MINUTE);
    assert_eq!(desk.restarts(), [false]);
}

#[test]
fn going_behind_after_a_long_read_still_waits_the_whole_time() {
    let mut desk = with_an_update();
    desk.w.advance(30 * MINUTE);
    desk.goes_behind();
    desk.w.advance(9 * MINUTE);
    assert!(desk.restarts().is_empty());
}

#[test]
fn a_touch_starts_the_wait_for_a_restart_again() {
    let mut desk = with_an_update();
    desk.goes_behind();
    desk.w.advance(9 * MINUTE);
    desk.app.host(HostNews::Touched);
    desk.w.advance(9 * MINUTE);
    assert!(desk.restarts().is_empty());
    desk.w.advance(MINUTE);
    assert_eq!(desk.restarts(), [true]);
}

#[test]
fn nothing_restarts_without_a_newer_amux_to_restart_into() {
    let mut desk = with_an_update();
    let offered = desk.app.screen().pages.update.clone();
    desk.app.host(HostNews::Update(None));
    assert_eq!(desk.app.screen().pages.update, None);
    desk.goes_behind();
    desk.w.advance(60 * MINUTE);
    desk.app.press(&offered.expect("it was offered").restart);
    assert!(desk.restarts().is_empty());
}

#[test]
fn a_person_can_restart_into_an_update_at_once() {
    let mut desk = with_an_update();
    desk.type_words("half a message");
    let update = desk.app.screen().pages.update.clone();
    desk.app.press(&update.expect("it is offered").restart);
    assert_eq!(desk.restarts(), [false]);
}

#[test]
fn another_amux_running_offers_no_restart_that_would_change_nothing() {
    let mut desk = at_the_desk();
    desk.app.host(HostNews::Version("0.0.1".to_owned()));
    assert_eq!(desk.app.screen().pages.update, None);
    desk.app.host(HostNews::Update(Some("0.12.0".to_owned())));
    let update = desk.app.screen().pages.update.clone();
    desk.app.press(&update.expect("one is in place").restart);
    assert_eq!(desk.restarts(), [false]);
}

#[test]
fn a_half_written_message_holds_a_restart_back_until_it_is_sent() {
    let mut desk = with_an_update();
    desk.type_words("half a message");
    desk.goes_behind();
    desk.w.advance(60 * MINUTE);
    assert!(desk.restarts().is_empty());
    desk.press_send();
    desk.w.advance(10 * MINUTE);
    assert_eq!(desk.restarts(), [true]);
}

#[test]
fn a_half_written_answer_holds_a_restart_back() {
    let mut desk = while_it_works();
    desk.app.host(HostNews::Update(Some("0.12.0".to_owned())));
    desk.asked("one", three_questions());
    desk.w.settle();
    desk.write_in(AskField::Other(0), "green");
    desk.goes_behind();
    desk.w.advance(60 * MINUTE);
    assert!(desk.restarts().is_empty());
}

#[test]
fn a_half_written_report_holds_a_restart_back() {
    let mut desk = with_an_update();
    let begin = ReportsAct::Begin(a_frozen_screen(1));
    desk.app.press_stale(Act::Reports(begin));
    let area = Area {
        x: 1.0,
        y: 1.0,
        width: 10.0,
        height: 4.0,
    };
    desk.app.press_stale(Act::Reports(ReportsAct::Mark(area)));
    desk.goes_behind();
    desk.w.advance(60 * MINUTE);
    assert!(desk.restarts().is_empty());
    desk.app.press_stale(Act::Reports(ReportsAct::Unmark(1)));
    desk.w.advance(10 * MINUTE);
    assert_eq!(desk.restarts(), [true]);
}

#[test]
fn a_new_agents_message_holds_a_restart_back_while_its_page_is_open() {
    let mut desk = with_an_update();
    desk.app.press_stale(DeskIntent::OpenPage(Page::NewAgent));
    desk.w.settle();
    let message = FieldId::NewAgent(ByteKey(desk.here.profile()));
    desk.app.type_into(&message, "fix the login");
    desk.goes_behind();
    desk.w.advance(60 * MINUTE);
    assert!(desk.restarts().is_empty());
    // It is kept there for the next time.
    desk.app.press_stale(DeskIntent::OpenPage(Page::Devices));
    desk.w.advance(10 * MINUTE);
    assert_eq!(desk.restarts(), [true]);
}

#[test]
fn a_name_being_typed_for_an_agent_holds_a_restart_back() {
    let mut desk = with_an_update();
    let profile = ByteKey(desk.here.profile());
    let rename = FleetAct::Rename(desk.agent.clone());
    desk.app.press_stale(Act::Fleet(profile, rename));
    desk.goes_behind();
    desk.w.advance(11 * MINUTE);
    assert!(desk.restarts().is_empty());
}

#[test]
fn a_name_being_typed_for_the_device_holds_a_restart_back() {
    let mut desk = with_an_update();
    let front = AccountsAct::Switch(ByteKey(desk.here.profile()));
    desk.app.press_stale(Act::Accounts(front));
    desk.app.press_stale(DeskIntent::OpenPage(Page::Settings));
    desk.w.settle();
    desk.app.type_into(&FieldId::DeviceName, " two");
    desk.goes_behind();
    desk.w.advance(11 * MINUTE);
    assert!(desk.restarts().is_empty());
}

#[test]
fn amux_restarting_into_an_update_leaves_the_chat_open() {
    let mut desk = at_the_desk();
    let here = desk.here;
    desk.w.restart_daemon(here);
    assert_eq!(desk.app.screen().frame.chat, Some(desk.chat.clone()));
    desk.w.advance(MINUTE);
    assert_eq!(desk.app.screen().frame.chat, Some(desk.chat.clone()));
}

#[test]
fn a_restart_for_an_update_opens_the_chat_that_was_open() {
    let mut desk = with_an_update();
    desk.goes_behind();
    desk.w.advance(10 * MINUTE);
    assert_eq!(desk.restarts(), [true]);
    let desk = desk.quit();
    assert_eq!(desk.app.screen().frame.chat, Some(desk.chat.clone()));
    assert!(desk.app.screen().chats.contains_key(&desk.chat));
    // Only that once: the next start is an ordinary one.
    let desk = desk.quit();
    assert_eq!(desk.app.screen().frame.chat, None);
}

#[test]
fn a_press_after_a_restart_leaves_the_person_where_they_are() {
    let mut desk = with_an_update();
    desk.goes_behind();
    desk.w.advance(10 * MINUTE);
    desk.app = desk.w.relaunch(desk.app);
    desk.app.host(HostNews::Touched);
    desk.w.settle();
    assert_eq!(desk.app.screen().frame.chat, None);
}

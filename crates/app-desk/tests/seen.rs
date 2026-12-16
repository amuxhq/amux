//! What counts as read, here and on every other device.

use app_core::Page;
use app_core::fleet::FleetAct;
use app_core::kit::{HostNews, Kind};
use app_desk::{DeskCore, DeskIntent, WindowAct};
use app_test::TestApp;
use app_world::Step;
use ui_state::AgentKey;

use crate::support::{Home, home_from_afar, row, text};

/// How long is a look.
const LOOK: i64 = 1000;

/// An agent that has finished something, and the app of the device it runs
/// on.
fn finished() -> (Home, AgentKey, TestApp<DeskCore>) {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.finishes(&agent, "done");
    let there = home.another(home.studio);
    assert!(unseen(&home.app, &agent) && unseen(&there, &agent));
    (home, agent, there)
}

fn unseen(app: &TestApp<DeskCore>, agent: &AgentKey) -> bool {
    row(app, agent).row.card.unseen
}

#[test]
fn a_chat_looked_at_for_a_moment_is_read_on_every_device() {
    let (mut home, agent, there) = finished();
    assert!(home.row(&agent).row.card.done, "and it was ticked");
    home.open(&agent);
    home.w.advance(LOOK - 1);
    assert!(unseen(&home.app, &agent));
    home.w.advance(1);
    assert!(!unseen(&home.app, &agent) && !unseen(&there, &agent));
}

#[test]
fn a_chat_gone_past_stays_unread() {
    let (mut home, agent, there) = finished();
    let other = home.agent("other");
    home.open(&agent);
    home.w.advance(LOOK / 2);
    home.open(&other);
    home.w.advance(10 * LOOK);
    assert!(unseen(&home.app, &agent) && unseen(&there, &agent));
    // Looking twice for half a moment is not looking.
    home.open(&agent);
    home.w.advance(LOOK / 2);
    assert!(unseen(&home.app, &agent));
}

#[test]
fn what_finishes_before_their_eyes_is_never_unread_anywhere() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    let there = home.another(home.studio);
    home.open(&agent);
    home.w.advance(LOOK);
    home.finishes(&agent, "done");
    assert!(!unseen(&home.app, &agent) && !unseen(&there, &agent));
}

#[test]
fn what_finishes_while_they_use_another_app_is_unread() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.w.advance(LOOK);
    home.app.host(HostNews::Active(false));
    home.finishes(&agent, "done");
    home.w.advance(10 * LOOK);
    assert!(unseen(&home.app, &agent));
    home.app.host(HostNews::Active(true));
    home.w.advance(LOOK);
    assert!(!unseen(&home.app, &agent));
}

#[test]
fn what_finishes_behind_a_locked_screen_is_unread() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.w.advance(LOOK);
    home.app.host(HostNews::Locked(true));
    home.finishes(&agent, "done");
    home.w.advance(10 * LOOK);
    assert!(unseen(&home.app, &agent));
}

#[test]
fn what_finishes_under_another_page_is_unread_until_they_are_back() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.w.advance(LOOK);
    home.app.press_stale(DeskIntent::OpenPage(Page::Settings));
    home.finishes(&agent, "done");
    home.w.advance(10 * LOOK);
    assert!(unseen(&home.app, &agent));
    home.app
        .press_stale(DeskIntent::Window(WindowAct::CloseSettings));
    home.w.advance(LOOK);
    assert!(!unseen(&home.app, &agent));
}

#[test]
fn a_turn_that_failed_is_unread_and_not_ticked() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.works(&agent);
    home.does(&agent, &[Step::Exit { code: 1 }]);
    let card = &home.row(&agent).row.card;
    assert!(card.unseen && !card.done);
}

#[test]
fn what_was_read_while_its_device_was_away_is_told_when_it_is_back() {
    let (mut home, agent, there) = finished();
    // Read once already, so that this device holds the words.
    home.w.cut(home.studio, home.here);
    home.open(&agent);
    home.w.advance(LOOK);
    assert!(!unseen(&home.app, &agent), "here it is read at once");
    assert!(unseen(&there, &agent));
    home.w.mend(home.studio, home.here);
    home.w.advance(60_000);
    assert!(!unseen(&there, &agent) && !unseen(&home.app, &agent));
}

#[test]
fn a_turn_that_finishes_as_they_leave_stays_unread() {
    let (mut home, agent, there) = finished();
    home.open(&agent);
    let told = home.w.hold_request(&home.app, Kind::MarkSeen, &agent);
    home.w.advance(LOOK);
    home.w.until_held(&told);
    home.app.press_stale(DeskIntent::OpenPage(Page::NewAgent));
    home.finishes(&agent, "done again");
    home.w.release(told);
    home.w.settle();
    assert!(unseen(&home.app, &agent) && unseen(&there, &agent));
}

#[test]
fn a_chat_that_does_not_show_what_finished_yet_is_not_read() {
    let (mut home, agent, _there) = finished();
    // Nobody follows an agent that stopped until its chat is opened. The
    // turn it stopped in said nothing.
    home.does(&agent, &[Step::Exit { code: 0 }]);
    let mut app = home.another(home.here);
    let words = home.w.hold_request(&app, Kind::Session, &agent);
    app.press(&row(&app, &agent).menu.open.clone());
    home.w.until_held(&words);
    home.w.advance(10 * LOOK);
    assert!(unseen(&app, &agent));
    home.w.release(words);
    home.w.settle();
    home.w.advance(LOOK);
    assert!(!unseen(&app, &agent));
}

#[test]
fn an_agent_settled_by_them_has_nothing_unread() {
    let (mut home, agent, _there) = finished();
    home.act(FleetAct::Settle(agent.clone()));
    home.search("fix");
    assert!(!unseen(&home.app, &agent));
    home.search("");
    let second = home.agent("second");
    home.works(&second);
    home.does(&second, &[text("half way")]);
    home.act(FleetAct::Settle(second.clone()));
    home.act(FleetAct::SettleNow(second.clone()));
    home.search("second");
    assert!(!unseen(&home.app, &second));
}

#[test]
fn a_chat_opened_again_as_it_closes_goes_on_hearing_its_agent() {
    let (mut home, agent, _there) = finished();
    home.open(&agent);
    home.app.press_stale(DeskIntent::OpenPage(Page::NewAgent));
    home.open(&agent);
    home.finishes(&agent, "still here");
    let chat = &home.app.screen().chats[&home.here.chat(&agent)];
    let last = format!("{:?}", chat.rows.last().unwrap().kind);
    assert!(last.contains("still here"), "{last}");
}

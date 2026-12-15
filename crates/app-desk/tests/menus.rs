//! What the menus offer, and what an item chosen does.

use app_core::Page;
use app_core::kit::Offer;
use app_desk::{DeskIntent, WindowAct};
use wire::Filing;

use crate::support::{Desk, at_home, at_the_desk};

#[test]
fn the_agent_menu_is_the_same_from_the_menu_bar_the_row_and_the_title() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    let bar = home.frame().menu.agent.clone().expect("an agent is open");
    assert_eq!(bar, home.row(&agent).menu);
    assert_eq!(Some(bar), home.in_chat(&agent).menu.clone());
}

#[test]
fn with_no_chat_on_screen_the_agent_menu_offers_nothing() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    for page in [Page::Devices, Page::Usage, Page::NewAgent] {
        home.go(DeskIntent::OpenPage(page));
        assert_eq!(home.frame().menu.agent, None);
    }
}

#[test]
fn an_item_chosen_as_another_agent_takes_its_place_acts_on_the_one_it_was_shown_for() {
    let mut home = at_home();
    let first = home.agent("first");
    let then = home.agent("then");
    home.open(&first);
    let settle = home.frame().menu.agent.clone().unwrap().settle;
    home.open(&then);
    home.press(&settle);
    assert_eq!(home.studio.row_of(&first).filing(), Filing::Closed);
    assert_ne!(home.studio.row_of(&then).filing(), Filing::Closed);
}

#[test]
fn the_window_shut_turns_off_what_would_change_a_place_nobody_sees() {
    let mut home = at_home();
    let one = home.agent("one");
    let two = home.agent("two");
    home.open(&one);
    home.open(&two);
    home.go(DeskIntent::Window(WindowAct::Close));
    let menu = &home.frame().menu;
    for item in [
        &menu.back,
        &menu.find,
        &menu.devices,
        &menu.next_agent,
        &menu.sidebar,
    ] {
        assert_eq!(*item, Offer::Disabled(()));
    }
    assert!(
        matches!(menu.new_agent, Offer::Ready(_)),
        "New Agent brings the window back"
    );
}

#[test]
fn code_is_one_size_everywhere_within_bounds_and_stays_so() {
    let mut desk: Desk = at_the_desk();
    let press = |desk: &mut Desk, offer: fn(&app_desk::MenuView) -> app_desk::DeskOffer| {
        let offer = offer(&desk.app.screen().frame.menu);
        desk.app.press(&offer);
    };
    let size = |desk: &Desk| desk.app.screen().frame.code_size;
    assert_eq!(size(&desk), app_desk::CODE_USUAL);
    for _ in 0..30 {
        press(&mut desk, |menu| menu.larger.clone());
    }
    assert_eq!(size(&desk), 28);
    press(&mut desk, |menu| menu.smaller.clone());
    let desk = desk.quit();
    assert_eq!(size(&desk), 27, "the same next time");
    let mut desk = desk;
    press(&mut desk, |menu| menu.usual_size.clone());
    assert_eq!(size(&desk), app_desk::CODE_USUAL);
}

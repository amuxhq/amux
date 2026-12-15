//! What the menus offer, and what an item chosen does.

use app_core::files::{FilesOf, Finder, Listing};
use app_core::kit::{KeysTarget, Offer};
use app_core::review::ReviewAct;
use app_core::{Act, FieldId, Page};
use app_desk::{DeskIntent, Shows, SidebarAct, ToolsAct, WindowAct};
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

#[test]
fn find_searches_the_files_in_front_and_with_nothing_to_search_the_agents() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    let chat = home.frame().chat.clone().unwrap();
    let of = FilesOf::Agent(chat.clone());
    home.go(DeskIntent::Tools(
        chat.clone(),
        ToolsAct::Open(Shows::Files),
    ));
    let find = home.frame().menu.find.clone();
    home.press_desk(&find);
    let field = FieldId::FindFiles(of.clone(), Finder::In(Listing::Tree));
    assert_eq!(home.app.keys(), Some(KeysTarget::Field(field)));
    assert_eq!(home.app.screen().files[&of].finds.len(), 1);
    home.go(DeskIntent::Tools(chat, ToolsAct::NewTab));
    let find = home.frame().menu.find.clone();
    assert_eq!(find, Offer::Ready(DeskIntent::Sidebar(SidebarAct::Find)));
}

#[test]
fn go_to_file_stands_over_the_chat_and_goes_when_another_agent_is_picked() {
    let mut home = at_home();
    let first = home.agent("first");
    let then = home.agent("then");
    home.open(&first);
    let of = FilesOf::Agent(home.frame().chat.clone().unwrap());
    let go_to_file = home.frame().menu.go_to_file.clone();
    home.press_desk(&go_to_file);
    let field = FieldId::FindFiles(of.clone(), Finder::Over);
    assert_eq!(home.app.keys(), Some(KeysTarget::Field(field)));
    home.open(&then);
    let files = home.app.screen().files.get(&of);
    assert!(files.is_none_or(|files| files.finds.is_empty()));
    home.go(DeskIntent::OpenPage(Page::Devices));
    assert_eq!(home.frame().menu.go_to_file, Offer::Disabled(()));
}

#[test]
fn find_in_a_review_gives_its_search_the_keys() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    let chat = home.frame().chat.clone().unwrap();
    home.go(DeskIntent::Tools(
        chat.clone(),
        ToolsAct::Open(Shows::Review),
    ));
    let find = home.frame().menu.find.clone();
    home.press_desk(&find);
    let field = FieldId::ReviewSearch(chat);
    assert_eq!(home.app.keys(), Some(KeysTarget::Field(field)));
}

#[test]
fn next_and_previous_change_go_through_the_review_in_front_and_are_off_without_one() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    let chat = home.frame().chat.clone().unwrap();
    assert_eq!(home.frame().menu.next_change, Offer::Disabled(()));
    home.go(DeskIntent::Tools(
        chat.clone(),
        ToolsAct::Open(Shows::Review),
    ));
    let next = Act::Review(chat.clone(), ReviewAct::NextChange);
    assert_eq!(
        home.frame().menu.next_change,
        Offer::Ready(DeskIntent::Act(next))
    );
    home.go(DeskIntent::Tools(chat, ToolsAct::Open(Shows::Files)));
    assert_eq!(home.frame().menu.previous_change, Offer::Disabled(()));
    home.go(DeskIntent::OpenPage(Page::Devices));
    assert_eq!(home.frame().menu.next_change, Offer::Disabled(()));
}

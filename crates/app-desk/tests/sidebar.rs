//! The list of agents beside the chat: its arrows, its search, the settled
//! agents, and its button.

use app_core::fleet::{FleetAct, Walk};
use app_core::kit::{KeysTarget, Offer};
use app_core::{FieldId, Page, SectionKind};
use app_desk::{DeskIntent, Shows, SidebarAct, ToolsAct};
use ui_state::AgentKey;
use wire::ByteKey;

use crate::support::{Home, at_home};

/// Three idle agents, listed newest first, with the keys in the list.
fn three() -> (Home, [AgentKey; 3]) {
    let mut home = at_home();
    let one = home.agent("one");
    let two = home.agent("two");
    let three = home.agent("three");
    home.app.click_into(Some(KeysTarget::Agents));
    (home, [one, two, three])
}

impl Home {
    fn arrow(&mut self, walk: Walk) {
        self.go(DeskIntent::Sidebar(SidebarAct::Walk(walk)));
    }

    /// The agents the list shows: the settled ones on their own, or the
    /// others.
    fn shown(&self) -> Vec<String> {
        let settled = self.frame().sidebar.settled;
        let rows = self.app.screen().agents.iter();
        let rows = rows.filter(|row| (row.section == SectionKind::Closed) == settled);
        rows.map(|row| row.row.card.name.clone()).collect()
    }

    fn message_of(&self, agent: &AgentKey) -> KeysTarget {
        KeysTarget::Field(FieldId::Message(self.here.chat(agent)))
    }
}

#[test]
fn the_arrows_go_from_the_new_agent_page_through_the_chats_with_the_keys_staying_in_the_list() {
    let (mut home, [one, two, three]) = three();
    assert_eq!(home.names(), ["three", "two", "one"]);
    home.arrow(Walk::Down);
    assert_eq!(home.centre(), Some(three.clone()));
    home.arrow(Walk::Down);
    assert_eq!(home.centre(), Some(two.clone()));
    assert_eq!(home.app.keys(), Some(KeysTarget::Agents));
    assert_eq!(home.frame().sidebar.lit, Some(two));
    home.arrow(Walk::Down);
    home.arrow(Walk::Down);
    assert_eq!(home.centre(), Some(one), "held at the end");
    for _ in 0..4 {
        home.arrow(Walk::Up);
    }
    assert!(home.on_new_agent_page(), "the first stop");
    assert_eq!(home.app.keys(), Some(KeysTarget::Agents));
}

#[test]
fn a_row_pressed_opens_its_chat_to_write_in_and_the_arrows_go_on_from_it() {
    let (mut home, [one, two, _]) = three();
    // Pressing a row puts the keys in the list, and then opens the chat.
    home.app.click_into(Some(KeysTarget::Agents));
    let mut rows = home.app.screen().agents.iter();
    let row = rows.find(|row| row.row.card.agent == two).expect("listed");
    let open = row.menu.open.clone();
    home.app.press(&open);
    assert_eq!(home.centre(), Some(two.clone()));
    assert_eq!(home.app.keys(), Some(home.message_of(&two)));
    home.arrow(Walk::Down);
    assert_eq!(home.centre(), Some(one));
}

#[test]
fn the_next_agent_from_anywhere_gives_its_message_the_keys() {
    let (mut home, [_, two, three]) = three();
    home.open(&three);
    let search = KeysTarget::Field(FieldId::AgentSearch(ByteKey(home.here.profile())));
    home.app.click_into(Some(search));
    let next = home.frame().menu.next_agent.clone();
    home.press_desk(&next);
    assert_eq!(home.centre(), Some(two.clone()));
    assert_eq!(home.app.keys(), Some(home.message_of(&two)));
}

#[test]
fn down_from_the_search_goes_into_what_it_found_with_the_keys() {
    let (mut home, [_, two, _]) = three();
    home.search("two");
    home.go(DeskIntent::Sidebar(SidebarAct::IntoList));
    assert_eq!(home.centre(), Some(two.clone()));
    assert_eq!(home.app.keys(), Some(KeysTarget::Agents));
    assert_eq!(
        home.frame().sidebar.new_agent,
        Offer::Hidden,
        "no New Agent while searching"
    );
    home.go(DeskIntent::Sidebar(SidebarAct::Enter));
    assert_eq!(home.centre(), Some(two.clone()));
    assert_eq!(home.app.keys(), Some(home.message_of(&two)));
    assert_eq!(home.names(), ["three", "two", "one"], "done searching");
}

#[test]
fn escape_in_the_search_clears_it_and_leaves_the_list_the_keys() {
    let (mut home, _) = three();
    home.search("two");
    home.go(DeskIntent::Sidebar(SidebarAct::LeaveSearch));
    assert_eq!(home.names(), ["three", "two", "one"]);
    assert_eq!(home.app.keys(), Some(KeysTarget::Agents));
}

#[test]
fn return_in_the_search_opens_the_first_found_and_is_done_searching() {
    let (mut home, [one, ..]) = three();
    home.search("one");
    let first = home.frame().sidebar.open_found.clone();
    home.press_desk(&first);
    assert_eq!(home.centre(), Some(one.clone()));
    assert_eq!(home.app.keys(), Some(home.message_of(&one)));
    assert_eq!(home.names(), ["three", "two", "one"]);
    assert!(!home.frame().sidebar.search);
}

#[test]
fn a_settled_agent_a_search_finds_is_gone_to_like_the_others() {
    let (mut home, [one, ..]) = three();
    home.act(FleetAct::Settle(one.clone()));
    home.search("one");
    home.go(DeskIntent::Sidebar(SidebarAct::IntoList));
    assert_eq!(home.centre(), Some(one));
    home.search("nobody");
    assert_eq!(home.frame().sidebar.open_found, Offer::Hidden);
}

#[test]
fn the_settled_agents_are_listed_apart_with_no_new_agent_and_no_search() {
    let (mut home, [one, ..]) = three();
    home.act(FleetAct::Settle(one.clone()));
    home.search("t");
    let settled = home.frame().sidebar.show_settled.clone();
    home.press_desk(&settled);
    assert_eq!(home.shown(), ["one"], "and not narrowed by the search");
    assert_eq!(home.frame().sidebar.new_agent, Offer::Hidden);
    home.arrow(Walk::Down);
    assert_eq!(home.centre(), Some(one));
    assert_eq!(home.app.keys(), Some(KeysTarget::Agents));
    let others = home.frame().sidebar.show_others.clone();
    home.press_desk(&others);
    assert_eq!(home.shown(), ["three", "two"]);
}

#[test]
fn no_list_is_narrowed_by_words_out_of_sight() {
    let (mut home, _) = three();
    home.search("two");
    home.go(DeskIntent::OpenPage(Page::Devices));
    home.go(DeskIntent::OpenPage(Page::Fleet));
    assert_eq!(home.names(), ["three", "two", "one"]);
}

#[test]
fn find_brings_back_a_hidden_list_with_its_search_ready() {
    let (mut home, [one, ..]) = three();
    home.open(&one);
    home.go(DeskIntent::Sidebar(SidebarAct::Toggle));
    assert!(home.app.screen().pages.fleet.is_none());
    home.go(DeskIntent::OpenPage(Page::Devices));
    let find = home.frame().menu.find.clone();
    home.press_desk(&find);
    assert!(home.app.screen().pages.fleet.is_some());
    let search = KeysTarget::Field(FieldId::AgentSearch(ByteKey(home.here.profile())));
    assert_eq!(home.app.keys(), Some(search));
    assert_eq!(home.centre(), Some(one), "beside the chat that was open");
}

#[test]
fn the_search_field_is_drawn_while_it_has_words_or_the_keys() {
    let (mut home, [one, ..]) = three();
    assert!(!home.frame().sidebar.search, "a button until it is used");
    home.go(DeskIntent::Sidebar(SidebarAct::Find));
    assert!(home.frame().sidebar.search, "empty, with the keys");
    home.app.click_into(Some(home.message_of(&one)));
    assert!(!home.frame().sidebar.search, "empty, and left");
    home.search("tw");
    home.app.click_into(Some(KeysTarget::Agents));
    assert!(home.frame().sidebar.search, "words keep it");
    home.go(DeskIntent::Sidebar(SidebarAct::Settled(true)));
    assert!(!home.frame().sidebar.search, "none among the settled");
}

#[test]
fn the_sidebar_button_does_what_is_visible() {
    let (mut home, [one, ..]) = three();
    home.open(&one);
    let chat = home.here.chat(&one);
    home.go(DeskIntent::Tools(
        chat.clone(),
        ToolsAct::Open(Shows::Review),
    ));
    // The window is too narrow for the list beside the chat and its tools.
    home.go(DeskIntent::Sidebar(SidebarAct::Fits(false)));
    assert!(!home.frame().menu.sidebar_shown);
    let button = home.frame().menu.sidebar.clone();
    home.press_desk(&button);
    assert!(
        !home.frame().tools.as_ref().unwrap().open,
        "the tools give the room back"
    );
    home.go(DeskIntent::Sidebar(SidebarAct::Fits(true)));
    assert!(home.frame().menu.sidebar_shown);
    home.press_desk(&button);
    assert!(!home.frame().menu.sidebar_shown);

    // Somebody who asks for it again where only the tools are in its way.
    home.go(DeskIntent::Tools(
        chat.clone(),
        ToolsAct::Open(Shows::Review),
    ));
    home.go(DeskIntent::Sidebar(SidebarAct::Fits(false)));
    home.press_desk(&button);
    assert!(home.frame().menu.sidebar_shown);
    assert!(!home.frame().tools.as_ref().unwrap().open);
    home.go(DeskIntent::Sidebar(SidebarAct::Fits(true)));
    assert!(home.frame().menu.sidebar_shown && !home.frame().sidebar.alone);
    home.press_desk(&button);

    // Nor does it do anything else beside the devices.
    home.go(DeskIntent::OpenPage(Page::Devices));
    home.press_desk(&button);
    assert!(home.frame().sidebar.on && home.frame().menu.sidebar_shown);
    home.press_desk(&button);
    assert!(!home.frame().sidebar.on && !home.frame().menu.sidebar_shown);
}

#[test]
fn a_window_too_narrow_for_both_has_the_list_in_the_chats_place_until_one_is_gone_on_to() {
    let (mut home, [one, two, _]) = three();
    home.open(&one);
    home.go(DeskIntent::Sidebar(SidebarAct::Fits(false)));
    assert!(!home.frame().menu.sidebar_shown);
    let button = home.frame().menu.sidebar.clone();
    home.press_desk(&button);
    assert!(home.frame().sidebar.alone && home.frame().menu.sidebar_shown);
    assert_eq!(home.app.keys(), Some(KeysTarget::Agents));
    // The arrows look through it, and Return goes on.
    home.arrow(Walk::Up);
    assert_eq!(home.centre(), Some(two.clone()));
    assert!(home.frame().sidebar.alone);
    home.go(DeskIntent::Sidebar(SidebarAct::Enter));
    assert!(!home.frame().sidebar.alone && !home.frame().menu.sidebar_shown);
    assert_eq!(home.app.keys(), Some(home.message_of(&two)));

    // Find brings it with the search ready, and what is found is gone on to.
    let find = home.frame().menu.find.clone();
    home.press_desk(&find);
    assert!(home.frame().sidebar.alone && home.frame().sidebar.search);
    home.search("one");
    home.go(DeskIntent::Sidebar(SidebarAct::OpenFound));
    assert_eq!(home.centre(), Some(one));
    assert!(!home.frame().sidebar.alone);

    // Its button puts it away again, and a wider window has both.
    home.press_desk(&button);
    home.press_desk(&button);
    assert!(!home.frame().menu.sidebar_shown);
    home.go(DeskIntent::Sidebar(SidebarAct::Fits(true)));
    assert!(home.frame().menu.sidebar_shown && !home.frame().sidebar.alone);
}

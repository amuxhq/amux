//! The tool window beside each chat: its tabs, which one is in front, and
//! whether it has the whole window.

use app_core::files::{FileAct, FilesAct, FilesOf};
use app_core::fleet::FleetAct;
use app_core::kit::{KeysTarget, Kind, Offer};
use app_core::review::ReviewAct;
use app_core::terminals::TerminalsAct;
use app_core::{Act, FieldId, Page, Why};
use app_desk::{DeskIntent, Shows, ToolsAct, ToolsView};
use app_world::World;
use ui_format::FileLink;
use ui_state::AgentKey;
use wire::ByteKey;

use crate::support::{Home, at_home, home_from_afar, row};

impl Home {
    /// Does something to the tool window of the chat on screen.
    fn tool(&mut self, act: ToolsAct) {
        let chat = self.frame().chat.clone().expect("a chat is open");
        self.go(DeskIntent::Tools(chat, act));
    }

    fn tools(&self) -> &ToolsView {
        self.frame().tools.as_ref().expect("a chat is on screen")
    }

    /// The tabs, in order, and the one in front.
    fn tabs(&self) -> (Vec<Shows>, Option<Shows>) {
        let tabs = &self.tools().tabs;
        let front = tabs
            .iter()
            .find(|tab| tab.front)
            .map(|tab| tab.shows.clone());
        (tabs.iter().map(|tab| tab.shows.clone()).collect(), front)
    }

    fn close_tab(&mut self, shows: Shows) {
        let tab = self.tools().tabs.iter().find(|tab| tab.shows == shows);
        let close = tab.expect("the tab is open").close.clone();
        self.press_desk(&close);
    }

    /// A notification about a terminal of the agent's, clicked.
    /// The view of the shell that comes in front.
    fn notice(&mut self, agent: &AgentKey, shell: &str) -> u64 {
        let notice = FleetAct::Notice {
            agent: agent.clone(),
            terminal: Some(shell.to_owned()),
        };
        self.act(notice);
        let Some(Shows::Terminal(view)) = self.tabs().1 else {
            panic!("a terminal in front: {:?}", self.tabs());
        };
        view
    }
}

#[test]
fn each_chat_keeps_its_own_tabs_as_they_were_left() {
    let mut home = at_home();
    let one = home.agent("one");
    let two = home.agent("two");
    home.open(&one);
    home.tool(ToolsAct::Open(Shows::Review));
    home.tool(ToolsAct::Open(Shows::Files));
    home.tool(ToolsAct::Wide(true));
    home.open(&two);
    assert_eq!(home.tabs(), (vec![], None));
    assert!(!home.tools().open);
    home.open(&one);
    let tabs = vec![Shows::Review, Shows::Files];
    assert_eq!(home.tabs(), (tabs, Some(Shows::Files)));
    assert!(home.tools().wide);
}

#[test]
fn the_tools_open_on_what_can_be_opened_not_on_a_review() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.tool(ToolsAct::Toggle);
    assert_eq!(home.tabs(), (vec![Shows::Choosing], Some(Shows::Choosing)));
}

#[test]
fn a_tool_picked_in_a_new_tab_takes_its_place_and_one_already_open_shows_its_own() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.tool(ToolsAct::Toggle);
    let review = home.tools().review.clone();
    home.press_desk(&review);
    assert_eq!(home.tabs(), (vec![Shows::Review], Some(Shows::Review)));
    home.tool(ToolsAct::NewTab);
    home.tool(ToolsAct::Open(Shows::Files));
    home.tool(ToolsAct::NewTab);
    home.tool(ToolsAct::Open(Shows::Review));
    let tabs = vec![Shows::Review, Shows::Files];
    assert_eq!(home.tabs(), (tabs, Some(Shows::Review)), "never a second");
}

#[test]
fn closing_the_tab_in_front_shows_the_next_else_the_one_before_and_the_last_shuts_the_window() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    for shows in [Shows::Review, Shows::Files, Shows::Page(1)] {
        home.tool(ToolsAct::Open(shows));
    }
    home.tool(ToolsAct::Open(Shows::Files));
    home.close_tab(Shows::Files);
    assert_eq!(home.tabs().1, Some(Shows::Page(1)));
    home.close_tab(Shows::Page(1));
    assert_eq!(home.tabs().1, Some(Shows::Review));
    home.tool(ToolsAct::Wide(true));
    home.close_tab(Shows::Review);
    assert!(!home.tools().open);
    home.tool(ToolsAct::Toggle);
    assert!(!home.tools().wide, "it opens beside the chat again");
}

#[test]
fn close_is_for_the_tab_in_sight_and_then_for_the_window() {
    let mut home = at_home();
    let agent = home.agent("one");
    home.open(&agent);
    for shows in [Shows::Review, Shows::Files] {
        home.tool(ToolsAct::Open(shows));
    }
    let close = |home: &mut Home| {
        let menu = home.frame().menu.clone();
        home.press_desk(&menu.close);
        menu.closes_tab
    };
    assert!(close(&mut home));
    assert_eq!(home.tabs().0, [Shows::Review]);
    // A tab out of sight is not what the person means to close.
    home.tool(ToolsAct::Toggle);
    assert!(!home.frame().menu.closes_tab);
    home.tool(ToolsAct::Toggle);
    home.go(DeskIntent::OpenPage(Page::Devices));
    assert!(!home.frame().menu.closes_tab);
    home.go(DeskIntent::OpenPage(Page::Fleet));
    assert!(close(&mut home));
    assert_eq!(home.tabs().0, []);
    assert!(home.frame().windows.main);
    assert!(!close(&mut home));
    assert!(!home.frame().windows.main);
}

#[test]
fn full_width_is_each_chats_own_and_ends_when_the_tools_shut() {
    let mut home = at_home();
    let one = home.agent("one");
    let two = home.agent("two");
    home.open(&one);
    home.tool(ToolsAct::Open(Shows::Review));
    home.tool(ToolsAct::Wide(true));
    home.open(&two);
    home.tool(ToolsAct::Open(Shows::Review));
    assert!(!home.tools().wide);
    home.tool(ToolsAct::Wide(true));
    home.tool(ToolsAct::Toggle);
    home.tool(ToolsAct::Toggle);
    assert!(!home.tools().wide);
    home.open(&one);
    assert!(home.tools().wide);
}

#[test]
fn a_chat_covered_by_its_tools_is_not_read_until_it_is_back() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    home.finishes(&agent, "done");
    home.open(&agent);
    home.tool(ToolsAct::Open(Shows::Review));
    home.tool(ToolsAct::Wide(true));
    let there = home.another(home.studio);
    home.w.advance(10_000);
    assert!(
        row(&home.app, &agent).row.card.unseen,
        "covered is not read"
    );
    home.tool(ToolsAct::Wide(false));
    home.w.advance(1_000);
    assert!(
        !row(&there, &agent).row.card.unseen,
        "read here is read everywhere"
    );
}

#[test]
fn opening_a_chat_whose_agent_waits_shows_it_over_its_tools() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    let other = home.agent("other");
    home.open(&agent);
    home.tool(ToolsAct::Open(Shows::Review));
    home.tool(ToolsAct::Wide(true));
    home.open(&other);
    home.asks(&agent);
    home.open(&agent);
    assert!(!home.tools().wide);
    assert_eq!(
        home.tabs().1,
        Some(Shows::Review),
        "the tools stay beside it"
    );
}

#[test]
fn a_settled_agents_tabs_go_once_it_is_left() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    let other = home.agent("other");
    home.open(&agent);
    home.tool(ToolsAct::Open(Shows::Review));
    home.act(FleetAct::Settle(agent.clone()));
    assert_eq!(
        home.tabs().1,
        Some(Shows::Review),
        "not while it is in front"
    );
    home.open(&other);
    home.go(DeskIntent::OpenChat(home.here.chat(&agent)));
    assert_eq!(home.tabs(), (vec![], None));
}

#[test]
fn an_agent_put_back_before_it_is_left_keeps_its_tabs() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    let other = home.agent("other");
    home.open(&agent);
    home.tool(ToolsAct::Open(Shows::Review));
    home.act(FleetAct::Settle(agent.clone()));
    home.act(FleetAct::PutBack(agent.clone()));
    home.open(&other);
    home.open(&agent);
    assert_eq!(home.tabs().1, Some(Shows::Review));
}

#[test]
fn a_notice_about_a_terminal_opens_its_chat_with_the_terminal_in_front_and_the_keys() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    let other = home.agent("other");
    home.open(&other);
    home.go(DeskIntent::OpenPage(Page::Devices));
    let view = home.notice(&agent, "8a770919e867");
    assert_eq!(home.centre(), Some(agent.clone()));
    assert_eq!(
        home.tabs(),
        (vec![Shows::Terminal(view)], Some(Shows::Terminal(view)))
    );
    let chat = home.here.chat(&agent);
    assert_eq!(home.app.keys(), Some(KeysTarget::Terminal(chat, view)));
}

#[test]
fn the_terminal_key_shows_the_terminal_looked_at_last_and_hides_one_showing() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    let four = home.notice(&agent, "0f3e2a6b1c94");
    home.notice(&agent, "8a770919e867");
    home.tool(ToolsAct::Open(Shows::Review));
    let tab = |home: &Home, shows| {
        let tab = home.tools().tabs.iter().find(|tab| tab.shows == shows);
        tab.unwrap().show.clone()
    };
    let tab_four = tab(&home, Shows::Terminal(four));
    home.press_desk(&tab_four);
    let review = tab(&home, Shows::Review);
    home.press_desk(&review);
    let terminal = home.frame().menu.terminal.clone();
    home.press_desk(&terminal);
    assert_eq!(
        home.tabs().1,
        Some(Shows::Terminal(four)),
        "not the last in the row"
    );
    let terminal = home.frame().menu.terminal.clone();
    home.press_desk(&terminal);
    assert!(!home.tools().open);
}

#[test]
fn the_terminal_key_does_nothing_where_no_chat_is_on_screen() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.notice(&agent, "0f3e2a6b1c94");
    home.tool(ToolsAct::Toggle);
    for page in [Page::Devices, Page::Usage, Page::NewAgent] {
        home.go(DeskIntent::OpenPage(page));
        assert_eq!(
            home.frame().menu.terminal,
            Offer::Disabled(Why::NothingInFront)
        );
        assert_eq!(
            home.frame().menu.tools,
            Offer::Disabled(Why::NothingInFront)
        );
    }
    home.open(&agent);
    assert!(!home.tools().open, "nothing opened out of sight");
}

#[test]
fn a_provider_subagent_offers_neither_review_nor_files() {
    let mut home = at_home();
    let top = home.agent("top");
    home.works(&top);
    home.does(&top, &[crate::support::provider_subagent()]);
    let native = home
        .studio
        .agents()
        .into_iter()
        .find(|agent| *agent != top)
        .unwrap();
    home.go(DeskIntent::OpenChat(home.here.chat(&native)));
    assert_eq!(
        (&home.tools().review, &home.tools().files),
        (&Offer::Hidden, &Offer::Hidden)
    );
    assert_eq!(
        home.frame().menu.tools,
        Offer::Disabled(Why::NoFolder),
        "nothing to show yet"
    );
    home.open(&top);
    assert!(matches!(home.tools().review, Offer::Ready(_)));
}

#[test]
fn tabs_wait_in_a_profile_while_another_is_in_front() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.tool(ToolsAct::Open(Shows::Review));
    let work = home.here.add_profile("work");
    let switch =
        |to: Vec<u8>| app_core::Act::Accounts(app_core::accounts::AccountsAct::Switch(ByteKey(to)));
    home.app.press_stale(switch(work.profile()));
    home.w.settle();
    home.app.press_stale(switch(home.here.profile()));
    home.w.settle();
    home.open(&agent);
    assert_eq!(home.tabs().1, Some(Shows::Review));
}

#[test]
fn a_page_that_comes_after_the_person_went_to_another_chat_opens_beside_its_own() {
    let mut home = at_home();
    home.studio.write("code/demo.html", "<p>Hello</p>\n");
    let first = home.studio.agent_in("first", "~/code");
    let then = home.agent("then");
    home.open(&first);
    let chat = home.frame().chat.clone().unwrap();
    let held = home.w.hold_reply(&home.app, Kind::ReadFile, home.studio);
    let link = FileLink::whole("demo.html");
    let open = FilesAct::Open { link, aside: false };
    home.go(DeskIntent::Act(Act::Files(FilesOf::Agent(chat), open)));
    home.w.until_held(&held);
    home.open(&then);
    home.w.release(held);
    home.w.settle();
    assert_eq!(home.centre(), Some(then));
    assert!(!home.tools().open);
    home.open(&first);
    assert_eq!(home.tabs(), (vec![Shows::Page(1)], Some(Shows::Page(1))));
}

#[test]
fn lines_named_in_the_message_from_full_width_bring_the_chat_back_with_the_keys() {
    let mut home = at_home();
    home.studio.write("code/login.rs", "fn login() {}\n");
    let agent = home.studio.agent_in("fix-login", "~/code");
    home.w.settle();
    home.open(&agent);
    let chat = home.frame().chat.clone().unwrap();
    let of = FilesOf::Agent(chat.clone());
    let link = FileLink::whole("login.rs");
    let open = FilesAct::Open { link, aside: false };
    home.go(DeskIntent::Act(Act::Files(of.clone(), open)));
    home.tool(ToolsAct::Wide(true));
    let id = home.app.screen().files[&of].open[0].id;
    let refer = FilesAct::File(id, FileAct::Refer { at: None });
    home.go(DeskIntent::Act(Act::Files(of, refer)));
    assert!(home.tools().open && !home.tools().wide);
    let message = KeysTarget::Field(FieldId::Message(chat));
    assert_eq!(home.app.keys(), Some(message));
}

#[test]
fn an_agent_that_asks_while_its_tools_have_the_window_brings_its_chat_back() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.tool(ToolsAct::Open(Shows::Review));
    home.tool(ToolsAct::Wide(true));
    home.asks(&agent);
    assert!(home.tools().open && !home.tools().wide);
    home.tool(ToolsAct::Wide(true));
    assert!(home.tools().wide, "the person may cover it again");
}

/// Somebody at the device the agents run on.
fn with_terminals() -> Home {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    Home::start(w, studio, studio)
}

impl Home {
    /// ⌃`, and the terminal it brings up says its size.
    fn terminal_key(&mut self) -> u64 {
        let key = self.frame().menu.terminal.clone();
        self.press_desk(&key);
        let Some(Shows::Terminal(view)) = self.tabs().1 else {
            panic!("a terminal in front: {:?}", self.tabs());
        };
        let chat = self.frame().chat.clone().unwrap();
        let sized = TerminalsAct::Sized {
            view,
            cols: 80,
            rows: 24,
        };
        self.go(DeskIntent::Act(Act::Terminals(chat, sized)));
        self.w.advance(20);
        view
    }
}

#[test]
fn the_terminal_key_starts_a_terminal_where_there_is_none_with_the_keys() {
    let mut home = with_terminals();
    let agent = home.agent("fix-login");
    home.open(&agent);
    let view = home.terminal_key();
    assert_eq!(home.tabs().0, [Shows::Terminal(view)]);
    let chat = home.here.chat(&agent);
    assert_eq!(home.app.keys(), Some(KeysTarget::Terminal(chat, view)));
    assert_eq!(home.studio.terminals().len(), 1);
}

#[test]
fn a_shell_that_ends_takes_its_tab_and_only_its_tab() {
    let mut home = with_terminals();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.terminal_key();
    home.tool(ToolsAct::Open(Shows::Review));
    let [shell] = home.studio.terminals()[..] else {
        panic!("one shell runs");
    };
    shell.exits(0);
    home.w.settle();
    home.w.advance(20);
    assert_eq!(home.tabs(), (vec![Shows::Review], Some(Shows::Review)));
}

#[test]
fn a_shell_that_comes_after_the_person_left_opens_beside_its_own_chat() {
    let mut home = with_terminals();
    let first = home.agent("first");
    let then = home.agent("then");
    home.open(&first);
    let held = home
        .w
        .hold_reply(&home.app, Kind::CreateTerminal, home.studio);
    let view = home.terminal_key();
    home.open(&then);
    home.w.release(held);
    home.w.settle();
    home.w.advance(20);
    assert_eq!(home.centre(), Some(then.clone()));
    assert!(!home.tools().open);
    let message = KeysTarget::Field(FieldId::Message(home.here.chat(&then)));
    assert_eq!(home.app.keys(), Some(message));
    home.open(&first);
    assert_eq!(home.tabs().1, Some(Shows::Terminal(view)));
}

#[test]
fn whether_the_files_stand_beside_a_review_is_remembered_and_going_to_one_puts_away_the_list_over_it()
 {
    let mut home = at_home();
    let agent = home.agent("one");
    home.open(&agent);
    home.tool(ToolsAct::Open(Shows::Review));
    let list = |home: &Home| (home.tools().list_beside, home.tools().list_over);
    assert_eq!(list(&home), (true, false));
    home.tool(ToolsAct::Find);
    assert_eq!(list(&home), (true, true), "a search is done in it");
    let chat = home.frame().chat.clone().expect("a chat is open");
    let path = "a.txt".to_owned();
    home.go(Act::Review(chat, ReviewAct::GoTo { path, row: None }).into());
    assert_eq!(list(&home), (true, false));
    home.tool(ToolsAct::Beside(false));
    home.app = home.w.relaunch(home.app);
    home.w.settle();
    home.open(&agent);
    home.tool(ToolsAct::Open(Shows::Review));
    assert_eq!(list(&home), (false, false));
}

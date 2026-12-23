//! Which thing has the keyboard: what the person does says where the keys
//! go, and nothing that arrives by itself takes them from where somebody is
//! typing.

use app_core::fleet::FleetAct;
use app_core::kit::{KeysTarget, Kind};
use app_core::{FieldId, Page};
use app_desk::{DeskIntent, Shows, ToolsAct};
use ui_state::AgentKey;
use wire::claude_ask::Body as Ask;
use wire::{ByteKey, ClaudePermissionAsk};

use crate::support::{Home, at_home, home_from_afar};

impl Home {
    fn message(&self, agent: &AgentKey) -> KeysTarget {
        KeysTarget::Field(FieldId::Message(self.here.chat(agent)))
    }

    fn search_field(&self) -> KeysTarget {
        KeysTarget::Field(FieldId::AgentSearch(ByteKey(self.here.profile())))
    }

    fn asks_to_run(&mut self, agent: &AgentKey) {
        let ask = Ask::Permission(ClaudePermissionAsk {
            tool_name: "Bash".to_owned(),
            description: "rm -rf build".to_owned(),
            ..Default::default()
        });
        self.studio.agent_asks(agent, "one", ask);
        self.w.settle();
    }

    fn stops_asking(&mut self, agent: &AgentKey) {
        self.studio.agent_stops_asking(agent, "one");
        self.w.settle();
    }

    fn tools_of(&mut self, agent: &AgentKey, act: ToolsAct) {
        let chat = self.here.chat(agent);
        self.go(DeskIntent::Tools(chat, act));
    }

    /// A notification about one of the agent's shells, clicked: the view
    /// of it that comes in front.
    fn terminal_notice(&mut self, agent: &AgentKey, shell: &str) -> u64 {
        self.act(FleetAct::Notice {
            agent: agent.clone(),
            terminal: Some(shell.to_owned()),
        });
        let Some(KeysTarget::Terminal(_, view)) = self.app.keys() else {
            panic!("a terminal has the keys: {:?}", self.app.keys());
        };
        view
    }
}

#[test]
fn a_chat_picked_in_the_list_gives_its_message_the_keys() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    assert_eq!(home.app.keys(), Some(home.message(&agent)));
}

#[test]
fn the_new_agent_page_takes_the_keys_when_it_is_opened() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.go(DeskIntent::OpenPage(Page::NewAgent));
    let page = KeysTarget::Field(FieldId::NewAgent(ByteKey(home.here.profile())));
    assert_eq!(home.app.keys(), Some(page));
}

#[test]
fn a_chat_still_coming_gives_its_message_the_keys_once_it_comes() {
    let mut home = home_from_afar();
    let agent = home.agent("fix-login");
    let mut app = home.w.attach::<app_desk::DeskCore>(home.here);
    let slow = home.w.hold_request(&app, Kind::Inventory, home.here);
    app.press_stale(DeskIntent::OpenChat(home.here.chat(&agent)));
    home.w.until_held(&slow);
    assert_ne!(app.keys(), Some(home.message(&agent)));
    home.w.release(slow);
    home.w.settle();
    assert_eq!(app.keys(), Some(home.message(&agent)));
}

#[test]
fn a_click_overtakes_a_request_still_waiting() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.app.keys_wait(true);
    home.open(&agent);
    assert!(
        home.app.screen().pages.keys.is_some(),
        "the message is asked for"
    );
    let search = home.search_field();
    home.app.click_into(Some(search.clone()));
    home.app.keys_wait(false);
    assert_eq!(home.app.keys(), Some(search));
    assert_eq!(home.app.screen().pages.keys, None);
}

#[test]
fn a_question_leaves_the_keys_in_the_message_and_gives_them_back_to_it() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.asks_to_run(&agent);
    assert_eq!(home.app.keys(), Some(home.message(&agent)));
    let ask = KeysTarget::Ask(home.here.chat(&agent));
    home.app.click_into(Some(ask.clone()));
    assert_eq!(home.app.keys(), Some(ask));
    home.stops_asking(&agent);
    assert_eq!(home.app.keys(), Some(home.message(&agent)));
}

#[test]
fn a_question_takes_no_keys_from_a_search_being_typed() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    let search = home.search_field();
    home.app.click_into(Some(search.clone()));
    home.asks_to_run(&agent);
    assert_eq!(home.app.keys(), Some(search));
}

#[test]
fn the_message_back_after_a_question_ends_takes_no_keys_from_a_search_being_typed() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.asks_to_run(&agent);
    let search = home.search_field();
    home.app.click_into(Some(search.clone()));
    home.stops_asking(&agent);
    assert_eq!(home.app.keys(), Some(search));
}

#[test]
fn nothing_an_agent_does_takes_the_keys_from_a_terminal() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    let view = home.terminal_notice(&agent, "8a770919e867");
    let terminal = KeysTarget::Terminal(home.here.chat(&agent), view);
    assert_eq!(home.app.keys(), Some(terminal.clone()));
    home.finishes(&agent, "done");
    home.asks_to_run(&agent);
    home.stops_asking(&agent);
    assert_eq!(home.app.keys(), Some(terminal));
}

#[test]
fn closing_a_terminal_with_the_keys_gives_them_to_the_terminal_after_it_else_the_message() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    let three = home.terminal_notice(&agent, "8a770919e867");
    let four = home.terminal_notice(&agent, "0f3e2a6b1c94");
    let chat = home.here.chat(&agent);
    let tab = |home: &Home, terminal| {
        let tabs = &home.frame().tools.as_ref().unwrap().tabs;
        let tab = tabs
            .iter()
            .find(|tab| tab.shows == Shows::Terminal(terminal));
        tab.unwrap().id
    };
    let tab_four = tab(&home, four);
    home.tools_of(&agent, ToolsAct::Close(tab_four));
    assert_eq!(home.app.keys(), Some(KeysTarget::Terminal(chat, three)));
    let tab_three = tab(&home, three);
    home.tools_of(&agent, ToolsAct::Close(tab_three));
    assert_eq!(home.app.keys(), Some(home.message(&agent)));
}

#[test]
fn closing_a_terminal_without_the_keys_moves_nothing() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.terminal_notice(&agent, "8a770919e867");
    let search = home.search_field();
    home.app.click_into(Some(search.clone()));
    let tabs = &home.frame().tools.as_ref().unwrap().tabs;
    let close = tabs[0].close.clone();
    home.press_desk(&close);
    assert_eq!(home.app.keys(), Some(search));
}

#[test]
fn the_chat_shown_again_from_full_width_gives_its_message_the_keys() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.open(&agent);
    home.tools_of(&agent, ToolsAct::Open(Shows::Review));
    home.tools_of(&agent, ToolsAct::Wide(true));
    home.app.click_into(Some(KeysTarget::Other));
    home.tools_of(&agent, ToolsAct::Wide(false));
    assert_eq!(home.app.keys(), Some(home.message(&agent)));
}

#[test]
fn a_chat_opened_while_its_agent_asks_gives_its_message_the_keys() {
    let mut home = at_home();
    let agent = home.agent("fix-login");
    home.asks_to_run(&agent);
    home.open(&agent);
    assert_eq!(home.app.keys(), Some(home.message(&agent)));
}

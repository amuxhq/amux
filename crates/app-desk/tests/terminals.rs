//! Shells in an agent's folder, opened beside its chat.

use app_core::accounts::AccountsAct;
use app_core::fleet::FleetAct;
use app_core::kit::{Effect, Kind};
use app_core::terminals::{
    TerminalCopyOf, TerminalKeyPress, TerminalProblem, TerminalRowKey, TerminalScreenView,
    TerminalSized, TerminalState, TerminalsAct, TerminalsDid, TerminalsProblem, TerminalsView,
};
use app_core::{Act, FieldId, Offer, Page};
use app_desk::{DeskCore, DeskIntent, Shows, ToolsAct};
use app_test::TestApp;
use app_world::{Terminal, World};
use wire::ByteKey;

use crate::support::Desk;

/// A chat open on the device its agent runs on.
fn at_the_desk() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    Desk::start(w, studio, studio)
}

/// The same, from another device.
fn far_away() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    Desk::start(w, studio, laptop)
}

impl Desk {
    fn terminals(&self) -> &TerminalsView {
        self.pane().terminals.as_ref().expect("terminals are shown")
    }

    fn screen(&self) -> &TerminalScreenView {
        self.terminals()
            .screen
            .as_ref()
            .expect("a terminal is on screen")
    }

    fn state(&self) -> TerminalState {
        self.screen().state.clone()
    }

    /// The text of the terminal on screen, line by line, blank lines left
    /// out.
    fn text(&self) -> Vec<String> {
        let lines = self.pane().terminal.iter();
        let text = lines.map(|line| {
            let spans = line.spans.iter().map(|span| span.text.as_str());
            spans.collect::<String>().trim_end().to_owned()
        });
        text.filter(|line| !line.is_empty()).collect()
    }

    fn terminal(&mut self, act: TerminalsAct) {
        self.app.press_stale(Act::Terminals(self.chat.clone(), act));
        self.until_drawn();
    }

    fn press_offer(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.until_drawn();
    }

    /// Lets what is ready happen, and the device draw what it was told.
    fn until_drawn(&mut self) {
        self.w.settle();
        self.w.advance(20);
    }

    /// Presses "Terminal", and the view it opens says its size.
    fn open_terminal(&mut self) -> u64 {
        let open = self.terminals().open.clone();
        self.app.press(&open);
        self.sized()
    }

    fn new_terminal(&mut self) -> u64 {
        let new = self.terminals().new.clone();
        self.app.press(&new);
        self.sized()
    }

    /// The view on screen says its size, as it is drawn.
    fn sized(&mut self) -> u64 {
        let view = self.screen().view;
        self.terminal(TerminalsAct::Sized {
            view,
            cols: 80,
            rows: 24,
        });
        view
    }

    fn types(&mut self, view: u64, text: &str) {
        let press = TerminalKeyPress::Text {
            text: text.to_owned(),
        };
        self.terminal(TerminalsAct::Key { view, press });
    }

    /// The one shell that runs on the agent's device.
    fn shell(&self) -> Terminal {
        let [shell] = self.studio.terminals()[..] else {
            panic!("one shell runs: {:?}", self.studio.terminals());
        };
        shell
    }

    /// A tab to choose another tool in comes in front: the terminal goes
    /// out of sight.
    fn hide_terminal(&mut self) {
        let chat = self.chat.clone();
        self.app
            .press_stale(DeskIntent::Tools(chat, ToolsAct::NewTab));
        self.until_drawn();
    }

    fn show_terminal(&mut self, view: u64) {
        let open = ToolsAct::Open(Shows::Terminal(view));
        self.app
            .press_stale(DeskIntent::Tools(self.chat.clone(), open));
    }

    /// The views this app has, as the terminals list them.
    fn views(&self) -> Vec<u64> {
        self.terminals().tabs.iter().map(|tab| tab.view).collect()
    }
}

// --- offering and opening ----------------------------------------------------

#[test]
fn terminals_are_offered_only_once_the_agents_device_says_it_runs_them() {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let mut desk = Desk::start(w, studio, studio);
    desk.leave();
    let held = desk.hold_reply(Kind::Terminals);
    let chat = desk.chat.clone();
    desk.open(&chat);
    assert_eq!(desk.terminals().open, Offer::Hidden, "not yet said");
    desk.w.release(held);
    desk.w.settle();
    assert!(desk.terminals().open.ready().is_some());
}

#[test]
fn an_agent_just_started_opens_a_terminal_once_its_device_lists_it() {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    studio.write("web/.git/HEAD", "ref: refs/heads/main\n");
    let first = studio.agent_in("web-first", "~/web");
    let mut app = w.attach::<DeskCore>(studio);
    let profile = ByteKey(studio.profile());
    app.press_stale(Act::Accounts(AccountsAct::Switch(profile.clone())));
    app.press_stale(DeskIntent::OpenPage(Page::NewAgent));
    w.settle();
    app.type_into(&FieldId::NewAgent(profile), "fix the login");
    let start = app.screen().pages.new_agent.as_ref().unwrap().start.clone();
    app.press(&start);
    w.settle();
    w.advance(20);
    let mut agents = studio.agents();
    agents.retain(|agent| *agent != first);
    let [agent] = &agents[..] else {
        panic!("one agent started: {agents:?}");
    };
    let agent = agent.clone();
    let chat = studio.chat(&agent);
    let menu = app.screen().frame.menu.terminal.clone();
    assert!(menu.ready().is_some(), "{menu:?}");
    let mut desk = Desk {
        w,
        studio,
        here: studio,
        agent,
        chat,
        app,
    };
    desk.open_terminal();
    assert_eq!(desk.state(), TerminalState::Live);
    assert_eq!(desk.shell().viewers(), ["Mac"]);
}

#[test]
fn a_new_shell_is_made_in_the_agents_folder_at_the_size_it_is_drawn() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    assert_eq!(shell.size(), (80, 24));
    assert_eq!(desk.text(), ["$"]);
    assert_eq!(desk.state(), TerminalState::Live);
    desk.types(view, "make\r");
    assert_eq!(shell.typed(), "make\r");
}

#[test]
fn terminal_opens_the_shell_used_last_and_never_one_that_ended() {
    let mut desk = at_the_desk();
    let ended = desk.studio.starts_terminal(&desk.agent);
    ended.exits(0);
    let used = desk.studio.starts_terminal(&desk.agent);
    desk.w.advance(300);
    desk.open_terminal();
    assert_eq!(desk.studio.terminals(), [used]);
    assert_eq!(used.viewers(), ["Mac"]);

    let mut desk = at_the_desk();
    let ended = desk.studio.starts_terminal(&desk.agent);
    ended.exits(0);
    desk.w.advance(300);
    desk.open_terminal();
    assert_eq!(desk.shell().viewers(), ["Mac"], "a new one");
}

#[test]
fn a_new_terminal_leaves_the_others_as_they_were() {
    let mut desk = at_the_desk();
    let first = desk.open_terminal();
    desk.types(first, "top\r");
    let second = desk.new_terminal();
    assert_ne!(first, second);
    assert_eq!(desk.views(), [first, second]);
    let shells = desk.studio.terminals();
    assert_eq!(shells.len(), 2);
    assert_eq!(shells[0].typed(), "top\r");
    assert!(shells[0].is_running());
    assert_eq!(shells[0].viewers(), [""; 0], "out of sight, it is let go");
}

#[test]
fn a_tab_is_called_what_its_terminal_is_and_two_alike_are_numbered() {
    let mut desk = at_the_desk();
    desk.open_terminal();
    desk.new_terminal();
    let names = |desk: &Desk| -> Vec<String> {
        let tools = desk.app.screen().frame.tools.as_ref();
        let tabs = tools.expect("a chat is on screen").tabs.iter();
        tabs.map(|tab| tab.name.clone()).collect()
    };
    let [one, two] = &names(&desk)[..] else {
        panic!("two tabs: {:?}", names(&desk));
    };
    assert!(!one.is_empty());
    assert_eq!(*two, format!("{one} 2"));
    desk.studio.terminals()[1].runs("top");
    desk.w.advance(300);
    assert_eq!(names(&desk)[1], "top", "after the command in it");
}

#[test]
fn each_shell_listed_says_which_tab_has_it() {
    let mut desk = at_the_desk();
    let first = desk.open_terminal();
    let second = desk.new_terminal();
    let elsewhere = desk.studio.starts_terminal(&desk.agent);
    desk.until_drawn();
    let shells = desk.terminals().shells.iter();
    let mut tabs: Vec<(String, Option<u64>)> =
        shells.map(|shell| (shell.id.clone(), shell.tab)).collect();
    tabs.sort_by_key(|(_, tab)| *tab);
    let ids: Vec<Option<u64>> = tabs.iter().map(|(_, tab)| *tab).collect();
    assert_eq!(ids, [None, Some(first), Some(second)]);
    assert_eq!(
        tabs[0].0,
        elsewhere.id(),
        "the one started elsewhere has none"
    );
}

#[test]
fn keys_typed_while_the_shell_is_made_arrive_once_in_order() {
    let mut desk = at_the_desk();
    let held = desk.hold_reply(Kind::CreateTerminal);
    let view = desk.open_terminal();
    assert_eq!(desk.state(), TerminalState::Making);
    desk.types(view, "ls");
    desk.terminal(TerminalsAct::Paste {
        view,
        text: " -la".into(),
    });
    desk.terminal(TerminalsAct::RowKey {
        view,
        key: TerminalRowKey::Tab,
    });
    desk.types(view, "\r");
    desk.w.release(held);
    desk.until_drawn();
    assert_eq!(desk.shell().typed(), "ls -la\t\r");
}

#[test]
fn a_terminal_opened_and_resized_at_once_ends_up_at_the_latest_size() {
    let mut desk = at_the_desk();
    let held = desk.hold_reply(Kind::CreateTerminal);
    let view = desk.open_terminal();
    desk.terminal(TerminalsAct::Sized {
        view,
        cols: 100,
        rows: 30,
    });
    desk.w.release(held);
    // A terminal takes a new size once it has been asked for a moment.
    desk.w.advance(300);
    assert_eq!(desk.shell().size(), (100, 30));
}

#[test]
fn a_chat_left_on_a_terminal_for_long_comes_back_to_it() {
    let mut desk = at_the_desk();
    desk.open_terminal();
    let shell = desk.shell();
    desk.leave();
    desk.w.advance(6 * 60_000);
    assert!(shell.viewers().is_empty());
    let chat = desk.chat.clone();
    desk.open(&chat);
    desk.until_drawn();
    assert_eq!(desk.state(), TerminalState::Live);
    assert_eq!(shell.viewers(), ["Mac"]);
}

#[test]
fn a_shell_made_after_its_chat_was_left_is_listed_and_held_by_no_view() {
    let mut desk = at_the_desk();
    let held = desk.hold_reply(Kind::CreateTerminal);
    desk.open_terminal();
    desk.leave();
    desk.w.release(held);
    desk.until_drawn();
    let shell = desk.shell();
    assert!(shell.viewers().is_empty());
    let chat = desk.chat.clone();
    desk.open(&chat);
    desk.until_drawn();
    assert_eq!(
        desk.studio.terminals(),
        [shell],
        "the same shell, not another"
    );
    assert_eq!(shell.viewers(), ["Mac"]);
}

#[test]
fn only_the_terminal_asked_for_last_shows_and_takes_the_keys() {
    let mut desk = at_the_desk();
    let held = desk.hold_reply(Kind::CreateTerminal);
    desk.open_terminal();
    let second = desk.new_terminal();
    desk.types(second, "ls\r");
    desk.w.release(held);
    desk.until_drawn();
    assert_eq!(desk.screen().view, second);
    let mut typed: Vec<String> = desk
        .studio
        .terminals()
        .iter()
        .map(Terminal::typed)
        .collect();
    typed.sort();
    assert_eq!(typed, ["", "ls\r"]);
}

#[test]
fn a_tab_closed_while_its_shell_is_made_closes_the_shell_as_it_comes() {
    let mut desk = at_the_desk();
    let held = desk.hold_reply(Kind::CreateTerminal);
    let view = desk.open_terminal();
    desk.terminal(TerminalsAct::Close { view });
    assert!(desk.views().is_empty());
    desk.w.release(held);
    desk.until_drawn();
    assert_eq!(desk.studio.terminals(), []);
}

#[test]
fn a_shell_that_cannot_be_made_says_why_and_can_be_tried_again() {
    let mut desk = at_the_desk();
    desk.studio
        .fails_to_start_terminals(Some("the folder is gone"));
    desk.open_terminal();
    let TerminalState::Failed { why } = desk.state() else {
        panic!("it failed: {:?}", desk.state());
    };
    assert!(matches!(why, TerminalProblem::Said(_)), "{why:?}");
    desk.studio.fails_to_start_terminals(None);
    let again = desk.screen().try_again.clone();
    desk.press_offer(&again);
    assert_eq!(desk.state(), TerminalState::Live);
    assert!(desk.shell().is_running());
}

#[test]
fn a_terminal_asked_for_while_the_device_is_away_opens_once_it_is_back() {
    let mut desk = far_away();
    desk.w.cut(desk.studio, desk.here);
    desk.open_terminal();
    desk.w.advance(3_000);
    desk.w.mend(desk.studio, desk.here);
    desk.w.advance(500);
    assert_eq!(desk.state(), TerminalState::Live);
    assert_eq!(desk.shell().viewers(), ["Mac"]);
}

#[test]
fn a_close_while_the_device_is_away_is_told_once_it_answers() {
    let mut desk = far_away();
    let view = desk.open_terminal();
    let shell = desk.shell();
    desk.w.cut(desk.studio, desk.here);
    desk.until_drawn();
    desk.terminal(TerminalsAct::Close { view });
    desk.w.advance(3_000);
    desk.w.mend(desk.studio, desk.here);
    desk.w.advance(500);
    assert!(!shell.is_running());
}

#[test]
fn a_close_the_device_never_heard_in_ten_seconds_ends_nothing() {
    let mut desk = far_away();
    let view = desk.open_terminal();
    let shell = desk.shell();
    desk.w.cut(desk.studio, desk.here);
    desk.until_drawn();
    desk.terminal(TerminalsAct::Close { view });
    desk.w.advance(11_000);
    desk.w.mend(desk.studio, desk.here);
    desk.w.advance(500);
    assert!(shell.is_running());
    assert_eq!(desk.terminals().shells.len(), 1, "still listed");
}

#[test]
fn a_notice_opens_the_terminal_it_names_beside_its_chat() {
    let mut desk = at_the_desk();
    let shell = desk.studio.starts_terminal(&desk.agent);
    desk.leave();
    let notice = FleetAct::Notice {
        agent: desk.agent.clone(),
        terminal: Some(shell.id()),
    };
    desk.app
        .press_stale(Act::Fleet(ByteKey(desk.chat.profile.clone()), notice));
    desk.until_drawn();
    desk.sized();
    assert_eq!(shell.viewers(), ["Mac"]);
    assert_eq!(desk.views().len(), 1);
}

#[test]
fn another_tab_lets_go_of_the_terminal_and_coming_back_shows_what_it_printed() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    desk.hide_terminal();
    assert!(shell.viewers().is_empty());
    assert!(shell.is_running());
    shell.prints("built\r\n");
    desk.show_terminal(view);
    desk.until_drawn();
    assert_eq!(desk.text(), ["$ built"]);
    assert_eq!(desk.state(), TerminalState::Live);
}

#[test]
fn keys_typed_as_a_terminal_comes_back_arrive_once_in_order() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    desk.hide_terminal();
    let held = desk.hold_request(Kind::AttachTerminal);
    desk.show_terminal(view);
    desk.until_drawn();
    assert_eq!(desk.state(), TerminalState::Coming);
    assert_eq!(desk.text(), ["$"], "the screen it was left with");
    desk.types(view, "ls");
    desk.types(view, "\r");
    desk.w.release(held);
    desk.until_drawn();
    assert_eq!(shell.typed(), "ls\r");
}

#[test]
fn keys_typed_at_a_terminal_that_does_not_answer_are_dropped_and_said_to_be() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    desk.hide_terminal();
    let held = desk.hold_request(Kind::AttachTerminal);
    desk.show_terminal(view);
    desk.until_drawn();
    desk.types(view, "rm build\r");
    desk.w.advance(1_000);
    assert_eq!(desk.state(), TerminalState::Lost);
    assert!(desk.screen().unsent);
    desk.w.release(held);
    desk.until_drawn();
    assert_eq!(shell.typed(), "", "never run later out of sight");
}

#[test]
fn closing_a_terminal_at_an_idle_prompt_ends_its_shell() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    desk.terminal(TerminalsAct::Close { view });
    assert!(!shell.is_running());
    assert!(desk.terminals().shells.is_empty());
}

#[test]
fn closing_a_tab_behind_another_at_an_idle_prompt_ends_its_shell() {
    let mut desk = at_the_desk();
    let first = desk.open_terminal();
    let shell = desk.shell();
    desk.new_terminal();
    desk.terminal(TerminalsAct::Close { view: first });
    assert!(!shell.is_running());
}

#[test]
fn closing_a_terminal_while_a_command_runs_keeps_the_shell() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    shell.runs("make");
    desk.until_drawn();
    desk.terminal(TerminalsAct::Close { view });
    assert!(shell.is_running());
    assert_eq!(desk.terminals().shells.len(), 1);
}

#[test]
fn closing_a_terminal_another_device_views_keeps_the_shell() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    let mut other = desk.another();
    let chat = desk.chat.clone();
    other.press_stale(Act::Terminals(chat.clone(), TerminalsAct::Open));
    let theirs = other
        .screen()
        .chats
        .get(&chat)
        .and_then(|pane| pane.terminals.clone());
    let theirs = theirs
        .and_then(|it| it.screen)
        .expect("a terminal there")
        .view;
    other.press_stale(Act::Terminals(chat, sized(theirs)));
    desk.until_drawn();
    assert_eq!(shell.viewers().len(), 2);
    desk.terminal(TerminalsAct::Close { view });
    assert!(shell.is_running());
}

#[test]
fn closing_a_tab_of_a_shell_another_agents_tab_shows_keeps_it() {
    let mut desk = at_the_desk();
    let mine = desk.chat.clone();
    let view = desk.open_terminal();
    let shell = desk.shell();
    let other = desk.studio.agent_in("review", "~");
    let theirs = desk.here.chat(&other);
    desk.open(&theirs);
    desk.chat = theirs;
    desk.open_terminal();
    assert_eq!(desk.shell(), shell, "the same shell");
    desk.chat = mine.clone();
    desk.open(&mine);
    desk.terminal(TerminalsAct::Close { view });
    assert!(shell.is_running());
}

#[test]
fn quitting_the_app_ends_no_shell() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    desk.types(view, "make\r");
    let shell = desk.shell();
    let desk = desk.quit_and_open();
    assert!(shell.is_running());
    assert_eq!(desk.terminals().shells.len(), 1);
}

#[test]
fn a_daemon_restart_ends_no_shell_and_the_terminal_comes_back() {
    let mut desk = at_the_desk();
    desk.open_terminal();
    let shell = desk.shell();
    shell.prints("built\r\n");
    desk.w.restart_daemon(desk.studio);
    desk.w.advance(3_000);
    assert!(shell.is_running());
    assert_eq!(desk.state(), TerminalState::Live);
    assert_eq!(desk.text(), ["$ built"]);
}

#[test]
fn a_dropped_connection_dims_the_screen_and_connects_again_when_the_device_is_back() {
    let mut desk = far_away();
    desk.open_terminal();
    desk.w.cut(desk.studio, desk.here);
    desk.until_drawn();
    assert_eq!(desk.state(), TerminalState::Lost);
    assert_eq!(desk.text(), ["$"]);
    desk.w.advance(60_000);
    desk.w.mend(desk.studio, desk.here);
    desk.w.advance(3_000);
    assert_eq!(desk.state(), TerminalState::Live);
}

#[test]
fn the_shells_exit_closes_its_tab_and_takes_it_off_the_list() {
    let mut desk = at_the_desk();
    desk.open_terminal();
    let shell = desk.shell();
    shell.runs("false");
    shell.command_ends(1);
    shell.exits(1);
    desk.until_drawn();
    assert!(desk.views().is_empty());
    assert!(desk.terminals().shells.is_empty());
}

#[test]
fn a_command_stopped_with_control_c_did_not_fail() {
    let mut desk = at_the_desk();
    desk.open_terminal();
    let shell = desk.shell();
    // What Unix says of it, what Windows does, and a failure.
    for (code, said) in [(130, None), (-1_073_741_510, None), (2, Some(2))] {
        shell.runs("sleep 60");
        shell.command_ends(code);
        // What a shell does is told of a few times a second.
        desk.w.advance(300);
        assert_eq!(desk.terminals().shells[0].exit_code, said);
    }
}

#[test]
fn a_shell_that_dies_before_a_prompt_keeps_its_last_screen_and_offers_a_new_one() {
    let mut desk = at_the_desk();
    desk.studio.terminals_start_silent();
    desk.open_terminal();
    let shell = desk.shell();
    shell.prints("zsh: bad option\r\n");
    shell.exits(1);
    desk.until_drawn();
    assert_eq!(desk.state(), TerminalState::Ended { exit_code: Some(1) });
    assert_eq!(desk.text(), ["zsh: bad option"]);
    assert!(desk.screen().new.ready().is_some());
}

#[test]
fn a_terminal_that_is_no_longer_there_says_it_ended_and_offers_a_new_one() {
    let mut desk = at_the_desk();
    let notice = FleetAct::Notice {
        agent: desk.agent.clone(),
        terminal: Some("000000000000".into()),
    };
    desk.app
        .press_stale(Act::Fleet(ByteKey(desk.chat.profile.clone()), notice));
    desk.until_drawn();
    desk.sized();
    assert_eq!(desk.state(), TerminalState::Ended { exit_code: None });
    assert!(desk.screen().new.ready().is_some());
    desk.w.advance(5_000);
    assert_eq!(desk.state(), TerminalState::Ended { exit_code: None });
}

#[test]
fn a_tab_out_of_sight_closes_when_its_shell_ends_elsewhere() {
    let mut desk = at_the_desk();
    desk.open_terminal();
    let first = desk.shell();
    let second = desk.new_terminal();
    first.exits(0);
    desk.w.advance(300);
    assert_eq!(desk.views(), [second]);
}

#[test]
fn end_asks_first_while_a_command_runs() {
    let mut desk = at_the_desk();
    desk.open_terminal();
    let shell = desk.shell();
    shell.runs("make");
    desk.w.advance(300);
    let end = desk.screen().end.clone();
    desk.press_offer(&end);
    let ending = desk.screen().ending.clone().expect("it asks");
    assert_eq!(ending.command, "make");
    assert!(shell.is_running());
    desk.press_offer(&ending.end);
    assert!(!shell.is_running());
    assert!(desk.views().is_empty());
}

#[test]
fn end_at_an_idle_prompt_asks_nothing() {
    let mut desk = at_the_desk();
    desk.open_terminal();
    let shell = desk.shell();
    let end = desk.screen().end.clone();
    desk.press_offer(&end);
    assert!(!shell.is_running());
}

#[test]
fn an_end_that_did_not_happen_is_said_and_the_terminal_stays() {
    let mut desk = far_away();
    let view = desk.open_terminal();
    desk.w.cut(desk.studio, desk.here);
    desk.until_drawn();
    desk.terminal(TerminalsAct::End { view });
    desk.w.advance(11_000);
    let said = TerminalsProblem {
        did: TerminalsDid::End,
        why: TerminalProblem::Unreachable,
    };
    assert_eq!(desk.terminals().problem, Some(said));
    assert_eq!(desk.views(), [view]);
}

#[test]
fn a_rename_that_did_not_happen_is_said() {
    let mut desk = far_away();
    let view = desk.open_terminal();
    desk.w.cut(desk.studio, desk.here);
    desk.until_drawn();
    let name = "server".to_owned();
    desk.terminal(TerminalsAct::Rename { view, name });
    desk.w.advance(11_000);
    let problem = desk.terminals().problem.clone().expect("it is said");
    assert_eq!(problem.did, TerminalsDid::Rename);
}

#[test]
fn the_menus_start_another_terminal_beside_the_one_in_front() {
    let mut desk = at_the_desk();
    let first = desk.open_terminal();
    let new = desk.app.screen().frame.menu.new_terminal.clone();
    desk.app
        .press_stale(new.ready().expect("the device runs them").clone());
    let second = desk.sized();
    assert_ne!(first, second);
    assert_eq!(desk.views(), [first, second]);
    desk.w.advance(300);
    assert_eq!(desk.studio.terminals().len(), 2);
}

#[test]
fn a_new_name_is_written_over_the_old_one_and_can_be_let_go() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    desk.w.advance(300);
    let old = desk.terminals().shells[0].name.clone();
    let field = FieldId::TerminalName(desk.chat.clone());
    let naming = |desk: &Desk| desk.terminals().naming.clone();
    desk.terminal(TerminalsAct::AskName { view });
    let ask = naming(&desk).expect("it asks for a name");
    assert_eq!((ask.view, &ask.name.words.text), (view, &old));
    desk.app.write_over(&field, "logs");
    desk.press_offer(&naming(&desk).unwrap().cancel);
    assert_eq!(naming(&desk), None);
    desk.terminal(TerminalsAct::AskName { view });
    assert_eq!(naming(&desk).unwrap().name.words.text, old, "from anew");
    desk.app.write_over(&field, " server ");
    desk.press_offer(&naming(&desk).unwrap().rename);
    desk.w.advance(300);
    assert_eq!(naming(&desk), None);
    assert_eq!(desk.terminals().shells[0].name, "server");
    // A question about a terminal that went goes with it.
    desk.terminal(TerminalsAct::AskName { view });
    desk.terminal(TerminalsAct::End { view });
    desk.w.advance(300);
    assert!(desk.views().is_empty());
    let chat = desk.pane().terminals.as_ref();
    assert!(chat.is_none_or(|it| it.naming.is_none()));
}

#[test]
fn a_name_shows_on_every_device_and_an_empty_one_gives_back_the_derived_one() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let derived = desk.terminals().shells[0].name.clone();
    let name = "server".to_owned();
    desk.terminal(TerminalsAct::Rename { view, name });
    desk.w.advance(300);
    assert_eq!(desk.terminals().shells[0].name, "server");
    let other = desk.another();
    let theirs = other
        .screen()
        .chats
        .get(&desk.chat)
        .and_then(|pane| pane.terminals.clone());
    assert_eq!(theirs.expect("listed there").shells[0].name, "server");
    desk.terminal(TerminalsAct::Rename {
        view,
        name: String::new(),
    });
    desk.w.advance(300);
    assert_eq!(desk.terminals().shells[0].name, derived);
}

#[test]
fn a_shell_sized_for_another_view_says_so_and_one_press_takes_the_size_back() {
    let mut desk = far_away();
    desk.open_terminal();
    let shell = desk.shell();
    let _other = another_view_takes_the_size(&mut desk);
    assert_eq!(shell.size(), (100, 30));
    let TerminalSized::For { device, take } = desk.screen().sized.clone() else {
        panic!("sized elsewhere: {:?}", desk.screen().sized);
    };
    assert_eq!(device, "Mac");
    desk.press_offer(&take);
    desk.w.advance(300);
    assert_eq!(shell.size(), (80, 24));
    assert_eq!(desk.screen().sized, TerminalSized::Here);
}

#[test]
fn several_lines_pasted_at_a_shell_that_would_run_each_are_asked_about() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    desk.terminal(TerminalsAct::Paste {
        view,
        text: "make\nmake install\n".into(),
    });
    let ask = desk.screen().paste.clone().expect("it asks");
    assert_eq!(ask.lines, 2);
    assert_eq!(shell.typed(), "");
    desk.press_offer(&ask.paste);
    assert_eq!(shell.typed(), "make\rmake install\r");
}

#[test]
fn a_shell_that_takes_a_paste_whole_is_not_asked_about_it() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    shell.prints("\x1b[?2004h");
    desk.until_drawn();
    desk.terminal(TerminalsAct::Paste {
        view,
        text: "make\nmake install\n".into(),
    });
    assert_eq!(desk.screen().paste, None);
    assert_eq!(shell.typed(), "\x1b[200~make\nmake install\n\x1b[201~");
}

#[test]
fn a_tap_in_the_command_being_typed_moves_the_cursor_there() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    shell.prints("make test");
    desk.until_drawn();
    desk.terminal(TerminalsAct::Tap {
        view,
        line: 0,
        column: 2,
    });
    assert_eq!(shell.typed(), "\x1b[D".repeat(9));
}

#[test]
fn control_on_the_key_row_applies_to_the_next_key_only() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    desk.terminal(TerminalsAct::Control {
        view,
        double: false,
    });
    assert_eq!(shell.typed(), "", "it sends nothing itself");
    desk.types(view, "c");
    desk.types(view, "c");
    assert_eq!(shell.typed(), "\x03c");
}

#[test]
fn the_wheel_in_a_pager_that_takes_no_mouse_moves_it_by_its_arrows() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    shell.prints("\x1b[?1049h");
    desk.until_drawn();
    desk.terminal(TerminalsAct::Wheel {
        view,
        up: false,
        line: 5,
        column: 5,
    });
    assert_eq!(shell.typed(), "\x1b[B");
}

#[test]
fn the_key_row_follows_a_full_screen_program() {
    let mut desk = at_the_desk();
    desk.open_terminal();
    let shell = desk.shell();
    let keys = desk.screen().keys.clone();
    shell.prints("\x1b[?1049h");
    desk.until_drawn();
    assert_ne!(desk.screen().keys, keys);
}

#[test]
fn a_running_command_keeps_the_keyboard_down() {
    let mut desk = at_the_desk();
    desk.open_terminal();
    assert!(desk.screen().keyboard);
    desk.shell().runs("top");
    desk.w.advance(300);
    assert!(!desk.screen().keyboard);
}

#[test]
fn a_copy_of_a_commands_output_is_all_of_it() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    shell.runs("seq 500");
    let lines: Vec<String> = (1..=500).map(|n| n.to_string()).collect();
    shell.prints(&format!("{}\r\n", lines.join("\r\n")));
    shell.command_ends(0);
    desk.until_drawn();
    desk.app.effects();
    desk.terminal(TerminalsAct::Copy {
        view,
        of: TerminalCopyOf::Output { row: 0 },
    });
    assert_eq!(desk.app.effects(), [Effect::Copy(lines.join("\n"))]);
}

#[test]
fn reading_back_brings_the_history_read() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    let shell = desk.shell();
    let lines: Vec<String> = (1..=100).map(|n| n.to_string()).collect();
    shell.prints(&format!("{}\r\n", lines.join("\r\n")));
    desk.until_drawn();
    desk.terminal(TerminalsAct::Read {
        view,
        first: 0,
        count: 10,
    });
    let history = desk.screen().history.iter().map(|line| {
        let spans = line.spans.iter().map(|span| span.text.as_str());
        spans.collect::<String>().trim_end().to_owned()
    });
    let history: Vec<String> = history.collect();
    assert_eq!(history[0], "$ 1");
    assert_eq!(history[1..], lines[1..10]);
    let press = TerminalKeyPress::Text { text: "l".into() };
    desk.terminal(TerminalsAct::Key { view, press });
    assert!(
        desk.screen().history.is_empty(),
        "typing goes to the screen"
    );
}

#[test]
fn what_is_sent_to_the_chat_waits_in_its_message_box_even_after_leaving() {
    let mut desk = at_the_desk();
    desk.open_terminal();
    let held = desk.hold_reply(Kind::CaptureTerminal);
    let send = desk.screen().send_screen.clone();
    desk.press_offer(&send);
    desk.leave();
    desk.w.release(held);
    desk.w.settle();
    let chat = desk.chat.clone();
    desk.open(&chat);
    assert_eq!(desk.composer().chips.len(), 1);
    assert!(desk.heard().is_empty(), "nothing is sent until they send");
}

#[test]
fn an_address_the_shell_printed_opens_in_the_browser() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    desk.shell().prints("see https://example.com/docs\r\n");
    desk.until_drawn();
    let line = desk
        .pane()
        .terminal
        .iter()
        .find(|line| !line.links.is_empty());
    let link = line.expect("a link").links[0].clone();
    desk.app.effects();
    desk.terminal(TerminalsAct::OpenLink { view, link });
    let open = Effect::OpenUrl("https://example.com/docs".into());
    assert_eq!(desk.app.effects(), [open]);
}

#[test]
fn every_running_shell_of_the_folder_is_listed_for_every_agent_in_it() {
    let mut desk = at_the_desk();
    let other = desk.studio.agent_in("review", "~");
    desk.studio.starts_terminal(&desk.agent);
    desk.studio.starts_terminal(&other);
    let ended = desk.studio.starts_terminal(&other);
    ended.exits(0);
    desk.w.advance(300);
    assert_eq!(desk.terminals().shells.len(), 2);
}

#[test]
fn a_shell_no_tab_shows_is_listed_and_opens_in_a_tab_in_front() {
    let mut desk = at_the_desk();
    desk.studio.starts_terminal(&desk.agent);
    desk.until_drawn();
    let terminals = desk.terminals();
    assert!(terminals.tabs.is_empty(), "{:?}", terminals.tabs);
    let [shell] = &terminals.shells[..] else {
        panic!("the shell is listed: {:?}", terminals.shells);
    };
    let show = shell.show.clone();
    desk.press_offer(&show);
    let view = desk.screen().view;
    let tools = desk
        .app
        .screen()
        .frame
        .tools
        .clone()
        .expect("the chat is on screen");
    let front = tools.tabs.iter().find(|tab| tab.front);
    assert_eq!(front.map(|tab| &tab.shows), Some(&Shows::Terminal(view)));
}

#[test]
fn a_settled_agents_tabs_close_once_its_chat_is_left() {
    let mut desk = at_the_desk();
    desk.open_terminal();
    let shell = desk.shell();
    let settle = FleetAct::Settle(desk.agent.clone());
    desk.app
        .press_stale(Act::Fleet(ByteKey(desk.chat.profile.clone()), settle));
    desk.until_drawn();
    assert!(shell.is_running(), "never under the person looking");
    desk.leave();
    desk.until_drawn();
    assert!(!shell.is_running(), "closed as ✕ closes it");
}

#[test]
fn a_copy_whose_history_never_comes_says_why() {
    let mut desk = far_away();
    let view = desk.open_terminal();
    let shell = desk.shell();
    shell.runs("make");
    shell.command_ends(0);
    desk.until_drawn();
    desk.w.cut(desk.studio, desk.here);
    desk.until_drawn();
    desk.app.effects();
    desk.terminal(TerminalsAct::Copy {
        view,
        of: TerminalCopyOf::Output { row: 0 },
    });
    desk.w.advance(21_000);
    let problem = desk.terminals().problem.clone().expect("it is said");
    assert_eq!(problem.did, TerminalsDid::Copy);
    assert_eq!(desk.app.effects(), []);
}

#[test]
fn a_path_the_shell_printed_opens_in_the_files_at_its_line() {
    let mut desk = at_the_desk();
    let view = desk.open_terminal();
    desk.shell().prints("src/main.rs:12: unused\r\n");
    desk.until_drawn();
    let line = desk
        .pane()
        .terminal
        .iter()
        .find(|line| !line.links.is_empty());
    let link = line.expect("a link").links[0].clone();
    desk.terminal(TerminalsAct::OpenLink { view, link });
    let tabs = desk
        .app
        .screen()
        .frame
        .tools
        .as_ref()
        .expect("tools")
        .tabs
        .clone();
    let front = tabs.iter().find(|tab| tab.front).expect("a tab in front");
    assert_eq!(front.shows, Shows::Files);
}

#[test]
fn a_new_terminal_that_cannot_be_made_says_why_and_types_into_no_other_shell() {
    let mut desk = at_the_desk();
    let first = desk.open_terminal();
    let shell = desk.shell();
    desk.studio
        .fails_to_start_terminals(Some("the folder is gone"));
    let new = desk.new_terminal();
    assert!(matches!(desk.state(), TerminalState::Failed { .. }));
    desk.types(new, "ls\r");
    assert_eq!(shell.typed(), "");
    assert_eq!(desk.views(), [first, new], "the old tab is the old tab");
}

#[test]
fn the_size_offer_hides_while_the_device_is_out_of_reach() {
    let mut desk = far_away();
    desk.open_terminal();
    let _other = another_view_takes_the_size(&mut desk);
    desk.w.cut(desk.studio, desk.here);
    desk.until_drawn();
    let TerminalSized::For { take, .. } = desk.screen().sized.clone() else {
        panic!("sized elsewhere: {:?}", desk.screen().sized);
    };
    assert_eq!(take, Offer::Hidden);
}

#[test]
fn a_view_that_connects_again_by_itself_takes_the_size_from_nobody() {
    let mut desk = far_away();
    desk.open_terminal();
    let shell = desk.shell();
    let _other = another_view_takes_the_size(&mut desk);
    desk.w.cut(desk.studio, desk.here);
    desk.until_drawn();
    desk.w.mend(desk.studio, desk.here);
    desk.w.advance(3_000);
    assert_eq!(desk.state(), TerminalState::Live);
    assert_eq!(shell.size(), (100, 30));
}

/// Another window, on the agent's own device, opens the same shell at
/// 100 by 30, which takes it.
fn another_view_takes_the_size(desk: &mut Desk) -> TestApp<DeskCore> {
    let mut other = desk.w.attach::<DeskCore>(desk.studio);
    let chat = desk.studio.chat(&desk.agent);
    other.press_stale(DeskIntent::OpenChat(chat.clone()));
    desk.w.settle();
    other.press_stale(Act::Terminals(chat.clone(), TerminalsAct::Open));
    let theirs = other
        .screen()
        .chats
        .get(&chat)
        .and_then(|pane| pane.terminals.clone());
    let theirs = theirs
        .and_then(|it| it.screen)
        .expect("a terminal there")
        .view;
    let size = TerminalsAct::Sized {
        view: theirs,
        cols: 100,
        rows: 30,
    };
    other.press_stale(Act::Terminals(chat, size));
    desk.w.advance(300);
    other
}

fn sized(view: u64) -> TerminalsAct {
    TerminalsAct::Sized {
        view,
        cols: 80,
        rows: 24,
    }
}

#[test]
fn a_view_shown_before_fleet_arrives_waits_for_its_folder() {
    let mut desk = far_away();
    desk.studio.write("app/.git/HEAD", "ref: refs/heads/main\n");
    let other_agent = desk.studio.agent_in("other-work", "~/app");
    let shell_id = desk.studio.starts_terminal(&other_agent).id();
    desk.w.settle();

    // A fresh app on laptop opens the chat and terminal view (e.g. from a
    // cold-start notification tap) BEFORE Inventory has arrived to populate
    // the agent's folder. It must wait instead of attaching with folder=""
    // ($HOME), which would get NotFound on studio and permanently end the view.
    let mut other = desk.w.attach::<DeskCore>(desk.here);
    let other_chat = desk.here.chat(&other_agent);
    other.press_stale(DeskIntent::OpenChat(other_chat.clone()));
    other.press_stale(Act::Terminals(
        other_chat.clone(),
        TerminalsAct::Show {
            terminal: shell_id.clone(),
        },
    ));
    other.press_stale(Act::Terminals(other_chat.clone(), sized(1)));

    // Now let Inventory and the terminal attachment settle.
    desk.w.settle();
    desk.w.advance(200);
    let state = other
        .screen()
        .chats
        .get(&other_chat)
        .and_then(|pane| pane.terminals.as_ref())
        .and_then(|terminals| terminals.screen.as_ref())
        .expect("view live")
        .state
        .clone();
    assert_eq!(state, TerminalState::Live);
    assert_eq!(
        desk.studio.terminals().len(),
        1,
        "no stray shell was created in home"
    );
}

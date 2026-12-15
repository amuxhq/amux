//! Shells in an agent's folder, opened beside its chat.

use app_core::kit::{Effect, Kind};
use app_core::terminals::{
    TerminalCaptureOf, TerminalCopyOf, TerminalKeyPress, TerminalProblem, TerminalRowKey,
    TerminalScreenView, TerminalSized, TerminalState, TerminalsAct, TerminalsDid, TerminalsView,
};
use app_core::{Act, Offer, Tool, Why};
use app_desk::{DeskCore, DeskIntent};
use app_test::TestApp;
use app_world::{Machine, Terminal, World, experiments};

use crate::support::Desk;

/// A chat open on the device its agent runs on, which runs terminals.
fn at_the_desk() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine_running("studio", &[&experiments::TERMINALS]);
    Desk::start(w, studio, studio)
}

/// The same, from another device.
fn far_away() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine_running("studio", &[&experiments::TERMINALS]);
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

    /// Another tool's tab chosen: the terminal goes out of sight.
    fn hide_terminal(&mut self, view: u64) {
        self.app
            .press_stale(DeskIntent::CloseTool(Tool::Terminal(view)));
        self.until_drawn();
    }

    fn show_terminal(&mut self, view: u64) {
        self.app
            .press_stale(DeskIntent::OpenTool(Tool::Terminal(view)));
    }

    fn tabs(&self) -> Vec<u64> {
        self.terminals().tabs.iter().map(|tab| tab.view).collect()
    }
}

// --- offering and opening ----------------------------------------------------

#[test]
fn terminals_are_offered_only_once_the_agents_device_says_it_runs_them() {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let desk = Desk::start(w, studio, studio);
    let open = &desk.terminals().open;
    assert_eq!(*open, Offer::Disabled(Why::NoTerminals));

    let mut w = World::new(1);
    let studio = w.machine_running("studio", &[&experiments::TERMINALS]);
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
    assert_eq!(desk.tabs(), [first, second]);
    let shells = desk.studio.terminals();
    assert_eq!(shells.len(), 2);
    assert_eq!(shells[0].typed(), "top\r");
    assert!(shells[0].is_running());
    assert_eq!(shells[0].viewers(), [""; 0], "out of sight, it is let go");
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

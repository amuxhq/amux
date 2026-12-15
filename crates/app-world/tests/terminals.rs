//! Shells: amux's own terminal over one a test does the talking of, reached
//! through the calls an app makes.

use app_core::kit::calls::Carried;
use app_core::kit::{CallId, Failure};
use app_test::TestApp;
use app_world::{Machine, World, experiments};
use ui_state::AgentKey;
use wire::experimental::terminal_client_message::Of as Says;
use wire::experimental::terminal_host_message::Of as Said;
use wire::experimental::{
    TerminalCaptureRequest, TerminalClientMessage, TerminalCloseRequest, TerminalClosed,
    TerminalCreateRequest, TerminalFollowRequest, TerminalInput, TerminalOpen,
    TerminalRenameRequest, TerminalRequest, TerminalSize, TerminalSummary,
    terminal_capture_request, terminal_input,
};

use crate::probe::{Do, Probe, ask, ended, events, follow, host};

struct Two {
    w: World,
    studio: Machine,
    laptop: Machine,
    agent: AgentKey,
    app: TestApp<Probe>,
}

/// An agent on one device, an app on another, and terminals run where the
/// agent is.
fn two(seed: u64) -> Two {
    let mut w = World::new(seed);
    let studio = w.machine_running("studio", &[&experiments::TERMINALS]);
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    let agent = studio.agent("fix-login");
    w.settle();
    let app = w.attach::<Probe>(laptop);
    Two {
        w,
        studio,
        laptop,
        agent,
        app,
    }
}

impl Two {
    fn asks<R: Carried>(&mut self, request: R) -> Result<R::Answer, Failure> {
        let to = host(self.laptop, &self.agent);
        ask(&mut self.w, &mut self.app, to, request)
    }

    fn opens(&mut self, id: &str) -> CallId {
        let of = Says::Open(TerminalOpen {
            agent_id: self.agent.agent.clone(),
            terminal_id: id.to_owned(),
            size: size(80, 24),
            device: "laptop".to_owned(),
            ..TerminalOpen::default()
        });
        let to = host(self.laptop, &self.agent);
        follow(&mut self.w, &mut self.app, to, says(of))
    }

    fn writes(&mut self, view: CallId, of: Says) {
        self.app.press_stale(Do::Write(view, says(of).request()));
        self.w.settle();
    }

    /// The rows of every frame the view was sent, each where it goes.
    fn screen(&self, view: CallId) -> Vec<String> {
        let mut screen = Vec::new();
        for said in events::<TerminalClientMessage>(&self.app, view) {
            let Some(Said::Frame(frame)) = said.of else {
                continue;
            };
            for row in frame.rows {
                let y = row.y as usize;
                if screen.len() <= y {
                    screen.resize(y + 1, String::new());
                }
                let text: String = row.runs.iter().map(|run| run.text.as_str()).collect();
                screen[y] = text.trim_end().to_owned();
            }
        }
        screen.retain(|row| !row.is_empty());
        screen
    }
}

fn says(of: Says) -> TerminalClientMessage {
    TerminalClientMessage { of: Some(of) }
}

fn types(text: &str) -> Says {
    Says::Input(TerminalInput {
        of: Some(terminal_input::Of::Text(text.to_owned())),
    })
}

fn size(cols: u32, rows: u32) -> Option<TerminalSize> {
    Some(TerminalSize { cols, rows })
}

fn create(agent: &AgentKey) -> TerminalCreateRequest {
    TerminalCreateRequest {
        agent_id: agent.agent.clone(),
        size: size(80, 24),
    }
}

#[test]
fn a_shell_is_started_seen_and_typed_into_from_another_device() {
    let mut t = two(1);
    let to = host(t.laptop, &t.agent);
    let list = TerminalFollowRequest {
        agent_id: t.agent.agent.clone(),
    };
    let list = follow(&mut t.w, &mut t.app, to, list);
    let made: TerminalSummary = t.asks(create(&t.agent.clone())).unwrap();
    let [shell] = t.studio.terminals()[..] else {
        panic!("one shell runs");
    };
    assert_eq!(made.id, shell.id());

    let view = t.opens(&made.id);
    assert_eq!(t.screen(view), ["$"]);
    assert_eq!(shell.viewers(), ["laptop"]);
    t.writes(view, types("make\r"));
    assert_eq!(shell.typed(), "make\r");

    t.writes(view, Says::Ack(1));
    shell.runs("make");
    shell.prints("all built\r\n");
    t.w.advance(20);
    assert_eq!(t.screen(view), ["$ make", "all built"]);
    t.w.advance(300);
    let lists = events::<TerminalFollowRequest>(&t.app, list);
    assert_eq!(lists.last().unwrap().terminals[0].command, "make");

    // Its exit is told, and it leaves the list.
    shell.exits(0);
    t.w.settle();
    assert!(!shell.is_running());
    assert!(ended(&t.app, view).is_some());
    let lists = events::<TerminalFollowRequest>(&t.app, list);
    assert!(lists.last().unwrap().terminals.is_empty());
}

#[test]
fn a_shell_goes_on_without_the_daemon_and_without_a_view() {
    let mut t = two(2);
    let made = t.asks(create(&t.agent.clone())).unwrap();
    let view = t.opens(&made.id);
    let shell = t.studio.terminals()[0];
    t.w.restart_daemon(t.studio);
    t.w.settle();
    assert!(ended(&t.app, view).is_some());
    assert!(shell.is_running());
    assert_eq!(shell.viewers(), [""; 0]);

    t.w.advance(10_000);
    shell.prints("still here\r\n");
    let view = t.opens(&made.id);
    assert_eq!(t.screen(view), ["$ still here"]);

    t.app.press_stale(Do::Stop(view));
    t.w.settle();
    assert_eq!(shell.viewers(), [""; 0]);
    assert!(shell.is_running());
}

#[test]
fn a_close_ends_only_a_shell_at_its_prompt_with_nobody_looking() {
    let mut t = two(3);
    let made = t.asks(create(&t.agent.clone())).unwrap();
    let shell = t.studio.terminals()[0];
    let close = TerminalCloseRequest {
        agent_id: t.agent.agent.clone(),
        terminal_id: made.id.clone(),
    };
    let view = t.opens(&made.id);
    assert_eq!(
        t.asks(close.clone()).unwrap().closed(),
        TerminalClosed::Kept
    );
    t.app.press_stale(Do::Stop(view));
    t.w.settle();
    shell.runs("make");
    assert_eq!(
        t.asks(close.clone()).unwrap().closed(),
        TerminalClosed::Kept
    );
    shell.command_ends(0);
    assert_eq!(
        t.asks(close.clone()).unwrap().closed(),
        TerminalClosed::Ended
    );
    assert!(!shell.is_running());
    assert_eq!(t.asks(close).unwrap().closed(), TerminalClosed::Gone);
}

#[test]
fn a_shell_is_named_read_and_ended() {
    let mut t = two(4);
    let made = t.asks(create(&t.agent.clone())).unwrap();
    let shell = t.studio.terminals()[0];
    let to = host(t.laptop, &t.agent);
    let rename = TerminalRenameRequest {
        agent_id: t.agent.agent.clone(),
        terminal_id: made.id.clone(),
        name: "server".to_owned(),
    };
    let renamed = crate::probe::sends(&mut t.app, to, rename);
    t.w.advance(300);
    let renamed = crate::probe::answer::<TerminalRenameRequest>(&t.app, renamed);
    assert_eq!(renamed.unwrap().unwrap().name, "server");

    shell.runs("make");
    shell.prints("all built\r\n");
    shell.command_ends(2);
    let capture = TerminalCaptureRequest {
        agent_id: t.agent.agent.clone(),
        terminal_id: made.id.clone(),
        what: Some(terminal_capture_request::What::CommandRow(0)),
    };
    let captured = t.asks(capture.clone()).unwrap().attachment.unwrap();
    let Some(wire::attachment::Of::Text(text)) = captured.of else {
        panic!("a short output is text");
    };
    assert_eq!(text.name, "make-output.txt");
    assert!(text.text.ends_with("all built"), "{}", text.text);

    // Too long for the message, it is a file the agent has.
    shell.runs("yes");
    shell.prints(&"yes\r\n".repeat(4_000));
    let capture = TerminalCaptureRequest {
        what: Some(terminal_capture_request::What::CommandRow(2)),
        ..capture
    };
    let captured = t.asks(capture).unwrap().attachment.unwrap();
    assert!(matches!(captured.of, Some(wire::attachment::Of::File(_))));

    let end = TerminalRequest {
        agent_id: t.agent.agent.clone(),
        terminal_id: made.id,
    };
    assert!(t.asks(end.clone()).unwrap().ended);
    assert!(!shell.is_running());
    assert!(matches!(t.asks(end), Err(Failure::Refused(_))));
}

#[test]
fn a_device_without_the_experiment_runs_no_terminals() {
    let mut t = two(5);
    let here = t.laptop.agent("notes");
    t.w.settle();
    let to = host(t.laptop, &here);
    let refused = ask(&mut t.w, &mut t.app, to, create(&here)).unwrap_err();
    assert!(refused.unknown_there(), "{refused:?}");
}

#[test]
fn the_shells_of_a_workspace_amux_made_end_with_it() {
    let mut w = World::new(6);
    let running = [&experiments::TERMINALS, &experiments::WORKSPACES];
    let studio = w.machine_running("studio", &running);
    studio.repo("app");
    let agent = studio.start_agent(wire::CreateAgentRequest {
        name: Some("fix-login".to_owned()),
        provider: "claude".to_owned(),
        new_workspace: true,
        folder: "~/app".to_owned(),
        ..wire::CreateAgentRequest::default()
    });
    let beside = studio.agent_in("notes", "~/app");
    let shell = studio.starts_terminal(&agent);
    let other = studio.starts_terminal(&beside);
    studio.delete(&agent);
    w.settle();
    assert_eq!((shell.is_running(), other.is_running()), (false, true));
}

//! The terminal's rules with a shell made up of the bytes a test feeds in:
//! no process, no waiting, and a clock the test moves.

use std::collections::BTreeMap;

use super::*;

/// What a shell with integration writes: its prompt; a command starting; one
/// ending well.
const PROMPT: &str = "\x1b]133;A\x07$ \x1b]133;B\x07";
const STARTS: &str = "\r\n\x1b]133;C;cmdline_url=make\x07";
const ENDS: &str = "\x1b]133;D;0\x07";

const DAEMON: ConnId = ConnId(100);
const MAC: ConnId = ConnId(1);
const PHONE: ConnId = ConnId(2);

/// A terminal and what it has asked for, with the shell's end of it.
struct World {
    core: TerminalCore,
    ms: u64,
    /// What is sent to each view still connected, and to the daemon.
    views: BTreeMap<ConnId, Vec<AttachTerminalResponse>>,
    daemon: Vec<terminal_control_event::Of>,
    closed: Vec<ConnId>,
    /// What was typed into the shell and how it was sized, in order.
    typed: Vec<Out>,
    /// Whether the shell has the pseudo-terminal, as the system would say.
    foreground: Option<bool>,
    /// Leaves the question of who has it unanswered.
    hold_answer: bool,
    hung_up: u32,
    killed: u32,
    ended: Option<ExitCode>,
}

impl World {
    fn new() -> World {
        let now = Now { ms: 0, unix_ms: 0 };
        let spec = TerminalSpec {
            id: b"t".to_vec(),
            root: "/code".into(),
            shell: "/bin/sh".into(),
            size: size(80, 24),
            scrollback_lines: 0,
        };
        World {
            core: TerminalCore::new(now, b"t".to_vec(), spec, Timing::default()).unwrap(),
            ms: 0,
            views: BTreeMap::new(),
            daemon: Vec::new(),
            closed: Vec::new(),
            typed: Vec::new(),
            foreground: Some(true),
            hold_answer: false,
            hung_up: 0,
            killed: 0,
            ended: None,
        }
    }

    /// One whose shell marks its commands, has run one, and waits at its
    /// prompt.
    fn at_prompt() -> World {
        let mut world = World::new();
        world.prints(&format!("{PROMPT}{STARTS}{ENDS}{PROMPT}"));
        world
    }

    fn step(&mut self, input: In) {
        let mut next = Some(input);
        while let Some(input) = next.take() {
            let now = Now {
                ms: self.ms,
                unix_ms: 1_000_000 + self.ms,
            };
            let mut out = Vec::new();
            self.core.step(now, input, &mut out);
            for out in out {
                match out {
                    Out::ToView(id, message) => self.views.entry(id).or_default().push(message),
                    Out::ToDaemon(_, event) => self.daemon.extend(event.of),
                    Out::Close(id) => self.closed.push(id),
                    Out::WritePty(_) | Out::Resize { .. } => self.typed.push(out),
                    Out::AskForeground if self.hold_answer => {}
                    Out::AskForeground => next = Some(In::Foreground(self.foreground)),
                    Out::HangUp => self.hung_up += 1,
                    Out::Kill => self.killed += 1,
                    Out::Ended(code) => self.ended = Some(code),
                }
            }
        }
    }

    /// Lets `ms` pass, waking the terminal when it asked to be.
    fn wait(&mut self, ms: u64) {
        let until = self.ms + ms;
        while self.ended.is_none()
            && let Some(at) = self.core.wake_at()
            && at <= until
        {
            self.ms = self.ms.max(at);
            self.step(In::Due);
        }
        self.ms = until;
    }

    fn prints(&mut self, text: &str) {
        self.step(In::Bytes(text.into()));
    }

    fn opens(&mut self, id: ConnId, device: &str, cols: u32, rows: u32) {
        self.views.insert(id, Vec::new());
        self.step(In::ViewOpened(
            id,
            TerminalOpen {
                size: size(cols, rows),
                device: device.into(),
                ..Default::default()
            },
        ));
    }

    fn says(&mut self, id: ConnId, of: attach_terminal_request::Of) {
        self.step(In::FromView(id, AttachTerminalRequest { of: Some(of) }));
    }

    fn types(&mut self, id: ConnId, text: &str) {
        self.says(
            id,
            attach_terminal_request::Of::Input(TerminalInput {
                of: Some(terminal_input::Of::Text(text.into())),
            }),
        );
    }

    /// Asks from the daemon, under `id`, for the terminal to close.
    fn asks_to_close(&mut self, id: u64) {
        self.step(In::FromDaemon(
            DAEMON,
            TerminalControlRequest {
                id,
                of: Some(terminal_control_request::Of::Close(
                    wire::TerminalControlClose {},
                )),
            },
        ));
    }

    /// What the close asked for under `id` did, if it has been answered.
    fn closed_as(&self, id: u64) -> Option<TerminalClosed> {
        self.daemon.iter().find_map(|event| match event {
            terminal_control_event::Of::Answer(answer) if answer.id == id => Some(answer.closed()),
            _ => None,
        })
    }

    fn frames(&self, id: ConnId) -> Vec<&TerminalFrame> {
        self.views[&id]
            .iter()
            .filter_map(|message| match &message.of {
                Some(attach_terminal_response::Of::Frame(frame)) => Some(frame),
                _ => None,
            })
            .collect()
    }

    fn acks(&mut self, id: ConnId) {
        let number = self.frames(id).last().expect("a frame").number;
        self.says(id, attach_terminal_request::Of::Ack(number));
    }

    /// Lets `ms` pass with `id` acking every frame.
    fn watches(&mut self, id: ConnId, ms: u64) {
        for _ in 0..ms {
            self.wait(1);
            if !self.frames(id).is_empty() {
                self.acks(id);
            }
        }
    }
}

fn size(cols: u32, rows: u32) -> Option<TerminalSize> {
    Some(TerminalSize { cols, rows })
}

fn text_of(frame: &TerminalFrame) -> Vec<String> {
    frame.rows.iter().map(grid::row_text).collect()
}

const CLOSE: attach_terminal_request::Of =
    attach_terminal_request::Of::Close(wire::TerminalClose {});

// ---- closing ---------------------------------------------------------------

#[test]
fn the_last_view_closed_ends_a_shell_at_its_prompt() {
    let mut world = World::at_prompt();
    world.opens(MAC, "Mac", 80, 24);
    world.says(MAC, CLOSE);
    assert_eq!(world.hung_up, 1);
    // It stays to hear the exit.
    assert_eq!(world.closed, []);
    world.step(In::Exited(None));
    world.step(In::OutputEnded);
    world.wait(0);
    assert_eq!(
        world.views[&MAC].last().unwrap().of,
        Some(attach_terminal_response::Of::Exited(TerminalExited {
            exit_code: None
        }))
    );
    assert_eq!((world.closed, world.ended), (vec![MAC], Some(None)));
}

#[test]
fn the_last_view_closed_spares_a_busy_shell() {
    let mut world = World::at_prompt();
    world.opens(MAC, "Mac", 80, 24);
    world.prints(STARTS);
    world.says(MAC, CLOSE);
    assert_eq!((world.hung_up, world.closed.as_slice()), (0, &[MAC][..]));
    // Said twice, the second is no view's: the shell lives on at its prompt.
    world.prints(&format!("{ENDS}{PROMPT}"));
    world.says(MAC, CLOSE);
    assert_eq!(world.hung_up, 0);
}

#[test]
fn a_view_closed_beside_another_ends_nothing() {
    let mut world = World::at_prompt();
    world.opens(MAC, "Mac", 80, 24);
    world.opens(PHONE, "iPhone", 40, 30);
    world.says(PHONE, CLOSE);
    assert_eq!((world.hung_up, world.closed.as_slice()), (0, &[PHONE][..]));
    world.says(MAC, CLOSE);
    assert_eq!(world.hung_up, 1);
}

/// A lost network and a hidden tab look the same here, and end nothing.
#[test]
fn a_view_that_only_goes_away_ends_nothing() {
    let mut world = World::at_prompt();
    world.opens(MAC, "Mac", 80, 24);
    world.step(In::ViewGone(MAC));
    world.wait(60_000);
    assert_eq!(world.hung_up, 0);
}

#[test]
fn a_terminal_nobody_views_is_closed_at_its_prompt() {
    let mut world = World::at_prompt();
    world.step(In::DaemonOpened(DAEMON));
    world.asks_to_close(7);
    assert_eq!(world.closed_as(7), Some(TerminalClosed::Ended));
    assert_eq!(world.hung_up, 1);
    // Asked again as it ends, and once its shell has gone.
    world.asks_to_close(8);
    assert_eq!(world.closed_as(8), Some(TerminalClosed::Gone));
    world.step(In::Exited(Some(0)));
    world.asks_to_close(9);
    assert_eq!(world.closed_as(9), Some(TerminalClosed::Gone));
    assert_eq!(world.hung_up, 1);
}

/// Another device opens the terminal while the close is on its way.
#[test]
fn a_close_that_crosses_a_view_opening_keeps_the_shell() {
    let mut world = World::at_prompt();
    world.step(In::DaemonOpened(DAEMON));
    world.opens(PHONE, "iPhone", 40, 30);
    world.asks_to_close(7);
    assert_eq!(world.closed_as(7), Some(TerminalClosed::Kept));
    assert_eq!(world.hung_up, 0);
    world.types(PHONE, "ls\r");
    assert_eq!(world.typed.last(), Some(&Out::WritePty(b"ls\r".to_vec())));
}

#[test]
fn a_close_that_crosses_a_command_starting_keeps_the_shell() {
    let mut world = World::at_prompt();
    world.step(In::DaemonOpened(DAEMON));
    world.prints(STARTS);
    world.asks_to_close(7);
    assert_eq!(world.closed_as(7), Some(TerminalClosed::Kept));
    assert_eq!(world.hung_up, 0);
}

/// Without marks the system has to be asked whether a command runs. Whatever
/// comes before its answer counts.
#[test]
fn a_shell_without_marks_is_closed_by_what_holds_when_the_answer_comes() {
    let unmarked = || {
        let mut world = World::new();
        world.prints("$ ");
        world.step(In::DaemonOpened(DAEMON));
        world.wait(0);
        world.hold_answer = true;
        world.asks_to_close(7);
        assert_eq!(world.closed_as(7), None);
        world
    };

    let mut idle = unmarked();
    idle.step(In::Foreground(Some(true)));
    assert_eq!(idle.closed_as(7), Some(TerminalClosed::Ended));
    assert_eq!(idle.hung_up, 1);

    let mut viewed = unmarked();
    viewed.opens(PHONE, "iPhone", 40, 30);
    viewed.step(In::Foreground(Some(true)));
    assert_eq!(viewed.closed_as(7), Some(TerminalClosed::Kept));
    assert_eq!(viewed.hung_up, 0);

    let mut busy = unmarked();
    busy.step(In::Foreground(Some(false)));
    assert_eq!(busy.closed_as(7), Some(TerminalClosed::Kept));
    assert_eq!(busy.hung_up, 0);

    // Windows cannot say, and a shell that never marked its prompt is then
    // never known to be at it.
    let mut unknown = unmarked();
    unknown.step(In::Foreground(None));
    assert_eq!(unknown.closed_as(7), Some(TerminalClosed::Kept));
    assert_eq!(unknown.hung_up, 0);
}

#[test]
fn a_shell_that_outlives_its_hang_up_is_killed() {
    let mut world = World::at_prompt();
    world.step(In::DaemonOpened(DAEMON));
    world.asks_to_close(7);
    world.wait(2_999);
    assert_eq!(world.killed, 0);
    world.wait(1);
    assert_eq!(world.killed, 1);
    world.step(In::Exited(None));
    world.wait(60_000);
    assert_eq!((world.killed, world.ended), (1, Some(None)));
}

// ---- views -----------------------------------------------------------------

#[test]
fn the_top_view_has_the_size() {
    let mut world = World::at_prompt();
    world.opens(MAC, "Mac", 80, 24);
    world.watches(MAC, 100);
    world.opens(PHONE, "iPhone", 40, 30);
    world.watches(MAC, 100);
    let phone = Out::Resize { cols: 40, rows: 30 };
    assert_eq!(world.typed, std::slice::from_ref(&phone));
    let frame = world.frames(MAC).last().copied().cloned().unwrap();
    assert_eq!(frame.size, size(40, 30));
    assert_eq!(
        frame.view,
        Some(TerminalViewState {
            sized_here: false,
            sized_for: "iPhone".into(),
            views: 2,
        })
    );
    // Typed in, the Mac has it back, and the program hears its size before
    // the keys typed at it.
    world.types(MAC, "x");
    assert_eq!(
        world.typed,
        [
            phone,
            Out::Resize { cols: 80, rows: 24 },
            Out::WritePty(b"x".to_vec())
        ]
    );
    // A lower view that resizes changes nothing until it is on top.
    world.says(
        PHONE,
        attach_terminal_request::Of::Resize(size(30, 20).unwrap()),
    );
    world.wait(1_000);
    assert_eq!(world.core.size(), (80, 24));
    world.step(In::ViewGone(MAC));
    world.wait(1_000);
    assert_eq!(world.core.size(), (30, 20));
}

#[test]
fn a_view_resized_as_it_is_dragged_resizes_the_program_once() {
    let mut world = World::at_prompt();
    world.opens(MAC, "Mac", 80, 24);
    for cols in 81..=90 {
        world.says(
            MAC,
            attach_terminal_request::Of::Resize(size(cols, 24).unwrap()),
        );
        world.wait(10);
    }
    world.wait(1_000);
    assert_eq!(world.typed, [Out::Resize { cols: 90, rows: 24 }]);
}

#[test]
fn a_view_has_one_frame_unacked_and_misses_nothing() {
    let mut world = World::at_prompt();
    world.opens(MAC, "Mac", 80, 24);
    world.wait(100);
    for n in 0..50 {
        world.prints(&format!("line {n}\r\n"));
        world.wait(100);
    }
    assert_eq!(world.frames(MAC).len(), 1);
    // An ack of some other frame is none.
    world.says(MAC, attach_terminal_request::Of::Ack(99));
    world.wait(100);
    assert_eq!(world.frames(MAC).len(), 1);
    world.acks(MAC);
    world.wait(100);
    let frames = world.frames(MAC);
    assert_eq!(frames.len(), 2);
    assert!(!frames[1].full);
    assert!(text_of(frames[1]).contains(&"line 49".to_owned()));
}

/// A burst read in several pieces is drawn once, and the next no sooner than
/// a frame later.
#[test]
fn a_burst_is_one_frame() {
    let mut world = World::at_prompt();
    world.opens(MAC, "Mac", 80, 24);
    world.prints("one\r\n");
    world.prints("two\r\n");
    world.wait(0);
    assert_eq!(world.frames(MAC).len(), 1);
    world.acks(MAC);
    world.prints("three\r\n");
    world.wait(15);
    assert_eq!(world.frames(MAC).len(), 1);
    world.wait(1);
    assert_eq!(world.frames(MAC).len(), 2);
}

#[test]
fn a_view_that_comes_back_has_the_screen_and_its_scrollback() {
    let mut world = World::at_prompt();
    world.opens(MAC, "Mac", 80, 24);
    world.step(In::ViewGone(MAC));
    for n in 0..100 {
        world.prints(&format!("line {n}\r\n"));
    }
    world.opens(MAC, "Mac", 80, 24);
    world.wait(0);
    let frame = world.frames(MAC)[0].clone();
    assert!(frame.full);
    assert!(text_of(&frame).contains(&"line 99".to_owned()));
    let first = frame.scrollback - 3;
    world.says(
        MAC,
        attach_terminal_request::Of::Fetch(TerminalFetchRows {
            generation: frame.generation,
            first,
            count: 3,
        }),
    );
    let Some(attach_terminal_response::Of::Rows(rows)) = &world.views[&MAC].last().unwrap().of
    else {
        panic!("no rows came");
    };
    assert_eq!(rows.generation, frame.generation);
    let lines: Vec<String> = rows.rows.iter().map(grid::row_text).collect();
    // Above the screen's first line, whose number its text ends with.
    let top: u32 = text_of(&frame)[0]["line ".len()..].parse().unwrap();
    let above: Vec<String> = (top - 3..top).map(|n| format!("line {n}")).collect();
    assert_eq!(lines, above);
}

/// A program that draws in one piece is shown in one, and one that died
/// before it finished holds nothing back for good.
#[test]
fn a_program_holds_frames_back_for_a_while() {
    let mut world = World::at_prompt();
    world.opens(MAC, "Mac", 80, 24);
    world.prints("\x1b[?2026hhalf");
    world.wait(999);
    assert_eq!(world.frames(MAC).len(), 0);
    world.prints(" a screen\x1b[?2026l");
    world.wait(0);
    assert_eq!(world.frames(MAC).len(), 1);
    world.acks(MAC);
    world.prints("\x1b[?2026hhalf");
    world.wait(999);
    assert_eq!(world.frames(MAC).len(), 1);
    world.wait(1);
    assert_eq!(world.frames(MAC).len(), 2);
}

// ---- the daemon and the shell ----------------------------------------------

#[test]
fn a_shell_without_marks_is_asked_after_and_drawn_by_the_answer() {
    let state = |world: &World| {
        let frame = world.frames(MAC).last().copied().cloned().unwrap();
        frame.summary.unwrap().state()
    };
    let mut world = World::new();
    world.opens(MAC, "Mac", 80, 24);
    world.prints("$ ");
    world.watches(MAC, 10);
    assert_eq!(state(&world), TerminalState::Prompt);
    // Nothing on the screen says a command started: the next look does.
    world.foreground = Some(false);
    world.watches(MAC, 1_000);
    assert_eq!(state(&world), TerminalState::Running);
    // An answer that does not come is waited for, not asked for again.
    world.hold_answer = true;
    world.wait(1_000);
    assert_eq!(world.core.wake_at(), None);
}

#[test]
fn the_exit_waits_for_the_last_output() {
    let mut world = World::at_prompt();
    world.step(In::DaemonOpened(DAEMON));
    world.opens(MAC, "Mac", 80, 24);
    world.wait(100);
    world.step(In::Exited(Some(3)));
    world.prints("goodbye\r\n");
    world.wait(299);
    assert_eq!(world.ended, None);
    // What a command left running still holds the pseudo-terminal open: the
    // exit waits no longer.
    world.wait(1);
    assert_eq!(world.ended, Some(Some(3)));
    // The frame comes though the one before was never acked.
    let last = world.frames(MAC).last().copied().cloned().unwrap();
    assert!(text_of(&last).contains(&"$ goodbye".to_owned()));
    assert_eq!(last.summary.unwrap().state(), TerminalState::Exited);
    assert_eq!(
        world.daemon.last(),
        Some(&terminal_control_event::Of::Exited(TerminalExited {
            exit_code: Some(3)
        }))
    );
    assert_eq!(world.closed, [MAC, DAEMON]);
}

#[test]
fn a_new_daemon_takes_over_and_hears_where_it_stands() {
    let mut world = World::at_prompt();
    world.step(In::DaemonOpened(DAEMON));
    world.wait(1_000);
    assert_eq!(world.daemon.len(), 1);
    let next = ConnId(101);
    world.step(In::DaemonOpened(next));
    assert_eq!(world.closed, [DAEMON]);
    // The old connection's end, heard late, is not the new one's.
    world.step(In::DaemonGone(DAEMON));
    world.wait(1_000);
    assert_eq!(world.daemon.len(), 2);
    assert_eq!(world.daemon[0], world.daemon[1]);
}

/// A command's times are the wall clock's, its length included.
#[test]
fn a_command_is_timed() {
    let mut world = World::at_prompt();
    world.step(In::DaemonOpened(DAEMON));
    world.prints(STARTS);
    world.wait(2_000);
    let Some(terminal_control_event::Of::Summary(running)) = world.daemon.last() else {
        panic!("no summary came");
    };
    assert_eq!(running.state(), TerminalState::Running);
    assert_eq!(running.command, "make");
    assert_eq!(running.running_since_ms, 1_000_000);
    world.prints(&format!("{ENDS}{PROMPT}"));
    world.opens(MAC, "Mac", 80, 24);
    world.wait(0);
    let frame = world.frames(MAC)[0];
    let marks: Vec<_> = frame.rows.iter().filter_map(|r| r.mark.clone()).collect();
    assert_eq!(marks.last().unwrap().duration_ms, Some(2_000));
}

// ---- words -----------------------------------------------------------------

#[test]
fn reads_file_urls_from_the_shell() {
    assert_eq!(
        path_of_file_url("file://mac/Users/me/my%20dir").as_deref(),
        Some("/Users/me/my dir")
    );
    assert_eq!(
        path_of_file_url("file://PC/C:/Users/me").as_deref(),
        Some("C:\\Users\\me")
    );
    assert_eq!(path_of_file_url("file:///tmp").as_deref(), Some("/tmp"));
    assert_eq!(path_of_file_url("http://x/y"), None);
}

#[test]
fn writes_durations_for_people() {
    assert_eq!(duration(850), "850ms");
    assert_eq!(duration(12_400), "12s");
    assert_eq!(duration(192_000), "3m12s");
    assert_eq!(duration(3_840_000), "1h04m");
}

#[test]
fn names_folders() {
    assert_eq!(folder_name("/Users/me/src/amux/").as_deref(), Some("amux"));
    assert_eq!(folder_name("C:\\src\\amux").as_deref(), Some("amux"));
    assert_eq!(folder_name("/"), None);
}

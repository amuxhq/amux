//! The grid model against a real terminal process: frames from its host
//! applied one by one must give the screen a fresh view is sent whole, and
//! the arrows a tap sends must land the shell's cursor where it was
//! tapped.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use agent_dir::local_socket::{self, LocalStream};
use agent_dir::{read_message, write_message};
use tempfile::TempDir;
use tokio::io::{ReadHalf, WriteHalf};
use tokio::task::JoinHandle;
use wire::experimental::{
    TerminalAppearance, TerminalClientMessage, TerminalConnect, TerminalHostMessage, TerminalInput,
    TerminalKey, TerminalKeyCode, TerminalOpen, TerminalSize, TerminalSpec, TerminalStyle,
    terminal_client_message, terminal_connect, terminal_host_message, terminal_input,
};

use crate::terminal::grid::{CellKind, Row, Screen};

const PATIENCE: Duration = Duration::from_secs(20);
const QUIET: Duration = Duration::from_millis(250);

struct Live {
    dir: TempDir,
    _home: TempDir,
    task: JoinHandle<io::Result<terminal::pty::ExitCode>>,
}

impl Drop for Live {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Live {
    async fn start(shell: &str, cols: u32, rows: u32) -> Live {
        let dir = tempfile::Builder::new()
            .prefix("t")
            .tempdir()
            .expect("a folder");
        let home = tempfile::tempdir().expect("a home");
        let home_path = home.path().canonicalize().expect("the home's path");
        let spec = TerminalSpec {
            root: home_path.display().to_string(),
            shell: shell.into(),
            size: Some(TerminalSize { cols, rows }),
            scrollback_lines: 0,
        };
        agent_dir::terminal::write_spec(dir.path(), &spec).expect("the spec");
        let home_text = home_path.display().to_string();
        let options = terminal::Options {
            timing: terminal::Timing {
                frame: Duration::from_millis(5),
                resize: Duration::from_millis(20),
                summary: Duration::from_millis(20),
                poll: Duration::from_millis(100),
                ..terminal::Timing::default()
            },
            env: vec![
                ("HOME".into(), home_text.clone()),
                ("AMUX_ZSH_ZDOTDIR".into(), home_text),
                ("LANG".into(), "en_US.UTF-8".into()),
                ("PS1".into(), "$ ".into()),
            ],
        };
        let task = tokio::spawn(terminal::serve(dir.path().to_path_buf(), options));
        Live {
            dir,
            _home: home,
            task,
        }
    }

    fn sock(&self) -> PathBuf {
        self.dir.path().join(agent_dir::terminal::SOCK)
    }

    async fn view(&self, cols: u32, rows: u32) -> LiveView {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        let mut stream = loop {
            match local_socket::connect(&self.sock()).await {
                Ok(stream) => break stream,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                    ) && tokio::time::Instant::now() < deadline =>
                {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(error) => panic!("the terminal's socket: {error}"),
            }
        };
        let open = TerminalOpen {
            size: Some(TerminalSize { cols, rows }),
            appearance: TerminalAppearance::Dark as i32,
            device: "test".into(),
            ..Default::default()
        };
        write_message(
            &mut stream,
            &TerminalConnect {
                of: Some(terminal_connect::Of::View(open)),
            },
        )
        .await
        .expect("opening a view");
        let (read, write) = tokio::io::split(stream);
        LiveView {
            read,
            write,
            screen: Screen::default(),
            frames: 0,
        }
    }
}

struct LiveView {
    read: ReadHalf<LocalStream>,
    write: WriteHalf<LocalStream>,
    screen: Screen,
    frames: u64,
}

impl LiveView {
    async fn send(&mut self, of: terminal_client_message::Of) {
        write_message(&mut self.write, &TerminalClientMessage { of: Some(of) })
            .await
            .expect("writing to the terminal");
    }

    async fn input(&mut self, of: terminal_input::Of) {
        self.send(terminal_client_message::Of::Input(TerminalInput {
            of: Some(of),
        }))
        .await;
    }

    async fn run(&mut self, line: &str) {
        self.input(terminal_input::Of::Text(format!("{line}\r")))
            .await;
    }

    /// Runs `line`, and waits for the prompt after it. The command ends by
    /// printing `done` and `number`, which its own echo does not spell: a
    /// screen gone quiet may be one still running.
    async fn run_to_its_end(&mut self, line: &str, number: usize) {
        self.run(&format!("{line}; printf 'd%s\\n' one{number}"))
            .await;
        self.until(&format!("the end of {line}"), |screen| {
            let row = |y: u32| {
                screen
                    .lines
                    .get(y as usize)
                    .map(|row| row.text(0, usize::MAX).trim_end().to_owned())
            };
            screen.cursor.as_ref().is_some_and(|cursor| {
                cursor.y > 0
                    && row(cursor.y - 1) == Some(format!("done{number}"))
                    && row(cursor.y) == Some("$".to_owned())
            })
        })
        .await;
    }

    /// Takes in one message within `within`; false when none came.
    async fn step(&mut self, within: Duration) -> bool {
        let message = match tokio::time::timeout(
            within,
            read_message::<_, TerminalHostMessage>(&mut self.read),
        )
        .await
        {
            Ok(Ok(Some(message))) => message,
            _ => return false,
        };
        if let Some(terminal_host_message::Of::Frame(frame)) = message.of {
            let number = frame.number;
            self.screen.apply(frame);
            self.frames += 1;
            self.send(terminal_client_message::Of::Ack(number)).await;
        }
        true
    }

    /// Takes in frames until none comes for a while.
    async fn settle(&mut self) {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while self.step(QUIET).await {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the terminal never settled"
            );
        }
    }

    async fn until(&mut self, what: &str, done: impl Fn(&Screen) -> bool) {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while !(self.screen.framed && done(&self.screen)) {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                panic!("waited for {what}; the screen:\n{}", text(&self.screen));
            }
            self.step(left.min(QUIET)).await;
        }
    }
}

fn text(screen: &Screen) -> String {
    screen
        .lines
        .iter()
        .map(|row| row.text(0, usize::MAX).trim_end().to_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A row as it draws: each cell's text, kind and style (by what it is, not
/// its id), with plain blanks at the end left out.
fn drawn(
    screen: &Screen,
    row: &Row,
) -> (Vec<(String, CellKind, TerminalStyle)>, bool, Option<String>) {
    let mut cells: Vec<(String, CellKind, TerminalStyle)> = row
        .cells
        .iter()
        .map(|cell| {
            let style = TerminalStyle {
                id: 0,
                ..screen.style(cell.style)
            };
            (cell.text.clone(), cell.kind, style)
        })
        .collect();
    while cells.last().is_some_and(|(text, kind, style)| {
        text == " " && *kind == CellKind::Char && *style == TerminalStyle::default()
    }) {
        cells.pop();
    }
    (
        cells,
        row.wrapped,
        row.mark.as_ref().map(|mark| format!("{mark:?}")),
    )
}

/// The screen `view` built from its frames is the one a view opened now is
/// sent whole.
async fn same_as_fresh(live: &Live, view: &mut LiveView, step: &str) {
    view.settle().await;
    let mut fresh = live.view(view.screen.cols, view.screen.rows).await;
    fresh.until("the fresh view's first frame", |_| true).await;
    let (built, whole) = (&view.screen, &fresh.screen);
    assert_eq!(
        (built.cols, built.rows),
        (whole.cols, whole.rows),
        "{step}: size"
    );
    for y in 0..built.rows as usize {
        assert_eq!(
            drawn(built, &built.lines[y]),
            drawn(whole, &whole.lines[y]),
            "{step}: row {y} differs\nbuilt:\n{}\nwhole:\n{}",
            text(built),
            text(whole)
        );
    }
    assert_eq!(built.cursor, whole.cursor, "{step}: cursor");
    assert_eq!(built.scrollback, whole.scrollback, "{step}: scrollback");
    assert_eq!(built.modes, whole.modes, "{step}: modes");
    drop(fresh);
    // The fresh view leaving changes how the first stands, and nothing it
    // draws.
    view.settle().await;
}

/// Frames applied one after another give exactly the screen the host
/// holds, through colours, wide and combined characters, wrapping and a
/// wide character pushed past the edge, scrolling, overwriting, clearing,
/// a full-screen program, a resize and more styles than the host keeps
/// for a view.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn frames_build_the_hosts_screen() {
    let live = Live::start("/bin/sh", 40, 12).await;
    let mut view = live.view(40, 12).await;
    view.until("the prompt", |screen| text(screen).contains('$'))
        .await;
    // The system's own startup files may set a longer one.
    view.run_to_its_end("PS1='$ '", 0).await;
    let steps: &[(&str, &str)] = &[
        (
            "colours and wide characters",
            r"printf '\033[31mred\033[0m \033[1;32mbold\033[0m 日本語 e\314\201 \033[4;38;5;208mo\033[48;2;10;20;30mrgb\033[0m\n'",
        ),
        ("scrolling", "seq 1 30"),
        ("a long line wrapped", "printf '%0100d\\n' 0"),
        (
            "a wide character past the edge",
            r"printf 'abcdefghijklmnopqrstuvwxyzabcdefghijklm日本\n'",
        ),
        ("overwriting", r"printf 'abcdef\rXY\n'"),
        ("box drawing", r"printf '┌──┐\n│ok│\n└──┘\n'"),
        ("clearing", "clear"),
        (
            "many styles",
            r#"i=0; while [ $i -lt 300 ]; do printf "\033[38;5;$((i % 256))m\033[48;5;$((i / 2))mx"; i=$((i+1)); done; printf '\033[0m\n'"#,
        ),
    ];
    for (number, (step, line)) in (1..).zip(steps) {
        view.run_to_its_end(line, number).await;
        same_as_fresh(&live, &mut view, step).await;
    }
    // A full-screen program, which stays until it is given a line, and the
    // screen it leaves.
    let full = r"printf '\033[?1049h\033[2J\033[H\033[7mfull screen\033[0m\033[5;5Hbox'; read line; printf '\033[?1049l'";
    view.run(full).await;
    view.until("the full-screen program", |screen| {
        text(screen).starts_with("full screen\n\n\n\n    box")
    })
    .await;
    same_as_fresh(&live, &mut view, "a full-screen program").await;
    view.run("").await;
    view.until("its end", |screen| !text(screen).starts_with("full screen"))
        .await;
    same_as_fresh(&live, &mut view, "back from a full-screen program").await;
    // A resize reflows: the view is sent its new screen whole.
    view.send(terminal_client_message::Of::Resize(TerminalSize {
        cols: 25,
        rows: 8,
    }))
    .await;
    view.until("the resize", |screen| screen.cols == 25).await;
    same_as_fresh(&live, &mut view, "resized").await;
    view.run_to_its_end("seq 1 12", steps.len() + 1).await;
    same_as_fresh(&live, &mut view, "after the resize").await;
    assert!(view.frames > 10, "only {} frames", view.frames);
}

/// The arrows a tap sends move zsh's cursor onto the character tapped:
/// over wide characters, onto a wide character's second cell, across the
/// wrap into the input's next row, and past the end to its end. A tap on
/// the prompt moves nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tap_moves_the_cursor_to_the_character_tapped() {
    if !std::path::Path::new("/bin/zsh").exists() {
        eprintln!("no zsh here");
        return;
    }
    let live = Live::start("/bin/zsh", 20, 8).await;
    let mut view = live.view(20, 8).await;
    view.until("zsh's integration", |screen| screen.input_start.is_some())
        .await;
    view.run("PS1='> '; clear").await;
    view.until("the short prompt", |screen| {
        screen
            .input_start
            .as_ref()
            .is_some_and(|start| start.x == 2 && start.y == 0)
    })
    .await;
    // "> " then "echo " fills columns 0–6; twelve letters 7–18; 日 does
    // not fit in column 19, so it starts the next row.
    let input = "echo abcdefghijkl日本 xy";
    view.input(terminal_input::Of::Text(input.into())).await;
    view.until("the input", |screen| text(screen).contains("xy"))
        .await;
    view.settle().await;
    let cursor = |screen: &Screen| {
        let cursor = screen.cursor.expect("a cursor");
        (cursor.y, cursor.x)
    };
    let end = cursor(&view.screen);
    assert_eq!(end.0, 1, "the input wraps:\n{}", text(&view.screen));

    // (tap, where the cursor lands)
    let row_two = |x| (1, x);
    let taps = [
        ((0, 9), (0, 9)),         // the `c`
        (row_two(3), row_two(2)), // 本's second cell: onto 本
        ((0, 7), (0, 7)),         // the `a`
        (row_two(0), row_two(0)), // 日, past the edge
        ((0, 19), row_two(0)),    // the spacer before 日: the next character
        (row_two(15), end),       // past the end: the end
        ((0, 4), (0, 4)),         // inside `echo`
    ];
    for (tap, lands) in taps {
        let arrows = view
            .screen
            .arrows_to(tap.0, tap.1)
            .unwrap_or_else(|| panic!("a tap at {tap:?} moves nothing:\n{}", text(&view.screen)));
        let code = if arrows < 0 {
            TerminalKeyCode::Left
        } else {
            TerminalKeyCode::Right
        };
        for _ in 0..arrows.unsigned_abs() {
            view.input(terminal_input::Of::Key(TerminalKey {
                code: code as i32,
                text: String::new(),
                mods: 0,
            }))
            .await;
        }
        view.settle().await;
        assert_eq!(
            cursor(&view.screen),
            lands,
            "a tap at {tap:?} sent {arrows} arrows:\n{}",
            text(&view.screen)
        );
    }
    // The cursor is on the third of the command's 22 characters.
    assert_eq!(view.screen.cursor_room(), Some((2, 20)));
    assert_eq!(view.screen.arrows_to(0, 0), None, "a tap on the prompt");
    assert_eq!(view.screen.arrows_to(5, 0), None, "a tap below the input");
}

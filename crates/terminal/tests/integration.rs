//! The terminal process with real shells: what it reports of their prompts
//! and commands, how it paces and sizes its views, and how it ends.
//!
//! Each test runs the terminal in this process on a folder of its own, with
//! a home of its own, so the person's startup files stay out of it, and
//! talks to it over its socket as the daemon and the apps do.

mod support;

use std::time::Duration;

use support::{Shell, Term};
use wire::{
    CaptureTerminalRequest, TerminalAppearance, TerminalKey, TerminalKeyCode, TerminalSize,
    TerminalState, attach_terminal_request, capture_terminal_request, terminal_color,
    terminal_control_request, terminal_input,
};

const CTRL: u32 = 2;

fn started(v: &support::View) -> bool {
    v.summary().state == TerminalState::Running as i32
        && v.lines().iter().any(|l| l.trim() == "started")
}

fn ctrl(c: char) -> terminal_input::Of {
    terminal_input::Of::Key(TerminalKey {
        code: TerminalKeyCode::Character as i32,
        text: c.to_string(),
        mods: CTRL,
    })
}

/// Marks from each integrated shell: the command line, its exit status, the
/// folder, and the mark on the command's row.
#[tokio::test]
async fn shells_report_commands_and_folders() {
    for shell in Shell::integrated() {
        let says = shell.says();
        let term = Term::start(shell).await;
        let mut view = term.view("mac", 80, 24).await;
        view.until("a prompt", |v| {
            v.summary().state == TerminalState::Prompt as i32 && v.summary().integrated
        })
        .await;
        view.type_text(&format!("{}\r", says.fail_elsewhere)).await;
        // The folder comes in the prompt after the status, maybe in a
        // later read.
        view.until("it to fail, in the other folder", |v| {
            let s = v.summary();
            s.command == says.fail_elsewhere
                && s.exit_code == Some(1)
                && s.state == TerminalState::Prompt as i32
                && s.cwd.replace('\\', "/").ends_with(says.folder)
        })
        .await;
        view.until("the command's row to be marked", |v| {
            v.marks()
                .any(|m| m.command == says.fail_elsewhere && m.exit_code == Some(1))
        })
        .await;
        term.end().await;
    }
}

/// A bash set up the common way, its own hook ending in `;`, keeps its
/// prompt, its hook reads the command's status, and the marks still come.
/// Both lines of its prompt survive a resize: bash draws only the last
/// again.
#[cfg(unix)] // Unix only by nature: bash's startup files
#[tokio::test]
async fn a_persons_bash_hook_still_works() {
    if !Shell::integrated().contains(&Shell::Bash) {
        eprintln!("no bash 4.4 or later here");
        return;
    }
    let profile = "set_prompt() { PS1=\"status $?\\n> \"; }\nPROMPT_COMMAND='set_prompt; '\n";
    let term = Term::start_at(Shell::Bash, ".bash_profile", profile).await;
    let mut view = term.view("mac", 80, 24).await;
    view.until("a prompt", |v| {
        v.summary().state == TerminalState::Prompt as i32 && v.summary().integrated
    })
    .await;
    view.type_text("false\r").await;
    view.until("the hook's word of the status", |v| {
        v.summary().state == TerminalState::Prompt as i32
            && v.summary().exit_code == Some(1)
            && v.lines().iter().any(|l| l.trim() == "status 1")
    })
    .await;
    assert!(!view.text().contains("syntax error"), "{}", view.text());
    view.send(attach_terminal_request::Of::Resize(TerminalSize {
        cols: 60,
        rows: 20,
    }))
    .await;
    view.until("the new size", |v| v.size() == (60, 20)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    view.drain().await;
    assert!(
        view.lines().iter().any(|l| l.trim() == "status 1"),
        "the prompt's first line went with the resize:\n{}",
        view.text()
    );
    term.end().await;
}

/// A shell nothing gave a locale counts characters, not bytes.
#[cfg(unix)] // Unix only by nature: a locale in the environment
#[tokio::test]
async fn text_outside_ascii_is_characters() {
    if ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| value != "en_US.UTF-8"))
    {
        eprintln!("this machine chose a locale of its own");
        return;
    }
    for shell in [Shell::Zsh, Shell::Bash] {
        if !Shell::integrated().contains(&shell) {
            continue;
        }
        let term = Term::start(shell).await;
        let mut view = term.view("mac", 80, 24).await;
        view.until("a prompt", |v| {
            v.summary().state == TerminalState::Prompt as i32 && v.summary().integrated
        })
        .await;
        view.type_text("s=é日; echo ${#s} long\r").await;
        view.until("two characters", |v| {
            v.lines().iter().any(|l| l.trim() == "2 long")
        })
        .await;
        term.end().await;
    }
}

/// Output whose last line has no line break is captured whole.
#[cfg(unix)] // Unix only by nature: printf
#[tokio::test]
async fn a_last_line_without_a_break_is_captured() {
    for shell in Shell::integrated() {
        let term = Term::start(shell).await;
        let mut control = term.control().await;
        let mut view = term.view("mac", 80, 24).await;
        view.until("a prompt", |v| {
            v.summary().state == TerminalState::Prompt as i32 && v.summary().integrated
        })
        .await;
        let line = "printf 'one\\ntwo'";
        view.type_text(&format!("{line}\r")).await;
        view.until("the command's end", |v| {
            v.marks()
                .any(|m| m.command == line && m.exit_code == Some(0))
        })
        .await;
        let row = view.marked_row(|m| m.command == line).unwrap();
        let answer = control
            .request(terminal_control_request::Of::Capture(
                CaptureTerminalRequest {
                    what: Some(capture_terminal_request::What::CommandRow(row)),
                    ..Default::default()
                },
            ))
            .await;
        assert!(
            answer.text.contains("one\ntwo"),
            "{shell:?}: {:?}",
            answer.text
        );
        term.end().await;
    }
}

/// History that moves after a full-screen program was resized is still
/// noticed, so a view never draws rows from before it was cleared.
#[cfg(unix)] // Unix only by nature: printf
#[tokio::test]
async fn history_cleared_after_a_full_screen_program_is_noticed() {
    let term = Term::start(Shell::any()).await;
    let mut view = term.view("mac", 80, 24).await;
    view.until("a prompt", |v| {
        v.summary().state == TerminalState::Prompt as i32 && v.summary().integrated
    })
    .await;
    view.type_text("seq 1 100; printf '\\033[?1049h'\r").await;
    view.until("the full screen", |v| {
        v.last().modes.is_some_and(|m| m.alt_screen)
    })
    .await;
    view.send(attach_terminal_request::Of::Resize(TerminalSize {
        cols: 70,
        rows: 20,
    }))
    .await;
    view.until("the new size", |v| v.size() == (70, 20)).await;
    view.type_text("printf '\\033[?1049l'\r").await;
    view.until("the history again", |v| {
        v.last().modes.is_some_and(|m| !m.alt_screen)
            && v.last().scrollback > 50
            && v.summary().state == TerminalState::Prompt as i32
    })
    .await;
    let before = view.last().generation;
    view.type_text("printf '\\033[3J'; seq 500 600\r").await;
    view.until("the new history", |v| {
        v.lines().iter().any(|l| l.trim() == "600")
            && v.summary().state == TerminalState::Prompt as i32
    })
    .await;
    assert!(
        view.last().generation > before,
        "the history was cleared and the view not told"
    );
    term.end().await;
}

/// A shell without integration is still known to be at its prompt or
/// running something, from who holds the terminal.
#[cfg(unix)] // Unix only by nature: a terminal's foreground process group
#[tokio::test]
async fn a_plain_shell_is_watched_from_the_terminal() {
    let term = Term::start(Shell::Plain).await;
    let mut view = term.view("mac", 80, 24).await;
    view.until("a prompt", |v| {
        v.summary().state == TerminalState::Prompt as i32
    })
    .await;
    assert!(!view.summary().integrated);
    view.type_text("sleep 100\r").await;
    view.until("sleep to run", |v| {
        v.summary().state == TerminalState::Running as i32
    })
    .await;
    view.input(ctrl('c')).await;
    view.until("the prompt again", |v| {
        v.summary().state == TerminalState::Prompt as i32
    })
    .await;
    term.end().await;
}

/// Where PowerShell may run no scripts a terminal opens without a word of
/// ours, and works without marks.
#[tokio::test]
async fn a_powershell_that_runs_no_scripts_opens_clean() {
    if !Shell::NoScripts.is_here() {
        return;
    }
    let term = Term::start(Shell::NoScripts).await;
    let mut view = term.view("mac", 80, 24).await;
    view.until("a prompt", |v| v.lines().iter().any(|l| l.ends_with('>')))
        .await;
    let mut lines = view.lines().iter();
    let line = lines.find(|l| !l.trim().is_empty()).expect("the prompt");
    assert!(line.starts_with("PS "), "{line}");
    assert!(!view.summary().integrated);
    view.type_text("'a' + 'b'\r").await;
    view.until("what it printed", |v| {
        v.lines().iter().any(|l| l.trim() == "ab")
    })
    .await;
    term.end().await;
}

/// ⌃C reaches the job in the foreground, which ends, with SIGINT's status
/// where there is one.
/// The job says when it has started: a ⌃C typed between Enter and the
/// program starting goes to the shell instead, as in any terminal.
#[tokio::test]
async fn control_c_interrupts_the_job() {
    for shell in Shell::integrated() {
        let says = shell.says();
        let term = Term::start(shell).await;
        let mut view = term.view("mac", 80, 24).await;
        view.until("a prompt", |v| {
            v.summary().state == TerminalState::Prompt as i32 && v.summary().integrated
        })
        .await;
        view.type_text(&format!("{}\r", says.job)).await;
        view.until("the job to start", started).await;
        assert!(view.summary().running_since_ms > 0, "{shell:?}");
        view.input(ctrl('c')).await;
        view.until("the job to be interrupted", |v| {
            let s = v.summary();
            s.state == TerminalState::Prompt as i32 && s.command == says.job
        })
        .await;
        // PowerShell has no signals to report: a command it lost has its own status.
        if shell != Shell::Pwsh {
            assert_eq!(view.summary().exit_code, Some(130), "{shell:?}");
        }
        term.end().await;
    }
}

/// A paste of several lines goes in as one paste: a shell that brackets
/// pastes takes the lines into its editor and runs none of them.
#[cfg(unix)] // Unix only by nature: PowerShell's line editor takes no bracketed paste
#[tokio::test]
async fn a_paste_of_several_lines_runs_nothing() {
    let shell = Shell::any();
    let term = Term::start(shell).await;
    let mut view = term.view("mac", 80, 24).await;
    view.until("a prompt", |v| {
        v.summary().state == TerminalState::Prompt as i32 && v.summary().integrated
    })
    .await;
    // The shell's line editor takes pastes whole once it is reading.
    view.until("bracketed paste", |v| {
        v.last().modes.is_some_and(|m| m.bracketed_paste)
    })
    .await;
    view.input(terminal_input::Of::Paste("echo one\necho two".into()))
        .await;
    view.until("the paste in the editor", |v| v.text().contains("echo two"))
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    view.drain().await;
    assert!(
        !view.lines().iter().any(|l| l.trim() == "one"),
        "{}",
        view.text()
    );
    term.end().await;
}

/// A view that does not ack gets one frame and no more, however much the
/// program prints; acking it brings the screen up to date in one step. A
/// 3 MB flood (as fast as macOS's pseudo-terminals pass it, about 2 MB/s)
/// reaches a view as a bounded number of small frames.
#[tokio::test]
async fn a_slow_view_holds_one_frame() {
    let shell = Shell::any();
    let term = Term::start(shell).await;
    let mut view = term.view("mac", 80, 24).await;
    view.until("a prompt", |v| {
        v.summary().state == TerminalState::Prompt as i32 && v.summary().integrated
    })
    .await;
    view.auto_ack = false;
    let (frames, bytes) = (view.frames, view.bytes);
    let started = std::time::Instant::now();
    view.type_text(&format!("{}\r", shell.says().flood)).await;
    let first = view.next_frame().await.number;
    // However long the flood runs, nothing more comes unacked.
    assert!(
        view.quiet(Duration::from_millis(800)).await,
        "a second frame came unacked"
    );
    view.auto_ack = true;
    view.ack(first).await;
    view.until("the flood to end", |v| {
        v.lines().iter().any(|l| l.trim() == "done")
            && v.summary().state == TerminalState::Prompt as i32
    })
    .await;
    let (frames, bytes) = (view.frames - frames, view.bytes - bytes);
    eprintln!(
        "flood printed in {:?}; the view took {frames} frames, {bytes} bytes",
        started.elapsed()
    );
    assert!(bytes < 1_000_000, "{bytes} bytes for one flood");
    // The history keeps what scrolled away, for a view to fetch.
    let scrollback = view.last().scrollback;
    assert!(scrollback > 1000, "{scrollback}");
    let rows = view.fetch(scrollback - 30, 5).await;
    assert_eq!(rows.len(), 5);
    assert!(rows.iter().all(|r| terminal::grid::row_text(r) == "y"));
    term.end().await;
}

/// The terminal takes the size of the view on top: the last one opened,
/// raised or typed in. A view below is told whose size it shows.
#[tokio::test]
async fn the_top_view_sizes_the_terminal() {
    let shell = Shell::any();
    let term = Term::start(shell).await;
    let mut mac = term.view("Mac", 80, 24).await;
    mac.until("its size", |v| {
        v.size() == (80, 24) && v.summary().integrated
    })
    .await;
    let mut phone = term.view("iPhone", 40, 30).await;
    phone
        .until("the phone's size", |v| v.size() == (40, 30))
        .await;
    mac.until("the Mac to show the phone's size", |v| {
        let view = v.last().view.clone().unwrap_or_default();
        v.size() == (40, 30) && !view.sized_here && view.sized_for == "iPhone" && view.views == 2
    })
    .await;
    // Typing on the Mac takes the terminal back.
    mac.type_text(&format!("{}\r", shell.says().columns)).await;
    mac.until("the Mac's size", |v| {
        v.size() == (80, 24) && v.last().view.as_ref().is_some_and(|s| s.sized_here)
    })
    .await;
    mac.until("the shell to see it", |v| {
        v.lines().iter().any(|l| l.trim() == "80")
    })
    .await;
    // Raising the phone takes it again; the phone leaving gives it back.
    phone
        .send(attach_terminal_request::Of::Raise(wire::TerminalRaise {}))
        .await;
    mac.until("the phone's size again", |v| v.size() == (40, 30))
        .await;
    // Leaving the Mac's terminal for the composer beside it takes nothing.
    mac.input(terminal_input::Of::Focus(false)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    mac.drain().await;
    assert_eq!(mac.size(), (40, 30), "the phone keeps its size");
    drop(phone);
    mac.until("the Mac's size after the phone left", |v| {
        v.size() == (80, 24)
            && v.last()
                .view
                .as_ref()
                .is_some_and(|s| s.sized_here && s.views == 1)
    })
    .await;
    mac.until("the screen redrawn at the Mac's size", |v| {
        v.lines().iter().any(|l| l.trim() == "80")
    })
    .await;
    term.end().await;
}

/// A view that resizes while on top resizes the terminal; the program
/// hears of it.
#[tokio::test]
async fn resizing_the_top_view_resizes_the_program() {
    let shell = Shell::any();
    let term = Term::start(shell).await;
    let mut view = term.view("Mac", 80, 24).await;
    view.until("a prompt", |v| {
        v.summary().integrated && v.summary().state == TerminalState::Prompt as i32
    })
    .await;
    let generation = view.last().generation;
    view.send(attach_terminal_request::Of::Resize(TerminalSize {
        cols: 100,
        rows: 20,
    }))
    .await;
    view.until("the new size", |v| v.size() == (100, 20)).await;
    assert!(view.last().generation > generation);
    view.type_text(&format!("{}\r", shell.says().size)).await;
    view.until("the shell to see it", |v| {
        v.lines().iter().any(|l| l.trim() == "20 100")
    })
    .await;
    term.end().await;
}

/// What was said is there still, above or on the screen, once a window that
/// was made small is large again.
#[tokio::test]
async fn text_outlives_a_window_made_small() {
    let sizes = [(80, 3), (80, 1), (80, 24), (20, 4), (90, 30)];
    let term = Term::start(Shell::any()).await;
    let mut view = term.view("mac", 80, 24).await;
    view.until("a prompt", |v| {
        v.summary().state == TerminalState::Prompt as i32
    })
    .await;
    said_outlives(&mut view, "", &sizes).await;
    term.end().await;
}

/// A prompt that wraps in the narrower window takes fewer rows in the wider
/// one, and the shell goes up as many as it took before to draw it again: not
/// into the output above. Nor when it has a line above it, or a long command
/// is typed at it.
#[tokio::test]
async fn text_outlives_a_prompt_that_wraps() {
    const PROMPT: &str = "a-prompt-of-forty-columns-in-all-says $ ";
    const TYPED: &str = "echo and a command of some length that is not run";
    let sizes = [(60, 24), (20, 24), (12, 24), (35, 24), (20, 6), (90, 30)];
    let mut cases = tokio::task::JoinSet::new();
    for shell in Shell::integrated() {
        for above in ["", "the-line-above\\n"] {
            let (file, prompt) = match shell {
                Shell::Zsh => (".zshrc", format!("PROMPT=$'{above}{PROMPT}'")),
                Shell::Bash => (".bash_profile", format!("PS1='{above}{PROMPT}'")),
                Shell::Fish => (
                    ".config/fish/config.fish",
                    format!("function fish_prompt; printf '{above}{PROMPT}'; end"),
                ),
                // Its prompt is a function, and the console draws it again.
                _ => continue,
            };
            for typed in ["", TYPED] {
                let prompt = prompt.clone();
                cases.spawn(async move {
                    let term = Term::start_at(shell, file, &prompt).await;
                    let mut view = term.view("mac", 80, 24).await;
                    view.until("the prompt", |v| {
                        v.summary().integrated && v.lines().iter().any(|l| l == PROMPT.trim_end())
                    })
                    .await;
                    said_outlives(&mut view, typed, &sizes).await;
                    term.end().await;
                });
            }
        }
    }
    while let Some(case) = cases.join_next().await {
        case.expect("what was said, whole");
    }
}

/// Says two lines, types `typed`, gives the window each of `sizes` and says
/// another: all three are there, once each.
async fn said_outlives(view: &mut support::View, typed: &str, sizes: &[(u32, u32)]) {
    view.type_text("echo one-two; echo three-four\r").await;
    view.until("the lines", |v| v.lines().iter().any(|l| l == "three-four"))
        .await;
    view.drain().await;
    view.type_text(typed).await;
    for &(cols, rows) in sizes {
        view.drain().await;
        let size = TerminalSize { cols, rows };
        view.send(attach_terminal_request::Of::Resize(size)).await;
        view.until("the size", |v| v.size() == (cols, rows)).await;
        // The shell, or Windows' console, draws again a moment later.
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    view.drain().await;
    if !typed.is_empty() {
        view.input(ctrl('c')).await;
        view.drain().await;
    }
    view.type_text("echo five-six\r").await;
    view.until("the last line", |v| {
        v.lines().iter().any(|l| l == "five-six")
    })
    .await;
    let above = view.last().scrollback as u32;
    let above = match above {
        0 => Vec::new(),
        rows => view.fetch(0, rows).await,
    };
    let above = above.iter().map(terminal::grid::row_text);
    let all: Vec<String> = above.chain(view.lines().iter().cloned()).collect();
    let lines = ["one-two", "three-four", "five-six"];
    let said = all.iter().filter(|line| lines.contains(&line.as_str()));
    let said: Vec<&String> = said.collect();
    assert_eq!(said, lines, "{all:#?}");
}

/// Closing the last view at the prompt ends the terminal; closing it while
/// a command runs leaves the command running.
#[tokio::test]
async fn closing_ends_a_terminal_only_at_its_prompt() {
    let shell = Shell::any();
    let says = shell.says();
    let term = Term::start(shell).await;
    let mut view = term.view("Mac", 80, 24).await;
    view.until("a prompt", |v| {
        v.summary().integrated && v.summary().state == TerminalState::Prompt as i32
    })
    .await;
    view.type_text(&format!("{}\r", says.job)).await;
    view.until("the job to start", started).await;
    view.send(attach_terminal_request::Of::Close(wire::TerminalClose {}))
        .await;
    view.until_closed().await;
    assert!(
        !term.finished(),
        "closing ended a terminal that was running a job"
    );
    let mut again = term.view("Mac", 80, 24).await;
    again
        .until("the job still running", |v| {
            started(v) && v.summary().command == says.job
        })
        .await;
    again.input(ctrl('c')).await;
    again
        .until("the prompt", |v| {
            v.summary().state == TerminalState::Prompt as i32
        })
        .await;
    again
        .send(attach_terminal_request::Of::Close(wire::TerminalClose {}))
        .await;
    again.until_exited().await;
    term.wait().await;
}

/// The shell's exit ends the terminal, with its status to every view and
/// to the daemon.
#[tokio::test]
async fn the_shells_exit_ends_the_terminal() {
    let shell = Shell::any();
    let term = Term::start(shell).await;
    let mut control = term.control().await;
    let mut view = term.view("Mac", 80, 24).await;
    view.until("a prompt", |v| v.summary().integrated).await;
    view.type_text("exit 3\r").await;
    assert_eq!(view.until_exited().await, Some(3));
    assert_eq!(control.until_exited().await, Some(3));
    assert_eq!(term.wait().await, Some(3));
}

/// The daemon's connection comes and goes; the terminal stays, and tells
/// the next connection where it stands.
#[tokio::test]
async fn the_terminal_outlives_the_daemons_connection() {
    let shell = Shell::any();
    let term = Term::start(shell).await;
    let mut control = term.control().await;
    let first = control
        .until_summary(|s| s.integrated && s.state == TerminalState::Prompt as i32)
        .await;
    let mut view = term.view("Mac", 80, 24).await;
    let says = shell.says();
    view.type_text(&format!("{}\r", says.go)).await;
    drop(control);
    let gone = |cwd: &str| cwd.replace('\\', "/").ends_with(says.folder);
    view.until("the cd", |v| gone(&v.summary().cwd)).await;
    let mut control = term.control().await;
    let again = control.until_summary(|s| gone(&s.cwd)).await;
    assert_eq!(again.id, first.id);
    assert!(!term.finished());
    // Rename, then end it from the daemon.
    control
        .request(terminal_control_request::Of::Rename("build".into()))
        .await;
    control
        .until_summary(|s| s.name == "build" && s.named)
        .await;
    let answer = control
        .request(terminal_control_request::Of::End(
            wire::TerminalControlEnd {},
        ))
        .await;
    assert!(answer.ended);
    term.wait().await;
}

/// A capture of one command: its line, folder and status, then its output,
/// and the last rows of it styled for a card.
#[tokio::test]
async fn a_command_is_captured_with_its_output() {
    let shell = Shell::any();
    let term = Term::start(shell).await;
    let mut control = term.control().await;
    let mut view = term.view("Mac", 80, 24).await;
    view.until("a prompt", |v| {
        v.summary().integrated && v.summary().state == TerminalState::Prompt as i32
    })
    .await;
    let says = shell.says();
    view.type_text(&format!("{}\r", says.colours)).await;
    view.until("it to end", |v| v.summary().exit_code == Some(1))
        .await;
    let row = view
        .marked_row(|m| m.command == says.colours)
        .expect("the command's row is marked");
    let answer = control
        .request(terminal_control_request::Of::Capture(
            CaptureTerminalRequest {
                what: Some(capture_terminal_request::What::CommandRow(row)),
                ..Default::default()
            },
        ))
        .await;
    assert!(answer.error.is_empty(), "{}", answer.error);
    assert!(
        answer.text.starts_with(&format!("$ {}", says.colours)),
        "{}",
        answer.text
    );
    assert!(answer.text.contains("exit 1"), "{}", answer.text);
    assert!(answer.text.ends_with("alpha\nbeta"), "{:?}", answer.text);
    let card = answer.capture.expect("a card");
    assert_eq!(card.exit_code, Some(1));
    let tail: Vec<String> = card.tail.iter().map(terminal::grid::row_text).collect();
    assert_eq!(tail, ["alpha", "beta"]);
    // Its colours travel with it.
    let red = card
        .styles
        .iter()
        .find(|style| style.id == card.tail[1].runs[0].style);
    let red = red.and_then(|style| style.fg.as_ref()).and_then(|fg| fg.of);
    assert_eq!(red, Some(terminal_color::Of::Palette(says.red)));
    // A row no command starts on says so.
    let answer = control
        .request(terminal_control_request::Of::Capture(
            CaptureTerminalRequest {
                what: Some(capture_terminal_request::What::CommandRow(row + 1)),
                ..Default::default()
            },
        ))
        .await;
    assert!(!answer.error.is_empty());
    term.end().await;
}

/// A light view on top gets light colours; the program can ask which.
#[cfg(unix)] // Unix only by nature: Windows' console answers a colour query itself
#[tokio::test]
async fn the_top_views_appearance_is_the_terminals() {
    let shell = Shell::any();
    let term = Term::start(shell).await;
    let mut view = term
        .view_with("Mac", 80, 24, TerminalAppearance::Light)
        .await;
    view.until("a prompt", |v| v.summary().integrated).await;
    // OSC 11 asks the background colour; the light theme's is near white.
    // The tty reads the answer raw: in its usual line mode an answer that
    // came before `read` started would wait for a newline that never comes.
    view.type_text(
        "stty -icanon -echo; printf '\\e]11;?\\a'; read -rs -t 10 -d $'\\a' r; stty sane; echo \"bg=${r#*rgb:}\"\r",
    )
    .await;
    view.until("the answer", |v| {
        v.lines()
            .iter()
            .any(|l| l.starts_with("bg=f") || l.starts_with("bg=e"))
    })
    .await;
    term.end().await;
}

/// How long floods of output take to go through the terminal with one view
/// acking as it goes: `-- --ignored --nocapture flood_speed`.
#[tokio::test]
#[ignore = "a measurement, not a check"]
async fn flood_speed() {
    let shell = Shell::any();
    let term = Term::start(shell).await;
    let mut view = term.view("mac", 80, 24).await;
    view.until("a prompt", |v| {
        v.summary().integrated && v.summary().state == TerminalState::Prompt as i32
    })
    .await;
    for bytes in [1_000_000u64, 5_000_000, 20_000_000] {
        let (frames, sent) = (view.frames, view.bytes);
        let started = std::time::Instant::now();
        view.type_text(&format!("yes | head -c {bytes}; echo done{bytes}\r"))
            .await;
        let marker = format!("done{bytes}");
        view.until("the flood", |v| {
            v.lines().iter().any(|l| l.trim() == marker)
        })
        .await;
        eprintln!(
            "flood {bytes}: {:?}, {} frames, {} bytes to the view",
            started.elapsed(),
            view.frames - frames,
            view.bytes - sent
        );
    }
    term.end().await;
}

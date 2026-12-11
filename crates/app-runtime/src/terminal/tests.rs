//! The grid model on frames made by hand, and in `live` on a real
//! terminal's.

#[cfg(unix)] // Unix only by nature: what it types is a POSIX shell's printf and zsh's line editor
mod live;

use wire::experimental::{
    TerminalColor, TerminalCommandMark, TerminalCursor, TerminalFrame, TerminalModes,
    TerminalPoint as WirePoint, TerminalRow, TerminalRun, TerminalRunKind, TerminalSize,
    TerminalStyle, terminal_color,
};

use super::grid::Screen;
use crate::values::{TerminalLinkKind, TerminalPoint};

fn run(text: &str, style: u32) -> TerminalRun {
    TerminalRun {
        text: text.into(),
        style,
        kind: TerminalRunKind::Narrow as i32,
    }
}

fn wide(text: &str) -> TerminalRun {
    TerminalRun {
        text: text.into(),
        style: 0,
        kind: TerminalRunKind::Wide as i32,
    }
}

fn spacer() -> TerminalRun {
    TerminalRun {
        text: " ".into(),
        style: 0,
        kind: TerminalRunKind::Spacer as i32,
    }
}

fn row(y: u64, runs: Vec<TerminalRun>, wrapped: bool) -> TerminalRow {
    TerminalRow {
        y,
        runs,
        wrapped,
        mark: None,
    }
}

fn screen(cols: u32, rows: Vec<TerminalRow>, styles: Vec<TerminalStyle>) -> Screen {
    let mut screen = Screen::default();
    screen.apply(TerminalFrame {
        number: 1,
        size: Some(TerminalSize {
            cols,
            rows: rows.len() as u32,
        }),
        full: true,
        rows,
        styles,
        ..Default::default()
    });
    screen
}

fn point(row: u64, column: u32) -> TerminalPoint {
    TerminalPoint { row, column }
}

/// A copy joins soft-wrapped rows, keeps no trailing blanks, skips the
/// spacer before a wide character and takes a wide character whole
/// whichever of its cells the selection starts on.
#[test]
fn selection_text_reads_as_the_lines_do() {
    let screen = screen(
        6,
        vec![
            row(0, vec![run("abcde", 0), spacer()], true),
            row(1, vec![wide("日"), run("x   ", 0)], false),
            row(2, vec![run("ok", 0)], false),
        ],
        Vec::new(),
    );
    assert_eq!(screen.text(point(0, 3), point(2, 5)), "de日x\nok");
    assert_eq!(screen.text(point(1, 1), point(1, 2)), "日x");
    assert_eq!(screen.text(point(2, 1), point(0, 0)), "abcde日x\nok");
    assert_eq!(
        screen.word_at(point(1, 1)),
        Some((point(0, 0), point(1, 2)))
    );
    assert_eq!(screen.word_at(point(1, 4)), None);
}

/// A grey suggestion after the cursor is not part of the command: a tap
/// on it goes to the command's end, where → would accept it.
#[test]
fn a_tap_on_a_suggestion_goes_to_the_commands_end() {
    let grey = TerminalStyle {
        id: 1,
        fg: Some(TerminalColor {
            of: Some(terminal_color::Of::Palette(8)),
        }),
        ..Default::default()
    };
    let mut screen = Screen::default();
    screen.apply(TerminalFrame {
        number: 1,
        size: Some(TerminalSize { cols: 30, rows: 1 }),
        full: true,
        rows: vec![row(
            0,
            vec![run("$ git sta", 0), run("tus --short", 1)],
            false,
        )],
        styles: vec![grey],
        cursor: Some(TerminalCursor {
            x: 9,
            y: 0,
            ..Default::default()
        }),
        input_start: Some(WirePoint { x: 2, y: 0 }),
        modes: Some(TerminalModes::default()),
        ..Default::default()
    });
    assert_eq!(screen.arrows_to(0, 15), Some(0), "onto the suggestion");
    assert_eq!(screen.arrows_to(0, 2), Some(-7), "the command's start");
    assert_eq!(screen.arrows_to(0, 0), None, "the prompt");
}

/// A prompt at the right of the line is not part of the command: a tap past
/// the command goes to its end, and → goes no further.
#[test]
fn a_prompt_at_the_right_is_not_typed() {
    let typed = |text: &str, cursor: u32| {
        let mut screen = Screen::default();
        screen.apply(TerminalFrame {
            number: 1,
            size: Some(TerminalSize { cols: 30, rows: 1 }),
            full: true,
            rows: vec![row(0, vec![run(text, 0)], false)],
            cursor: Some(TerminalCursor {
                x: cursor,
                y: 0,
                ..Default::default()
            }),
            input_start: Some(WirePoint { x: 2, y: 0 }),
            modes: Some(TerminalModes::default()),
            ..Default::default()
        });
        screen
    };
    //                      0123456789012345678901234567
    let at_end = typed("$ git log          main 12:04", 9);
    assert_eq!(at_end.arrows_to(0, 25), Some(0), "onto the right prompt");
    assert_eq!(at_end.cursor_room(), Some((7, 0)));
    let inside = typed("$ git log          main 12:04", 4);
    assert_eq!(inside.arrows_to(0, 14), Some(5), "past the command");
    let nothing = typed("$                  main 12:04", 2);
    assert_eq!(nothing.cursor_room(), Some((0, 0)));
    // Text that stops short of the margin is the command's own.
    let gap = typed("$ echo a    b", 4);
    assert_eq!(gap.cursor_room(), Some((2, 9)));
}

/// Links are found across a soft wrap and drawn on each row they cover.
#[test]
fn a_link_cut_by_the_edge_is_one_link() {
    let mut screen = screen(
        10,
        vec![
            row(0, vec![run("see https:", 0)], true),
            row(1, vec![run("//a.io/x ok", 0)], false),
        ],
        Vec::new(),
    );
    let moved = screen.take(true);
    let links: Vec<_> = moved
        .lines
        .iter()
        .map(|(_, line)| line.links.clone())
        .collect();
    assert_eq!(links[0].len(), 1);
    assert_eq!((links[0][0].column, links[0][0].cells), (4, 6));
    assert_eq!((links[1][0].column, links[1][0].cells), (0, 8));
    assert_eq!(links[1][0].target, "https://a.io/x");
    assert_eq!(links[0][0].kind, TerminalLinkKind::Url);
}

/// After a full frame, only rows a frame sends move; a delta names them.
#[test]
fn only_changed_rows_move() {
    let mut screen = screen(
        10,
        vec![
            row(0, vec![run("one", 0)], false),
            row(1, vec![run("two", 0)], false),
        ],
        Vec::new(),
    );
    assert!(screen.take(false).full);
    screen.apply(TerminalFrame {
        number: 2,
        size: Some(TerminalSize { cols: 10, rows: 2 }),
        rows: vec![row(1, vec![run("three", 0)], false)],
        ..Default::default()
    });
    let moved = screen.take(false);
    assert!(!moved.full);
    assert_eq!(moved.lines.len(), 1);
    assert_eq!(moved.lines[0].0, 1);
    assert_eq!(moved.lines[0].1.spans[0].text, "three");
    assert!(screen.take(false).lines.is_empty());
}

/// A host that went to sleep answers no call, and is tried again; a host
/// that says the terminal is not there is not.
#[test]
fn only_a_hosts_own_no_gives_a_terminal_up() {
    use wire::{Error, ErrorCode, ErrorReason};
    let away = |reason| client::RpcError::Refused(Error::because(reason, "away"));
    assert!(!super::gone(&away(ErrorReason::HostUnreachable)));
    assert!(!super::gone(&away(ErrorReason::PaymentRequired)));
    assert!(!super::gone(&client::RpcError::Transport("asleep".into())));
    assert!(super::gone(&client::RpcError::Refused(Error::new(
        ErrorCode::NotFound,
        "no such terminal",
    ))));
}

/// A command's mark is drawn beside its line at the shell, and not over
/// the full-screen program that command started.
#[test]
fn a_full_screen_program_carries_no_marks() {
    for alt_screen in [false, true] {
        let mut marked = row(0, vec![run("$ vim", 0)], false);
        marked.mark = Some(TerminalCommandMark {
            command: "vim".into(),
            ..Default::default()
        });
        let mut screen = Screen::default();
        screen.apply(TerminalFrame {
            number: 1,
            size: Some(TerminalSize { cols: 6, rows: 1 }),
            full: true,
            rows: vec![marked],
            modes: Some(TerminalModes {
                alt_screen,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(screen.take(true).lines[0].1.mark.is_none(), alt_screen);
    }
}

/// A phone back from another app asks before it has reconnected: what was
/// asked for waits for that, is done once, and gives up in the end.
#[tokio::test(start_paused = true)]
async fn what_was_asked_waits_for_the_host() {
    use std::cell::Cell;

    use wire::{Error, ErrorReason};
    let away = || client::RpcError::Refused(Error::because(ErrorReason::HostUnreachable, "away"));
    let tries = Cell::new(0);
    let answer = super::reaching(|| {
        tries.set(tries.get() + 1);
        std::future::ready(if tries.get() < 5 {
            Err(away())
        } else {
            Ok("made")
        })
    })
    .await;
    assert_eq!((answer, tries.get()), (Ok("made"), 5));
    assert_eq!(
        super::reaching(|| async { Err::<(), _>(away()) }).await,
        Err(away())
    );
}

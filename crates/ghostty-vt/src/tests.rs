use super::*;

fn term(cols: u16, rows: u16) -> Terminal {
    Terminal::new(cols, rows, 10_000).expect("terminal")
}

fn lines(t: &mut Terminal) -> Vec<String> {
    let screen = t.screen().expect("screen");
    let mut out: Vec<String> = screen.rows.iter().map(Row::trimmed).collect();
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

#[test]
fn writes_text_to_the_screen() {
    let mut t = term(20, 5);
    t.write(b"hello\r\nworld");
    assert_eq!(lines(&mut t), ["hello", "world"]);
    let screen = t.screen().unwrap();
    assert_eq!(screen.cols, 20);
    assert_eq!(screen.rows.len(), 5);
    let cursor = screen.cursor.expect("visible cursor");
    assert_eq!((cursor.x, cursor.y), (5, 1));
}

#[test]
fn reflows_soft_wrapped_lines_on_resize() {
    let mut t = term(10, 5);
    t.write(b"abcdefghijklmnop");
    assert_eq!(lines(&mut t), ["abcdefghij", "klmnop"]);
    let screen = t.screen().unwrap();
    assert!(screen.rows[0].wrap);
    assert!(!screen.rows[1].wrap);
    t.resize(20, 5).unwrap();
    assert_eq!(t.size(), (20, 5));
    assert_eq!(lines(&mut t), ["abcdefghijklmnop"]);
}

#[test]
fn answers_a_cursor_position_request_for_the_program() {
    let mut t = term(20, 5);
    t.write(b"ab\x1b[6n");
    assert_eq!(t.take_replies(), b"\x1b[1;3R");
    assert!(t.take_replies().is_empty());
}

#[test]
fn reports_the_shells_command_marks_where_the_shell_made_them() {
    let mut t = term(40, 5);
    // One write holding a whole command, as a fast shell sends it.
    t.write(b"\x1b]133;A\x07$ \x1b]133;B\x07false\r\n\x1b]133;C;cmdline_url=false%20x\x07oops\r\n\x1b]133;D;1\x07\x1b]133;A\x07$ \x1b]133;B\x07");
    let marks: Vec<(Prompt, Option<u32>, u16)> = t
        .take_events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Prompt { prompt, mark, x } => Some((prompt, t.mark_row(mark), x)),
            _ => None,
        })
        .collect();
    assert_eq!(
        marks,
        [
            (Prompt::PromptStart, Some(0), 0),
            (Prompt::InputStart, Some(0), 2),
            (
                Prompt::OutputStart {
                    command: Some("false x".into())
                },
                Some(1),
                0
            ),
            (Prompt::CommandEnd { exit_code: Some(1) }, Some(2), 0),
            (Prompt::PromptStart, Some(2), 0),
            (Prompt::InputStart, Some(2), 2),
        ]
    );
}

#[test]
fn reads_styles_as_palette_indices_and_rgb() {
    let mut t = term(20, 2);
    t.write(b"\x1b[1;31mR\x1b[0m\x1b[38;2;1;2;3mX\x1b[0m\x1b[4:3;44mU\x1b[0m.");
    let row = t.screen().unwrap().rows.remove(0);
    let red = row.cells[0].style;
    assert!(red.bold);
    assert_eq!(red.fg, Color::Palette(1));
    assert_eq!(row.cells[1].style.fg, Color::Rgb(1, 2, 3));
    assert_eq!(row.cells[2].style.underline, Underline::Curly);
    assert_eq!(row.cells[2].style.bg, Color::Palette(4));
    assert!(row.cells[3].style.is_default());
}

#[test]
fn wide_characters_take_two_cells() {
    let mut t = term(10, 2);
    t.write("日本x".as_bytes());
    let row = t.screen().unwrap().rows.remove(0);
    let widths: Vec<Width> = row.cells.iter().take(5).map(|c| c.width).collect();
    assert_eq!(
        widths,
        [
            Width::Wide,
            Width::SpacerTail,
            Width::Wide,
            Width::SpacerTail,
            Width::Narrow
        ]
    );
    assert_eq!(row.cell_text(&row.cells[0]), "日");
    assert_eq!(row.cell_text(&row.cells[1]), "");
    assert_eq!(row.trimmed(), "日本x");
}

#[test]
fn keeps_combining_marks_with_their_cell() {
    let mut t = term(10, 2);
    t.write("e\u{301}x".as_bytes());
    let row = t.screen().unwrap().rows.remove(0);
    assert_eq!(row.cell_text(&row.cells[0]), "e\u{301}");
    assert_eq!(row.cell_text(&row.cells[1]), "x");
}

#[test]
fn encodes_keys_by_the_programs_modes() {
    let mut t = term(20, 2);
    let key = |key, mods, text| KeyPress { key, mods, text };
    assert_eq!(
        t.encode_key(&key(Key::Enter, Mods::NONE, "\r")).unwrap(),
        b"\r"
    );
    assert_eq!(
        t.encode_key(&key(Key::Letter('c'), Mods::CTRL, "c"))
            .unwrap(),
        b"\x03"
    );
    assert_eq!(
        t.encode_key(&key(Key::Letter('a'), Mods::NONE, "a"))
            .unwrap(),
        b"a"
    );
    assert_eq!(
        t.encode_key(&key(Key::Up, Mods::NONE, "")).unwrap(),
        b"\x1b[A"
    );
    assert_eq!(
        t.encode_key(&key(Key::Tab, Mods::NONE, "\t")).unwrap(),
        b"\t"
    );
    assert_eq!(
        t.encode_key(&key(Key::Escape, Mods::NONE, "")).unwrap(),
        b"\x1b"
    );
    // Cursor-key application mode, as a full-screen program sets it.
    t.write(b"\x1b[?1h");
    assert_eq!(
        t.encode_key(&key(Key::Up, Mods::NONE, "")).unwrap(),
        b"\x1bOA"
    );
}

#[test]
fn brackets_pastes_when_the_program_asks() {
    let mut t = term(20, 2);
    assert_eq!(t.encode_paste("ls").unwrap(), b"ls");
    t.write(b"\x1b[?2004h");
    assert!(t.bracketed_paste());
    assert_eq!(t.encode_paste("ls").unwrap(), b"\x1b[200~ls\x1b[201~");
}

#[test]
fn reports_the_title_and_working_directory() {
    let mut t = term(20, 2);
    t.write(b"\x1b]2;build\x07\x1b]7;file://host/tmp/work\x07");
    assert_eq!(t.title().as_deref(), Some("build"));
    assert_eq!(t.pwd().as_deref(), Some("file://host/tmp/work"));
}

#[test]
fn keeps_history_and_marks_rows_through_scrolling() {
    let mut t = term(20, 5);
    t.write(b"\x1b]133;A\x07$ first\r\n");
    t.write(b"\x1b[A");
    let mark = t.mark_cursor_row().unwrap();
    t.write(b"\x1b[B");
    for i in 0..50 {
        t.write(format!("line {i}\r\n").as_bytes());
    }
    assert!(t.scrollback_rows() >= 45, "{}", t.scrollback_rows());
    assert_eq!(t.history_row(0).unwrap().trimmed(), "$ first");
    assert_eq!(t.history_row(1).unwrap().trimmed(), "line 0");
    assert_eq!(t.mark_row(mark), Some(0));
    assert_eq!(t.text_between(1, 2).unwrap(), "line 0\nline 1");
    assert!(t.history_row(10_000).is_none());
    t.unmark(mark);
    assert_eq!(t.mark_row(mark), None);
}

#[test]
fn alternate_screen_is_reported() {
    let mut t = term(20, 2);
    assert!(!t.alt_screen());
    t.write(b"\x1b[?1049h");
    assert!(t.alt_screen());
    t.write(b"\x1b[?1049l");
    assert!(!t.alt_screen());
}

#[test]
fn encodes_mouse_reports_in_sgr_form() {
    let mut t = term(20, 5);
    let press = MouseEvent {
        action: MouseAction::Press,
        button: Some(MouseButton::Left),
        mods: Mods::NONE,
        col: 2,
        row: 3,
    };
    assert_eq!(t.mouse_tracking(), MouseTracking::None);
    assert!(t.encode_mouse(&press).unwrap().is_empty());
    t.write(b"\x1b[?1000h\x1b[?1006h");
    assert_eq!(t.mouse_tracking(), MouseTracking::Normal);
    assert_eq!(t.encode_mouse(&press).unwrap(), b"\x1b[<0;3;4M");
}

#[test]
fn reports_focus_only_when_asked() {
    let mut t = term(20, 2);
    assert!(t.encode_focus(true).unwrap().is_empty());
    t.write(b"\x1b[?1004h");
    assert_eq!(t.encode_focus(true).unwrap(), b"\x1b[I");
    assert_eq!(t.encode_focus(false).unwrap(), b"\x1b[O");
}

#[test]
fn answers_colour_queries_with_the_colours_set() {
    let mut t = term(20, 2);
    let mut palette = [Rgb(0, 0, 0); 256];
    palette[1] = Rgb(0xd0, 0x30, 0x30);
    t.set_colors(&Colors {
        foreground: Rgb(0x11, 0x22, 0x33),
        background: Rgb(0xf2, 0xf2, 0xf4),
        cursor: Rgb(0x11, 0x22, 0x33),
        palette,
    })
    .unwrap();
    t.write(b"\x1b]11;?\x07");
    let reply = String::from_utf8(t.take_replies()).unwrap();
    assert!(reply.starts_with("\x1b]11;rgb:f2f2/f2f2/f4f4"), "{reply:?}");
    t.write(b"\x1b]4;1;?\x07");
    let reply = String::from_utf8(t.take_replies()).unwrap();
    assert!(reply.contains("rgb:d0d0/3030/3030"), "{reply:?}");
}

#[test]
fn reports_the_colour_scheme_when_asked_and_on_change() {
    let mut t = term(20, 2);
    assert!(t.set_dark(true).unwrap().is_empty());
    t.write(b"\x1b[?996n");
    assert_eq!(t.take_replies(), b"\x1b[?997;1n");
    t.write(b"\x1b[?2031h");
    assert_eq!(t.set_dark(false).unwrap(), b"\x1b[?997;2n");
    assert!(t.set_dark(false).unwrap().is_empty());
}

#[test]
fn encodes_keys_in_the_kitty_protocol_when_a_program_asks() {
    let mut t = term(20, 2);
    // Disambiguate escape codes (flag 1), as a program pushes it.
    t.write(b"\x1b[>1u");
    let esc = KeyPress {
        key: Key::Escape,
        mods: Mods::NONE,
        text: "",
    };
    assert_eq!(t.encode_key(&esc).unwrap(), b"\x1b[27u");
    let ctrl_c = KeyPress {
        key: Key::Letter('c'),
        mods: Mods::CTRL,
        text: "c",
    };
    assert_eq!(t.encode_key(&ctrl_c).unwrap(), b"\x1b[99;5u");
    t.write(b"\x1b[<u");
    assert_eq!(t.encode_key(&esc).unwrap(), b"\x1b");
}

/// How fast output goes through the emulator, with the screen read now and
/// then as the terminal process does: `cargo test -- --ignored --nocapture
/// throughput`.
#[test]
#[ignore = "a measurement, not a check"]
fn throughput() {
    let mut t = Terminal::new(80, 24, 10_000).unwrap();
    let chunk = "y\n".repeat(8 * 1024);
    let total = 50_000_000usize;
    let started = std::time::Instant::now();
    let mut written = 0;
    let mut reads = 0;
    while written < total {
        t.write(chunk.as_bytes());
        written += chunk.len();
        if written % (chunk.len() * 64) == 0 {
            let _ = t.screen().unwrap();
            reads += 1;
        }
    }
    let took = started.elapsed();
    eprintln!(
        "throughput: {written} bytes in {took:?} ({:.0} MB/s), {reads} screen reads, {} history rows",
        written as f64 / took.as_secs_f64() / 1e6,
        t.scrollback_rows()
    );
    // Pruning takes whole pages, so a little under the limit is kept.
    assert!(
        t.scrollback_rows() > 9_000,
        "{} rows kept",
        t.scrollback_rows()
    );
}

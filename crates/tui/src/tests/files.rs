//! Files the agent names: opening one beside the chat with the mouse and
//! the keys, reading it, and going back to the chat.

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ui_view::{FileLink, file_page};

use super::*;
use crate::dotted::DOTTED;

/// Wide enough for the file beside the chat.
const WIDE: u16 = 140;
const NARROW: u16 = 80;

fn says(words: &str) -> SessionState {
    let mut said = item(1, None);
    said.text = words.into();
    chat(vec![said])
}

fn shown(
    view: &mut ChatView,
    state: &SessionState,
    width: u16,
) -> (Vec<String>, ratatui::buffer::Buffer) {
    let (buffer, _) = draw(view, state, 0, width, H, theme());
    (text(&buffer).lines().map(str::to_owned).collect(), buffer)
}

fn find(rows: &[String], word: &str) -> (u16, u16) {
    rows.iter()
        .enumerate()
        .find_map(|(y, row)| {
            let byte = row.find(word)?;
            Some((row[..byte].chars().count() as u16, y as u16))
        })
        .unwrap_or_else(|| panic!("{word} is not on\n{}", rows.join("\n")))
}

fn click(view: &mut ChatView, state: &SessionState, at: (u16, u16)) -> Vec<ChatEffect> {
    let mouse = |kind| MouseEvent {
        kind,
        column: at.0,
        row: at.1,
        modifiers: KeyModifiers::NONE,
    };
    let mut effects = view.mouse(
        state,
        mouse(MouseEventKind::Down(MouseButton::Left)),
        theme(),
    );
    effects.extend(view.mouse(state, mouse(MouseEventKind::Up(MouseButton::Left)), theme()));
    effects
}

fn answer(view: &mut ChatView, link: &FileLink, path: &str, words: &str) {
    let read = wire::ReadFileResponse {
        path: path.into(),
        bytes: words.as_bytes().to_vec(),
        size: words.len() as u64,
    };
    let file = view.file.as_mut().expect("a file is open");
    file.read(link, Ok(file_page(link, read)));
}

fn asked(effects: &[ChatEffect]) -> FileLink {
    match effects {
        [ChatEffect::ReadFile(link)] => link.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_click_on_a_file_opens_it_beside_the_chat_and_esc_closes_it() {
    let state = says("The fix is in `src/main.rs:2`.");
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (rows, buffer) = shown(&mut view, &state, WIDE);
    let name = find(&rows, "src/main.rs");
    assert!(buffer[name].modifier.contains(DOTTED));

    let link = asked(&click(&mut view, &state, name));
    assert_eq!((link.path.as_str(), link.line), ("src/main.rs", Some(2)));
    answer(
        &mut view,
        &link,
        "/work/src/main.rs",
        "fn main() {\n    run();\n}\n",
    );
    let (rows, _) = shown(&mut view, &state, WIDE);
    find(&rows, "The fix is in");
    find(&rows, "/work/src/main.rs");
    assert!(find(&rows, "2      run();").0 > WIDE / 2 - 2);

    // It has the keys: what is typed is not the draft's.
    typed(&mut view, &state, "j");
    assert!(view.editor.is_empty());
    view.key(&state, key(KeyCode::Esc), theme());
    assert!(view.file.is_none());
    typed(&mut view, &state, "j");
    assert_eq!(view.editor.text(), "j");
}

#[test]
fn a_click_in_the_composer_takes_the_keys_and_leaves_the_file_open() {
    let state = says("See `src/main.rs`.");
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (rows, _) = shown(&mut view, &state, WIDE);
    click(&mut view, &state, find(&rows, "src/main.rs"));
    let (rows, _) = shown(&mut view, &state, WIDE);
    click(&mut view, &state, find(&rows, "Message "));
    typed(&mut view, &state, "why?");
    assert_eq!(view.editor.text(), "why?");
    assert!(view.file.is_some());
}

#[test]
fn on_a_narrow_terminal_the_file_covers_the_feed() {
    let state = says("The fix is in `src/main.rs`.");
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (rows, _) = shown(&mut view, &state, NARROW);
    let link = asked(&click(&mut view, &state, find(&rows, "src/main.rs")));
    answer(&mut view, &link, "/work/src/main.rs", "fn main() {}\n");
    let (rows, _) = shown(&mut view, &state, NARROW);
    assert!(
        !rows.join("\n").contains("The fix is in"),
        "{}",
        rows.join("\n")
    );
    assert!(find(&rows, "fn main() {}").0 < 10);
}

#[test]
fn the_leaders_f_goes_through_the_files_on_screen() {
    let state = says("Both `src/a.rs` and [the docs](docs/b.md), and `src/c.rs`.");
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    shown(&mut view, &state, WIDE);
    let paths: Vec<String> = (0..3)
        .map(|_| {
            let path = asked(&view.next_file()).path;
            shown(&mut view, &state, WIDE);
            path
        })
        .collect();
    assert_eq!(
        paths,
        ["src/c.rs", "docs/b.md", "src/a.rs"],
        "the newest first"
    );

    let state = says("No file here.");
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    shown(&mut view, &state, WIDE);
    assert!(matches!(
        view.next_file().as_slice(),
        [ChatEffect::Notice(_)]
    ));
}

#[test]
fn a_steps_file_opens_from_its_name_and_the_rest_of_its_line_opens_the_step() {
    let state = chat(vec![item(1, Some("src/main.rs"))]);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (rows, _) = shown(&mut view, &state, WIDE);
    let (x, y) = find(&rows, "src/main.rs");
    assert!(click(&mut view, &state, (x - 2, y)).is_empty());
    assert!(view.file.is_none());
    let link = asked(&click(&mut view, &state, (x, y)));
    assert_eq!(link.path, "src/main.rs");
}

#[test]
fn a_link_in_a_file_is_from_that_files_folder() {
    let state = says("See `docs/README.md`.");
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (rows, _) = shown(&mut view, &state, WIDE);
    let link = asked(&click(&mut view, &state, find(&rows, "docs/README.md")));
    answer(
        &mut view,
        &link,
        "/work/docs/README.md",
        "Read [the wire page](WIRE.md).",
    );
    let (rows, _) = shown(&mut view, &state, WIDE);
    let link = asked(&click(&mut view, &state, find(&rows, "the wire page")));
    assert_eq!(link.path, "/work/docs/WIRE.md");
}

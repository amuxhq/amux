//! Files the agent names: opening one beside the chat with the mouse and
//! the keys, reading it, and going back to the chat.

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ui_view::{FileLink, Folders, file_page};

use super::*;
use crate::chat::files::FilesAsk;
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
    let head = wire::FileHead {
        path: path.into(),
        size: words.len() as u64,
        modified_ms: 0,
        repository: Some("/work".into()),
    };
    let page = file_page(link, head, words.into(), false, &Folders::default());
    let files = view.files.as_mut().expect("Files is open");
    files.read(link, Ok(page));
}

fn asked(effects: &[ChatEffect]) -> FileLink {
    match effects {
        [ChatEffect::ReadFile { link, .. }] => link.clone(),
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
    find(&rows, "src/main.rs");
    assert!(find(&rows, "2      run();").0 > WIDE / 2 - 2);

    // It has the keys: what is typed is not the draft's.
    typed(&mut view, &state, "j");
    assert!(view.editor.is_empty());
    view.key(&state, key(KeyCode::Esc), theme());
    assert_eq!(view.tool(), None);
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
    assert!(view.tool().is_some());
}

#[test]
fn a_click_on_a_question_takes_the_keys_from_an_open_file() {
    let (state, at) = overlays::multi_question();
    let mut view = ChatView::new(b"agent".to_vec(), at);
    view.open_file(FileLink::whole("src/main.rs"));
    let (buffer, _) = draw(&mut view, &state, at, WIDE, H, theme());
    let rows: Vec<String> = text(&buffer).lines().map(str::to_owned).collect();
    assert!(view.tool_has_keys());
    click(&mut view, &state, find(&rows, "Something else"));
    assert!(!view.tool_has_keys());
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
fn a_steps_file_opens_from_its_name_and_the_rest_of_its_line_opens_the_step() {
    let state = chat(vec![item(1, Some("src/main.rs"))]);
    let mut view = ChatView::new(b"agent".to_vec(), 0);
    let (rows, _) = shown(&mut view, &state, WIDE);
    let (x, y) = find(&rows, "src/main.rs");
    assert!(click(&mut view, &state, (x - 2, y)).is_empty());
    assert_eq!(view.tool(), None);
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

/// A chat with Files open beside it, its folder listed, drawn once.
fn files_beside() -> ChatView {
    let mut view = crate::vocabulary::files_tree().view;
    shown(&mut view, &says("hello"), WIDE);
    view
}

#[test]
fn the_tree_opens_folders_and_files() {
    let state = says("hello");
    let mut view = files_beside();
    let (rows, _) = shown(&mut view, &state, WIDE);
    assert!(rows[find(&rows, "changes.rs").1 as usize].contains("+6 −2"));
    // `h` from a file in the folder goes to the folder, and folds it.
    typed(&mut view, &state, "h");
    assert!(matches!(
        view.key(&state, key(KeyCode::Char('h')), theme()).as_slice(),
        [ChatEffect::Files(FilesAsk::Toggle(path))] if path == "/srv/amux/src"
    ));
    // A click opens a file, and `h` comes back to it in the list.
    let link = asked(&click(&mut view, &state, find(&rows, "store.rs")));
    assert_eq!(link.path, "/srv/amux/src/store.rs");
    answer(
        &mut view,
        &link,
        "/srv/amux/src/store.rs",
        "struct Store;\n",
    );
    let (rows, _) = shown(&mut view, &state, WIDE);
    find(&rows, "struct Store;");
    typed(&mut view, &state, "h");
    let (rows, _) = shown(&mut view, &state, WIDE);
    assert!(rows[find(&rows, "store.rs").1 as usize].contains('▌'));
}

#[test]
fn a_search_is_asked_as_it_is_typed_and_let_go_by_esc() {
    let state = says("hello");
    let mut view = files_beside();
    typed(&mut view, &state, "/");
    assert_eq!(
        view.key(&state, key(KeyCode::Char('o')), theme()),
        [ChatEffect::Files(FilesAsk::Search(Some("o".into())))]
    );
    // With nothing found yet there is nowhere to go.
    view.key(&state, key(KeyCode::Down), theme());
    let (rows, _) = shown(&mut view, &state, WIDE);
    find(&rows, "/ o");
    assert_eq!(
        view.key(&state, key(KeyCode::Esc), theme()),
        [ChatEffect::Files(FilesAsk::Search(None))]
    );
    let (rows, _) = shown(&mut view, &state, WIDE);
    find(&rows, "changes.rs");
}

#[test]
fn lines_go_into_the_message_by_the_keys_and_by_the_mouse() {
    let state = says("hello");
    let scene = crate::vocabulary::files_file();
    let mut view = scene.view;
    shown(&mut view, &state, WIDE);
    // Opened on two lines the agent named: they go as they are.
    assert_eq!(
        view.key(&state, key(KeyCode::Char('a')), theme()),
        [ChatEffect::AddToMessage("src/changes.rs:8-9".into())]
    );
    for c in "jjvj".chars() {
        view.key(&state, key(KeyCode::Char(c)), theme());
    }
    assert_eq!(
        view.key(&state, key(KeyCode::Char('a')), theme()),
        [ChatEffect::AddToMessage("src/changes.rs:10-11".into())]
    );
    // Esc lets the lines go before it closes the file.
    view.key(&state, key(KeyCode::Esc), theme());
    assert!(view.tool().is_some());
    assert_eq!(
        view.key(&state, key(KeyCode::Char('a')), theme()),
        [ChatEffect::AddToMessage("src/changes.rs".into())]
    );

    view.add_to_message(&state, "src/changes.rs:10-11").unwrap();
    assert_eq!(view.editor.text(), "src/changes.rs:10-11 ");
    assert!(!view.tool_has_keys());
    typed(&mut view, &state, "why?");
    assert_eq!(view.editor.text(), "src/changes.rs:10-11 why?");
}

#[test]
fn a_changed_file_leads_to_its_change_and_back() {
    let state = says("hello");
    let mut view = crate::vocabulary::files_file().view;
    shown(&mut view, &state, WIDE);
    assert_eq!(
        view.key(&state, key(KeyCode::Char('d')), theme()),
        [ChatEffect::ReviewAt {
            path: "src/changes.rs".into(),
            line: Some(8)
        }]
    );
}

#[test]
fn full_size_shows_the_file_and_the_list_and_goes_back() {
    let state = says("The fix is here.");
    let mut view = crate::vocabulary::files_file().view;
    shown(&mut view, &state, WIDE);
    typed(&mut view, &state, "f");
    let (rows, _) = shown(&mut view, &state, WIDE);
    find(&rows, "pub fn by_folder");
    find(&rows, "Cargo.toml");
    assert!(!rows.join("\n").contains("The fix is here."));
    typed(&mut view, &state, "f");
    let (rows, _) = shown(&mut view, &state, WIDE);
    find(&rows, "The fix is here.");
}

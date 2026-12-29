//! A terminal as somebody types in it, reads back and points at it.

use std::rc::Rc;

use app_core::kit::{ChatId, Given, Shared, Words};
use app_core::terminals::{
    CursorRoom, EndAsk, NameAsk, PasteAsk, TerminalCaptureOf, TerminalControlKey, TerminalCopyOf,
    TerminalCursorShape, TerminalCursorView, TerminalHeld, TerminalInk, TerminalItem,
    TerminalKeyPress, TerminalLine, TerminalLink, TerminalLinkKind, TerminalMarkView,
    TerminalNamedKey, TerminalPoint, TerminalProblem, TerminalRunState, TerminalScreenView,
    TerminalSelection, TerminalSized, TerminalSpan, TerminalState, TerminalTab,
    TerminalUnderlineStyle, TerminalsAct, TerminalsDid, TerminalsProblem, TerminalsView,
};
use app_core::{Act, Offer};
use app_desk::DeskIntent;
use gui::el::{El, Item, Offer as Offered, slot};
use gui::geom::{Point, point};
use gui::turns::{App, Turns};
use gui::window::accesskit::{Action, ActionData, ActionRequest, Role};
use gui::window::{
    Around, Ask, Bounce, Button, Clip, Content, Cursor, Edit, Input, Key, KeyPress, MenuItem,
    Modifiers, Phone, Press, Scroll, ScrollBars, Scrolling, Shortcut, Time, Touch, Touching,
    Window,
};
use ui_parts::grid::{Grid, Typing};
use ui_state::AgentKey;

use super::GUTTER;
use crate::Do;
use crate::theme::{CONTENT, theme};

const VIEW: u64 = 7;

/// A shell of ten rows with a history of a hundred above them.
struct Shell {
    screen: TerminalScreenView,
    lines: Vec<TerminalLine>,
    menus: Vec<Item<Do>>,
    typed: Typing,
    size: f32,
    resizes: bool,
    heard: Vec<TerminalsAct>,
    did: Vec<Do>,
}

fn chat() -> ChatId {
    ChatId {
        profile: vec![1],
        agent: AgentKey {
            host: vec![2],
            agent: vec![3],
        },
    }
}

fn line(row: u64, text: &str) -> TerminalLine {
    let spans = (!text.is_empty()).then(|| TerminalSpan {
        text: text.to_owned(),
        cells: text.chars().count() as u32,
        column: 0,
        fg: TerminalInk::Default,
        bg: TerminalInk::Default,
        bold: false,
        italic: false,
        faint: false,
        inverse: false,
        invisible: false,
        strikethrough: false,
        underline: TerminalUnderlineStyle::None,
        underline_color: TerminalInk::Default,
    });
    TerminalLine {
        row,
        spans: spans.into_iter().collect(),
        ..TerminalLine::default()
    }
}

fn shell() -> Shell {
    let mut lines: Vec<_> = (0..10).map(|at| line(100 + at, "")).collect();
    lines[0] = line(100, "$ cargo test");
    lines[0].mark = Some(TerminalMarkView {
        command: "cargo test".to_owned(),
        exit_code: Some(1),
        duration_ms: None,
    });
    lines[1] = line(101, "at src/main.rs:12");
    lines[1].links = vec![TerminalLink {
        column: 3,
        cells: 14,
        target: "src/main.rs".to_owned(),
        kind: TerminalLinkKind::Path,
        line: Some(12),
    }];
    lines[2] = line(102, "$ git commit");
    let send = TerminalsAct::Send {
        view: VIEW,
        of: TerminalCaptureOf::Screen,
    };
    let off = || Offer::Hidden;
    Shell {
        screen: TerminalScreenView {
            view: VIEW,
            state: TerminalState::Live,
            cols: 40,
            rows: 10,
            cursor: Some(TerminalCursorView {
                column: 12,
                line: 2,
                shape: TerminalCursorShape::Block,
                blinking: false,
            }),
            title: String::new(),
            alt_screen: false,
            mouse: false,
            password: false,
            sized: TerminalSized::Here,
            views: 1,
            scrollback: 100,
            history: Vec::new(),
            keys: Vec::new(),
            control: TerminalControlKey::Off,
            unsent: false,
            cursor_room: None,
            keyboard: true,
            paste: None,
            held: None,
            end: off(),
            ending: None,
            rename: off(),
            send_screen: Offer::Ready(Act::Terminals(chat(), send)),
            new: off(),
            try_again: off(),
            close: off(),
        },
        lines,
        menus: Vec::new(),
        typed: Typing::Here,
        size: 12.0,
        resizes: true,
        heard: Vec::new(),
        did: Vec::new(),
    }
}

impl App for Shell {
    type Action = Do;
    type Effect = ();

    fn step(&mut self, action: Do) -> Vec<()> {
        match action {
            Do::Core(DeskIntent::Act(Act::Terminals(_, act))) => self.heard.push(act),
            other => self.did.push(other),
        }
        Vec::new()
    }

    fn screen(&self, around: &Around) -> El<Do> {
        let lines = self.lines.iter().cloned().map(Shared::new);
        let grid = Grid {
            chat: chat(),
            screen: self.screen.clone(),
            lines: Shared::new(lines.collect()),
            size: self.size,
            resizes: self.resizes,
            gutter: GUTTER,
            ground: CONTENT,
            dark: around.dark,
            typed: self.typed,
        };
        let cause = (self.typed == Typing::Here).then_some(1);
        slot("terminal", grid).name("Terminal").takes_keys(cause)
    }

    fn menus(&self) -> Vec<Item<Do>> {
        self.menus.clone()
    }

    fn carry_out(&mut self, (): (), _: &dyn Window) {}
}

struct Asked(std::cell::RefCell<Vec<Ask>>);

impl Window for Asked {
    fn ask(&self, ask: Ask) {
        self.0.borrow_mut().push(ask);
    }
}

struct Here {
    turns: Turns<Shell>,
    asked: Rc<Asked>,
    now: Time,
    mac: bool,
}

/// How large a cell is at the size the tests draw it.
const CELL: Point = point(7.2, 17.0);

fn open(shell: Shell, mac: bool) -> Here {
    let asked = Rc::new(Asked(Default::default()));
    let turns = Turns::new(shell, theme());
    turns.in_window(&(asked.clone() as Rc<dyn Window>));
    let mut here = Here {
        turns,
        asked,
        now: Time::ZERO,
        mac,
    };
    here.sized(400, 10 * 17 + 16);
    here
}

impl Here {
    fn sized(&mut self, width: u32, height: u32) {
        let around = Around {
            width,
            height,
            scale: 1.0,
            active: true,
            command: self.mac,
            buttons: [0.0; 2],
            dark: false,
            more_contrast: false,
            reduced_motion: false,
            scroll_bars: ScrollBars::Overlay,
            bounce: Bounce::default(),
            phone: Phone::NONE,
        };
        self.turns.around(around, self.now);
        self.turns.frame(self.now);
        self.turns.wants();
    }

    /// What the core was told since it was last asked.
    fn heard(&self) -> Vec<TerminalsAct> {
        self.turns.wants();
        let taken = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let to = taken.clone();
        let take = move |shell: &mut Shell| {
            to.replace(std::mem::take(&mut shell.heard));
            Vec::new()
        };
        self.turns.raise(take, self.now);
        taken.take()
    }

    fn change(&self, change: impl FnOnce(&mut Shell) + 'static) {
        let step = |shell: &mut Shell| {
            change(shell);
            Vec::new()
        };
        self.turns.raise(step, self.now);
    }

    fn types(&self, words: &str) {
        let field = self.turns.typing().expect("it is typed in");
        field.replace(None, words);
    }

    fn press(&self, key: Key, held: Modifiers) {
        self.turns.input(
            Input::Key(KeyPress {
                key,
                modifiers: held,
                repeat: false,
            }),
            self.now,
        );
    }

    fn mouse(&self, at: Point, clicks: u32, held: Modifiers) -> Press {
        Press {
            at,
            button: Button::Main,
            clicks,
            modifiers: held,
        }
    }

    fn down(&self, at: Point, clicks: u32, held: Modifiers) {
        self.turns.input(Input::Moved(at), self.now);
        let press = self.mouse(at, clicks, held);
        self.turns.input(Input::Down(press), self.now);
    }

    fn up(&self, at: Point) {
        let press = self.mouse(at, 1, Modifiers::default());
        self.turns.input(Input::Up(press), self.now);
    }

    fn click(&self, at: Point) {
        self.down(at, 1, Modifiers::default());
        self.up(at);
    }

    fn wheel(&self, rows: f32) {
        let scroll = Scroll {
            at: cell(3, 3),
            by: point(0.0, rows * CELL.y),
            how: Scrolling::Wheel,
        };
        self.turns.input(Input::Scroll(scroll), self.now);
    }

    fn copies(&self) -> Option<TerminalSelection> {
        self.menu_edit(Edit::Copy);
        self.heard().into_iter().find_map(|act| match act {
            TerminalsAct::Copy {
                of: TerminalCopyOf::Selection { selection },
                ..
            } => Some(selection),
            _ => None,
        })
    }

    /// As the menu bar gives it.
    fn menu_edit(&self, edit: Edit) {
        let items = self.turns.wants().menus;
        let number = items.iter().find_map(|item| match item {
            MenuItem::Item {
                number, edit: its, ..
            } if *its == Some(edit) => Some(*number),
            _ => None,
        });
        let number = number.expect("the menus have it");
        self.turns.input(Input::Chosen(number), self.now);
    }

    /// The names in the menu that was asked for last.
    fn menu(&self) -> Vec<String> {
        let asked = self.asked.0.borrow_mut().pop();
        let Some(Ask::Menu { items, .. }) = asked else {
            panic!("no menu: {asked:?}");
        };
        let names = items.into_iter().filter_map(|item| match item {
            MenuItem::Item { name, .. } => Some(name),
            _ => None,
        });
        names.collect()
    }
}

/// The middle of a cell on the screen.
fn cell(column: u32, line: u32) -> Point {
    point(
        GUTTER + (column as f32 + 0.5) * CELL.x,
        (line as f32 + 0.5) * CELL.y,
    )
}

fn edits() -> Vec<Item<Do>> {
    let item = |edit| Item::Edit {
        name: format!("{edit:?}"),
        edit,
        on: true,
        shortcut: None,
    };
    vec![item(Edit::Copy), item(Edit::Paste), item(Edit::SelectAll)]
}

const CONTROL: Modifiers = Modifiers {
    shift: false,
    control: true,
    alt: false,
    command: false,
};
const COMMAND: Modifiers = Modifiers {
    shift: false,
    control: false,
    alt: false,
    command: true,
};

fn text(text: &str) -> TerminalsAct {
    let press = TerminalKeyPress::Text {
        text: text.to_owned(),
    };
    TerminalsAct::Key { view: VIEW, press }
}

fn chord(character: &str, held: Modifiers) -> TerminalsAct {
    let press = TerminalKeyPress::Chord {
        character: character.to_owned(),
        shift: held.shift,
        control: held.control,
        alt: held.alt,
        command: false,
    };
    TerminalsAct::Key { view: VIEW, press }
}

fn at(row: u64, column: u32) -> TerminalPoint {
    TerminalPoint { row, column }
}

#[test]
fn the_shell_is_as_large_as_the_room_and_is_told_who_has_the_keys() {
    let mut here = open(shell(), true);
    let sized = |cols, rows| TerminalsAct::Sized {
        view: VIEW,
        cols,
        rows,
    };
    let heard = here.heard();
    // 400 across less a gutter at each side.
    assert!(heard.contains(&sized(51, 10)), "{heard:?}");
    let focus = TerminalsAct::Focus {
        view: VIEW,
        focused: true,
    };
    assert!(heard.contains(&focus), "{heard:?}");
    here.sized(400, 10 * 17 + 16);
    assert_eq!(here.heard(), []);
    here.sized(400, 5 * 17 + 16);
    assert_eq!(here.heard(), [sized(51, 5)]);
}

#[test]
fn a_shell_is_resized_once_the_fingers_that_size_its_letters_lift() {
    let mut here = open(shell(), false);
    here.heard();
    for size in [14.0, 18.0, 24.0] {
        here.change(move |shell| (shell.size, shell.resizes) = (size, false));
        here.sized(400, 10 * 17 + 16);
        assert_eq!(here.heard(), []);
    }
    here.change(|shell| shell.resizes = true);
    here.sized(400, 10 * 17 + 16);
    let heard = here.heard();
    assert!(
        matches!(
            heard[..],
            [TerminalsAct::Sized {
                cols: 25,
                rows: 5,
                ..
            }]
        ),
        "{heard:?}"
    );
}

#[test]
fn what_is_typed_goes_once_and_in_order_and_what_is_composed_when_it_is_finished() {
    let here = open(shell(), true);
    here.heard();
    here.types("l");
    here.types("s");
    here.press(Key::Enter, Modifiers::default());
    let enter = TerminalKeyPress::Named {
        key: TerminalNamedKey::Enter,
        shift: false,
        control: false,
        alt: false,
        command: false,
    };
    let enter = TerminalsAct::Key {
        view: VIEW,
        press: enter,
    };
    assert_eq!(here.heard(), [text("ls"), enter]);
    let field = here.turns.typing().unwrap();
    field.compose(None, "に", 1..1);
    assert_eq!(here.heard(), []);
    assert_eq!(field.composing(), Some(0..1));
    field.compose(None, "にほ", 2..2);
    field.replace(None, "日本");
    assert_eq!(here.heard(), [text("日本")]);
    assert_eq!((field.composing(), field.len()), (None, 0));
    // One word done as the next begins, as Korean is written.
    field.compose(None, "가", 1..1);
    field.replace(None, "가");
    field.compose(None, "ㄴ", 1..1);
    assert_eq!(here.heard(), [text("가")]);
    field.finish();
    assert_eq!(here.heard(), [text("ㄴ")]);
}

fn with_shortcut(key: Key, held: Modifiers) -> Shell {
    let menus = vec![
        Item::new("Close", Offered::Ready(Do::Report)).keys(Some(Shortcut {
            key,
            modifiers: held,
        })),
    ];
    Shell { menus, ..shell() }
}

#[test]
fn control_is_the_shells_and_command_the_apps() {
    for (mac, held) in [(true, COMMAND), (false, CONTROL)] {
        let here = open(with_shortcut(Key::Char('w'), held), mac);
        here.heard();
        here.press(Key::Char('w'), CONTROL);
        assert_eq!(here.heard(), [chord("w", CONTROL)], "mac: {mac}");
        let app_has_it = here.turns.look(|shell, _| !shell.did.is_empty());
        assert!(!app_has_it);
        here.press(Key::Char('w'), COMMAND);
        assert_eq!(here.heard(), [], "mac: {mac}");
        let app_has_it = here.turns.look(|shell, _| !shell.did.is_empty());
        assert_eq!(app_has_it, mac);
    }
    // But for those no shell has a use for.
    let here = open(with_shortcut(Key::Char('`'), CONTROL), false);
    here.heard();
    here.press(Key::Char('`'), CONTROL);
    assert_eq!(here.heard(), []);
    assert!(here.turns.look(|shell, _| !shell.did.is_empty()));
}

#[test]
fn clearing_copying_and_pasting_have_keys_on_both_systems() {
    let clears = chord("l", CONTROL);
    let here = open(shell(), true);
    here.heard();
    here.press(Key::Char('k'), COMMAND);
    assert_eq!(here.heard(), std::slice::from_ref(&clears));
    let here = open(shell(), false);
    here.heard();
    let both = Modifiers {
        shift: true,
        ..CONTROL
    };
    here.press(Key::Char('k'), both);
    assert_eq!(here.heard(), [clears]);
    here.press(Key::Char('v'), both);
    assert_eq!(here.asked.0.borrow_mut().pop(), Some(Ask::Paste));
    let clip = Clip {
        text: Some("make\nmake install".to_owned()),
        ..Clip::default()
    };
    here.turns.input(Input::Pasted(clip), here.now);
    let paste = TerminalsAct::Paste {
        view: VIEW,
        text: "make\nmake install".to_owned(),
    };
    assert_eq!(here.heard(), [paste]);
    here.press(Key::Char('a'), both);
    here.press(Key::Char('c'), both);
    let of = TerminalCopyOf::Selection {
        selection: TerminalSelection {
            start: at(0, 0),
            end: at(109, 39),
        },
    };
    assert_eq!(here.heard(), [TerminalsAct::Copy { view: VIEW, of }]);
}

#[test]
fn the_wheel_goes_back_through_the_history_and_typing_returns() {
    let here = open(shell(), true);
    here.heard();
    here.wheel(2.4);
    let read = |first| TerminalsAct::Read {
        view: VIEW,
        first,
        count: 10,
    };
    assert_eq!(here.heard(), [read(98)]);
    here.wheel(0.6);
    assert_eq!(here.heard(), [read(97)]);
    // A click there is no place in what is being typed.
    here.click(cell(4, 5));
    assert_eq!(here.heard(), []);
    here.types("q");
    here.heard();
    here.click(cell(4, 2));
    let tap = TerminalsAct::Tap {
        view: VIEW,
        line: 2,
        column: 4,
    };
    assert_eq!(here.heard(), [tap]);
    here.wheel(-3.0);
    assert_eq!(here.heard(), [], "nothing is below the screen");
}

#[test]
fn the_wheel_is_for_a_program_that_has_the_whole_screen() {
    let mut full = shell();
    full.screen.alt_screen = true;
    let here = open(full, true);
    here.heard();
    here.wheel(2.0);
    let wheel = TerminalsAct::Wheel {
        view: VIEW,
        up: true,
        line: 3,
        column: 3,
    };
    assert_eq!(here.heard(), [wheel.clone(), wheel]);
}

#[test]
fn a_drag_selects_and_past_an_edge_goes_on_through_the_history() {
    let mut here = open(
        Shell {
            menus: edits(),
            ..shell()
        },
        true,
    );
    here.heard();
    assert_eq!(here.copies(), None);
    here.down(cell(2, 1), 1, Modifiers::default());
    here.turns.input(Input::Moved(cell(5, 2)), here.now);
    here.up(cell(5, 2));
    let selection = TerminalSelection {
        start: at(101, 2),
        end: at(102, 5),
    };
    assert_eq!(here.copies(), Some(selection));
    // The press that lets it go moves no cursor.
    here.click(cell(3, 2));
    assert_eq!(here.heard(), []);
    assert_eq!(here.copies(), None);
    here.down(cell(2, 1), 1, Modifiers::default());
    here.turns.input(Input::Moved(point(60.0, -20.0)), here.now);
    for _ in 0..3 {
        here.now += Time::from_millis(60);
        here.turns.frame(here.now);
        here.turns.wants();
    }
    here.up(point(60.0, -20.0));
    let copied = here.copies().expect("it is selected");
    assert_eq!((copied.start, copied.end.row), (at(101, 2), 97));
}

#[test]
fn a_double_click_selects_the_word_the_core_finds() {
    let here = open(
        Shell {
            menus: edits(),
            ..shell()
        },
        true,
    );
    here.heard();
    here.down(cell(4, 0), 2, Modifiers::default());
    here.up(cell(4, 0));
    let hold = TerminalsAct::Hold {
        view: VIEW,
        at: at(100, 4),
    };
    assert_eq!(here.heard(), [hold]);
    let word = TerminalSelection {
        start: at(100, 2),
        end: at(100, 6),
    };
    here.change(move |shell| {
        shell.screen.held = Some(TerminalHeld {
            at: at(100, 4),
            word: Some(word),
        });
    });
    assert_eq!(here.copies(), Some(word));
    here.down(cell(4, 0), 3, Modifiers::default());
    here.up(cell(4, 0));
    let line = TerminalSelection {
        start: at(100, 0),
        end: at(100, 39),
    };
    assert_eq!(here.copies(), Some(line));
}

#[test]
fn a_drag_from_a_double_click_keeps_the_word_whole_either_way() {
    let menus = edits();
    let here = open(Shell { menus, ..shell() }, true);
    here.down(cell(4, 0), 2, Modifiers::default());
    let word = TerminalSelection {
        start: at(100, 2),
        end: at(100, 6),
    };
    here.change(move |shell| {
        shell.screen.held = Some(TerminalHeld {
            at: at(100, 4),
            word: Some(word),
        });
    });
    for (to, start, end) in [(9, 2, 9), (5, 2, 6), (0, 6, 0)] {
        here.turns.input(Input::Moved(cell(to, 0)), here.now);
        let (start, end) = (at(100, start), at(100, end));
        assert_eq!(here.copies(), Some(TerminalSelection { start, end }));
    }
}

#[test]
fn a_link_is_opened_with_the_shortcut_key_held() {
    for (mac, held) in [(true, COMMAND), (false, CONTROL)] {
        let here = open(shell(), mac);
        here.heard();
        let on = cell(5, 1);
        here.turns.input(Input::Moved(on), here.now);
        assert_eq!(here.turns.wants().cursor, Cursor::Text);
        here.turns.input(Input::Modifiers(held), here.now);
        assert_eq!(here.turns.wants().cursor, Cursor::Hand);
        here.down(on, 1, held);
        here.up(on);
        let heard = here.heard();
        let [TerminalsAct::OpenLink { link, .. }] = &heard[..] else {
            panic!("a link opens: {heard:?}");
        };
        assert_eq!((&*link.target, link.line), ("src/main.rs", Some(12)));
        here.turns.input(Input::Moved(cell(30, 1)), here.now);
        assert_eq!(here.turns.wants().cursor, Cursor::Text);
    }
}

#[test]
fn a_command_and_what_it_printed_can_be_copied_or_sent() {
    let here = open(shell(), true);
    // Its mark.
    here.click(point(8.0, 8.0));
    assert_eq!(here.menu(), ["Copy Command", "Copy Output", "Send to Chat"]);
    let second = |at| {
        here.turns.input(Input::Moved(at), here.now);
        let press = Press {
            button: Button::Second,
            ..here.mouse(at, 1, Modifiers::default())
        };
        here.turns.input(Input::Down(press), here.now);
        here.menu()
    };
    assert_eq!(
        second(cell(4, 1)),
        [
            "Open File",
            "cargo test",
            "Copy Command",
            "Copy Output",
            "Send to Chat",
            "Paste",
            "Send Screen to Chat",
            "Clear",
        ]
    );
    here.down(cell(2, 1), 3, Modifiers::default());
    here.up(cell(2, 1));
    assert_eq!(
        second(cell(30, 2)),
        [
            "Copy",
            "Send Selected Lines to Chat",
            "Paste",
            "Send Screen to Chat",
            "Clear",
        ]
    );
    // With nowhere to send it nothing is said of sending.
    here.change(|shell| shell.screen.send_screen = Offer::Hidden);
    assert_eq!(second(cell(30, 2)), ["Copy", "Paste", "Clear"]);
}

#[test]
fn a_finger_takes_a_word_opens_a_link_and_leaves_the_typing_to_another_view() {
    let now = |now| Typing::Beside { now };
    let mut here = open(
        Shell {
            typed: now(true),
            ..shell()
        },
        false,
    );
    let focus = |focused| TerminalsAct::Focus {
        view: VIEW,
        focused,
    };
    assert!(here.heard().contains(&focus(true)));
    assert!(here.turns.typing().is_none());
    here.change(move |shell| shell.typed = now(false));
    here.turns.frame(here.now);
    assert_eq!(here.heard(), [focus(false)]);

    let touch = |here: &Here, how, at| {
        let when = here.now;
        here.turns
            .input(Input::Touch(Touch { at, when, how }), here.now);
    };
    let on = cell(5, 1);
    touch(&here, Touching::Down, on);
    touch(&here, Touching::Up, on);
    assert!(matches!(here.heard()[..], [TerminalsAct::OpenLink { .. }]));

    let holds = |here: &mut Here, on| {
        touch(here, Touching::Down, on);
        here.now += Time::from_millis(600);
        here.turns.frame(here.now);
        here.now += Time::from_millis(16);
        here.turns.frame(here.now);
    };
    let found = |here: &Here, at, word| {
        here.change(move |shell| shell.screen.held = Some(TerminalHeld { at, word }));
    };
    let choose = |here: &Here, items: &[MenuItem], wanted: &str| {
        let number = items.iter().find_map(|item| match item {
            MenuItem::Item { number, name, .. } if name == wanted => Some(*number),
            _ => None,
        });
        let number = number.expect("it is in the menu");
        here.turns.input(Input::Chosen(number), here.now);
    };

    let on = cell(4, 0);
    holds(&mut here, on);
    let hold = TerminalsAct::Hold {
        view: VIEW,
        at: at(100, 4),
    };
    assert_eq!(here.heard(), [hold]);
    let word = TerminalSelection {
        start: at(100, 2),
        end: at(100, 6),
    };
    found(&here, at(100, 4), Some(word));
    touch(&here, Touching::Up, on);
    assert!(here.asked.0.borrow().is_empty(), "it is beside the words");
    assert!(here.turns.wants().over_words.is_some());

    // Its last end goes three cells on, whatever part of a cell that is short.
    let grips = here.turns.wants().grips;
    let from = grips[1].centre();
    let by = cell(9, 0) - cell(6, 0);
    touch(&here, Touching::Down, from);
    touch(&here, Touching::Moved, from + by * 0.5);
    touch(&here, Touching::Moved, from + by * 0.9);
    touch(&here, Touching::Up, from + by * 0.9);
    let menu = here.turns.wants().over_words.expect("it was let go");
    choose(&here, &menu.items, "Copy");
    let of = TerminalCopyOf::Selection {
        selection: TerminalSelection {
            end: at(100, 9),
            ..word
        },
    };
    assert_eq!(here.heard(), [TerminalsAct::Copy { view: VIEW, of }]);
    assert!(here.turns.wants().over_words.is_none());

    // The same word again, of which the core has no news.
    holds(&mut here, on);
    touch(&here, Touching::Up, on);
    let menu = here.turns.wants().over_words.expect("it is selected");
    choose(&here, &menu.items, "Copy");
    let of = TerminalCopyOf::Selection { selection: word };
    let copy = TerminalsAct::Copy { view: VIEW, of };
    assert_eq!(here.heard().last(), Some(&copy));

    // Pasting is beside the words too, though another view has the keyboard.
    let pastes = |here: &Here, items: &[MenuItem]| {
        choose(here, items, "Paste");
        assert_eq!(here.asked.0.borrow_mut().pop(), Some(Ask::Paste));
        let clip = Clip {
            text: Some("make".to_owned()),
            ..Clip::default()
        };
        here.turns.input(Input::Pasted(clip), here.now);
        let text = "make".to_owned();
        let paste = TerminalsAct::Paste { view: VIEW, text };
        assert_eq!(here.heard().last(), Some(&paste));
    };
    holds(&mut here, on);
    touch(&here, Touching::Up, on);
    let menu = here.turns.wants().over_words.expect("it is selected");
    pastes(&here, &menu.items);
    assert!(here.turns.wants().over_words.is_none());

    // Where there is no word it is what can be done with the terminal.
    let on = cell(5, 0);
    holds(&mut here, on);
    here.heard();
    found(&here, at(100, 5), None);
    touch(&here, Touching::Up, on);
    let asked = here.asked.0.borrow_mut().pop();
    let Some(Ask::Menu { items, .. }) = asked else {
        panic!("no menu: {asked:?}");
    };
    pastes(&here, &items);

    // A command's mark is as wide as a finger needs.
    here.now += Time::from_millis(600);
    let on = point(24.0, 8.0);
    touch(&here, Touching::Down, on);
    touch(&here, Touching::Up, on);
    let asked = here.asked.0.borrow_mut().pop();
    let Some(Ask::Menu { items, .. }) = asked else {
        panic!("no menu: {asked:?}");
    };
    choose(&here, &items, "Copy Output");
    let of = TerminalCopyOf::Output { row: 100 };
    let copy = TerminalsAct::Copy { view: VIEW, of };
    assert_eq!(here.heard().last(), Some(&copy));

    // A prompt nothing was run at has no mark to press.
    here.change(|shell| {
        let mark = shell.lines[0].mark.as_mut();
        mark.expect("it is marked").command.clear();
    });
    here.now += Time::from_millis(600);
    touch(&here, Touching::Down, on);
    touch(&here, Touching::Up, on);
    assert!(here.asked.0.borrow().is_empty());
}

#[test]
fn a_tap_at_the_cursor_offers_to_paste_what_is_on_the_clipboard() {
    let now = |now| Typing::Beside { now };
    let typed = now(false);
    let mut here = open(Shell { typed, ..shell() }, false);
    // Answers what the terminal asks of the clipboard, and says whether it did.
    let tap = |here: &mut Here, on, can| {
        here.now += Time::from_millis(1000);
        for how in [Touching::Down, Touching::Up] {
            let (at, when) = (on, here.now);
            here.turns
                .input(Input::Touch(Touch { at, when, how }), here.now);
        }
        let asked = here.asked.0.borrow_mut().pop();
        if asked == Some(Ask::CanPaste) {
            here.turns.input(Input::CanPaste(can), here.now);
        }
        here.turns.frame(here.now);
        asked.is_some()
    };
    let offered = |here: &Here| here.turns.wants().over_words;
    let cursor = cell(12, 2);

    assert!(!tap(&mut here, cursor, true), "it brings the keyboard");
    here.change(move |shell| shell.typed = now(true));
    here.turns.frame(here.now);
    assert!(tap(&mut here, cursor, false));
    assert_eq!(offered(&here), None, "there is nothing to paste");

    // At the cursor, after it, and in the empty room under it.
    for on in [cursor, cell(30, 2), cell(5, 7)] {
        assert!(tap(&mut here, on, true));
        let menu = offered(&here).expect("it is offered");
        assert!(menu.of.rect.distance(cursor) < CELL.y, "at the cursor");
        assert!(here.turns.wants().grips.is_empty(), "nothing is selected");
        // Another tap is to be rid of it.
        assert!(!tap(&mut here, on, true));
        assert_eq!(offered(&here), None);
    }

    // So is one that the system took it away for first, and none later.
    assert!(tap(&mut here, cursor, true));
    here.now += Time::from_millis(1000);
    here.turns.input(Input::MenuClosed, here.now);
    assert_eq!(offered(&here), None);
    here.now -= Time::from_millis(900);
    assert!(!tap(&mut here, cursor, true));
    assert!(tap(&mut here, cursor, true));

    let menu = offered(&here).expect("it is offered");
    let [MenuItem::Item { number, name, .. }] = &menu.items[..] else {
        panic!("one thing to do: {menu:?}");
    };
    assert_eq!(name, "Paste");
    here.heard();
    here.turns.input(Input::Chosen(*number), here.now);
    assert_eq!(here.asked.0.borrow_mut().pop(), Some(Ask::Paste));
    let text = "make".to_owned();
    let clip = Clip {
        text: Some(text.clone()),
        ..Clip::default()
    };
    here.turns.input(Input::Pasted(clip), here.now);
    assert_eq!(here.heard(), [TerminalsAct::Paste { view: VIEW, text }]);
    assert_eq!(offered(&here), None);

    // What is typed takes it away.
    assert!(tap(&mut here, cursor, true));
    here.change(|shell| {
        let cursor = shell.screen.cursor.as_mut();
        cursor.expect("it shows").column += 1;
    });
    here.turns.frame(here.now);
    assert_eq!(offered(&here), None);

    // Elsewhere a tap is for what is there, and moves the cursor.
    let moves = |here: &mut Here, on| {
        here.heard();
        assert!(!tap(here, on, true));
        assert!(matches!(here.heard()[..], [TerminalsAct::Tap { .. }]));
    };
    moves(&mut here, cell(30, 1));
    here.change(|shell| {
        shell.screen.cursor_room = Some(CursorRoom {
            before: 3,
            after: 4,
        });
    });
    moves(&mut here, cell(20, 2));
    // A program that fills the screen says nothing of where one types.
    here.change(|shell| shell.screen.alt_screen = true);
    moves(&mut here, cell(13, 2));
}

#[test]
fn what_another_view_types_brings_the_reader_back_to_the_screen() {
    let typed = Typing::Beside { now: true };
    let here = open(Shell { typed, ..shell() }, false);
    here.wheel(3.0);
    here.change(|shell| shell.screen.history = (97..100).map(|at| line(at, "old")).collect());
    let (value, _) = here.told();
    assert!(value.starts_with("old"), "{value}");
    here.change(|shell| shell.screen.history.clear());
    assert!(here.told().0.starts_with("$ cargo"));
}

#[test]
fn the_cursor_blinks_only_while_it_has_the_keys_and_the_program_asks() {
    let mut blinking = shell();
    if let Some(cursor) = &mut blinking.screen.cursor {
        cursor.blinking = true;
    }
    let mut here = open(blinking, true);
    let on = here.turns.frame(here.now);
    here.now += Time::from_millis(600);
    let off = here.turns.frame(here.now);
    assert_ne!(on, off);
    here.now += Time::from_millis(550);
    assert_eq!(here.turns.frame(here.now), on);
    let steady = open(shell(), true);
    let frame = steady.turns.wants().frame;
    assert_eq!(frame, None, "nothing moves");
}

/// The terminals of a chat with this one on screen.
fn beside(screen: TerminalScreenView) -> TerminalsView {
    let shell = TerminalItem {
        id: "1".to_owned(),
        name: "amux".to_owned(),
        state: TerminalRunState::Prompt,
        command: String::new(),
        exit_code: None,
        last_line: String::new(),
        cwd: "/Users/ada/src/amux".to_owned(),
        views: 1,
        running_since_ms: 0,
        used_at_ms: 0,
        tab: Some(VIEW),
        show: Offer::Hidden,
    };
    TerminalsView {
        open: Offer::Hidden,
        new: ready(TerminalsAct::New),
        shells: Vec::new(),
        tabs: vec![TerminalTab {
            view: VIEW,
            shell: Some(shell),
            state: screen.state.clone(),
            close: Offer::Hidden,
        }],
        screen: Some(screen),
        problem: None,
        dismiss: ready(TerminalsAct::Dismiss),
        naming: None,
    }
}

fn ready(act: TerminalsAct) -> Offer {
    Offer::Ready(Act::Terminals(chat(), act))
}

/// The words on screen, and the names of what can be pressed.
fn says(screen: El<Do>) -> String {
    let mut ui = gui::ui::Ui::new(theme());
    ui.around(Around {
        width: 500,
        height: 300,
        scale: 1.0,
        buttons: [0.0; 2],
        dark: false,
        more_contrast: false,
        reduced_motion: false,
        scroll_bars: ScrollBars::Overlay,
        bounce: Bounce::default(),
        active: true,
        command: true,
        phone: Phone::NONE,
    });
    ui.show(screen, Time::ZERO);
    ui.level(Time::ZERO);
    ui.in_words()
}

fn pane_of(terminals: &TerminalsView, lines: Vec<TerminalLine>) -> El<Do> {
    let lines = lines.into_iter().map(Shared::new).collect();
    super::pane(&super::Look {
        chat: &chat(),
        view: VIEW,
        terminals,
        lines: &Shared::new(lines),
        keys: None,
        code_size: 14.0,
        dark: false,
        mac: true,
    })
}

#[track_caller]
fn has(said: &str, wanted: &[&str]) {
    for words in wanted {
        assert!(said.contains(words), "no {words:?} in\n{said}");
    }
}

#[test]
fn a_terminal_says_where_it_is_and_what_became_of_what_was_typed() {
    let Shell { screen, lines, .. } = shell();
    let said = |screen: TerminalScreenView| says(pane_of(&beside(screen), lines.clone()));
    has(
        &said(screen.clone()),
        &["~/src/amux", "\"More\"", "\"Terminal\""],
    );
    assert!(!said(screen.clone()).contains("another device"));
    let shared = TerminalScreenView {
        views: 2,
        ..screen.clone()
    };
    has(&said(shared), &["Open on another device too"]);
    let unsent = TerminalScreenView {
        unsent: true,
        ..screen.clone()
    };
    has(&said(unsent), &["What you typed wasn’t sent"]);
    let lost = TerminalScreenView {
        state: TerminalState::Lost,
        ..screen
    };
    has(&said(lost), &["Reconnecting…"]);
}

#[test]
fn a_terminal_with_nothing_to_show_says_that_it_comes_or_why_it_does_not() {
    let screen = shell().screen;
    let said = |state, try_again| {
        let screen = TerminalScreenView {
            state,
            try_again,
            ..screen.clone()
        };
        says(pane_of(&beside(screen), Vec::new()))
    };
    let making = said(TerminalState::Making, Offer::Hidden);
    has(&making, &["Starting the terminal"]);
    let coming = said(TerminalState::Coming, Offer::Hidden);
    has(&coming, &["Loading the terminal"]);
    for (why, words) in [
        (
            TerminalProblem::Unreachable,
            "The device couldn’t be reached in time.",
        ),
        (
            TerminalProblem::NotOffered,
            "This device doesn’t run terminals.",
        ),
        (
            TerminalProblem::Ended,
            "The device no longer has this terminal.",
        ),
        (
            TerminalProblem::Said("fork: too many processes".to_owned()),
            "fork: too many processes",
        ),
    ] {
        let again = ready(TerminalsAct::TryAgain { view: VIEW });
        let failed = said(TerminalState::Failed { why }, again);
        has(&failed, &[words, "Button \"Try Again\""]);
    }
}

#[test]
fn a_terminal_sized_elsewhere_ended_or_in_trouble_says_so_with_what_to_do() {
    let Shell { screen, lines, .. } = shell();
    let said = |terminals: &TerminalsView| says(pane_of(terminals, lines.clone()));
    for (device, words) in [
        ("build-box", "Sized for build-box"),
        ("", "Sized for another window"),
    ] {
        let sized = TerminalSized::For {
            device: device.to_owned(),
            take: ready(TerminalsAct::Raise { view: VIEW }),
        };
        let elsewhere = beside(TerminalScreenView {
            sized,
            ..screen.clone()
        });
        has(&said(&elsewhere), &[words, "Button \"Use This Window\""]);
    }
    for (exit_code, words) in [
        (Some(0), "\"Ended\""),
        (None, "\"Ended\""),
        (Some(2), "Ended with exit 2"),
    ] {
        let ended = beside(TerminalScreenView {
            state: TerminalState::Ended { exit_code },
            new: ready(TerminalsAct::New),
            ..screen.clone()
        });
        has(&said(&ended), &[words, "Button \"New Terminal\""]);
    }
    for (did, words) in [
        (TerminalsDid::Send, "Couldn’t send it to the chat"),
        (TerminalsDid::Copy, "Couldn’t copy it"),
        (TerminalsDid::End, "Couldn’t end the terminal"),
        (TerminalsDid::Rename, "Couldn’t rename the terminal"),
    ] {
        let why = TerminalProblem::Unreadable;
        let trouble = TerminalsView {
            problem: Some(TerminalsProblem { did, why }),
            ..beside(screen.clone())
        };
        let words = format!("{words}: Not all of it could be read in time.");
        has(&said(&trouble), &[&words, "Button \"Dismiss\""]);
    }
}

#[test]
fn pasting_ending_and_naming_ask_over_the_window() {
    let screen = shell().screen;
    let asked = |terminals: &TerminalsView| {
        let (away, shown) = super::asks(&chat(), terminals, None).expect("it asks");
        (away.clone(), says(shown))
    };
    let keep = ready(TerminalsAct::KeepPaste { view: VIEW });
    let paste = beside(TerminalScreenView {
        paste: Some(PasteAsk {
            lines: 3,
            paste: ready(TerminalsAct::PasteAnyway { view: VIEW }),
            keep: keep.clone(),
        }),
        ..screen.clone()
    });
    let (away, said) = asked(&paste);
    assert_eq!(away, keep);
    has(
        &said,
        &[
            "Paste 3 lines?",
            "Each line runs as a command as soon as it is pasted.",
            "Button \"Paste\"",
            "Button \"Cancel\"",
        ],
    );
    for (command, words) in [
        ("make", "make is running, and stops with it."),
        ("", "The command running in it stops."),
    ] {
        let ends = beside(TerminalScreenView {
            ending: Some(EndAsk {
                command: command.to_owned(),
                end: ready(TerminalsAct::EndAnyway { view: VIEW }),
                keep: ready(TerminalsAct::KeepRunning { view: VIEW }),
            }),
            ..screen.clone()
        });
        let (_, said) = asked(&ends);
        has(&said, &["End Terminal?", words, "Button \"End\""]);
    }
    let names = TerminalsView {
        naming: Some(NameAsk {
            view: VIEW,
            name: Given {
                rev: 0,
                words: Shared::new(Words::plain("amux".to_owned())),
            },
            rename: ready(TerminalsAct::KeepName),
            cancel: ready(TerminalsAct::KeepName),
        }),
        ..beside(screen.clone())
    };
    let (_, said) = asked(&names);
    has(&said, &["Rename Terminal", "\"Name\"", "Button \"Rename\""]);
    assert!(super::asks(&chat(), &beside(screen), None).is_none());
}

#[test]
fn return_neither_pastes_nor_ends_a_running_terminal() {
    let goes_on = |screen: TerminalScreenView| {
        let (_, shown) = super::asks(&chat(), &beside(screen), None).expect("it asks");
        let mut ui = gui::ui::Ui::new(theme());
        ui.show(shown, Time::ZERO);
        ui.level(Time::ZERO);
        let enter = KeyPress {
            key: Key::Enter,
            modifiers: Modifiers::default(),
            repeat: false,
        };
        let did = ui.input(Input::Key(enter), Time::ZERO).actions;
        did.contains(&Act::Terminals(chat(), TerminalsAct::PasteAnyway { view: VIEW }).into())
    };
    let (yes, no) = (
        ready(TerminalsAct::PasteAnyway { view: VIEW }),
        ready(TerminalsAct::KeepPaste { view: VIEW }),
    );
    let paste = Some(PasteAsk {
        lines: 3,
        paste: yes.clone(),
        keep: no.clone(),
    });
    let ending = Some(EndAsk {
        command: "make".to_owned(),
        end: yes,
        keep: no,
    });
    let screen = shell().screen;
    assert!(!goes_on(TerminalScreenView {
        paste,
        ..screen.clone()
    }));
    assert!(!goes_on(TerminalScreenView { ending, ..screen }));
}

impl Here {
    /// What a screen reader is told of the terminal, and what it can do.
    fn told(&self) -> (String, Vec<(i32, String)>) {
        let nodes = self.turns.access().nodes;
        let terminal = nodes.iter().find(|(_, it)| it.role() == Role::Terminal);
        let (_, node) = terminal.expect("it is told of");
        assert_eq!(node.label(), Some("Terminal"));
        let actions = node.custom_actions().iter();
        let actions = actions.map(|it| (it.id, it.description.to_string()));
        (
            node.value().unwrap_or_default().to_owned(),
            actions.collect(),
        )
    }

    fn asks_for(&self, action: i32) {
        let told = self.turns.access();
        let mut nodes = told.nodes.iter();
        let (id, _) = nodes
            .find(|(_, node)| node.role() == Role::Terminal)
            .expect("it is told of");
        let request = ActionRequest {
            action: Action::CustomAction,
            target_tree: told.tree_id,
            target_node: *id,
            data: Some(ActionData::CustomAction(action)),
        };
        self.turns.input(Input::Access(request), self.now);
    }
}

#[test]
fn a_screen_reader_hears_the_screen_and_can_do_what_a_pointer_can() {
    let here = open(shell(), true);
    here.heard();
    let (value, actions) = here.told();
    assert!(value.contains("$ git commit"), "{value}");
    let names: Vec<_> = actions.iter().map(|(_, name)| &**name).collect();
    let named = [
        "Send “cargo test” to Chat",
        "Copy the output of “cargo test”",
        "Open “src/main.rs”",
    ];
    assert_eq!(names, named);
    // Another command comes before the reader asks: it is about the one it
    // was offered for, and nothing once that is out of sight.
    here.change(|shell| {
        shell.lines[2].mark = Some(TerminalMarkView {
            command: "git commit".to_owned(),
            exit_code: None,
            duration_ms: None,
        });
    });
    let copy = actions[1].0;
    here.asks_for(copy);
    let of = TerminalCopyOf::Output { row: 100 };
    assert_eq!(here.heard(), [TerminalsAct::Copy { view: VIEW, of }]);
    here.change(|shell| shell.lines[0] = line(100, ""));
    here.asks_for(copy);
    assert_eq!(here.heard(), []);
}

#[test]
fn a_screen_reader_hears_what_is_in_sight_and_nothing_a_program_hides() {
    let mut shell = shell();
    shell.lines[3] = line(103, "Password: hunter2");
    let mut hidden = shell.lines[3].spans[0].clone();
    shell.lines[3].spans[0].text.truncate("Password: ".len());
    shell.lines[3].spans[0].cells = 10;
    hidden.text = "hunter2".to_owned();
    (hidden.column, hidden.cells, hidden.invisible) = (10, 7, true);
    shell.lines[3].spans.push(hidden);
    shell.screen.history = (90..100).map(|row| line(row, "earlier")).collect();
    let here = open(shell, true);
    let (value, _) = here.told();
    assert!(value.contains("Password:"), "{value}");
    assert!(!value.contains("hunter2"), "{value}");
    here.wheel(10.0);
    let (value, actions) = here.told();
    assert!(value.starts_with("earlier"), "{value}");
    assert!(!value.contains("cargo test"), "{value}");
    assert_eq!(actions, []);
}

#[test]
fn tab_is_the_shells_and_with_control_leaves_it() {
    let here = open(shell(), true);
    here.heard();
    let control = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    here.press(Key::Tab, Modifiers::default());
    assert!(matches!(here.heard()[..], [TerminalsAct::Key { .. }]));
    here.press(Key::Tab, control);
    assert!(
        !here
            .heard()
            .iter()
            .any(|act| matches!(act, TerminalsAct::Key { .. }))
    );
}

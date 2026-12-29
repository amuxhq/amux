//! Writing in a field: as a person does with keys and pointer, and as an
//! input method does behind their back.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use crate::color::Shade;
use crate::edit::{Edit, Given, Text};
use crate::el::*;
use crate::field::{Chip, Field, Look, field};
use crate::geom::{Point, Rect, point};
use crate::list::{RowId, list};
use crate::paint::{Layer, What};
use crate::tests::{AROUND, INK, say, theme};
use crate::text::{HOLE, Type};
use crate::turns::{App, Turns};
use crate::ui::Theme;
use crate::window::{
    Around, Ask, Button, Clip, Content, Drag, Input, Key, KeyPress, Keyboard, MenuItem, Modifiers,
    Press, Scroll, Scrolling, Selection, Time, Typing, Window,
};

const LOOK: Look = Look {
    set: Type::words(15.0),
    leading: 0.0,
    ink: INK,
    placeholder: Shade::hex(0x999999, 0x999999),
    caret: Shade::hex(0x0000FF, 0x0000FF),
};

const WASH: Shade = Shade::hex(0xAACCFF, 0xAACCFF);
const IDLE_WASH: Shade = Shade::hex(0xDDDDDD, 0xDDDDDD);

#[derive(Clone, Debug, PartialEq)]
enum Do {
    Typed(Edit),
    Sent,
    Listed,
    Took(Clip, Range<usize>),
    Pressed,
    Stopped,
    CaretAway(bool),
}

fn over(at: Point) -> Drag {
    Drag::Over {
        at,
        folders: false,
        words: false,
    }
}

/// An app as the core is one to a field: it holds the words, and puts words
/// of its own ahead of them.
#[derive(Default)]
struct Made {
    text: Text,
    rev: u64,
    /// How many units it put ahead of the words since a client took them.
    ahead: usize,
    heard: Vec<Edit>,
    did: Vec<Do>,
    left: bool,
    chat: u32,
    above: bool,
    lines: (usize, usize),
    chips: Vec<u64>,
    shape: Option<fn(Field<Do>) -> Field<Do>>,
    /// Its button stops while nothing is written.
    stops: bool,
    /// As wide as its words.
    hugs: bool,
    /// What is around the field answers Return.
    asks: bool,
    /// The app's asking that the field has the keyboard.
    asked: Option<u64>,
    /// A sheet with a field of its own is open over the screen.
    sheet: bool,
    /// It waits until nobody types.
    waits: bool,
    /// A long list over the field, which pages.
    history: bool,
    /// Where it knows the caret to be, if it asks.
    caret_away: Option<bool>,
}

impl Made {
    fn give(&mut self, words: &str, chips: &[u64]) {
        self.text = Text {
            words: words.to_owned(),
            chips: chips.to_vec(),
        };
        self.chips.extend(chips);
        self.chips.sort_unstable();
        self.chips.dedup();
        self.rev += 1;
    }

    fn put_ahead(&mut self, words: &str) {
        self.text.words.insert_str(0, words);
        self.ahead = words.encode_utf16().count();
        self.rev += 1;
    }
}

impl App for Made {
    type Action = Do;
    type Effect = ();

    fn step(&mut self, action: Do) -> Vec<()> {
        match action {
            Do::Typed(edit) => {
                let mut held = crate::edit::Writing::new(Given {
                    rev: 0,
                    text: self.text.clone(),
                });
                let by = if edit.rev < self.rev { self.ahead } else { 0 };
                held.select_units(Selection {
                    from: edit.range.start + by,
                    to: edit.range.end + by,
                });
                held.put(edit.with.clone());
                self.text = held.text().clone();
                self.rev += u64::from(edit.rev < self.rev);
                self.heard.push(edit);
            }
            other => {
                if let Do::CaretAway(away) = other {
                    self.caret_away = Some(away);
                }
                self.did.push(other);
            }
        }
        Vec::new()
    }

    fn screen(&self, _: &Around) -> El<Do> {
        if self.left {
            return say("gone");
        }
        let given = Given {
            rev: self.rev,
            text: self.text.clone(),
        };
        let (least, most) = self.lines;
        let mut made = field(("draft", self.chat), given, LOOK, Do::Typed)
            .placeholder("Reply")
            .lines(least.max(1), most.max(1));
        if let Some(shape) = self.shape {
            made = shape(made);
        }
        if let Some(away) = self.caret_away {
            made = made.caret_away(away, Do::CaretAway);
        }
        let chips = self.chips.iter().map(|id| Chip {
            id: *id,
            name: format!("file {id}"),
            el: layers([]).size(60.0, 15.0).name(format!("chip {id}")),
        });
        let (name, does) = match self.stops && self.text.is_empty() {
            true => ("Stop", Do::Stopped),
            false => ("Send", Do::Pressed),
        };
        let mut press = layers([say(name)]).press(Offer::Ready(does));
        if self.sheet {
            let words = Given {
                rev: 0,
                text: Text {
                    words: "Studio".into(),
                    chips: Vec::new(),
                },
            };
            let named = field("name", words, LOOK, Do::Typed).el([]).width(100.0);
            press = press.opens(Opens::Middle, Do::Sent, named);
        }
        let field = match self.hugs {
            true => made.hugs().el(chips),
            false => made.el(chips).width(200.0),
        };
        let field = field.name("field").takes_keys(self.asked);
        // Not the same thing in the same place any more.
        let field = match self.above {
            true => column([say("above"), field]),
            false => field,
        };
        let all = column([field, press]).pad(20.0).cross(Align::Start);
        let all = match self.history {
            true => {
                let rows = Rc::new((0..90).collect::<Vec<u32>>());
                let row = |row: &u32| say(&format!("row {row}"));
                let rows = list("history", rows, |row| RowId::of(row), row);
                column([rows.follows().pages().el().height(100.0), all])
            }
            false => all,
        };
        let all = match self.asks {
            true => all.keys(|press| (press.key == Key::Enter).then_some(Do::Sent)),
            false => all,
        };
        match self.waits {
            true => all.every_key(Do::Listed),
            false => all,
        }
    }

    fn carry_out(&mut self, _: (), _: &dyn Window) {}
}

/// Keeps what it is asked, and types into the field while it is.
#[derive(Default)]
struct Asked(RefCell<Vec<Ask>>);

impl Window for Asked {
    fn ask(&self, ask: Ask) {
        self.0.borrow_mut().push(ask);
    }
}

struct Hands {
    turns: Rc<Turns<Made>>,
    asked: Rc<Asked>,
    now: std::cell::Cell<Time>,
    mac: bool,
}

const NONE: Modifiers = Modifiers {
    shift: false,
    control: false,
    alt: false,
    command: false,
};
const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..NONE
};
const ALT: Modifiers = Modifiers { alt: true, ..NONE };
const CONTROL: Modifiers = Modifiers {
    control: true,
    ..NONE
};
const COMMAND: Modifiers = Modifiers {
    command: true,
    ..NONE
};

/// A field with the keyboard and these words, the caret at their end.
fn writing(words: &str, made: Made) -> Hands {
    on(words, made, true)
}

fn on(words: &str, mut made: Made, mac: bool) -> Hands {
    if !words.is_empty() {
        made.text.words = words.to_owned();
    }
    let asks = made.asks;
    let turns = Rc::new(Turns::new(
        made,
        Theme {
            wash: WASH,
            idle_wash: IDLE_WASH,
            ..theme()
        },
    ));
    let around = Around {
        command: mac,
        ..AROUND
    };
    turns.around(around, Time::ZERO);
    let asked = Rc::new(Asked::default());
    let window: Rc<dyn Window> = asked.clone();
    turns.in_window(&window);
    let hands = Hands {
        turns,
        asked,
        now: std::cell::Cell::new(Time::ZERO),
        mac,
    };
    // What takes keys itself is stopped at before the field in it.
    hands.keys(Key::Tab, NONE, 1 + usize::from(asks));
    assert!(matches!(hands.turns.wants().keyboard, Keyboard::Field(_)));
    hands
}

fn many() -> Made {
    Made {
        lines: (2, 4),
        ..Made::default()
    }
}

impl Hands {
    fn typing(&self) -> Rc<dyn Typing> {
        self.turns.typing().expect("a field has the keyboard")
    }

    /// As a window does with letters a key typed.
    fn types(&self, words: &str) -> &Self {
        for sign in words.chars() {
            self.typing().replace(None, &sign.to_string());
            self.turns.wants();
        }
        self
    }

    fn key(&self, key: Key, modifiers: Modifiers) -> &Self {
        let press = KeyPress {
            key,
            modifiers,
            repeat: false,
        };
        self.turns.input(Input::Key(press), self.now.get());
        self
    }

    fn keys(&self, key: Key, modifiers: Modifiers, times: usize) -> &Self {
        (0..times).for_each(|_| {
            self.key(key, modifiers);
        });
        self
    }

    /// The system's modifier for shortcuts.
    fn held(&self) -> Modifiers {
        if self.mac { COMMAND } else { CONTROL }
    }

    fn press(&self, at: Point, clicks: u32, modifiers: Modifiers) -> &Self {
        let press = Press {
            at,
            button: Button::Main,
            clicks,
            modifiers,
        };
        self.turns.input(Input::Down(press), self.now.get());
        self
    }

    fn lift(&self, at: Point) -> &Self {
        let press = Press {
            at,
            button: Button::Main,
            clicks: 1,
            modifiers: NONE,
        };
        self.turns.input(Input::Up(press), self.now.get());
        self
    }

    fn moves(&self, at: Point) -> &Self {
        self.turns.input(Input::Moved(at), self.now.get());
        self
    }

    fn clicks(&self, at: Point, clicks: u32) -> &Self {
        self.press(at, clicks, NONE).lift(at)
    }

    fn pastes(&self, words: &str) -> &Self {
        let clip = Clip {
            text: Some(words.to_owned()),
            ..Clip::default()
        };
        self.turns.input(Input::Pasted(clip), self.now.get());
        self
    }

    /// The middle of the letter that starts here, in units.
    fn letter(&self, at: usize) -> Point {
        self.typing().place(at..at + 1).centre()
    }

    /// What the app has, which has to be what the field has.
    fn has(&self) -> String {
        self.turns.wants();
        let theirs = self.turns.look(|made, _| made.text.words.clone());
        let ours = self.typing().words(0..usize::MAX);
        assert_eq!(ours, theirs, "the field and the app are level");
        ours
    }

    fn selected(&self) -> (usize, usize) {
        let Selection { from, to } = self.typing().selection();
        (from, to)
    }

    fn heard(&self) -> Vec<Edit> {
        self.turns.look(|made, _| made.heard.clone())
    }

    fn did(&self) -> Vec<Do> {
        self.turns.look(|made, _| made.did.clone())
    }

    fn news(&self, news: impl FnOnce(&mut Made) + 'static) -> &Self {
        let step = |made: &mut Made| {
            news(made);
            Vec::new()
        };
        self.turns.raise(step, self.now.get());
        self
    }

    fn box_of(&self, name: &str) -> Rect {
        self.turns.look(|_, ui| {
            let seen = ui.all_seen();
            seen.iter()
                .rfind(|it| it.name == name)
                .expect("on screen")
                .at
        })
    }

    /// What is painted in one colour, in points.
    fn painted(&self, shade: Shade) -> Vec<Rect> {
        let frame = self.turns.frame(self.now.get());
        let mut found = Vec::new();
        for layer in &frame.layers {
            let Layer::Paint(paints) = layer else {
                continue;
            };
            for paint in paints {
                match &paint.what {
                    What::Shape(shape) if shape.fill[0] == shade.light => {
                        found.push(shape.at.rect.both(paint.clip.rect));
                    }
                    What::Text(text) if text.color == shade.light => {
                        found.push(Rect::of(text.at, crate::geom::size(1.0, 1.0)));
                    }
                    _ => {}
                }
            }
        }
        found
    }
}

#[test]
fn each_letter_is_said_once_where_it_was_typed() {
    let hands = writing("", many());
    hands.types("ab");
    let edit = |at: usize, words: &str| Edit {
        rev: 0,
        range: at..at,
        with: Text::plain(words),
    };
    assert_eq!(hands.heard(), [edit(0, "a"), edit(1, "b")]);
    hands.key(Key::Left, NONE).types("😀c");
    assert_eq!(hands.has(), "a😀cb");
    // Counted as the systems count, two for the face.
    assert_eq!(hands.heard()[3], edit(3, "c"));
}

#[test]
fn the_arrows_words_and_lines_go_where_each_system_takes_them() {
    let words = "let it_is = foo.bar(two);\nnext";
    let stops = |hands: &Hands, key, held, times| -> Vec<usize> {
        let stop = |_| hands.key(key, held).selected().1;
        (0..times).map(stop).collect()
    };
    let mac = on(words, many(), true);
    mac.key(Key::Up, COMMAND);
    assert_eq!(mac.selected(), (0, 0));
    assert_eq!(stops(&mac, Key::Right, ALT, 5), [3, 9, 19, 23, 30]);
    assert_eq!(stops(&mac, Key::Left, ALT, 5), [26, 20, 12, 4, 0]);
    let windows = on(words, many(), false);
    windows.key(Key::Home, CONTROL);
    let all = [4, 10, 12, 19, 20, 23, 25, 26, 30];
    assert_eq!(stops(&windows, Key::Right, CONTROL, 9), all);
    let back = [26, 25, 23, 20, 19, 12, 10, 4, 0];
    assert_eq!(stops(&windows, Key::Left, CONTROL, 9), back);
    // To the ends of a line, taking the selection along.
    windows.key(Key::End, SHIFT);
    assert_eq!(windows.selected(), (0, 25));
    windows.key(Key::Left, NONE);
    assert_eq!(windows.selected(), (0, 0), "an arrow lets go at its side");
}

#[test]
fn up_and_down_keep_to_the_column_over_a_short_line_and_on_to_the_ends() {
    let hands = writing("a longer line\nab\nanother long line", many());
    hands.key(Key::Up, NONE);
    assert_eq!(hands.selected().1, 16, "the end of the short line");
    hands.key(Key::Up, NONE);
    let there = hands.selected().1;
    assert_eq!(there, 13);
    hands.keys(Key::Down, NONE, 2);
    let back = hands.selected().1;
    assert_eq!(back, 34);
    hands.keys(Key::Up, NONE, 3);
    assert_eq!(hands.selected().1, 0, "up from the first line is its start");
    hands.key(Key::Down, SHIFT);
    assert_eq!(hands.selected().0, 0);
}

#[test]
fn rubbing_out_takes_a_letter_a_word_or_a_line_and_undo_brings_it_back() {
    let hands = writing("one two e\u{301}👩‍👩‍👧", many());
    hands.keys(Key::Backspace, NONE, 2);
    assert_eq!(hands.has(), "one two ");
    hands.key(Key::Backspace, ALT);
    assert_eq!(hands.has(), "one ");
    hands.key(Key::Char('z'), COMMAND);
    assert_eq!(hands.has(), "one two e\u{301}👩‍👩‍👧", "rubbed out in one go");
    let redo = Modifiers {
        shift: true,
        ..COMMAND
    };
    hands.key(Key::Char('z'), redo);
    assert_eq!(hands.has(), "one ");
    hands
        .key(Key::Char('z'), COMMAND)
        .key(Key::Backspace, COMMAND);
    assert_eq!(hands.has(), "");
    hands.key(Key::Char('z'), COMMAND);
    assert!(hands.has().starts_with("one two"));
    // Forwards, and what is selected whatever the key.
    hands.key(Key::Up, COMMAND).key(Key::Delete, ALT);
    assert!(hands.has().starts_with(" two"));
    hands.keys(Key::Right, SHIFT, 5).key(Key::Backspace, NONE);
    assert!(hands.has().starts_with("e\u{301}"));
}

#[test]
fn undo_takes_back_a_stretch_of_typing_and_a_paste_by_itself() {
    let hands = writing("", many());
    hands.types("see ").pastes("this").types(" now");
    assert_eq!(hands.has(), "see this now");
    let undo = |to: &str| {
        hands.key(Key::Char('z'), COMMAND);
        assert_eq!(hands.has(), to);
    };
    undo("see this");
    undo("see ");
    undo("");
    hands.types("a").key(Key::Left, NONE).types("b");
    undo("a");
}

#[test]
fn words_pasted_lose_what_would_not_show_and_one_line_stays_one() {
    let hands = writing("", many());
    hands.pastes("a\r\nb\u{0}\u{1b}\u{FFFC}\tc");
    assert_eq!(hands.has(), "a\nb\tc");
    let one = writing("", Made::default());
    one.pastes("two\r\nlines\n");
    assert_eq!(one.has(), "two lines");
    one.key(Key::Enter, NONE);
    one.typing().replace(None, "\n");
    assert_eq!(one.has(), "two lines");
    one.key(Key::Char('z'), COMMAND);
    assert_eq!(one.has(), "", "the paste in one");
    // Signs some fonts have of their own are words like others.
    one.pastes("\u{e0b0} main");
    assert_eq!(one.has(), "\u{e0b0} main");
}

#[test]
fn one_line_is_brought_the_keyboard_with_its_words_picked_and_a_message_is_not() {
    let one = writing("tide", Made::default());
    assert_eq!(one.selected(), (0, 4));
    one.types("har");
    assert_eq!(one.has(), "har", "a search is begun again");
    // Pressed, it has the caret where the press was.
    one.clicks(one.letter(1), 1);
    assert_eq!(one.selected().0, one.selected().1);
    assert_eq!(writing("tide", many()).selected(), (4, 4));
}

#[test]
fn what_a_line_has_picked_is_kept_until_the_keyboard_comes_to_it_anew() {
    let line = writing("tide", Made::default());
    // Pressed, it has a caret, though the app then asks for what it has.
    line.clicks(line.letter(1), 1);
    let caret = line.selected();
    assert_eq!(caret.0, caret.1);
    line.news(|made| made.asked = Some(1));
    assert_eq!(line.selected(), caret);
    let away = Around {
        active: false,
        command: true,
        ..AROUND
    };
    line.turns.around(away, Time::ZERO);
    line.turns.around(
        Around {
            active: true,
            ..away
        },
        Time::ZERO,
    );
    assert_eq!(line.selected(), caret, "as the window was left");
    line.news(|made| made.sheet = true);
    assert_eq!(line.selected(), (0, 6), "a sheet opening over it");
}

#[test]
fn enter_is_the_apps_where_it_wants_it_and_a_new_line_with_shift() {
    let shape = |made: Field<Do>| made.on(Key::Enter, Some(Do::Sent)).on(Key::Tab, None);
    let hands = Hands {
        ..writing("ab", many())
    };
    hands.news(move |made| made.shape = Some(shape));
    hands.key(Key::Left, NONE).key(Key::Enter, SHIFT);
    assert_eq!(hands.has(), "a\nb");
    hands.key(Key::Enter, NONE);
    let again = KeyPress {
        key: Key::Enter,
        modifiers: NONE,
        repeat: true,
    };
    hands.turns.input(Input::Key(again), Time::ZERO);
    assert_eq!(hands.did(), [Do::Sent], "held down it is sent once");
    // Tab bound to nothing neither types nor goes anywhere.
    hands.key(Key::Tab, NONE);
    assert_eq!(hands.has(), "a\nb");
    // What is listed over the field has the arrow while it is there.
    hands.news(|made| made.shape = Some(|made| made.on(Key::Up, Some(Do::Listed))));
    let caret = hands.selected();
    hands.key(Key::Up, NONE);
    assert_eq!((hands.did().len(), hands.selected()), (2, caret));
}

#[test]
fn it_says_once_that_the_caret_left_the_end_of_the_words_and_once_that_it_is_back() {
    let away = Do::CaretAway;
    let hands = writing("one two", many());
    hands.news(|made| made.caret_away = Some(false));
    hands.types("!");
    assert_eq!(hands.did(), []);
    hands.key(Key::Left, NONE).key(Key::Left, NONE).types("?");
    assert_eq!(hands.did(), [away(true)]);
    hands.key(Key::Right, NONE).key(Key::Right, NONE);
    assert_eq!(hands.did(), [away(true), away(false)]);
    // With something selected the words are being changed too.
    hands.key(Key::Char('a'), COMMAND);
    assert_eq!(hands.did().len(), 3);
    // Words of the app's own leave the caret at their end.
    hands.news(|made| made.give("", &[]));
    hands.types("x");
    assert_eq!(hands.did()[3..], [away(false)]);
}

#[test]
fn a_press_puts_the_caret_and_two_or_three_take_a_word_or_a_paragraph() {
    let hands = writing("one two three\nfour", many());
    hands.clicks(hands.letter(5), 1);
    assert!([5, 6].contains(&hands.selected().1));
    hands.clicks(hands.letter(5), 2);
    assert_eq!(hands.selected(), (4, 7));
    hands.clicks(hands.letter(5), 3);
    assert_eq!(hands.selected(), (0, 14));
    // Words at a time, back past where it began.
    hands.press(hands.letter(5), 2, NONE).moves(hands.letter(9));
    assert_eq!(hands.selected(), (4, 13));
    hands.moves(hands.letter(1)).lift(hands.letter(1));
    assert_eq!(hands.selected(), (7, 0));
    // Shift takes the selection to the press.
    hands.clicks(hands.letter(4), 1);
    hands
        .press(hands.letter(16), 1, SHIFT)
        .lift(hands.letter(16));
    assert!(hands.selected().0 <= 5 && hands.selected().1 >= 16);
    // Under the last line is the end of it on that line.
    let field = hands.box_of("field");
    hands.clicks(point(field.x + 1.0, field.bottom() - 1.0), 1);
    assert_eq!(hands.selected().1, 14);
}

#[test]
fn what_is_selected_is_carried_to_where_it_is_let_go() {
    let hands = writing("one two three", many());
    hands.clicks(hands.letter(5), 2);
    let from = hands.letter(5);
    hands
        .press(from, 1, NONE)
        .moves(hands.letter(0) - point(6.0, 0.0));
    hands.lift(hands.letter(0) - point(6.0, 0.0));
    assert_eq!(hands.has(), "twoone  three");
    assert_eq!(hands.selected(), (0, 3));
    hands.key(Key::Char('z'), COMMAND);
    assert_eq!(hands.has(), "one two three", "one undo puts it back");
    // Pressed and let go in the same place it is a click.
    hands.clicks(hands.letter(5), 2).clicks(hands.letter(5), 1);
    let (from, to) = hands.selected();
    assert_eq!(from, to);
}

#[test]
fn a_chip_cut_and_pasted_in_its_field_is_a_chip_again_and_never_there_twice() {
    let hands = writing("", many());
    hands.news(|made| made.give(&format!("see {HOLE} now"), &[7]));
    hands.key(Key::Char('a'), hands.held());
    hands.key(Key::Char('x'), hands.held());
    let Some(Ask::Copy(clip)) = hands.asked.0.borrow_mut().pop() else {
        panic!("it is cut");
    };
    let paste = |clip: &Clip| hands.turns.input(Input::Pasted(clip.clone()), Time::ZERO);
    paste(&clip);
    assert_eq!(hands.has(), format!("see {HOLE} now"));
    let chips = hands.turns.look(|made, _| made.text.chips.clone());
    assert_eq!(chips, [7]);
    paste(&clip);
    assert_eq!(hands.has(), format!("see {HOLE} nowsee  now"));
    // Another field's is read by its words.
    let theirs = Clip {
        own: clip.own.map(|mut own| {
            own[8] ^= 1;
            own
        }),
        ..clip
    };
    hands.key(Key::Char('a'), hands.held());
    paste(&theirs);
    assert_eq!(hands.has(), "see [file 7] now");
}

#[test]
fn copying_says_chips_by_name_and_a_secret_is_copied_nowhere() {
    let hands = writing("", many());
    hands.news(|made| made.give(&format!("see {HOLE} now"), &[7]));
    hands.key(Key::Char('a'), hands.held());
    hands.key(Key::Char('c'), hands.held());
    let copied = |hands: &Hands| hands.asked.0.borrow_mut().pop();
    let copied = |hands: &Hands| match copied(hands) {
        Some(Ask::Copy(clip)) => clip.text,
        _ => None,
    };
    let clip = |text: &str| Some(text.to_owned());
    assert_eq!(copied(&hands), clip("see [file 7] now"));
    hands.key(Key::Char('x'), hands.held());
    assert_eq!(
        (hands.has().as_str(), copied(&hands)),
        ("", clip("see [file 7] now"))
    );
    hands.key(Key::Char('c'), hands.held());
    assert_eq!(
        copied(&hands),
        None,
        "nothing selected leaves the clipboard"
    );
    let secret = Made {
        shape: Some(Field::secret),
        ..Made::default()
    };
    let hands = writing("päss word", secret);
    hands
        .key(Key::Char('a'), COMMAND)
        .key(Key::Char('c'), COMMAND);
    assert_eq!(copied(&hands), None);
    hands
        .key(Key::Left, NONE)
        .keys(Key::Right, NONE, 2)
        .types("x");
    assert_eq!(hands.has(), "päxss word");
    assert_eq!(
        hands.box_of("field").height,
        writing("a", Made::default()).box_of("field").height
    );
}

/// What is hidden of a text shows where the person writes, and the places in
/// it are those of the words all the same.
#[test]
fn a_part_that_is_hidden_shows_on_the_line_the_person_is_on() {
    /// From the é to the !.
    fn keys(words: &str) -> Vec<Range<usize>> {
        let starts = words.match_indices('é').map(|(at, _)| at);
        let ends = words.match_indices('!').map(|(at, _)| at);
        starts.zip(ends).map(|(from, to)| from..to).collect()
    }
    let made = Made {
        lines: (4, 9),
        shape: Some(|field| field.hides(keys)),
        ..Made::default()
    };
    let text = "A=1\nB=éabcd!\nC=éefgh!";
    let hands = writing(text, made);
    let shown = |hands: &Hands| {
        let nodes = hands.turns.access().nodes;
        let role = crate::window::accesskit::Role::MultilineTextInput;
        let field = nodes.iter().find(|it| it.1.role() == role);
        field.unwrap().1.value().unwrap().to_owned()
    };
    let dots = "A=1\nB=•••••!\nC=•••••!";
    assert_eq!(shown(&hands), dots, "the keyboard came by itself");
    let second = hands.letter(text.find('c').unwrap() - 1);
    hands.clicks(second, 1);
    assert_eq!(shown(&hands), "A=1\nB=éabcd!\nC=•••••!");
    hands.types("X");
    assert_eq!(hands.has(), "A=1\nB=éabXcd!\nC=éefgh!");
    hands.key(Key::Down, NONE);
    assert_eq!(shown(&hands), "A=1\nB=••••••!\nC=éefgh!");
    hands.key(Key::Up, NONE).key(Key::Up, NONE);
    assert_eq!(shown(&hands), "A=1\nB=••••••!\nC=•••••!");
}

#[test]
fn a_chip_moves_and_goes_as_one_letter_and_undo_brings_the_same_one_back() {
    let hands = writing("", many());
    hands.news(|made| made.give(&format!("a{HOLE}b"), &[3]));
    let chip = hands.box_of("chip 3");
    let field = hands.box_of("field");
    assert!(
        chip.x > field.x && chip.width == 60.0 && field.both(chip) == chip,
        "{chip:?}"
    );
    let before = hands.typing().place(1..1);
    assert!((before.x - chip.x).abs() < 0.6);
    hands.key(Key::Left, NONE);
    assert_eq!(hands.selected().1, 2);
    hands.key(Key::Backspace, NONE);
    assert_eq!(hands.has(), "ab");
    assert!(hands.turns.look(|made, _| made.text.chips.is_empty()));
    hands.key(Key::Char('z'), COMMAND);
    assert_eq!(hands.turns.look(|made, _| made.text.chips.clone()), [3]);
    assert_eq!(hands.box_of("chip 3"), chip);
    // Beside a second one, each is its own.
    hands.news(|made| made.give(&format!("a{HOLE}{HOLE}b"), &[3, 4]));
    hands.key(Key::Left, NONE).key(Key::Backspace, NONE);
    assert_eq!(hands.turns.look(|made, _| made.text.chips.clone()), [4]);
}

#[test]
fn words_the_app_puts_in_are_one_undo_and_a_sent_message_is_not_brought_back() {
    let hands = writing("", many());
    hands.types("draft").key(Key::Left, NONE);
    hands.news(|made| made.put_ahead("old\n"));
    assert_eq!(hands.has(), "old\ndraft");
    assert_eq!(hands.selected(), (8, 8), "before the letter it was before");
    hands.key(Key::Char('z'), COMMAND);
    assert_eq!(hands.has(), "draft");
    hands.news(|made| made.give("", &[]));
    hands.key(Key::Char('z'), COMMAND);
    assert_eq!(hands.has(), "");
}

#[test]
fn half_a_word_is_said_to_nobody_until_it_is_finished() {
    let hands = writing("ab", many());
    let method = hands.typing();
    method.compose(None, "に", 1..1);
    method.compose(None, "にほん", 3..3);
    assert_eq!(method.composing(), Some(2..5));
    assert_eq!(method.words(0..9), "abにほん");
    hands.turns.wants();
    assert!(hands.heard().is_empty());
    let lines = hands
        .painted(INK)
        .into_iter()
        .filter(|it| it.height == 1.0 && it.width > 1.0);
    assert_eq!(lines.count(), 1, "a line under what is composed");
    method.replace(None, "日本");
    assert_eq!(method.composing(), None);
    assert_eq!(hands.has(), "ab日本");
    assert_eq!(hands.heard().len(), 1);
    hands.key(Key::Char('z'), COMMAND);
    assert_eq!(hands.has(), "ab", "one word, one undo");
    // One given up leaves nothing.
    hands.typing().compose(None, "に", 1..1);
    hands.typing().compose(None, "", 0..0);
    assert_eq!(
        (hands.has().as_str(), hands.typing().composing()),
        ("ab", None)
    );
    // Composed over a selection, or over a word already there.
    hands.key(Key::Left, SHIFT);
    hands.typing().compose(None, "x", 1..1);
    hands.typing().finish();
    assert_eq!(hands.has(), "ax");
    hands.typing().recompose(0..2);
    hands.typing().compose(None, "é", 1..1);
    hands.typing().finish();
    assert_eq!((hands.has().as_str(), hands.selected()), ("é", (1, 1)));
}

#[test]
fn words_given_while_composing_wait_and_neither_is_lost() {
    let hands = writing("ab", many());
    hands.typing().compose(None, "に", 1..1);
    hands.news(|made| made.put_ahead("old\n"));
    assert_eq!(hands.typing().words(0..9), "abに", "it is not disturbed");
    hands.typing().compose(None, "にほ", 2..2);
    hands.typing().replace(None, "日本");
    hands.turns.wants();
    assert_eq!(hands.has(), "old\nab日本");
    assert_eq!(hands.heard()[0].rev, 0, "made to the words it was made to");
    // And where nothing comes of it, what was given is taken then.
    hands.typing().compose(None, "x", 1..1);
    hands.news(|made| made.put_ahead("more "));
    hands.typing().compose(None, "", 0..0);
    hands.turns.wants();
    assert_eq!(hands.has(), "more old\nab日本");
}

#[test]
fn whatever_is_done_next_is_done_with_the_last_word_in() {
    let hands = writing("", many());
    hands.typing().compose(None, "にほん", 3..3);
    // A button beside it: the field keeps the keyboard.
    let send = hands.box_of("Send").centre();
    hands.clicks(send, 1);
    assert_eq!(
        (hands.has().as_str(), hands.did()),
        ("にほん", vec![Do::Pressed])
    );
    // Elsewhere by Tab.
    hands.typing().compose(None, "x", 1..1);
    hands.key(Key::Tab, NONE);
    assert_eq!(
        hands.turns.look(|made, _| made.text.words.clone()),
        "にほんx"
    );
}

#[test]
fn a_field_that_leaves_keeps_its_half_word_and_answers_whoever_still_asks() {
    let hands = writing("ab", many());
    let method = hands.typing();
    method.compose(None, "に", 1..1);
    hands.news(|made| made.left = true);
    assert!(hands.turns.typing().is_none());
    assert_eq!(hands.turns.look(|made, _| made.text.words.clone()), "abに");
    assert_eq!(method.words(0..9), "abに");
    method.replace(None, "late");
    method.place(0..9);
    hands.turns.wants();
    assert_eq!(hands.turns.look(|made, _| made.heard.len()), 1);
}

#[test]
fn a_caret_and_undo_belong_to_whose_words_they_are_not_to_the_place_on_screen() {
    let hands = writing("", many());
    hands.types("one").key(Key::Left, NONE);
    hands.news(|made| made.above = true);
    assert_eq!(hands.selected(), (2, 2), "the same one further down");
    hands.key(Key::Char('z'), COMMAND);
    assert_eq!(hands.has(), "");
    hands.types("two").key(Key::Left, NONE);
    hands.news(|made| made.chat = 2);
    // It was gone to by Tab, which goes on to what stands there now.
    assert_eq!(hands.selected(), (3, 3), "another chat's starts at its end");
    hands.key(Key::Char('z'), COMMAND);
    assert_eq!(hands.has(), "two", "and has nothing to undo");
}

#[test]
fn words_written_with_no_spaces_between_them_are_found_all_the_same() {
    let hands = writing("東京都に住んでいます", many());
    hands.clicks(hands.letter(0), 2);
    let (from, to) = hands.selected();
    assert!(
        from == 0 && (2..=3).contains(&to),
        "a word, not {from}..{to}"
    );
    hands.key(Key::Up, COMMAND).key(Key::Right, ALT);
    assert_eq!(hands.selected().1, to);
}

/// An input method asks and types in the middle of a turn, from inside what
/// the window was asked to do.
#[test]
fn an_input_method_may_type_in_the_middle_of_a_turn() {
    struct Method(RefCell<Option<Rc<Turns<Made>>>>);
    impl Window for Method {
        fn ask(&self, _: Ask) {
            let turns = self.0.borrow();
            let turns = turns.as_ref().expect("in a window");
            let field = turns.typing().expect("a field");
            assert!(field.place(0..1).width > 0.0);
            field.replace(None, "!");
            turns.wants();
        }
    }
    let hands = writing("ab", many());
    let method = Rc::new(Method(RefCell::new(Some(hands.turns.clone()))));
    let window: Rc<dyn Window> = method.clone();
    hands.turns.in_window(&window);
    hands.key(Key::Char('v'), COMMAND);
    assert_eq!(hands.has(), "ab!");
    method.0.replace(None);
}

#[test]
fn a_placeholder_stands_where_the_words_will_and_goes_with_the_first() {
    let hands = writing("", many());
    let hint = hands.painted(LOOK.placeholder);
    assert_eq!(hint.len(), 1);
    let caret = hands.painted(LOOK.caret);
    assert_eq!(caret.len(), 1);
    hands.types("R");
    assert!(hands.painted(LOOK.placeholder).is_empty());
    assert_eq!(
        hands.painted(INK)[0],
        hint[0],
        "on the same line, at the same place"
    );
    let typed = hands.painted(LOOK.caret);
    assert_eq!((typed[0].y, typed[0].height), (caret[0].y, caret[0].height));
    // An input method's first letter counts.
    let hands = writing("", many());
    hands.typing().compose(None, "に", 1..1);
    assert!(hands.painted(LOOK.placeholder).is_empty());
}

#[test]
fn one_that_hugs_its_words_is_as_wide_as_they_are_with_room_for_the_caret() {
    let made = Made {
        hugs: true,
        ..Made::default()
    };
    let hands = writing("Studio", made);
    hands.key(Key::End, NONE);
    let was = hands.box_of("field");
    hands.types(" two");
    let field = hands.box_of("field");
    assert!(field.width > was.width + 10.0 && field.width < 200.0);
    let caret = hands.painted(LOOK.caret)[0];
    assert!(caret.right() <= field.right() && caret.right() > field.right() - 4.0);
}

#[test]
fn it_grows_with_its_words_to_its_most_and_then_keeps_the_caret_in_sight() {
    let hands = writing("", many());
    let tall = |hands: &Hands| hands.box_of("field").height;
    let two = tall(&hands);
    hands.types("a\nb\nc");
    let three = tall(&hands);
    assert!((three - two * 1.5).abs() < 1.0);
    hands.types("\nd\ne\nf");
    let field = hands.box_of("field");
    assert!((field.height - two * 2.0).abs() < 1.0);
    let caret = |hands: &Hands| hands.painted(LOOK.caret)[0];
    assert!(caret(&hands).bottom() <= field.bottom() && caret(&hands).y > field.centre().y);
    hands.key(Key::Up, COMMAND);
    assert_eq!(caret(&hands).y, field.y);
    // The wheel looks elsewhere without moving the caret, and typing comes
    // back to it.
    let wheel = |by: f32| {
        let scroll = Scroll {
            at: field.centre(),
            by: point(0.0, by),
            how: Scrolling::Wheel,
        };
        hands.turns.input(Input::Scroll(scroll), Time::ZERO);
    };
    wheel(-500.0);
    assert!(hands.painted(LOOK.caret)[0].is_empty());
    hands.types("x");
    assert_eq!(caret(&hands).y, field.y);
    hands.news(|made| made.give("", &[]));
    assert_eq!((tall(&hands), caret(&hands).y), (two, field.y));
}

#[test]
fn one_line_scrolls_sideways_and_a_drag_past_its_edge_goes_on() {
    let hands = writing(&"words ".repeat(20), Made::default());
    hands.key(Key::End, NONE);
    let field = hands.box_of("field");
    let caret = hands.painted(LOOK.caret)[0];
    assert!(caret.right() <= field.right() + 1.0 && caret.x > field.right() - 4.0);
    hands.press(field.centre(), 1, NONE);
    let began = hands.selected().0;
    let past = point(field.x - 30.0, field.centre().y);
    hands.moves(past);
    let first = hands.selected().1;
    for frame in 1..60 {
        hands.now.set(Duration::from_millis(16 * frame));
        assert!(hands.turns.wants().frame.is_some());
        hands.turns.frame(hands.now.get());
    }
    let (from, to) = hands.selected();
    assert_eq!(from, began);
    assert!(to < first, "{to} went on from {first} while held still");
    hands.lift(past);
}

#[test]
fn the_caret_blinks_from_the_last_key_and_only_where_the_keyboard_is() {
    let hands = writing("ab", many());
    let lit = |at: u64| {
        hands.now.set(Duration::from_millis(at));
        !hands.painted(LOOK.caret).is_empty()
    };
    assert!(lit(100) && !lit(600) && lit(1100));
    lit(1600);
    let next = hands.turns.wants().frame.expect("it will light again");
    assert!(next > hands.now.get(), "nothing is drawn before then");
    assert!(lit(11_000) && lit(11_600), "left alone, it stays");
    assert_eq!(hands.turns.wants().frame, None);
    hands.types("c");
    assert!(lit(11_700) && !lit(12_200), "it begins again with a key");
    let away = Around {
        active: false,
        command: true,
        ..AROUND
    };
    hands.key(Key::Char('a'), COMMAND);
    assert!(!hands.painted(WASH).is_empty());
    hands.turns.around(away, hands.now.get());
    assert!(hands.painted(LOOK.caret).is_empty());
    assert!(!hands.painted(IDLE_WASH).is_empty());
    assert_eq!(
        hands.turns.wants().frame,
        None,
        "and nothing is drawn at all"
    );
}

#[test]
fn files_go_where_they_are_dropped_and_leave_what_is_selected_to_the_app() {
    let takes = |made: Field<Do>| {
        made.takes(|clip, over| {
            let ours = !clip.files.is_empty() || (clip.text.is_none() && clip.picture.is_some());
            ours.then(|| Do::Took(clip.clone(), over))
        })
    };
    let hands = writing("one two", many());
    hands.news(move |made| made.shape = Some(takes));
    let files = Clip {
        files: vec!["/a.png".into()],
        ..Clip::default()
    };
    let at = hands.letter(4) - point(3.0, 0.0);
    hands.turns.input(Input::Drag(over(at)), Time::ZERO);
    let shown = hands.painted(LOOK.caret);
    assert!((shown[0].x - at.x).abs() < 8.0, "where they would land");
    let dropped = Drag::Dropped {
        at,
        clip: files.clone(),
    };
    hands.turns.input(Input::Drag(dropped), Time::ZERO);
    assert_eq!(hands.did(), [Do::Took(files.clone(), 4..4)]);
    hands.keys(Key::Right, SHIFT, 3);
    hands.turns.input(Input::Pasted(files.clone()), Time::ZERO);
    assert_eq!(hands.has(), "one two", "the app may take none of it");
    assert_eq!(hands.selected(), (4, 7));
    assert_eq!(hands.did()[1], Do::Took(files, 4..7));
    // Words copied with a picture are words.
    let both = Clip {
        text: Some("words".into()),
        picture: Some(vec![1]),
        ..Clip::default()
    };
    hands.turns.input(Input::Pasted(both), Time::ZERO);
    assert_eq!(hands.has(), "one words");
}

#[test]
fn what_is_pasted_goes_to_what_has_the_keyboard_and_not_where_a_menu_was() {
    let hands = writing("one", many());
    let second = Press {
        at: hands.letter(1),
        button: Button::Second,
        clicks: 1,
        modifiers: NONE,
    };
    hands.turns.input(Input::Down(second), Time::ZERO);
    hands.turns.input(Input::MenuClosed, Time::ZERO);
    hands.key(Key::Tab, NONE);
    let clip = Clip {
        text: Some(" two".to_owned()),
        ..Clip::default()
    };
    hands.turns.input(Input::Pasted(clip), Time::ZERO);
    let has = hands.turns.look(|made, _| made.text.words.clone());
    assert_eq!(has, "one");
}

#[test]
fn its_menu_offers_what_can_be_done_and_does_it() {
    let hands = writing("one two", many());
    let second = Press {
        at: hands.letter(5),
        button: Button::Second,
        clicks: 1,
        modifiers: NONE,
    };
    hands.turns.input(Input::Down(second), Time::ZERO);
    assert_eq!(hands.selected(), (4, 7), "the Mac takes the word");
    let Some(Ask::Menu { items, .. }) = hands.asked.0.borrow_mut().pop() else {
        panic!("a menu")
    };
    let number = |wanted: &str| {
        items.iter().find_map(|item| match item {
            MenuItem::Item {
                number, name, off, ..
            } if name == wanted => off.is_none().then_some(*number),
            _ => None,
        })
    };
    hands
        .turns
        .input(Input::Chosen(number("Cut").expect("on")), Time::ZERO);
    assert_eq!(hands.has(), "one ");
    // Windows has a key for it, which opens it where the caret is.
    let twice = Around {
        scale: 2.0,
        width: AROUND.width * 2,
        height: AROUND.height * 2,
        ..AROUND
    };
    hands.turns.around(twice, Time::ZERO);
    hands.turns.frame(Time::ZERO);
    hands.key(Key::Menu, NONE);
    let caret = hands.typing().place(4..4);
    let Some(Ask::Menu { at, .. }) = hands.asked.0.borrow_mut().pop() else {
        panic!("a menu")
    };
    assert_eq!(at, point(caret.x, caret.bottom()));
}

#[test]
fn right_to_left_the_arrows_go_the_way_they_point() {
    let hands = writing("שלום", many());
    let field = hands.box_of("field");
    let caret = hands.painted(LOOK.caret)[0];
    assert!(
        caret.x < field.right() - 20.0,
        "at the left end of the word"
    );
    hands.key(Key::Right, NONE);
    assert_eq!(hands.selected().1, 3);
    hands.key(Key::Left, NONE);
    assert_eq!(hands.selected().1, 4);
    hands.key(Key::Right, ALT);
    assert_eq!(hands.selected().1, 0);
    // A line of each, each from its own side.
    hands.key(Key::End, NONE).key(Key::Enter, NONE).types("abc");
    let second = hands.painted(LOOK.caret)[0];
    assert!(second.x < field.x + 40.0 && second.y > field.y);
}

#[test]
fn a_screen_reader_hears_each_line_and_letter_and_moves_the_caret() {
    use crate::window::accesskit::*;
    let hands = writing("", many());
    hands.news(|made| {
        made.give(
            "Look at \u{fffc} e\u{301}\n\nthen go on and on until it wraps",
            &[4],
        )
    });
    hands.key(Key::Down, COMMAND);
    let told = |hands: &Hands| {
        let nodes = hands.turns.access().nodes;
        let field = nodes
            .iter()
            .find(|it| it.1.role() == Role::MultilineTextInput);
        let (id, field) = field.expect("a field").clone();
        let lines = nodes.into_iter().filter(|it| it.1.role() == Role::TextRun);
        (id, field, lines.collect::<Vec<_>>())
    };
    let (id, field, lines) = told(&hands);
    let said: Vec<_> = lines.iter().filter_map(|it| it.1.value()).collect();
    assert_eq!(said[..2], ["Look at file 4 e\u{301}\n", "\n"]);
    assert_eq!(said[2..].concat(), "then go on and on until it wraps");
    assert!(said.len() > 3, "{said:?}");
    assert_eq!(field.value(), Some(&*said.concat()));
    let first = &lines[0].1;
    assert_eq!(
        first.character_lengths(),
        [1, 1, 1, 1, 1, 1, 1, 1, 6, 1, 3, 1]
    );
    assert_eq!(first.word_starts(), [0, 5, 8, 10]);
    assert_eq!(first.character_positions().map(<[f32]>::len), Some(12));
    let caret = field.text_selection().expect("a caret").focus;
    let last = lines.last().expect("a line");
    assert_eq!(caret.node, last.0);
    assert_eq!(caret.character_index, last.1.character_lengths().len());

    let ask = |action, data| {
        let (target_tree, target_node) = (TreeId::ROOT, id);
        let request = ActionRequest {
            action,
            target_tree,
            target_node,
            data: Some(data),
        };
        hands.turns.input(Input::Access(request), Time::ZERO);
    };
    let at = |character_index| TextPosition {
        node: lines[0].0,
        character_index,
    };
    let to = TextSelection {
        anchor: at(8),
        focus: at(9),
    };
    ask(Action::SetTextSelection, ActionData::SetTextSelection(to));
    assert_eq!(hands.selected(), (8, 9), "the chip");
    ask(Action::ReplaceSelectedText, ActionData::Value("it".into()));
    assert!(hands.has().starts_with("Look at it e"));
}

#[test]
fn a_press_does_what_the_button_said_as_it_went_down() {
    let made = Made {
        stops: true,
        ..many()
    };
    let hands = writing("", made);
    let at = hands.box_of("Stop").centre();
    hands.typing().compose(None, "\u{306b}", 1..1);
    hands.press(at, 1, NONE);
    assert_eq!(hands.has(), "\u{306b}", "the press ends what is composed");
    assert!(hands.box_of("Send").holds(at));
    hands.lift(at);
    assert_eq!(hands.did(), [Do::Stopped]);
    hands.clicks(at, 1);
    assert_eq!(hands.did(), [Do::Stopped, Do::Pressed]);
}

#[test]
fn a_drag_of_words_ends_when_they_change_under_it() {
    let hands = writing("one two three", many());
    let end = hands.letter(12);
    hands.key(Key::Home, NONE).keys(Key::Right, SHIFT, 3);
    hands.press(hands.letter(1), 1, NONE).moves(end);
    assert!(
        !hands.painted(LOOK.caret).is_empty(),
        "where they would land"
    );
    hands.key(Key::Backspace, NONE);
    assert_eq!(hands.has(), " two three");
    hands.lift(end);
    assert_eq!(hands.has(), " two three");
    assert_eq!(hands.selected(), (0, 0));
}

#[test]
fn files_carried_away_again_leave_the_caret() {
    let hands = writing("one two", many());
    let caret = hands.painted(LOOK.caret);
    let files = |drag| {
        hands.turns.input(Input::Drag(drag), Time::ZERO);
    };
    let at = hands.letter(1);
    files(over(at));
    assert_ne!(hands.painted(LOOK.caret), caret);
    files(over(point(390.0, 290.0)));
    assert_eq!(hands.painted(LOOK.caret), caret, "beside the field");
    files(over(at));
    files(Drag::Left);
    assert_eq!(hands.painted(LOOK.caret), caret, "out of the window");
}

#[test]
fn a_button_with_the_keyboard_is_pressed_before_what_is_around_it_answers() {
    let made = Made {
        asks: true,
        ..Made::default()
    };
    let hands = on("", made, true);
    hands.key(Key::Enter, NONE);
    hands.key(Key::Tab, NONE).key(Key::Enter, NONE);
    let did = hands.did();
    assert_eq!(did[did.len() - 2..], [Do::Sent, Do::Pressed]);
}

#[test]
fn what_waits_until_nobody_types_hears_of_every_key_and_answers_none() {
    let made = Made {
        asks: true,
        ..Made::default()
    };
    let hands = on("", made, true);
    hands.news(|made| made.waits = true);
    let heard = hands.did().len();
    hands.types("a");
    assert_eq!(hands.did()[heard..], [Do::Listed]);
    assert_eq!(hands.turns.look(|made, _| made.text.words.clone()), "a");
    hands.key(Key::Enter, NONE).key(Key::Tab, NONE);
    assert_eq!(hands.did()[heard + 1..], [Do::Listed, Do::Listed]);
    // The keyboard comes to a button first, and only then does it wait.
    hands.news(|made| made.waits = false);
    hands.key(Key::Tab, NONE);
    hands.news(|made| made.waits = true);
    let heard = hands.did().len();
    hands.key(Key::Enter, NONE).key(Key::Space, NONE);
    assert_eq!(hands.did()[heard..], [Do::Listed, Do::Listed]);
}

#[test]
fn the_end_keys_are_the_words_first_and_then_what_is_read_over_them() {
    let shows = |hands: &Hands, row: &str| hands.turns.look(|_, ui| ui.in_words().contains(row));
    for mac in [true, false] {
        let made = Made {
            history: true,
            lines: (2, 4),
            ..Made::default()
        };
        let hands = on("two words", made, mac);
        let held = if mac { NONE } else { CONTROL };
        hands.key(Key::End, held);
        hands.key(Key::Home, held);
        assert_eq!(hands.selected(), (0, 0));
        assert!(shows(&hands, "\"row 89\""), "only the caret went");
        hands.key(Key::Home, held);
        assert!(shows(&hands, "\"row 0\""));
        hands.key(Key::End, held);
        assert_eq!(hands.selected(), (9, 9));
        assert!(shows(&hands, "\"row 0\""));
        hands.key(Key::End, held);
        assert!(shows(&hands, "\"row 89\""));
    }
}

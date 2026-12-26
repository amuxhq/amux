//! Selecting words across the elements of a made-up screen.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use accesskit::{NodeId, Role};

use crate::access::for_fingers;
use crate::el::*;
use crate::geom::{Point, Rect, point, size};
use crate::paint::{Layer, What};
use crate::tests::{AROUND, INK, WASH, say, theme};
use crate::text::{Span, Type, span};
use crate::turns::{App, Turns};
use crate::window::{
    Around, Ask, Button, Clip, Content, Cursor, Edit, Fingers, Input, Key, KeyPress, MenuItem,
    Modifiers, Press, Scroll, Scrolling, Time, Window,
};

const SET: Type = Type::words(15.0);

#[derive(Clone, Debug, PartialEq)]
enum Do {
    Open(&'static str),
    Reply(String),
}

struct Made {
    said: Vec<Do>,
    /// Paragraphs under the message as it streams.
    more: Vec<String>,
    view: fn(&Made) -> El<Do>,
}

impl App for Made {
    type Action = Do;
    type Effect = ();

    fn step(&mut self, action: Do) -> Vec<()> {
        self.said.push(action);
        Vec::new()
    }

    fn screen(&self, _: &Around) -> El<Do> {
        (self.view)(self)
    }

    fn menus(&self) -> Vec<Item<Do>> {
        let find = Item::Words {
            name: "Find".into(),
            offer: Offer::Ready(OfWords::new(Do::Reply)),
            shortcut: None,
        };
        let reveal = Item::Edit {
            name: "Jump".into(),
            edit: Edit::Reveal,
            on: true,
            shortcut: None,
        };
        vec![find, reveal]
    }

    fn carry_out(&mut self, _: (), _: &dyn Window) {}
}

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
}

/// A message as a chat draws one: a paragraph with a link and a chip in it,
/// a list, a table and what streams in under them.
fn message(made: &Made) -> El<Do> {
    let words = |said: &'static str| span(said, SET, INK);
    let first = rich_with(
        [
            words("see "),
            words("the docs").link(0),
            words(" and "),
            Span::hole(SET, size(0.0, 0.0)),
        ],
        [layers([]).size(50.0, 14.0).name("plan.md")],
    )
    .links([Link {
        press: Offer::Ready(Do::Open("docs")),
        help: "https://amux.sh/docs".into(),
        menu: Vec::new(),
    }]);
    let item = row([say("•").width(20.0), say("one item").grow().joined(" ")]);
    let table = column([
        row([say("name").width(80.0), say("size").width(80.0)]),
        row([say("a").width(80.0), say("2").width(80.0)]),
    ])
    .joined("\n\n");
    let copy = say("Copy").press(Offer::Ready(Do::Open("copy")));
    let more = made.more.iter().map(|said| say(said));
    column(
        [
            first,
            item,
            row([space(), say("12:40").aside(), copy]),
            table,
        ]
        .into_iter()
        .chain(more),
    )
    .gap(10.0)
    .selects_with(|words| {
        vec![Item::new(
            "Reply",
            Offer::Ready(Do::Reply(words.to_owned())),
        )]
    })
}

fn shown(view: fn(&Made) -> El<Do>) -> Hands {
    let made = Made {
        said: Vec::new(),
        more: Vec::new(),
        view,
    };
    let turns = Rc::new(Turns::new(made, theme()));
    let around = Around {
        command: true,
        ..AROUND
    };
    turns.around(around, Time::ZERO);
    let asked = Rc::new(Asked::default());
    let window: Rc<dyn Window> = asked.clone();
    turns.in_window(&window);
    Hands { turns, asked }
}

impl Hands {
    fn place(&self, name: &str) -> Rect {
        self.turns.look(|_, ui| {
            let seen = ui.all_seen();
            seen.iter()
                .find(|it| it.name == name)
                .expect("on screen")
                .at
        })
    }

    /// Just inside the start of some words, or just inside their end.
    fn start(&self, name: &str) -> Point {
        let at = self.place(name);
        point(at.x + 1.0, at.centre().y)
    }

    fn press(&self, at: Point, button: Button, clicks: u32, shift: bool) {
        let press = Press {
            at,
            button,
            clicks,
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
        };
        self.turns.input(Input::Down(press), Time::ZERO);
    }

    fn lift(&self, at: Point) {
        let press = Press {
            at,
            button: Button::Main,
            clicks: 1,
            modifiers: Modifiers::default(),
        };
        self.turns.input(Input::Up(press), Time::ZERO);
    }

    fn drag(&self, from: Point, to: Point) -> &Self {
        self.press(from, Button::Main, 1, false);
        self.turns.input(Input::Moved(to), Time::ZERO);
        self.lift(to);
        self
    }

    fn command(&self, key: char) -> &Self {
        let press = KeyPress {
            key: Key::Char(key),
            modifiers: Modifiers {
                command: true,
                ..Modifiers::default()
            },
            repeat: false,
        };
        self.turns.input(Input::Key(press), Time::ZERO);
        self
    }

    fn copies(&self) -> String {
        self.command('c');
        match self.asked.0.borrow_mut().pop() {
            Some(Ask::Copy(Clip { text, .. })) => text.expect("words"),
            other => format!("{other:?}"),
        }
    }

    fn washed(&self) -> Vec<Rect> {
        let frame = self.turns.frame(Time::ZERO);
        let mut found = Vec::new();
        for layer in &frame.layers {
            let Layer::Paint(paints) = layer else {
                continue;
            };
            found.extend(paints.iter().filter_map(|paint| match &paint.what {
                What::Shape(shape) if shape.fill[0] == WASH.light => Some(shape.at.rect),
                _ => None,
            }));
        }
        found
    }
}

#[test]
fn a_reader_hears_the_name_of_what_stands_among_words() {
    let hands = shown(message);
    let told = hands.turns.access().nodes;
    let said = told.iter().find_map(|(_, one)| one.value());
    assert_eq!(said, Some("see the docs and plan.md"));
}

#[test]
fn voiceover_finds_a_link_after_the_words_it_is_in() {
    let hands = shown(message);
    let mut told = hands.turns.access();
    for_fingers(&mut told, Fingers::Apple, 1.0);
    let one = |id: &NodeId| &told.nodes.iter().find(|(it, _)| it == id).unwrap().1;
    let around = told.nodes.iter().find_map(|(_, node)| {
        let kids: Vec<_> = node.children().iter().map(one).collect();
        let at = kids.iter().position(|it| it.role() == Role::Link)?;
        Some((kids[at - 1], kids[at]))
    });
    let (words, link) = around.expect("a link beside words");
    assert_eq!(words.value(), Some("see the docs and plan.md"));
    let left = words.children().iter().map(one);
    assert!(left.map(|it| it.role()).all(|role| role != Role::Link));
    assert_eq!(link.label(), Some("the docs"));
}

#[test]
fn a_drag_goes_through_paragraphs_lists_and_tables_and_copies_what_is_written() {
    let hands = shown(message);
    let table_end = hands.place("2");
    let to = point(table_end.right() + 20.0, table_end.centre().y);
    hands.drag(point(0.0, 5.0), to);
    // The time and the button are drawn there and not written.
    let all = "see the docs and [plan.md]\n• one item\n\nname\tsize\na\t2";
    assert_eq!(hands.copies(), all);
    assert_eq!(hands.washed().len(), 7);
    // The other way it is the same words.
    hands.drag(to, point(0.0, 5.0));
    assert_eq!(hands.copies(), all);
    hands.drag(hands.start("one item"), point(0.0, 5.0));
    assert_eq!(hands.copies(), "see the docs and [plan.md]\n• ");
}

#[test]
fn a_selection_has_no_gaps_between_lines_of_a_paragraph_or_of_a_file() {
    let hands = shown(|_| {
        let line = |said: &'static str| say(said).pads([3.0, 0.0, 3.0, 0.0]);
        column([
            rich([span("one\ntwo", SET, INK)]).leading(6.0),
            say("apart").pads([20.0, 0.0, 0.0, 0.0]),
            column([line("three"), line("four")]),
        ])
        .cross(Align::Start)
        .selects()
    });
    let four = hands.place("four");
    hands.drag(point(0.0, 5.0), point(four.right() + 9.0, four.centre().y));
    let washed = hands.washed();
    let [one, two, .., three, four] = &washed[..] else {
        panic!("{washed:?}")
    };
    assert_eq!(one.bottom(), two.y);
    assert_eq!(three.bottom(), four.y);
}

#[test]
fn two_presses_take_a_word_three_a_paragraph_and_shift_goes_on_from_there() {
    let hands = shown(message);
    let at = hands.start("one item");
    let clicks = |count| {
        hands.press(at, Button::Main, count, false);
        hands.lift(at);
    };
    clicks(2);
    assert_eq!(hands.copies(), "one");
    clicks(3);
    assert_eq!(hands.copies(), "one item");
    clicks(1);
    assert!(hands.washed().is_empty(), "a press lets it go");
    let name = hands.place("name");
    hands.press(point(name.right(), name.centre().y), Button::Main, 1, true);
    hands.lift(name.centre());
    assert_eq!(hands.copies(), "one item\n\nname");
    // A word at a time.
    hands.press(at, Button::Main, 2, false);
    let on = hands.start("size");
    hands.turns.input(Input::Moved(on), Time::ZERO);
    hands.lift(on);
    assert_eq!(hands.copies(), "one item\n\nname\tsize");
    hands.command('a');
    assert!(hands.copies().starts_with("see") && hands.copies().ends_with("\t2"));
}

#[test]
fn a_selection_stays_on_its_words_while_more_arrive_under_it() {
    let hands = shown(message);
    let grow = |said: &str| {
        let said = said.to_owned();
        let step = move |made: &mut Made| {
            made.more = vec![said];
            Vec::new()
        };
        hands.turns.raise(step, Time::ZERO);
    };
    grow("a few");
    hands.drag(hands.start("name"), hands.start("a few") + point(30.0, 0.0));
    let was = hands.copies();
    assert!(was.starts_with("name\tsize\na\t2\na f"), "{was}");
    grow("a few words more than there were");
    assert_eq!(hands.copies(), was);
    // The words it ended in are gone.
    hands.turns.raise(
        |made| {
            made.more.clear();
            Vec::new()
        },
        Time::ZERO,
    );
    assert!(hands.washed().is_empty());
}

#[test]
fn a_link_opens_when_pressed_and_not_when_words_are_dragged_from_it() {
    let hands = shown(message);
    let line = hands.place("see the docs and plan.md");
    let link = point(line.x + 50.0, line.centre().y);
    hands.turns.input(Input::Moved(link), Time::ZERO);
    assert_eq!(hands.turns.wants().cursor, Cursor::Hand);
    hands.press(link, Button::Main, 1, false);
    hands.lift(link);
    let said = |hands: &Hands| hands.turns.look(|made, _| made.said.clone());
    assert_eq!(said(&hands), [Do::Open("docs")]);
    hands.drag(link, link + point(25.0, 0.0));
    assert_eq!(said(&hands).len(), 1);
    assert!(!hands.washed().is_empty());
    // Where it leads shows after a rest, beside it.
    let elsewhere = point(5.0, 290.0);
    hands.turns.input(Input::Moved(elsewhere), Time::ZERO);
    hands.turns.input(Input::Moved(link), Time::ZERO);
    hands.turns.frame(Duration::from_secs(2));
    assert!(hands.place("https://amux.sh/docs").y > line.bottom());
    // A screen reader and a test find it by its words.
    let seen = hands.turns.look(|_, ui| ui.named("the docs"));
    assert!(seen.is_ok_and(|seen| seen.at.x > line.x));
}

#[test]
fn a_menu_over_selected_words_offers_what_the_screen_does_with_them_and_copy() {
    let hands = shown(message);
    hands.press(hands.start("one item"), Button::Second, 1, false);
    assert_eq!(hands.copies(), "one", "it takes the word pressed on");
    let Some(Ask::Menu { items, .. }) = hands.asked.0.borrow_mut().pop() else {
        panic!("a menu")
    };
    let names = items.iter().map(|item| match item {
        MenuItem::Item { name, number, .. } => (name.as_str(), *number),
        _ => ("", 0),
    });
    let names: Vec<_> = names.collect();
    assert_eq!([names[0].0, names[1].0], ["Reply", "Copy"]);
    hands.turns.input(Input::Chosen(names[0].1), Time::ZERO);
    let said = hands.turns.look(|made, _| made.said.clone());
    assert_eq!(said, [Do::Reply("one".into())]);
    // On words already selected they stay so.
    hands.drag(hands.start("name"), hands.place("2").centre());
    let was = hands.copies();
    hands.press(hands.start("size"), Button::Second, 1, false);
    assert_eq!(hands.copies(), was);
}

#[test]
fn a_drag_held_past_the_edge_scrolls_on_and_takes_the_words_that_come() {
    fn view(_: &Made) -> El<Do> {
        let lines = (0..100).map(|line| say(&format!("line {line}")));
        column([say("head"), scroll("lines", column(lines).selects())])
    }
    let hands = shown(view);
    let from = hands.start("line 2");
    hands.press(from, Button::Main, 1, false);
    let past = point(from.x + 200.0, 320.0);
    hands.turns.input(Input::Moved(past), Time::ZERO);
    let mut now = Time::ZERO;
    for _ in 0..200 {
        let next = hands.turns.wants().frame.expect("it goes on by itself");
        now = next.max(now + Duration::from_millis(8));
        hands.turns.frame(now);
    }
    assert!(hands.place("line 2").y < -100.0);
    let said = hands.copies();
    assert!(said.lines().count() > 30, "{}", said.lines().count());
    let last = said.lines().last().expect("some").to_owned();
    let last = hands.place(&last);
    assert!(
        last.y > 200.0 && last.y < 300.0,
        "to what is under the pointer"
    );
    // Let go, it stops.
    hands.lift(past);
    let at = hands.place("line 2").y;
    hands.turns.frame(now + Duration::from_secs(1));
    assert_eq!(hands.place("line 2").y, at);
}

#[test]
fn an_item_does_something_with_the_words_selected_and_another_goes_back_to_them() {
    fn view(_: &Made) -> El<Do> {
        let lines = (0..100).map(|line| say(&format!("line {line}")));
        column([scroll("lines", column(lines).selects())])
    }
    let hands = shown(view);
    let chooses = |item| hands.turns.input(Input::Chosen(item), Time::ZERO);
    chooses(0);
    let said = || hands.turns.look(|made, _| made.said.clone());
    assert_eq!(said(), [], "nothing is selected");
    let at = hands.start("line 2");
    hands.press(at, Button::Main, 3, false);
    hands.lift(at);
    chooses(0);
    assert_eq!(said(), [Do::Reply("line 2".into())]);
    let scroll = Scroll {
        at,
        by: point(0.0, -900.0),
        how: Scrolling::Wheel,
    };
    hands.turns.input(Input::Scroll(scroll), Time::ZERO);
    hands.turns.frame(Time::ZERO);
    assert!(hands.place("line 2").y < 0.0);
    chooses(1);
    hands.turns.frame(Time::ZERO);
    assert!(hands.place("line 2").y >= 0.0);
}

#[test]
fn a_selection_in_words_that_are_rewritten_keeps_to_whole_letters() {
    fn view(made: &Made) -> El<Do> {
        let said = made.more.last().map_or("one two", |said| said);
        column([say(said).id("said")]).selects()
    }
    let hands = shown(view);
    let at = hands.start("one two");
    hands.press(at, Button::Main, 1, false);
    let to = at + point(25.0, 0.0);
    hands.turns.input(Input::Moved(to), Time::ZERO);
    hands.lift(to);
    let copied = hands.copies();
    assert!((2..6).contains(&copied.len()), "{copied:?}");
    for said in [
        "\u{1F600}\u{1F600}\u{1F600}",
        "a\u{1F600}\u{1F600}",
        "ab\u{1F600}\u{1F600}",
    ] {
        let step = move |made: &mut Made| {
            made.more.push(said.to_owned());
            Vec::new()
        };
        hands.turns.raise(step, Time::ZERO);
        hands.turns.frame(Time::ZERO);
        assert!(said.starts_with(&hands.copies()));
    }
}

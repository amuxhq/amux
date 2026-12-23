//! Fingers on made-up screens.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use crate::color::Shade;
use crate::el::*;
use crate::geom::{Point, Rect, point};
use crate::paint::{Frame, Layer, What};
use crate::tests::{AROUND, say, theme};
use crate::turns::{App, Turns};
use crate::window::{
    Around, Ask, Content, Fingers, Input, Keyboard, MenuItem, Phone, Time, Touch, Touching, Window,
};

const LIT: Shade = Shade::hex(0x00FF00, 0x00FF00);

type Draws = fn(&Around) -> El<&'static str>;

struct Made {
    draws: Draws,
    did: Vec<&'static str>,
}

impl App for Made {
    type Action = &'static str;
    type Effect = ();

    fn step(&mut self, action: &'static str) -> Vec<()> {
        self.did.push(action);
        Vec::new()
    }

    fn screen(&self, around: &Around) -> El<&'static str> {
        (self.draws)(around)
    }

    fn carry_out(&mut self, (): (), _: &dyn Window) {}
}

#[derive(Default)]
struct Asked(RefCell<Vec<Ask>>);

impl Window for Asked {
    fn ask(&self, ask: Ask) {
        self.0.borrow_mut().push(ask);
    }
}

/// A screen 400 by 300, with a finger over it.
struct Hand {
    turns: Turns<Made>,
    now: Time,
}

fn hand(draws: Draws) -> Hand {
    let did = Vec::new();
    let turns = Turns::new(Made { draws, did }, theme());
    turns.around(AROUND, Time::ZERO);
    let now = Time::ZERO;
    Hand { turns, now }
}

impl Hand {
    fn touch(&mut self, how: Touching, x: f32, y: f32) {
        let touch = Touch {
            at: point(x, y),
            when: self.now,
            how,
        };
        self.turns.input(Input::Touch(touch), self.now);
    }

    fn down(&mut self, x: f32, y: f32) {
        self.touch(Touching::Down, x, y);
    }

    fn to(&mut self, x: f32, y: f32) {
        self.touch(Touching::Moved, x, y);
    }

    fn up(&mut self, x: f32, y: f32) {
        self.touch(Touching::Up, x, y);
    }

    fn tap(&mut self, x: f32, y: f32) {
        self.down(x, y);
        self.up(x, y);
    }

    fn passes(&mut self, ms: u64) -> Rc<Frame> {
        self.now += Duration::from_millis(ms);
        self.turns.frame(self.now)
    }

    /// Goes from one place to another at one speed and lets go.
    fn flick(&mut self, from: Point, to: Point, ms: u64) {
        self.down(from.x, from.y);
        let steps = ms / 8;
        for step in 1..=steps {
            self.passes(8);
            let at = from + (to - from) * (step as f32 / steps as f32);
            self.to(at.x, at.y);
        }
        self.up(to.x, to.y);
    }

    fn uses(&self, fingers: Fingers) {
        let phone = Phone {
            fingers,
            ..Phone::NONE
        };
        self.turns.around(Around { phone, ..AROUND }, self.now);
    }

    fn is_lit(&mut self) -> bool {
        let frame = self.passes(0);
        let paints = frame.layers.iter().flat_map(|layer| match layer {
            Layer::Paint(paints) => &paints[..],
            Layer::Page(_) => &[],
        });
        let lit = |what: &What| matches!(what, What::Shape(it) if it.fill[0] == LIT.light);
        paints.into_iter().any(|paint| lit(&paint.what))
    }

    fn did(&self) -> Vec<&'static str> {
        self.turns.look(|app, _| app.did.clone())
    }

    fn at(&self, name: &str) -> Rect {
        self.turns.look(|_, ui| {
            let seen = ui.all_seen();
            let found = seen.iter().rev().find(|it| it.name == name);
            found.unwrap_or_else(|| panic!("no {name:?}")).at
        })
    }
}

fn button(name: &'static str, height: f32) -> El<&'static str> {
    let button = layers([]).height(height).name(name).held(LIT);
    button.press(Offer::Ready(name))
}

/// Rows that scroll, each a button.
fn rows(_: &Around) -> El<&'static str> {
    let rows = ["a", "b", "c", "d", "e", "f"].map(|name| button(name, 100.0));
    scroll("rows", column(rows))
}

#[test]
fn a_tap_presses_what_it_was_on() {
    let mut hand = hand(rows);
    hand.tap(50.0, 150.0);
    assert_eq!(hand.did(), ["b"]);
}

#[test]
fn a_drag_scrolls_and_presses_nothing() {
    let mut hand = hand(rows);
    hand.down(50.0, 250.0);
    for y in [245.0, 235.0, 215.0, 195.0] {
        hand.passes(16);
        hand.to(50.0, y);
    }
    hand.up(50.0, 195.0);
    // What it took to become a drag is not part of it.
    assert_eq!(hand.at("a").y, -40.0);
    assert!(hand.did().is_empty());
    assert!(!hand.is_lit());
}

#[test]
fn what_scrolls_lights_up_only_under_a_finger_that_stays() {
    let mut hand = hand(rows);
    hand.down(50.0, 150.0);
    hand.passes(100);
    assert!(!hand.is_lit());
    hand.passes(60);
    assert!(hand.is_lit());
    hand.to(50.0, 120.0);
    assert!(!hand.is_lit(), "it scrolls now");
    // One too quick to have lit up says so afterwards, and is dark again.
    let mut hand = self::hand(rows);
    hand.tap(50.0, 150.0);
    assert!(hand.is_lit());
    hand.passes(110);
    assert!(!hand.is_lit());
}

#[test]
fn a_finger_may_leave_a_button_and_come_back_where_nothing_scrolls() {
    let one = |_: &Around| column([button("one", 50.0), space()]);
    let mut hand = hand(one);
    hand.down(50.0, 25.0);
    assert!(hand.is_lit(), "at once");
    hand.to(50.0, 200.0);
    assert!(!hand.is_lit());
    hand.to(50.0, 60.0);
    assert!(hand.is_lit());
    hand.to(50.0, 200.0);
    hand.up(50.0, 200.0);
    assert!(hand.did().is_empty());
    hand.down(50.0, 25.0);
    hand.up(50.0, 60.0);
    assert_eq!(hand.did(), ["one"]);
}

#[test]
fn what_the_system_takes_is_not_done() {
    let mut hand = hand(rows);
    hand.down(50.0, 150.0);
    hand.passes(200);
    hand.touch(Touching::Taken, 50.0, 150.0);
    assert!(!hand.is_lit());
    hand.up(50.0, 150.0);
    assert!(hand.did().is_empty());
}

#[test]
fn a_small_button_is_hit_from_beside_it_but_not_through_another() {
    let small = |_: &Around| {
        let close = || button("close", 20.0).width(20.0);
        let card = row([space(), close()]).height(100.0).pad(30.0);
        let two = ["left", "right"].map(|name| button(name, 20.0).width(20.0));
        column([
            card.name("card").press(Offer::Ready("card")),
            row(two).height(60.0),
        ])
    };
    // The button is from 350 to 370, and 40 to 60 down.
    for (x, y, did) in [
        (340.0, 50.0, "close"),
        (360.0, 70.0, "close"),
        (330.0, 50.0, "card"),
        (12.0, 145.0, "left"),
        (25.0, 145.0, "right"),
        (15.0, 145.0, "left"),
    ] {
        let mut hand = hand(small);
        hand.tap(x, y);
        assert_eq!(hand.did(), [did], "at {x},{y}");
    }
}

#[test]
fn the_menu_of_what_is_held_is_told_with_its_place() {
    let screen = |_: &Around| {
        let item = Item::Do {
            name: "Settle".to_owned(),
            offer: Offer::Ready("settle"),
            ticked: false,
            shortcut: None,
        };
        column([button("row", 60.0).round(8.0).second_menu(vec![item])])
    };
    let mut hand = hand(screen);
    assert_eq!(hand.turns.menu(point(50.0, 200.0)), None);
    hand.down(50.0, 30.0);
    let menu = hand.turns.menu(point(50.0, 30.0)).unwrap();
    assert_eq!(menu.of.rect, hand.at("row"));
    assert_eq!(menu.of.radii, [8.0; 4]);
    hand.touch(Touching::Taken, 50.0, 30.0);
    let MenuItem::Item { number, .. } = menu.items[0] else {
        panic!("it has one");
    };
    hand.turns.input(Input::Chosen(number), hand.now);
    assert_eq!(hand.did(), ["settle"]);
}

#[test]
fn a_swipe_is_told_which_ways_there_is_something_to_see() {
    let screen = |_: &Around| {
        let wide = layers([]).size(1000.0, 50.0);
        column([sideways("wide", wide).name("wide"), say("words")])
    };
    let mut hand = hand(screen);
    assert_eq!(hand.turns.sideways(point(50.0, 25.0)), [false, true]);
    assert_eq!(hand.turns.sideways(point(50.0, 60.0)), [false; 2]);
    hand.down(200.0, 25.0);
    hand.to(180.0, 25.0);
    hand.to(100.0, 40.0);
    assert_eq!(hand.turns.sideways(point(50.0, 25.0)), [true; 2]);
}

#[test]
fn a_view_of_the_systems_has_the_height_it_says_and_the_keyboard() {
    let screen = |around: &Around| {
        let [_, _, bottom, _] = around.clear();
        column([
            space().grow_down(),
            hosted(7)
                .name("field")
                .most_height(90.0)
                .takes_keys(Some(1)),
        ])
        .pads([0.0, 0.0, bottom, 0.0])
    };
    let hand = hand(screen);
    assert!(
        hand.at("field").height > 0.0,
        "so that its width can be told"
    );
    let tall = |height: f32| {
        let tall = Input::PageTall { page: 7, height };
        hand.turns.input(tall, hand.now);
        hand.at("field")
    };
    assert_eq!((tall(40.0).y, tall(40.0).height), (260.0, 40.0));
    assert_eq!(tall(500.0).height, 90.0);
    assert_eq!(hand.turns.wants().keyboard, Keyboard::Page(7));
    let phone = Phone {
        edges: [50.0, 0.0, 30.0, 0.0],
        keyboard: 120.0,
        ..Phone::NONE
    };
    hand.turns.around(Around { phone, ..AROUND }, hand.now);
    assert_eq!(hand.at("field").bottom(), 180.0);
    hand.turns.input(Input::PageLostKeys(7), hand.now);
    assert_eq!(hand.turns.wants().keyboard, Keyboard::Keys);
}

#[test]
fn a_menu_opened_by_a_tap_is_told_what_was_pressed() {
    let screen = |_: &Around| {
        let menu = vec![Item::Line];
        column([layers([]).height(50.0).name("more").menu(menu)])
    };
    let mut hand = hand(screen);
    let asked = Rc::new(Asked::default());
    let window: Rc<dyn Window> = asked.clone();
    hand.turns.in_window(&window);
    hand.tap(50.0, 25.0);
    let asks = asked.0.borrow();
    let Some(Ask::Menu { of, .. }) = asks.first() else {
        panic!("it opens one");
    };
    assert_eq!(*of, Some(hand.at("more")));
}

/// Twenty screens of it.
fn long(_: &Around) -> El<&'static str> {
    let rows = column([
        button("top", 100.0),
        layers([]).height(5800.0),
        button("end", 100.0),
    ]);
    scroll("long", rows)
}

#[test]
fn what_is_let_go_coasts_alike_however_often_it_is_drawn() {
    let went = |fingers, frame: u64| {
        let mut hand = hand(long);
        hand.uses(fingers);
        hand.flick(point(50.0, 250.0), point(50.0, 170.0), 80);
        let from = hand.at("top").y;
        for _ in 0..4000 / frame {
            hand.passes(frame);
        }
        assert_eq!(
            hand.turns.wants().frame.filter(|at| at.is_zero()),
            None,
            "it rests"
        );
        hand.at("top").y - from
    };
    // At 1000 points a second.
    for (fingers, far) in [(Fingers::Apple, -499.0), (Fingers::Android, -194.0)] {
        for frame in [4, 16, 40] {
            let went = went(fingers, frame);
            assert!((went - far).abs() <= 1.0, "{fingers:?} {frame}: {went}");
        }
    }
}

#[test]
fn a_finger_that_rests_before_it_lifts_leaves_it_there() {
    let mut hand = hand(long);
    hand.down(50.0, 250.0);
    hand.passes(8);
    hand.to(50.0, 200.0);
    hand.passes(8);
    hand.to(50.0, 150.0);
    hand.passes(60);
    hand.up(50.0, 150.0);
    hand.passes(100);
    assert_eq!(hand.at("top").y, -50.0);
}

#[test]
fn a_touch_stops_a_coast_and_presses_nothing_and_a_flick_during_one_adds_to_it() {
    let flicks = |fingers, times: usize| {
        let mut hand = hand(long);
        hand.uses(fingers);
        for _ in 0..times {
            hand.flick(point(50.0, 250.0), point(50.0, 170.0), 80);
            hand.passes(50);
        }
        let from = hand.at("top").y;
        hand.passes(50);
        hand.at("top").y - from
    };
    assert!(flicks(Fingers::Apple, 2) < 1.4 * flicks(Fingers::Apple, 1));
    let (one, two) = (flicks(Fingers::Android, 1), flicks(Fingers::Android, 2));
    assert!((one - two).abs() <= 1.0);

    let mut hand = hand(long);
    hand.flick(point(50.0, 250.0), point(50.0, 170.0), 80);
    hand.passes(50);
    hand.down(50.0, 20.0);
    let caught = hand.at("top").y;
    hand.passes(300);
    assert!(!hand.is_lit());
    assert_eq!(hand.at("top").y, caught);
    // It has it at once, with no way to stray first.
    hand.to(50.0, 23.0);
    assert_eq!(hand.at("top").y, caught + 3.0);
    hand.passes(100);
    hand.up(50.0, 23.0);
    hand.passes(100);
    assert_eq!(hand.at("top").y, caught + 3.0);
    assert!(hand.did().is_empty());
}

#[test]
fn an_end_gives_way_under_a_finger_and_comes_back() {
    let mut hand = hand(long);
    let pull = |hand: &mut Hand| {
        hand.down(50.0, 50.0);
        hand.to(50.0, 60.0);
        hand.to(50.0, 160.0);
        hand.passes(60);
    };
    pull(&mut hand);
    // (1 - 1/(0.55 x 100/300 + 1)) x 300
    assert_eq!(hand.at("top").y, 46.0);
    hand.up(50.0, 160.0);
    hand.passes(100);
    let back = hand.at("top").y;
    assert!((30.0..40.0).contains(&back), "{back}");
    // Taken on its way it stays where it is.
    hand.down(50.0, 100.0);
    hand.passes(200);
    assert_eq!(hand.at("top").y, back);
    hand.up(50.0, 100.0);
    hand.passes(1100);
    assert_eq!(hand.at("top").y, 0.0);

    // Flung back from there it goes on past its start.
    pull(&mut hand);
    hand.up(50.0, 160.0);
    hand.passes(20);
    hand.flick(point(50.0, 200.0), point(50.0, 180.0), 16);
    hand.passes(600);
    assert!(hand.at("top").y < -100.0, "{}", hand.at("top").y);

    // Flung at its start it goes past it, and is back.
    hand.passes(4000);
    hand.flick(point(50.0, 50.0), point(50.0, 290.0), 64);
    let mut most = 0.0_f32;
    for _ in 0..200 {
        hand.passes(16);
        most = most.max(hand.at("top").y);
    }
    assert!((20.0..200.0).contains(&most), "{most}");
    assert_eq!(hand.at("top").y, 0.0);
}

#[test]
fn an_end_on_android_stretches_what_is_drawn_and_moves_nothing() {
    let screen = |_: &Around| {
        let rows = [layers([]).height(100.0), layers([]).height(100.0).fill(LIT)];
        let rows = rows.into_iter().chain([layers([]).height(900.0)]);
        scroll("rows", column(rows).name("rows"))
    };
    let mut hand = hand(screen);
    hand.uses(Fingers::Android);
    let lit = |hand: &mut Hand| {
        let frame = hand.passes(0);
        let Layer::Paint(paints) = &frame.layers[0] else {
            panic!("there is no page");
        };
        let mut shapes = paints.iter().filter_map(|paint| match &paint.what {
            What::Shape(it) if it.fill[0] == LIT.light => Some(it.at.rect),
            _ => None,
        });
        shapes.next().expect("it is there")
    };
    let was = lit(&mut hand);
    hand.down(50.0, 50.0);
    hand.to(50.0, 60.0);
    hand.to(50.0, 260.0);
    assert_eq!(hand.at("rows").y, 0.0);
    // Of a pull of two thirds, 2.7 parts in a hundred.
    let now = lit(&mut hand);
    assert_eq!((now.y, now.bottom()), (was.y + 3.0, was.bottom() + 5.0));
    hand.up(50.0, 260.0);
    hand.passes(1100);
    assert_eq!(lit(&mut hand), was);
}

#[test]
fn what_goes_sideways_coasts_and_gives_way_too() {
    let screen = |_: &Around| {
        let wide = row([
            button("one", 50.0).width(500.0).stiff(),
            button("two", 50.0).width(500.0).stiff(),
        ]);
        column([sideways("wide", wide)])
    };
    let mut hand = hand(screen);
    hand.flick(point(250.0, 25.0), point(210.0, 25.0), 80);
    let from = hand.at("one").x;
    hand.passes(3000);
    assert!((hand.at("one").x - from + 249.0).abs() <= 1.0);
    hand.flick(point(350.0, 25.0), point(50.0, 25.0), 80);
    for _ in 0..4 {
        hand.passes(16);
    }
    assert!(hand.at("two").right() < 390.0, "past its end");
    for _ in 0..80 {
        hand.passes(16);
    }
    assert_eq!(hand.at("two").right(), 400.0);
    assert!(hand.did().is_empty());
}

#[test]
fn a_drag_keeps_to_the_way_it_began() {
    let screen = |_: &Around| {
        let wide = layers([]).name("wide").size(2000.0, 200.0);
        scroll(
            "all",
            column([sideways("table", wide), layers([]).height(900.0)]),
        )
    };
    let mut hand = hand(screen);
    hand.down(200.0, 100.0);
    hand.to(185.0, 95.0);
    hand.to(180.0, 20.0);
    assert_eq!((hand.at("wide").x, hand.at("wide").y), (-5.0, 0.0));
    hand.passes(100);
    hand.up(180.0, 20.0);
    hand.down(200.0, 100.0);
    hand.to(195.0, 85.0);
    hand.to(100.0, 80.0);
    assert_eq!((hand.at("wide").x, hand.at("wide").y), (-5.0, -5.0));
}

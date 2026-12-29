//! Fingers on made-up screens.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use accesskit::Role;

use crate::access::for_fingers;
use crate::brush::Brush;
use crate::color::Shade;
use crate::el::*;
use crate::geom::{Point, Rect, point, rect};
use crate::layout::Shop;
use crate::list::{RowId, list, list_of};
use crate::paint::{Frame, Layer, What};
use crate::steps;
use crate::tests::{AROUND, say, theme};
use crate::turns::{App, Turns};
use crate::ui::Ui;
use crate::window::{
    Around, Ask, Button, Content, Fingers, Input, Keyboard, MenuItem, Phone, Time, Touch, Touching,
    Window,
};

const LIT: Shade = Shade::hex(0x00FF00, 0x00FF00);

type Draws = fn(&Around, &Made) -> El<&'static str>;

struct Made {
    draws: Draws,
    said: Rc<Vec<u32>>,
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
        (self.draws)(around, self)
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
    let turns = Turns::new(
        Made {
            draws,
            did,
            said: Rc::new((0..40).collect()),
        },
        theme(),
    );
    turns.around(AROUND, Time::ZERO);
    // Nobody touches what was never drawn.
    turns.frame(Time::ZERO);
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
fn rows(_: &Around, _: &Made) -> El<&'static str> {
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
    let one = |_: &Around, _: &Made| column([button("one", 50.0), space()]);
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

/// Drawn on, among rows that scroll. It says how far what was drawn goes.
struct Paper;
struct Stroke(Option<[Point; 2]>);

impl Filling<&'static str> for Paper {
    type Kept = Stroke;
    fn make(&self) -> Stroke {
        Stroke(None)
    }
    fn update(&self, _: &mut Stroke) {}
}

impl Kept<&'static str> for Stroke {
    fn widths(&mut self, _: &mut Shop) -> (f32, f32) {
        (0.0, 100.0)
    }
    fn height(&mut self, _: &mut Shop, _: f32) -> f32 {
        100.0
    }
    fn paint(&mut self, _: &mut Shop, _: Rect, _: &mut Brush) {}
    fn input(&mut self, input: &Input, _: Rect, _: Time) -> Came<&'static str> {
        let mut came = Came::default();
        match (input, &mut self.0) {
            (Input::Down(press), drawn) => *drawn = Some([press.at; 2]),
            (Input::Moved(to), Some(drawn)) => drawn[1] = *to,
            (Input::Up(_), drawn) => {
                came.actions.extend(match drawn.take() {
                    Some([from, to]) if to - from == point(0.0, 60.0) => Some("drew"),
                    Some([from, to]) if to != from => Some("drew something else"),
                    _ => None,
                });
            }
            _ => {}
        }
        came
    }
    fn takes_presses(&self) -> bool {
        true
    }
    fn takes_drags(&self) -> bool {
        true
    }
    fn said(&self) -> String {
        "paper".to_owned()
    }
}

#[test]
fn a_finger_draws_from_where_it_came_down_on_what_takes_that_and_scrolls_nothing() {
    let page = |_: &Around, _: &Made| {
        let paper = slot("paper", Paper);
        scroll("page", column([paper, button("under", 400.0)]))
    };
    let mut hand = hand(page);
    for how in [Touching::Taken, Touching::Up] {
        hand.down(50.0, 20.0);
        for y in [30.0, 50.0, 80.0] {
            hand.passes(16);
            hand.to(50.0, y);
        }
        assert!(hand.did().is_empty());
        hand.touch(how, 50.0, 80.0);
    }
    assert_eq!(hand.did(), ["drew"]);
    assert_eq!(hand.at("under").y, 100.0);
}

#[test]
fn a_small_button_is_hit_from_beside_it_but_not_through_another() {
    let small = |_: &Around, _: &Made| {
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
    let screen = |_: &Around, _: &Made| {
        let item = Item::new("Settle", Offer::Ready("settle"));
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
    let screen = |_: &Around, _: &Made| {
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
fn a_card_slides_what_is_in_it_and_keeps_every_swipe_but_the_edges() {
    let screen = |_: &Around, _: &Made| {
        let wide = layers([]).size(1000.0, 50.0).name("inner");
        let head = row([say("rust")]).height(30.0);
        let card = column([head, sideways("wide", wide)])
            .pads([0.0, 0.0, 12.0, 12.0])
            .fill(Shade::hex(0xEEEEEE, 0x222222))
            .slides_whole();
        let fits = column([say("short")])
            .fill(Shade::hex(0xEEEEEE, 0x222222))
            .slides_whole();
        column([card, fits.name("fits")]).pad_xy(10.0, 0.0)
    };
    let mut hand = hand(screen);
    hand.uses(Fingers::Apple);
    let (head, foot) = (15.0, 86.0);
    let goes = |hand: &Hand, x: f32, y: f32| hand.turns.sideways(point(x, y));
    for y in [head, 50.0, foot] {
        assert_eq!(goes(&hand, 200.0, y), [true; 2], "at its start, {y} down");
        assert_eq!(goes(&hand, 15.0, y), [false, true], "from the left edge");
        assert_eq!(goes(&hand, 385.0, y), [true, false], "from the right edge");
    }
    let fits = hand.at("fits").y + 5.0;
    assert_eq!(goes(&hand, 200.0, fits), [false; 2], "it has nowhere to go");

    for y in [head, foot] {
        let was = hand.at("inner").x;
        hand.down(200.0, y);
        hand.to(180.0, y);
        hand.to(120.0, y);
        hand.passes(100);
        hand.up(120.0, y);
        hand.passes(2000);
        assert_eq!(hand.at("inner").x, was - 60.0, "from {y} down");
    }
}

#[test]
fn a_view_of_the_systems_has_the_height_it_says_and_the_keyboard() {
    let screen = |around: &Around, _: &Made| {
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
fn a_view_with_the_keyboard_stays_in_sight_as_the_keyboard_comes_up() {
    let screen = |around: &Around, _: &Made| {
        let [_, _, bottom, _] = around.clear();
        let field = hosted(7).name("field").most_height(90.0);
        let form = column([space().height(200.0), field, space().height(400.0)]);
        column([scroll("form", form).fades(Shade::hex(0, 0))]).pads([0.0, 0.0, bottom, 0.0])
    };
    let mut hand = hand(screen);
    let tall = Input::PageTall {
        page: 7,
        height: 40.0,
    };
    hand.turns.input(tall, hand.now);
    hand.turns.input(Input::PageHasKeys(7), hand.now);
    hand.passes(1_000);
    assert_eq!(hand.at("field").y, 200.0, "it was in sight");
    let phone = Phone {
        keyboard: 150.0,
        ..Phone::NONE
    };
    hand.turns.around(Around { phone, ..AROUND }, hand.now);
    hand.passes(16);
    hand.passes(1_000);
    let field = hand.at("field");
    let clear = field.y >= 28.0 && field.bottom() <= 150.0 - 28.0;
    assert!(clear, "{field:?} is under a faded end");
    hand.flick(point(200.0, 100.0), point(200.0, 20.0), 200);
    hand.passes(3_000);
    assert!(
        hand.at("field").y < field.y,
        "the person may scroll it away"
    );
}

#[test]
fn a_menu_opened_by_a_tap_is_told_what_was_pressed() {
    let screen = |_: &Around, _: &Made| {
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
fn long(_: &Around, _: &Made) -> El<&'static str> {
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

    // Flung at its start it goes past it, slower and slower with no stumble
    // where it meets it, and is back.
    hand.passes(4000);
    hand.flick(point(50.0, 50.0), point(50.0, 290.0), 64);
    let mut was = hand.at("top").y;
    let steps: Vec<f32> = (0..200)
        .map(|_| {
            hand.passes(16);
            let is = hand.at("top").y;
            is - std::mem::replace(&mut was, is)
        })
        .collect();
    // The first begins as far behind the finger as the last frame was.
    let out = steps[1..].iter().take_while(|step| **step > 0.0);
    let out: Vec<_> = out.collect();
    let slows = out.windows(2).all(|two| *two[1] <= *two[0] + 1.0);
    assert!(out.len() > 3 && slows, "{steps:?}");
    assert!(steps.iter().any(|step| *step < 0.0));
    assert_eq!(was, 0.0);
}

#[test]
fn an_end_on_android_stretches_what_is_drawn_and_moves_nothing() {
    let screen = |_: &Around, _: &Made| {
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
fn a_page_that_was_pulled_past_its_end_takes_a_press_as_soon_as_it_rests() {
    let mut hand = hand(long);
    hand.uses(Fingers::Android);
    hand.down(50.0, 50.0);
    hand.to(50.0, 60.0);
    hand.to(50.0, 90.0);
    hand.up(50.0, 90.0);
    hand.passes(500);
    hand.down(50.0, 50.0);
    hand.passes(60);
    hand.up(50.0, 50.0);
    assert_eq!(hand.did(), ["top"]);
}

#[test]
fn on_an_iphone_a_page_pulled_past_its_end_takes_a_press_before_it_is_all_the_way_back() {
    let mut hand = hand(long);
    hand.uses(Fingers::Apple);
    hand.down(50.0, 50.0);
    hand.to(50.0, 60.0);
    hand.to(50.0, 90.0);
    hand.up(50.0, 90.0);
    hand.passes(500);
    hand.down(50.0, 50.0);
    hand.passes(60);
    hand.up(50.0, 50.0);
    assert_eq!(hand.did(), ["top"]);
}

#[test]
fn what_goes_sideways_coasts_and_gives_way_too() {
    let screen = |_: &Around, _: &Made| {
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
    let screen = |_: &Around, _: &Made| {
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

/// A chat that follows its end, over the keyboard.
fn chat(around: &Around, made: &Made) -> El<&'static str> {
    let [top, _, bottom, _] = around.clear();
    let row = |at: &u32| layers([say(&format!("row {at}"))]).height(50.0);
    let rows = list("chat", made.said.clone(), |at| RowId::of(at), row);
    rows.follows().el().pads([top, 0.0, bottom, 0.0])
}

impl Hand {
    fn keyboard(&self, keyboard: f32) {
        let phone = Phone {
            keyboard,
            edges: [40.0, 0.0, 20.0, 0.0],
            ..Phone::NONE
        };
        self.turns.around(Around { phone, ..AROUND }, self.now);
    }

    fn arrives(&self, row: u32) {
        let news = move |app: &mut Made| {
            Rc::make_mut(&mut app.said).push(row);
            Vec::new()
        };
        self.turns.raise(news, self.now);
    }
}

#[test]
fn the_keyboard_lifts_the_newest_rows_frame_by_frame_and_no_others() {
    let mut hand = hand(chat);
    hand.keyboard(0.0);
    assert_eq!(hand.at("row 39").bottom(), 280.0);
    for up in [0.0, 13.0, 55.0, 120.0, 180.0, 90.0, 3.0] {
        hand.passes(8);
        hand.keyboard(up);
        assert_eq!(hand.at("row 39").bottom(), 300.0 - f32::max(up, 20.0));
    }
    // Further up it covers what is read, and moves nothing.
    hand.keyboard(0.0);
    hand.flick(point(50.0, 100.0), point(50.0, 200.0), 200);
    hand.passes(4000);
    let was = hand.at("row 30").y;
    for up in [60.0, 180.0, 0.0] {
        hand.keyboard(up);
        assert_eq!(hand.at("row 30").y, was);
    }
}

#[test]
fn a_finger_that_drags_the_keyboard_away_has_the_rows_with_it() {
    for keyboard_first in [true, false] {
        let mut hand = hand(chat);
        hand.keyboard(150.0);
        hand.down(50.0, 100.0);
        hand.to(50.0, 110.0);
        let was = hand.at("row 38").y;
        for down in [5.0, 30.0, 90.0, 140.0] {
            hand.passes(8);
            if keyboard_first {
                hand.keyboard(150.0 - down);
            }
            hand.to(50.0, 110.0 + down);
            hand.keyboard(150.0 - down);
            assert_eq!(hand.at("row 38").y, was + down);
        }
    }
}

#[test]
fn rows_that_arrive_do_not_move_what_a_finger_holds() {
    let mut hand = hand(chat);
    hand.keyboard(0.0);
    hand.down(50.0, 100.0);
    hand.to(50.0, 111.0);
    hand.to(50.0, 112.0);
    let was = hand.at("row 38").y;
    // Longer than a pad is given to say that its fingers left.
    hand.passes(3000);
    hand.arrives(40);
    hand.passes(16);
    assert_eq!(hand.at("row 38").y, was);
    hand.up(50.0, 112.0);
    // It reads the rows there were, and goes back to the end for new ones.
    hand.flick(point(50.0, 250.0), point(50.0, 50.0), 80);
    hand.passes(3000);
    hand.arrives(41);
    hand.passes(16);
    assert_eq!(hand.at("row 41").bottom(), 280.0);
}

#[test]
fn words_a_finger_selected_stay_as_rows_arrive_for_as_long_as_they_show() {
    let selects = |around: &Around, made: &Made| chat(around, made).selects();
    let mut hand = hand(selects);
    hand.keyboard(0.0);
    let was = hand.at("row 38").y;
    hand.rests(10.0, was + 5.0);
    hand.up(10.0, was + 5.0);
    assert!(hand.menu().is_some());
    for row in 40..44 {
        hand.arrives(row);
        hand.passes(500);
    }
    assert_eq!(hand.at("row 38").y, was);
    assert!(hand.menu().is_some());
    // Left behind, they hold nobody who goes back to the end.
    hand.flick(point(50.0, 250.0), point(50.0, 50.0), 80);
    hand.passes(3000);
    hand.flick(point(50.0, 250.0), point(50.0, 50.0), 80);
    hand.passes(3000);
    hand.arrives(44);
    hand.passes(16);
    assert_eq!(hand.at("row 44").bottom(), 280.0);
}

/// Words to select in a chat, and a menu of its own for them.
fn prose(around: &Around, _: &Made) -> El<&'static str> {
    let [_, _, bottom, _] = around.clear();
    let own = |_: &str| vec![Item::new("Quote", Offer::Ready("quote"))];
    let all = Rc::new((0..30).collect::<Vec<u32>>());
    let row = |at: &u32| layers([say(&format!("alpha{at} beta{at} gamma{at}"))]).height(50.0);
    let rows = list("prose", all, |at| RowId::of(at), row);
    layers([
        rows.el().pads([0.0, 0.0, bottom, 0.0]).selects_with(own),
        button("over", 50.0).fill(RED).level(Align::End),
    ])
}

const RED: Shade = Shade::hex(0xFF0000, 0xFF0000);

impl Hand {
    fn picked(&self) -> Option<String> {
        self.turns.look(|_, ui| ui.picked_words())
    }

    fn rests(&mut self, x: f32, y: f32) {
        self.down(x, y);
        // The window was told when to look again.
        let due = self.turns.wants().frame.expect("it waits");
        assert!(due <= self.now + Duration::from_millis(500));
        self.passes(500);
    }

    fn menu(&self) -> Option<(Vec<String>, Rect)> {
        let menu = self.turns.wants().over_words?;
        let names = menu.items.iter().map(|item| match item {
            MenuItem::Item { name, .. } => name.clone(),
            other => panic!("{other:?}"),
        });
        Some((names.collect(), menu.of.rect))
    }

    fn choose(&self, name: &str) {
        let number = self.turns.look(|_, ui| ui.item_named(name));
        let number = number.unwrap_or_else(|| panic!("no {name:?}"));
        self.turns.input(Input::Chosen(number), self.now);
    }
}

#[test]
fn a_finger_that_rests_on_words_takes_one_and_has_a_menu_as_it_lifts() {
    let mut hand = hand(prose);
    let asked = Rc::new(Asked::default());
    let window: Rc<dyn Window> = asked.clone();
    hand.turns.in_window(&window);
    let words = hand.at("alpha1 beta1 gamma1");
    let y = words.y + 8.0;
    hand.rests(10.0, y);
    assert_eq!(hand.picked().as_deref(), Some("alpha1"));
    assert_eq!(hand.turns.wants().ticks, 1);
    assert_eq!(hand.menu(), None);
    // On to more of them, a word at a time.
    hand.to(60.0, y);
    assert_eq!(hand.picked().as_deref(), Some("alpha1 beta1"));
    assert_eq!(
        hand.at("alpha1 beta1 gamma1").y,
        words.y,
        "it scrolls nothing"
    );
    hand.up(60.0, y);
    let (names, of) = hand.menu().unwrap();
    assert_eq!(names, ["Copy", "Quote", "Select All"]);
    assert!(of.x == 0.0 && of.right() > 60.0 && of.right() < words.right());

    // It goes while the list moves, and comes back beside the words.
    hand.down(300.0, 100.0);
    hand.to(300.0, 85.0);
    hand.to(300.0, 65.0);
    assert_eq!(hand.menu(), None);
    hand.passes(60);
    hand.up(300.0, 65.0);
    let (_, after) = hand.menu().unwrap();
    assert_eq!(after, of.moved(point(0.0, -20.0)));

    hand.choose("Copy");
    let Some(Ask::Copy(clip)) = asked.0.borrow_mut().pop() else {
        panic!("it copies");
    };
    assert_eq!(clip.text.as_deref(), Some("alpha1 beta1"));
    assert_eq!((hand.picked(), hand.menu()), (None, None));
}

#[test]
fn what_is_selected_ends_at_the_finger_as_soon_as_it_is_there() {
    let mut hand = hand(prose);
    let y = hand.at("alpha1 beta1 gamma1").y + 8.0;
    hand.rests(10.0, y);
    // Nothing else lays the screen out anew by then.
    (0..90).for_each(|_| drop(hand.passes(16)));
    let ends = |hand: &Hand| hand.turns.look(|_, ui| ui.picked_marks());
    let word = ends(&hand);
    hand.to(60.0, y);
    assert_ne!(ends(&hand), word);
}

#[test]
fn a_finger_that_selects_is_not_the_systems_to_go_back_with() {
    let mut hand = hand(prose);
    hand.uses(Fingers::Apple);
    let y = hand.at("alpha2 beta2 gamma2").y + 8.0;
    let sideways = |hand: &Hand, x: f32| hand.turns.sideways(point(x, y));
    hand.down(75.0, y);
    assert_eq!(sideways(&hand, 75.0), [false; 2], "it may be anything yet");
    hand.up(75.0, y);
    hand.passes(1000);

    hand.rests(75.0, y);
    assert_eq!(sideways(&hand, 75.0), [true; 2], "it selects");
    hand.to(200.0, y);
    assert_eq!(sideways(&hand, 75.0), [true; 2]);
    hand.up(200.0, y);
    assert_eq!(sideways(&hand, 75.0), [true; 2], "it is beside the words");
    let elsewhere = hand.turns.sideways(point(75.0, y + 100.0));
    assert_eq!(elsewhere, [false; 2], "it has let go");

    let (_, of) = hand.menu().unwrap();
    let handle = point(of.right(), of.bottom() + 6.0);
    assert_eq!(hand.turns.sideways(handle), [true; 2], "it would have one");
    hand.down(handle.x, handle.y);
    assert_eq!(sideways(&hand, of.right()), [true; 2], "it has a handle");
}

#[test]
fn a_finger_that_hesitates_on_words_selects_them_as_it_goes_sideways() {
    let after = |ms: u64, way: [f32; 2]| {
        let mut hand = hand(prose);
        hand.uses(Fingers::Apple);
        let y = hand.at("alpha2 beta2 gamma2").y + 8.0;
        hand.down(50.0, y);
        hand.passes(ms);
        let goes = hand.turns.sideways(point(50.0, y));
        hand.to(50.0 + way[0], y + way[1]);
        hand.to(50.0 + 2.0 * way[0], y + 2.0 * way[1]);
        (goes, hand.picked().is_some())
    };
    assert_eq!(after(100, [15.0, 0.0]), ([false; 2], false), "it swipes");
    assert_eq!(after(300, [15.0, 0.0]), ([true; 2], true));
    assert_eq!(after(300, [0.0, 15.0]), ([true; 2], false), "it scrolls");
}

#[test]
fn the_menu_beside_selected_words_is_of_what_they_are_now() {
    fn view(_: &Around, made: &Made) -> El<&'static str> {
        let said = format!("alpha {}", made.said.len());
        let whole: &'static str = said.clone().leak();
        let own = move |_: &str| vec![Item::new("Copy Message", Offer::Ready(whole))];
        column([say(&said)]).selects_with(own)
    }
    let mut hand = hand(view);
    hand.rests(10.0, 8.0);
    hand.up(10.0, 8.0);
    assert!(hand.menu().is_some());
    hand.arrives(100);
    hand.passes(16);
    let now = hand.turns.look(|made, _| made.said.len());
    assert!(hand.menu().is_some(), "the word is still selected");
    hand.choose("Copy Message");
    assert_eq!(hand.did(), [format!("alpha {now}")]);
}

#[test]
fn a_finger_takes_an_end_of_what_is_selected_by_its_handle_and_past_the_other() {
    for fingers in [Fingers::Apple, Fingers::Android] {
        let mut hand = hand(prose);
        hand.uses(fingers);
        let y = hand.at("alpha2 beta2 gamma2").y + 8.0;
        hand.rests(75.0, y);
        hand.up(75.0, y);
        assert_eq!(hand.picked().as_deref(), Some("beta2"));
        let (_, of) = hand.menu().unwrap();
        // From below its end, as a finger goes that is not to cover it.
        let grip = point(of.right(), of.bottom() + 6.0);
        hand.down(grip.x, grip.y);
        hand.to(grip.x + 5.0, grip.y + 50.0);
        hand.to(390.0, grip.y + 50.0);
        assert_eq!(
            hand.picked().as_deref(),
            Some("beta2 gamma2\nalpha3 beta3 gamma3")
        );
        let under = |hand: &Hand| hand.turns.wants().under_finger;
        let (_, caret) = under(&hand).expect("it covers what it goes by");
        let end = hand.at("alpha3 beta3 gamma3");
        assert!(end.holds(caret.centre() - point(1.0, 0.0)), "{caret:?}");
        // Past its start, which stays.
        hand.to(0.0, grip.y);
        assert_eq!(hand.picked().as_deref(), Some("alpha2 "));
        hand.up(0.0, grip.y);
        assert_eq!(under(&hand), None);
        // A tap elsewhere is done with it.
        hand.tap(300.0, 20.0);
        assert_eq!((hand.picked(), hand.menu()), (None, None));
    }
}

#[test]
fn an_end_on_android_goes_out_a_word_at_a_time_and_back_by_letters() {
    let ends = |fingers: Fingers, to: &[f32]| {
        let mut hand = hand(prose);
        hand.uses(fingers);
        let y = hand.at("alpha2 beta2 gamma2").y + 8.0;
        hand.rests(10.0, y);
        hand.up(10.0, y);
        assert_eq!(hand.picked().as_deref(), Some("alpha2"));
        let (_, of) = hand.menu().unwrap();
        hand.down(of.right(), of.bottom() + 6.0);
        let each = to.iter().map(|x| {
            hand.to(of.right() + x, of.bottom() + 6.0);
            hand.picked().unwrap()
        });
        each.collect::<Vec<_>>()
    };
    let went = ends(Fingers::Android, &[20.0, 26.0, 19.0, 26.0]);
    assert_eq!(went[..2], ["alpha2 beta2", "alpha2 beta2"]);
    let part = |said: &String| said.len() > "alpha2 ".len() && said.len() < "alpha2 beta2".len();
    assert!(went[2..].iter().all(part), "{went:?}");
    assert!(went[2].len() < went[3].len(), "{went:?}");
    assert!(ends(Fingers::Apple, &[20.0]).iter().all(part));
}

#[test]
fn a_double_tap_takes_a_word_and_two_taps_do_not() {
    for fingers in [Fingers::Apple, Fingers::Android] {
        let mut hand = hand(prose);
        hand.uses(fingers);
        let y = hand.at("alpha2 beta2 gamma2").y + 8.0;
        hand.tap(10.0, y);
        hand.passes(500);
        hand.tap(10.0, y);
        assert_eq!(hand.picked(), None);
        hand.passes(120);
        hand.down(12.0, y);
        assert_eq!(hand.picked().as_deref(), Some("alpha2"));
        assert_eq!(hand.menu(), None);
        hand.up(12.0, y);
        assert!(hand.menu().is_some());
        // The next is done with it, and one far from that is not its second.
        hand.passes(120);
        hand.tap(12.0, y - 100.0);
        assert_eq!((hand.picked(), hand.menu()), (None, None));
        hand.passes(120);
        hand.tap(12.0, y);
        assert_eq!(hand.picked(), None);
    }
}

#[test]
fn the_ends_of_what_is_selected_are_the_pages_until_it_leaves() {
    let mut hand = hand(prose);
    let y = hand.at("alpha2 beta2 gamma2").y + 8.0;
    assert_eq!(hand.turns.wants().grips, []);
    hand.rests(10.0, y);
    hand.up(10.0, y);
    let (_, of) = hand.menu().unwrap();
    let [first, last] = hand.turns.wants().grips[..] else {
        panic!("one for each end");
    };
    assert!(first.x <= of.x && last.right() >= of.right());
    hand.turns.leave(hand.now);
    assert_eq!((hand.picked(), hand.menu()), (None, None));
    assert_eq!(hand.turns.wants().grips, []);
}

#[test]
fn a_finger_that_selects_makes_the_list_run_near_its_end_and_over_the_keyboard() {
    let mut hand = hand(prose);
    hand.keyboard(100.0);
    hand.rests(10.0, 60.0);
    hand.to(10.0, 150.0);
    hand.passes(500);
    assert_eq!(hand.at("alpha0 beta0 gamma0").y, 0.0);
    hand.to(10.0, 190.0);
    for _ in 0..60 {
        hand.passes(16);
    }
    assert!(hand.at("alpha5 beta5 gamma5").y < 150.0);
    let picked = hand.picked().unwrap();
    assert!(
        picked.starts_with("alpha1 beta1 gamma1\nalpha2"),
        "{picked}"
    );
}

#[test]
fn a_finger_that_rests_on_a_word_near_an_end_has_that_word() {
    let mut hand = hand(prose);
    hand.keyboard(100.0);
    hand.rests(10.0, 190.0);
    let word = hand.picked();
    for _ in 0..60 {
        hand.passes(16);
    }
    assert_eq!(hand.at("alpha0 beta0 gamma0").y, 0.0);
    assert!(word.is_some_and(|word| !word.contains(' ')));
}

/// Rows to pick, but for the first.
fn lines(_: &Around, made: &Made) -> El<&'static str> {
    let row = |at: &u32| layers([say(&format!("row {at}"))]).height(20.0);
    let rows = list("lines", made.said.clone(), |at| RowId::of(at), row);
    let rows = rows.picks(|pick| {
        let how = if pick.dragged { "to" } else { "tap" };
        let said = format!("{} {how} {}", pick.from, pick.to);
        (*pick.from > 0).then(|| &*said.leak())
    });
    rows.el()
}

#[test]
fn a_finger_that_rests_on_a_row_picks_it_and_draws_the_rest_after_it() {
    for fingers in [Fingers::Apple, Fingers::Android] {
        let mut hand = hand(lines);
        hand.uses(fingers);
        hand.tap(50.0, 30.0);
        assert_eq!(hand.did(), ["1 tap 1"]);
        hand.rests(50.0, 50.0);
        hand.to(50.0, 95.0);
        assert_eq!(hand.did()[1..], ["2 to 2", "2 to 3", "2 to 4"]);
        assert_eq!(hand.at("row 0").y, 0.0, "it scrolls nothing");
        assert_eq!(hand.turns.wants().ticks, 2, "as it takes, and goes on");
        // The rows come to a finger near the end.
        hand.to(50.0, 290.0);
        for _ in 0..60 {
            hand.passes(16);
        }
        assert_eq!(hand.at("row 39").y, 280.0);
        hand.up(50.0, 290.0);
        let far = hand.did().len();
        hand.passes(500);
        assert_eq!(hand.did().len(), far);
    }
}

/// Every tenth row stays while those after it are read, below a bar that
/// covers the top.
fn headed(_: &Around, made: &Made) -> El<&'static str> {
    let row = |at: &u32| layers([say(&format!("row {at}"))]).height(20.0);
    let rows = list("headed", made.said.clone(), |at| RowId::of(at), row);
    rows.heads(|at| at % 10 == 0)
        .el()
        .pads([40.0, 0.0, 0.0, 0.0])
}

#[test]
fn a_head_stays_below_what_covers_the_top() {
    let mut hand = hand(headed);
    let mut to = |y: f32| {
        hand.down(50.0, 250.0);
        hand.to(50.0, 250.0 + y / 2.0);
        hand.to(50.0, 250.0 + y);
        hand.passes(200);
        hand.up(50.0, 250.0 + y);
        hand.passes(1000);
        [hand.at("row 0").y, hand.at("row 1").y]
    };
    let [head, first] = to(-60.0);
    assert_eq!(head, 40.0);
    assert!(first < 40.0, "{first}");
    assert_eq!(to(300.0), [40.0, 60.0]);
}

#[test]
fn a_row_somebody_writes_about_is_not_left_under_the_keyboard() {
    fn about(around: &Around, made: &Made) -> El<&'static str> {
        let [.., bottom, _] = around.clear();
        let row = |at: &u32| layers([say(&format!("row {at}"))]).height(20.0);
        let rows = list("about", made.said.clone(), |at| RowId::of(at), row);
        let list = rows.in_sight(Some(RowId::of(12))).el();
        column([list.grow_down(), column([]).height(bottom)])
    }
    let mut hand = hand(about);
    assert_eq!(hand.at("row 12").y, 240.0);
    hand.keyboard(120.0);
    hand.passes(16);
    assert_eq!(hand.at("row 12").y, 160.0);
    // Where the reader takes it from there is theirs to say.
    hand.down(50.0, 150.0);
    hand.to(50.0, 60.0);
    hand.to(50.0, 20.0);
    hand.passes(200);
    hand.up(50.0, 20.0);
    hand.passes(1000);
    assert!(hand.at("row 12").y < 140.0);
}

#[test]
fn a_finger_that_rests_where_there_is_no_row_to_pick_may_still_scroll() {
    let mut hand = hand(lines);
    hand.rests(50.0, 10.0);
    hand.to(50.0, 0.0);
    hand.to(50.0, -40.0);
    assert!(hand.did().is_empty());
    assert!(hand.at("row 2").y < 40.0);
}

#[test]
fn handles_are_over_the_words_and_under_what_is_over_the_list() {
    let mut hand = hand(prose);
    let y = hand.at("alpha4 beta4 gamma4").y + 8.0;
    hand.rests(10.0, y);
    hand.up(10.0, y);
    let frame = hand.passes(0);
    let Layer::Paint(paints) = &frame.layers[0] else {
        panic!("there is no page");
    };
    let place = |of: &dyn Fn(&What) -> bool| paints.iter().rposition(|it| of(&it.what));
    let shape = |shade: Shade| {
        place(&move |what| matches!(what, What::Shape(it) if it.fill[0] == shade.light))
    };
    let handle = shape(theme::<()>().ring).expect("there are two");
    let words = place(&|what| matches!(what, What::Text(it) if it.at.y < 240.0));
    assert!(words < Some(handle) && Some(handle) < shape(RED));
}

#[test]
fn something_among_words_that_has_a_menu_opens_it_and_the_words_around_it_do_not() {
    let screen = |_: &Around, _: &Made| {
        let file = say("a file").second_menu(vec![Item::Line]);
        let words = column([say("words around it"), file]);
        let all = column([words.selects()]).second_menu(vec![Item::Line]);
        scroll("all", all)
    };
    let hand = hand(screen);
    let menu = |what: &str| {
        let at = hand.at(what).centre();
        hand.turns.look(|_, ui| ui.menu_held(at)).is_some()
    };
    assert!(menu("a file"));
    assert!(!menu("words around it"));
}

#[test]
fn a_button_among_words_is_pressed_however_long_it_is_held() {
    let screen = |_: &Around, _: &Made| {
        let button = layers([say("press me")])
            .height(50.0)
            .press(Offer::Ready("it"));
        scroll("all", column([say("words around it"), button]).selects())
    };
    let mut hand = hand(screen);
    let at = hand.at("press me").centre();
    hand.down(at.x, at.y);
    hand.passes(2000);
    assert_eq!(hand.picked(), None);
    hand.up(at.x, at.y);
    assert_eq!(hand.did(), ["it"]);
}

impl steps::Player for Hand {
    type Action = &'static str;

    fn look<R>(&self, look: impl FnOnce(&mut Ui<&'static str>) -> R) -> R {
        self.turns.look(|_, ui| look(ui))
    }

    fn input(&mut self, input: Input) {
        self.turns.input(input, self.now);
    }

    fn now(&self) -> Time {
        self.now
    }

    fn write(&mut self, _: &str) -> bool {
        false
    }

    fn resize(&mut self, _: crate::geom::Size) {}

    fn passes(&mut self, ms: u64) {
        Hand::passes(self, ms);
    }
}

#[test]
fn a_script_has_fingers() {
    let play = |hand: &mut Hand, script: &str| {
        for step in steps::steps(script) {
            let step = steps::Step::read(step).unwrap().expect("it is one");
            steps::Player::does(hand, step).unwrap();
        }
    };
    let mut hand = self::hand(rows);
    play(&mut hand, "tap b; tap 50,250");
    assert_eq!(hand.did(), ["b", "c"]);
    let mut hand = self::hand(long);
    play(&mut hand, "swipe 50,250 50,170 80; wait 4000");
    let far = hand.at("top").y;
    assert!((far + 569.0).abs() < 8.0, "{far}");
    let mut hand = self::hand(prose);
    play(&mut hand, "hold 10,60 60,60; choose Quote");
    assert_eq!(hand.did(), ["quote"]);
}

#[test]
fn a_list_shows_where_it_is_between_what_lies_over_its_ends_and_goes_to_its_top() {
    let mut hand = hand(chat);
    hand.keyboard(150.0);
    let bar = |hand: &mut Hand| {
        let frame = hand.passes(16);
        let Layer::Paint(paints) = &frame.layers[0] else {
            panic!("there is no page");
        };
        paints.iter().find_map(|paint| match &paint.what {
            What::Shape(it) if it.at.rect.width == 3.0 => Some(it.at.rect),
            _ => None,
        })
    };
    assert_eq!(bar(&mut hand), None);
    hand.down(50.0, 80.0);
    hand.to(50.0, 91.0);
    hand.to(50.0, 92.0);
    let at = bar(&mut hand).expect("it scrolls");
    assert!(at.y > 40.0 && at.bottom() <= 150.0, "{at:?}");
    hand.passes(100);
    hand.up(50.0, 92.0);
    hand.turns.input(Input::ToTop, hand.now);
    hand.passes(500);
    assert_eq!(hand.at("row 0").y, 40.0);
}

#[test]
fn letting_go_goes_on_at_the_pace_the_finger_had() {
    let mut hand = hand(long);
    let ms = Duration::from_millis;
    let touch = |hand: &Hand, how, y: f32, when| {
        let at = point(50.0, y);
        let touch = Input::Touch(Touch { at, when, how });
        hand.turns.input(touch, when + ms(5));
    };
    // As on a phone: 1000 points a second, felt every 8 ms, told 5 ms later,
    // and drawn every 16 ms for 30 ms from then.
    touch(&hand, Touching::Down, 290.0, ms(100));
    let mut steps = Vec::new();
    let mut was = 0.0;
    for frame in 1..=20_u64 {
        for half in [2 * frame - 1, 2 * frame] {
            let when = ms(100 + 8 * half);
            match half {
                ..25 => touch(&hand, Touching::Moved, 290.0 - 8.0 * half as f32, when),
                25 => touch(&hand, Touching::Up, 90.0, when),
                _ => {}
            }
        }
        hand.now = ms(100 + 16 * frame + 30);
        hand.passes(0);
        let is = hand.at("top").y;
        steps.push(was - is);
        was = is;
    }
    // Past the first, which begins it.
    let even = steps[2..].iter().all(|step| (11.0..=17.0).contains(step));
    assert!(even, "{steps:?}");
}

#[test]
fn a_key_held_goes_on_until_it_is_let_go_and_waits_for_a_finger_beside_it() {
    let mut hand = hand(|_, _| {
        let key = |name| layers([]).size(100.0, 40.0).name(name);
        column([
            key("up").repeats().press(Offer::Ready("up")),
            key("tab").press(Offer::Ready("tab")),
        ])
    });
    hand.tap(50.0, 20.0);
    assert_eq!(hand.did(), ["up"], "a tap is once");
    hand.down(50.0, 20.0);
    for _ in 0..42 {
        hand.passes(16);
    }
    let held = hand.did().len() - 1;
    assert_eq!(held, 4, "after 400 ms, and then every 80");
    hand.to(50.0, 200.0);
    hand.passes(300);
    assert_eq!(hand.did().len(), 1 + held);
    hand.to(50.0, 20.0);
    for _ in 0..10 {
        hand.passes(16);
    }
    hand.up(50.0, 20.0);
    hand.passes(16);
    let back = hand.did().len();
    assert!(back > 1 + held);
    hand.passes(1_000);
    assert_eq!(hand.did().len(), back);

    hand.down(50.0, 60.0);
    hand.passes(1_000);
    hand.up(50.0, 60.0);
    assert_eq!(hand.did()[back..], ["tab"]);
}

#[test]
fn a_button_brings_the_keyboard_to_a_view_of_the_systems_and_puts_it_away() {
    let mut hand = hand(|_, _| {
        let key = |name| layers([]).size(100.0, 40.0).name(name);
        column([
            key("show").hands_keys(Some(7)),
            key("hide").hands_keys(None),
            key("tab").press(Offer::Ready("tab")),
            row([space().size(100.0, 40.0), hosted(7)]).leads_to_field(),
        ])
    });
    let keyboard = |hand: &Hand| hand.turns.wants().keyboard;
    for y in [20.0, 140.0] {
        hand.tap(50.0, y);
        assert_eq!(keyboard(&hand), Keyboard::Page(7), "at {y}");
        hand.tap(50.0, 100.0);
        assert_eq!(keyboard(&hand), Keyboard::Page(7), "a key leaves it");
        hand.tap(50.0, 60.0);
        assert_eq!(keyboard(&hand), Keyboard::Keys);
    }
}

/// Rows that scroll, each with two things after it and one before. The first
/// after "off" cannot be done.
fn pulled(_: &Around, _: &Made) -> El<&'static str> {
    let beside = |name| layers([]).width(70.0).name(name).press(Offer::Ready(name));
    let rows = ["a", "b", "off", "d", "e", "f"].map(|name| {
        let first = match name {
            "off" => layers([]).width(70.0).press(Offer::Off("not now".into())),
            _ => beside("settle"),
        };
        swiped(
            button(name, 100.0),
            vec![beside("pin")],
            vec![first, beside("delete")],
        )
    });
    scroll("rows", column(rows))
}

fn pulls(hand: &mut Hand, y: f32, from: f32, to: f32) {
    hand.flick(point(from, y), point(to, y), 160);
    // It lets go as slowly as it can, so that only how far counts.
    hand.passes(500);
}

#[test]
fn a_row_pulled_aside_stays_open_and_what_is_beside_it_can_be_pressed() {
    let mut hand = hand(pulled);
    pulls(&mut hand, 50.0, 300.0, 180.0);
    assert_eq!(hand.at("a").x, -140.0);
    assert_eq!(
        hand.at("settle"),
        rect(330.0, 0.0, 70.0, 100.0),
        "at the edge"
    );
    assert_eq!(hand.at("delete").x, 260.0);
    assert!(hand.did().is_empty());
    hand.tap(290.0, 50.0);
    assert_eq!(hand.did(), ["delete"]);
    hand.passes(500);
    assert_eq!(hand.at("a").x, 0.0);
    pulls(&mut hand, 50.0, 100.0, 180.0);
    assert_eq!(hand.at("a").x, 70.0);
    hand.tap(30.0, 50.0);
    assert_eq!(hand.did(), ["delete", "pin"]);
}

#[test]
fn a_touch_elsewhere_only_puts_an_open_row_back() {
    let open = || {
        let mut hand = hand(pulled);
        pulls(&mut hand, 50.0, 300.0, 180.0);
        hand
    };
    for y in [50.0, 150.0] {
        let mut hand = open();
        hand.tap(50.0, y);
        hand.passes(500);
        assert_eq!(hand.at("a").x, 0.0);
        assert!(hand.did().is_empty(), "nor is what it was on pressed");
    }
    let mut hand = open();
    hand.flick(point(50.0, 250.0), point(50.0, 200.0), 80);
    hand.passes(500);
    assert_eq!(hand.at("a").x, 0.0, "scrolled");
    let mut hand = open();
    pulls(&mut hand, 150.0, 300.0, 180.0);
    assert_eq!([hand.at("a").x, hand.at("b").x], [0.0, -140.0]);
}

#[test]
fn a_swipe_all_the_way_does_the_first() {
    let mut hand = hand(pulled);
    hand.down(380.0, 50.0);
    hand.to(360.0, 50.0);
    hand.to(120.0, 50.0);
    assert_eq!(hand.turns.wants().ticks, 1);
    hand.passes(200);
    assert_eq!(hand.at("settle").width, 240.0, "it has all the room");
    // Back from there it is not to be done, which the hand feels too.
    hand.to(200.0, 50.0);
    assert_eq!(hand.turns.wants().ticks, 2);
    hand.to(120.0, 50.0);
    hand.passes(200);
    hand.up(120.0, 50.0);
    assert_eq!(hand.did(), ["settle"]);
    hand.passes(500);
    assert_eq!(hand.at("a").x, 0.0);

    hand.down(380.0, 250.0);
    hand.to(360.0, 250.0);
    hand.to(100.0, 250.0);
    hand.passes(200);
    hand.up(100.0, 250.0);
    hand.passes(500);
    assert_eq!(hand.at("off").x, -140.0, "what cannot be done only shows");
    assert_eq!(hand.did(), ["settle"]);
}

#[test]
fn a_row_is_done_only_when_pulled_most_of_the_way_across() {
    for fingers in [Fingers::Apple, Fingers::Android] {
        // The finger's first 20 points only begin it.
        let pull = |to: f32, took: u64| {
            let mut hand = hand(pulled);
            hand.uses(fingers);
            if took > 0 {
                hand.flick(point(380.0, 50.0), point(to, 50.0), took);
            } else {
                hand.down(380.0, 50.0);
                hand.to(360.0, 50.0);
                hand.to(to, 50.0);
                hand.passes(200);
                hand.up(to, 50.0);
            }
            hand.passes(500);
            (hand.at("a").x, hand.did())
        };
        // A fifth of the row, and then short of all the way, however fast
        // it is let go.
        let open = (-140.0, Vec::new());
        assert_eq!(pull(280.0, 0), open, "{fingers:?}");
        assert_eq!(pull(140.0, 0), open, "{fingers:?}");
        assert_eq!(pull(150.0, 80), open, "{fingers:?}");
        assert_eq!(pull(130.0, 0), (0.0, vec!["settle"]), "{fingers:?}");
    }
}

#[test]
fn a_row_goes_back_when_the_system_takes_the_finger() {
    let mut hand = hand(pulled);
    hand.down(10.0, 50.0);
    hand.to(30.0, 50.0);
    hand.to(300.0, 50.0);
    hand.touch(Touching::Taken, 300.0, 50.0);
    hand.passes(500);
    assert_eq!(hand.at("a").x, 0.0);
    assert!(hand.did().is_empty());
}

#[test]
fn a_row_says_which_ways_it_can_be_pulled() {
    let ways = |_: &Around, _: &Made| {
        let end = || layers([]).width(70.0).press(Offer::Ready("end"));
        let one = swiped(button("one", 100.0), vec![], vec![end()]);
        column([one, button("two", 100.0)])
    };
    let hand = hand(ways);
    assert_eq!(hand.turns.sideways(point(50.0, 50.0)), [false, true]);
    assert_eq!(hand.turns.sideways(point(50.0, 150.0)), [false, false]);
}

/// Letters ten points wide, of which a finger that rests selects one.
struct Letters;
struct Chosen {
    letters: Option<[f32; 2]>,
    end: Option<usize>,
}

impl Filling<&'static str> for Letters {
    type Kept = Chosen;
    fn make(&self) -> Chosen {
        Chosen {
            letters: None,
            end: None,
        }
    }
    fn update(&self, _: &mut Chosen) {}
}

impl Kept<&'static str> for Chosen {
    fn widths(&mut self, _: &mut Shop) -> (f32, f32) {
        (0.0, 100.0)
    }
    fn height(&mut self, _: &mut Shop, _: f32) -> f32 {
        20.0
    }
    fn paint(&mut self, _: &mut Shop, _: Rect, _: &mut Brush) {}
    fn input(&mut self, input: &Input, _: Rect, _: Time) -> Came<&'static str> {
        let mut came = Came::default();
        match input {
            Input::Down(press) if press.button == Button::Second => came.actions.push("menu"),
            Input::Down(press) if press.clicks == 2 => {
                let from = (press.at.x / 10.0).floor() * 10.0;
                self.letters = Some([from, from + 10.0]);
            }
            Input::Moved(to) => {
                if let (Some(end), Some(letters)) = (self.end, &mut self.letters) {
                    letters[end] = to.x;
                }
            }
            Input::Up(_) => self.end = None,
            _ => {}
        }
        came
    }
    fn takes_presses(&self) -> bool {
        true
    }
    fn takes_holds(&self) -> bool {
        true
    }
    fn ends(&self) -> Option<[Rect; 2]> {
        Some(self.letters?.map(|x| rect(x, 0.0, 0.0, 20.0)))
    }
    fn take_end(&mut self, last: bool) {
        self.end = Some(usize::from(last));
    }
    fn unpick(&mut self) {
        self.letters = None;
    }
    fn does_with_picked(&self) -> Vec<Item<&'static str>> {
        vec![Item::new("Keep", Offer::Ready("kept"))]
    }
    fn said(&self) -> String {
        "letters".to_owned()
    }
}

#[test]
fn what_is_selected_in_something_kept_has_ends_to_take_and_a_menu_beside_it() {
    let page = |_: &Around, _: &Made| {
        let letters = slot("letters", Letters).height(20.0);
        column([letters, button("under", 100.0)])
    };
    let mut hand = hand(page);
    hand.rests(55.0, 10.0);
    assert_eq!(hand.menu(), None, "the finger is still down");
    hand.up(55.0, 10.0);
    let keep = || vec!["Keep".to_owned()];
    assert_eq!(hand.menu(), Some((keep(), rect(50.0, 0.0, 10.0, 20.0))));
    // The last end hangs under where it is, and goes as far as the finger does.
    hand.down(65.0, 25.0);
    hand.to(75.0, 35.0);
    assert_eq!(hand.menu(), None);
    hand.to(95.0, 35.0);
    hand.up(95.0, 35.0);
    assert_eq!(hand.menu(), Some((keep(), rect(50.0, 0.0, 40.0, 20.0))));
    assert!(
        hand.did().is_empty(),
        "nothing under the handle was pressed"
    );
    hand.choose("Keep");
    assert_eq!(hand.did(), ["kept"]);
    assert_eq!(hand.menu(), None, "it is done with");
}

/// The top of a page under a large title, 70 of whose 120 fold away, with a
/// search field of 50 over its beginning.
fn titled(hand: &Hand) {
    let phone = Phone {
        edges: [120.0, 0.0, 0.0, 0.0],
        title: 70.0,
        above: 50.0,
        ..Phone::NONE
    };
    hand.turns.around(Around { phone, ..AROUND }, hand.now);
}

fn under_title(around: &Around, _: &Made) -> El<&'static str> {
    let rows = ["a", "b", "c", "d", "e", "f"].map(|name| button(name, 100.0));
    scroll("rows", column(rows)).pads([around.clear()[0], 0.0, 0.0, 0.0])
}

/// Where the first row starts once all has come to rest after a drag, whose
/// first few points are not part of it.
fn rests_after(hand: &mut Hand, by: f32) -> f32 {
    hand.down(50.0, 200.0);
    for step in 1..=10 {
        hand.passes(16);
        hand.to(50.0, 200.0 + by * step as f32 / 10.0);
    }
    hand.passes(200);
    hand.up(50.0, 200.0 + by);
    for _ in 0..60 {
        hand.passes(16);
    }
    hand.at("a").y
}

#[test]
fn a_page_rests_with_all_or_none_of_what_folds_over_its_beginning() {
    let mut hand = hand(under_title);
    titled(&hand);
    hand.passes(0);
    assert_eq!(hand.at("a").y, 120.0, "the search is out of sight");
    assert_eq!(rests_after(&mut hand, 30.0), 120.0);
    assert_eq!(rests_after(&mut hand, 50.0), 170.0, "it is pulled in");
    assert_eq!(rests_after(&mut hand, 90.0), 170.0, "and no further");
    assert_eq!(rests_after(&mut hand, -30.0), 170.0);
    assert_eq!(rests_after(&mut hand, -50.0), 120.0);
    assert_eq!(rests_after(&mut hand, -30.0), 120.0, "the title comes back");
    assert_eq!(rests_after(&mut hand, -60.0), 50.0, "it is folded");
    // Further down it stays where it is left.
    let far = rests_after(&mut hand, -90.0);
    assert!(far < 0.0 && far > -100.0, "{far}");
}

fn read_again(around: &Around, made: &Made) -> El<&'static str> {
    match made.did.last() {
        Some(&"reads") => scroll("note", button("reading", 40.0)),
        _ => under_title(around, made),
    }
}

#[test]
fn a_page_pulled_to_read_it_again_goes_back_though_it_came_anew_under_the_finger() {
    let mut hand = hand(read_again);
    let rests = hand.at("a").y;
    hand.down(50.0, 100.0);
    for y in 1..=10 {
        hand.passes(16);
        hand.to(50.0, 100.0 + 10.0 * y as f32);
    }
    for step in ["reads", "was read"] {
        hand.turns.raise(|made| made.step(step), hand.now);
        hand.passes(16);
    }
    hand.to(50.0, 260.0);
    hand.passes(200);
    assert!(hand.at("a").y > rests, "it goes on with the finger");
    hand.up(50.0, 260.0);
    hand.passes(2000);
    assert_eq!(hand.at("a").y, rests);
}

#[test]
fn a_flick_to_the_beginning_brings_in_what_is_over_it() {
    let mut hand = hand(under_title);
    titled(&hand);
    hand.passes(0);
    rests_after(&mut hand, -190.0);
    hand.flick(point(50.0, 100.0), point(50.0, 250.0), 80);
    let mut most: f32 = 0.0;
    for _ in 0..120 {
        hand.passes(16);
        let at = point(50.0, 200.0);
        let [_, gone] = hand.turns.gone_under(at).expect("the list is there");
        most = most.max(-gone);
    }
    assert_eq!(hand.at("a").y, 170.0);
    assert!(most > 60.0, "it goes past the end and comes back: {most}");
}

#[test]
fn a_page_at_its_beginning_stays_there_as_what_is_over_it_changes() {
    let mut hand = hand(under_title);
    titled(&hand);
    hand.passes(0);
    rests_after(&mut hand, 60.0);
    let phone = Phone {
        edges: [60.0, 0.0, 0.0, 0.0],
        ..Phone::NONE
    };
    hand.turns.around(Around { phone, ..AROUND }, hand.now);
    hand.passes(16);
    assert_eq!(hand.at("a").y, 60.0);
    titled(&hand);
    hand.passes(16);
    assert_eq!(hand.at("a").y, 120.0);
}

#[test]
fn a_field_in_sight_over_the_beginning_stays_there_as_it_may_fold_again() {
    let mut hand = hand(under_title);
    let phone = Phone {
        edges: [170.0, 0.0, 0.0, 0.0],
        title: 70.0,
        ..Phone::NONE
    };
    hand.turns.around(Around { phone, ..AROUND }, hand.now);
    hand.passes(0);
    assert_eq!(hand.at("a").y, 170.0);
    titled(&hand);
    hand.passes(16);
    assert_eq!(hand.at("a").y, 170.0);
    assert_eq!(rests_after(&mut hand, -50.0), 120.0);
}

#[test]
fn a_list_shorter_than_its_view_begins_under_what_covers_the_top() {
    let short = |around: &Around, _: &Made| {
        let ids = Rc::new(vec![0_u32]);
        list_of(
            "short",
            ids,
            |it| RowId::of(it),
            |_, _| (),
            |_| button("a", 100.0),
        )
        .el()
        .pads([around.clear()[0], 0.0, 0.0, 0.0])
    };
    let mut hand = hand(short);
    for top in [170.0, 60.0, 96.0, 40.0, 170.0] {
        let phone = Phone {
            edges: [top, 0.0, 0.0, 0.0],
            ..Phone::NONE
        };
        hand.turns.around(Around { phone, ..AROUND }, hand.now);
        hand.passes(16);
        assert_eq!(hand.at("a").y, top);
    }
}

#[test]
fn a_reader_is_told_what_is_new_once_and_not_what_a_page_opens_with() {
    let screen = |_: &Around, made: &Made| {
        let replies = made.did.len();
        column([button("more", 50.0)]).announces(replies, format!("reply {replies}"))
    };
    let mut hand = hand(screen);
    assert_eq!(hand.turns.wants().announced.0, 0);
    hand.tap(10.0, 10.0);
    hand.passes(100);
    let announced = hand.turns.wants().announced;
    assert_eq!((announced.0, &*announced.1), (1, "reply 1"));
    hand.passes(100);
    assert_eq!(hand.turns.wants().announced.0, 1);
}

#[test]
fn a_phones_reader_finds_a_small_control_as_large_as_a_finger_does() {
    let screen = |_: &Around, _: &Made| {
        let small = button("small", 20.0).width(20.0).role(Role::RadioButton);
        column([small.on(true)])
    };
    let hand = hand(screen);
    for (fingers, least, selected) in [
        (Fingers::Apple, 44.0, Some(true)),
        (Fingers::Android, 48.0, None),
    ] {
        let mut told = hand.turns.access();
        for_fingers(&mut told, fingers, 1.0);
        let mut radios = told.nodes.iter().map(|(_, node)| node);
        let radio = radios.find(|node| node.role() == Role::RadioButton);
        let radio = radio.expect("it is told");
        let at = radio.bounds().expect("it is somewhere");
        assert_eq!((at.x1 - at.x0, at.y1 - at.y0), (least, least));
        assert_eq!(radio.is_selected(), selected, "{fingers:?}");
    }
}

#[test]
fn a_phones_reader_hears_a_row_of_a_list_of_choices_as_a_button() {
    let screen = |_: &Around, _: &Made| {
        let row = button("main", 50.0).role(Role::ListBoxOption);
        column([row.on(true)])
    };
    let hand = hand(screen);
    for fingers in [Fingers::Apple, Fingers::Android] {
        let mut told = hand.turns.access();
        for_fingers(&mut told, fingers, 1.0);
        let mut buttons = told.nodes.iter().map(|(_, node)| node);
        let row = buttons.find(|node| node.role() == Role::Button);
        let row = row.expect("it is told");
        assert_eq!((row.is_selected(), row.toggled()), (Some(true), None));
    }
}

#[test]
fn a_tap_shows_the_card_of_what_does_nothing_else_and_another_puts_it_away() {
    fn bars(_: &Around, _: &Made) -> El<&'static str> {
        let bar = |name: &'static str, says: &'static str| {
            let card = layers([say(says)]).size(40.0, 20.0).fill(RED);
            let bar = layers([]).size(50.0, 50.0).fill(RED).name(name);
            bar.glances(Opens::After(Align::End), Duration::ZERO, card)
        };
        column([bar("one", "1M"), bar("two", "2M"), space().height(100.0)]).cross(Align::Start)
    }
    let mut hand = hand(bars);
    let shown = |hand: &Hand| {
        let seen = hand.turns.look(|_, ui| ui.all_seen());
        let names = seen.into_iter().map(|it| it.name);
        let mut names: Vec<_> = names.filter(|name| name.ends_with('M')).collect();
        // A box is named by the words in it.
        names.dedup();
        names
    };
    let taps = [
        ("one", vec!["1M"]),
        ("two", vec!["2M"]),
        ("two", vec![]),
        ("one", vec!["1M"]),
        ("1M", vec!["1M"]),
    ];
    for (on, then) in taps {
        let there = hand.at(on).centre();
        hand.tap(there.x, there.y);
        // With no finger anywhere it stays.
        hand.passes(1000);
        assert_eq!(shown(&hand), then, "{on}");
    }
    hand.tap(20.0, 180.0);
    hand.passes(0);
    assert!(shown(&hand).is_empty());
}

#[test]
fn a_phones_reader_has_a_rows_menu_in_the_row() {
    fn rows(_: &Around, _: &Made) -> El<&'static str> {
        let pin = Item::new("Pin", Offer::Ready("pin"));
        column([button("one", 50.0).second_menu(vec![pin])])
    }
    let hand = hand(rows);
    let mut told = hand.turns.access();
    for_fingers(&mut told, Fingers::Android, 1.0);
    let [kid] = told.nodes[0].1.children() else {
        panic!("one stop, not {:?}", told.nodes[0].1.children());
    };
    let row = told.nodes.iter().find(|(id, _)| id == kid);
    let row = &row.expect("it is told of").1;
    assert_eq!(row.label(), Some("one"));
    let does = row.custom_actions().iter();
    assert!(does.map(|it| &*it.description).eq(["Pin"]));
}

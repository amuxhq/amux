//! The toolkit on made-up screens.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use crate::brush::Brush;
use crate::color::Shade;
use crate::cpu::Cpu;
use crate::el::*;
use crate::geom::{Point, Rect, point, rect};
use crate::layout::Shop;
use crate::paint::{Frame, Layer, What};
use crate::sketch::{Drawn, Line, Sketch, dot, rounded};
use crate::strip::strip;
use crate::text::{Type, span};
use crate::turns::{App, Turns};
use crate::ui::{RESTS, Theme};
use crate::window::{
    Around, Ask, Bounce, Button, Clip, Content, Drag, Input, Key, KeyPress, MenuItem, Modifiers,
    Phone, Press, Scroll, ScrollBars, Scrolling, Shortcut, Time, Under, Window,
};

pub(crate) const INK: Shade = Shade::hex(0x111111, 0xEEEEEE);
pub(crate) const WASH: Shade = Shade::hex(0xAACCFF, 0xAACCFF);
const RED: Shade = Shade::hex(0xFF0000, 0xFF0000);
const BLUE: Shade = Shade::hex(0x0000FF, 0x0000FF);

pub(crate) fn say<A>(text: &str) -> El<A> {
    words(span(text.to_owned(), Type::words(13.0), INK))
}

fn button(name: &str, action: Do) -> El<Do> {
    layers([say(name)]).pad(6.0).press(Offer::Ready(action))
}

pub(crate) fn theme<A>() -> Theme<A> {
    Theme {
        ground: Shade::hex(0xFFFFFF, 0),
        ring: BLUE,
        dim: RED.alpha(100, 100),
        scroll_bar: INK,
        wash: WASH,
        idle_wash: INK,
        help: |help| say(help),
    }
}

pub(crate) const AROUND: Around = Around {
    width: 400,
    height: 300,
    scale: 1.0,
    buttons: [0.0; 2],
    dark: false,
    more_contrast: false,
    reduced_motion: false,
    scroll_bars: ScrollBars::Overlay,
    bounce: Bounce::Long,
    active: true,
    command: false,
    phone: Phone::NONE,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Do {
    Count,
    Hide,
    Late,
    Wide,
}

const PERIOD: Shortcut = Shortcut {
    key: Key::Char('.'),
    modifiers: Modifiers {
        shift: false,
        control: false,
        alt: false,
        command: true,
    },
};

/// Counts, hides its own button, and tells the window things.
struct Made {
    count: u32,
    hidden: bool,
    wide: bool,
    view: fn(&Made) -> El<Do>,
}

impl App for Made {
    type Action = Do;
    type Effect = &'static str;

    fn step(&mut self, action: Do) -> Vec<&'static str> {
        match action {
            Do::Count => self.count += 1,
            Do::Hide => {
                self.hidden = true;
                return vec!["hidden"];
            }
            Do::Late => self.count += 10,
            Do::Wide => self.wide = true,
        }
        Vec::new()
    }

    fn screen(&self, _: &Around) -> El<Do> {
        (self.view)(self)
    }

    fn menus(&self) -> Vec<Item<Do>> {
        let offer = match self.count > 0 {
            true => Offer::Ready(Do::Late),
            false => Offer::Hidden,
        };
        vec![Item::new("Stop", offer).keys(Some(PERIOD))]
    }

    fn carry_out(&mut self, effect: &'static str, window: &dyn Window) {
        window.ask(Ask::Copy(crate::window::Clip {
            text: Some(effect.to_owned()),
            ..Default::default()
        }));
    }
}

fn shown(view: fn(&Made) -> El<Do>) -> Rc<Turns<Made>> {
    let made = Made {
        count: 0,
        hidden: false,
        wide: false,
        view,
    };
    let turns = Rc::new(Turns::new(made, theme()));
    turns.around(AROUND, Time::ZERO);
    turns
}

fn place(turns: &Turns<Made>, name: &str) -> Rect {
    turns.look(|_, ui| {
        let seen = ui.all_seen();
        let found = seen.iter().rfind(|it| it.name == name);
        found.unwrap_or_else(|| panic!("no {name:?}")).at
    })
}

fn press_at(turns: &Turns<Made>, at: Point) {
    let press = Press {
        at,
        button: Button::Main,
        clicks: 1,
        modifiers: Modifiers::default(),
    };
    turns.input(Input::Moved(at), Time::ZERO);
    turns.input(Input::Down(press), Time::ZERO);
    turns.input(Input::Up(press), Time::ZERO);
}

fn key(turns: &Turns<Made>, key: Key) {
    let press = KeyPress {
        key,
        modifiers: Modifiers::default(),
        repeat: false,
    };
    turns.input(Input::Key(press), Time::ZERO);
}

#[test]
fn a_row_gives_what_grows_the_rest_and_shortens_what_can_give_way() {
    fn view(_: &Made) -> El<Do> {
        column([
            row([
                say("a").width(50.0).name("left"),
                space().name("between"),
                nothing(),
                say("b").width(70.0).name("right"),
            ])
            .gap(10.0)
            .height(40.0),
            row([
                say("a long name that has no room at all in here whatever is done about it")
                    .lines(1)
                    .name("long"),
                say("kept whole").lines(1).stiff().name("stiff"),
            ])
            .width(200.0),
        ])
    }
    let turns = shown(view);
    assert_eq!(place(&turns, "between").width, 400.0 - 50.0 - 70.0 - 20.0);
    assert_eq!(place(&turns, "right").right(), 400.0);
    let left = place(&turns, "left");
    assert_eq!(left.centre().y, 20.0, "in the row's middle");
    let (long, stiff) = (place(&turns, "long"), place(&turns, "stiff"));
    assert_eq!(long.right(), stiff.x);
    assert!((stiff.right() - 200.0).abs() < 0.01);
}

#[test]
fn a_column_shares_height_and_wrapping_words_push_down_what_is_under_them() {
    fn view(_: &Made) -> El<Do> {
        let narrow = column([
            say("many words that will need several lines at this width").name("words"),
            space().grow_down().name("rest"),
            layers([]).height(30.0).name("foot"),
        ]);
        row([narrow.width(100.0).pad(5.0)]).cross(Align::Stretch)
    }
    let turns = shown(view);
    let (said, rest, foot) = (
        place(&turns, "words"),
        place(&turns, "rest"),
        place(&turns, "foot"),
    );
    assert!(said.height > 40.0);
    assert_eq!(rest.y, said.bottom());
    assert_eq!((foot.y, foot.bottom()), (rest.bottom(), 295.0));
}

#[test]
fn a_press_removes_its_own_button_and_what_is_raised_meanwhile_waits() {
    fn view(made: &Made) -> El<Do> {
        column([
            match made.hidden {
                false => button("Hide", Do::Hide),
                true => nothing(),
            },
            say(&format!("count {}", made.count)),
        ])
    }
    /// A window whose system calls it back in the middle of being asked.
    struct Calls {
        turns: Rc<Turns<Made>>,
        saw: RefCell<Vec<(Under, bool)>>,
    }
    impl Window for Calls {
        fn ask(&self, _: Ask) {
            self.turns.raise(|app| app.step(Do::Late), Time::ZERO);
            self.turns.input(Input::Left, Time::ZERO);
            let frame = self.turns.frame(Time::ZERO);
            let shows = |text: &Frame| text.layers.len() == 1;
            let under = self.turns.under(point(5.0, 5.0));
            assert_eq!(self.turns.stood(Id::ROOT.within("nowhere")), None);
            self.saw.borrow_mut().push((under, shows(&frame)));
        }
    }
    let turns = shown(view);
    turns.frame(Time::ZERO);
    let calls = Rc::new(Calls {
        turns: turns.clone(),
        saw: RefCell::default(),
    });
    let window: Rc<dyn Window> = calls.clone();
    turns.in_window(&window);
    press_at(&turns, point(10.0, 10.0));
    assert_eq!(*calls.saw.borrow(), [(Under::Content, true)], "answered");
    assert_eq!(place(&turns, "count 10").y, 0.0, "and then done");
}

/// Is told of odd and even numbers, and shows only the last even one.
struct Evens {
    shows: u32,
    told: u32,
    made: Rc<RefCell<u32>>,
}

impl App for Evens {
    type Action = ();
    type Effect = ();

    fn step(&mut self, (): ()) -> Vec<()> {
        Vec::new()
    }

    fn stays(&mut self) -> bool {
        self.told % 2 == 1
    }

    fn screen(&self, _: &Around) -> El<()> {
        *self.made.borrow_mut() += 1;
        column([say(&format!("{}", self.shows))])
    }

    fn carry_out(&mut self, (): (), _: &dyn Window) {}
}

#[test]
fn a_screen_that_stays_is_not_made_again() {
    let made = Rc::new(RefCell::new(0));
    let evens = Evens {
        shows: 0,
        told: 0,
        made: made.clone(),
    };
    let turns = Turns::new(evens, theme());
    turns.around(AROUND, Time::ZERO);
    let tell = |number: u32| {
        let step = move |evens: &mut Evens| {
            evens.told = number;
            if number.is_multiple_of(2) {
                evens.shows = number;
            }
            Vec::new()
        };
        turns.raise(step, Time::ZERO);
        let shown = |name: &str| turns.look(|_, ui| ui.in_words().contains(name));
        (*made.borrow(), shown("\"4\""))
    };
    let (before, _) = tell(2);
    assert_eq!(tell(3), (before, false));
    assert_eq!(tell(4), (before + 1, true));
    assert_eq!(tell(5), (before + 1, true));
}

#[test]
fn a_press_counts_only_where_it_began_and_off_says_why() {
    fn view(_: &Made) -> El<Do> {
        column([
            button("Count", Do::Count),
            say("Off").press(Offer::Off("not now".to_owned())),
            say("Gone").press(Offer::Hidden),
        ])
        .cross(Align::Start)
    }
    let turns = shown(view);
    let count = || turns.look(|made, _| made.count);
    let on = place(&turns, "Count").centre();
    let press = |at| Press {
        at,
        button: Button::Main,
        clicks: 1,
        modifiers: Modifiers::default(),
    };
    turns.input(Input::Down(press(on)), Time::ZERO);
    turns.input(Input::Up(press(point(300.0, 200.0))), Time::ZERO);
    assert_eq!(count(), 0, "let go elsewhere");
    turns.input(Input::Down(press(point(300.0, 200.0))), Time::ZERO);
    turns.input(Input::Up(press(on)), Time::ZERO);
    assert_eq!(count(), 0, "began elsewhere");
    press_at(&turns, on);
    assert_eq!(count(), 1);
    turns.look(|_, ui| {
        assert_eq!(ui.named("Count").unwrap().name, "Count");
        assert!(ui.named("Off").unwrap_err().contains("not now"));
        assert!(ui.named("Gone").is_err());
    });
}

#[test]
fn tab_goes_round_what_can_be_done_and_scrolls_it_into_sight() {
    fn view(_: &Made) -> El<Do> {
        scroll(
            "list",
            column([
                button("Count", Do::Count),
                say("Off").press(Offer::Off("no".to_owned())),
                layers([]).height(600.0),
                button("Wide", Do::Wide),
            ]),
        )
    }
    let turns = shown(view);
    key(&turns, Key::Tab);
    key(&turns, Key::Enter);
    assert_eq!(turns.look(|made, _| made.count), 1);
    assert!(place(&turns, "Wide").y > 300.0);
    key(&turns, Key::Tab);
    // The words stand six points inside their button.
    assert_eq!(place(&turns, "Wide").bottom() + 6.0, 300.0);
    key(&turns, Key::Space);
    assert!(turns.look(|made, _| made.wide));
    key(&turns, Key::Tab);
    assert_eq!(place(&turns, "Count").y - 6.0, 0.0, "round to the first");
}

#[test]
fn what_is_given_the_keyboard_comes_into_sight_with_what_is_close_around_it() {
    fn view(made: &Made) -> El<Do> {
        let asked = made.wide.then_some(1);
        let pad = slot("pad", Pad).takes_keys(asked);
        let below = layers([]).height(600.0);
        scroll("list", column([layers([]).height(600.0), pad, below]))
    }
    let turns = shown(view);
    turns.raise(|app| app.step(Do::Wide), Time::ZERO);
    assert_eq!(place(&turns, "pressed 0").bottom(), 290.0);
}

#[test]
fn what_fits_whole_shows_from_its_start_whatever_a_press_in_it_did() {
    fn view(made: &Made) -> El<Do> {
        let part = match made.hidden {
            true => column([layers([]).height(100.0), say("note")]),
            false => column([layers([]).height(10.0), button("Gone", Do::Hide)]),
        };
        scroll("list", column([say("top"), part]))
    }
    let turns = shown(view);
    press_at(&turns, place(&turns, "Gone").centre());
    turns.frame(after(100));
    assert_eq!(place(&turns, "top").y, 0.0);
}

/// Scrolled to its end, where `button` is pressed: how far down what is last
/// then stands.
fn ends_after_a_press(view: fn(&Made) -> El<Do>, button: &str) -> f32 {
    let turns = shown(view);
    let scroll = Scroll {
        at: point(50.0, 250.0),
        by: point(0.0, -5000.0),
        how: Scrolling::Wheel,
    };
    turns.input(Input::Moved(scroll.at), Time::ZERO);
    turns.input(Input::Scroll(scroll), Time::ZERO);
    press_at(&turns, place(&turns, button).centre());
    turns.frame(after(100));
    place(&turns, "last").bottom()
}

#[test]
fn a_scroll_that_grows_as_something_in_it_is_pressed_shows_no_room_after_its_end() {
    fn view(made: &Made) -> El<Do> {
        let (over, more) = if made.hidden {
            (0.0, 400.0)
        } else {
            (150.0, 100.0)
        };
        let parts = [
            layers([]).height(more),
            button("More", Do::Hide).height(30.0),
            layers([]).height(20.0).name("last"),
        ];
        column([
            layers([]).height(over).stiff(),
            scroll("list", column(parts)),
        ])
    }
    assert_eq!(ends_after_a_press(view, "More"), 300.0);
}

#[test]
fn a_scroll_keeps_no_room_after_its_end_for_a_button_that_is_gone() {
    fn view(made: &Made) -> El<Do> {
        let last = layers([]).height(20.0).name("last");
        let tall = |tall: f32| layers([]).height(tall);
        scroll(
            "list",
            match made.hidden {
                true => column([tall(400.0), last]),
                false => column([tall(600.0), button("Gone", Do::Hide).id("gone"), last]),
            },
        )
    }
    assert_eq!(ends_after_a_press(view, "Gone"), 300.0);
}

#[test]
fn a_scroll_keeps_its_place_and_stops_at_its_ends() {
    fn view(made: &Made) -> El<Do> {
        scroll(
            "list",
            column([
                say(&made.count.to_string()),
                layers([]).height(1000.0).name("tall"),
            ]),
        )
    }
    let turns = shown(view);
    let by = |y: f32| {
        let scroll = Scroll {
            at: point(50.0, 50.0),
            by: point(0.0, y),
            how: Scrolling::Wheel,
        };
        turns.input(Input::Moved(scroll.at), Time::ZERO);
        turns.input(Input::Scroll(scroll), Time::ZERO);
        place(&turns, "tall").bottom()
    };
    let start = by(0.0);
    assert_eq!(by(-100.0), start - 100.0);
    turns.raise(|app| app.step(Do::Count), Time::ZERO);
    assert_eq!(by(0.0), start - 100.0, "another screen, the same place");
    assert_eq!(by(-5000.0), 300.0);
    assert_eq!(by(5000.0), start);
}

#[test]
fn a_width_eases_to_its_new_value_and_is_there_at_once_with_reduced_motion() {
    fn view(made: &Made) -> El<Do> {
        let width = if made.wide { 200.0 } else { 100.0 };
        row([
            layers([])
                .width(width)
                .eases(Duration::from_millis(200))
                .name("eases"),
            say("beside"),
        ])
    }
    let at = Duration::from_millis;
    let turns = shown(view);
    turns.frame(at(0));
    assert_eq!(turns.wants().frame, None, "nothing moves");
    turns.raise(|app| app.step(Do::Wide), at(1000));
    turns.frame(at(1100));
    let halfway = place(&turns, "beside").x;
    assert!(halfway > 100.0 && halfway < 200.0, "{halfway}");
    assert!(turns.wants().frame.is_some());
    turns.frame(at(1300));
    assert_eq!(place(&turns, "beside").x, 200.0);
    turns.frame(at(1300));
    assert_eq!(turns.wants().frame, None);

    let still = shown(view);
    let around = Around {
        reduced_motion: true,
        ..AROUND
    };
    still.around(around, at(0));
    still.raise(|app| app.step(Do::Wide), at(1000));
    still.frame(at(1000));
    assert_eq!(place(&still, "beside").x, 200.0);
}

#[test]
fn help_comes_after_a_rest_within_the_window_and_leaves_with_the_pointer() {
    fn view(_: &Made) -> El<Do> {
        row([space(), button("Count", Do::Count).help("Counts one more")])
    }
    let at = Duration::from_millis;
    let turns = shown(view);
    let on = place(&turns, "Count").centre();
    turns.input(Input::Moved(on), at(100));
    turns.frame(at(100));
    let due = turns.wants().frame.expect("it will come");
    turns.frame(due);
    let help = place(&turns, "Counts one more");
    assert!(help.right() <= 400.0 && help.y > on.y);
    turns.input(Input::Moved(point(5.0, 200.0)), due);
    let words = turns.look(|_, ui| ui.in_words());
    assert!(!words.contains("one more"), "{words}");
}

#[test]
fn help_goes_at_a_key_a_press_or_a_scroll_and_waits_for_the_pointer_to_move() {
    fn view(made: &Made) -> El<Do> {
        let one = button("One", Do::Count).help("Counts one more");
        let other = button("Other", Do::Late).help("Counts ten more");
        row([if made.hidden { nothing() } else { one }, other])
    }
    let turns = shown(view);
    let helps = |at: u64| {
        turns.frame(after(at));
        let seen = turns.look(|_, ui| ui.all_seen());
        seen.iter().any(|it| it.name.ends_with("more"))
    };
    let on = place(&turns, "One").centre();
    let to = |at: Point, now| turns.input(Input::Moved(at), after(now));
    let pressed = |key| KeyPress {
        key,
        modifiers: Modifiers::default(),
        repeat: false,
    };
    let press = Press {
        at: on,
        button: Button::Main,
        clicks: 1,
        modifiers: Modifiers::default(),
    };
    let scroll = Scroll {
        at: on,
        by: point(0.0, -10.0),
        how: Scrolling::Wheel,
    };
    let mut now = 0;
    for goes in [
        Input::Key(pressed(Key::Char('a'))),
        Input::Down(press),
        Input::Scroll(scroll),
    ] {
        to(on + point(1.0, 0.0), now);
        assert!(!helps(now + RESTS.as_millis() as u64 - 1));
        assert!(helps(now + 1500));
        turns.input(goes, after(now + 1600));
        assert!(!helps(now + 1600));
        // The window may tell again where it is.
        to(turns.look(|_, ui| ui.pointer.unwrap()), now + 1700);
        assert!(!helps(now + 5000));
        assert_eq!(turns.wants().frame, None);
        now += 5000;
        to(on + point(2.0, 0.0), now);
        assert!(helps(now + 1500), "it moved");
        to(point(300.0, 200.0), now + 1500);
        now += 5000;
    }
    // From one to the next it comes sooner.
    to(on, now);
    assert!(helps(now + 1500));
    let next = place(&turns, "Other").centre();
    to(next, now + 1500);
    assert!(!helps(now + 1999));
    assert!(helps(now + 2000));
    // What it is of goes, and something else comes under the pointer.
    to(on, now + 2000);
    assert!(helps(now + 2500));
    turns.raise(|made| made.step(Do::Hide), after(now + 2500));
    assert!(place(&turns, "Other").holds(on));
    assert!(!helps(now + 9000));
}

/// Keeps how often it was pressed, and asks for that to be counted.
struct Pad;
struct Presses(u32);

impl Filling<Do> for Pad {
    type Kept = Presses;
    fn make(&self) -> Presses {
        Presses(0)
    }
    fn update(&self, _: &mut Presses) {}
}

impl Kept<Do> for Presses {
    fn widths(&mut self, _: &mut crate::layout::Shop) -> (f32, f32) {
        (10.0, 80.0)
    }
    fn height(&mut self, _: &mut crate::layout::Shop, _: f32) -> f32 {
        20.0 + 10.0 * self.0 as f32
    }
    fn paint(&mut self, _: &mut crate::layout::Shop, at: Rect, brush: &mut crate::brush::Brush) {
        brush.fill(at, [0.0; 4], RED);
    }
    fn input(&mut self, input: &Input, at: Rect, _: Time) -> Came<Do> {
        let mut came = Came::default();
        if let Input::Down(press) = input
            && at.holds(press.at)
        {
            self.0 += 1;
            came.actions.push(Do::Count);
        }
        came
    }
    fn takes_keys(&self) -> bool {
        true
    }
    fn said(&self) -> String {
        format!("pressed {}", self.0)
    }
}

/// Drawn on with the pointer, with nothing to type.
struct Paper;
struct Stroke(Option<Point>);

impl Filling<Do> for Paper {
    type Kept = Stroke;
    fn make(&self) -> Stroke {
        Stroke(None)
    }
    fn update(&self, _: &mut Stroke) {}
}

impl Kept<Do> for Stroke {
    fn widths(&mut self, _: &mut Shop) -> (f32, f32) {
        (80.0, 80.0)
    }
    fn height(&mut self, _: &mut Shop, _: f32) -> f32 {
        80.0
    }
    fn paint(&mut self, _: &mut Shop, _: Rect, _: &mut Brush) {}
    fn input(&mut self, input: &Input, _: Rect, _: Time) -> Came<Do> {
        let mut came = Came::default();
        match input {
            Input::Down(press) => self.0 = Some(press.at),
            Input::Up(press) if self.0.take().is_some_and(|from| from != press.at) => {
                came.actions.push(Do::Count);
            }
            _ => {}
        }
        came
    }
    fn takes_presses(&self) -> bool {
        true
    }
    fn said(&self) -> String {
        "paper".to_owned()
    }
}

#[test]
fn what_is_drawn_on_has_the_drag_to_its_end_and_leaves_the_keyboard_alone() {
    let turns = shown(|_| column([button("Wide", Do::Wide), slot("paper", Paper)]));
    key(&turns, Key::Tab);
    let from = place(&turns, "paper").centre();
    let press = |at| Press {
        at,
        button: Button::Main,
        clicks: 1,
        modifiers: Modifiers::default(),
    };
    turns.input(Input::Down(press(from)), Time::ZERO);
    // Past its edge.
    let to = point(390.0, 290.0);
    turns.input(Input::Moved(to), Time::ZERO);
    turns.input(Input::Up(press(to)), Time::ZERO);
    assert_eq!(count(&turns), 1);
    assert_eq!(focus(&turns).as_deref(), Some("Wide"));
}

#[test]
fn a_slot_outlives_the_screens_around_it_and_moves_with_its_key() {
    fn view(made: &Made) -> El<Do> {
        let first = match made.count {
            0 => nothing(),
            _ => say("above"),
        };
        column([first, slot("pad", Pad)]).cross(Align::Start)
    }
    let turns = shown(view);
    let around = Around {
        scale: 2.0,
        width: 800,
        height: 600,
        ..AROUND
    };
    turns.around(around, Time::ZERO);
    // In pixels, two to a point.
    press_at(&turns, point(30.0, 30.0));
    let pad = place(&turns, "pressed 1");
    assert!(pad.y > 0.0 && pad.height == 30.0, "{pad:?}");
    assert_eq!(turns.look(|made, _| made.count), 1);
}

#[test]
fn a_slot_is_drawn_and_pressed_within_its_padding() {
    let turns = shown(|_| {
        let pad = slot("pad", Pad).pads([10.0, 0.0, 0.0, 30.0]);
        column([pad]).cross(Align::Start)
    });
    let canvas = Cpu::default().draw(&turns.frame(Time::ZERO));
    let red = |x: u32, y: u32| {
        let at = ((y * canvas.width + x) * 4) as usize;
        canvas.pixels[at..at + 3] == [255, 0, 0]
    };
    assert!(red(31, 11) && !red(29, 11) && !red(31, 9));
    press_at(&turns, point(20.0, 5.0));
    assert_eq!(count(&turns), 0);
    press_at(&turns, point(40.0, 15.0));
    assert_eq!(count(&turns), 1);
}

#[test]
fn what_is_over_a_page_is_in_a_layer_of_its_own_and_takes_the_press() {
    fn view(_: &Made) -> El<Do> {
        layers([
            page(9),
            button("Count", Do::Count)
                .fill(RED)
                .side(Align::Start)
                .level(Align::Start),
        ])
    }
    let turns = shown(view);
    let frame = turns.frame(Time::ZERO);
    let [Layer::Paint(_), Layer::Page(page), Layer::Paint(over)] = &frame.layers[..] else {
        panic!("{:?}", frame.layers)
    };
    assert_eq!((page.page, page.at), (9, rect(0.0, 0.0, 400.0, 300.0)));
    assert!(matches!(over[0].what, What::Shape(_)));
    assert_eq!(turns.under(point(5.0, 5.0)), Under::Content);
    assert_eq!(turns.under(point(200.0, 200.0)), Under::Page(9));
}

#[test]
fn the_keyboards_ring_around_a_page_is_over_it() {
    let turns = shown(|_| layers([page(9)]));
    key(&turns, Key::Tab);
    let frame = turns.frame(Time::ZERO);
    let [.., Layer::Page(page), Layer::Paint(over)] = &frame.layers[..] else {
        panic!("{:?}", frame.layers)
    };
    let What::Shape(ring) = &over[0].what else {
        panic!("{over:?}")
    };
    assert_eq!(ring.at.rect, page.at);
}

#[test]
fn a_screen_reader_hears_controls_by_name_and_presses_them() {
    use crate::window::accesskit::{Action, ActionRequest, Role, TreeId};
    fn view(made: &Made) -> El<Do> {
        column([
            button("Count", Do::Count),
            scroll("words", say(&format!("counted {}", made.count))),
        ])
    }
    let turns = shown(view);
    let told = turns.access();
    let named = |role| {
        let mut found = told.nodes.iter().filter(|(_, node)| node.role() == role);
        found.next().expect("it is told of")
    };
    let (id, count) = named(Role::Button);
    assert_eq!(count.label(), Some("Count"));
    assert_eq!(named(Role::Label).1.value(), Some("counted 0"));
    let around = &named(Role::ScrollView).1;
    assert!(around.label().is_none(), "not by all that is in it");
    assert!(around.clips_children());
    turns.input(
        Input::Access(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: *id,
            data: None,
        }),
        Time::ZERO,
    );
    assert_eq!(turns.look(|made, _| made.count), 1);
}

#[test]
fn a_screen_reader_is_offered_what_a_hold_or_a_selection_would_find() {
    use crate::window::accesskit::{Action, ActionData, ActionRequest, Role, TreeId};
    fn view(made: &Made) -> El<Do> {
        let does = |name: &str, does| Item::new(name, Offer::Ready(does));
        let reply = move |words: &str| vec![does(words, Do::Late), Item::Line];
        let under = Item::Under("More".to_owned(), vec![does("Again", Do::Count)]);
        let off = Item::new("Never", Offer::Off("Not now".to_owned()));
        column([
            button("fold", Do::Count).folds(made.count == 0),
            button("row", Do::Count)
                .by_reader(vec![does("Pick", Do::Late)])
                .second_menu(vec![off, does("Once", Do::Count), under]),
            column([say("Two"), say("lines")]).selects_with(reply),
        ])
    }
    let turns = shown(view);
    let told = |is: Role| {
        let nodes = turns.access().nodes.into_iter();
        nodes
            .filter(move |it| it.1.role() == is)
            .collect::<Vec<_>>()
    };
    let fold = || told(Role::DisclosureTriangle).remove(0).1;
    assert_eq!((fold().is_expanded(), fold().toggled()), (Some(true), None));
    let offered = |is, at: usize| {
        let (_, node) = told(is).remove(at);
        let actions = node.custom_actions().iter();
        actions.map(|it| it.description.clone()).collect::<Vec<_>>()
    };
    assert_eq!(offered(Role::Button, 0), ["Pick", "Once", "Again"]);
    assert_eq!(offered(Role::Label, 0), ["Two\nlines"], "of all of it");
    assert_eq!(offered(Role::Label, 1), ["Two\nlines"]);
    let does = |target_node, number| {
        let request = ActionRequest {
            action: Action::CustomAction,
            target_tree: TreeId::ROOT,
            target_node,
            data: Some(ActionData::CustomAction(number)),
        };
        turns.input(Input::Access(request), Time::ZERO);
        turns.look(|made, _| made.count)
    };
    assert_eq!(does(told(Role::Button)[0].0, 2), 1);
    assert_eq!(fold().is_expanded(), Some(false));
    assert_eq!(does(told(Role::Label)[1].0, 0), 11);
}

#[test]
fn what_is_for_the_pointer_is_pressed_by_it_and_by_nothing_else() {
    use crate::window::accesskit::Role;
    fn view(_: &Made) -> El<Do> {
        let plus = button("Plus", Do::Late).for_pointer();
        row([button("Count", Do::Count), plus])
    }
    let turns = shown(view);
    let told = turns.access();
    let buttons = told.nodes.iter().filter(|it| it.1.role() == Role::Button);
    let names: Vec<_> = buttons.filter_map(|it| it.1.label()).collect();
    assert_eq!(names, ["Count"]);
    for _ in 0..2 {
        key(&turns, Key::Tab);
    }
    key(&turns, Key::Space);
    assert_eq!(turns.look(|made, _| made.count), 1, "Tab came round to it");
    press_at(&turns, place(&turns, "Plus").centre());
    assert_eq!(turns.look(|made, _| made.count), 11);
}

#[test]
fn the_painter_draws_boxes_borders_clips_and_words_where_they_are() {
    fn view(_: &Made) -> El<Do> {
        layers([
            layers([layers([]).size(100.0, 100.0).fill(BLUE)])
                .size(40.0, 40.0)
                .round(20.0)
                .clip()
                .side(Align::Start)
                .level(Align::Start),
            layers([])
                .size(20.0, 20.0)
                .fill(RED)
                .border(2.0, INK)
                .side(Align::End)
                .level(Align::Start),
            say("M").side(Align::Middle).level(Align::End),
        ])
    }
    let turns = shown(view);
    let canvas = Cpu::default().draw(&turns.frame(Time::ZERO));
    let at = |x: u32, y: u32| {
        let at = ((y * canvas.width + x) * 4) as usize;
        [0, 1, 2].map(|part| canvas.pixels[at + part])
    };
    assert_eq!(at(20, 20), [0, 0, 255]);
    assert_eq!(at(1, 1), [255; 3], "outside the round clip");
    assert_eq!(at(60, 20), [255; 3], "outside the clip");
    assert_eq!(at(390, 10), [255, 0, 0]);
    assert_eq!(at(380, 10), [0x11; 3], "its border");
    let m = place(&turns, "M");
    let dark = (m.y as u32..m.bottom() as u32)
        .flat_map(|y| (m.x as u32..m.right() as u32).map(move |x| (x, y)))
        .filter(|(x, y)| at(*x, *y)[0] < 90)
        .count();
    assert!(dark > 15, "{dark} dark pixels");
}

/// Where the ring around what has the keyboard shows.
fn ring(turns: &Turns<Made>) -> Option<Rect> {
    let frame = turns.frame(Time::ZERO);
    let paints = frame.layers.iter().filter_map(|layer| match layer {
        Layer::Paint(paints) => Some(paints),
        Layer::Page(_) => None,
    });
    let mut shown = paints.flatten().filter_map(|paint| match &paint.what {
        What::Shape(it) if it.border_color == BLUE.light => Some(it.at.rect.both(paint.clip.rect)),
        _ => None,
    });
    shown.next()
}

#[test]
fn the_ring_around_what_has_the_keyboard_is_whole_at_the_edge_of_what_clips_it() {
    fn view(_: &Made) -> El<Do> {
        let one = || button("Count", Do::Count).size(100.0, 30.0);
        let card = scroll("card", column([one(), space().height(40.0), one()]));
        // What comes after it, and touches it, is not over the ring.
        let after = layers([]).size(100.0, 20.0).fill(RED);
        let card = column([card]).size(100.0, 30.0).clip();
        column([space().height(50.0), card, after]).pads([0.0, 0.0, 0.0, 50.0])
    }
    let turns = shown(view);
    assert_eq!(ring(&turns), None);
    key(&turns, Key::Tab);
    assert_eq!(ring(&turns), Some(rect(48.0, 48.0, 104.0, 34.0)));
    let frame = turns.frame(Time::ZERO);
    let Some(Layer::Paint(paints)) = frame.layers.last() else {
        panic!("{:?}", frame.layers)
    };
    let last = &paints.last().expect("painted").what;
    assert!(matches!(last, What::Shape(it) if it.border_color == BLUE.light));
}

#[test]
fn a_ring_is_whole_around_what_fills_a_pane_with_a_border() {
    let turns = shown(|_| {
        let pane = layers([page(9)]).size(100.0, 60.0).border(1.0, RED).clip();
        column([pane]).pad(50.0)
    });
    key(&turns, Key::Tab);
    let frame = turns.frame(Time::ZERO);
    let Some(Layer::Paint(paints)) = frame.layers.last() else {
        panic!("{:?}", frame.layers)
    };
    let ring = paints.last().expect("painted");
    let What::Shape(shape) = &ring.what else {
        panic!("{ring:?}")
    };
    assert_eq!(shape.at.rect.both(ring.clip.rect), shape.at.rect);
}

#[test]
fn a_ring_at_the_windows_edge_is_inside_it() {
    fn view(_: &Made) -> El<Do> {
        button("Count", Do::Count).size(400.0, 30.0)
    }
    let turns = shown(view);
    key(&turns, Key::Tab);
    let ring = ring(&turns).expect("it is ringed");
    assert_eq!((ring.x, ring.width), (0.0, 400.0));
}

#[test]
fn a_field_has_its_ring_around_the_frame_that_shows_it_has_the_keyboard() {
    fn view(made: &Made) -> El<Do> {
        let look = crate::field::Look {
            set: Type::words(13.0),
            leading: 0.0,
            ink: INK,
            placeholder: INK,
            caret: INK,
        };
        let given = crate::edit::Given::default();
        let field = crate::field::field("words", given, look, |_| Do::Count).el([]);
        let frame = layers([field]).size(200.0, 40.0).pad(10.0);
        let frame = if made.wide {
            frame
        } else {
            frame.focus_border(RED)
        };
        column([frame, button("Wide", Do::Wide)]).pad(50.0)
    }
    let turns = shown(view);
    key(&turns, Key::Tab);
    assert_eq!(ring(&turns), Some(rect(48.0, 48.0, 204.0, 44.0)));
    turns.raise(
        |made| {
            made.wide = true;
            Vec::new()
        },
        Time::ZERO,
    );
    assert_eq!(ring(&turns), None, "with no frame its caret says so");
}

#[test]
fn a_line_across_a_card_stops_at_its_border() {
    fn view(_: &Made) -> El<Do> {
        let faint = INK.alpha(40, 40);
        let across = || column([]).height(1.0).fill(faint);
        let card = column([space().height(20.0), across(), space().height(20.0)])
            .size(100.0, 41.0)
            .fill(Shade::hex(0xFFFFFF, 0xFFFFFF))
            .border(1.0, faint)
            .round(8.0)
            .clip();
        column([card])
    }
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let turns = shown(view);
        turns.around(Around { scale, ..AROUND }, Time::ZERO);
        let canvas = Cpu::default().draw(&turns.frame(Time::ZERO));
        let at = |x: u32, y: u32| canvas.pixels[((y * canvas.width + x) * 4) as usize];
        let last = (100.0 * scale).round() as u32 - 1;
        let (line, clear) = ((20.0 * scale).round() as u32, (30.0 * scale) as u32);
        assert!(at(last / 2, line) < 255, "there is a line");
        for x in [0, last] {
            assert!(at(x, clear) < 255, "there is a border");
            assert_eq!(at(x, line), at(x, clear), "at {scale}");
        }
    }
}

/// Its rows take whole pixels, and a part of one too few would leave something
/// to scroll to.
#[test]
fn a_scroll_as_tall_as_what_is_in_it_does_not_fade() {
    fn view(_: &Made) -> El<Do> {
        let one = |at: usize| {
            let what = layers([]).height(18.3 + at as f32).pad_xy(0.0, 10.0);
            scroll(at, what).pad_xy(0.0, 3.7).fades(RED)
        };
        column((0..6).map(one)).gap(3.1)
    }
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let turns = shown(view);
        let around = Around {
            height: 800,
            scale,
            ..AROUND
        };
        turns.around(around, Time::ZERO);
        let canvas = Cpu::default().draw(&turns.frame(Time::ZERO));
        let faded = canvas.pixels.chunks(4).filter(|it| it[1] < 255).count();
        assert_eq!(faded, 0, "at {scale}");
    }
}

fn focus(turns: &Turns<Made>) -> Option<String> {
    turns.look(|_, ui| {
        let focus = ui.focused()?;
        let seen = ui.all_seen();
        Some(seen.into_iter().find(|it| it.id == focus)?.name)
    })
}

#[test]
fn tab_goes_on_from_where_it_was_when_what_had_the_keyboard_goes() {
    fn view(made: &Made) -> El<Do> {
        let middle = match made.count {
            0 => button("Count", Do::Count).id("middle"),
            _ => nothing(),
        };
        column([
            button("First", Do::Late),
            middle,
            button("Last", Do::Wide).id("last"),
        ])
    }
    let turns = shown(view);
    key(&turns, Key::Tab);
    key(&turns, Key::Tab);
    key(&turns, Key::Enter);
    assert_eq!(
        focus(&turns).as_deref(),
        Some("Last"),
        "it stands there now"
    );
    key(&turns, Key::Enter);
    assert!(turns.look(|made, _| made.wide));
}

#[test]
fn something_takes_the_keyboard_each_time_it_is_asked_for_and_not_each_time_it_is_drawn() {
    fn view(made: &Made) -> El<Do> {
        let asked = made.wide.then_some(3);
        column([
            slot("pad", Pad).takes_keys(asked),
            button("Count", Do::Count),
        ])
    }
    let turns = shown(view);
    assert_eq!(focus(&turns), None);
    turns.raise(|app| app.step(Do::Wide), Time::ZERO);
    assert_eq!(focus(&turns).as_deref(), Some("pressed 0"));
    key(&turns, Key::Tab);
    turns.raise(|app| app.step(Do::Late), Time::ZERO);
    assert_eq!(
        focus(&turns).as_deref(),
        Some("Count"),
        "Tab left it, and drawing it again does not take the keyboard back"
    );
}

#[test]
fn what_was_closed_and_is_opened_again_takes_the_keyboard_again() {
    fn view(made: &Made) -> El<Do> {
        let open = made.count % 2 == 1;
        column([
            button("Count", Do::Count),
            maybe(open.then_some(3), |cause| {
                slot("pad", Pad).takes_keys(Some(cause))
            }),
        ])
    }
    let turns = shown(view);
    for has in [Some("pressed 0"), None, Some("pressed 0")] {
        turns.raise(|app| app.step(Do::Count), Time::ZERO);
        assert_eq!(focus(&turns).as_deref(), has);
    }
}

/// Two pads, one of which may be asked for, and what it was told of the
/// keyboard.
#[derive(Default)]
struct Pads {
    asked: Option<u32>,
    one_gone: bool,
    told: Vec<Do>,
}

impl App for Pads {
    type Action = Do;
    type Effect = ();

    fn step(&mut self, action: Do) -> Vec<()> {
        self.told.push(action);
        Vec::new()
    }

    fn screen(&self, _: &Around) -> El<Do> {
        let one = slot("one", Pad).takes_keys(self.asked).has_keys(Do::Count);
        column([
            if self.one_gone { nothing() } else { one },
            slot("two", Pad).has_keys(Do::Hide),
            button("other", Do::Late),
        ])
    }

    fn keys_go(&self, somewhere: bool) -> Option<Do> {
        Some(if somewhere { Do::Late } else { Do::Wide })
    }

    fn carry_out(&mut self, (): (), _: &dyn Window) {}
}

fn press_nowhere(turns: &Turns<Pads>) {
    let press = Press {
        at: point(AROUND.width as f32 - 1.0, AROUND.height as f32 - 1.0),
        button: Button::Main,
        clicks: 1,
        modifiers: Modifiers::default(),
    };
    turns.input(Input::Down(press), Time::ZERO);
    turns.input(Input::Up(press), Time::ZERO);
}

#[test]
fn an_app_is_told_where_the_keyboard_goes_and_that_what_it_asked_for_was_done() {
    let turns = Turns::new(Pads::default(), theme());
    turns.around(AROUND, Time::ZERO);
    let told = |change: fn(&mut Pads)| {
        let step = move |pads: &mut Pads| {
            change(pads);
            Vec::new()
        };
        turns.raise(step, Time::ZERO);
        turns.look(|pads, _| pads.told.clone())
    };
    assert_eq!(told(|pads| pads.told.clear()), []);
    assert_eq!(told(|pads| pads.asked = Some(1)), [Do::Count]);
    assert_eq!(told(|_| ()), [Do::Count], "it is there still");
    let asked_again = told(|pads| pads.asked = Some(2));
    assert_eq!(
        asked_again,
        [Do::Count, Do::Count],
        "it had it, and that is news"
    );
    for _ in 0..2 {
        let press = KeyPress {
            key: Key::Tab,
            modifiers: Modifiers::default(),
            repeat: false,
        };
        turns.input(Input::Key(press), Time::ZERO);
    }
    assert_eq!(told(|_| ())[2..], [Do::Hide, Do::Late]);
    // Whoever goes about by Tab would go on from there, once it is gone.
    press_nowhere(&turns);
    told(|pads| {
        pads.asked = Some(3);
        pads.told.clear();
    });
    assert_eq!(told(|pads| pads.one_gone = true), [Do::Count, Do::Wide]);
}

#[test]
fn a_hover_group_shows_what_is_hidden_in_it_from_anywhere_over_it() {
    fn view(_: &Made) -> El<Do> {
        let row = |name: &str| {
            let hidden = layers([]).size(10.0, 10.0).fill(RED).on_hover();
            row([say(name), space(), hidden]).height(20.0).hover_group()
        };
        column([row("one").id(1), row("two").id(2)])
    }
    let turns = shown(view);
    let red = |at: Option<Point>| {
        let moved = at.map_or(Input::Left, Input::Moved);
        turns.input(moved, Time::ZERO);
        let frame = turns.frame(Time::ZERO);
        let canvas = Cpu::default().draw(&frame);
        [5, 25].map(|y| {
            let at = ((y + 5) * canvas.width + 395) as usize * 4;
            canvas.pixels[at] == 255 && canvas.pixels[at + 1] == 0
        })
    };
    assert_eq!(red(None), [false, false]);
    assert_eq!(red(Some(point(200.0, 10.0))), [true, false]);
    assert_eq!(red(Some(point(200.0, 30.0))), [false, true]);
}

#[test]
#[should_panic(expected = "two siblings have one key")]
fn two_siblings_with_one_key_are_told_apart_by_nobody() {
    shown(|_| column([scroll("list", say("a")), scroll("list", say("b"))]));
}

#[test]
#[should_panic(expected = "two fields have one key")]
fn two_fields_with_one_key_are_one_to_the_toolkit() {
    fn field() -> El<Do> {
        let look = crate::field::Look {
            set: Type::words(13.0),
            leading: 0.0,
            ink: INK,
            placeholder: INK,
            caret: INK,
        };
        let given = crate::edit::Given::default();
        crate::field::field("name", given, look, |_| Do::Late).el([])
    }
    shown(|_| row([column([field()]), column([field()])]));
}

const MIDDLE: Beside = Beside {
    below: true,
    align: Align::Middle,
};

fn after(ms: u64) -> Time {
    Duration::from_millis(ms)
}

/// A button that opens something with two more in it, and one below it that
/// the same key presses.
fn opening(stands: Opens, made: &Made) -> El<Do> {
    let inside = column([
        button("Yes", Do::Count).key(Key::Enter),
        button("No", Do::Hide),
    ])
    .fill(BLUE)
    .comes_and_goes(after(100));
    let open = made.wide && !made.hidden;
    let inside = if open { inside } else { nothing() };
    column([
        button("Open", Do::Wide).opens(stands, Do::Hide, inside),
        space().height(100.0),
        button("Below", Do::Late).key(Key::Enter),
    ])
    .cross(Align::Start)
}

fn count(turns: &Turns<Made>) -> u32 {
    turns.look(|made, _| made.count)
}

#[test]
fn what_is_open_over_the_screen_has_the_presses_and_the_keyboard_until_it_is_gone() {
    let turns = shown(|made| opening(Opens::Middle, made));
    key(&turns, Key::Enter);
    assert_eq!(count(&turns), 10, "the key of the only layer there is");
    key(&turns, Key::Tab);
    key(&turns, Key::Enter);
    assert_eq!(focus(&turns).as_deref(), Some("Yes"));
    let told = turns.look(|_, ui| ui.in_words());
    assert!(!told.contains("Below") && told.contains("No"), "{told}");
    key(&turns, Key::Tab);
    assert_eq!(focus(&turns).as_deref(), Some("No"));
    key(&turns, Key::Tab);
    assert_eq!(focus(&turns).as_deref(), Some("Yes"));
    let yes = place(&turns, "Yes");
    assert!((yes.bottom() + 6.0 - 150.0).abs() < 1.0, "{yes:?}");
    // Over a button of the screen below, which is not pressed.
    press_at(&turns, place(&turns, "Below").centre());
    assert_eq!(count(&turns), 10);
    assert!(turns.look(|made, _| made.hidden), "dismissed");
    assert_eq!(focus(&turns).as_deref(), Some("Open"));
    press_at(&turns, place(&turns, "Below").centre());
    assert_eq!(count(&turns), 20, "though it still fades");
}

#[test]
fn escape_dismisses_what_is_open_and_only_its_keys_do_anything() {
    let turns = shown(|made| opening(Opens::Beside(MIDDLE), made));
    press_at(&turns, place(&turns, "Open").centre());
    assert_eq!(focus(&turns), None, "nobody came by Tab");
    assert!(place(&turns, "Yes").y > place(&turns, "Open").bottom());
    key(&turns, Key::Enter);
    assert_eq!(count(&turns), 1);
    key(&turns, Key::Escape);
    assert!(turns.look(|made, _| made.hidden));
    key(&turns, Key::Enter);
    assert_eq!(count(&turns), 11);
}

#[test]
fn return_does_what_has_the_keyboard_at_first_until_somebody_goes_elsewhere() {
    fn view(made: &Made) -> El<Do> {
        let answers = match made.wide && !made.hidden {
            true => row([button("Yes", Do::Late), button("No", Do::Hide).first()]),
            false => nothing(),
        };
        button("Open", Do::Wide).opens(Opens::Middle, Do::Hide, answers)
    }
    let turns = shown(view);
    press_at(&turns, place(&turns, "Open").centre());
    key(&turns, Key::Enter);
    assert!(turns.look(|made, _| made.hidden));
    assert_eq!(count(&turns), 0);
    let turns = shown(view);
    press_at(&turns, place(&turns, "Open").centre());
    key(&turns, Key::Tab);
    key(&turns, Key::Enter);
    assert_eq!(count(&turns), 10);
}

#[test]
fn the_only_list_in_a_sheet_scrolls_by_the_keys_wherever_the_keyboard_is() {
    const LINES: [&str; 3] = ["first", "second", "third"];
    let turns = shown(|_| {
        let lines = LINES.map(|name| column([say(name)]).height(80.0));
        let sheet = column([scroll("lines", column(lines))]).height(100.0);
        button("Open", Do::Wide).opens(Opens::Middle, None, sheet)
    });
    let after = |ms| turns.frame(Time::ZERO + Duration::from_millis(ms));
    let top = |name| place(&turns, name).y;
    let start = top("first");
    key(&turns, Key::Down);
    after(1000);
    assert!(top("first") < start);
    key(&turns, Key::End);
    after(2000);
    after(3000);
    assert_eq!(top("third"), start + 100.0 - 80.0);
}

#[test]
fn what_cannot_be_dismissed_stays_and_holds_what_is_below_it() {
    fn view(made: &Made) -> El<Do> {
        let working = match made.wide {
            true => say("Working"),
            false => nothing(),
        };
        let open = button("Open", Do::Wide).opens(Opens::Middle, None, working);
        column([open, button("Below", Do::Count)]).cross(Align::Start)
    }
    let turns = shown(view);
    press_at(&turns, place(&turns, "Open").centre());
    key(&turns, Key::Escape);
    press_at(&turns, place(&turns, "Below").centre());
    assert_eq!(count(&turns), 0);
    assert!(place(&turns, "Working").width > 0.0);
}

#[test]
fn command_and_a_full_stop_is_escape_on_a_mac_unless_the_menu_bar_has_it() {
    let turns = shown(|made| opening(Opens::Beside(MIDDLE), made));
    let around = Around {
        command: true,
        ..AROUND
    };
    turns.around(around, Time::ZERO);
    press_at(&turns, place(&turns, "Open").centre());
    let press = KeyPress {
        key: PERIOD.key,
        modifiers: PERIOD.modifiers,
        repeat: false,
    };
    turns.raise(|made| made.step(Do::Count), Time::ZERO);
    turns.input(Input::Key(press.clone()), Time::ZERO);
    assert_eq!(count(&turns), 11);
    assert!(!turns.look(|made, _| made.hidden));
    let turns = shown(|made| opening(Opens::Beside(MIDDLE), made));
    turns.around(around, Time::ZERO);
    press_at(&turns, place(&turns, "Open").centre());
    turns.input(Input::Key(press), Time::ZERO);
    assert!(turns.look(|made, _| made.hidden));
}

#[test]
fn what_comes_opens_its_room_and_what_goes_closes_it_and_is_not_pressed() {
    fn view(made: &Made) -> El<Do> {
        let banner = button("Banner", Do::Count)
            .height(40.0)
            .comes_and_goes(after(100));
        let banner = match made.wide && !made.hidden {
            true => banner,
            false => nothing(),
        };
        column([button("First", Do::Wide).height(20.0), banner, say("last")]).gap(10.0)
    }
    let turns = shown(view);
    let last = |at: u64| {
        turns.frame(after(at));
        place(&turns, "last").y
    };
    assert_eq!(last(0), 30.0);
    turns.raise(|made| made.step(Do::Wide), after(1000));
    assert_eq!(last(1000), 30.0);
    let halfway = last(1050);
    assert!(halfway > 30.0 && halfway < 80.0, "{halfway}");
    assert_eq!(last(1100), 80.0);
    assert_eq!(turns.wants().frame, None, "and is then still");
    turns.raise(|made| made.step(Do::Hide), after(2000));
    assert_eq!(last(2000), 80.0);
    let banner = turns.look(|_, ui| ui.named("Banner").map(|it| it.name));
    assert!(banner.is_err(), "it can no longer be pressed");
    assert!(last(2050) < 80.0);
    assert_eq!(last(2100), 30.0);
    let left = turns.look(|_, ui| ui.all_seen().iter().any(|it| it.name == "Banner"));
    assert!(!left);
}

#[test]
fn what_took_what_was_left_closes_its_least_room_as_it_goes() {
    fn view(made: &Made) -> El<Do> {
        let kept = match made.wide {
            true => nothing(),
            false => column([])
                .grow()
                .least(40.0, 0.0)
                .comes_and_goes(after(100)),
        };
        let wide = if made.wide { 100.0 } else { 60.0 };
        let beside = say("beside").width(wide).slides(after(100), made.wide);
        column([row([kept, beside]).width(100.0)]).cross(Align::Start)
    }
    let turns = shown(view);
    let beside = |at: u64| {
        turns.frame(after(at));
        place(&turns, "beside").x
    };
    assert_eq!(beside(0), 40.0);
    turns.raise(|made| made.step(Do::Wide), after(1000));
    assert_eq!(beside(1000), 40.0);
    let halfway = beside(1050);
    assert!(halfway > 0.0 && halfway < 40.0, "{halfway}");
    assert_eq!(beside(1100), 0.0);
}

#[test]
fn a_height_that_follows_what_is_in_it_eases_there_but_not_for_a_new_width() {
    fn view(made: &Made) -> El<Do> {
        let grown = column([]).height(if made.wide { 60.0 } else { 20.0 });
        let around = column([grown, words(span("a b c d", Type::words(13.0), INK))])
            .eases(after(100))
            .clip();
        column([around, say("last")])
    }
    let turns = shown(view);
    let last = |at: u64| {
        turns.frame(after(at));
        place(&turns, "last").y
    };
    let small = last(0);
    turns.raise(|made| made.step(Do::Wide), after(1000));
    assert_eq!(last(1000), small);
    let halfway = last(1050);
    assert!(halfway > small && halfway < small + 40.0, "{halfway}");
    assert_eq!(last(1100), small + 40.0);
    let narrow = Around {
        width: 12,
        ..AROUND
    };
    turns.around(narrow, after(1200));
    assert!(last(1200) > small + 41.0, "its words wrap, at once");
}

#[test]
fn files_let_go_over_an_area_come_to_it_and_it_says_so_while_they_are_held() {
    fn view(_: &Made) -> El<Do> {
        let hint = column([]).fill(RED).on_drag();
        let area = layers([button("Count", Do::Count), hint]).drops(|clip| {
            assert_eq!(clip.files, [std::path::PathBuf::from("a")]);
            Do::Late
        });
        let hint = column([]).fill(RED).on_drag();
        let folders = layers([hint]).drops_folders(|_| Do::Late);
        column([area.size(100.0, 100.0), folders.size(100.0, 100.0)]).cross(Align::Start)
    }
    let turns = shown(view);
    let red_at = |y| {
        let canvas = Cpu::default().draw(&turns.frame(Time::ZERO));
        let at = ((y * canvas.width + 90) * 4) as usize;
        canvas.pixels[at..at + 3] == [255, 0, 0]
    };
    let red = || red_at(90);
    let drag = |at, folders, words| {
        let drag = Drag::Over { at, folders, words };
        turns.input(Input::Drag(drag), Time::ZERO);
    };
    let held = |at, folders| drag(at, folders, false);
    let over = |at| held(at, false);
    press_at(&turns, place(&turns, "Count").centre());
    assert_eq!(count(&turns), 1, "nothing is in the way of a press");
    assert!(!red());
    over(point(50.0, 50.0));
    assert!(red() && turns.takes_drag());
    over(point(300.0, 50.0));
    assert!(!red() && !turns.takes_drag());
    let at = point(50.0, 50.0);
    // Words are for a field.
    drag(at, false, true);
    assert!(!red() && !turns.takes_drag());
    let clip = Clip {
        files: vec!["a".into()],
        ..Clip::default()
    };
    turns.input(Input::Drag(Drag::Dropped { at, clip }), Time::ZERO);
    assert!(!red());
    assert_eq!(count(&turns), 11);
    // One for folders shows itself for nothing else.
    held(point(50.0, 150.0), false);
    assert!(!red_at(190));
    held(point(50.0, 150.0), true);
    assert!(red_at(190));
}

/// Tabs this wide, with the last in front.
fn tabs(widths: &'static [f32]) -> El<Do> {
    let tab = |(at, width): (usize, &f32)| {
        let tab = layers([]).size(*width, 20.0);
        let tab = layers([tab]).name(format!("tab {at}"));
        tab.press(Offer::Ready(Do::Count))
    };
    let kids: Vec<_> = widths.iter().enumerate().map(tab).collect();
    strip("tabs", 50.0, 4.0, Some(widths.len() - 1), kids)
}

#[test]
fn the_widest_of_a_strip_give_way_first() {
    let turns = shown(|_| row([row([tabs(&[60.0, 200.0, 180.0])]).width(268.0)]));
    let width = |name| place(&turns, name).width;
    assert_eq!(
        [width("tab 0"), width("tab 1"), width("tab 2")],
        [60.0, 100.0, 100.0]
    );
}

#[test]
fn what_stands_beside_a_strip_gives_way_before_the_one_in_front() {
    let turns = shown(|_| {
        let name = say("a rather long name").lines(1);
        let tabs = row([tabs(&[80.0, 45.0])]).grow();
        row([row([row([name]).name("name"), tabs.name("strip")]).width(70.0)])
    });
    let width = |name| place(&turns, name).width;
    assert_eq!((width("tab 1"), width("strip")), (45.0, 45.0));
    assert_eq!(width("name"), 25.0);
}

#[test]
fn a_strip_too_long_scrolls_and_shows_the_one_in_front_or_with_the_keyboard() {
    let turns = shown(|_| row([row([tabs(&[100.0; 5])]).width(150.0)]));
    let x = |name| place(&turns, name).x;
    assert_eq!((x("tab 4"), x("tab 3")), (100.0, 46.0));
    let wheel = |by: f32| {
        let scroll = Scroll {
            at: point(20.0, place(&turns, "tab 4").y + 5.0),
            by: point(0.0, by),
            how: Scrolling::Wheel,
        };
        turns.input(Input::Scroll(scroll), Time::ZERO);
    };
    wheel(30.0);
    assert_eq!(x("tab 4"), 130.0, "a wheel moves it too");
    wheel(1000.0);
    assert_eq!(x("tab 0"), 0.0);
    wheel(-1000.0);
    let tab = |shift| {
        let press = KeyPress {
            key: Key::Tab,
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            repeat: false,
        };
        turns.input(Input::Key(press), Time::ZERO);
    };
    tab(false);
    assert_eq!(x("tab 2"), 0.0, "cut off at the edge, and the first to see");
    tab(true);
    assert_eq!(x("tab 1"), 0.0);
}

#[test]
fn the_one_in_front_of_a_strip_stays_in_sight_as_it_widens_unless_scrolled_away() {
    fn view(made: &Made) -> El<Do> {
        let widths: &[f32] = match made.wide {
            false => &[100.0, 100.0, 100.0, 30.0],
            true => &[100.0, 100.0, 100.0, 45.0],
        };
        row([row([tabs(widths)]).width(150.0)])
    }
    let widens = |turns: &Turns<Made>| {
        turns.raise(|app| app.step(Do::Wide), Time::ZERO);
    };
    let turns = shown(view);
    assert_eq!(place(&turns, "tab 3").right().round(), 150.0);
    widens(&turns);
    assert_eq!(place(&turns, "tab 3").right().round(), 150.0);

    let turns = shown(view);
    let scroll = Scroll {
        at: point(20.0, place(&turns, "tab 3").y + 5.0),
        by: point(0.0, 1000.0),
        how: Scrolling::Wheel,
    };
    turns.input(Input::Scroll(scroll), Time::ZERO);
    widens(&turns);
    assert_eq!(place(&turns, "tab 0").x, 0.0);
}

#[test]
fn what_is_stretched_keeps_its_height_as_what_is_in_it_changes() {
    fn view(made: &Made) -> El<Do> {
        let tall = if made.wide { 10.0 } else { 80.0 };
        let what = column([layers([]).size(50.0, tall)]).name("stretched");
        let beside = layers([]).size(50.0, 200.0);
        row([what.eases(Duration::from_millis(100)), beside]).cross(Align::Stretch)
    }
    let turns = shown(view);
    let tall = |now| {
        turns.frame(now);
        place(&turns, "stretched").height
    };
    let whole = tall(Time::ZERO);
    turns.raise(|app| app.step(Do::Wide), Time::ZERO);
    for ms in [0, 50, 100] {
        assert_eq!(tall(Duration::from_millis(ms)), whole);
    }
}

/// The colours of the boxes drawn, and how many things there are.
fn drawn(turns: &Turns<Made>, now: Time) -> Vec<What> {
    let frame = turns.frame(now);
    let painted = frame.layers.iter().flat_map(|layer| match layer {
        Layer::Paint(painted) => &painted[..],
        Layer::Page(_) => &[],
    });
    painted.map(|it| it.what.clone()).collect()
}

#[test]
fn what_a_press_did_shows_for_a_while_in_place_of_what_it_would_do() {
    const LONG: Time = Duration::from_millis(1500);
    fn view(_: &Made) -> El<Do> {
        let icon = layers([
            layers([]).size(10.0, 10.0).fill(RED).until_press(LONG),
            layers([]).size(10.0, 10.0).fill(BLUE).after_press(LONG),
        ]);
        icon.name("Copy").press(Offer::Ready(Do::Count))
    }
    let turns = shown(view);
    let shows = |now| match &drawn(&turns, now)[..] {
        [What::Shape(shape)] => shape.fill,
        other => panic!("one box, not {other:?}"),
    };
    let at = Time::ZERO;
    let red = shows(at);
    press_at(&turns, place(&turns, "Copy").centre());
    assert_ne!(shows(at), red, "it says that it did");
    let next = turns.look(|_, ui| ui.next());
    assert_eq!(next, Some(LONG), "and looks again then");
    assert_eq!(shows(LONG), red);
}

#[test]
fn what_stands_beside_an_open_card_is_drawn_fainter_until_that_goes() {
    fn view(_: &Made) -> El<Do> {
        let bar = |name: &'static str| {
            let card = layers([]).size(20.0, 20.0).fill(BLUE);
            let bar = layers([]).size(50.0, 50.0).fill(RED).name(name);
            bar.beside_glance(0.5)
                .glances(Opens::After(Align::End), Time::ZERO, card)
        };
        column([bar("one"), bar("two"), space().height(100.0)]).cross(Align::Start)
    }
    let turns = shown(view);
    let fills = || {
        let boxes = drawn(&turns, Time::ZERO);
        let fills = boxes.iter().filter_map(|it| match it {
            What::Shape(shape) => Some(shape.fill),
            _ => None,
        });
        fills.take(2).collect::<Vec<_>>()
    };
    let usual = fills()[0];
    assert_eq!(fills(), [usual, usual]);
    press_at(&turns, place(&turns, "one").centre());
    let open = fills();
    assert_eq!(open[0], usual);
    assert_ne!(open[1], usual);
    press_at(&turns, place(&turns, "two").centre());
    assert_eq!(fills(), [open[1], usual]);
}

#[test]
fn what_breathes_wakes_nobody_and_holds_still_under_what_covers_it() {
    fn view(made: &Made) -> El<Do> {
        let dot = layers([]).size(10.0, 10.0).fill(RED);
        let over = layers([]).size(30.0, 30.0).fill(BLUE);
        let over = if made.count > 0 { over } else { nothing() };
        let dot = layers([dot.breathes(Duration::from_millis(850))]).pad(20.0);
        let around = layers([]).size(50.0, 50.0).round(8.0).border(1.0, INK);
        // Its end reaches the dot, too faint to see.
        let below = layers([]).size(50.0, 20.0).shadow(Shadow {
            color: INK,
            soft: 9.0,
            down: 0.0,
        });
        column([layers([dot, around, over]), below])
    }
    let turns = shown(view);
    let frame = turns.frame(Time::ZERO);
    let [breath] = &frame.breaths[..] else {
        panic!("one dot, not {:?}", frame.breaths);
    };
    assert_eq!((breath.at.width, breath.at.height), (10.0, 10.0));
    assert_eq!(
        drawn(&turns, Time::ZERO).len(),
        2,
        "it is not drawn as well"
    );
    assert_eq!(turns.wants().frame, None);
    turns.raise(|made| made.step(Do::Count), Time::ZERO);
    assert!(turns.frame(Time::ZERO).breaths.is_empty());
    assert_eq!(drawn(&turns, Time::ZERO).len(), 4);
}

#[test]
fn what_scrolls_into_sight_says_so_once() {
    fn view(_: &Made) -> El<Do> {
        let what = layers([]).height(50.0).appears(Do::Count);
        scroll("list", column([layers([]).height(1000.0), what]))
    }
    let turns = shown(view);
    let count = || turns.look(|made, _| made.count);
    assert_eq!(count(), 0);
    let scroll = |y| Scroll {
        at: point(50.0, 50.0),
        by: point(0.0, y),
        how: Scrolling::Wheel,
    };
    turns.input(Input::Moved(point(50.0, 50.0)), Time::ZERO);
    for by in [-5000.0, 5000.0, -5000.0] {
        turns.input(Input::Scroll(scroll(by)), Time::ZERO);
    }
    assert_eq!(count(), 1);
}

#[test]
fn the_wheel_goes_to_what_a_list_that_all_shows_lies_over_but_not_through_a_fill() {
    fn view(made: &Made) -> El<Do> {
        let tall = column([button("Mark", Do::Count), layers([]).height(1000.0)]);
        let short = scroll("short", layers([]).height(20.0)).height(60.0);
        let over = match made.wide {
            false => short,
            true => short.fill(INK),
        };
        layers([scroll("tall", tall), over])
    }
    let turns = shown(view);
    let scroll = |y| {
        let scroll = Scroll {
            at: point(50.0, 50.0),
            by: point(0.0, y),
            how: Scrolling::Wheel,
        };
        turns.input(Input::Scroll(scroll), Time::ZERO);
        turns.frame(Time::from_secs(1));
        turns.input(
            Input::Scroll(Scroll {
                by: point(0.0, 0.0),
                ..scroll
            }),
            Time::from_secs(1),
        );
    };
    let top = || place(&turns, "Mark").y;
    let first = top();
    scroll(-30.0);
    assert!(top() < first);
    let there = top();
    turns.raise(|app| app.step(Do::Wide), Time::ZERO);
    scroll(-30.0);
    assert_eq!(top(), there);
}

#[test]
fn coming_onto_something_and_leaving_it_are_done_once_each_and_it_is_left_as_it_goes() {
    fn view(made: &Made) -> El<Do> {
        let kid = |x| layers([]).size(x, 40.0).pointed(Do::Count);
        let what = column([row([kid(40.0), kid(60.0)]).left(Do::Late)]);
        match made.count {
            13.. => nothing(),
            _ => what,
        }
    }
    let turns = shown(view);
    let made = || turns.look(|made, _| made.count);
    let to = |x| turns.input(Input::Moved(point(x, 10.0)), Time::ZERO);
    to(10.0);
    to(20.0);
    assert_eq!(made(), 1);
    to(50.0);
    assert_eq!(made(), 2, "still over what holds both");
    to(190.0);
    assert_eq!(made(), 12);
    to(10.0);
    assert_eq!(made(), 23, "it went from under the pointer");
}

#[test]
fn what_the_pointer_crosses_on_its_way_to_the_next_column_is_pointed_at_only_if_it_stops() {
    fn view(_: &Made) -> El<Do> {
        let one = || layers([]).size(80.0, 20.0).pointed(Do::Count);
        let first = column([one(), one(), one(), one()]);
        let next = layers([]).size(80.0, 200.0).name("next");
        row([first, next]).cross(Align::Start).leads_across()
    }
    let turns = shown(view);
    let made = || turns.look(|made, _| made.count);
    let to = |x, y, at| turns.input(Input::Moved(point(x, y)), after(at));
    to(10.0, 10.0, 0);
    assert_eq!(made(), 1);
    to(30.0, 25.0, 20);
    to(50.0, 45.0, 40);
    to(70.0, 65.0, 60);
    to(90.0, 75.0, 80);
    turns.frame(after(1000));
    assert_eq!(made(), 1, "it went on into the next column");
    to(10.0, 10.0, 1000);
    assert_eq!(made(), 2);
    to(30.0, 25.0, 1020);
    turns.frame(after(1199));
    assert_eq!(made(), 2);
    assert_eq!(turns.wants().frame, Some(after(1200)));
    turns.frame(after(1200));
    turns.wants();
    assert_eq!(made(), 3, "it stopped on the way");
    to(30.0, 45.0, 1300);
    assert_eq!(made(), 4, "down the same column is not across");
}

#[test]
fn an_edge_follows_the_pointer_at_once_and_slides_when_a_press_sends_it() {
    fn view(made: &Made) -> El<Do> {
        let edge = column([]).width(5.0).name("edge");
        let edge = edge.drags(|to| if to.x > 60.0 { Do::Late } else { Do::Hide });
        let width = if made.wide { 200.0 } else { 50.0 } + made.count as f32;
        let side = column([]).width(width).slides(after(100), made.wide);
        row([side, edge]).cross(Align::Stretch).height(100.0)
    }
    let turns = shown(view);
    let edge = |at: u64| {
        turns.frame(after(at));
        place(&turns, "edge").x
    };
    assert_eq!(edge(0), 50.0);
    let press = Press {
        at: point(53.0, 50.0),
        button: Button::Main,
        clicks: 1,
        modifiers: Modifiers::default(),
    };
    let moved = |x: f32| turns.input(Input::Moved(point(x, 50.0)), after(10));
    moved(53.0);
    assert_eq!(turns.wants().cursor, crate::window::Cursor::Columns);
    turns.input(Input::Down(press), after(10));
    // Held three points into it, its corner is that far behind the pointer.
    moved(63.0);
    assert_eq!(count(&turns), 0);
    moved(64.0);
    assert_eq!(count(&turns), 10);
    assert_eq!(edge(10), 60.0, "with the pointer");
    turns.input(Input::Up(press), after(10));
    moved(80.0);
    assert_eq!(count(&turns), 10, "let go");
    turns.raise(|made| made.step(Do::Wide), after(1000));
    let halfway = edge(1050);
    assert!(halfway > 60.0 && halfway < 210.0, "{halfway}");
    // Led elsewhere on its way, it is there no later.
    turns.raise(|made| made.step(Do::Count), after(1050));
    assert_eq!(edge(1100), 211.0);
}

#[test]
fn what_takes_keys_as_a_whole_has_them_from_a_press_beside_its_buttons() {
    fn view(_: &Made) -> El<Do> {
        let list = column([button("Row", Do::Wide), space().height(50.0)]);
        let list = list.name("list").keys(|press| match press.key {
            Key::Down => Some(Do::Count),
            _ => None,
        });
        column([button("Above", Do::Hide), list])
    }
    let turns = shown(view);
    key(&turns, Key::Down);
    assert_eq!(count(&turns), 0, "it has no keys yet");
    press_at(&turns, place(&turns, "Row").centre());
    assert_eq!(focus(&turns), None, "a button leaves them where they are");
    let list = place(&turns, "list");
    press_at(&turns, point(list.x + 5.0, list.bottom() - 5.0));
    assert_eq!(focus(&turns).as_deref(), Some("list"));
    key(&turns, Key::Down);
    assert_eq!(count(&turns), 1);
    key(&turns, Key::Tab);
    assert_eq!(focus(&turns).as_deref(), Some("Row"));
    key(&turns, Key::Down);
    assert_eq!(count(&turns), 2, "and what is in it");
}

#[test]
fn what_is_given_the_keyboard_is_ringed_for_whoever_goes_about_by_tab() {
    fn view(made: &Made) -> El<Do> {
        let card = layers([]).height(50.0).name("card").keys(|_| None);
        let card = card.takes_keys((made.count > 0).then_some(made.count));
        column([button("Go", Do::Count), card])
    }
    let ringed = |turns: &Turns<Made>| {
        assert_eq!(focus(turns).as_deref(), Some("card"));
        ring(turns).is_some()
    };
    let turns = shown(view);
    key(&turns, Key::Tab);
    key(&turns, Key::Enter);
    assert!(ringed(&turns));
    let turns = shown(view);
    press_at(&turns, place(&turns, "Go").centre());
    assert!(!ringed(&turns), "with the pointer they see where they went");
}

#[test]
fn what_is_no_field_takes_what_is_typed_while_it_has_the_keyboard_itself() {
    fn view(made: &Made) -> El<Do> {
        let lines = column([button("In", Do::Wide), space().height(50.0)]);
        let lines = lines.name("lines").keys(|_| None);
        let lines = lines.types(|words| match &*words {
            "é" => Some(Do::Count),
            _ => None,
        });
        column([lines, space().height(made.count as f32)])
    }
    let turns = shown(view);
    assert!(turns.typing().is_none());
    let lines = place(&turns, "lines");
    press_at(&turns, point(lines.x + 5.0, lines.bottom() - 5.0));
    assert!(matches!(
        turns.wants().keyboard,
        crate::window::Keyboard::Field(_)
    ));
    // With a dead key: nothing is typed until the letter is whole.
    let typing = || turns.typing().expect("it is typed into");
    typing().compose(None, "´", 1..1);
    turns.wants();
    assert_eq!((count(&turns), typing().composing()), (0, Some(0..1)));
    typing().replace(None, "é");
    turns.wants();
    assert_eq!((count(&turns), typing().len()), (1, 0));
    key(&turns, Key::Tab);
    assert_eq!(focus(&turns).as_deref(), Some("In"));
    assert_eq!(
        turns.wants().keyboard,
        crate::window::Keyboard::Keys,
        "not a button in it"
    );
}

#[test]
fn tab_from_something_that_has_the_keyboard_as_a_whole_goes_to_what_is_in_it() {
    fn view(_: &Made) -> El<Do> {
        let card = column([button("In", Do::Count), button("Last", Do::Count)]);
        let card = card.name("card").takes_keys(Some(1));
        column([button("Above", Do::Hide), card, button("Below", Do::Wide)])
    }
    let turns = shown(view);
    key(&turns, Key::Tab);
    assert_eq!(focus(&turns).as_deref(), Some("In"));
    let turns = shown(view);
    let back = KeyPress {
        key: Key::Tab,
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::default()
        },
        repeat: false,
    };
    turns.input(Input::Key(back), Time::ZERO);
    assert_eq!(focus(&turns).as_deref(), Some("Above"));
}

#[test]
fn a_flash_comes_once_for_each_cause_and_not_again_for_what_comes_into_sight_later() {
    fn view(made: &Made) -> El<Do> {
        let lit = |name: &str| {
            let it = column([]).size(20.0, 20.0).name(name);
            it.flashes(BLUE, made.wide)
        };
        let late = match made.count {
            0 => nothing(),
            _ => lit("late"),
        };
        column([lit("first"), late])
    }
    let turns = shown(view);
    // How much of its white is left, for each of the two.
    let red = |at: u64| {
        let canvas = Cpu::default().draw(&turns.frame(after(at)));
        [10, 30].map(|y| canvas.pixels[((y * canvas.width + 10) * 4) as usize])
    };
    assert_eq!(red(0), [0, 255]);
    let [halfway, _] = red(600);
    assert!((1..255).contains(&halfway), "{halfway}");
    assert_eq!(red(1000), [255, 255]);
    assert_eq!(turns.wants().frame, None);
    turns.raise(|app| app.step(Do::Count), after(1100));
    assert_eq!(red(1100), [255, 255], "the same cause, seen late");
    turns.raise(|app| app.step(Do::Wide), after(1200));
    assert_eq!(red(1200), [0, 0]);
}

#[test]
fn what_fits_the_first_window_is_there_at_once_and_what_a_later_one_lets_in_comes() {
    struct Fits;
    impl App for Fits {
        type Action = Do;
        type Effect = ();
        fn step(&mut self, _: Do) -> Vec<()> {
            Vec::new()
        }
        fn screen(&self, around: &Around) -> El<Do> {
            let side = |least: u32| match around.width >= least {
                true => column([]).width(50.0).comes_and_goes(after(100)),
                false => nothing(),
            };
            row([side(400), side(800), column([]).size(9.0, 9.0).name("last")])
        }
        fn carry_out(&mut self, _: (), _: &dyn Window) {}
    }
    let turns = Turns::new(Fits, theme());
    let last = |width: u32, at: u64| {
        turns.around(Around { width, ..AROUND }, after(at));
        turns.frame(after(at));
        let seen = turns.look(|_, ui| ui.all_seen());
        seen.iter().rfind(|it| it.name == "last").unwrap().at.x
    };
    assert_eq!(last(400, 0), 50.0);
    assert_eq!(last(800, 1000), 50.0);
    assert_eq!(last(800, 1100), 100.0);
}

/// Keeps what the screen asks of its window.
#[derive(Default)]
struct Asked(RefCell<Vec<Ask>>);

impl Window for Asked {
    fn ask(&self, ask: Ask) {
        self.0.borrow_mut().push(ask);
    }
}

fn about(name: &str) -> Vec<Item<Do>> {
    vec![Item::new(name, Offer::Ready(Do::Count))]
}

#[test]
fn the_menu_key_is_about_the_row_chosen_in_the_list_that_has_the_keyboard() {
    fn view(_: &Made) -> El<Do> {
        let row = |name: &str, on| button(name, Do::Late).on(on).second_menu(about(name));
        column([row("one", false), row("two", true)]).keys(|_| None)
    }
    let turns = shown(view);
    let asked = Rc::new(Asked::default());
    let window: Rc<dyn Window> = asked.clone();
    turns.in_window(&window);
    turns.frame(Time::ZERO);
    key(&turns, Key::Tab);
    key(&turns, Key::Menu);
    let Some(Ask::Menu { items, at, .. }) = asked.0.borrow_mut().pop() else {
        panic!("a menu")
    };
    assert!(matches!(&items[..], [MenuItem::Item { name, .. }] if name == "two"));
    let [one, two] = ["one", "two"].map(|name| place(&turns, name));
    assert!(at.y >= two.bottom() && two.y > one.y, "under it");
}

#[test]
fn a_screen_reader_opens_the_menu_of_a_row() {
    use crate::window::accesskit::{Action, ActionRequest, TreeId};
    fn view(_: &Made) -> El<Do> {
        let row = |name: &str| button(name, Do::Late).second_menu(about(name));
        column([row("one"), row("two"), button("three", Do::Late)])
    }
    let turns = shown(view);
    let asked = Rc::new(Asked::default());
    let window: Rc<dyn Window> = asked.clone();
    turns.in_window(&window);
    turns.frame(Time::ZERO);
    let told = turns.access();
    let node = |id| {
        told.nodes
            .iter()
            .find(|it| it.0 == id)
            .expect("it is told of")
    };
    let kids = told.nodes[0].1.children().iter();
    let shown: Vec<_> = kids
        .map(|id| node(*id).1.label().unwrap_or_default())
        .collect();
    assert_eq!(
        shown,
        ["one", "Actions for one", "two", "Actions for two", "three"]
    );
    let menu = told.nodes.iter();
    let mut menu = menu.filter(|it| it.1.label() == Some("Actions for two"));
    turns.input(
        Input::Access(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: menu.next().expect("it is told of").0,
            data: None,
        }),
        Time::ZERO,
    );
    let Some(Ask::Menu { items, .. }) = asked.0.borrow_mut().pop() else {
        panic!("a menu")
    };
    assert!(matches!(&items[..], [MenuItem::Item { name, .. }] if name == "two"));
}

#[test]
fn what_is_left_out_by_hand_is_neither_seen_nor_stopped_at() {
    fn view(_: &Made) -> El<Do> {
        let kids = [
            row([button("Count", Do::Count), say("/").stiff()]),
            button("Wide", Do::Wide),
        ];
        by_hand(kids, |room| {
            room.put(1, rect(0.0, 0.0, 100.0, 30.0));
            30.0
        })
        .pad(4.0)
    }
    let turns = shown(view);
    assert!(turns.look(|_, ui| ui.named("Count").is_err() && ui.named("/").is_err()));
    key(&turns, Key::Tab);
    assert_eq!(focus(&turns).as_deref(), Some("Wide"));
}

/// So many rows down the side, each with a card beside it.
fn glancing(rows: &[&'static str]) -> El<Do> {
    let row = |name: &&'static str| {
        let card = column([button("In it", Do::Count), layers([]).height(100.0)])
            .size(100.0, 200.0)
            .fill(BLUE)
            .name(format!("card of {name}"));
        layers([])
            .size(100.0, 40.0)
            .name(*name)
            .press(Offer::Ready(Do::Late))
            .glances(Opens::After(Align::End), after(250), card)
    };
    column(rows.iter().map(row)).cross(Align::Start)
}

/// The cards there are at this moment.
fn cards(turns: &Turns<Made>, at: u64) -> Vec<String> {
    turns.frame(after(at));
    let seen = turns.look(|_, ui| ui.all_seen());
    let names = seen.into_iter().map(|it| it.name);
    names.filter(|name| name.starts_with("card")).collect()
}

#[test]
fn a_card_comes_after_a_rest_and_stays_while_the_pointer_is_over_it() {
    fn view(_: &Made) -> El<Do> {
        column([space().height(200.0), glancing(&["one"])])
    }
    let turns = shown(view);
    let to = |x, y, at| turns.input(Input::Moved(point(x, y)), after(at));
    to(50.0, 220.0, 0);
    assert_eq!(cards(&turns, 249), [""; 0]);
    assert_eq!(turns.wants().frame, Some(after(250)));
    assert_eq!(cards(&turns, 250), ["card of one"]);
    let (one, card) = (place(&turns, "one"), place(&turns, "card of one"));
    assert_eq!((card.x, card.bottom()), (one.right() + 6.0, one.bottom()));
    to(103.0, 220.0, 300);
    assert_eq!(cards(&turns, 479).len(), 1, "between the two");
    to(120.0, 220.0, 479);
    assert_eq!(cards(&turns, 2000).len(), 1);
    press_at(&turns, place(&turns, "In it").centre());
    assert_eq!(count(&turns), 1);
    press_at(&turns, point(150.0, 220.0));
    assert_eq!(
        count(&turns),
        1,
        "beside its button is not what it belongs to"
    );
    assert_eq!(focus(&turns), None);
    to(350.0, 20.0, 2000);
    assert_eq!(cards(&turns, 2179).len(), 1);
    assert_eq!(cards(&turns, 2180), [""; 0]);
    assert_eq!(turns.wants().frame, None);
}

#[test]
fn a_press_on_what_has_a_card_puts_that_away_until_the_pointer_comes_again() {
    let turns = shown(|_| glancing(&["one"]));
    let to = |x, at| turns.input(Input::Moved(point(x, 20.0)), after(at));
    to(50.0, 0);
    assert_eq!(cards(&turns, 250).len(), 1);
    press_at(&turns, point(50.0, 20.0));
    assert_eq!(count(&turns), 10);
    assert_eq!(cards(&turns, 2000), [""; 0]);
    to(350.0, 2000);
    to(50.0, 2000);
    assert_eq!(cards(&turns, 2250).len(), 1);
}

#[test]
fn what_a_press_brings_under_the_pointer_shows_no_card_until_that_moves() {
    fn view(made: &Made) -> El<Do> {
        let names = [["one", "two"], ["three", "four"]][usize::from(made.count > 0)];
        column([glancing(&names).id(names[0])])
    }
    let turns = shown(view);
    let to = |y, at| turns.input(Input::Moved(point(50.0, y)), after(at));
    to(20.0, 0);
    assert_eq!(cards(&turns, 250), ["card of one"]);
    press_at(&turns, point(50.0, 20.0));
    assert_eq!(cards(&turns, 2000), [""; 0]);
    to(60.0, 2000);
    assert_eq!(cards(&turns, 2000), [""; 0]);
    assert_eq!(cards(&turns, 2250), ["card of four"]);
}

#[test]
fn a_press_on_what_only_has_a_card_shows_it() {
    fn view(_: &Made) -> El<Do> {
        let card = layers([]).size(100.0, 200.0).fill(BLUE).name("card");
        let what = layers([]).size(100.0, 40.0).name("what");
        column([what.glances(Opens::After(Align::End), after(250), card)]).cross(Align::Start)
    }
    let turns = shown(view);
    turns.input(Input::Moved(point(50.0, 20.0)), after(0));
    assert_eq!(cards(&turns, 0), [""; 0]);
    press_at(&turns, point(50.0, 20.0));
    assert_eq!(cards(&turns, 0), ["card"]);
    press_at(&turns, point(50.0, 20.0));
    assert_eq!(cards(&turns, 2000), ["card"]);
    turns.input(Input::Moved(point(50.0, 300.0)), after(2000));
    turns.frame(after(2000));
    assert_eq!(cards(&turns, 3000), [""; 0]);
}

#[test]
fn a_card_stays_for_a_pointer_on_its_way_to_it_across_others() {
    let turns = shown(|_| glancing(&["one", "two", "three", "four"]));
    let to = |x, y, at| turns.input(Input::Moved(point(x, y)), after(at));
    to(10.0, 10.0, 0);
    assert_eq!(cards(&turns, 250), ["card of one"]);
    for step in 1..=5_u8 {
        let (far, at) = (f32::from(step), 250 + u64::from(step) * 100);
        to(10.0 + 17.0 * far, 10.0 + 25.0 * far, at);
        assert_eq!(cards(&turns, at + 99), ["card of one"], "step {step}");
    }
    to(110.0, 140.0, 850);
    assert_eq!(cards(&turns, 2000), ["card of one"]);
    // Straight down is on to the next.
    to(50.0, 10.0, 2000);
    to(50.0, 50.0, 2050);
    assert_eq!(cards(&turns, 2229), ["card of one"]);
    assert_eq!(cards(&turns, 2230), ["card of two"]);
}

#[test]
fn a_press_beside_a_field_gives_it_the_keyboard_where_nothing_else_takes_the_press() {
    fn view(_: &Made) -> El<Do> {
        let look = crate::field::Look {
            set: Type::words(15.0),
            leading: 0.0,
            ink: INK,
            placeholder: INK,
            caret: INK,
        };
        let given = crate::edit::Given::default();
        let words = crate::field::field("draft", given, look, |_| Do::Late);
        let foot = row([button("Send", Do::Count), space()]);
        let frame = column([words.el([]).name("Message"), foot.height(40.0)]);
        column([frame.name("frame").leads_to_field(), space().height(40.0)])
    }
    let turns = shown(view);
    press_at(&turns, place(&turns, "Send").centre());
    assert_eq!((count(&turns), focus(&turns)), (1, None));
    let frame = place(&turns, "frame");
    press_at(&turns, point(frame.right() - 5.0, frame.bottom() - 5.0));
    assert_eq!(focus(&turns).as_deref(), Some("Message"));
}

/// A line with dashes that run along it, over a box and in a round one.
struct Runs;
#[derive(Default)]
struct Running {
    stands: Stands,
    drawn: Drawn,
}

impl Filling<Do> for Runs {
    type Kept = Running;
    fn make(&self) -> Running {
        Running::default()
    }
    fn update(&self, _: &mut Running) {}
}

impl Kept<Do> for Running {
    fn widths(&mut self, _: &mut Shop) -> (f32, f32) {
        (100.0, 100.0)
    }
    fn height(&mut self, _: &mut Shop, _: f32) -> f32 {
        60.0
    }
    fn settle(&mut self, _: &mut Shop, _: Rect, stands: &Stands) -> bool {
        self.stands = *stands;
        false
    }
    fn wakes(&self, now: Time) -> Option<Time> {
        (!self.stands.still).then_some(now)
    }
    fn paint(&mut self, _: &mut Shop, at: Rect, brush: &mut Brush) {
        let gone = match self.stands.still {
            true => 0.0,
            false => self.stands.now.as_millis() as f32 / 10.0,
        };
        let mut sketch = Sketch::default();
        sketch.fill("M0 0H100V20H0Z", BLUE);
        let line = Line {
            wide: 4.0,
            dash: Some([10.0, 20.0]),
            phase: -gone,
        };
        sketch.stroke("M15 10H100", RED, line);
        sketch.within(rounded(rect(0.0, 30.0, 40.0, 30.0), 10.0), |sketch| {
            sketch.fill(dot(point(0.0, 30.0), 100.0), RED.alpha(51, 51));
        });
        brush.sketch(at, sketch, &mut self.drawn);
    }
    fn input(&mut self, _: &Input, _: Rect, _: Time) -> Came<Do> {
        Came::default()
    }
    fn said(&self) -> String {
        "runs".into()
    }
}

#[test]
fn a_slot_draws_paths_anew_each_frame_unless_the_person_wants_less_motion() {
    fn view(made: &Made) -> El<Do> {
        let above = space().height(if made.wide { 2000.0 } else { 0.0 });
        scroll(
            "all",
            column([above, slot("runs", Runs)]).cross(Align::Start),
        )
    }
    let turns = shown(view);
    let draw = |at: u64| {
        let canvas = Cpu::default().draw(&turns.frame(after(at)));
        move |x: u32, y: u32| {
            let at = ((y * canvas.width + x) * 4) as usize;
            [0, 1, 2].map(|part| canvas.pixels[at + part])
        }
    };
    let (red, blue) = ([255, 0, 0], [0, 0, 255]);
    let start = draw(0);
    assert_eq!(
        (start(20, 10), start(35, 10), start(50, 10)),
        (red, blue, red)
    );
    assert_eq!(
        (start(20, 4), start(14, 10)),
        (blue, red),
        "its ends are round"
    );
    assert_eq!(start(20, 45), [255, 204, 204], "a fifth of it");
    assert_eq!(start(1, 31), [255; 3], "the round corner");
    assert_eq!(start(45, 45), [255; 3], "outside");
    assert_eq!(turns.wants().frame, Some(after(0)));
    let later = draw(150);
    assert_eq!((later(20, 10), later(35, 10)), (blue, red), "15 points on");
    let still = Around {
        reduced_motion: true,
        ..AROUND
    };
    turns.around(still, after(150));
    let rests = turns.frame(after(200));
    assert_eq!(turns.wants().frame, None);
    turns.input(Input::Moved(point(5.0, 5.0)), after(300));
    turns.around(still, after(300));
    assert!(*turns.frame(after(300)) == *rests, "nor is it drawn again");
    turns.around(AROUND, after(300));
    turns.frame(after(300));
    turns.raise(|made| made.step(Do::Wide), after(300));
    turns.frame(after(310));
    assert_eq!(turns.wants().frame, None, "it is out of sight");
}

#[test]
fn what_is_scaled_is_laid_out_as_before_only_larger() {
    fn screen(by: f32) -> El<Do> {
        let kids = [
            say("one").name("one"),
            column([say("some words that take more than a line")]).name("two"),
        ];
        let placed = by_hand(kids, |room| {
            let tall = room.height_at(1, 90.0);
            room.put(0, rect(0.0, 0.0, 40.0, 20.0));
            room.put(1, rect(40.0, 20.0, 90.0, tall));
            20.0 + tall
        });
        let end = layers([]).size(10.0, 10.0).name("end");
        column([placed, end]).pad(5.0).gap(7.0).scaled(by)
    }
    let once = shown(|_| screen(1.0));
    let twice = shown(|_| screen(2.0));
    for name in ["one", "two", "end"] {
        let (was, is) = (place(&once, name), place(&twice, name));
        assert_eq!((is.x, is.y), (was.x * 2.0, was.y * 2.0), "{name}");
    }
}

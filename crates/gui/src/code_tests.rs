//! Code blocks and whole files, on made-up screens.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::code::{Inks, code};
use crate::color::Shade;
use crate::el::*;
use crate::geom::{Point, point};
use crate::paint::{Layer, Paint, What};
use crate::tests::{AROUND, INK, say, theme};
use crate::text::Type;
use crate::turns::{App, Turns};
use crate::window::{
    Around, Button, Content, Input, Modifiers, Press, Scroll, Scrolling, Time, Window,
};

const SET: Type = Type::code(13.0);
const BLUE: Shade = Shade::hex(0x0000FF, 0x0000FF);

struct Made {
    text: Arc<str>,
    inks: Inks,
    view: fn(&Made) -> El<()>,
}

impl App for Made {
    type Action = ();
    type Effect = ();

    fn step(&mut self, (): (), _: Time) -> Vec<()> {
        Vec::new()
    }

    fn screen(&self, _: &Around, _: Time) -> El<()> {
        (self.view)(self)
    }

    fn carry_out(&mut self, (): (), _: &dyn Window) {}
}

fn file(made: &Made) -> El<()> {
    let lines = code(made.text.clone(), SET, INK).inked(made.inks.clone());
    scroll("file", lines.wraps().numbered(1, BLUE).el("code").selects())
}

fn block(made: &Made) -> El<()> {
    let lines = code(made.text.clone(), SET, INK).inked(made.inks.clone());
    column([say("Look:"), lines.el("code"), say("done")]).selects()
}

fn shown(text: &str, view: fn(&Made) -> El<()>) -> Rc<Turns<Made>> {
    let made = Made {
        text: text.into(),
        inks: Inks::default(),
        view,
    };
    let turns = Rc::new(Turns::new(made, theme()));
    turns.around(AROUND, Time::ZERO);
    turns
}

fn news(turns: &Turns<Made>, news: impl FnOnce(&mut Made) + 'static) {
    let step = |made: &mut Made| {
        news(made);
        Vec::new()
    };
    turns.raise(step, Time::ZERO);
}

fn scrolls(turns: &Turns<Made>, by: Point) {
    let scroll = Scroll {
        at: point(200.0, 30.0),
        by,
        how: Scrolling::Fingers,
    };
    turns.input(Input::Scroll(scroll), Time::ZERO);
}

/// Presses, moves with the button held, and lets go.
fn drag(turns: &Turns<Made>, from: Point, to: Point) -> String {
    let press = |at| Press {
        at,
        button: Button::Main,
        clicks: 1,
        modifiers: Modifiers::default(),
    };
    turns.input(Input::Down(press(from)), Time::ZERO);
    turns.input(Input::Moved(to), Time::ZERO);
    let picked = turns.look(|_, ui| ui.picked_words()).unwrap_or_default();
    turns.input(Input::Up(press(to)), Time::ZERO);
    picked
}

fn painted(turns: &Turns<Made>, now: Time) -> Vec<Paint> {
    let frame = turns.frame(now);
    let layers = frame.layers.iter().filter_map(|layer| match layer {
        Layer::Paint(paints) => Some(paints.clone()),
        Layer::Page(_) => None,
    });
    layers.flatten().collect()
}

/// Where each run of letters in a colour starts.
fn runs(turns: &Turns<Made>, ink: Shade) -> Vec<Point> {
    let paints = painted(turns, Time::ZERO).into_iter();
    let runs = paints.filter_map(|paint| match paint.what {
        What::Text(text) if text.color == ink.light => Some(text.at),
        _ => None,
    });
    runs.collect()
}

#[test]
fn a_file_of_twenty_thousand_lines_draws_what_shows_and_copies_all_of_it() {
    let text: String = (0..20_000)
        .map(|at| format!("let x{at} = {at};\n"))
        .collect();
    let turns = shown(&text, file);
    assert!(painted(&turns, Time::ZERO).len() < 100);
    let row = turns.look(|_, ui| ui.fonts().line_height(SET));
    scrolls(&turns, point(0.0, -10_000.0 * row));
    let lines = runs(&turns, INK);
    assert!(lines.len() > 5 && lines.len() < 40, "{}", lines.len());
    let one = drag(&turns, point(80.0, 1.0), point(399.0, 1.0));
    assert!(one.ends_with("= 10000;"), "{one}");
    // Everything, with no number of a line in it.
    drag(&turns, point(80.0, 1.0), point(399.0, 1.0));
    turns.look(|_, ui| ui.pick_all());
    assert_eq!(turns.look(|_, ui| ui.picked_words()), Some(text));
}

#[test]
fn a_long_line_goes_on_under_itself_and_pushes_the_next_down() {
    let long = format!("    {}\nnext", "word ".repeat(30));
    let turns = shown(&long, file);
    let starts = runs(&turns, INK);
    let row = turns.look(|_, ui| ui.fonts().line_height(SET));
    let (next, on) = starts.split_last().expect("lines");
    assert!(on.len() >= 4);
    // Two letters further in than its first word, which its four spaces are
    // drawn before.
    let letter = 13.0 * 0.6;
    assert!((on[1].x - on[0].x - 6.0 * letter).abs() < 1.5, "{on:?}");
    assert!((next.y - on[0].y - on.len() as f32 * row).abs() < 1.5);
    assert_eq!(next.x, on[0].x);
    // Its numbers stand by its first row.
    let numbers = runs(&turns, BLUE);
    assert_eq!([numbers[0].y, numbers[1].y], [on[0].y, next.y]);
}

#[test]
fn tabs_and_signs_that_do_not_show_are_drawn_apart_and_copied_as_they_are() {
    let text = "\ta\u{1b}b\r\n\tif x {\r\n";
    let turns = shown(text, file);
    let all = drag(&turns, point(0.0, 1.0), point(399.0, 299.0));
    assert_eq!(all, text);
    let one = drag(&turns, point(0.0, 1.0), point(399.0, 1.0));
    assert_eq!(one, "\ta\u{1b}b\r");
}

#[test]
fn room_around_code_is_kept_clear() {
    fn view(made: &Made) -> El<()> {
        let lines = code(made.text.clone(), SET, INK).el("code");
        column([lines.pads([20.0, 0.0, 0.0, 30.0])]).selects()
    }
    let turns = shown("one\ntwo", view);
    let starts = runs(&turns, INK);
    let row = turns.look(|_, ui| ui.fonts().line_height(SET));
    assert_eq!(starts[0].x, 30.0);
    assert!(starts[0].y > 20.0 && starts[0].y < 20.0 + row);
    let two = point(200.0, 20.0 + 1.5 * row);
    assert_eq!(drag(&turns, point(31.0, two.y), two), "two");
}

#[test]
fn more_text_leaves_what_is_selected_and_colour_arrives_without_moving_anything() {
    let text = "fn main() {\n    call();\n";
    let turns = shown(text, block);
    let was = drag(&turns, point(20.0, 5.0), point(399.0, 40.0));
    assert!(was.contains("fn main() {\n"), "{was}");
    let starts = runs(&turns, INK);
    news(&turns, |made| {
        made.text = format!("{}}}\n", made.text).into();
        made.inks = Arc::new(vec![(0..2, BLUE)]);
    });
    assert_eq!(turns.look(|_, ui| ui.picked_words()), Some(was));
    assert_eq!(runs(&turns, BLUE).len(), 1);
    assert_eq!(runs(&turns, BLUE)[0], starts[1]);
    // A drag goes on from the words above into it and out below.
    let through = drag(&turns, point(0.0, 5.0), point(399.0, 299.0));
    assert_eq!(through, "Look:\nfn main() {\n    call();\n}\n\ndone");
}

#[test]
fn long_lines_in_a_block_scroll_sideways_by_themselves() {
    let long = format!("start {} end\nshort", "x".repeat(100));
    let turns = shown(&long, block);
    let first = runs(&turns, INK)[1];
    let quiet = painted(&turns, Time::ZERO).len();
    scrolls(&turns, point(-50.0, 3.0));
    assert_eq!(runs(&turns, INK)[1].x, first.x - 50.0);
    // Nothing is drawn beside it, and its bar goes again.
    assert_eq!(painted(&turns, Time::ZERO).len(), quiet + 1);
    assert!(turns.wants().frame.is_some());
    assert_eq!(painted(&turns, Duration::from_secs(2)).len(), quiet);
    assert_eq!(turns.wants().frame, None);
    // Down is for what is around it.
    scrolls(&turns, point(-3.0, -50.0));
    assert_eq!(runs(&turns, INK)[1].x, first.x - 50.0);
    // Held past its side, a drag goes to the end of the line.
    let press = Press {
        at: point(100.0, first.y - 3.0),
        button: Button::Main,
        clicks: 1,
        modifiers: Modifiers::default(),
    };
    turns.input(Input::Down(press), Time::ZERO);
    turns.input(Input::Moved(point(430.0, first.y - 3.0)), Time::ZERO);
    for frame in 1..400 {
        turns.frame(Duration::from_millis(8 * frame));
    }
    let picked = turns.look(|_, ui| ui.picked_words()).unwrap_or_default();
    assert!(picked.ends_with("x end"), "{picked}");
}

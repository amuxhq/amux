use app_core::kit::{App, Broken, Handed, Input, Ms, Offer, Output, Seed};

use super::*;

/// Counts presses, and counts one more a second after the last.
struct Counter {
    pressed: u32,
}

#[derive(Clone, Debug, PartialEq)]
struct Count {
    pressed: u32,
    press: Offer<()>,
}

impl Handed for Count {
    type Change = Count;
    type Copy = Self;

    fn since(&self, was: Option<&Self>) -> Vec<Count> {
        match was == Some(self) {
            true => Vec::new(),
            false => vec![self.clone()],
        }
    }

    fn apply(copy: Option<Self>, mut changes: Vec<Count>) -> Option<Self> {
        changes.pop().or(copy)
    }
}

impl App for Counter {
    type Config = ();
    type Intent = ();
    type Screen = Count;

    fn new(_: Seed, (): ()) -> Self {
        Self { pressed: 0 }
    }

    fn step(&mut self, now: Ms, input: Input<()>, out: &mut Vec<Output>) {
        match input {
            Input::Intent(()) => {
                self.pressed += 1;
                out.push(Output::Wake(Some(now + 1_000)));
            }
            Input::Due => self.pressed += 1,
            _ => {}
        }
    }

    fn screen(&self) -> Count {
        Count {
            pressed: self.pressed,
            press: Offer::Ready(()),
        }
    }

    fn check(&self) -> Result<(), Broken> {
        Ok(())
    }
}

#[test]
fn a_screen_stays_as_it_was_read_while_another_hold_steps_the_app() {
    let app = TestApp::<Counter>::bare(());
    let mut world = app.handle();
    let before = app.screen();
    let press = before.press.clone();
    world.press(&press);
    let after = app.screen();
    assert_eq!((before.pressed, after.pressed), (0, 1));
}

#[test]
fn time_passes_through_each_moment_the_app_asked_for() {
    let mut app = TestApp::<Counter>::bare(());
    let press = app.screen().press.clone();
    app.press(&press).advance(999);
    assert_eq!(app.screen().pressed, 1);
    app.advance(1);
    assert_eq!(app.screen().pressed, 2);
}

/// Ticks each second, and shows its ticks through a memo that forgets to
/// name them: a screen that goes stale on a wake.
#[derive(Default)]
struct Stale {
    ticks: u32,
    shown: app_core::kit::Memo<(), u32>,
}

impl App for Stale {
    type Config = ();
    type Intent = ();
    type Screen = Count;

    fn new(_: Seed, (): ()) -> Self {
        Self::default()
    }

    fn step(&mut self, now: Ms, input: Input<()>, out: &mut Vec<Output>) {
        if let Input::Due = input {
            self.ticks += 1;
        }
        out.push(Output::Wake(Some(now + 1_000)));
    }

    fn screen(&self) -> Count {
        Count {
            pressed: *self.shown.get((), || self.ticks),
            press: Offer::Ready(()),
        }
    }

    fn check(&self) -> Result<(), Broken> {
        Ok(())
    }
}

#[test]
#[should_panic(expected = "what the app shows is not what the core holds")]
fn a_screen_gone_stale_on_a_quiet_step_is_caught_when_it_is_read() {
    let mut app = TestApp::<Stale>::bare(());
    app.advance(1_000);
    let _ = app.screen();
}

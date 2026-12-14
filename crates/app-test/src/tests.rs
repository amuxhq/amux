use app_core::kit::Broken;

use super::*;

/// Counts presses, and counts one more a second after the last.
struct Counter {
    pressed: u32,
}

#[derive(Clone, Debug)]
struct Press;

impl From<Act> for Press {
    fn from(act: Act) -> Self {
        panic!("a counter has no {act:?}")
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Count {
    pressed: u32,
    press: Offer<()>,
}

impl From<()> for Press {
    fn from((): ()) -> Self {
        Press
    }
}

impl HasFields for Count {
    fn fields(&self) -> Vec<(FieldId, Given)> {
        Vec::new()
    }
}

impl Handed for Count {
    type Change = Count;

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
    type Intent = Press;
    type Screen = Count;

    fn new(_: Seed, (): ()) -> Self {
        Self { pressed: 0 }
    }

    fn step(&mut self, now: Ms, input: Input<Press>, out: &mut Vec<Output>) {
        match input {
            Input::Intent(Press) => {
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

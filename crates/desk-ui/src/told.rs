//! What a screen reader is told of something drawn alone, for the tests.

use gui::el::El;
use gui::turns::{App, Turns};
use gui::window::{Around, Bounce, Content as _, Phone, ScrollBars, Time, Window};

use crate::Do;
use crate::theme::theme;

struct Alone<F>(F);

impl<F: Fn() -> El<Do>> App for Alone<F> {
    type Action = Do;
    type Effect = ();

    fn step(&mut self, _: Do) -> Vec<()> {
        Vec::new()
    }

    fn screen(&self, _: &Around) -> El<Do> {
        (self.0)()
    }

    fn carry_out(&mut self, (): (), _: &dyn Window) {}
}

/// Each thing in it on a line of its own: its role, and its name in quotes.
pub fn told(screen: impl Fn() -> El<Do> + 'static) -> String {
    let turns = Turns::new(Alone(screen), theme());
    let around = Around {
        width: 700,
        height: 500,
        scale: 1.0,
        dark: false,
        active: true,
        command: true,
        buttons: [0.0; 2],
        more_contrast: false,
        reduced_motion: true,
        scroll_bars: ScrollBars::Overlay,
        bounce: Bounce::default(),
        phone: Phone::NONE,
    };
    turns.around(around, Time::ZERO);
    turns.look(|_, ui| ui.in_words())
}

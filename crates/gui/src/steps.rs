//! What a person does, written a line a step, and doing it: for whoever
//! works on a screen, and every program that shows them one without a window.

use std::fmt::Debug;

use crate::geom::{Point, Rect, Size, point, size};
use crate::ui::Ui;
use crate::window::{
    Button, Input, Key, KeyPress, MenuItem, Modifiers, Press, Scroll, Scrolling, Time, Touch,
    Touching,
};

/// The steps every such program takes, for what it says of itself.
pub const USAGE: &str = "\
  press NAME        presses the control of this name
  click X,Y [HELD]  as in click 40,300 shift
  move X,Y          drag X,Y X,Y, pressed at the first and let go at the second
  scroll X,Y BY [TIMES [WORDS]]
                    BY is up, or down where it is below nothing. A scroll
                    goes on, a frame apart, so many times, or until WORDS are
                    on screen
  tap X,Y           with a finger, or tap NAME
  hold X,Y [X,Y]    a finger that rests there, and then goes on to the second.
                    Says the menu that opens, if one does
  swipe X,Y X,Y [MS]
                    a finger that goes from one to the other in so long, 200
                    where nothing is said, and lets go as it goes
  choose NAME       an item of the menu last opened, or beside selected words
  key KEYS          as in enter, cmd+n, shift+tab
  type WORDS        a letter at a time, into the field with the keyboard, or
                    as keys where no field has it
  wait MS           until WORDS, for them to be on screen, 10 s at most
  size WxH
  see               says in words what is on screen
  at X,Y            says what is there, from the innermost out, and the line
                    of source that made it";

/// Longer than anything a script waits for takes.
pub const PATIENCE_MS: u64 = 10_000;

/// A frame at 60 a second.
const FRAME_MS: u64 = 16;

/// Places and sizes are in points.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Press(String),
    Click(Point, Modifiers),
    Move(Point),
    Drag(Point, Point),
    Tap(Point),
    TapNamed(String),
    Hold(Point, Option<Point>),
    Swipe {
        from: Point,
        to: Point,
        ms: u64,
    },
    Choose(String),
    Scroll {
        at: Point,
        by: f32,
        times: u32,
        until: Option<String>,
    },
    Key(KeyPress),
    Type(String),
    Wait(u64),
    Until(String),
    Size(Size),
    See,
    At(Point),
}

/// The steps of a script, which has ";" or a new line between them.
pub fn steps(script: &str) -> impl Iterator<Item = &str> {
    let steps = script.split([';', '\n']).map(str::trim);
    steps.filter(|step| !step.is_empty())
}

/// What a step does, and to what.
pub fn parts(step: &str) -> (&str, &str) {
    let (does, rest) = step.split_once(' ').unwrap_or((step, ""));
    (does, rest.trim())
}

impl Step {
    /// None for a word that is no step of these: a program may have its own.
    pub fn read(step: &str) -> Result<Option<Self>, String> {
        let (does, rest) = parts(step);
        Ok(Some(match does {
            "press" => Step::Press(rest.to_owned()),
            "click" => {
                let (at, keys) = parts(rest);
                Step::Click(place(at)?, held(keys)?)
            }
            "move" => Step::Move(place(rest)?),
            "drag" => {
                let (from, to) = parts(rest);
                Step::Drag(place(from)?, place(to)?)
            }
            "tap" => match place(rest) {
                Ok(at) => Step::Tap(at),
                Err(_) => Step::TapNamed(rest.to_owned()),
            },
            "hold" => {
                let (at, to) = parts(rest);
                let to = Some(to).filter(|to| !to.is_empty());
                Step::Hold(place(at)?, to.map(place).transpose()?)
            }
            "swipe" => {
                let (from, rest) = parts(rest);
                let (to, ms) = parts(rest);
                Step::Swipe {
                    from: place(from)?,
                    to: place(to)?,
                    ms: match ms {
                        "" => 200,
                        ms => ms.parse().map_err(|_| "swipe X,Y X,Y MS")?,
                    },
                }
            }
            "choose" => Step::Choose(rest.to_owned()),
            "scroll" => {
                let (at, rest) = parts(rest);
                let (by, rest) = parts(rest);
                let (times, until) = parts(rest);
                Step::Scroll {
                    at: place(at)?,
                    by: by.parse().map_err(|_| "scroll X,Y BY")?,
                    times: match times {
                        "" => 1,
                        times => times.parse().map_err(|_| "TIMES is a number")?,
                    },
                    until: Some(until.to_owned()).filter(|words| !words.is_empty()),
                }
            }
            "key" => Step::Key(key(rest)?),
            "type" => Step::Type(rest.to_owned()),
            "wait" => Step::Wait(rest.parse().map_err(|_| "wait MS")?),
            "until" => Step::Until(rest.to_owned()),
            "size" => Step::Size(extent(rest)?),
            "see" => Step::See,
            "at" => Step::At(place(rest)?),
            _ => return Ok(None),
        }))
    }
}

/// Whoever does the steps: it has a screen, and time goes by there.
pub trait Player {
    type Action: Clone + Debug + 'static;

    /// Reads the screen as it stands.
    fn look<R>(&self, look: impl FnOnce(&mut Ui<Self::Action>) -> R) -> R;
    fn input(&mut self, input: Input);
    /// The time as [`Self::input`] tells it.
    fn now(&self) -> Time;
    /// Writes into the field with the keyboard. Whether there is one.
    fn write(&mut self, words: &str) -> bool;
    fn resize(&mut self, to: Size);
    fn passes(&mut self, ms: u64);

    /// Presses in what the system draws over the window, as a web page is.
    /// Whether that is what is there.
    fn press_over(&mut self, _: Point) -> bool {
        false
    }

    fn until(&mut self, words: &str) -> Result<(), String> {
        for _ in 0..PATIENCE_MS / FRAME_MS {
            if self.shows(words) {
                return Ok(());
            }
            self.passes(FRAME_MS);
        }
        Err(self.did_not_come(words))
    }

    fn does(&mut self, step: Step) -> Result<(), String> {
        match step {
            Step::Press(name) => {
                self.press(self.named(&name)?.centre(), Button::Main, <_>::default())
            }
            Step::Click(at, held) => self.press(at, Button::Main, held),
            Step::Move(at) => self.input(Input::Moved(self.pixels(at))),
            // By way of the middle, as a hand goes: the first move past a few
            // points is what makes it a drag.
            Step::Drag(from, to) => {
                let main = |at| pressed(at, Button::Main, Modifiers::default());
                self.input(Input::Moved(self.pixels(from)));
                self.input(Input::Down(main(self.pixels(from))));
                for part in 1..=12 {
                    let at = from + (to - from) * (part as f32 / 12.0);
                    self.input(Input::Moved(self.pixels(at)));
                    self.passes(FRAME_MS);
                }
                self.input(Input::Up(main(self.pixels(to))));
            }
            Step::Tap(at) => {
                self.touch(Touching::Down, at);
                self.passes(FRAME_MS);
                self.touch(Touching::Up, at);
            }
            Step::TapNamed(name) => {
                let at = self.named(&name)?.centre();
                self.does(Step::Tap(at))?;
            }
            Step::Hold(at, to) => self.hold(at, to),
            Step::Swipe { from, to, ms } => {
                self.touch(Touching::Down, from);
                self.slide(from, to, ms);
                self.touch(Touching::Up, to);
            }
            Step::Choose(name) => {
                let number = self.look(|ui| ui.item_named(&name));
                let number = number.ok_or_else(|| format!("no item is called {name:?}"))?;
                self.input(Input::Chosen(number));
            }
            Step::Scroll {
                at,
                by,
                times,
                until,
            } => {
                for _ in 0..times {
                    self.input(Input::Scroll(Scroll {
                        at: self.pixels(at),
                        by: self.pixels(point(0.0, by)),
                        how: Scrolling::Wheel,
                    }));
                    if times > 1 {
                        self.passes(FRAME_MS);
                    }
                    if until.as_ref().is_some_and(|words| self.shows(words)) {
                        break;
                    }
                }
            }
            Step::Key(press) => self.input(Input::Key(press)),
            Step::Type(words) => {
                for letter in words.chars() {
                    if !self.write(&letter.to_string()) {
                        self.input(Input::Key(KeyPress {
                            key: Key::Char(letter),
                            modifiers: Modifiers::default(),
                            repeat: false,
                        }));
                    }
                    self.passes(5);
                }
            }
            Step::Wait(ms) => self.passes(ms),
            Step::Until(words) => self.until(&words)?,
            Step::Size(to) => self.resize(to),
            Step::See => print!("{}", self.words()),
            Step::At(at) => {
                for seen in self.look(|ui| ui.seen_at(at)) {
                    println!("{seen}");
                }
            }
        }
        Ok(())
    }

    fn touch(&mut self, how: Touching, at: Point) {
        let (at, when) = (self.pixels(at), self.now());
        self.input(Input::Touch(Touch { at, when, how }));
    }

    /// A finger that is down goes somewhere at one speed. It is told of once a
    /// frame: who films lets no less than that pass.
    fn slide(&mut self, from: Point, to: Point, ms: u64) {
        let steps = (ms / FRAME_MS).max(1);
        for step in 1..=steps {
            self.passes(FRAME_MS);
            let at = from + (to - from) * (step as f32 / steps as f32);
            self.touch(Touching::Moved, at);
        }
    }

    fn hold(&mut self, at: Point, to: Option<Point>) {
        /// Longer than any system waits.
        const RESTS_MS: u64 = 600;
        self.touch(Touching::Down, at);
        self.passes(RESTS_MS);
        // The system's own to open, which takes the finger for it.
        if let Some(menu) = self.look(|ui| ui.menu_held(at)) {
            println!("opens a menu:");
            say_menu(&menu.items, 1);
            self.touch(Touching::Taken, at);
            return;
        }
        let to = to.unwrap_or(at);
        if to != at {
            self.slide(at, to, 200);
        }
        self.touch(Touching::Up, to);
    }

    fn press(&mut self, at: Point, button: Button, held: Modifiers) {
        if self.press_over(at) {
            return;
        }
        let press = pressed(self.pixels(at), button, held);
        self.input(Input::Moved(press.at));
        self.input(Input::Down(press));
        self.input(Input::Up(press));
    }

    fn pixels(&self, at: Point) -> Point {
        at * self.look(|ui| ui.how_it_stands().scale)
    }

    fn named(&self, name: &str) -> Result<Rect, String> {
        Ok(self.look(|ui| ui.named(name))?.at)
    }

    fn words(&self) -> String {
        self.look(Ui::in_words)
    }

    fn shows(&self, words: &str) -> bool {
        self.words().contains(words)
    }

    fn did_not_come(&self, words: &str) -> String {
        format!("{words:?} did not come\n{}", self.words())
    }
}

fn pressed(at: Point, button: Button, modifiers: Modifiers) -> Press {
    Press {
        at,
        button,
        clicks: 1,
        modifiers,
    }
}

fn pair(text: &str, between: char) -> Option<(f32, f32)> {
    let (a, b) = text.split_once(between)?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// "400,20"
pub fn place(text: &str) -> Result<Point, String> {
    let (x, y) = pair(text, ',').ok_or("a place is X,Y")?;
    Ok(point(x, y))
}

/// "900x640"
pub fn extent(text: &str) -> Result<Size, String> {
    let (width, height) = pair(text, 'x').ok_or("a size is WxH")?;
    Ok(size(width, height))
}

const NAMED: [(&str, Key); 16] = [
    ("enter", Key::Enter),
    ("tab", Key::Tab),
    ("space", Key::Space),
    ("escape", Key::Escape),
    ("backspace", Key::Backspace),
    ("delete", Key::Delete),
    ("insert", Key::Insert),
    ("left", Key::Left),
    ("right", Key::Right),
    ("up", Key::Up),
    ("down", Key::Down),
    ("home", Key::Home),
    ("end", Key::End),
    ("pageup", Key::PageUp),
    ("pagedown", Key::PageDown),
    ("menu", Key::Menu),
];

/// "shift", or "cmd+shift", or nothing.
fn held(text: &str) -> Result<Modifiers, String> {
    let mut held = Modifiers::default();
    for name in text.split('+').filter(|name| !name.is_empty()) {
        match name.to_lowercase().as_str() {
            "ctrl" => held.control = true,
            "alt" => held.alt = true,
            "shift" => held.shift = true,
            "cmd" => held.command = true,
            _ => return Err(format!("no key to hold is called {name:?}")),
        }
    }
    Ok(held)
}

/// "enter", or "cmd+n", or "cmd++".
pub fn key(text: &str) -> Result<KeyPress, String> {
    let (with, name) = match text.strip_suffix('+') {
        Some(with) => (with, "+"),
        None => text.rsplit_once('+').unwrap_or(("", text)),
    };
    let name = name.to_lowercase();
    let mut letters = name.chars();
    let key = match (letters.next(), letters.as_str()) {
        (Some(letter), "") => Some(Key::Char(letter)),
        (Some('f'), number) if number.parse::<u8>().is_ok() => number.parse().ok().map(Key::F),
        _ => {
            let named = NAMED.iter().find(|(it, _)| *it == name);
            named.map(|(_, key)| *key)
        }
    };
    Ok(KeyPress {
        key: key.ok_or_else(|| format!("no key is called {name:?}"))?,
        modifiers: held(with)?,
        repeat: false,
    })
}

/// What a menu has, an item to a line.
pub fn say_menu(menu: &[MenuItem], within: usize) {
    let room = "  ".repeat(within);
    for item in menu {
        match item {
            MenuItem::Line => println!("{room}-"),
            MenuItem::Title(said) => println!("{room}{said}:"),
            MenuItem::Under { name, items } => {
                println!("{room}{name}");
                say_menu(items, within + 1);
            }
            MenuItem::Item {
                name,
                off,
                ticked,
                shortcut,
                more,
                warns,
                ..
            } => {
                let warns = if *warns { " (red)" } else { "" };
                let more = more.as_ref().map(|more| format!(": {more}"));
                let more = more.unwrap_or_default();
                let ticked = if *ticked { " (ticked)" } else { "" };
                let off = off.as_ref().map(|why| format!(" off: {why}"));
                let keys = shortcut.map(|it| format!(" ({})", keys(it.modifiers, it.key)));
                let (off, keys) = (off.unwrap_or_default(), keys.unwrap_or_default());
                println!("{room}{name}{more}{ticked}{warns}{keys}{off}");
            }
        }
    }
}

/// The same, as a script writes them.
pub fn keys(modifiers: Modifiers, key: Key) -> String {
    let held = [
        (modifiers.control, "ctrl+"),
        (modifiers.alt, "alt+"),
        (modifiers.shift, "shift+"),
        (modifiers.command, "cmd+"),
    ];
    let mut said: String = held.iter().filter(|it| it.0).map(|it| it.1).collect();
    match key {
        Key::Char(letter) => said.push(letter),
        Key::F(number) => said += &format!("f{number}"),
        key => {
            let named = NAMED.iter().find(|(_, it)| *it == key);
            said += named.expect("every other key has a name").0;
        }
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_is_read_as_it_is_said() {
        let named = NAMED.map(|(_, key)| key);
        let others = [Key::Char('n'), Key::Char('+'), Key::Char('f'), Key::F(5)];
        for of in named.into_iter().chain(others) {
            let all = Modifiers {
                control: true,
                alt: true,
                shift: true,
                command: true,
            };
            for held in [Modifiers::default(), all] {
                let read = key(&keys(held, of)).unwrap();
                assert_eq!((read.modifiers, read.key), (held, of));
            }
        }
    }
}

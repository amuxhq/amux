//! A script played frame by frame.

use std::collections::HashMap;
use std::path::Path;

use gui::el::Id;
use gui::geom::{Rect, point};
use gui::window::{Content, Input, Key, KeyPress, Modifiers, Scroll, Scrolling, Time};

use crate::{Shown, place, size};

const FRAME: Time = Time::from_micros(16_667);
const DRAG_FRAMES: usize = 8;

pub fn play(shown: &mut Shown<'_>, script: &str, to: &Path) -> Result<(), String> {
    // An earlier play may have had more frames.
    if to.exists() {
        std::fs::remove_dir_all(to).map_err(|error| error.to_string())?;
    }
    std::fs::create_dir_all(to).map_err(|error| error.to_string())?;
    let mut playing = Playing {
        shown,
        to,
        frames: 0,
        places: HashMap::new(),
        moved_by_itself: None,
    };
    // What is there before anybody does anything.
    playing.frame(true)?;
    for step in script.split(';').map(str::trim).filter(|it| !it.is_empty()) {
        playing.step(step)?;
    }
    println!("{} frames in {}", playing.frames, to.display());
    match playing.moved_by_itself {
        Some(said) => println!("moved by itself: {said}"),
        None => println!("nothing moved by itself"),
    }
    Ok(())
}

struct Playing<'a, 'b> {
    shown: &'a mut Shown<'b>,
    to: &'a Path,
    frames: usize,
    places: HashMap<Id, Rect>,
    /// The first time something moved with no input since the frame before
    /// and nothing on its way.
    moved_by_itself: Option<String>,
}

impl Playing<'_, '_> {
    fn step(&mut self, step: &str) -> Result<(), String> {
        let (does, rest) = step.split_once(' ').unwrap_or((step, ""));
        let first = self.frames + 1;
        let mut wait = Time::ZERO;
        match does {
            "move" => self.shown.move_to(place(rest)?),
            "press" => self.shown.press(rest)?,
            "size" => self.shown.resize(size(rest)?),
            "scroll" => {
                let (at, by) = rest.rsplit_once(' ').ok_or("scroll X,Y BY")?;
                let by: f32 = by.parse().map_err(|_| "how far to scroll is a number")?;
                let scale = self.shown.around.scale;
                self.shown.input(Input::Scroll(Scroll {
                    at: place(at)? * scale,
                    by: point(0.0, by * scale),
                    how: Scrolling::Wheel,
                }));
            }
            "key" => self.shown.input(Input::Key(key(rest)?)),
            "drag" => {
                let (from, to) = rest.split_once(' ').ok_or("drag X,Y X,Y")?;
                let (from, to) = (place(from)?, place(to)?);
                self.shown.move_to(from);
                self.shown.button(from, Input::Down);
                for step in 1..=DRAG_FRAMES {
                    let along = step as f32 / DRAG_FRAMES as f32;
                    self.shown.move_to(from + (to - from) * along);
                    self.frame(true)?;
                }
                self.shown.button(to, Input::Up);
            }
            "type" => {
                let field = self.shown.turns.typing();
                let field = field.ok_or("no field has the keyboard")?;
                field.replace(None, rest);
                // The field is heard as soon as the window looks.
                self.shown.turns.wants();
            }
            "wait" => {
                let ms = rest.parse().map_err(|_| "wait takes milliseconds")?;
                wait = Time::from_millis(ms);
            }
            _ => return Err(format!("nothing to play is called {does:?}")),
        }
        // A wait starts from where the last step came to rest.
        let mut by_person = does != "wait";
        let until = self.shown.now + wait;
        loop {
            self.frame(by_person)?;
            by_person = self.shown.turns.look(|_, ui| ui.moving());
            if !by_person && self.shown.now >= until {
                break;
            }
        }
        println!("{step}: frames {first} to {}", self.frames);
        Ok(())
    }

    /// Lets a frame's time pass and draws it.
    fn frame(&mut self, by_person: bool) -> Result<(), String> {
        self.frames += 1;
        self.shown.now += FRAME;
        self.shown.turns.raise(
            |desk| {
                desk.w.advance(FRAME.as_millis() as i64);
                Vec::new()
            },
            self.shown.now,
        );
        self.shown
            .draw(&self.to.join(format!("{:04}.png", self.frames)))?;
        let seen = self.shown.turns.look(|_, ui| ui.all_seen());
        let mut places = HashMap::new();
        for one in seen {
            let was = self.places.get(&one.id).copied();
            if let Some(was) = was.filter(|was| *was != one.at)
                && !by_person
                && self.moved_by_itself.is_none()
            {
                self.moved_by_itself = Some(format!(
                    "frame {}: {} {:?} from {was:?} to {:?}, made at {}",
                    self.frames, one.kind, one.name, one.at, one.from
                ));
            }
            places.insert(one.id, one.at);
        }
        self.places = places;
        Ok(())
    }
}

fn key(name: &str) -> Result<KeyPress, String> {
    let mut modifiers = Modifiers::default();
    let mut rest = name;
    while let Some((held, after)) = rest.split_once('+').filter(|(_, after)| !after.is_empty()) {
        match held {
            "shift" => modifiers.shift = true,
            "control" => modifiers.control = true,
            "option" => modifiers.alt = true,
            "command" => modifiers.command = true,
            _ => return Err(format!("no key to hold is called {held:?}")),
        }
        rest = after;
    }
    let key = match rest {
        "tab" => Key::Tab,
        "return" => Key::Enter,
        "escape" => Key::Escape,
        "space" => Key::Space,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        _ => {
            let mut letters = rest.chars();
            match (letters.next(), letters.next()) {
                (Some(letter), None) => Key::Char(letter),
                _ => return Err(format!("no key is called {rest:?}")),
            }
        }
    };
    Ok(KeyPress {
        key,
        modifiers,
        repeat: false,
    })
}

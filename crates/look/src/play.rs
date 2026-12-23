//! A story's screen with somebody at it, and what is filmed of it.

use std::collections::HashMap;
use std::path::Path;

use app_core::kit::{HostNews, KeysTarget};
use desk_ui::Do;
use gui::cpu::{Canvas, Cpu};
use gui::el::Id;
use gui::film::Film;
use gui::geom::{Rect, Size};
use gui::steps::{self, Player, Step};
use gui::turns::Turns;
use gui::ui::Ui;
use gui::window::{Around, Content, Input, Time};

use crate::{Desk, signs, write_png};

const FRAME: Time = Time::from_micros(16_667);

pub struct Shown<'a> {
    turns: Turns<Desk<'a>>,
    around: Around,
    now: Time,
    /// What had the keyboard when the core was last told, and the asking
    /// that gave it.
    keys: Option<(Option<KeysTarget>, Option<u64>)>,
    filming: Option<Filming>,
}

struct Filming {
    film: Film,
    /// Somebody did something since the last frame, or what they did is
    /// still under way.
    by_person: bool,
    places: HashMap<Id, Rect>,
    moved_by_itself: Option<String>,
}

impl<'a> Shown<'a> {
    pub fn new(turns: Turns<Desk<'a>>, around: Around) -> Self {
        turns.look(|_, ui| signs::from_system(ui));
        Self {
            turns,
            around,
            now: Time::ZERO,
            keys: None,
            filming: None,
        }
    }

    pub fn picture(&self) -> Canvas {
        Cpu::default().draw(&self.turns.frame(self.now))
    }

    /// Lets time pass, on screen and in the world behind it. That one counts
    /// whole milliseconds, so what a frame's comes to is told from the time
    /// so far, or each would lose its part of one.
    fn pass(&mut self, time: Time) {
        let ms = |time: Time| (time.as_secs_f64() * 1000.0).round() as i64;
        let was = ms(self.now);
        self.now += time;
        let by = ms(self.now) - was;
        let advance = move |desk: &mut Desk<'_>| {
            desk.w.advance(by);
            Vec::new()
        };
        self.turns.raise(advance, self.now);
    }

    /// Tells the core where the keyboard went, as the app does.
    fn tell_keys(&mut self) {
        let keys = match self.turns.look(|_, ui| ui.keyboard_at()) {
            Some(Some(Do::KeysAt(at, asked))) => (Some(at), asked),
            Some(_) => (Some(KeysTarget::Other), None),
            None => (None, None),
        };
        if self.keys.replace(keys.clone()) != Some(keys.clone()) {
            let (at, asked) = keys;
            let tell = move |desk: &mut Desk<'_>| {
                desk.app.host(HostNews::Keys { at, asked });
                desk.w.settle();
                Vec::new()
            };
            self.turns.raise(tell, self.now);
        }
    }

    /// Does a script's steps, letting the screen come to rest after each, and
    /// writes every frame to a folder.
    pub fn play(&mut self, script: &str, to: &Path) -> Result<(), String> {
        self.filming = Some(Filming {
            film: Film::new(self.now),
            by_person: true,
            places: HashMap::new(),
            moved_by_itself: None,
        });
        // What is there before anybody does anything.
        self.frame();
        let done = steps::steps(script).try_for_each(|step| self.play_step(step));
        // What was filmed so far is what shows why one could not be done.
        self.cut(to)?;
        done
    }

    fn play_step(&mut self, step: &str) -> Result<(), String> {
        println!("> {step}");
        if let Some(filming) = &mut self.filming {
            filming.film.step(step);
        }
        let read = Step::read(step)?;
        self.does(read.ok_or_else(|| format!("no step is called {step:?}\n{}", steps::USAGE))?)?;
        self.frame();
        while self.turns.look(|_, ui| ui.moving()) {
            self.frame();
        }
        Ok(())
    }

    /// Lets a frame's time pass, and films it.
    fn frame(&mut self) {
        self.pass(FRAME);
        let frame = self.turns.frame(self.now);
        let Some(filming) = &mut self.filming else {
            return;
        };
        filming
            .film
            .take(self.now, &frame, || self.turns.look(|_, ui| ui.in_words()));
        let mut places = HashMap::new();
        for one in self.turns.look(|_, ui| ui.all_seen()) {
            let was = filming.places.get(&one.id);
            if let Some(was) = was.filter(|was| **was != one.at)
                && !filming.by_person
                && filming.moved_by_itself.is_none()
            {
                let ms = self.now.as_millis();
                filming.moved_by_itself = Some(format!("at {ms} ms, from {was:?}: {one}"));
            }
            places.insert(one.id, one.at);
        }
        filming.places = places;
        filming.by_person = self.turns.look(|_, ui| ui.moving());
    }

    fn cut(&mut self, to: &Path) -> Result<(), String> {
        let Some(filming) = self.filming.take() else {
            return Ok(());
        };
        // An earlier play may have had more frames.
        if to.exists() {
            std::fs::remove_dir_all(to).map_err(|error| error.to_string())?;
        }
        std::fs::create_dir_all(to).map_err(|error| error.to_string())?;
        let keep =
            |name: &str, canvas: &Canvas| write_png(&to.join(name).with_extension("png"), canvas);
        let cut = filming.film.cut(&keep)?;
        std::fs::write(to.join("frames.txt"), cut.log).map_err(|error| error.to_string())?;
        println!("{}: {}", to.display(), cut.said);
        match filming.moved_by_itself {
            Some(said) => println!("moved by itself: {said}"),
            None => println!("nothing moved by itself"),
        }
        Ok(())
    }

    fn done(&mut self) {
        if let Some(filming) = &mut self.filming {
            filming.by_person = true;
        }
    }
}

impl Player for Shown<'_> {
    type Action = Do;

    fn look<R>(&self, look: impl FnOnce(&mut Ui<Do>) -> R) -> R {
        self.turns.look(|_, ui| look(ui))
    }

    fn input(&mut self, input: Input) {
        self.turns.input(input, self.now);
        self.tell_keys();
        self.done();
    }

    fn write(&mut self, words: &str) -> bool {
        let field = self.turns.typing();
        if let Some(field) = &field {
            field.replace(None, words);
            // The field is heard as soon as the window looks.
            self.turns.wants();
            self.done();
        }
        field.is_some()
    }

    fn resize(&mut self, to: Size) {
        self.around.width = (to.width * self.around.scale).round() as u32;
        self.around.height = (to.height * self.around.scale).round() as u32;
        self.turns.around(self.around, self.now);
        self.done();
    }

    /// Every frame of it while it is filmed, and else at once.
    fn passes(&mut self, ms: u64) {
        let time = Time::from_millis(ms);
        match self.filming {
            Some(_) => {
                let until = self.now + time;
                self.frame();
                while self.now + FRAME / 2 < until {
                    self.frame();
                }
            }
            None => self.pass(time),
        }
    }
}

//! A story's screen with somebody at it, and what is filmed of it.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Debug;
use std::path::Path;
use std::rc::Rc;

use gui::cpu::{Canvas, Cpu};
use gui::el::Id;
use gui::film::Film;
use gui::geom::{Rect, Size};
use gui::paint::Frame;
use gui::steps::{self, Player, Step};
use gui::turns::{App, Turns};
use gui::ui::Ui;
use gui::window::{Around, Ask, Content, Input, Keyboard, Time, Window};

use crate::{signs, write_png};

const FRAME: Time = Time::from_micros(16_667);

/// The system has a menu to show, which here is said.
struct Says;

impl Window for Says {
    fn ask(&self, ask: Ask) {
        if let Ask::Menu { items, .. } = ask {
            println!("opens a menu:");
            steps::say_menu(&items, 1);
        }
    }
}

pub fn usage() -> String {
    let own = "  text SIZE         a phone's person reads this large from now on, as --text has it";
    format!("{}\n{own}", steps::USAGE)
}

/// An app of ours with its story's world behind it.
pub trait Shows: App<Action: Debug> + Sized {
    /// Time goes on in that world too.
    fn passes(&mut self, ms: i64);

    /// Its person reads at another size from now on.
    fn reads_at(&mut self, _: f32) {}

    /// Its screen as somebody sees it now, what the system draws over it and
    /// all.
    fn frame(turns: &Turns<Self>, now: Time) -> Rc<Frame> {
        turns.frame(now)
    }

    /// Writes into the field the system draws that has the keyboard, by its
    /// number, or into the one a person would press first.
    fn writes(&mut self, _: Option<u64>, _: &str) -> bool {
        false
    }
}

pub struct Shown<A: Shows> {
    turns: Turns<A>,
    /// Kept for `turns`, which only looks it up.
    _window: Rc<dyn Window>,
    around: Around,
    now: Time,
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

impl<A: Shows> Shown<A> {
    pub fn new(turns: Turns<A>, around: Around) -> Self {
        turns.look(|_, ui| signs::from_system(ui));
        let window: Rc<dyn Window> = Rc::new(Says);
        turns.in_window(&window);
        Self {
            turns,
            _window: window,
            around,
            now: Time::ZERO,
            filming: None,
        }
    }

    pub fn picture(&self) -> Canvas {
        Cpu::default().draw(&A::frame(&self.turns, self.now))
    }

    /// Lets time pass, on screen and in the world behind it. That one counts
    /// whole milliseconds, so what a frame's comes to is told from the time
    /// so far, or each would lose its part of one.
    fn pass(&mut self, time: Time) {
        let ms = |time: Time| (time.as_secs_f64() * 1000.0).round() as i64;
        let was = ms(self.now);
        self.now += time;
        let by = ms(self.now) - was;
        let advance = move |app: &mut A| {
            app.passes(by);
            Vec::new()
        };
        self.turns.raise(advance, self.now);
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
        match (steps::parts(step), Step::read(step)?) {
            (("text", size), _) => self.reads_at(size.parse().map_err(|_| "text SIZE")?),
            (_, Some(step)) => self.does(step)?,
            _ => return Err(format!("no step is called {step:?}\n{}", usage())),
        }
        self.frame();
        while self.turns.look(|_, ui| ui.moving()) {
            self.frame();
        }
        Ok(())
    }

    fn reads_at(&mut self, text: f32) {
        self.around.phone.text = text;
        let reads = move |app: &mut A| {
            app.reads_at(text);
            Vec::new()
        };
        self.turns.raise(reads, self.now);
        self.turns.around(self.around, self.now);
        self.done();
    }

    /// Lets a frame's time pass, and films it.
    fn frame(&mut self) {
        self.pass(FRAME);
        let frame = A::frame(&self.turns, self.now);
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

impl<A: Shows> Player for Shown<A> {
    type Action = A::Action;

    fn look<R>(&self, look: impl FnOnce(&mut Ui<A::Action>) -> R) -> R {
        self.turns.look(|_, ui| look(ui))
    }

    fn input(&mut self, input: Input) {
        self.turns.input(input, self.now);
        self.done();
    }

    fn now(&self) -> Time {
        self.now
    }

    fn write(&mut self, words: &str) -> bool {
        let field = self.turns.typing();
        if let Some(field) = &field {
            field.replace(None, words);
            // The field is heard as soon as the window looks.
            self.turns.wants();
            self.done();
            return true;
        }
        let wrote = Rc::new(Cell::new(false));
        let (said, words) = (wrote.clone(), words.to_owned());
        let field = match self.turns.wants().keyboard {
            Keyboard::Page(field) => Some(field),
            _ => None,
        };
        let write = move |app: &mut A| {
            said.set(app.writes(field, &words));
            Vec::new()
        };
        self.turns.raise(write, self.now);
        self.done();
        wrote.get()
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

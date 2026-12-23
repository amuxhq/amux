//! The app with its windows where nobody sees them, for agents and tools.
//!
//! It is the same app on a real amux. It takes steps from a script, or a line
//! at a time as they come, says what is on screen in words, and takes
//! pictures. It reaches nothing of the person's at the device: no page, file
//! or notice of its is opened for them, its clipboard is its own, and its
//! dialogs are answered by the script.

use std::io::{BufRead as _, Write as _};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use app_desk::Window as Which;
use gui::geom::{Point, Rect, point};
use gui::window::{
    Ask, Button, Clip, Content as _, FilesDrag, Input, Key, KeyPress, MenuItem, Modifiers, Press,
    Scroll, ScrollBars, Scrolling, Under,
};

use crate::desk::{Desk, Start};
use crate::film::Film;
use crate::outside::Unseen;
use crate::pane::{Pane, Pretend};
use crate::system;

const USAGE: &str = "\
desk-unseen [--out DIR] [--dark] [--size WxH] STEPS

STEPS are done one after another, with \";\" or a new line between them; with
\"-\" they are read a line at a time as they come. Places and sizes are in
points.
  press NAME        presses the control of this name; second NAME or X,Y, for its menu
  choose NAME       chooses from the menu that opened, else the menu bar
  click X,Y         move X,Y          scroll X,Y BY
  drag X,Y X,Y      presses at the first and lets go at the second
  key KEYS          as in enter, cmd+n, shift+tab
  type WORDS        a letter at a time, into the field with the keyboard, or
                    as keys where no field has it
  wait MS           until WORDS, for them to be on screen, 10 s at most
  see               says in words what is on screen
  at X,Y            says what is there, and the line of source that made it
  picture [NAME]    size WxH          wear dark, or light
  film NAME         from here, keeps every frame the window is given
  cut               writes them, numbered, to a folder NAME, with frames.txt:
                    what each changed; says which flashed
  bars always, or overlay             motion less, or full
  net JSON          asks this of the net, as docs/TESTNET.md writes it
  settings, main    the steps after this are for that window, now in front
  away              they turn to another app
  answer PATH...    what the next dialog is told
  newer VERSION     a newer app is put in place of this one
  drop X,Y PATH...  lets go of files there
  clip PATH...      puts files in its clipboard, or \"picture PATH\", or words,
                    where \"\\n\" starts a line
  copied, menus     says what was last copied, and what the menus hold";

/// How long something is waited for.
const PATIENCE: Duration = Duration::from_secs(10);

pub fn main() -> ! {
    match play() {
        Ok(()) => std::process::exit(0),
        Err(why) => {
            println!("stopped: {why}");
            std::process::exit(1)
        }
    }
}

struct Player {
    desk: Rc<Desk>,
    unseen: Rc<Unseen>,
    which: Which,
    out: PathBuf,
    pictures: u32,
    filming: String,
}

fn play() -> Result<(), String> {
    let (mut out, mut dark, mut big, mut steps) = (None, false, None, Vec::new());
    let mut given = std::env::args().skip(1);
    while let Some(arg) = given.next() {
        match arg.as_str() {
            "--out" => out = given.next(),
            "--dark" => dark = true,
            "--size" => big = given.next(),
            _ => steps.push(arg),
        }
    }
    if steps.is_empty() {
        return Err(format!("no steps\n{USAGE}"));
    }
    let config = crate::given("AMUX_CONFIG").map(PathBuf::from);
    let config = config.ok_or("AMUX_CONFIG names no amux to run on")?;
    let out = PathBuf::from(out.unwrap_or_else(|| "target/desk".to_owned()));
    std::fs::create_dir_all(&out).map_err(|error| error.to_string())?;
    let unseen = Rc::new(Unseen::default());
    let desk = Rc::new(Desk::new(Start {
        kept: crate::kept_in(Some(&config)),
        config: Some(config),
        for_ask: false,
        unseen: Some(unseen.clone()),
    }));
    system::unseen::start(desk.clone());
    system::wear(dark);
    let mut player = Player {
        desk,
        unseen,
        which: Which::Main,
        out,
        pictures: 0,
        filming: String::new(),
    };
    player.until("reaching amux", |it| it.desk.running.get().is_some())?;
    if let Some(big) = big {
        player.step(&format!("size {big}"))?;
    }
    if steps == ["-"] {
        return player.as_they_come();
    }
    for step in steps.join(";").split([';', '\n']) {
        let step = step.trim();
        if !step.is_empty() {
            println!("> {step}");
            if let Err(why) = player.step(step) {
                // What was filmed so far is what shows why.
                let _ = player.step("cut");
                return Err(why);
            }
        }
    }
    Ok(())
}

impl Player {
    /// A step that fails is said, and the next one waited for: whoever drives
    /// it looks at what came of each.
    fn as_they_come(&mut self) -> Result<(), String> {
        let (tell, lines) = channel();
        std::thread::spawn(move || {
            let mut lines = std::io::stdin().lock().lines().map_while(Result::ok);
            lines.try_for_each(|line| tell.send(line))
        });
        loop {
            match lines.try_recv() {
                Ok(line) if line.trim().is_empty() => {}
                Ok(line) => match self.step(line.trim()) {
                    Ok(()) => println!("done"),
                    Err(why) => println!("failed: {why}"),
                },
                Err(std::sync::mpsc::TryRecvError::Empty) => turn(20),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return Ok(()),
            }
        }
    }

    fn step(&mut self, step: &str) -> Result<(), String> {
        let (does, rest) = step.split_once(' ').unwrap_or((step, ""));
        let rest = rest.trim();
        if let Some(film) = &*self.pane().film.borrow() {
            film.step(step);
        }
        match does {
            "press" => self.press(self.named(rest)?.centre(), Button::Main),
            "second" => {
                let at = place(rest).or_else(|_| Ok::<_, String>(self.named(rest)?.centre()));
                self.press(at?, Button::Second);
            }
            "click" => self.press(place(rest)?, Button::Main),
            "move" => self.input(Input::Moved(self.pixels(place(rest)?))),
            "choose" => self.choose(rest)?,
            "drag" => {
                let (from, to) = rest.split_once(' ').ok_or("drag X,Y X,Y")?;
                self.drag(place(from)?, place(to)?);
            }
            "scroll" => {
                let (at, by) = rest.split_once(' ').ok_or("scroll X,Y BY")?;
                let by: f32 = by.trim().parse().map_err(|_| "BY is a number")?;
                self.input(Input::Scroll(Scroll {
                    at: self.pixels(place(at)?),
                    by: self.pixels(point(0.0, by)),
                    how: Scrolling::Wheel,
                }));
            }
            "key" => self.input(Input::Key(key(rest)?)),
            "type" => {
                for letter in rest.chars() {
                    match self.pane().typing() {
                        Some(field) => field.replace(None, &letter.to_string()),
                        None => self.input(Input::Key(KeyPress {
                            key: Key::Char(letter),
                            modifiers: Modifiers::default(),
                            repeat: false,
                        })),
                    }
                    system::wake();
                    turn(5);
                }
            }
            "wait" => turn(rest.parse().map_err(|_| "wait MS")?),
            "until" => {
                let done = self.until(rest, |it| it.words().contains(rest));
                done.map_err(|why| format!("{why}\n{}", self.words()))?;
            }
            "see" => print!("{}", self.words()),
            "at" => self.at(place(rest)?),
            "picture" => self.picture(rest)?,
            "size" => {
                let (width, height) = pair(rest, 'x').ok_or("size WxH")?;
                self.window().resize(width.into(), height.into());
            }
            "film" => {
                let (desk, which) = (self.desk.clone(), self.which);
                let look = move || shown(&desk, which).0.look(|_, ui| ui.in_words());
                self.filming = rest.to_owned();
                let film = Film::new(Box::new(look));
                self.pane().film.replace(Some(film));
            }
            "cut" => {
                let film = self.pane().film.take().ok_or("nothing is being filmed")?;
                println!("{}", film.cut(&self.out.join(&self.filming))?);
            }
            "bars" => self.pane().pretend(Pretend {
                scroll_bars: Some(match rest {
                    "always" => ScrollBars::Always,
                    _ => ScrollBars::Overlay,
                }),
                ..self.pane().pretend.get()
            }),
            "motion" => self.pane().pretend(Pretend {
                reduced_motion: Some(rest == "less"),
                ..self.pane().pretend.get()
            }),
            "net" => println!("{}", ask_net(rest)?),
            "wear" => system::wear(rest == "dark"),
            "main" => self.turn_to(Which::Main),
            "settings" => self.turn_to(Which::Settings),
            "away" => {
                self.unseen.front.set(None);
                system::wake();
            }
            "answer" => {
                let paths = rest.split_whitespace().map(PathBuf::from).collect();
                self.unseen.answers.borrow_mut().push_back(paths);
            }
            "newer" => self.desk.newer(rest.to_owned()),
            "drop" => {
                let (at, files) = rest.split_once(' ').ok_or("drop X,Y PATH...")?;
                let files = files.split_whitespace().map(PathBuf::from).collect();
                let at = self.pixels(place(at)?);
                self.input(Input::Files(FilesDrag::Over(at)));
                self.input(Input::Files(FilesDrag::Dropped { at, files }));
            }
            "clip" => {
                let clip = match rest.split_once(' ') {
                    Some(("picture", path)) => Clip {
                        picture: Some(std::fs::read(path).map_err(|error| error.to_string())?),
                        ..Clip::default()
                    },
                    _ if rest.starts_with('/') => Clip {
                        files: rest.split_whitespace().map(PathBuf::from).collect(),
                        ..Clip::default()
                    },
                    _ => Clip {
                        text: Some(rest.replace("\\n", "\n")),
                        ..Clip::default()
                    },
                };
                self.unseen.clip.replace(clip);
            }
            "copied" => println!("{:?}", self.unseen.clip.borrow().text),
            "menus" => say(&self.pane().wants().menus, 0),
            _ => return Err(format!("no step is called {does:?}\n{USAGE}")),
        }
        // What it raised, and what that raised.
        turn(30);
        Ok(())
    }

    fn turn_to(&mut self, which: Which) {
        self.which = which;
        self.unseen.front.set(Some(which));
        system::wake();
    }

    fn pane(&self) -> &Rc<Pane> {
        match self.which {
            Which::Main => &self.desk.main,
            Which::Settings => &self.desk.settings,
        }
    }

    fn window(&self) -> &system::Window {
        match self.which {
            Which::Main => &self.desk.windows()[0],
            Which::Settings => &self.desk.windows()[1],
        }
    }

    fn input(&self, input: Input) {
        self.pane().input(input, system::now());
        system::wake();
    }

    fn pixels(&self, at: Point) -> Point {
        at * self.pane().scale()
    }

    fn shown(&self) -> &crate::desk::Shown {
        shown(&self.desk, self.which)
    }

    fn words(&self) -> String {
        self.shown().0.look(|_, ui| ui.in_words())
    }

    fn named(&self, name: &str) -> Result<Rect, String> {
        let found = self.shown().0.look(|_, ui| ui.named(name))?;
        Ok(found.at)
    }

    fn at(&self, at: Point) {
        for seen in self.shown().0.look(|_, ui| ui.seen_at(at)) {
            let Rect {
                x,
                y,
                width,
                height,
            } = seen.at;
            let (kind, name) = (seen.kind, seen.name);
            let from = seen.from;
            println!(
                "{kind} {name:?} [{x},{y} {width}x{height}] {from} {:?}",
                seen.offer
            );
        }
    }

    fn press(&self, at: Point, button: Button) {
        let press = Press {
            at: self.pixels(at),
            button,
            clicks: 1,
            modifiers: Modifiers::default(),
        };
        if let Under::Page(_) = self.pane().under(press.at) {
            return self.window().press_page(at.x.into(), at.y.into());
        }
        self.input(Input::Moved(press.at));
        self.input(Input::Down(press));
        self.input(Input::Up(press));
    }

    /// By way of the middle, as a hand goes: the first move past a few points
    /// is what makes it a drag.
    fn drag(&self, from: Point, to: Point) {
        let press = |at| Press {
            at: self.pixels(at),
            button: Button::Main,
            clicks: 1,
            modifiers: Modifiers::default(),
        };
        self.input(Input::Moved(self.pixels(from)));
        self.input(Input::Down(press(from)));
        for part in 1..=12 {
            let at = from + (to - from) * (part as f32 / 12.0);
            self.input(Input::Moved(self.pixels(at)));
            turn(20);
        }
        self.input(Input::Up(press(to)));
    }

    fn choose(&self, name: &str) -> Result<(), String> {
        let menu = self.unseen.menu.take();
        if menu.is_empty() {
            let bar = self.pane().wants().menus;
            let number = number_of(&bar, name).ok_or("the menu bar has it off, or not at all")?;
            self.input(Input::Chosen(number));
            return Ok(());
        }
        let number = number_of(&menu, name).ok_or("no open menu has it ready")?;
        self.input(Input::Chosen(number));
        self.input(Input::MenuClosed);
        Ok(())
    }

    fn picture(&mut self, name: &str) -> Result<(), String> {
        // Whatever is on its way in the picture gets there first.
        turn(120);
        self.pictures += 1;
        let name = if name.is_empty() { "picture" } else { name };
        let file = self.out.join(format!("{:02}-{name}.png", self.pictures));
        let taken = self
            .window()
            .photograph()
            .ok_or("the system took no picture")?;
        std::fs::write(&file, taken.png()).map_err(|error| error.to_string())?;
        println!("{}", file.display());
        Ok(())
    }

    fn until(&self, what: &str, done: impl Fn(&Self) -> bool) -> Result<(), String> {
        let began = Instant::now();
        while !done(self) {
            if began.elapsed() > PATIENCE {
                return Err(format!("{what:?} did not come"));
            }
            turn(20);
        }
        Ok(())
    }
}

fn shown(desk: &Desk, which: Which) -> &crate::desk::Shown {
    let running = desk.running.get().expect("it was waited for");
    match which {
        Which::Main => &running.main,
        Which::Settings => &running.settings,
    }
}

/// Its answer is waited for on a thread of its own: the window goes on.
fn ask_net(request: &str) -> Result<String, String> {
    let door = std::env::var("AMUX_NET_CONTROL").map_err(|_| "it runs on no made net")?;
    let request = format!("{request}\n");
    let asking = std::thread::spawn(move || -> std::io::Result<String> {
        let mut door = std::net::TcpStream::connect(door)?;
        door.write_all(request.as_bytes())?;
        let mut answer = String::new();
        std::io::BufReader::new(door).read_line(&mut answer)?;
        Ok(answer.trim().to_owned())
    });
    while !asking.is_finished() {
        turn(10);
    }
    let answer = asking.join().map_err(|_| "asking failed")?;
    let answer = answer.map_err(|error| error.to_string())?;
    match answer.starts_with("{\"ok\"") {
        true => Ok(answer),
        false => Err(format!("the net refused: {answer}")),
    }
}

fn turn(ms: u64) {
    system::unseen::turn(Duration::from_millis(ms));
}

fn pair(text: &str, between: char) -> Option<(f32, f32)> {
    let (a, b) = text.split_once(between)?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

fn place(text: &str) -> Result<Point, String> {
    let (x, y) = pair(text, ',').ok_or("a place is X,Y")?;
    Ok(point(x, y))
}

fn key(text: &str) -> Result<KeyPress, String> {
    let mut modifiers = Modifiers::default();
    let mut key = None;
    for part in text.split('+') {
        let named = match part.to_lowercase().as_str() {
            "shift" => {
                modifiers.shift = true;
                continue;
            }
            "ctrl" | "control" => {
                modifiers.control = true;
                continue;
            }
            "alt" | "option" => {
                modifiers.alt = true;
                continue;
            }
            "cmd" | "command" => {
                modifiers.command = true;
                continue;
            }
            "enter" => Key::Enter,
            "tab" => Key::Tab,
            "space" => Key::Space,
            "escape" => Key::Escape,
            "backspace" => Key::Backspace,
            "delete" => Key::Delete,
            "insert" => Key::Insert,
            "left" => Key::Left,
            "right" => Key::Right,
            "up" => Key::Up,
            "down" => Key::Down,
            "home" => Key::Home,
            "end" => Key::End,
            "pageup" => Key::PageUp,
            "pagedown" => Key::PageDown,
            other => {
                let mut letters = other.chars();
                match (letters.next(), letters.next()) {
                    (Some(letter), None) => Key::Char(letter),
                    _ => return Err(format!("no key is called {part:?}")),
                }
            }
        };
        key = Some(named);
    }
    Ok(KeyPress {
        key: key.ok_or("no key is named")?,
        modifiers,
        repeat: false,
    })
}

/// As a script writes them.
fn keys(modifiers: Modifiers, key: Key) -> String {
    let held = [
        (modifiers.control, "ctrl+"),
        (modifiers.alt, "alt+"),
        (modifiers.shift, "shift+"),
        (modifiers.command, "cmd+"),
    ];
    let mut said: String = held.iter().filter(|it| it.0).map(|it| it.1).collect();
    match key {
        Key::Char(letter) => said.push(letter),
        other => said += &format!("{other:?}").to_lowercase(),
    }
    said
}

fn number_of(menu: &[MenuItem], wanted: &str) -> Option<u32> {
    menu.iter().find_map(|item| match item {
        MenuItem::Item {
            number,
            name,
            off: None,
            ..
        } => (name == wanted).then_some(*number),
        MenuItem::Under { items, .. } => number_of(items, wanted),
        _ => None,
    })
}

fn say(menu: &[MenuItem], within: usize) {
    let room = "  ".repeat(within);
    for item in menu {
        match item {
            MenuItem::Line => println!("{room}-"),
            MenuItem::Under { name, items } => {
                println!("{room}{name}");
                say(items, within + 1);
            }
            MenuItem::Item {
                name,
                off,
                ticked,
                shortcut,
                ..
            } => {
                let ticked = if *ticked { " (ticked)" } else { "" };
                let off = off.as_ref().map(|why| format!(" off: {why}"));
                let keys = shortcut.map(|it| format!(" ({})", keys(it.modifiers, it.key)));
                let (off, keys) = (off.unwrap_or_default(), keys.unwrap_or_default());
                println!("{room}{name}{ticked}{keys}{off}");
            }
        }
    }
}

/// What a window nobody sees is asked. None of it reaches the system, whose
/// clipboard and menus are the person's.
pub struct Quiet {
    pub unseen: Rc<Unseen>,
    pub pane: Rc<Pane>,
}

impl gui::window::Window for Quiet {
    fn ask(&self, ask: Ask) {
        match ask {
            Ask::Copy(clip) => {
                self.unseen.says(format_args!("copy {:?}", clip.text));
                self.unseen.clip.replace(clip);
            }
            Ask::Paste => {
                let clip: Clip = self.unseen.clip.borrow().clone();
                self.pane.input(Input::Pasted(clip), system::now());
            }
            Ask::Menu { items, .. } => {
                println!("opens a menu:");
                say(&items, 1);
                self.unseen.menu.replace(items);
            }
            Ask::DragWindow => self.unseen.says(format_args!("drag the window")),
        }
    }
}

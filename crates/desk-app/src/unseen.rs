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
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use app_desk::Window as Which;
use gui::geom::{Point, Rect, point};
use gui::seen::Took;
use gui::window::{
    Ask, Button, Clip, Content as _, FilesDrag, Input, Key, KeyPress, Life as _, MenuItem,
    Modifiers, Press, Scroll, ScrollBars, Scrolling, Under,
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
  open NAME         opens the agent of this name, in sight in the list or not
  choose NAME       chooses from the menu that opened, else the menu bar
  click X,Y [HELD]  as in click 40,300 shift
  move X,Y          scroll X,Y BY [TIMES [WORDS]]
  drag X,Y X,Y      presses at the first and lets go at the second
                    BY is up, or down where it is below nothing. A scroll
                    goes on, a frame apart, so many times, or until WORDS are
                    on screen
  key KEYS          as in enter, cmd+n, shift+tab
  type WORDS        a letter at a time, into the field with the keyboard, or
                    as keys where no field has it
  wait MS           until WORDS, for them to be on screen, 10 s at most
  rest              until it has nothing more to do, two minutes at most
  time              measures from here on, rather than from the start
  took NAME         says what it took since, as a line of JSON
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
  moment WHEN       its screens take it to be then from here on, as in
                    2026-03-04T15:04[Europe/Paris]; without WHEN, the time it is
  answer PATH...    what the next dialog is told
  quit              quits it as its menu does; the end of the steps kills it
  newer VERSION     a newer app is put in place of this one
  drop X,Y PATH...  lets go of files there
  clip PATH...      puts files in its clipboard, or \"picture PATH\", or words,
                    where \"\\n\" starts a line
  copied, menus     says what was last copied, and what the menus hold";

/// How long something is waited for.
const PATIENCE: Duration = Duration::from_secs(10);

/// A frame at 120 a second.
const FRAME: Duration = Duration::from_micros(8_333);
/// It rests once it has done no more than this at a time for so long: less is
/// the run loop's own housekeeping.
const LITTLE: Duration = Duration::from_millis(1);
/// Less than this is only the beat of the display made up for the windows.
const BEAT: Duration = Duration::from_micros(200);
const RESTS: Duration = Duration::from_millis(400);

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
    timed: Timed,
    filming: String,
}

/// What the app has done since the script last said `time`.
struct Timed {
    since: Instant,
    cpu: Duration,
    took: Vec<Took>,
    /// When it last did more than a little.
    busy: Instant,
    /// When words that were waited for were first on screen.
    seen: Option<Instant>,
}

impl Timed {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            cpu: system::unseen::used().cpu,
            took: Vec::new(),
            busy: Instant::now(),
            seen: None,
        }
    }

    fn look(&mut self) {
        let took = system::unseen::took();
        if took.iter().any(|it| it.cpu > LITTLE) {
            self.busy = Instant::now();
        }
        self.took.extend(took);
    }

    /// In milliseconds and MiB.
    fn said(&self, name: &str) -> String {
        let used = system::unseen::used();
        let ms = |time: Duration| time.as_secs_f64() * 1000.0;
        let mut cpu: Vec<Duration> = self.took.iter().map(|it| it.cpu).collect();
        cpu.sort_unstable();
        let working = &cpu[cpu.partition_point(|it| *it <= LITTLE)..];
        let part = |part: f64| match working.len() {
            0 => 0.0,
            many => ms(working[((many - 1) as f64 * part) as usize]),
        };
        let over = cpu.iter().filter(|it| **it > FRAME).count();
        let longest_wall = self.took.iter().map(|it| it.wall).max();
        let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH);
        let numbers = [
            ("at", ms(since_epoch.unwrap_or_default())),
            ("wall", ms(self.since.elapsed())),
            ("seen", self.seen.map_or(-1.0, |it| ms(it - self.since))),
            (
                "settled",
                ms(self.busy.saturating_duration_since(self.since)),
            ),
            ("thread", ms(cpu.iter().filter(|it| **it > BEAT).sum())),
            ("process", ms(used.cpu.saturating_sub(self.cpu))),
            ("stretches", working.len() as f64),
            ("half", part(0.5)),
            ("most", part(0.95)),
            ("longest", part(1.0)),
            ("longest_wall", ms(longest_wall.unwrap_or_default())),
            ("over", over as f64),
            ("memory", used.memory as f64 / 1_048_576.0),
        ];
        let numbers = numbers.map(|(name, value)| format!("\"{name}\":{value:.2}"));
        format!("{{\"took\":{name:?},{}}}", numbers.join(","))
    }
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
        timed: Timed::new(),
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
                Err(std::sync::mpsc::TryRecvError::Empty) => self.turn(20),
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
            "press" => self.press(
                self.named(rest)?.centre(),
                Button::Main,
                Modifiers::default(),
            ),
            "open" => {
                let running = self.desk.running.get().expect("it was waited for");
                let screen = running.core.borrow().screen.clone();
                let agent = screen.agents.iter().find(|it| it.row.card.name == rest);
                let open = agent.and_then(|it| it.menu.open.ready().cloned());
                let open = open.ok_or("no agent of this name can be opened")?;
                system::unseen::event(|| running.tell(move |core| core.send(open.into())));
                system::wake();
            }
            "second" => {
                let at = place(rest).or_else(|_| Ok::<_, String>(self.named(rest)?.centre()));
                self.press(at?, Button::Second, Modifiers::default());
            }
            "click" => {
                let (at, keys) = rest.split_once(' ').unwrap_or((rest, ""));
                self.press(place(at)?, Button::Main, held(keys)?);
            }
            "move" => self.input(Input::Moved(self.pixels(place(rest)?))),
            "choose" => self.choose(rest)?,
            "drag" => {
                let (from, to) = rest.split_once(' ').ok_or("drag X,Y X,Y")?;
                self.drag(place(from)?, place(to)?);
            }
            "scroll" => {
                let mut parts = rest.splitn(4, ' ');
                let at = place(parts.next().unwrap_or_default())?;
                let by = parts.next().and_then(|by| by.parse().ok());
                let by = by.ok_or("scroll X,Y BY")?;
                let times = parts.next().map_or(Ok(1), str::parse::<u32>);
                let times = times.map_err(|_| "TIMES is a number")?;
                let until = parts.next();
                for _ in 0..times {
                    self.input(Input::Scroll(Scroll {
                        at: self.pixels(at),
                        by: self.pixels(point(0.0, by)),
                        how: Scrolling::Wheel,
                    }));
                    if times > 1 {
                        self.turn(16);
                    }
                    if until.is_some_and(|words| self.words().contains(words)) {
                        break;
                    }
                }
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
            "wait" => self.turn(rest.parse().map_err(|_| "wait MS")?),
            "rest" => {
                let began = Instant::now();
                self.timed.busy = began;
                while self.timed.busy.elapsed() < RESTS {
                    if began.elapsed() > Duration::from_secs(120) {
                        return Err("it did not come to rest".to_owned());
                    }
                    self.turn(20);
                }
            }
            "time" => {
                self.timed.look();
                self.timed = Timed::new();
            }
            "took" => {
                self.timed.look();
                println!("{}", self.timed.said(rest));
            }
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
            "moment" => {
                let when = match rest {
                    "" => None,
                    when => Some(when.parse().map_err(|error| format!("{when}: {error}"))?),
                };
                self.unseen.moment.replace(when);
                self.shown().0.raise(|_| Vec::new(), system::now());
            }
            "answer" => {
                let paths = rest.split_whitespace().map(PathBuf::from).collect();
                self.unseen.answers.borrow_mut().push_back(paths);
            }
            "quit" => {
                self.desk.quitting();
                std::process::exit(0)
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
        if !matches!(does, "time" | "took") {
            self.turn(30);
        }
        Ok(())
    }

    fn turn_to(&mut self, which: Which) {
        self.which = which;
        self.unseen.front.set(Some(which));
        self.pane().closed.set(false);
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
        system::unseen::event(|| self.pane().input(input, system::now()));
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

    fn press(&self, at: Point, button: Button, modifiers: Modifiers) {
        let press = Press {
            at: self.pixels(at),
            button,
            clicks: 1,
            modifiers,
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
        self.turn(120);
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

    /// Looks again only once more was drawn: looking lays out what the next
    /// frame would, which is the app's to do where it is measured.
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) -> Result<(), String> {
        let began = Instant::now();
        while !done(self) {
            let drawn = self.pane().drawn.get();
            while self.pane().drawn.get() == drawn {
                if began.elapsed() > PATIENCE {
                    return Err(format!("{what:?} did not come"));
                }
                self.turn(4);
            }
        }
        self.timed.seen.get_or_insert_with(Instant::now);
        Ok(())
    }

    fn turn(&mut self, ms: u64) {
        turn(ms);
        self.timed.look();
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

/// "shift", or "cmd+shift", or nothing.
fn held(text: &str) -> Result<Modifiers, String> {
    match text.trim() {
        "" => Ok(Modifiers::default()),
        // Any key will do to be held with.
        keys => Ok(key(&format!("{keys}+a"))?.modifiers),
    }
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

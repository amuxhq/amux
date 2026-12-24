//! The app with its windows where nobody sees them, for agents and tools.
//!
//! It is the same app on a real amux. It takes steps from a script, or a line
//! at a time as they come, says what is on screen in words, and takes
//! pictures. It reaches nothing of the person's at the device: no page, file
//! or notice of its is opened for them, its clipboard is its own, and its
//! dialogs are answered by the script.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use app_desk::Window as Which;
use desk_ui::{Do, Editor};
use gui::film::Film;
use gui::geom::{Point, Size};
use gui::seen::Took;
use gui::steps::{self, Player as _, Step};
use gui::ui::Ui;
use gui::window::{
    Ask, Button, Clip, Content as _, Drag, Input, Life as _, MenuItem, Modifiers, Opening,
    ScrollBars, Under,
};
use jiff::Zoned;

use crate::desk::{Desk, Start};
use crate::outside::write_png;
use crate::pane::{Filming, Pane, Pretend};
use crate::reach::{Crashed, Pick, Picked, Place, Reach};
use crate::system::{self, Notices, Window};

const USAGE: &str = "\
desk-unseen [--out DIR] [--dark] [--size WxH] [--home DIR] STEPS

STEPS are done one after another, with \";\" or a new line between them; with
\"-\" they are read a line at a time as they come. Places and sizes are in
points.

With --home it is as a person's own app, on a machine where that folder is
their home: it installs amux there where there is none, and starts it.";

/// The steps that only the whole app can take.
const OWN: &str = "\
  second NAME       or X,Y, for its menu
  open NAME         opens the agent of this name, in sight in the list or not
  choose NAME       chooses from the menu that opened, else the menu bar
  rest              until it has nothing more to do, two minutes at most
  time              measures from here on, rather than from the start
  took NAME         says what it took since, as a line of JSON
  picture [NAME]    wear dark, or light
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
  newer VERSION     a newer app was found, to start again as
  carry X,Y PATH... holds files there
  drop X,Y PATH...  lets go of files there
  clip PATH...      puts files in its clipboard, or \"picture PATH\", or words,
                    where \"\\n\" starts a line
  copied, menus     says what was last copied, and what the menus hold";

/// How long something is waited for.
const PATIENCE: Duration = Duration::from_millis(steps::PATIENCE_MS);

/// A frame at 120 a second.
const FRAME: Duration = Duration::from_micros(8_333);
/// It rests once it has done no more than this at a time for so long: less is
/// the run loop's own housekeeping.
const LITTLE: Duration = Duration::from_millis(1);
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

/// Has this process, and the amux it starts, take a folder for the person's
/// home.
fn live_in(home: &Path) {
    let folders = [
        ("HOME", ""),
        ("USERPROFILE", ""),
        ("APPDATA", "AppData/Roaming"),
        ("LOCALAPPDATA", "AppData/Local"),
        ("XDG_CONFIG_HOME", ".config"),
        ("XDG_DATA_HOME", ".local/share"),
    ];
    // SAFETY: the process has one thread yet.
    unsafe {
        std::env::remove_var("AMUX_CONFIG");
        for (name, folder) in folders {
            std::env::set_var(name, home.join(folder));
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
            ("thread", ms(cpu.iter().sum())),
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

fn usage() -> String {
    format!("{USAGE}\n{}\n{OWN}", steps::USAGE)
}

fn play() -> Result<(), String> {
    let (mut out, mut dark, mut big, mut steps) = (None, false, None, Vec::new());
    let mut home = None;
    let mut given = std::env::args().skip(1);
    while let Some(arg) = given.next() {
        match arg.as_str() {
            "--out" => out = given.next(),
            "--dark" => dark = true,
            "--size" => big = given.next(),
            "--home" => home = given.next(),
            _ => steps.push(arg),
        }
    }
    if steps.is_empty() {
        return Err(format!("no steps\n{}", usage()));
    }
    let config = crate::given("AMUX_CONFIG").map(PathBuf::from);
    match (&home, &config) {
        (Some(home), _) => live_in(Path::new(home)),
        (None, None) => return Err("AMUX_CONFIG names no amux to run on".to_owned()),
        _ => {}
    }
    let config = config.filter(|_| home.is_none());
    let out = PathBuf::from(out.unwrap_or_else(|| "target/desk".to_owned()));
    std::fs::create_dir_all(&out).map_err(|error| error.to_string())?;
    let unseen = Rc::new(Unseen {
        front: Cell::new(Some(Which::Main)),
        answers: RefCell::default(),
        held: Rc::default(),
        moment: RefCell::default(),
    });
    let desk = Rc::new(Desk::new(Start {
        kept: crate::kept_in(config.as_deref()),
        config,
        for_ask: false,
        reach: unseen.clone(),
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
    if player.comes(|it| it.desk.running.get().is_some()).is_err() {
        player.picture("not-reached")?;
        return Err("amux was not reached".to_owned());
    }
    if let Some(big) = big {
        player.step(&format!("size {big}"))?;
    }
    if steps == ["-"] {
        return player.as_they_come();
    }
    for step in steps::steps(&steps.join(";")) {
        println!("> {step}");
        if let Err(why) = player.step(step) {
            // What was filmed so far is what shows why.
            let _ = player.step("cut");
            return Err(why);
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
        if let Some(filming) = &mut *self.pane().film.borrow_mut() {
            filming.film.step(step);
        }
        match Step::read(step)? {
            Some(shared) => self.does(shared)?,
            None => self.own(step)?,
        }
        // What it raised, and what that raised.
        if !matches!(steps::parts(step).0, "time" | "took") {
            self.turn(30);
        }
        Ok(())
    }

    /// Does one of the steps only the whole app can take.
    fn own(&mut self, step: &str) -> Result<(), String> {
        let (does, rest) = steps::parts(step);
        match does {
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
                let at = steps::place(rest);
                let at = at.or_else(|_| Ok::<_, String>(self.named(rest)?.centre()));
                self.press(at?, Button::Second, Modifiers::default());
            }
            "choose" => self.choose(rest)?,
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
            "picture" => self.picture(rest)?,
            "film" => {
                let (desk, which) = (self.desk.clone(), self.which);
                let look = move || shown(&desk, which).0.look(|_, ui| ui.in_words());
                self.filming = rest.to_owned();
                self.pane().film.replace(Some(Filming {
                    film: Film::new(system::now()),
                    words: Box::new(look),
                }));
            }
            "cut" => {
                let filming = self.pane().film.take();
                let filming = filming.ok_or("nothing is being filmed")?;
                let to = self.out.join(&self.filming);
                println!("{}", cut(filming.film, &to)?);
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
            "carry" | "drop" => {
                let (at, files) = steps::parts(rest);
                let files: Vec<_> = files.split_whitespace().map(PathBuf::from).collect();
                let at = self.pixels(steps::place(at)?);
                let folders = files.iter().any(|it| it.is_dir());
                self.input(Input::Drag(Drag::Over {
                    at,
                    folders,
                    words: false,
                }));
                if does == "drop" {
                    let clip = Clip {
                        files,
                        ..Clip::default()
                    };
                    self.input(Input::Drag(Drag::Dropped { at, clip }));
                }
            }
            "clip" => {
                let clip = match rest.split_once(' ') {
                    Some(("picture", path)) => Clip {
                        picture: Some(std::fs::read(path).map_err(|error| error.to_string())?),
                        ..Clip::default()
                    },
                    _ if Path::new(rest).is_absolute() => Clip {
                        files: rest.split_whitespace().map(PathBuf::from).collect(),
                        ..Clip::default()
                    },
                    _ => Clip {
                        text: Some(rest.replace("\\n", "\n")),
                        ..Clip::default()
                    },
                };
                self.unseen.held.clip.replace(clip);
            }
            "copied" => println!("{:?}", self.unseen.held.clip.borrow().text),
            "menus" => say(&self.pane().wants().menus, 0),
            _ => return Err(format!("no step is called {does:?}\n{}", usage())),
        }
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

    fn shown(&self) -> &crate::desk::Shown {
        shown(&self.desk, self.which)
    }

    fn choose(&mut self, name: &str) -> Result<(), String> {
        let menu = self.unseen.held.menu.take();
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
    fn comes(&mut self, done: impl Fn(&Self) -> bool) -> Result<(), ()> {
        let began = Instant::now();
        while !done(self) {
            let drawn = self.pane().drawn.get();
            while self.pane().drawn.get() == drawn {
                if began.elapsed() > PATIENCE {
                    return Err(());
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

impl steps::Player for Player {
    type Action = Do;

    fn look<R>(&self, look: impl FnOnce(&mut Ui<Do>) -> R) -> R {
        self.shown().0.look(|_, ui| look(ui))
    }

    fn input(&mut self, input: Input) {
        system::unseen::event(|| self.pane().input(input, system::now()));
        system::wake();
    }

    fn write(&mut self, words: &str) -> bool {
        let field = self.pane().typing();
        if let Some(field) = &field {
            field.replace(None, words);
            system::wake();
        }
        field.is_some()
    }

    fn resize(&mut self, to: Size) {
        self.window().resize(to.width.into(), to.height.into());
    }

    fn passes(&mut self, ms: u64) {
        self.turn(ms);
    }

    fn press_over(&mut self, at: Point) -> bool {
        let page = matches!(self.pane().under(self.pixels(at)), Under::Page(_));
        if page {
            self.window().press_page(at.x.into(), at.y.into());
        }
        page
    }

    fn until(&mut self, words: &str) -> Result<(), String> {
        let came = self.comes(|it| it.shows(words));
        came.map_err(|()| self.did_not_come(words))
    }
}

/// Writes a film's frames to a folder of its own.
fn cut(film: Film, to: &Path) -> Result<String, String> {
    if to.exists() {
        std::fs::remove_dir_all(to).map_err(|error| error.to_string())?;
    }
    std::fs::create_dir_all(to).map_err(|error| error.to_string())?;
    let cut = film.cut(&|name, canvas| {
        let png = write_png(&canvas.pixels, canvas.width, canvas.height)?;
        let file = to.join(name).with_extension("png");
        std::fs::write(file, png).map_err(|error| error.to_string())
    })?;
    std::fs::write(to.join("frames.txt"), cut.log).map_err(|error| error.to_string())?;
    Ok(format!("{}: {}", to.display(), cut.said))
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
                let keys = shortcut.map(|it| format!(" ({})", steps::keys(it.modifiers, it.key)));
                let (off, keys) = (off.unwrap_or_default(), keys.unwrap_or_default());
                println!("{room}{name}{ticked}{keys}{off}");
            }
        }
    }
}

/// An app nobody sees reaches nothing of the person's: it says what it would
/// have opened, and is told what its dialogs answer.
struct Unseen {
    /// The window they are in: both are drawn as the one in front. None while
    /// they use another app.
    front: Cell<Option<Which>>,
    answers: RefCell<VecDeque<Vec<PathBuf>>>,
    held: Rc<Held>,
    /// The time its screens tell and count from, where that stands still.
    moment: RefCell<Option<Zoned>>,
}

fn says(what: std::fmt::Arguments<'_>) {
    println!("asks its system to {what}");
}

impl Unseen {
    fn answer(&self, what: &str) -> Vec<PathBuf> {
        let answer = self.answers.borrow_mut().pop_front().unwrap_or_default();
        says(format_args!("{what}, and is told {answer:?}"));
        answer
    }
}

impl Reach for Unseen {
    fn window(&self, how: Opening, pane: &Rc<Pane>) -> Window {
        pane.closed.set(true);
        Window::unseen(how, pane.clone())
    }

    fn asked(&self, _: &Window, pane: &Rc<Pane>) -> Rc<dyn gui::window::Window> {
        Rc::new(Quiet {
            held: self.held.clone(),
            pane: pane.clone(),
        })
    }

    fn front(&self, _: &Pane, _: &Pane) -> Option<Which> {
        self.front.get()
    }

    fn shown(&self, _: &Window, pane: &Pane) -> bool {
        !pane.closed.get()
    }

    fn show(&self, window: &Window, pane: &Pane, show: bool) {
        pane.closed.set(!show);
        let does = if show { "bring up" } else { "hide" };
        says(format_args!("{does} the {} window", window.name()));
        system::wake();
    }

    fn ask_which(&self, what: Pick, answer: Picked) {
        answer(self.answer(&format!("pick {what:?}")));
    }

    fn ask_where(&self, name: &str, answer: Place) {
        let to = self.answer(&format!("ask where to save {name}"));
        answer(to.into_iter().next());
    }

    fn open(&self, address: &str) {
        says(format_args!("open {address}"));
    }

    fn open_file(&self, path: &Path) {
        says(format_args!("open {}", path.display()));
    }

    fn edit(&self, path: &Path, editor: &Editor) {
        says(format_args!("open in {} {}", editor.name, path.display()));
    }

    fn reveal(&self, path: &Path) {
        says(format_args!("show the folder of {}", path.display()));
    }

    fn share(&self, path: &Path) {
        says(format_args!("share {}", path.display()));
    }

    fn ask_to_notify(&self) {
        says(format_args!("let it notify"));
    }

    fn notices(&self) -> Option<Notices> {
        None
    }

    fn follow_crashes(&self, _: Crashed) {}

    fn remembers(&self) -> bool {
        false
    }

    fn moment(&self) -> Zoned {
        self.moment.borrow().clone().unwrap_or_else(Zoned::now)
    }

    fn replaceable(&self) -> bool {
        false
    }

    fn quit(&self) -> bool {
        says(format_args!("quit"));
        true
    }

    fn open_again(&self, _: bool) {
        says(format_args!("open it again"));
    }
}

/// In place of the person's own clipboard and menus.
#[derive(Default)]
struct Held {
    clip: RefCell<Clip>,
    /// The menu that is open.
    menu: RefCell<Vec<MenuItem>>,
}

/// What a window nobody sees is asked. None of it reaches the system, whose
/// clipboard and menus are the person's.
struct Quiet {
    held: Rc<Held>,
    pane: Rc<Pane>,
}

impl gui::window::Window for Quiet {
    fn ask(&self, ask: Ask) {
        match ask {
            Ask::Copy(clip) => {
                says(format_args!("copy {:?}", clip.text));
                self.held.clip.replace(clip);
            }
            Ask::Paste => {
                let clip: Clip = self.held.clip.borrow().clone();
                self.pane.input(Input::Pasted(clip), system::now());
            }
            Ask::Menu { items, .. } => {
                println!("opens a menu:");
                say(&items, 1);
                self.held.menu.replace(items);
            }
            Ask::DragWindow => says(format_args!("drag the window")),
        }
    }
}

//! `look STORY` draws a screen of the desktop app to a picture and says in
//! words what is on it. No window opens.
//!
//! The screen is the storybook's of that name, made by the app's own core in
//! front of devices that run in memory; a press goes to that core, and what
//! comes of it is drawn.

mod play;
mod signs;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::{Arc, mpsc};

use app_core::kit::{HostNews, KeysTarget};
use app_desk::{DeskCore, Window as Which};
use app_test::TestApp;
use app_world::World;
use clap::Parser;
use desk_ui::drawn::Drawn;
use desk_ui::words::Now;
use desk_ui::{Do, Editor, FromApp, Launch, OpensIn, Pages, Widths};
use gui::cpu::Cpu;
use gui::el::{El, Item, Offer};
use gui::geom::{Point, Size, point};
use gui::paint::{Data, Frame, Pixels};
use gui::turns::{App, Turns};
use gui::window::{
    Around, Bounce, Button, Content, Input, Modifiers, Press, ScrollBars, Time, Window,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;

#[derive(Parser)]
struct Args {
    /// As tests/stories.json names it: chat.conversation.
    story: String,
    /// Presses the control of this name first; again for another after it.
    #[arg(long, value_name = "NAME")]
    press: Vec<String>,
    /// Says what is at this place, in points, from the innermost out, and
    /// the line of source that made each.
    #[arg(long, value_name = "X,Y", value_parser = place)]
    at: Option<Point>,
    /// Does these one after another, drawing every frame: "move X,Y", "press
    /// NAME", "drag X,Y X,Y", "scroll X,Y BY", "type WORDS", "key NAME", "size
    /// WxH", "wait MS", with ";" between them. Says what moved that nobody
    /// moved.
    #[arg(long, value_name = "SCRIPT")]
    play: Option<String>,
    /// In points.
    #[arg(long, value_name = "WxH", default_value = "900x640", value_parser = size)]
    size: Size,
    #[arg(long, default_value_t = 2.0)]
    scale: f32,
    #[arg(long)]
    dark: bool,
    /// Writes times as "3:04 PM" rather than "15:04".
    #[arg(long)]
    halves: bool,
    /// As it is on Windows: its keys, and the window's buttons at the right.
    #[arg(long)]
    windows: bool,
    /// Where the picture goes.
    #[arg(long, value_name = "DIR", default_value = "target/look")]
    out: PathBuf,
}

fn pair(text: &str, between: char) -> Option<(f32, f32)> {
    let (a, b) = text.split_once(between)?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

fn place(text: &str) -> Result<Point, String> {
    let (x, y) = pair(text, ',').ok_or("a place is X,Y")?;
    Ok(point(x, y))
}

fn size(text: &str) -> Result<Size, String> {
    let (width, height) = pair(text, 'x').ok_or("a size is WxH")?;
    Ok(Size { width, height })
}

/// The desktop app as its window sees it.
struct Desk<'a> {
    w: &'a mut World,
    app: &'a mut TestApp<DeskCore>,
    widths: Widths,
    /// Times are written as "3:04 PM".
    halves: bool,
    /// Stands for the picture of a screen that a report is about.
    frozen: Arc<Pixels>,
    drawn: Drawn,
    /// The window before amux answers, shown in place of any story's screen.
    launch: Option<Launch>,
    /// There with a newer app in place of this one.
    newer: bool,
    opens: OpensIn,
    /// The shortcuts are listed over it.
    shortcuts: bool,
}

impl Desk<'_> {
    /// The window a story is of: the settings', where it opened them.
    fn settings(&self) -> bool {
        self.app.screen().frame.windows.settings
    }

    /// Makes all there is to make for the screen, at once.
    fn draw_all(&mut self) {
        loop {
            let screen = self.app.screen().clone();
            let work = self.app.beside(|core| self.drawn.work(&screen, core));
            if work.is_empty() {
                break;
            }
            for work in work {
                self.drawn.take(work.run(), &screen);
            }
        }
    }
}

impl App for Desk<'_> {
    type Action = Do;
    type Effect = String;

    fn step(&mut self, action: Do, _: Time) -> Vec<String> {
        println!("does {action:?}");
        let action = match action {
            Do::Core(action) => action,
            Do::Widths(widths) => {
                self.widths = widths;
                return Vec::new();
            }
            Do::Shortcuts => {
                self.shortcuts = !self.shortcuts;
                return Vec::new();
            }
            _ => return Vec::new(),
        };
        self.app.press_stale(action);
        self.w.settle();
        self.draw_all();
        let effects = self.app.effects();
        effects.iter().map(|effect| format!("{effect:?}")).collect()
    }

    fn screen(&self, around: &Around, _: Time) -> El<Do> {
        if let Some(state) = &self.launch {
            // Trying again has nobody to reach here.
            let nothing = Do::Widths(self.widths);
            let restart = match self.newer {
                true => Offer::Ready(nothing.clone()),
                false => Offer::Hidden,
            };
            return desk_ui::launch(state, nothing, restart);
        }
        if self.settings() {
            let desk = self.app.screen();
            return desk_ui::settings(desk, around, &self.opens, self.shortcuts);
        }
        // The day is told as somebody in one place reads it, wherever this runs.
        let now = Timestamp::from_millisecond(self.app.now()).expect("a story has a time");
        let now = now.to_zoned(TimeZone::UTC);
        let screen = self.app.screen();
        let app = FromApp {
            around,
            widths: self.widths,
            now: &Now {
                at: now,
                halves: self.halves,
            },
            drawn: &self.drawn,
            // Nothing here draws a web page.
            pages: &Pages::new(),
            opens: &self.opens,
            frozen: screen.pages.report.as_ref().map(|_| &self.frozen),
            shortcuts: self.shortcuts,
        };
        desk_ui::screen(screen, &app)
    }

    fn stands_until(&self, now: Time) -> Option<Time> {
        let more = desk_ui::stands_for(self.app.screen(), self.app.now())?;
        Some(now + more)
    }

    fn stands_in(&mut self, around: &Around, now: Time) -> Vec<String> {
        match desk_ui::news(self.app.screen(), around, self.widths) {
            Some(news) => self.step(news, now),
            None => Vec::new(),
        }
    }

    fn menus(&self) -> Vec<Item<Do>> {
        if self.launch.is_some() {
            return Vec::new();
        }
        let which = match self.settings() {
            true => Which::Settings,
            false => Which::Main,
        };
        desk_ui::menus(self.app.screen(), which, "amux", &self.opens)
    }

    fn carry_out(&mut self, effect: String, _: &dyn Window) {
        println!("asks its system for {effect}");
    }
}

struct Shown<'a> {
    turns: Turns<Desk<'a>>,
    around: Around,
    now: Time,
    /// What had the keyboard when the core was last told, and the asking
    /// that gave it.
    keys: RefCell<Option<(Option<KeysTarget>, Option<u64>)>>,
    cpu: Cpu,
    /// The frame drawn last, and where.
    drawn: Option<(Rc<Frame>, PathBuf)>,
}

impl Shown<'_> {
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

    fn input(&self, input: Input) {
        self.turns.input(input, self.now);
        self.tell_keys();
    }

    /// Tells the core where the keyboard went, as the app does.
    fn tell_keys(&self) {
        let keys = match self.turns.look(|_, ui| ui.keyboard_at()) {
            Some(Some(Do::KeysAt(at, asked))) => (Some(at), asked),
            Some(_) => (Some(KeysTarget::Other), None),
            None => (None, None),
        };
        if self.keys.replace(Some(keys.clone())) != Some(keys.clone()) {
            let (at, asked) = keys;
            let tell = move |desk: &mut Desk<'_>| {
                desk.app.host(HostNews::Keys { at, asked });
                desk.w.settle();
                Vec::new()
            };
            self.turns.raise(tell, self.now);
        }
    }

    fn resize(&mut self, size: Size) {
        self.around.width = (size.width * self.around.scale).round() as u32;
        self.around.height = (size.height * self.around.scale).round() as u32;
        self.turns.around(self.around, self.now);
    }

    fn move_to(&self, at: Point) {
        self.input(Input::Moved(at * self.around.scale));
    }

    fn press(&self, name: &str) -> Result<(), String> {
        let found = self.turns.look(|_, ui| ui.named(name))?;
        let at = found.at.centre();
        self.move_to(at);
        self.button(at, Input::Down);
        self.button(at, Input::Up);
        Ok(())
    }

    fn button(&self, at: Point, does: fn(Press) -> Input) {
        self.input(does(Press {
            at: at * self.around.scale,
            button: Button::Main,
            clicks: 1,
            modifiers: Modifiers::default(),
        }));
    }

    fn draw(&mut self, to: &Path) -> Result<(), String> {
        let frame = self.turns.frame(self.now);
        if let Some((last, at)) = &self.drawn
            && Rc::ptr_eq(last, &frame)
            && std::fs::copy(at, to).is_ok()
        {
            return Ok(());
        }
        let canvas = self.cpu.draw(&frame);
        self.drawn = Some((frame, to.to_owned()));
        let file = std::fs::File::create(to).map_err(|error| error.to_string())?;
        let mut encoder =
            png::Encoder::new(std::io::BufWriter::new(file), canvas.width, canvas.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        // Choosing a filter for each row takes far longer than the drawing.
        // It is told last: the compression brings a filter of its own.
        encoder.set_filter(png::Filter::NoFilter);
        let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
        let written = writer.write_image_data(&canvas.pixels);
        written.map_err(|error| error.to_string())
    }
}

fn main() -> ExitCode {
    let args = Args::parse();
    let (done, drawn) = mpsc::channel();
    // A story goes on to make the screens after this one, which nobody asked
    // for, so its thread stops where it is once the screen is drawn and ends
    // with the process.
    std::thread::spawn(move || {
        // The window before amux answers has no screen of the core's, so any
        // story's app stands in behind it.
        let story = match launching(&args.story) {
            Some(_) => "onboarding.welcome".to_owned(),
            None => args.story.clone(),
        };
        let failed = done.clone();
        let found = desk_stories::catch(&story, move |w, app| {
            let _ = done.send(look(&args, w, app));
            loop {
                std::thread::park();
            }
        });
        assert!(!found, "it stopped there");
        let _ = failed.send(Err(format!(
            "no story is called {story:?}; tests/stories.json lists them"
        )));
    });
    match drawn.recv() {
        Ok(Ok(())) => ExitCode::SUCCESS,
        Ok(Err(why)) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
        // It panicked, and said so.
        Err(_) => ExitCode::FAILURE,
    }
}

fn launching(story: &str) -> Option<Launch> {
    match story {
        "app.installing" => Some(Launch::Installing),
        "app.connecting" => Some(Launch::Attaching),
        "app.not-running" | "app.newer" => Some(Launch::Failed(
            "Could not reach the amux daemon at ~/.amux/amux.sock.".to_owned(),
        )),
        _ => None,
    }
}

fn look(args: &Args, w: &mut World, app: &mut TestApp<DeskCore>) -> Result<(), String> {
    let around = Around {
        width: 0,
        height: 0,
        scale: args.scale,
        buttons: match args.windows {
            true => [0.0, 138.0 * args.scale],
            false => [80.0 * args.scale, 0.0],
        },
        dark: args.dark,
        more_contrast: false,
        reduced_motion: false,
        scroll_bars: ScrollBars::Overlay,
        bounce: match args.windows {
            true => Bounce::Short,
            false => Bounce::Long,
        },
        active: true,
        command: !args.windows,
    };
    app.fields_elsewhere();
    // Grey, in bands to tell its parts by.
    let bands = (0..820 * 1280).flat_map(|at| {
        let grey = 170 + (at / 1280 / 82 % 2 * 40) as u8;
        [grey, grey, grey, 255]
    });
    let mut desk = Desk {
        w,
        app,
        widths: Widths::default(),
        halves: args.halves,
        frozen: Pixels::new(1280, 820, Data::Colour(bands.collect())),
        drawn: Drawn::default(),
        launch: launching(&args.story),
        newer: args.story == "app.newer",
        opens: OpensIn {
            editors: Rc::new([Editor {
                id: "zed".into(),
                name: "Zed".into(),
                files: false,
            }]),
            picked: None,
            mac: !args.windows,
        },
        shortcuts: false,
    };
    desk.draw_all();
    let mut shown = Shown {
        turns: Turns::new(desk, desk_ui::theme::theme()),
        around,
        now: Time::ZERO,
        keys: RefCell::default(),
        cpu: Cpu::default(),
        drawn: None,
    };
    shown.turns.look(|_, ui| signs::from_system(ui));
    shown.resize(args.size);
    std::fs::create_dir_all(&args.out).map_err(|error| error.to_string())?;
    for name in &args.press {
        shown.press(name)?;
        shown.pass(Time::from_secs(1));
    }
    if let Some(script) = &args.play {
        let to = args.out.join(format!("{}.play", args.story));
        return play::play(&mut shown, script, &to);
    }
    let to = args.out.join(format!("{}.png", args.story));
    shown.draw(&to)?;
    if let Some(at) = args.at {
        for seen in shown.turns.look(|_, ui| ui.seen_at(at)) {
            let r = seen.at;
            let (kind, name) = (seen.kind, seen.name);
            // Buck2 names a file from the folder it builds the crate in.
            let file = seen.from.file();
            let file = file.rfind("crates/").map_or(file, |from| &file[from..]);
            let line = seen.from.line();
            print!(
                "{kind} {name:?} [{},{} {}x{}] {file}:{line}",
                r.x, r.y, r.width, r.height
            );
            match seen.offer {
                Some(Offer::Ready(action)) => println!(" does {action:?}"),
                Some(Offer::Off(why)) => println!(" off: {why}"),
                Some(Offer::Hidden) | None => println!(),
            }
        }
        return Ok(());
    }
    let (said, doubts) = shown.turns.look(|_, ui| (ui.in_words(), ui.doubts()));
    print!("{said}");
    for doubt in doubts {
        println!("? {doubt}");
    }
    println!("{}", to.display());
    Ok(())
}

//! `look STORY` draws a screen of the desktop app to a picture and says in
//! words what is on it. No window opens.
//!
//! The screen is the storybook's of that name, made by the app's own core in
//! front of devices that run in memory; a press goes to that core, and what
//! comes of it is drawn.

mod play;
mod signs;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use app_core::kit::KeysTarget;
use app_desk::{DeskCore, Window as Which};
use app_test::TestApp;
use app_world::World;
use clap::Parser;
use desk_ui::drawn::Drawn;
use desk_ui::words::Now;
use desk_ui::{Do, Editor, FromApp, Launch, Nearby, OpensIn, Pages, Widths};
use gui::cpu::Canvas;
use gui::el::{El, Item, Offer};
use gui::geom::{Point, Size};
use gui::paint::{Data, Pixels};
use gui::steps::{self, Player as _, Step};
use gui::turns::{App, Turns};
use gui::window::{Around, Bounce, Phone, ScrollBars, Time, Window};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use play::Shown;

#[derive(Parser)]
#[command(after_help = format!("Steps, with places and sizes in points:\n{}", steps::USAGE))]
struct Args {
    /// As `--list` names it: chat.conversation.
    #[arg(required_unless_present_any = ["list", "all"])]
    story: Option<String>,
    /// Draws every story, and says nothing of what is on them: to compare the
    /// pictures with those of another tree.
    #[arg(long)]
    all: bool,
    /// Says what every story is called, and draws none.
    #[arg(long)]
    list: bool,
    /// Presses the control of this name first; again for another after it.
    #[arg(long, value_name = "NAME")]
    press: Vec<String>,
    /// Says what is at this place, in points, from the innermost out, and
    /// the line of source that made each.
    #[arg(long, value_name = "X,Y", value_parser = steps::place)]
    at: Option<Point>,
    /// Does these steps one after another, with ";" between them, and draws
    /// every frame; frames.txt has what each changed. Says what moved that
    /// nobody moved.
    #[arg(long, value_name = "SCRIPT")]
    play: Option<String>,
    /// In points.
    #[arg(long, value_name = "WxH", default_value = "900x640", value_parser = steps::extent)]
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
    /// Its screen is only drawn: the scene it is from goes on after, and may
    /// find nothing changed.
    still: bool,
}

impl Desk<'_> {
    /// The window a story is of: the settings', where it opened them.
    fn which(&self) -> Which {
        match self.app.screen().frame.windows.settings {
            true => Which::Settings,
            false => Which::Main,
        }
    }

    /// Makes all there is to make for the screen, at once.
    fn draw_all(&mut self) {
        let screen = self.app.screen();
        self.app.beside(|core| self.drawn.make_all(screen, core));
    }
}

impl App for Desk<'_> {
    type Action = Do;
    type Effect = String;

    fn step(&mut self, action: Do) -> Vec<String> {
        if self.still {
            return Vec::new();
        }
        if let Do::KeysAt(at) = action {
            let news = desk_ui::keys_news(self.app.screen(), at);
            self.app.host(news);
            self.w.settle();
            self.draw_all();
            return Vec::new();
        }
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
            Do::OpenIn(editor, then) => {
                self.opens.picked = Some(editor);
                return self.step(*then);
            }
            // The rest is the app's to do with its system, and there is none.
            other => return vec![format!("{other:?}")],
        };
        self.app.press_stale(action);
        self.w.settle();
        self.draw_all();
        let effects = self.app.effects();
        effects.iter().map(|effect| format!("{effect:?}")).collect()
    }

    fn screen(&self, around: &Around) -> El<Do> {
        if let Some(state) = &self.launch {
            // Trying again has nobody to reach here.
            let nothing = Do::Widths(self.widths);
            let restart = match self.newer {
                true => Offer::Ready(nothing.clone()),
                false => Offer::Hidden,
            };
            return desk_ui::launch(state, nothing, restart);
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
            nearby: Nearby::LetIn,
            shortcuts: self.shortcuts,
        };
        desk_ui::screen(screen, self.which(), &app)
    }

    fn stands_until(&self, now: Time) -> Option<Time> {
        let more = desk_ui::stands_for(self.app.screen(), self.which(), self.app.now())?;
        Some(now + more)
    }

    fn stands_in(&mut self, around: &Around) -> Vec<String> {
        match desk_ui::news(self.app.screen(), self.which(), around, self.widths) {
            Some(news) => self.step(news),
            None => Vec::new(),
        }
    }

    fn menus(&self) -> Vec<Item<Do>> {
        if self.launch.is_some() {
            return Vec::new();
        }
        let screen = self.app.screen();
        desk_ui::menus(screen, self.which(), "amux", &self.opens, self.shortcuts)
    }

    fn keys_go(&self, somewhere: bool) -> Option<Do> {
        Some(Do::KeysAt(somewhere.then_some(KeysTarget::Other)))
    }

    fn carry_out(&mut self, effect: String, _: &dyn Window) {
        println!("asks its system: {effect}");
    }
}

fn main() -> ExitCode {
    let args = Args::parse();
    if args.list {
        for name in names() {
            println!("{name}");
        }
        return ExitCode::SUCCESS;
    }
    if args.all {
        return draw_all(args);
    }
    let story = args.story.clone().unwrap_or_default();
    // The window before amux answers has no screen of the core's, so any
    // story's app stands in behind it.
    let made = match launching(&story) {
        Some(_) => "onboarding.welcome".to_owned(),
        None => story.clone(),
    };
    desk_stories::each(move |name, w, app| {
        if name == made {
            let code = match look(&args, name, w, app) {
                Ok(()) => 0,
                Err(why) => {
                    eprintln!("{why}");
                    1
                }
            };
            // Nobody asked for the stories still to be made. Another thread
            // ends them: one that leaves takes its own world down first, and
            // this one's is in use.
            std::thread::spawn(move || std::process::exit(code));
            loop {
                std::thread::park();
            }
        }
    });
    eprintln!("no story is called {story:?}; `just look --list` says what there is");
    ExitCode::FAILURE
}

fn draw_all(args: Args) -> ExitCode {
    let made = Arc::new(Mutex::new(0));
    let count = made.clone();
    desk_stories::each(move |name, w, app| {
        let shown = show(&args, name, w, app);
        std::fs::create_dir_all(&args.out).expect("the folder is made");
        let to = args.out.join(format!("{name}.png"));
        write_png(&to, &shown.picture()).expect("the picture is written");
        *count.lock().expect("no story panicked") += 1;
    });
    let made = made.lock().expect("no story panicked");
    println!("{made} pictures");
    ExitCode::SUCCESS
}

fn names() -> BTreeSet<String> {
    let names = Arc::new(Mutex::new(BTreeSet::from(LAUNCHES.map(str::to_owned))));
    let to = names.clone();
    desk_stories::each(move |name, _, _| {
        to.lock()
            .expect("no story panicked")
            .insert(name.to_owned());
    });
    let names = names.lock().expect("no story panicked");
    names.clone()
}

/// The windows before amux answers, which no core makes.
const LAUNCHES: [&str; 4] = [
    "app.installing",
    "app.connecting",
    "app.not-running",
    "app.newer",
];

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

/// The screen of a story, drawn once.
fn show<'a>(
    args: &Args,
    story: &str,
    w: &'a mut World,
    app: &'a mut TestApp<DeskCore>,
) -> Shown<'a> {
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
        phone: Phone::NONE,
    };
    if !args.all {
        app.fields_elsewhere();
    }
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
        launch: launching(story),
        newer: story == "app.newer",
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
        still: args.all,
    };
    desk.draw_all();
    let mut shown = Shown::new(Turns::new(desk, desk_ui::theme::theme()), around);
    shown.resize(args.size);
    shown
}

fn look(
    args: &Args,
    story: &str,
    w: &mut World,
    app: &mut TestApp<DeskCore>,
) -> Result<(), String> {
    let mut shown = show(args, story, w, app);
    std::fs::create_dir_all(&args.out).map_err(|error| error.to_string())?;
    for name in &args.press {
        shown.does(Step::Press(name.clone()))?;
        shown.passes(1000);
    }
    if let Some(script) = &args.play {
        return shown.play(script, &args.out.join(format!("{story}.play")));
    }
    let to = args.out.join(format!("{story}.png"));
    write_png(&to, &shown.picture())?;
    if let Some(at) = args.at {
        return shown.does(Step::At(at));
    }
    shown.does(Step::See)?;
    for doubt in shown.look(|ui| ui.doubts()) {
        println!("? {doubt}");
    }
    println!("{}", to.display());
    Ok(())
}

fn write_png(to: &Path, canvas: &Canvas) -> Result<(), String> {
    let file = std::fs::File::create(to).map_err(|error| error.to_string())?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), canvas.width, canvas.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    // Choosing a filter for each row takes far longer than the drawing. It is
    // told last: the compression brings a filter of its own.
    encoder.set_filter(png::Filter::NoFilter);
    let mut writer = encoder.write_header().map_err(|error| error.to_string())?;
    let written = writer.write_image_data(&canvas.pixels);
    written.map_err(|error| error.to_string())
}

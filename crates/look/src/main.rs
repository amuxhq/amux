//! `look STORY` draws a screen of the desktop app, or a page of a phone's, to
//! a picture and says in words what is on it. No window opens.
//!
//! The screen is the storybook's of that name, made by the app's own core in
//! front of devices that run in memory; a press goes to that core, and what
//! comes of it is drawn.

mod desk;
mod phone;
mod play;
mod signs;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use clap::{Parser, ValueEnum};
use gui::cpu::Canvas;
use gui::geom::{Point, Size};
use gui::steps::{self, Player as _, Step};
use play::{Shown, Shows};

#[derive(Parser)]
#[command(after_help = format!("Steps, with places and sizes in points:\n{}", play::usage()))]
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
    /// In points: 900x640, or a phone's usual size.
    #[arg(long, value_name = "WxH", value_parser = steps::extent)]
    size: Option<Size>,
    /// Pixels to a point: 2, or 3 on a phone.
    #[arg(long)]
    scale: Option<f32>,
    #[arg(long)]
    dark: bool,
    /// Writes times as "3:04 PM" rather than "15:04".
    #[arg(long)]
    halves: bool,
    /// As it is on Windows: its keys, and the window's buttons at the right.
    #[arg(long)]
    windows: bool,
    /// The phone app's story of that name, as an iPhone draws it.
    #[arg(long, conflicts_with_all = ["windows", "android"])]
    iphone: bool,
    /// The same, as Android does.
    #[arg(long, conflicts_with = "windows")]
    android: bool,
    /// Which of the phones people have it is on.
    #[arg(long, value_enum, default_value_t = Screen::Usual, conflicts_with = "size")]
    screen: Screen,
    /// How large the phone's person reads: 1 is usual, and 3.1 the largest an
    /// iPhone goes.
    #[arg(long, default_value_t = 1.0)]
    text: f32,
    /// The phone's keyboard is up.
    #[arg(long)]
    keyboard: bool,
    /// Where the picture goes.
    #[arg(long, value_name = "DIR", default_value = "target/look")]
    out: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Screen {
    Small,
    Usual,
    Large,
}

impl Args {
    fn phone(&self) -> bool {
        self.iphone || self.android
    }
}

fn main() -> ExitCode {
    let args = Args::parse();
    if args.list {
        for name in names(&args) {
            println!("{name}");
        }
        return ExitCode::SUCCESS;
    }
    if args.all {
        return draw_all(args);
    }
    let story = args.story.clone().unwrap_or_default();
    match args.phone() {
        true => {
            let wanted = story.clone();
            phone_stories::each(move |name, w, app| {
                if name == wanted {
                    leave(phone::show(&args, w, app).and_then(|shown| look(&args, name, shown)));
                }
            });
        }
        false => {
            let made = desk::made(&story).to_owned();
            let wanted = story.clone();
            desk_stories::each(move |name, w, app| {
                if name == made {
                    leave(look(&args, &wanted, desk::show(&args, &wanted, w, app)));
                }
            });
        }
    }
    eprintln!("no story is called {story:?}; `just look --list` says what there is");
    ExitCode::FAILURE
}

/// Ends here: nobody asked for the stories still to be made. Another thread
/// ends them: one that leaves takes its own world down first, and this one's
/// is in use.
fn leave(looked: Result<(), String>) -> ! {
    let code = match looked {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("{why}");
            1
        }
    };
    std::thread::spawn(move || std::process::exit(code));
    loop {
        std::thread::park();
    }
}

fn draw_all(args: Args) -> ExitCode {
    let made = Arc::new(Mutex::new(0));
    let count = made.clone();
    let keep = move |out: &Path, name: &str, picture: Canvas| {
        std::fs::create_dir_all(out).expect("the folder is made");
        write_png(&out.join(format!("{name}.png")), &picture).expect("the picture is written");
        *count.lock().expect("no story panicked") += 1;
    };
    match args.phone() {
        true => phone_stories::each(move |name, w, app| {
            // Of the pages not drawn here yet there is nothing to see.
            if let Ok(shown) = phone::show(&args, w, app) {
                keep(&args.out, name, shown.picture());
            }
        }),
        false => desk_stories::each(move |name, w, app| {
            keep(&args.out, name, desk::show(&args, name, w, app).picture());
        }),
    }
    let made = made.lock().expect("no story panicked");
    println!("{made} pictures");
    ExitCode::SUCCESS
}

fn names(args: &Args) -> BTreeSet<String> {
    let names = Arc::new(Mutex::new(BTreeSet::new()));
    let to = names.clone();
    let add = move |name: &str| {
        let mut names = to.lock().expect("no story panicked");
        names.insert(name.to_owned());
    };
    match args.phone() {
        true => phone_stories::each(move |name, _, _| add(name)),
        false => {
            desk::LAUNCHES.iter().for_each(|name| add(name));
            desk_stories::each(move |name, _, _| add(name));
        }
    }
    let names = names.lock().expect("no story panicked");
    names.clone()
}

fn look<A: Shows>(args: &Args, story: &str, mut shown: Shown<A>) -> Result<(), String> {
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

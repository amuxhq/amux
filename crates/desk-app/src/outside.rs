//! What only the app can do for the core and the screens: files, the
//! clipboard, the browser and other apps, the system's own dialogs.
//!
//! Each thing is done as it is asked and every answer goes back to the core;
//! nothing here decides what the app does.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use app_core::ByteKey;
use app_core::kit::{CopyStep, Effect, FileBytes, Hearing, HostNews, Input};
use app_core::reports::{self, Area, FrameSize, Frozen};
use app_desk::{DeskIntent, Window as Which};
use app_driver::Poster;
use desk_ui::drawn::{Made, Work};
use desk_ui::{Do, Folders, Message, Nearby, OpensIn, Widths};
use gui::paint::{Data, Pixels};
use gui::web::Visit;
use gui::window::{Ask, Clip, MenuItem, Window};
use jiff::Zoned;
use tokio::runtime::Handle;

use crate::copies::Copies;
use crate::kept::{self, Files};
use crate::pages::WebPages;
use crate::picked::PickedFiles;
use crate::system;
use crate::system::page;
use crate::view::Core;

pub enum Job {
    /// The core asks for it.
    Core(Effect),
    /// A press does it, and it is not the core's.
    Do(Do),
    /// Something is to be made for the screens to draw.
    Draw(Work),
}

/// The screen as it was when a report of a problem was begun. It stays until
/// the report is gone: one that was not sent is sent again with it.
struct Kept {
    source: u64,
    pixels: Arc<Pixels>,
    /// Pixels to a point.
    scale: f64,
}

/// How the app is to end, once what is under way is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leaving {
    Quit,
    Restart { quietly: bool },
}

/// Something that took reaching a disk, and is now for the screens to do.
pub enum Ready {
    Share(PathBuf),
    Open(PathBuf),
    /// Files for a new agent, and the folder among them that it is to run in.
    Attach {
        to: Message,
        over: Option<Range<u32>>,
        clip: Clip,
        folder: Option<String>,
    },
}

/// What the columns' widths are kept in.
const WIDTHS: &str = "desk/columns";
/// The app the person last picked to open folders in.
const EDITOR: &str = "desk/editor";
/// Whose sites the web pages have remembered something of.
const SITES: &str = "desk/sites";

pub struct Outside {
    core: Poster<DeskIntent>,
    runtime: Handle,
    kept: PathBuf,
    pub files: Files,
    pub picked: RefCell<PickedFiles>,
    pub pages: WebPages,
    /// What the person answered in a dialog, to be done as if they had
    /// pressed it.
    answers: (Sender<Do>, Receiver<Do>),
    copies: Copies,
    /// What was done for the screens elsewhere, until the app comes to it.
    ready: (Sender<Ready>, Receiver<Ready>),
    /// The columns' widths, while they are still to be written.
    widths: Arc<Mutex<Option<Widths>>>,
    /// What folders open in.
    pub opens: RefCell<OpensIn>,
    pub leaving: Cell<Option<Leaving>>,
    /// The person asks for the settings, whose window may be open already,
    /// behind another or out of sight.
    pub settings: Cell<bool>,
    /// The window whose keyboard the core knows of.
    pub typed_in: Cell<Which>,
    /// The person asks to report a problem with what is in this window.
    pub report: Cell<Option<Which>>,
    frozen: RefCell<Option<Kept>>,
    /// What was made for the screens, until they have it.
    pub drawn: (Sender<Made>, Receiver<Made>),
    unseen: Option<Rc<Unseen>>,
    nearby: Arc<Mutex<Nearby>>,
}

/// An app nobody sees reaches nothing of the person's: it says what it would
/// have opened, and is told what its dialogs answer.
pub struct Unseen {
    /// The window they are in: both are drawn as the one in front. None while
    /// they use another app.
    pub front: Cell<Option<Which>>,
    pub answers: RefCell<VecDeque<Vec<PathBuf>>>,
    /// Whether each window would be on a screen: the main one, the settings'.
    pub shown: Cell<[bool; 2]>,
    /// What its clipboard holds, and the menu it has open.
    pub clip: RefCell<Clip>,
    pub menu: RefCell<Vec<MenuItem>>,
    /// The time its screens tell and count from, where that stands still.
    pub moment: RefCell<Option<Zoned>>,
}

impl Default for Unseen {
    fn default() -> Self {
        Self {
            front: Cell::new(Some(Which::Main)),
            answers: RefCell::default(),
            shown: Cell::default(),
            clip: RefCell::default(),
            menu: RefCell::default(),
            moment: RefCell::default(),
        }
    }
}

impl Unseen {
    pub fn says(&self, what: std::fmt::Arguments<'_>) {
        println!("asks its system to {what}");
    }

    pub fn show(&self, at: usize, name: &str, show: bool) {
        let mut shown = self.shown.get();
        shown[at] = show;
        self.shown.set(shown);
        let does = if show { "bring up" } else { "hide" };
        self.says(format_args!("{does} the {name} window"));
    }

    fn answer(&self, what: &str) -> Vec<PathBuf> {
        let answer = self.answers.borrow_mut().pop_front().unwrap_or_default();
        self.says(format_args!("{what}, and is told {answer:?}"));
        answer
    }
}

/// What the person is asked to pick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Files,
    Folders,
}

impl Outside {
    pub fn new(
        core: Poster<DeskIntent>,
        runtime: Handle,
        kept: PathBuf,
        unseen: Option<Rc<Unseen>>,
    ) -> Self {
        let (ready, files) = (channel(), Files::new());
        let sites = unseen.is_none().then(|| kept::file(&kept, SITES));
        Self {
            pages: WebPages::new(core.clone(), files.kept.clone(), sites),
            picked: RefCell::default(),
            answers: channel(),
            copies: Copies::new(files.copies.clone(), &kept, core.clone(), ready.0.clone()),
            ready,
            files,
            widths: Arc::default(),
            opens: RefCell::new(OpensIn {
                editors: system::editors(),
                picked: std::fs::read_to_string(kept::file(&kept, EDITOR)).ok(),
                mac: cfg!(target_os = "macos"),
            }),
            leaving: Cell::default(),
            settings: Cell::default(),
            typed_in: Cell::new(Which::Main),
            report: Cell::default(),
            frozen: RefCell::default(),
            drawn: channel(),
            unseen,
            nearby: Arc::default(),
            core,
            runtime,
            kept,
        }
    }

    pub fn answered(&self) -> Option<Do> {
        self.answers.1.try_recv().ok()
    }

    pub fn ready(&self) -> Option<Ready> {
        self.ready.1.try_recv().ok()
    }

    pub fn share(&self, file: &Path) {
        self.reach("share", file, system::share);
    }

    pub fn open_file(&self, file: &Path) {
        self.reach("open", file, system::open_file);
    }

    pub fn carry_out(&self, job: Job, window: &dyn Window, core: &Core) {
        match job {
            Job::Core(effect) => self.effect(effect, window, core),
            Job::Do(what) => self.does(what, window),
            Job::Draw(work) => {
                let done = self.drawn.0.clone();
                self.runtime.spawn_blocking(move || {
                    let _ = done.send(work.run());
                    system::wake();
                });
            }
        }
    }

    fn does(&self, what: Do, window: &dyn Window) {
        match what {
            Do::Core(intent) => self.core.post(Input::Intent(intent)),
            Do::Open(url) => self.open(&url),
            Do::Copy(text) => copy(text, window),
            Do::Back(page) => page::go(page, Visit::Back),
            Do::Forward(page) => page::go(page, Visit::Forward),
            Do::PickFiles(to) => {
                let answer = self.answers.0.clone();
                self.pick(Pick::Files, move |files| {
                    let clip = Clip {
                        files,
                        ..Clip::default()
                    };
                    let _ = answer.send(Do::Attach {
                        to,
                        over: None,
                        clip,
                    });
                    system::wake();
                });
            }
            Do::LetNearbyIn => self.look_for_nearby(true),
            // The window's own view does these, or they only tell of something.
            Do::Report | Do::Shortcuts | Do::KeysAt(_) | Do::OpenIn(..) => {}
            Do::Attach { to, over, clip } => self.sort(to, over, clip),
            Do::Widths(widths) => self.keep_widths(widths),
            Do::DroppedFolders(to, paths) => {
                add_folders(&self.runtime, self.core.clone(), to, paths);
            }
            Do::PickFolders(to) => {
                let (runtime, core) = (self.runtime.clone(), self.core.clone());
                self.pick(Pick::Folders, move |paths| {
                    add_folders(&runtime, core, to, paths);
                });
            }
        }
    }

    pub fn nearby(&self) -> Nearby {
        *lock(&self.nearby)
    }

    /// Learns whether the firewall keeps nearby devices out, once the person
    /// was asked to let them in, if they are to be.
    pub fn look_for_nearby(&self, ask: bool) {
        let nearby = self.nearby.clone();
        self.runtime.spawn_blocking(move || {
            let found = match (system::keeps_nearby_out(ask), ask) {
                (false, _) => Nearby::LetIn,
                (true, false) => Nearby::KeptOut,
                (true, true) => Nearby::Refused,
            };
            *lock(&nearby) = found;
            system::wake();
        });
    }

    /// Tells the files for a new agent from a folder, where it is to run.
    fn sort(&self, to: Message, over: Option<Range<u32>>, mut clip: Clip) {
        let ready = self.ready.0.clone();
        self.runtime.spawn_blocking(move || {
            let all = std::mem::take(&mut clip.files).into_iter();
            let (folders, files): (Vec<_>, Vec<_>) = all.partition(|path| path.is_dir());
            clip.files = files;
            let _ = ready.send(Ready::Attach {
                to,
                over,
                clip,
                folder: folders.first().map(|folder| true_path(folder)),
            });
            system::wake();
        });
    }

    /// What time the screens take it to be.
    pub fn moment(&self) -> Zoned {
        let still = self.unseen.as_ref();
        let still = still.and_then(|it| it.moment.borrow().clone());
        still.unwrap_or_else(Zoned::now)
    }

    /// As wide as the person last made the columns.
    pub fn widths(&self) -> Widths {
        let kept = std::fs::read_to_string(kept::file(&self.kept, WIDTHS)).unwrap_or_default();
        let mut kept = kept.split_whitespace().map(str::parse);
        match (kept.next(), kept.next()) {
            (Some(Ok(sidebar)), Some(Ok(tools))) => Widths { sidebar, tools },
            _ => Widths::default(),
        }
    }

    /// An edge being dragged tells of every step: what the file is behind by
    /// is written at once.
    fn keep_widths(&self, widths: Widths) {
        *lock(&self.widths) = Some(widths);
        let (file, latest) = (kept::file(&self.kept, WIDTHS), self.widths.clone());
        self.files.kept.then(move || {
            let Some(Widths { sidebar, tools }) = lock(&latest).take() else {
                return;
            };
            if let Err(error) = kept::keep(&file, Some(format!("{sidebar} {tools}").as_bytes())) {
                eprintln!("could not keep the columns: {error}");
            }
        });
    }

    /// Folders open in this app from now on.
    pub fn open_in(&self, editor: String) {
        let (file, id) = (kept::file(&self.kept, EDITOR), editor.clone());
        self.opens.borrow_mut().picked = Some(editor);
        self.files.kept.then(move || {
            if let Err(error) = kept::keep(&file, Some(id.as_bytes())) {
                eprintln!("could not keep the editor: {error}");
            }
        });
    }

    /// The person may have installed an editor meanwhile, or removed one.
    pub fn look_for_editors(&self) {
        self.opens.borrow_mut().editors = system::editors();
    }

    fn edit(&self, path: &Path) {
        let opens = self.opens.borrow();
        let Some(editor) = opens.chosen() else {
            return;
        };
        let what = format!("open in {}", editor.name);
        self.reach(&what, path, |path| system::edit(path, &editor.id));
    }

    /// Asks the person, and goes on once they picked something.
    fn pick(&self, what: Pick, then: impl FnOnce(Vec<PathBuf>) + Send + 'static) {
        let then = move |paths: Vec<PathBuf>| {
            if !paths.is_empty() {
                then(paths);
            }
        };
        match &self.unseen {
            Some(unseen) => then(unseen.answer(&format!("pick {what:?}"))),
            None => system::ask_which(what, Box::new(then)),
        }
    }

    fn effect(&self, effect: Effect, window: &dyn Window, core: &Core) {
        match effect {
            Effect::OpenUrl(url) => self.open(&url),
            Effect::Copy(text) => copy(text, window),
            Effect::ReadFile { source } => {
                let held = self.picked.borrow_mut().take(source);
                self.answer(source, || held.ok_or("The file is gone.")?.read());
            }
            Effect::ReadPicture { source, hidden } => {
                let kept = self.frozen.borrow();
                let kept = kept.as_ref().filter(|kept| kept.source == source);
                let kept = kept.map(|kept| (kept.pixels.clone(), kept.scale));
                self.answer(source, move || {
                    let (pixels, scale) = kept.ok_or("The picture is gone.")?;
                    black_out(&pixels, scale, &hidden)
                });
            }
            Effect::Keep { name, bytes } => {
                let file = kept::file(&self.kept, &name);
                self.files.kept.then(move || {
                    if let Err(error) = kept::keep(&file, bytes.as_deref()) {
                        eprintln!("could not keep {name}: {error}");
                    }
                });
            }
            Effect::ReadKept { name } => {
                let file = kept::file(&self.kept, &name);
                let core = self.core.clone();
                self.files.kept.then(move || {
                    let bytes = std::fs::read(file).ok();
                    core.post(Input::Kept { name, bytes });
                });
            }
            Effect::ShowFile(blob) => {
                if let Some(bytes) = core.app().blob(&blob.hash) {
                    self.copies.open(blob.name, bytes);
                }
            }
            Effect::EditFile(path) => self.edit(Path::new(&path)),
            Effect::RevealFile(path) => self.reach("show the folder of", &path, system::reveal),
            Effect::Share(path) => self.reach("share", &path, system::share),
            Effect::CopyOut { copy, step } => self.copy_out(copy, step, core),
            Effect::Quit => self.leave(Leaving::Quit),
            Effect::Restart { quietly } => self.leave(Leaving::Restart { quietly }),
            Effect::AskToNotify => match &self.unseen {
                Some(unseen) => unseen.says(format_args!("let it notify")),
                None => system::ask_to_notify(),
            },
            // A message takes the system's own dictation, in its field.
            Effect::Listen => self
                .core
                .post(Input::Host(HostNews::Hearing(Hearing::Unavailable))),
            Effect::StopListening => {}
            Effect::PageFile { request, answer } => self.pages.answer(request, answer),
            Effect::KeepPreviewData {
                profile,
                workspaces,
            } => self.pages.keep_sites(&profile, &workspaces),
            // The daemon holds this device's accounts, and signs them in by
            // a page in the browser. The rest is a phone's, or the driver's.
            Effect::SignIn { .. }
            | Effect::EndSession { .. }
            | Effect::DeleteAccount { .. }
            | Effect::OpenProxy { .. }
            | Effect::CloseProxy { .. }
            | Effect::Browse(_)
            | Effect::OpenSettings(_)
            | Effect::ShareText(_)
            | Effect::ReadPushToken
            | Effect::NotificationKey { .. }
            | Effect::ForgetNotificationKey { .. }
            | Effect::StorePlans
            | Effect::Buy { .. }
            | Effect::RestorePurchases
            | Effect::FinishPurchase { .. }
            | Effect::Sharing { .. }
            | Effect::WantNotifications { .. }
            | Effect::RegisterDevice { .. }
            | Effect::RemoveDevice { .. }
            | Effect::RecordPurchase { .. }
            | Effect::RefreshEntitlement { .. } => {}
        }
    }

    /// Left until the turn is over: the core is told of it first.
    fn leave(&self, how: Leaving) {
        self.leaving.set(Some(how));
        system::wake();
    }

    fn open(&self, url: &str) {
        // Links come from what agents write: nothing but a page, or a letter
        // to write, is opened for one.
        let web = ["https://", "http://", "mailto:"];
        let is = |scheme: &&str| {
            let starts = url.get(..scheme.len());
            starts.is_some_and(|it| it.eq_ignore_ascii_case(scheme))
        };
        if !web.iter().any(is) {
            return;
        }
        match &self.unseen {
            Some(unseen) => unseen.says(format_args!("open {url}")),
            None => system::open(url),
        }
    }

    /// Does something of the system's with a file or folder of this device's.
    fn reach(&self, what: &str, path: impl AsRef<Path>, with: impl Fn(&Path)) {
        let path = path.as_ref();
        match &self.unseen {
            Some(unseen) => unseen.says(format_args!("{what} {}", path.display())),
            None => with(path),
        }
    }

    /// Tells the core what a file it asked for holds.
    fn answer(&self, source: u64, read: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static) {
        let core = self.core.clone();
        self.runtime.spawn_blocking(move || {
            let read = read().map(FileBytes::of);
            core.post(Input::FileRead { source, read });
        });
    }

    /// Keeps a picture of the screen for a report, and says what the core is
    /// to know of it.
    pub fn freeze(&self, pixels: Arc<Pixels>, scale: f64) -> Frozen {
        let source = self.picked.borrow_mut().number();
        let points = |pixels: u32| f64::from(pixels) / scale;
        let frozen = Frozen {
            size: FrameSize::Points {
                width: points(pixels.width),
                height: points(pixels.height),
                scale: scale.round().max(1.0) as u32,
            },
            pictures: vec![reports::Picture {
                name: "frame.png".to_owned(),
                source,
            }],
            detail: None,
            build: system::version(),
            git_sha: String::new(),
        };
        self.frozen.replace(Some(Kept {
            source,
            pixels,
            scale,
        }));
        frozen
    }

    pub fn frozen(&self) -> Option<Arc<Pixels>> {
        let kept = self.frozen.borrow();
        kept.as_ref().map(|kept| kept.pixels.clone())
    }

    pub fn thaw(&self) {
        self.frozen.take();
    }

    fn copy_out(&self, copy: ByteKey, step: CopyStep, core: &Core) {
        if let CopyStep::Ask { name } = &step {
            let (copies, copy) = (self.copies.clone(), copy.clone());
            let answer = move |to| copies.to(copy, to);
            match &self.unseen {
                Some(unseen) => {
                    let to = unseen.answer(&format!("ask where to save {name}"));
                    answer(to.into_iter().next());
                }
                None => system::ask_where(name, Box::new(answer)),
            }
        }
        self.copies.step(copy, step, |key| core.app().file(key));
    }
}

pub fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

fn copy(text: String, window: &dyn Window) {
    window.ask(Ask::Copy(Clip {
        text: Some(text),
        ..Clip::default()
    }));
}

/// Adds folders to what the core keeps for a profile; a file among them is
/// left out.
fn add_folders(runtime: &Handle, core: Poster<DeskIntent>, to: Folders, paths: Vec<PathBuf>) {
    runtime.spawn_blocking(move || {
        let paths = paths.iter().filter(|path| path.is_dir());
        let paths = paths.map(|path| true_path(path)).collect();
        for add in to.add(paths) {
            core.post(Input::Intent(add));
        }
    });
}

/// A folder by its true path, as agents see it.
pub fn true_path(path: &Path) -> String {
    let found = os::fs::canonical(path).unwrap_or_else(|_| path.to_owned());
    found.to_string_lossy().into_owned()
}

/// A picture's file, with the parts the person hid, in points, painted over.
fn black_out(picture: &Pixels, scale: f64, hidden: &[Area]) -> Result<Vec<u8>, String> {
    let Data::Colour(pixels) = &picture.data else {
        return Err("it has no colours".to_owned());
    };
    let (mut pixels, width, height) = (pixels.clone(), picture.width, picture.height);
    let along = |from: f64, long: f64, most: u32| {
        let end = ((from + long) * scale).ceil().clamp(0.0, most.into()) as u32;
        let start = (from * scale).floor().clamp(0.0, most.into()) as u32;
        start.min(end)..end
    };
    for area in hidden {
        for y in along(area.y, area.height, height) {
            for x in along(area.x, area.width, width) {
                let at = (y as usize * width as usize + x as usize) * 4;
                pixels[at..at + 4].copy_from_slice(&[0, 0, 0, 255]);
            }
        }
    }
    write_png(&pixels, width, height)
}

pub fn write_png(pixels: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let writer = encoder.write_header();
    let wrote = writer.and_then(|mut writer| writer.write_image_data(pixels));
    wrote.map_err(|error| error.to_string())?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Recent chats are counted under the true path of their folder.
    #[cfg(unix)] // Unix only by nature: a link anyone may make
    #[test]
    fn a_folder_picked_through_a_link_is_kept_by_its_true_path() {
        let dir = std::env::temp_dir().join(format!("amux-true-path-{}", std::process::id()));
        let (real, link) = (dir.join("real"), dir.join("link"));
        std::fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(true_path(&link), true_path(&real));
        assert!(true_path(&link).ends_with("/real"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Red, green, blue and alpha, with the picture's width and height.
    fn read_png(png: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
        decoder.set_transformations(
            png::Transformations::normalize_to_color8() | png::Transformations::ALPHA,
        );
        let mut reader = decoder.read_info().map_err(|error| error.to_string())?;
        let room = reader
            .output_buffer_size()
            .ok_or("the picture is too large")?;
        let mut read = vec![0; room];
        let frame = reader
            .next_frame(&mut read)
            .map_err(|error| error.to_string())?;
        read.truncate(frame.buffer_size());
        let pixels = match frame.color_type {
            png::ColorType::GrayscaleAlpha => {
                let grey = read.as_chunks::<2>().0.iter();
                grey.flat_map(|[grey, alpha]| [*grey, *grey, *grey, *alpha])
                    .collect()
            }
            _ => read,
        };
        Ok((pixels, frame.width, frame.height))
    }

    #[test]
    fn what_was_hidden_in_a_picture_is_gone_from_the_file() {
        let white = Pixels::new(4, 4, Data::Colour(vec![255; 4 * 4 * 4]));
        // It covers a part of a pixel at each side, and runs off the picture,
        // which has two pixels to a point.
        let hidden = Area {
            x: 0.75,
            y: 1.1,
            width: 0.5,
            height: 4.5,
        };
        let (pixels, ..) = read_png(&black_out(&white, 2.0, &[hidden]).unwrap()).unwrap();
        let black: Vec<usize> = (0..16).filter(|at| pixels[at * 4] == 0).collect();
        assert_eq!(black, [9, 10, 13, 14]);
    }
}

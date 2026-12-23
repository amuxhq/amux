//! What only the app can do for the core and the screens: files, the
//! clipboard, the browser and other apps, the system's own dialogs.
//!
//! Each thing is done as it is asked and every answer goes back to the core;
//! nothing here decides what the app does.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use app_core::ByteKey;
use app_core::kit::{CopySaid, CopyStep, Effect, FileBytes, Hearing, HostNews, Input};
use app_core::reports::{self, Area, FrameSize, Frozen};
use app_desk::{DeskIntent, Window as Which};
use app_driver::Poster;
use desk_ui::drawn::{Made, Work};
use desk_ui::{Do, Widths};
use gui::paint::{Data, Pixels};
use gui::window::{Ask, Clip, MenuItem, Window};
use tokio::runtime::Handle;

use crate::copies::{Copies, Then};
use crate::kept::{self, InOrder};
use crate::pages::WebPages;
use crate::picked::PickedFiles;
use crate::system;
use crate::system::page::{self, Go};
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

/// What the columns' widths are kept in.
const WIDTHS: &str = "desk/columns";
/// Whose sites the web pages have remembered something of.
const SITES: &str = "desk/sites";

pub struct Outside {
    core: Poster<DeskIntent>,
    runtime: Handle,
    kept: PathBuf,
    pub files: InOrder,
    pub picked: RefCell<PickedFiles>,
    pub pages: WebPages,
    /// What the person answered in a dialog, to be done as if they had
    /// pressed it.
    answers: (Sender<Do>, Receiver<Do>),
    copies: RefCell<Copies>,
    /// The columns' widths, while they are still to be written.
    widths: Arc<Mutex<Option<Widths>>>,
    pub leaving: Cell<Option<Leaving>>,
    /// The person asks to report a problem with what is in this window.
    pub report: Cell<Option<Which>>,
    frozen: RefCell<Option<Kept>>,
    /// What was made for the screens, until they have it.
    pub drawn: (Sender<Made>, Receiver<Made>),
    unseen: Option<Rc<Unseen>>,
}

/// An app nobody sees reaches nothing of the person's: it says what it would
/// have opened, and is told what its dialogs answer.
pub struct Unseen {
    /// The window they are in: both are drawn as the one in front. None while
    /// they use another app.
    pub front: Cell<Option<Which>>,
    pub answers: RefCell<VecDeque<Vec<PathBuf>>>,
    /// What its clipboard holds, and the menu it has open.
    pub clip: RefCell<Clip>,
    pub menu: RefCell<Vec<MenuItem>>,
}

impl Default for Unseen {
    fn default() -> Self {
        Self {
            front: Cell::new(Some(Which::Main)),
            answers: RefCell::default(),
            clip: RefCell::default(),
            menu: RefCell::default(),
        }
    }
}

impl Unseen {
    pub fn says(&self, what: std::fmt::Arguments<'_>) {
        println!("asks its system to {what}");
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
        let files = InOrder::new();
        let sites = unseen.is_none().then(|| kept::file(&kept, SITES));
        Self {
            pages: WebPages::new(core.clone(), files.clone(), sites),
            core,
            runtime,
            kept,
            files,
            picked: RefCell::default(),
            answers: channel(),
            copies: RefCell::default(),
            widths: Arc::default(),
            leaving: Cell::default(),
            report: Cell::default(),
            frozen: RefCell::default(),
            drawn: channel(),
            unseen,
        }
    }

    pub fn answered(&self) -> Option<Do> {
        self.answers.1.try_recv().ok()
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
            Do::Back(page) => page::go(page, Go::Back),
            Do::Forward(page) => page::go(page, Go::Forward),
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
            // The window's own view does these, or they only tell of something.
            Do::Attach { .. } | Do::Report | Do::KeysAt(..) => {}
            Do::Widths(widths) => self.keep_widths(widths),
            Do::DroppedFolders(to, paths) => {
                let paths = paths.iter().filter(|path| path.is_dir());
                let paths = paths.map(|path| true_path(path)).collect();
                for add in to.add(paths) {
                    self.core.post(Input::Intent(add));
                }
            }
            Do::PickFolders(to) => {
                let core = self.core.clone();
                self.pick(Pick::Folders, move |paths| {
                    let paths = paths.iter().map(|path| true_path(path)).collect();
                    for add in to.add(paths) {
                        core.post(Input::Intent(add));
                    }
                });
            }
        }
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
        self.files.then(move || {
            let Some(Widths { sidebar, tools }) = lock(&latest).take() else {
                return;
            };
            if let Err(error) = kept::keep(&file, Some(format!("{sidebar} {tools}").as_bytes())) {
                eprintln!("could not keep the columns: {error}");
            }
        });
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
                self.files.then(move || {
                    if let Err(error) = kept::keep(&file, bytes.as_deref()) {
                        eprintln!("could not keep {name}: {error}");
                    }
                });
            }
            Effect::ReadKept { name } => {
                let file = kept::file(&self.kept, &name);
                let core = self.core.clone();
                self.files.then(move || {
                    let bytes = std::fs::read(file).ok();
                    core.post(Input::Kept { name, bytes });
                });
            }
            Effect::ShowFile(blob) => {
                if let Some(bytes) = core.app().blob(&blob.hash) {
                    self.show(&blob.name, &bytes);
                }
            }
            Effect::EditFile(path) => self.reach("edit", &path, system::edit),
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
        if !web.iter().any(|scheme| url.starts_with(scheme)) {
            return;
        }
        match &self.unseen {
            Some(unseen) => unseen.says(format_args!("open {url}")),
            None => system::open(url),
        }
    }

    /// Does something of the system's with a file or folder of this device's.
    fn reach(&self, what: &str, path: impl AsRef<Path>, with: fn(&Path)) {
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

    /// Opens a file of a chat's in the app for its kind.
    fn show(&self, name: &str, bytes: &[u8]) {
        let folder = own_folder("amux-files");
        let file = folder.join(plain_name(name));
        let wrote = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&file, bytes));
        match wrote {
            Ok(()) => self.reach("open", &file, system::open_file),
            Err(error) => eprintln!("could not show a file: {error}"),
        }
    }

    fn copy_out(&self, copy: ByteKey, step: CopyStep, core: &Core) {
        let held = |key: &ByteKey| Some(core.app().file(key)?.bytes().to_vec());
        let mut copies = self.copies.borrow_mut();
        match copies.step(copy.clone(), step, held, &self.files, &self.core) {
            Then::Nothing => {}
            Then::Share(file) => self.reach("share", &file, system::share),
            Then::AskWhere(name) => {
                let core = self.core.clone();
                let answer = move |to: Option<PathBuf>| {
                    let said = match to {
                        Some(to) => CopySaid::To(to.to_string_lossy().into_owned()),
                        None => CopySaid::Nowhere,
                    };
                    core.post(Input::Host(HostNews::CopyOut { copy, said }));
                };
                match &self.unseen {
                    Some(unseen) => {
                        let to = unseen.answer(&format!("ask where to save {name}"));
                        answer(to.into_iter().next());
                    }
                    None => system::ask_where(&name, Box::new(answer)),
                }
            }
        }
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

fn copy(text: String, window: &dyn Window) {
    window.ask(Ask::Copy(Clip {
        text: Some(text),
        ..Clip::default()
    }));
}

/// A folder of the app's own in the system's temporary one, which nothing
/// else uses.
pub fn own_folder(of: &str) -> PathBuf {
    static LAST: AtomicU32 = AtomicU32::new(0);
    let mine = LAST.fetch_add(1, Ordering::Relaxed);
    let name = format!("{}-{mine}", std::process::id());
    std::env::temp_dir().join(of).join(name)
}

/// The last part of a name another device gave, so a file called by it stays
/// in its folder, without the signs no file on Windows can be called by.
pub fn plain_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    match last {
        "" | "." | ".." => "file".to_owned(),
        last => last.replace([':', '*', '?', '"', '<', '>', '|'], "_"),
    }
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

fn write_png(pixels: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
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
    #[cfg(unix)]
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
    fn a_file_another_device_named_stays_in_its_folder() {
        for (name, stays) in [
            ("notes.md", "notes.md"),
            ("../../.zshrc", ".zshrc"),
            (r"..\..\run.cmd", "run.cmd"),
            ("C:run.cmd", "C_run.cmd"),
            ("a/..", "file"),
        ] {
            assert_eq!(plain_name(name), stays);
        }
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

//! What the app does that reaches the person or what is theirs on this
//! device: windows in front of them, dialogs, notices, other apps.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use app_desk::Window as Which;
use app_driver::Chip;
use desk_ui::Editor;
use gui::window::{Opening, Window as Asked};
use jiff::Zoned;

use crate::pane::Pane;
use crate::system::{self, Notices, Window};

/// What the person is asked to pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Files,
    /// Files in this folder, those a name with a dot hides among them.
    HiddenToo(PathBuf),
    Folders,
}

pub type Picked = Box<dyn FnOnce(Vec<PathBuf>) + Send>;
pub type Place = Box<dyn FnOnce(Option<PathBuf>) + Send>;
pub type Crashed = Box<dyn Fn(Vec<u8>) + Send + Sync>;

/// The app the person runs does it all ([`Real`]). One that nobody sees does
/// none of it, and says what it would have done.
pub trait Reach {
    /// Makes a window, which is not shown yet.
    fn window(&self, how: Opening, pane: &Rc<Pane>) -> Window;
    /// Who answers what is asked of a window: its clipboard and its menus.
    fn asked(&self, window: &Window, pane: &Rc<Pane>) -> Rc<dyn Asked>;
    /// The window the person is in, if it is one of these.
    fn front(&self, main: &Pane, settings: &Pane) -> Option<Which>;
    fn shown(&self, window: &Window, pane: &Pane) -> bool;
    /// Brings a window up in front of the person, or hides it.
    fn show(&self, window: &Window, pane: &Pane, show: bool);

    /// Asks the person which files or folders: none, where they thought
    /// better of it.
    fn ask_which(&self, what: Pick, answer: Picked);
    /// Asks the person where a file of this name is to go.
    fn ask_where(&self, name: &str, answer: Place);

    /// Opens an address in the browser, or a letter to write.
    fn open(&self, address: &str);
    fn open_file(&self, path: &Path);
    fn edit(&self, path: &Path, editor: &Editor);
    fn reveal(&self, path: &Path);
    fn share(&self, path: &Path);

    fn ask_to_notify(&self);
    /// None where nobody is to be notified.
    fn notices(&self) -> Option<Notices>;
    fn follow_crashes(&self, tell: Crashed);
    /// Whether web pages remember anything, which is then to be forgotten
    /// with what it was remembered for.
    fn remembers(&self) -> bool;
    /// What time the screens take it to be.
    fn moment(&self) -> Zoned;

    /// What locks the person's secrets on this device, and the folder for
    /// what it locks; none where they can't be kept.
    fn guard(&self) -> Option<(Arc<dyn Chip>, &'static str)>;

    /// Whether a newer app can take this one's place, so that it is worth
    /// looking for one.
    fn replaceable(&self) -> bool;
    /// Says whether the app is ending: the system may refuse.
    fn quit(&self) -> bool;
    /// Opens the app again once this one, which is quitting, has gone.
    fn open_again(&self, quietly: bool);
}

pub struct Real;

impl Reach for Real {
    fn window(&self, how: Opening, pane: &Rc<Pane>) -> Window {
        Window::open(how, pane.clone())
    }

    fn asked(&self, window: &Window, _: &Rc<Pane>) -> Rc<dyn Asked> {
        Rc::new(window.clone())
    }

    fn front(&self, main: &Pane, settings: &Pane) -> Option<Which> {
        match (main.active(), settings.active()) {
            (_, true) => Some(Which::Settings),
            (true, _) => Some(Which::Main),
            _ => None,
        }
    }

    fn shown(&self, window: &Window, _: &Pane) -> bool {
        window.shown()
    }

    fn show(&self, window: &Window, _: &Pane, show: bool) {
        match show {
            true => window.show(),
            false => window.hide(),
        }
    }

    fn ask_which(&self, what: Pick, answer: Picked) {
        system::ask_which(what, answer);
    }

    fn ask_where(&self, name: &str, answer: Place) {
        system::ask_where(name, answer);
    }

    fn open(&self, address: &str) {
        system::open(address);
    }

    fn open_file(&self, path: &Path) {
        system::open_file(path);
    }

    fn edit(&self, path: &Path, editor: &Editor) {
        system::edit(path, &editor.id);
    }

    fn reveal(&self, path: &Path) {
        system::reveal(path);
    }

    fn share(&self, path: &Path) {
        system::share(path);
    }

    fn ask_to_notify(&self) {
        system::ask_to_notify();
    }

    fn notices(&self) -> Option<Notices> {
        Some(Notices::new())
    }

    fn follow_crashes(&self, tell: Crashed) {
        system::follow_crashes(tell);
    }

    fn remembers(&self) -> bool {
        true
    }

    fn moment(&self) -> Zoned {
        Zoned::now()
    }

    fn guard(&self) -> Option<(Arc<dyn Chip>, &'static str)> {
        system::guard()
    }

    fn replaceable(&self) -> bool {
        system::replaceable()
    }

    fn quit(&self) -> bool {
        system::quit()
    }

    fn open_again(&self, quietly: bool) {
        system::open_again(quietly);
    }
}

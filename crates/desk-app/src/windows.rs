//! What differs on Windows.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsString;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};

#[cfg(feature = "unseen")]
pub use gui_windows::unseen::{self, wear};
pub use gui_windows::{App, Opening, Window, now, quit, wake};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastNotifier};
use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SSHORTTIME};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows::Win32::UI::Shell::{
    AssocIsDangerous, FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog,
    FileSaveDialog, IFileOpenDialog, IFileSaveDialog, IShellItem, SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::NAME;
use crate::outside::Pick;

/// What the system keeps this app's own things under.
const ID: &str = "sh.amux.desk.dev";

/// Closing its window quits the app, as Windows' do.
pub const STAYS: bool = false;

/// Names the process a new one takes over from.
const AFTER: &str = "AMUX_DESK_AFTER";

pub fn run(app: Rc<dyn App>) -> ! {
    if let Some(before) = crate::given(AFTER) {
        // SAFETY: Windows guards its environment itself.
        unsafe { std::env::remove_var(AFTER) };
        if let Ok(before) = before.parse() {
            wait_for(before);
        }
    }
    gui_windows::run(app)
}

/// Only one runs at a time: started while the last still ran, this one would
/// bring that one back and end.
fn wait_for(process: u32) {
    // SAFETY: the handle is ours, and closed once.
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) {
            WaitForSingleObject(process, 10_000);
            let _ = CloseHandle(process);
        }
    }
}

/// Whether the person has the time written as "3:04 PM" rather than "15:04".
pub fn halves() -> bool {
    let mut written = [0; 80];
    // SAFETY: it writes no further than the room it is given.
    let count = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SSHORTTIME, Some(&mut written)) };
    let written = &written[..count.max(0) as usize];
    // The hour is an "h" of twelve, or an "H" of twenty-four.
    written.contains(&u16::from(b'h'))
}

/// While the screen is locked no window is said to be in front, which is all
/// there is to know.
pub fn locked() -> bool {
    false
}

/// Nothing opens the app here but the person.
pub fn opened_for_ask() -> bool {
    false
}

/// What a build that is no release is called.
pub fn version() -> String {
    "0.0.0".to_owned()
}

/// The app's own folder for what it keeps.
pub fn app_folder() -> PathBuf {
    let local = crate::given("LOCALAPPDATA").map(PathBuf::from);
    local
        .or_else(os::paths::home_dir)
        .unwrap_or_default()
        .join(ID)
}

/// Fills in what the app's fonts have no sign for from the system's.
pub fn fill_in(fonts: &mut gui::text::Fonts) {
    fonts.from_system(gui_windows::Installed);
}

fn launch(what: &HSTRING) {
    // SAFETY: plain strings, and no window of ours to stand over.
    unsafe { ShellExecuteW(None, w!("open"), what, None, None, SW_SHOWNORMAL) };
}

pub fn open(address: &str) {
    launch(&HSTRING::from(address));
}

/// Opens a file in the app for its kind. One that opening would run is shown
/// in its folder: it came from an agent.
pub fn open_file(path: &Path) {
    let mut kind = OsString::from(".");
    kind.push(path.extension().unwrap_or_default());
    // SAFETY: a plain string.
    if unsafe { AssocIsDangerous(&HSTRING::from(kind)) }.as_bool() {
        reveal(path);
    } else {
        launch(&HSTRING::from(path));
    }
}

pub fn reveal(path: &Path) {
    let mut select = OsString::from("/select,\"");
    select.push(path);
    select.push("\"");
    // Explorer reads the quotes only where they stand around the path alone.
    start(Command::new("explorer.exe").raw_arg(select));
}

fn start(command: &mut Command) {
    // The editors are started by scripts, whose console is not to be seen.
    if let Err(error) = command.creation_flags(CREATE_NO_WINDOW.0).spawn() {
        eprintln!("could not start {command:?}: {error}");
    }
}

/// The editors people use that can be started by name, the likeliest first,
/// and what each is called.
const EDITORS: [(&str, &str); 7] = [
    ("cursor.cmd", "Cursor"),
    ("code.cmd", "Visual Studio Code"),
    ("code-insiders.cmd", "Visual Studio Code Insiders"),
    ("codium.cmd", "VSCodium"),
    ("windsurf.cmd", "Windsurf"),
    ("zed.exe", "Zed"),
    ("subl.exe", "Sublime Text"),
];

fn found_editor() -> Option<(PathBuf, &'static str)> {
    let folders = std::env::var_os("PATH").unwrap_or_default();
    let folders: Vec<PathBuf> = std::env::split_paths(&folders).collect();
    EDITORS.iter().find_map(|(file, name)| {
        let mut there = folders.iter().map(|it| it.join(file));
        Some((there.find(|it| it.is_file())?, *name))
    })
}

/// What [`edit`] opens a folder in, by name.
pub fn editor() -> Rc<str> {
    found_editor().map_or("Explorer", |(_, name)| name).into()
}

/// Opens a file or folder in the person's editor. With none, a folder is
/// opened in Explorer and a file in Notepad: never in an app that would run
/// it.
pub fn edit(path: &Path) {
    let editor = found_editor().map(|(file, _)| file);
    let editor = editor.unwrap_or_else(|| match path.is_dir() {
        true => "explorer.exe".into(),
        false => "notepad.exe".into(),
    });
    start(Command::new(editor).arg(path));
}

/// Explorer has every way there is to send a file.
pub fn share(path: &Path) {
    reveal(path);
}

/// Asks where a file called this is to be saved. One already there the
/// person agrees to replace.
pub fn ask_where(name: &str, answer: Box<dyn FnOnce(Option<PathBuf>) + Send>) {
    let name = HSTRING::from(name);
    // SAFETY: the dialog lives on the one thread that made it.
    let ask = move |over| unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM)?;
        dialog.SetFileName(&name)?;
        dialog.Show(Some(over))?;
        path_of(&dialog.GetResult()?)
    };
    over_window(move |over| answer(ask(over).ok()));
}

pub fn ask_which(what: Pick, answer: Box<dyn FnOnce(Vec<PathBuf>) + Send>) {
    // SAFETY: the dialog lives on the one thread that made it.
    let ask = move |over| unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_ALLOWMULTISELECT;
        if what == Pick::Folders {
            options |= FOS_PICKFOLDERS;
            dialog.SetOkButtonLabel(w!("Add"))?;
        }
        dialog.SetOptions(options)?;
        dialog.Show(Some(over))?;
        let picked = dialog.GetResults()?;
        let each = (0..picked.GetCount()?).map(|at| path_of(&picked.GetItemAt(at)?));
        each.collect::<Result<Vec<_>>>()
    };
    // The person closing it without a choice is an error to the system.
    over_window(move |over| answer(ask(over).unwrap_or_default()));
}

/// Runs a dialog over the window in front, on a thread of its own: it waits
/// for the person, and the app goes on drawing.
fn over_window(ask: impl FnOnce(HWND) + Send + 'static) {
    // SAFETY: reads which of this thread's windows is in front.
    let over = unsafe { GetActiveWindow() }.0 as usize;
    std::thread::spawn(move || {
        // SAFETY: before anything of this thread's uses COM. It ends with it.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        ask(HWND(over as _));
    });
}

fn path_of(item: &IShellItem) -> Result<PathBuf> {
    // SAFETY: the name is ours to give back, and copied before that.
    unsafe {
        let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = PathBuf::from(HSTRING::from_wide(name.as_wide()).to_os_string());
        CoTaskMemFree(Some(name.0.cast()));
        Ok(path)
    }
}

/// Quits, and starts this app again once it has gone, on the same amux. The
/// system puts it in front only if the person is in no other app by then.
pub fn restart(_quietly: bool) {
    let again = std::env::current_exe().and_then(|app| {
        Command::new(app)
            .env(AFTER, std::process::id().to_string())
            .spawn()
    });
    if let Err(error) = again {
        eprintln!("could not start again: {error}");
    }
    quit();
}

/// The system keeps what it writes down of a crash to itself.
pub fn follow_crashes(_: impl Fn(Vec<u8>) + Send + Sync + 'static) {}

/// Windows lets every app notify until the person says otherwise.
pub fn ask_to_notify() {}

/// Notices put up outside the app.
pub struct Notices {
    notifier: Result<ToastNotifier>,
    up: RefCell<HashMap<String, ToastNotification>>,
    clicks: Sender<String>,
    clicked: Receiver<String>,
}

impl Notices {
    pub fn new() -> Self {
        let (clicks, clicked) = channel();
        Self {
            notifier: Self::notifier(),
            up: RefCell::default(),
            clicks,
            clicked,
        }
    }

    /// The system shows notices only for an app it has a name for.
    fn notifier() -> Result<ToastNotifier> {
        let name = HSTRING::from(NAME);
        let key = HSTRING::from(format!(r"Software\Classes\AppUserModelId\{ID}"));
        // SAFETY: the size is that of the words with the nought after them.
        unsafe {
            let bytes = (name.len() as u32 + 1) * 2;
            let words = Some(name.as_ptr().cast());
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &key,
                w!("DisplayName"),
                REG_SZ.0,
                words,
                bytes,
            )
            .ok()?;
        }
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(ID))
    }

    pub fn post(&self, id: &str, heading: &str, line: &str) {
        let Ok(notifier) = &self.notifier else { return };
        let post = || {
            let page = XmlDocument::new()?;
            page.LoadXml(&HSTRING::from(format!(
                "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
                plain(heading),
                plain(line),
            )))?;
            let toast = ToastNotification::CreateToastNotification(&page)?;
            let (clicks, clicked) = (self.clicks.clone(), id.to_owned());
            toast.Activated(&TypedEventHandler::new(move |_, _| {
                let _ = clicks.send(clicked.clone());
                wake();
                Ok(())
            }))?;
            notifier.Show(&toast)?;
            Result::Ok(toast)
        };
        // Not allowed, most often, when it fails: the app shows the ask too.
        if let Ok(toast) = post() {
            self.up.borrow_mut().insert(id.to_owned(), toast);
        }
    }

    pub fn take_back(&self, id: &str) {
        if let (Ok(notifier), Some(toast)) = (&self.notifier, self.up.borrow_mut().remove(id)) {
            let _ = notifier.Hide(&toast);
        }
    }

    /// The next notice the person clicked.
    pub fn clicked(&self) -> Option<String> {
        self.clicked.try_recv().ok()
    }
}

/// Words as they are written in XML.
fn plain(words: &str) -> String {
    let words = words.replace('&', "&amp;");
    words.replace('<', "&lt;").replace('>', "&gt;")
}

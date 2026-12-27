//! What differs on Windows.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsString;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, LazyLock};

use app_driver::Chip;
use desk_ui::{Editor, ICON_FILE};
use gui::window::Life;
#[cfg(feature = "unseen")]
pub use gui_windows::unseen::{self, wear};
pub use gui_windows::{Window, now, page, quit, video, wake, wake_in};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager, ToastNotifier};
use windows::Win32::Foundation::{CloseHandle, HMODULE, HWND, WAIT_OBJECT_0};
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SSHORTTIME};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::System::Diagnostics::Debug::{EXCEPTION_POINTERS, SetUnhandledExceptionFilter};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
    GetModuleFileNameW, GetModuleHandleExW,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    AssocIsDangerous, FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_FORCESHOWHIDDEN,
    FOS_PICKFOLDERS, FileOpenDialog, FileSaveDialog, IFileOpenDialog, IFileSaveDialog, IShellItem,
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHCreateItemFromParsingName, SHELLEXECUTEINFOW,
    SIGDN_FILESYSPATH, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, Result, w};

use crate::reach::Pick;

#[path = "installed.rs"]
mod installed;
#[path = "installing.rs"]
mod installing;
pub use installed::{begin, newer_in_place};

/// As people know it, and what the system keeps its windows' places under.
pub const NAME: &str = "Amux";

/// What the system knows this app by, and the folder of what it keeps.
const ID: &str = "sh.amux.desk";

/// As people know it.
pub fn name() -> &'static str {
    NAME
}

/// Closing its window quits the app, as Windows' do.
pub const STAYS: bool = false;

/// The settings draw their own title row, as the main window does: the
/// system's title bar takes on the desktop's colours.
pub const SETTINGS_ROW: Option<f32> = Some(desk_ui::theme::TITLE_ROW);

/// Names the process a new one takes over from.
const AFTER: &str = "AMUX_DESK_AFTER";

pub fn run(app: Rc<dyn Life>) -> ! {
    write_crashes();
    if let Some(before) = crate::given(AFTER) {
        // SAFETY: Windows guards its environment itself.
        unsafe { std::env::remove_var(AFTER) };
        if let Ok(before) = before.parse() {
            wait_for(before);
        }
    }
    installed::settle();
    gui_windows::run(app, &app_folder())
}

/// Waits until a process has ended, and says whether it did. Only one app runs
/// at a time: started while the last still ran, this one would bring that one
/// back and end.
fn wait_for(process: u32) -> bool {
    // SAFETY: the handle is ours, and closed once.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) else {
            return true;
        };
        let ended = WaitForSingleObject(process, 10_000) == WAIT_OBJECT_0;
        let _ = CloseHandle(process);
        ended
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

/// The version this program's file says it is, which is what a release sets.
/// Nothing that would look older or newer than another where it says none.
///
/// It is read once, as the program begins: later a newer one may be in the
/// place of its file.
pub fn version() -> String {
    static OURS: LazyLock<String> = LazyLock::new(|| {
        let version = std::env::current_exe()
            .ok()
            .and_then(|it| file_version(&it));
        version.unwrap_or_else(|| "0.0.0".to_owned())
    });
    OURS.clone()
}

/// The version a program's file says it is.
fn file_version(program: &Path) -> Option<String> {
    // By its whole name, `\\?\` and all. Asked of the plain path of a program
    // that is running, Windows answers from what it has loaded, though another
    // file may have taken its place.
    let file = HSTRING::from(std::fs::canonicalize(program).ok()?.as_path());
    // SAFETY: the block is as large as the system says it must be, and the
    // words found in it are read before it goes.
    unsafe {
        let mut block = vec![0u8; GetFileVersionInfoSizeW(&file, None) as usize];
        GetFileVersionInfoW(&file, None, block.len() as u32, block.as_mut_ptr().cast()).ok()?;
        let mut found = std::ptr::null_mut();
        let mut long = 0;
        // In US English and Unicode, as crates/exe-resource writes it.
        let name = w!(r"\StringFileInfo\040904b0\ProductVersion");
        VerQueryValueW(block.as_ptr().cast(), name, &mut found, &mut long)
            .ok()
            .ok()?;
        PCWSTR(found.cast()).to_string().ok()
    }
    .filter(|version| !version.is_empty())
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

fn launch(what: HSTRING) {
    apart(move || {
        let mut asked = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // The thread ends right after, so nothing may be left to do on it.
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: w!("open"),
            lpFile: PCWSTR(what.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: plain strings that outlast the call, and no window of ours
        // to stand over.
        if let Err(error) = unsafe { ShellExecuteExW(&mut asked) } {
            eprintln!("could not open {what}: {error}");
        }
    });
}

pub fn open(address: &str) {
    launch(address.into());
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
        launch(path.into());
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

/// Whether the firewall keeps nearby devices from the usual amux, which
/// knows, and where it is to `ask` first has the person asked to let them in.
pub fn keeps_nearby_out(ask: bool) -> bool {
    let Ok(amux) = installer::installed_binary() else {
        return false;
    };
    let run = |more: &[&str]| {
        let mut amux = Command::new(&amux);
        let amux = amux.args(["setup", "firewall"]).args(more);
        let mut runs = amux.creation_flags(CREATE_NO_WINDOW.0).spawn().ok()?;
        // Windows asks in front only for whoever may come there.
        // SAFETY: gives on what may be this process's to give.
        let _ = unsafe { AllowSetForegroundWindow(runs.id()) };
        runs.wait().ok()?.code()
    };
    if ask {
        run(&[]);
    }
    run(&["--check"]) == Some(3)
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

const EXPLORER: &str = "explorer.exe";

/// Where a program that can be started by name is.
fn found(file: &str) -> Option<PathBuf> {
    let folders = std::env::var_os("PATH").unwrap_or_default();
    let mut there = std::env::split_paths(&folders).map(|it| it.join(file));
    there.find(|it| it.is_file())
}

/// What [`edit`] can open a folder in: the editors here, then Explorer.
pub fn editors() -> Rc<[Editor]> {
    let here = EDITORS
        .into_iter()
        .filter(|(file, _)| found(file).is_some());
    let all = here.chain([(EXPLORER, "Explorer")]);
    let all = all.map(|(id, name)| Editor {
        id: id.into(),
        name: name.into(),
        files: id == EXPLORER,
    });
    all.collect()
}

/// Opens a file or folder in the app with this id. Explorer would run a file
/// or open it in any app: one goes to Notepad.
pub fn edit(path: &Path, id: &str) {
    let editor = match id {
        EXPLORER if !path.is_dir() => "notepad.exe".into(),
        // A script is started by its whole path only.
        id => found(id).unwrap_or_else(|| id.into()),
    };
    start(Command::new(editor).arg(path));
}

/// Explorer has every way there is to send a file.
pub fn share(path: &Path) {
    reveal(path);
}

/// Asks where a file called this is to be saved. One already there the
/// person agrees to replace.
pub fn ask_where(name: &str, answer: Box<dyn FnOnce(Option<PathBuf>) + Send>) {
    let ending = Path::new(name).extension().map(HSTRING::from);
    let name = HSTRING::from(name);
    // SAFETY: the dialog lives on the one thread that made it.
    let ask = move |over| unsafe {
        let dialog: IFileSaveDialog =
            CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM)?;
        dialog.SetFileName(&name)?;
        // Windows hides it from most people, who write another name without.
        if let Some(ending) = &ending {
            dialog.SetDefaultExtension(ending)?;
        }
        // With no kinds, the dialog shows an empty list of them.
        let any = COMDLG_FILTERSPEC {
            pszName: w!("All Files"),
            pszSpec: w!("*.*"),
        };
        dialog.SetFileTypes(&[any])?;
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
        }
        if what != Pick::Files {
            dialog.SetOkButtonLabel(w!("Add"))?;
        }
        if let Pick::HiddenToo(folder) = &what {
            options |= FOS_FORCESHOWHIDDEN;
            let folder = HSTRING::from(folder.as_os_str());
            let folder: IShellItem = SHCreateItemFromParsingName(&folder, None)?;
            dialog.SetFolder(&folder)?;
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

/// Runs a dialog over the window in front.
fn over_window(ask: impl FnOnce(HWND) + Send + 'static) {
    // SAFETY: reads which of this thread's windows is in front.
    let over = unsafe { GetActiveWindow() }.0 as usize;
    apart(move || ask(HWND(over as _)));
}

/// Asks something of the system on a thread of its own. While the system
/// waits, for the person or for another program, it hands the thread's
/// windows their messages; on the app's thread they would come in the middle
/// of the turn that asked.
fn apart(ask: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        // SAFETY: before anything of this thread's uses COM. It ends with it.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        ask();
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

/// None: Windows Hello signs, but it unlocks nothing.
pub fn guard() -> Option<(Arc<dyn Chip>, &'static str)> {
    None
}

/// Whether this copy of the app is one a newer can take the place of: the
/// installed one, and not one the person started where it was downloaded.
pub fn replaceable() -> bool {
    installed::is_here()
}

/// Puts a newer app where this one is.
pub fn put_in_place(newer: &Path) -> std::result::Result<(), String> {
    installed::put_in_place(newer).map_err(|error| error.to_string())
}

/// Starts what is in the place of this app, which waits until this one has
/// gone, on the same amux. If this one is in front, so is that one, but for
/// `quietly`.
pub fn open_again(quietly: bool) {
    let again = std::env::current_exe().and_then(|app| {
        Command::new(app)
            .env(AFTER, std::process::id().to_string())
            .spawn()
    });
    match again {
        // SAFETY: gives on what may be this process's to give.
        Ok(again) if !quietly => _ = unsafe { AllowSetForegroundWindow(again.id()) },
        Ok(_) => {}
        Err(error) => log(&format!("could not start again: {error}")),
    }
}

/// Writes that something went wrong, for whoever started the app in a
/// terminal.
pub fn log(line: &str) {
    eprintln!("{line}");
}

/// The system keeps what it writes down of a crash to itself, so this app
/// writes its own: here, until it is next opened.
fn crash_file() -> PathBuf {
    let config = crate::given("AMUX_CONFIG").map(PathBuf::from);
    crate::kept_in(config.as_deref()).join("crashed.json")
}

/// Hands over what was written of the last run's end.
pub fn follow_crashes(tell: impl Fn(Vec<u8>) + Send + Sync + 'static) {
    let file = crash_file();
    if let Ok(crash) = std::fs::read(&file) {
        let _ = std::fs::remove_file(file);
        tell(crash);
    }
}

/// From here on a panic, or a fault in anything this process has loaded, is
/// written down before the system ends the process as it always does.
fn write_crashes() {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let reason = serde_json::json!({
            "at": panic.location().map(os::stack::place),
            "message": os::stack::fixed_message(panic),
        });
        write_crash(reason, None);
        print(panic);
    }));
    // SAFETY: what it calls stays for as long as the process.
    unsafe { SetUnhandledExceptionFilter(Some(faulted)) };
}

/// Runs on the thread that faulted, on top of what it was doing.
unsafe extern "system" fn faulted(fault: *const EXCEPTION_POINTERS) -> i32 {
    // SAFETY: the system's own record, there for as long as this runs.
    let fault = unsafe { &*(*fault).ExceptionRecord };
    let code = i64::from(fault.ExceptionCode.0 as u32);
    write_crash(
        serde_json::json!({ "exception_code": code }),
        Some(fault.ExceptionAddress),
    );
    // On to what the system does with every fault.
    0
}

/// Writes the first crash only: what follows a panic that may not leave a
/// function says less than the panic did.
fn write_crash(reason: serde_json::Value, fault: Option<*mut std::ffi::c_void>) {
    static WRITTEN: AtomicBool = AtomicBool::new(false);
    if WRITTEN.swap(true, Ordering::AcqRel) {
        return;
    }
    let frame = |image: &str, offset: u64| serde_json::json!({ "image": image, "offset": offset });
    let mut frames = Vec::new();
    if let Some((image, offset)) = fault.and_then(place_in_library) {
        frames.push(frame(&image, offset));
    }
    let calls = os::stack::calls();
    frames.extend(
        calls
            .into_iter()
            .map(|offset| frame("desk-app.exe", offset)),
    );
    let crash = serde_json::json!({
        "version": version(),
        "os": os::system::version(),
        "arch": std::env::consts::ARCH,
        "reason": reason,
        "frames": frames,
    });
    // There is nobody left to tell of a crash that cannot be kept.
    let _ = crate::kept::keep(&crash_file(), Some(crash.to_string().as_bytes()));
}

/// The file whose code is at an address, and how far into it that is.
fn place_in_library(at: *mut std::ffi::c_void) -> Option<(String, u64)> {
    let mut library = HMODULE::default();
    let mut name = [0; 512];
    let how = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: only asks whose the address is.
    let long = unsafe {
        GetModuleHandleExW(how, PCWSTR(at.cast_const().cast()), &mut library).ok()?;
        GetModuleFileNameW(Some(library), &mut name) as usize
    };
    let name = String::from_utf16_lossy(&name[..long]);
    let name = name.rsplit('\\').next().unwrap_or_default().to_owned();
    Some((name, (at.addr() - library.0.addr()) as u64))
}

/// Windows lets every app notify until the person says otherwise.
pub fn ask_to_notify() {}

/// Where the system reads whose a notice is.
fn notices_key() -> String {
    format!(r"Software\Classes\AppUserModelId\{ID}")
}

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

    /// The system shows notices only for an app it has a name for, and reads
    /// their icon from a file.
    fn notifier() -> Result<ToastNotifier> {
        let key = notices_key();
        installed::set(&key, w!("DisplayName"), NAME.as_ref())?;
        let icon = app_folder().join("icon.png");
        if crate::kept::keep(&icon, Some(ICON_FILE)).is_ok() {
            installed::set(&key, w!("IconUri"), icon.as_os_str())?;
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

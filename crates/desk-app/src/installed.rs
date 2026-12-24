//! The app's own place on Windows: how a downloaded program becomes an app
//! that is in the Start menu, is updated, and can be removed.
//!
//! What a person downloads is the app itself. Started from anywhere but its
//! own place it puts a copy of itself there, tells the system of it, and goes
//! on as that copy. There is no installer to build, sign or keep in step, and
//! nothing here needs an administrator.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::fs::OpenOptionsExt as _;
use std::os::windows::io::AsRawHandle as _;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use windows::Win32::Foundation::{
    CloseHandle, GENERIC_READ, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation,
};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::FileSystem::{DELETE, FILE_FLAG_DELETE_ON_CLOSE};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, IPersistFile,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RegDeleteTreeW, RegSetKeyValueW,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateMutexW, INFINITE, ReleaseMutex, WaitForSingleObject,
};
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TDCBF_CANCEL_BUTTON,
    TDF_POSITION_RELATIVE_TO_WINDOW, TDF_SIZE_TO_CONTENT,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    FOLDERID_Programs, IShellItem, IShellLinkW, IStartMenuPinnedList, KF_FLAG_CREATE,
    SHCreateItemFromParsingName, SHGetKnownFolderPath, SetCurrentProcessExplicitAppUserModelID,
    ShellLink, StartMenuPin,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, MB_ICONWARNING, MB_OK, MessageBoxW,
};
use windows::core::{BOOL, HRESULT, HSTRING, Interface as _, PCWSTR, Result, s, w};

use super::installing::Installing;
use super::{ID, NAME, app_folder, file_version, wait_for};

/// The program, in its own place.
const PROGRAM: &str = installer::update::BUNDLE;

/// What the system's list of installed apps starts to remove this one.
const UNINSTALL: &str = "--uninstall";
/// Starts the copy that clears the place of one that is ending.
const CLEAR: &str = "--clear";

const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Amux";

/// Where the app lives: the folder Windows has for programs of one person.
/// `%LOCALAPPDATA%\Amux` beside it would be amux's own, which has the agents'
/// records: Windows takes the two names for one.
fn place() -> Option<PathBuf> {
    let local = PathBuf::from(crate::given("LOCALAPPDATA")?);
    Some(local.join("Programs").join("Amux").join(PROGRAM))
}

/// Whether this process is the installed app.
pub fn is_here() -> bool {
    let real = |path: PathBuf| std::fs::canonicalize(path).ok();
    let here = std::env::current_exe().ok().and_then(real);
    here.is_some() && here == place().and_then(real)
}

/// The version of the program in the app's place, where it is newer than
/// this one: put there by a newer download while this app ran.
pub fn newer_in_place() -> Option<String> {
    let there = file_version(&place().filter(|_| is_here())?)?;
    installer::update::newer(&there, &super::version()).then_some(there)
}

/// Before anything else: installs the app and goes on as that, or removes it.
/// It returns where this process is to be the app.
pub fn begin() {
    // Before anything can take the place of this program's file.
    let ours = super::version();
    // Its windows, and what it asks as it is removed, are one with its line
    // in the Start menu, which is what the taskbar pins.
    // SAFETY: a plain string.
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(ID)) };
    let mut words = std::env::args_os().skip(1);
    match words.next() {
        Some(word) if word == UNINSTALL => uninstall(),
        Some(word) if word == CLEAR => clear(words.next(), words.next()),
        _ => {}
    }
    // Only a release has a version of its own, so a build being worked on
    // never takes the place of the person's app. One that was told which amux
    // it is for is a checkout's or a test's.
    let release = ours != env!("CARGO_PKG_VERSION");
    if is_here() || !release || crate::given("AMUX_CONFIG").is_some() {
        return;
    }
    let why = match install() {
        Ok((app, installing)) => match Command::new(&app).spawn() {
            Ok(app) => {
                // The person started this one, so it may give on being in front.
                // SAFETY: gives on what is this process's to give.
                let _ = unsafe { AllowSetForegroundWindow(app.id()) };
                if let Some(installing) = installing {
                    installing.until_shown(app);
                }
                std::process::exit(0)
            }
            Err(error) => error.to_string(),
        },
        Err(error) => error.to_string(),
    };
    let place = place().unwrap_or_default();
    tell(
        "Amux couldn’t be installed",
        &format!(
            "{why}\n\nIt belongs in {}\n\nIt opens from where it is for now. It isn’t in \
             the Start menu, and won’t update itself.",
            place.parent().unwrap_or(&place).display()
        ),
    );
}

/// Puts this program in the app's place, unless one as new is there, and
/// tells the system of it. While it does the person is told, and a program
/// just written takes long to start, so they are for as long as that is kept.
fn install() -> io::Result<(PathBuf, Option<Installing>)> {
    let _one = one_at_a_time();
    let app = place().ok_or_else(|| io::Error::other("LOCALAPPDATA is not set"))?;
    let there = file_version(&app);
    let ours = super::version();
    let writes = there.is_none_or(|there| installer::update::newer(&ours, &there));
    let installing = writes.then(Installing::new);
    if writes {
        std::fs::create_dir_all(app.parent().expect("it is in a folder"))?;
        // Written anew, not copied: a copy keeps the mark of a download, and
        // the system would ask about the app each time it is opened, though
        // the person has said yes to running it.
        let program = std::fs::read(std::env::current_exe()?)?;
        make_way(&app)?;
        os::fs::write_durably(&app, &program)?;
    }
    link(&app)?;
    list(&app)?;
    Ok((app, installing))
}

/// Puts a newer program where this one is. A stop of the machine at any
/// moment leaves the old one there or the new one, whole.
pub fn put_in_place(newer: &Path) -> io::Result<()> {
    let _one = one_at_a_time();
    let app = place().ok_or_else(|| io::Error::other("LOCALAPPDATA is not set"))?;
    // A later version may have been downloaded by hand since this was found.
    if let (Some(there), Some(ours)) = (file_version(&app), file_version(newer))
        && installer::update::newer(&there, &ours)
    {
        return Ok(());
    }
    make_way(&app)?;
    os::fs::rename_patiently(newer, &app)
}

/// Lets the program be replaced while it runs. Windows refuses that of the
/// last name of a file that is running, so it is given a second one; renaming
/// it away instead would leave the app with no program for a moment.
fn make_way(app: &Path) -> io::Result<()> {
    if !app.exists() {
        return Ok(());
    }
    let old = (0..)
        .map(|n| app.with_extension(format!("old.{n}")))
        .find(|old| !old.exists());
    std::fs::hard_link(app, old.expect("there are names enough"))
}

/// What the installed app does as it starts: removes what a replaced one
/// left, and has the system's list say this version.
pub fn settle() {
    if !is_here() {
        return;
    }
    let _one = one_at_a_time();
    let app = place().expect("this is it");
    for left in leftovers(&app) {
        // One that still runs goes the next time.
        let _ = std::fs::remove_file(left);
    }
    if let Err(error) = list(&app) {
        eprintln!("could not say which version is installed: {error}");
    }
}

/// Replaced programs, and ones the machine stopped in the middle of writing.
fn leftovers(app: &Path) -> Vec<PathBuf> {
    let folder = app.parent().unwrap_or(app);
    let ours = |name: &str| {
        name.starts_with("Amux.old.") || (name.starts_with(".Amux.exe.") && name.ends_with(".tmp"))
    };
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    all.filter(|it| it.file_name().to_str().is_some_and(ours))
        .map(|it| it.path())
        .collect()
}

/// Keeps two that were started at once from being in each other's way.
fn one_at_a_time() -> impl Drop {
    struct One(HANDLE);
    impl Drop for One {
        fn drop(&mut self) {
            // SAFETY: ours, and let go of once.
            unsafe {
                let _ = ReleaseMutex(self.0);
                let _ = CloseHandle(self.0);
            }
        }
    }
    // SAFETY: only makes it, and waits.
    let one = unsafe { CreateMutexW(None, false, w!("Amux installs")) }.unwrap_or_default();
    unsafe { WaitForSingleObject(one, INFINITE) };
    One(one)
}

/// The app's line in the Start menu.
fn start_menu() -> Result<PathBuf> {
    // SAFETY: the path is ours to give back, and copied before that.
    unsafe {
        let folder = SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_CREATE, None)?;
        let path = PathBuf::from(HSTRING::from_wide(folder.as_wide()).to_os_string());
        CoTaskMemFree(Some(folder.0.cast()));
        Ok(path.join(format!("{NAME}.lnk")))
    }
}

fn link(app: &Path) -> Result<()> {
    // SAFETY: plain strings that outlast the calls, and what they make stays
    // on this thread.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(app))?;
        // The app's windows say the same: what is pinned in the taskbar, what
        // is started from here and what runs are then one.
        let store: IPropertyStore = link.cast()?;
        store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(ID))?;
        store.Commit()?;
        let file: IPersistFile = link.cast()?;
        file.Save(&HSTRING::from(start_menu()?.as_path()), true)
    }
}

fn unlink() -> Result<()> {
    let link = start_menu()?;
    // SAFETY: as for making it.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // Pinned to the taskbar it would stay there, and open nothing.
        let item: Result<IShellItem> =
            SHCreateItemFromParsingName(&HSTRING::from(link.as_path()), None);
        let pins: Result<IStartMenuPinnedList> =
            CoCreateInstance(&StartMenuPin, None, CLSCTX_INPROC_SERVER);
        if let (Ok(item), Ok(pins)) = (item, pins) {
            let _ = pins.RemoveFromList(&item);
        }
    }
    std::fs::remove_file(link).map_err(Into::into)
}

/// The app's entry in the system's list of installed apps.
fn list(app: &Path) -> Result<()> {
    let folder = app.parent().unwrap_or(app);
    let words = |name: PCWSTR, words: &OsStr| set(ENTRY, name, words);
    words(w!("DisplayName"), OsStr::new(NAME))?;
    words(w!("DisplayIcon"), app.as_os_str())?;
    words(w!("Publisher"), OsStr::new("amux"))?;
    words(w!("InstallLocation"), folder.as_os_str())?;
    let version = file_version(app).unwrap_or_default();
    words(w!("DisplayVersion"), OsStr::new(&version))?;
    let mut remove = OsString::from("\"");
    remove.push(app);
    remove.push(format!("\" {UNINSTALL}"));
    words(w!("UninstallString"), &remove)?;
    let size = std::fs::metadata(app).map_or(0, |it| it.len() / 1024) as u32;
    let key = HSTRING::from(ENTRY);
    for (name, number) in [
        (w!("EstimatedSize"), size),
        (w!("NoModify"), 1),
        (w!("NoRepair"), 1),
    ] {
        let number = Some((&raw const number).cast());
        // SAFETY: four bytes, there for the call.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, name, REG_DWORD.0, number, 4) }.ok()?;
    }
    Ok(())
}

/// Writes words the system reads of this app under the person's own keys.
pub fn set(key: &str, name: PCWSTR, words: &OsStr) -> Result<()> {
    let (key, words) = (HSTRING::from(key), HSTRING::from(words));
    let bytes = (words.len() as u32 + 1) * 2;
    let words = Some(words.as_ptr().cast());
    // SAFETY: the size is that of the words with the nought after them.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, name, REG_SZ.0, words, bytes) }.ok()
}

/// Removes the app, and only that: amux runs without it, for agents that are
/// at work and for the person's other devices, and has records that cannot be
/// made again. Whoever wants that gone too says so, and amux's own command
/// removes it.
fn uninstall() -> ! {
    // SAFETY: before any window.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let amux = installer::installed_binary().ok().filter(|it| it.exists());
    let (line, tick) = match amux {
        Some(_) => (
            "Your agents and their chats stay on this PC, and agents that are working go on. \
             You can still reach them from your other devices and in a terminal.",
            Some("Also stop my agents and delete everything amux keeps on this PC"),
        ),
        None => ("", None),
    };
    let Some(all) = asked("Remove Amux from this PC?", line, tick, "Remove") else {
        std::process::exit(0)
    };
    if let Some(running) = gui_windows::quit_running(NAME)
        && !wait_for(running)
    {
        tell(
            "Amux is still open",
            "Close it, then remove it again. Nothing was removed.",
        );
        std::process::exit(1)
    }
    if let Some(amux) = amux.filter(|_| all)
        && let Err(why) = remove_amux(&amux)
    {
        tell(
            "Your agents couldn’t be removed",
            &format!("{why}\n\nThe app is still here too. You can try again."),
        );
        std::process::exit(1)
    }
    let _ = unlink();
    // Nothing the person has to know of when one of them fails: what is left
    // is a few names in the registry.
    for key in [
        ENTRY.to_owned(),
        super::notices_key(),
        format!(r"Software\{NAME}"),
    ] {
        // SAFETY: a plain string.
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
    }
    if let Err(error) = clear_after() {
        tell(
            "Some files of Amux are left",
            &format!("They are in {}\n\n{error}", folder().display()),
        );
    }
    std::process::exit(0)
}

/// The folder this program is in.
fn folder() -> PathBuf {
    let here = std::env::current_exe().unwrap_or_default();
    here.parent().map(Path::to_owned).unwrap_or_default()
}

fn remove_amux(amux: &Path) -> std::result::Result<(), String> {
    // A copy does it: the installed one could not remove its own file.
    let copy = std::env::temp_dir().join(format!("amux-remove-{}.exe", std::process::id()));
    std::fs::copy(amux, &copy).map_err(|error| error.to_string())?;
    let mut remove = Command::new(&copy);
    remove.args(["uninstall", "--yes", "--delete-data"]);
    let done = remove.creation_flags(CREATE_NO_WINDOW.0).output();
    let _ = os::fs::remove_patiently(&copy, Duration::from_secs(10));
    let done = done.map_err(|error| error.to_string())?;
    match done.status.success() {
        true => Ok(()),
        false => Err(String::from_utf8_lossy(&done.stderr).trim().to_owned()),
    }
}

/// Starts a copy that removes this program's files once it has ended, since
/// none can remove its own.
fn clear_after() -> io::Result<()> {
    let copy = std::env::temp_dir().join(format!("amux-clear-{}.exe", std::process::id()));
    std::fs::write(&copy, std::fs::read(std::env::current_exe()?)?)?;
    // The copy goes by itself when the last handle does: `clear` sees to it
    // that this one is, which it inherits.
    let held = std::fs::OpenOptions::new()
        .access_mode(GENERIC_READ.0 | DELETE.0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(&copy)?;
    let handle = HANDLE(held.as_raw_handle());
    // SAFETY: the handle is open.
    unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }?;
    Command::new(&copy)
        .arg(CLEAR)
        .arg(std::process::id().to_string())
        .arg(folder())
        .current_dir(std::env::temp_dir())
        .spawn()?;
    Ok(())
}

/// Removes the files of the app that was in `folder`, once `process` ended.
fn clear(process: Option<OsString>, folder: Option<OsString>) -> ! {
    let process = process.and_then(|it| it.to_str()?.parse().ok());
    if let (Some(process), Some(folder)) = (process, folder) {
        wait_for(process);
        let app = Path::new(&folder).join(PROGRAM);
        // The web pages' own processes take a moment longer to end.
        let patience = Duration::from_secs(10);
        for it in leftovers(&app).iter().chain([&app, &app_folder()]) {
            let _ = os::fs::remove_patiently(it, patience);
        }
        // Whatever else somebody put there keeps it.
        let _ = std::fs::remove_dir(folder);
    }
    // This program's file cannot go while it runs, and goes when the handle it
    // was started with is closed for the last time. A program of the system's
    // that ends by itself a moment after this one has it until then.
    let _ = Command::new("ping.exe")
        .args(["-n", "3", "127.0.0.1"])
        .stdout(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn();
    std::process::exit(0)
}

fn tell(heading: &str, line: &str) {
    let words = HSTRING::from(format!("{heading}\n\n{line}"));
    // SAFETY: plain strings that outlast the call.
    unsafe { MessageBoxW(None, &words, &HSTRING::from(NAME), MB_OK | MB_ICONWARNING) };
}

type AskIndirect =
    unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

/// Asks before something is done, with a box to tick where there is a `tick`.
/// None where the person thinks better of it, else whether it is ticked.
fn asked(heading: &str, line: &str, tick: Option<&str>, does: &str) -> Option<bool> {
    const DOES: i32 = 100;
    let words = [NAME, heading, line, tick.unwrap_or_default(), does].map(HSTRING::from);
    let [name, heading, line, tick, does] = words.each_ref().map(|it| PCWSTR(it.as_ptr()));
    let buttons = [TASKDIALOG_BUTTON {
        nButtonID: DOES,
        pszButtonText: does,
    }];
    let how = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_SIZE_TO_CONTENT | TDF_POSITION_RELATIVE_TO_WINDOW,
        dwCommonButtons: TDCBF_CANCEL_BUTTON,
        pszWindowTitle: name,
        Anonymous1: TASKDIALOGCONFIG_0::default(),
        pszMainInstruction: heading,
        pszContent: line,
        cButtons: 1,
        pButtons: buttons.as_ptr(),
        // SAFETY: only reads whether there are words.
        pszVerificationText: match unsafe { tick.is_empty() } {
            true => PCWSTR::null(),
            false => tick,
        },
        ..Default::default()
    };
    let (mut pressed, mut ticked) = (0, BOOL(0));
    // Looked for by name: only a program whose manifest asks for the system's
    // newer controls has it, and one linked to it without would not start.
    // SAFETY: the function's own signature; what it reads and writes outlasts
    // the call.
    unsafe {
        let controls = LoadLibraryW(w!("comctl32.dll")).ok()?;
        let ask = GetProcAddress(controls, s!("TaskDialogIndirect"))?;
        let ask: AskIndirect = std::mem::transmute(ask);
        ask(&how, &mut pressed, std::ptr::null_mut(), &mut ticked)
            .ok()
            .ok()?;
    }
    (pressed == DOES).then_some(ticked.as_bool())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What an update does to the app that is running, and what is there for
    /// a person who opens it at any moment of that.
    #[test]
    fn a_program_is_replaced_while_it_runs() {
        let folder = std::env::temp_dir().join(format!("amux place é {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let app = folder.join(PROGRAM);
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        std::fs::write(&app, std::fs::read(system.join("ping.exe")).unwrap()).unwrap();
        let mut runs = Command::new(&app)
            .args(["-n", "60", "127.0.0.1"])
            .stdout(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .unwrap();
        make_way(&app).unwrap();
        os::fs::write_durably(&app, b"newer").unwrap();
        // The old one still runs under its other name, so a third needs one
        // more.
        make_way(&app).unwrap();
        let staged = folder.join("staged");
        std::fs::write(&staged, b"newest").unwrap();
        os::fs::rename_patiently(&staged, &app).unwrap();
        assert_eq!(std::fs::read(&app).unwrap(), b"newest");
        assert!(runs.try_wait().unwrap().is_none(), "it went on running");
        assert_eq!(leftovers(&app).len(), 2);
        runs.kill().unwrap();
        runs.wait().unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
    }
}

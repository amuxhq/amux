//! What differs on the Mac.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};

use app_driver::Chip;
use block2::RcBlock;
use desk_ui::Editor;
use gui::window::Life;
#[cfg(feature = "unseen")]
pub use gui_mac::unseen;
pub use gui_mac::{Window, log, now, page, quit, video, wake, wake_in};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{
    AllocAnyThread as _, DefinedClass as _, MainThreadMarker, class, define_class, msg_send,
};
use objc2_app_kit::{
    NSApplication, NSModalResponse, NSModalResponseOK, NSOpenPanel, NSSavePanel,
    NSSharingServicePicker, NSWorkspace, NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{
    NSArray, NSBundle, NSCurrentLocaleDidChangeNotification, NSDateFormatter, NSDictionary,
    NSDistributedNotificationCenter, NSError, NSFileManager, NSFileManagerItemReplacementOptions,
    NSLocale, NSNotification, NSNotificationCenter, NSPoint, NSRect, NSRectEdge, NSSize, NSString,
    NSURL, NSURLQuarantinePropertiesKey, ns_string,
};
use objc2_metric_kit::{MXDiagnosticPayload, MXMetricManager, MXMetricManagerSubscriber};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
    UNNotificationDefaultActionIdentifier, UNNotificationPresentationOptions,
    UNNotificationRequest, UNNotificationResponse, UNNotificationSound, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};

use crate::reach::Pick;

/// Dark or light, whatever the person has the Mac in.
#[cfg(feature = "unseen")]
pub fn wear(dark: bool) {
    use objc2_app_kit::{NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua};
    let mtm = MainThreadMarker::new().expect("asked on the first thread");
    let name = unsafe {
        match dark {
            true => NSAppearanceNameDarkAqua,
            false => NSAppearanceNameAqua,
        }
    };
    let look = NSAppearance::appearanceNamed(name);
    NSApplication::sharedApplication(mtm).setAppearance(look.as_deref());
}

/// Closing its window leaves the app running, as the Mac's do.
pub const STAYS: bool = true;

/// The settings are under the system's own title bar, as every app's are.
pub const SETTINGS_ROW: Option<f32> = None;

/// Said by the system as the screen locks and unlocks.
static LOCKED: AtomicBool = AtomicBool::new(false);

pub fn run(app: Rc<dyn Life>) -> ! {
    follow_lock();
    gui_mac::run(app)
}

/// The system asks about the network itself, and amux asks it nothing.
pub fn keeps_nearby_out(_: bool) -> bool {
    false
}

/// Whether the person has the time written as "3:04 PM" rather than "15:04".
pub fn halves() -> bool {
    static HALVES: OnceLock<AtomicBool> = OnceLock::new();
    fn read() -> bool {
        let (hour, locale) = (ns_string!("j"), NSLocale::currentLocale());
        let written =
            NSDateFormatter::dateFormatFromTemplate_options_locale(hour, 0, Some(&locale));
        written.is_some_and(|written| written.to_string().contains('a'))
    }
    let known = HALVES.get_or_init(|| {
        let told = RcBlock::new(|_: std::ptr::NonNull<NSNotification>| {
            if let Some(known) = HALVES.get() {
                known.store(read(), Ordering::Release);
            }
            wake();
        });
        let center = NSNotificationCenter::defaultCenter();
        // Heard for as long as the app runs.
        let _ = unsafe {
            let changed = NSCurrentLocaleDidChangeNotification;
            center.addObserverForName_object_queue_usingBlock(Some(changed), None, None, &told)
        };
        AtomicBool::new(read())
    });
    known.load(Ordering::Acquire)
}

fn follow_lock() {
    let center = NSDistributedNotificationCenter::defaultCenter();
    for (name, locked) in [
        (ns_string!("com.apple.screenIsLocked"), true),
        (ns_string!("com.apple.screenIsUnlocked"), false),
    ] {
        let told = RcBlock::new(move |_: std::ptr::NonNull<NSNotification>| {
            LOCKED.store(locked, Ordering::Release);
            wake();
        });
        // Heard for as long as the app runs.
        let _ = unsafe {
            center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &told)
        };
    }
}

pub fn locked() -> bool {
    LOCKED.load(Ordering::Acquire)
}

/// Whether amux opened the app only to tell of a device asking to pair. It is
/// taken out of what the app's own children are given.
pub fn opened_for_ask() -> bool {
    let opened = crate::given("AMUX_OPENED_FOR_ASK").is_some();
    // SAFETY: the process has one thread yet.
    unsafe { std::env::remove_var("AMUX_OPENED_FOR_ASK") };
    opened
}

/// What the app's bundle says of it, where it runs from one.
fn said_by_bundle(key: &NSString) -> Option<String> {
    let found = NSBundle::mainBundle().objectForInfoDictionaryKey(key)?;
    Some(found.downcast::<NSString>().ok()?.to_string())
}

/// As people know it. A program on its own is somebody's build of it.
pub fn name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    let find = || said_by_bundle(ns_string!("CFBundleName"));
    NAME.get_or_init(|| find().unwrap_or_else(|| "amux dev".to_owned()))
}

/// Nothing that would look older or newer than another where there is no
/// bundle.
pub fn version() -> String {
    let found = said_by_bundle(ns_string!("CFBundleShortVersionString"));
    found.unwrap_or_else(|| "0.0.0".to_owned())
}

/// The app's own folder for what it keeps: another for a development build
/// than for the app somebody has installed.
pub fn app_folder() -> PathBuf {
    let bundle = NSBundle::mainBundle().bundleIdentifier();
    let name = bundle.map_or_else(|| "sh.amux.desktop.dev".to_owned(), |it| it.to_string());
    let home = os::paths::home_dir().unwrap_or_default();
    home.join("Library/Application Support").join(name)
}

/// Fills in what the app's fonts have no sign for from the system's.
pub fn fill_in(fonts: &mut gui::text::Fonts) {
    fonts.from_system(gui_mac::Installed);
}

fn url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}

pub fn open(address: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(address)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

/// Opens a file in the app for its kind, once it is marked as what a browser
/// fetched is. It came from an agent, and the system then asks before anything
/// in it runs.
pub fn open_file(path: &Path) {
    let url = url(path);
    match quarantine(&url) {
        Ok(()) => _ = NSWorkspace::sharedWorkspace().openURL(&url),
        Err(_) => reveal(path),
    }
}

fn quarantine(file: &NSURL) -> Result<(), Retained<NSError>> {
    let marks = NSDictionary::from_slices(
        &[ns_string!("LSQuarantineType")],
        &[ns_string!("LSQuarantineTypeOtherAttachment")],
    );
    // SAFETY: a plain constant, and the dictionary it is written with.
    unsafe { file.setResourceValue_forKey_error(Some(&marks), NSURLQuarantinePropertiesKey) }
}

pub fn reveal(path: &Path) {
    let files = NSArray::from_retained_slice(&[url(path)]);
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&files);
}

const FINDER: &str = "com.apple.finder";

/// The editors people use, the likeliest first.
const EDITORS: [&str; 26] = [
    "com.todesktop.230313mzl4w4u92", // Cursor
    "com.microsoft.VSCode",
    "com.microsoft.VSCodeInsiders",
    "com.vscodium",
    "com.exafunction.windsurf",
    "com.google.antigravity",
    "dev.zed.Zed",
    "dev.zed.Zed-Preview",
    "com.sublimetext.4",
    "com.sublimetext.3",
    "com.panic.Nova",
    "com.jetbrains.intellij",
    "com.jetbrains.intellij.ce",
    "com.jetbrains.WebStorm",
    "com.jetbrains.pycharm",
    "com.jetbrains.pycharm.ce",
    "com.jetbrains.goland",
    "com.jetbrains.rustrover",
    "com.jetbrains.CLion",
    "com.jetbrains.PhpStorm",
    "com.jetbrains.rubymine",
    "com.jetbrains.rider",
    "com.google.android.studio",
    "com.apple.dt.Xcode",
    "com.macromates.TextMate",
    "com.barebones.bbedit",
];

fn app_called(id: &str) -> Option<Retained<NSURL>> {
    NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&NSString::from_str(id))
}

/// What [`edit`] can open a folder in: the editors here, then the Finder.
pub fn editors() -> Rc<[Editor]> {
    let all = EDITORS.iter().chain([&FINDER]);
    let here = all.filter_map(|id| {
        let path = app_called(id)?.to_file_path()?;
        Some(Editor {
            id: (*id).into(),
            name: path.file_stem()?.to_string_lossy().into(),
            files: *id == FINDER,
        })
    });
    here.collect()
}

/// The app the person opens files like this one in, if it edits text: a
/// script's own app may be a terminal, which would run it. The app they edit
/// plain text in, where it does not.
fn text_editor(path: &Path) -> Option<Retained<NSURL>> {
    let workspace = NSWorkspace::sharedWorkspace();
    let plain = ns_string!("public.plain-text");
    let plain: Option<Retained<NSObject>> =
        unsafe { msg_send![class!(UTType), typeWithIdentifier: plain] };
    let plain = plain?;
    let editors: Retained<NSArray<NSURL>> =
        unsafe { msg_send![&workspace, URLsForApplicationsToOpenContentType: &*plain] };
    let own = workspace.URLForApplicationToOpenURL(&url(path));
    own.filter(|own| editors.containsObject(own))
        .or_else(|| unsafe { msg_send![&workspace, URLForApplicationToOpenContentType: &*plain] })
}

/// Opens a file or folder in the app with this id. Where that is the Finder
/// no editor is known, and a file goes to the person's own app for it.
pub fn edit(path: &Path, id: &str) {
    let workspace = NSWorkspace::sharedWorkspace();
    let editor = match id {
        FINDER if !path.is_dir() => text_editor(path),
        id => app_called(id),
    };
    match editor {
        Some(editor) => {
            workspace.openURLs_withApplicationAtURL_configuration_completionHandler(
                &NSArray::from_retained_slice(&[url(path)]),
                &editor,
                &NSWorkspaceOpenConfiguration::configuration(),
                None,
            );
        }
        None => reveal(path),
    }
}

/// The system's list of ways to send it, in the middle of the window.
pub fn share(path: &Path) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let window = NSApplication::sharedApplication(mtm).keyWindow();
    let Some(view) = window.and_then(|window| window.contentView()) else {
        return;
    };
    let files =
        NSArray::from_retained_slice(&[Retained::into_super(Retained::into_super(url(path)))]);
    let picker =
        unsafe { NSSharingServicePicker::initWithItems(NSSharingServicePicker::alloc(), &files) };
    let whole = view.bounds().size;
    let middle = NSPoint::new(whole.width / 2.0, whole.height / 2.0);
    let at = NSRect::new(middle, NSSize::new(1.0, 1.0));
    picker.showRelativeToRect_ofView_preferredEdge(at, &view, NSRectEdge::MinY);
}

/// Asks where a file called this is to be saved. One already there the
/// person agrees to replace.
pub fn ask_where(name: &str, answer: Box<dyn FnOnce(Option<PathBuf>) + Send>) {
    let mtm = MainThreadMarker::new().expect("asked on the first thread");
    let panel = NSSavePanel::savePanel(mtm);
    panel.setNameFieldStringValue(&NSString::from_str(name));
    let asked = panel.clone();
    over_window(&panel, mtm, move |said| {
        let picked = said.then(|| asked.URL()).flatten();
        answer(picked.and_then(|url| path_of(&url)));
    });
}

pub fn ask_which(what: Pick, answer: Box<dyn FnOnce(Vec<PathBuf>) + Send>) {
    let mtm = MainThreadMarker::new().expect("asked on the first thread");
    let panel = NSOpenPanel::openPanel(mtm);
    let folders = what == Pick::Folders;
    panel.setCanChooseDirectories(folders);
    panel.setCanChooseFiles(!folders);
    panel.setAllowsMultipleSelection(true);
    if what != Pick::Files {
        panel.setPrompt(Some(ns_string!("Add")));
    }
    if let Pick::HiddenToo(folder) = &what {
        let folder = NSString::from_str(&folder.to_string_lossy());
        panel.setDirectoryURL(Some(&NSURL::fileURLWithPath(&folder)));
        panel.setShowsHiddenFiles(true);
    }
    let asked = panel.clone();
    over_window(&panel, mtm, move |said| {
        let picked = if said {
            asked.URLs().to_vec()
        } else {
            Vec::new()
        };
        answer(picked.iter().filter_map(|url| path_of(url)).collect());
    });
}

fn path_of(url: &NSURL) -> Option<PathBuf> {
    url.path().map(|path| PathBuf::from(path.to_string()))
}

fn over_window(panel: &NSSavePanel, mtm: MainThreadMarker, said: impl FnOnce(bool) + 'static) {
    let said = RefCell::new(Some(said));
    let done = RcBlock::new(move |response: NSModalResponse| {
        if let Some(said) = said.take() {
            said(response == NSModalResponseOK);
        }
    });
    match NSApplication::sharedApplication(mtm).keyWindow() {
        Some(window) => panel.beginSheetModalForWindow_completionHandler(&window, &done),
        None => panel.beginWithCompletionHandler(&done),
    }
}

/// The person puts it in its place.
pub fn begin() {}

/// A newer app in the place of this one that this one did not put there: the
/// Finder replaces no app that is open.
pub fn newer_in_place() -> Option<String> {
    None
}

pub fn guard() -> Option<(Arc<dyn Chip>, &'static str)> {
    let enclave = guard_apple::Enclave::of_this_app();
    let folder = enclave.folder();
    Some((Arc::new(enclave), folder))
}

/// Whether this copy of the app is one a newer can take the place of: not one
/// run from its disk image, nor from where the system moved what a browser
/// fetched, nor a program on its own.
pub fn replaceable() -> bool {
    let bundle = PathBuf::from(NSBundle::mainBundle().bundlePath().to_string());
    let Some(folder) = bundle.parent().and_then(Path::to_str) else {
        return false;
    };
    bundle.extension().is_some_and(|it| it == "app")
        && !folder.contains("/AppTranslocation/")
        && NSFileManager::defaultManager().isWritableFileAtPath(&NSString::from_str(folder))
}

/// Puts a newer app where this one is.
pub fn put_in_place(newer: &Path) -> Result<(), String> {
    replace(&NSBundle::mainBundle().bundleURL(), &url(newer))
}

fn replace(app: &NSURL, newer: &NSURL) -> Result<(), String> {
    let files = NSFileManager::defaultManager();
    let replaced = files
        .replaceItemAtURL_withItemAtURL_backupItemName_options_resultingItemURL_error(
            app,
            newer,
            None,
            NSFileManagerItemReplacementOptions::empty(),
            None,
        );
    replaced.map_err(|error| error.localizedDescription().to_string())
}

/// Opens what is in the place of this app once this one has gone, on the same
/// amux. `quietly`, it opens behind the app in front.
pub fn open_again(quietly: bool) {
    const AGAIN: &str = r#"pid=$1; app=$2; shift 2; while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done; exec /usr/bin/open "$@" "$app""#;
    let mut again = Command::new("/bin/sh");
    let bundle = NSBundle::mainBundle().bundlePath().to_string();
    again.args([
        "-c",
        AGAIN,
        "again",
        &std::process::id().to_string(),
        &bundle,
    ]);
    if let Some(config) = crate::given("AMUX_CONFIG") {
        again.args(["--env", &format!("AMUX_CONFIG={config}")]);
    }
    if quietly {
        again.arg("-g");
    }
    if let Err(error) = again.spawn() {
        log(&format!("could not start again: {error}"));
    }
}

/// Has `tell` called, from any thread, with each crash of this app's the
/// system wrote down and has not told of before.
pub fn follow_crashes(tell: impl Fn(Vec<u8>) + Send + Sync + 'static) {
    let follower = CrashFollower::alloc().set_ivars(Box::new(tell));
    let follower: Retained<CrashFollower> = unsafe { msg_send![super(follower), init] };
    let follower = ProtocolObject::from_retained(follower);
    unsafe { MXMetricManager::sharedManager().addSubscriber(&follower) };
    // Told for as long as the app runs.
    std::mem::forget(follower);
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "AmuxCrashFollower"]
    #[ivars = Box<dyn Fn(Vec<u8>) + Send + Sync>]
    struct CrashFollower;

    unsafe impl NSObjectProtocol for CrashFollower {}

    unsafe impl MXMetricManagerSubscriber for CrashFollower {
        #[unsafe(method(didReceiveDiagnosticPayloads:))]
        fn received(&self, payloads: &NSArray<MXDiagnosticPayload>) {
            let crashes = payloads.iter().filter_map(|it| unsafe { it.crashDiagnostics() });
            for crash in crashes.flat_map(|it| it.to_vec()) {
                self.ivars()(unsafe { crash.JSONRepresentation() }.to_vec());
            }
        }
    }
);

/// The system's list of notifications. A program that is not an app, run on
/// its own, has none.
fn center() -> Option<Retained<UNUserNotificationCenter>> {
    NSBundle::mainBundle().bundleIdentifier()?;
    Some(UNUserNotificationCenter::currentNotificationCenter())
}

/// The system asks the person only the first time, ever.
pub fn ask_to_notify() {
    let Some(center) = center() else { return };
    let done = RcBlock::new(|_, _: *mut NSError| {});
    let what = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound;
    center.requestAuthorizationWithOptions_completionHandler(what, &done);
}

/// Notices put up outside the app.
pub struct Notices {
    clicked: Receiver<String>,
    /// The system holds it only weakly.
    delegate: Retained<Clicks>,
}

impl Notices {
    pub fn new() -> Self {
        let (tell, clicked) = channel();
        let delegate = Clicks::alloc().set_ivars(tell);
        let delegate: Retained<Clicks> = unsafe { msg_send![super(delegate), init] };
        // Set as the app starts: a click may be what started it.
        if let Some(center) = center() {
            center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        }
        Self { clicked, delegate }
    }

    pub fn post(&self, id: &str, heading: &str, line: &str) {
        let _ = &self.delegate;
        let Some(center) = center() else { return };
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(heading));
        content.setBody(&NSString::from_str(line));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(id),
            &content,
            None,
        );
        // Not allowed, most often, when it fails: the app shows the ask too.
        center.addNotificationRequest_withCompletionHandler(&request, None);
    }

    pub fn take_back(&self, id: &str) {
        let Some(center) = center() else { return };
        let ids = NSArray::from_retained_slice(&[NSString::from_str(id)]);
        center.removePendingNotificationRequestsWithIdentifiers(&ids);
        center.removeDeliveredNotificationsWithIdentifiers(&ids);
    }

    /// The next notice the person clicked.
    pub fn clicked(&self) -> Option<String> {
        self.clicked.try_recv().ok()
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "AmuxNoticeClicks"]
    #[ivars = Sender<String>]
    struct Clicks;

    unsafe impl NSObjectProtocol for Clicks {}

    unsafe impl UNUserNotificationCenterDelegate for Clicks {
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn received(
            &self,
            _: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &block2::DynBlock<dyn Fn()>,
        ) {
            let action = response.actionIdentifier();
            if &*action == unsafe { UNNotificationDefaultActionIdentifier } {
                let id = response.notification().request().identifier();
                let _ = self.ivars().send(id.to_string());
                wake();
            }
            done.call(());
        }

        // One is posted only for what the window in front doesn't show.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn presents(
            &self,
            _: &UNUserNotificationCenter,
            _: &UNNotification,
            done: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            done.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }
    }
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_app_takes_the_place_of_this_one_whole() {
        let here = std::env::temp_dir().join(format!("amux-replaced-{}", std::process::id()));
        let (app, newer) = (here.join("Amux.app"), here.join("Updates/Amux.app"));
        for (bundle, only) in [(&app, "old"), (&newer, "new")] {
            std::fs::create_dir_all(bundle.join("Contents")).unwrap();
            std::fs::write(bundle.join("Contents").join(only), only).unwrap();
        }
        replace(&url(&app), &url(&newer)).unwrap();
        let left = std::fs::read_dir(app.join("Contents")).unwrap();
        let left: Vec<_> = left.map(|it| it.unwrap().file_name()).collect();
        assert_eq!(left, ["new"]);
        assert!(!newer.exists());
        std::fs::remove_dir_all(&here).unwrap();
    }

    #[test]
    fn a_file_an_agent_sent_is_marked_so_that_nothing_in_it_runs_unasked() {
        let name = format!("amux-marked-{}.terminal", std::process::id());
        let file = std::env::temp_dir().join(name);
        std::fs::write(&file, "words").unwrap();
        quarantine(&url(&file)).unwrap();
        let mut read = Command::new("/usr/bin/xattr");
        read.args(["-p", "com.apple.quarantine"]).arg(&file);
        let read = read.output().unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(read.status.success(), "{read:?}");
    }

    #[test]
    fn a_video_is_shown_upright_by_a_frame_that_has_a_picture() {
        // Three seconds of red, 96 by 64, filmed with the camera on its side.
        let turned = crate::film::still(include_bytes!("film/turned.mov"), "mov", 840).unwrap();
        assert_eq!((turned.pixels.width, turned.pixels.height), (64, 96));
        assert_eq!(turned.seconds.round(), 3.0);
        // The same after a second and a half of nothing.
        let late = crate::film::still(include_bytes!("film/late.mp4"), "mp4", 840).unwrap();
        assert_eq!((late.pixels.width, late.pixels.height), (96, 64));
        let gui::paint::Data::Colour(colours) = &late.pixels.data else {
            panic!("in colour");
        };
        assert!(colours[0] > 200 && colours[1] < 60, "{:?}", &colours[..4]);
        assert_eq!(crate::film::still(b"no video", "mp4", 840), None);
    }

    #[test]
    fn a_script_opens_in_an_app_that_edits_it_and_none_that_runs_it() {
        let script = std::env::temp_dir().join(format!("{}.command", std::process::id()));
        std::fs::write(&script, "true").expect("it is written");
        let editor = text_editor(&script).and_then(|app| app.to_file_path());
        std::fs::remove_file(&script).expect("it is removed");
        let editor = editor.expect("every Mac has one");
        assert_ne!(editor.file_name(), Some("Terminal.app".as_ref()));
    }
}

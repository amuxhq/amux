//! Web pages. The app makes one and says where it goes, by a number of its
//! own; a frame with that number in it says where it shows
//! ([`gui::paint::PagePlace`]). A page no frame names is kept as it stands.
//!
//! A page is drawn by WebView2 into a visual among ours, so what covers it is
//! drawn over it and takes its presses. It has no window of its own: what the
//! pointer does over it is handed on.
//!
//! A page of another device's is sent through that device's proxy and never
//! falls back to this one ([`page_proxy`]). There is no page before the
//! browser was seen to keep to that: its arguments can be undone from
//! outside the app, with no error.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use gui::geom::Point;
use gui::paint::{Frame, Layer, PagePlace};
use gui::window::{Input, KeyPress, Keyboard, MenuItem};
pub use page_proxy::Proxy;
use page_proxy::{CHECK, Front, Rules};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::{E_FAIL, HWND, POINT, RECT, WPARAM};
use windows::Win32::System::Com::{IDataObject, IStream};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_NONE};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, Result};

use crate::stage::PageVisual;
use crate::window::Inner;
use crate::{app, keys};

/// How a page is made.
pub struct NewPage {
    /// What its sites are remembered under, the same for pages that share
    /// their sign-ins; nothing is remembered without one.
    pub remembered: Option<[u8; 16]>,
    pub proxy: Option<Proxy>,
    /// Whether it may reach servers on this device by a literal loopback
    /// address, which no proxy is asked for.
    pub this_device: bool,
    /// The scheme whose addresses the app answers itself ([`Said::Asks`]).
    pub answered: Option<&'static str>,
    /// Whether the page may go to an address by itself. One it may not is
    /// told ([`Said::Went`]) and goes nowhere.
    pub may_go: Rc<dyn Fn(&str) -> bool>,
    pub said: Rc<dyn Fn(Said)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Go {
    To(String),
    Again,
    Back,
    Forward,
}

/// What a page tells of itself.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Stands(Standing),
    Started,
    Loaded,
    Failed {
        address: Option<String>,
        why: String,
    },
    /// Its load was replaced by another or stopped, which is no failure.
    GaveUp,
    /// The process that ran it ended.
    Died,
    /// It wanted to go where it may not; by sending a form, or a link.
    Went {
        address: String,
        form: bool,
    },
    /// It called an address that is this device, and was refused.
    CalledThisDevice {
        host: String,
    },
    /// It wants something under the scheme the app answers for: [`answer`]
    /// with the number.
    Asks {
        request: u64,
        address: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Standing {
    pub address: String,
    pub loading: bool,
    /// How much of the load is done, to 1.
    pub progress: f32,
    pub back: bool,
    pub forward: bool,
}

pub enum Answer {
    Found { mime: String, bytes: Vec<u8> },
    Missing,
}

/// A browser: a process with its folder and its proxy, for the pages that
/// share what their sites remember. A page that may reach this device and
/// one that may not never share one, nor anything remembered. It is here until
/// the process has ended, which is some time after its last page closed.
struct Browser {
    remembered: Option<[u8; 16]>,
    this_device: bool,
    answered: Option<&'static str>,
    folder: PathBuf,
    front: Front,
    made: RefCell<Option<ICoreWebView2Environment5>>,
    checked: Cell<Check>,
    /// Its process runs, or is being started.
    runs: Cell<bool>,
    /// Who waits for the folder to be removed.
    forgotten: RefCell<Vec<Told>>,
}

/// Hears whether a folder was removed.
type Told = Box<dyn Fn(bool)>;

/// Whether this process of the browser was seen to go by its proxy.
#[derive(Clone, Copy, PartialEq)]
enum Check {
    /// Its pages are made once it was.
    Waits,
    Passed,
    /// Its pages were told why there will be none. One that is to go
    /// somewhere has it tried again.
    Failed,
}

struct Page {
    number: u64,
    browser: Rc<Browser>,
    how: NewPage,
    visual: PageVisual,
    view: RefCell<Option<View>>,
    /// Where it goes once it may.
    waiting: RefCell<Option<Go>>,
    standing: RefCell<Standing>,
    /// The system's number for the load that the standing is of. One it
    /// replaced is still heard of after.
    load: Cell<u64>,
    /// The window it is in, and where; hidden, it is in none.
    at: Cell<Option<(HWND, PagePlace)>>,
}

#[derive(Clone)]
struct View {
    web: ICoreWebView2,
    controller: ICoreWebView2Controller,
    composed: ICoreWebView2CompositionController3,
}

struct Asked {
    page: u64,
    args: ICoreWebView2WebResourceRequestedEventArgs,
    deferral: ICoreWebView2Deferral,
}

#[derive(Default)]
struct Pages {
    open: RefCell<HashMap<u64, Rc<Page>>>,
    browsers: RefCell<Vec<Rc<Browser>>>,
    asked: RefCell<HashMap<u64, Asked>>,
    numbered: Cell<u64>,
    /// Folders being removed, on threads of their own.
    removing: RefCell<Vec<(Receiver<bool>, Vec<Told>)>>,
    /// The page the pointer is over.
    over: Cell<Option<u64>>,
}

thread_local! {
    /// Never let go of, as with all the app keeps on its thread: a browser
    /// let go of as the process ends waits for threads that are gone.
    static PAGES: &'static Pages = Box::leak(Box::default());
}

fn page(number: u64) -> Option<Rc<Page>> {
    PAGES.with(|pages| pages.open.borrow().get(&number).cloned())
}

fn view(number: u64) -> Option<View> {
    page(number)?.view.borrow().clone()
}

fn all() -> Vec<Rc<Page>> {
    PAGES.with(|pages| pages.open.borrow().values().cloned().collect())
}

fn next_number() -> u64 {
    PAGES.with(|pages| {
        pages.numbered.set(pages.numbered.get() + 1);
        pages.numbered.get()
    })
}

/// Where browsers keep what sites remember.
fn folders() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    local.join(app::name()).join("Pages")
}

const UNKEPT: &str = "unkept-";

fn folder(remembered: Option<[u8; 16]>, this_device: bool) -> PathBuf {
    folders().join(match remembered {
        Some(id) => {
            let id: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
            id + if this_device { "-here" } else { "" }
        }
        None => format!("{UNKEPT}{}-{}", std::process::id(), next_number()),
    })
}

/// Removes what browsers of earlier runs left that remember nothing. One
/// still in use cannot be removed, and is not.
fn tidy() {
    let Ok(all) = std::fs::read_dir(folders()) else {
        return;
    };
    for entry in all.flatten() {
        if entry.file_name().to_string_lossy().starts_with(UNKEPT) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

pub fn open(number: u64, how: NewPage) {
    let visual = app::here_do(|here| here.stage.page()).expect("the desktop is composed");
    let known = how
        .remembered
        .and_then(|it| browser_of(it, how.this_device));
    let browser = match known {
        Some(browser) => {
            if let Some(through) = &how.proxy {
                browser.front.proxy(through.clone());
            }
            browser
        }
        None => {
            if PAGES.with(|pages| pages.browsers.borrow().is_empty()) {
                tidy();
            }
            let rules = Rules {
                proxy: how.proxy.clone(),
                this_device: how.this_device,
            };
            let made = Rc::new(Browser {
                remembered: how.remembered,
                this_device: how.this_device,
                answered: how.answered,
                folder: folder(how.remembered, how.this_device),
                front: Front::new(rules, app::wake_pages)
                    .expect("this machine has a port to spare"),
                made: RefCell::default(),
                checked: Cell::new(Check::Failed),
                runs: Cell::default(),
                forgotten: RefCell::default(),
            });
            PAGES.with(|pages| pages.browsers.borrow_mut().push(made.clone()));
            made
        }
    };
    let page = Rc::new(Page {
        number,
        browser: browser.clone(),
        how,
        visual,
        view: RefCell::default(),
        waiting: RefCell::default(),
        standing: RefCell::default(),
        load: Cell::default(),
        at: Cell::default(),
    });
    PAGES.with(|pages| pages.open.borrow_mut().insert(number, page.clone()));
    match browser.checked.get() {
        Check::Waits => {}
        Check::Passed => page.make(),
        Check::Failed => browser.start(),
    }
}

fn browser_of(remembered: [u8; 16], this_device: bool) -> Option<Rc<Browser>> {
    PAGES.with(|pages| {
        let browsers = pages.browsers.borrow();
        let mut all = browsers.iter();
        all.find(|it| it.remembered == Some(remembered) && it.this_device == this_device)
            .cloned()
    })
}

/// Lets a page go, and all it holds but what its sites remember.
pub fn close(number: u64) {
    let Some(page) = PAGES.with(|pages| pages.open.borrow_mut().remove(&number)) else {
        return;
    };
    if let Some(view) = page.view.take() {
        // SAFETY: our own page; nothing of it is used after.
        let _ = unsafe { view.controller.Close() };
    }
    PAGES.with(|pages| {
        pages.asked.borrow_mut().retain(|_, it| it.page != number);
        if pages.over.get() == Some(number) {
            pages.over.set(None);
        }
    });
    if page.browser.pages().is_empty() {
        page.browser.left();
    }
}

pub(crate) fn close_all() {
    for page in all() {
        close(page.number);
    }
}

pub fn go(number: u64, to: Go) {
    let Some(page) = page(number) else { return };
    if page.view.borrow().is_some() {
        return page.go(to);
    }
    *page.waiting.borrow_mut() = Some(to);
    if page.browser.checked.get() == Check::Failed {
        page.browser.start();
    }
}

/// Sends a page's names through this proxy from now on, and those of the
/// pages that share its sign-ins.
pub fn proxy(number: u64, through: Proxy) {
    if let Some(page) = page(number) {
        page.browser.front.proxy(through);
    }
}

/// Answers what a page asked for with [`Said::Asks`].
pub fn answer(request: u64, with: Answer) {
    let asked = PAGES.with(|pages| pages.asked.borrow_mut().remove(&request));
    let Some(asked) = asked else { return };
    let Some(page) = page(asked.page) else { return };
    let made = page.browser.made.borrow().clone();
    let Some(browser) = made else { return };
    let (status, why, mime, bytes) = match with {
        Answer::Found { mime, bytes } => (200, "OK", mime, bytes),
        Answer::Missing => (
            404,
            "Not Found",
            "text/plain; charset=utf-8".into(),
            b"Not found".to_vec(),
        ),
    };
    // SAFETY: the stream holds a copy of the bytes.
    let _ = unsafe {
        let body: Option<IStream> = SHCreateMemStream(Some(&bytes));
        let headers = HSTRING::from(format!("Content-Type: {mime}"));
        browser
            .CreateWebResourceResponse(body.as_ref(), status, &HSTRING::from(why), &headers)
            .and_then(|response| asked.args.SetResponse(&response))
            .and_then(|()| asked.deferral.Complete())
    };
}

/// Removes what sites were remembered under one name. `done` hears whether
/// it went: what an open page still uses does not.
pub fn forget(remembered: [u8; 16], done: impl Fn(bool) + 'static) {
    let both = [true, false].map(|it| (browser_of(remembered, it), folder(Some(remembered), it)));
    let is_used = |it: &Rc<Browser>| !it.pages().is_empty();
    if both.iter().any(|(it, _)| it.as_ref().is_some_and(is_used)) {
        return done(false);
    }
    let (left, went) = (Cell::new(both.len()), Cell::new(true));
    let told = Rc::new(move |this_went: bool| {
        left.set(left.get() - 1);
        went.set(went.get() && this_went);
        if left.get() == 0 {
            done(went.get());
        }
    });
    for (leaving, folder) in both {
        let told = told.clone();
        let told: Told = Box::new(move |went| told(went));
        match leaving {
            Some(leaving) => leaving.forgotten.borrow_mut().push(told),
            None => remove(folder, vec![told]),
        }
    }
}

/// Removes a folder no browser uses. It has many files.
fn remove(folder: PathBuf, told: Vec<Told>) {
    let (tell, hears) = channel();
    let removes = move || {
        let _ = tell.send(!folder.exists() || std::fs::remove_dir_all(folder).is_ok());
        app::wake_pages();
    };
    // With no thread to be had, the channel's end is the answer.
    let _ = std::thread::Builder::new().spawn(removes);
    PAGES.with(|pages| pages.removing.borrow_mut().push((hears, told)));
}

/// What other threads have to tell, on the app's.
pub(crate) fn news() {
    let browsers = PAGES.with(|pages| pages.browsers.borrow().clone());
    for browser in browsers {
        for host in browser.front.called() {
            // Which of the pages that share a browser it was is not known.
            for page in browser.pages() {
                page.say(Said::CalledThisDevice { host: host.clone() });
            }
        }
    }
    for (hears, told) in PAGES.with(|pages| pages.removing.take()) {
        let went = match hears.try_recv() {
            Err(TryRecvError::Empty) => {
                PAGES.with(|pages| pages.removing.borrow_mut().push((hears, told)));
                continue;
            }
            Ok(went) => went,
            Err(TryRecvError::Disconnected) => false,
        };
        told.iter().for_each(|told| told(went));
    }
}

/// Takes text a WebView2 call hands out.
fn text(get: impl FnOnce(*mut PWSTR) -> Result<()>) -> String {
    let mut text = PWSTR::null();
    match get(&mut text) {
        Ok(()) => take_pwstr(text),
        Err(_) => String::new(),
    }
}

fn flag(get: impl FnOnce(*mut BOOL) -> Result<()>) -> bool {
    let mut value = BOOL(0);
    get(&mut value).is_ok() && value.as_bool()
}

impl Browser {
    fn pages(self: &Rc<Self>) -> Vec<Rc<Page>> {
        let mut all = all();
        all.retain(|page| Rc::ptr_eq(&page.browser, self));
        all
    }

    /// Starts it, and makes its pages once it was checked. All of them hear
    /// why if it cannot be.
    fn start(self: &Rc<Self>) {
        self.checked.set(Check::Waits);
        let known = self.made.borrow().clone();
        let started = match known {
            Some(made) => self.check(&made),
            None => self.make(),
        };
        if let Err(error) = started {
            self.failed(&error.message());
        }
    }

    fn failed(self: &Rc<Self>, why: &str) {
        self.checked.set(Check::Failed);
        for page in self.pages() {
            page.failed(None, why);
        }
    }

    /// Its last page closed.
    fn left(self: &Rc<Self>) {
        // A page opened from here on is made by the process after this one.
        self.checked.set(Check::Waits);
        if !self.runs.get() {
            self.gone();
        }
    }

    /// Its process ended, by itself after the last page or for another
    /// reason before.
    fn ended(self: &Rc<Self>) {
        self.runs.set(false);
        let pages = self.pages();
        if pages.is_empty() {
            return self.gone();
        }
        for told in self.forgotten.take() {
            told(false);
        }
        for page in &pages {
            if page.view.take().is_some() {
                page.say(Said::Died);
            }
        }
        self.start();
    }

    fn gone(self: &Rc<Self>) {
        let is_other = |it: &Rc<Self>| !Rc::ptr_eq(it, self);
        PAGES.with(|pages| pages.browsers.borrow_mut().retain(is_other));
        let told = self.forgotten.take();
        if self.remembered.is_none() || !told.is_empty() {
            remove(self.folder.clone(), told);
        }
    }

    fn make(self: &Rc<Self>) -> Result<()> {
        let options = CoreWebView2EnvironmentOptions::default();
        // `<-loopback>` takes back the exception browsers make of themselves
        // for names of this machine's. The last one is for WebRTC, which
        // would send its packets past any proxy.
        let arguments = format!(
            "--proxy-server=socks5://127.0.0.1:{} --proxy-bypass-list=<-loopback> \
             --webrtc-ip-handling-policy=disable_non_proxied_udp",
            self.front.port
        );
        // SAFETY: options of our own, set before anything reads them.
        unsafe {
            options.set_additional_browser_arguments(arguments);
            if let Some(scheme) = self.answered {
                let scheme = CoreWebView2CustomSchemeRegistration::new(scheme.into());
                scheme.set_treat_as_secure(true);
                scheme.set_has_authority_component(true);
                options.set_scheme_registrations(vec![Some(scheme.into())]);
            }
        }
        let options: ICoreWebView2EnvironmentOptions = options.into();
        let browser = self.clone();
        let done = move |error: Result<()>, made: Option<ICoreWebView2Environment>| {
            // All its pages may have been closed meanwhile.
            if !browser.pages().is_empty() {
                let made = error.and_then(|()| browser.made(made.ok_or(E_FAIL)?));
                if let Err(error) = made {
                    browser.failed(&error.message());
                }
                app::settle();
            }
            Ok(())
        };
        let done = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(done));
        let folder = HSTRING::from(self.folder.as_path());
        // SAFETY: what is handed over is kept by the call for as long as it
        // needs it.
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, &options, &done)
        }
    }

    fn made(self: &Rc<Self>, made: ICoreWebView2Environment) -> Result<()> {
        let made: ICoreWebView2Environment5 = made.cast()?;
        let browser = Rc::downgrade(self);
        let ended = BrowserProcessExitedEventHandler::create(Box::new(move |_, _| {
            if let Some(browser) = browser.upgrade() {
                browser.ended();
                app::settle();
            }
            Ok(())
        }));
        // SAFETY: an environment of our own.
        unsafe { made.add_BrowserProcessExited(&ended, &mut 0) }?;
        *self.made.borrow_mut() = Some(made.clone());
        self.check(&made)
    }

    /// Asks for a name only a check asks for, in a view nobody sees: a page
    /// that had asked would have it to go back to.
    fn check(self: &Rc<Self>, made: &ICoreWebView2Environment5) -> Result<()> {
        let browser = self.clone();
        let done = move |error: Result<()>, made: Option<ICoreWebView2Controller>| {
            let asked = error.and_then(|()| {
                let view = made.ok_or(E_FAIL)?;
                // SAFETY: our own view; nothing of it is used after.
                browser.ask(&view).inspect_err(|_| unsafe {
                    let _ = view.Close();
                })
            });
            if let Err(error) = asked {
                browser.failed(&error.message());
                app::settle();
            }
            Ok(())
        };
        let done = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(done));
        // SAFETY: a window of ours, which outlives the view.
        unsafe { made.CreateCoreWebView2Controller(app::hub_window(), &done) }?;
        self.runs.set(true);
        Ok(())
    }

    fn ask(self: &Rc<Self>, controller: &ICoreWebView2Controller) -> Result<()> {
        let name = gui::paint::new_id() ^ u64::from(std::process::id()) << 20;
        let to = format!("http://{CHECK}{name:x}.localhost:{}/", self.front.port);
        let (browser, view) = (self.clone(), controller.clone());
        let done = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
            browser.was_checked();
            app::settle();
            // SAFETY: our own view; nothing of it is used after.
            unsafe { view.Close() }
        }));
        // SAFETY: calls on a view of our own.
        unsafe {
            controller.SetIsVisible(false)?;
            let web = controller.CoreWebView2()?;
            web.add_NavigationCompleted(&done, &mut 0)?;
            web.Navigate(&HSTRING::from(to))
        }
    }

    fn was_checked(self: &Rc<Self>) {
        let pages = self.pages();
        if pages.is_empty() {
            return;
        }
        if !self.front.checked() {
            return self.failed(
                "Something on this PC changes how web pages are opened, so amux can’t keep this \
                 one to its device.",
            );
        }
        self.checked.set(Check::Passed);
        for page in pages {
            page.make();
        }
    }
}

impl Page {
    fn say(&self, said: Said) {
        (self.how.said)(said);
    }

    fn failed(&self, address: Option<String>, why: &str) {
        (self.how.said)(Said::Failed {
            address,
            why: why.trim_end().to_owned(),
        });
    }

    fn make(self: &Rc<Self>) {
        let number = self.number;
        let done = move |error: Result<()>, made: Option<ICoreWebView2CompositionController>| {
            let Some(page) = page(number) else {
                // It was closed meanwhile.
                if let Some(made) = made {
                    let made: ICoreWebView2Controller = made.cast()?;
                    // SAFETY: our own view, which nothing uses.
                    unsafe { made.Close() }?;
                }
                return Ok(());
            };
            let made = error.and_then(|()| page.made(made.ok_or(E_FAIL)?));
            if let Err(error) = made {
                page.failed(None, &error.message());
            }
            app::settle();
            Ok(())
        };
        let done = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(done));
        let browser = self.browser.made.borrow().clone();
        // SAFETY: a window of ours, which outlives the page.
        let asked = browser.ok_or(E_FAIL.into()).and_then(|browser| unsafe {
            browser.CreateCoreWebView2CompositionController(app::hub_window(), &done)
        });
        if let Err(error) = asked {
            self.failed(None, &error.message());
        }
    }

    fn made(self: &Rc<Self>, composed: ICoreWebView2CompositionController) -> Result<()> {
        let controller: ICoreWebView2Controller = composed.cast()?;
        // SAFETY: calls on a view of our own, on the thread it was made on.
        let web = unsafe {
            composed.SetRootVisualTarget(&self.visual.inner)?;
            controller.SetIsVisible(false)?;
            controller.CoreWebView2()?
        };
        // The window's frame may be there already, and stand as it is.
        app::here_do(|here| here.stage.commit());
        let view = View {
            web,
            controller,
            composed: composed.cast()?,
        };
        self.watch(&view)?;
        *self.view.borrow_mut() = Some(view);
        if let Some((window, place)) = self.at.take() {
            self.stand(window, place);
        }
        if let Some(first) = self.waiting.take() {
            self.go(first);
        }
        Ok(())
    }

    fn go(&self, to: Go) {
        let Some(view) = self.view.borrow().clone() else {
            return;
        };
        // SAFETY: asks a view of our own.
        let at = text(|to| unsafe { view.web.Source(to) });
        let stood = self.standing.borrow().address.clone();
        let to = match to {
            // A view made anew after the browser died has been nowhere.
            Go::Again if at == "about:blank" && !stood.is_empty() => Go::To(stood),
            to => to,
        };
        // SAFETY: calls on a view of our own.
        let went = unsafe {
            match &to {
                Go::To(address) => view.web.Navigate(&HSTRING::from(address)),
                Go::Again => view.web.Reload(),
                Go::Back => view.web.GoBack(),
                Go::Forward => view.web.GoForward(),
            }
        };
        if let (Err(error), Go::To(address)) = (went, to) {
            self.failed(Some(address), &error.message());
        }
    }

    fn stands(&self, change: impl FnOnce(&mut Standing)) {
        let Some(view) = self.view.borrow().clone() else {
            return;
        };
        let now = {
            let mut now = self.standing.borrow().clone();
            // SAFETY: asks a view of our own.
            unsafe {
                let at = text(|to| view.web.Source(to));
                // Until its first page is there, that is where it goes.
                if at != "about:blank" {
                    now.address = at;
                }
                now.back = flag(|to| view.web.CanGoBack(to));
                now.forward = flag(|to| view.web.CanGoForward(to));
            }
            change(&mut now);
            now
        };
        if self.standing.replace(now.clone()) != now {
            self.say(Said::Stands(now));
        }
    }

    /// Hears what the view tells. The handlers know the page by its number,
    /// since the view holds them.
    fn watch(&self, view: &View) -> Result<()> {
        let number = self.number;
        let mut token = 0;
        /// Runs with the page, if it is still there, and settles after.
        fn with(number: u64, run: impl FnOnce(&Rc<Page>)) -> Result<()> {
            if let Some(page) = page(number) {
                run(&page);
                app::settle();
            }
            Ok(())
        }
        // SAFETY: calls on a view of our own; what each handler is handed is
        // good for as long as it runs.
        unsafe {
            let settings: ICoreWebView2Settings = view.web.Settings()?;
            settings.SetIsStatusBarEnabled(false)?;
            // The app says why a page did not load, in its place.
            settings.SetIsBuiltInErrorPageEnabled(false)?;

            view.web.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    with(number, |page| {
                        let address = text(|to| args.Uri(to));
                        if !(page.how.may_go)(&address) {
                            let _ = args.SetCancel(true);
                            let form = args.RequestHeaders().is_ok_and(|headers| {
                                let name = HSTRING::from("Content-Type");
                                flag(|to| headers.Contains(&name, to))
                            });
                            return page.say(Said::Went { address, form });
                        }
                        let mut load = 0;
                        let _ = args.NavigationId(&mut load);
                        page.load.set(load);
                        page.say(Said::Started);
                        page.stands(|now| {
                            (now.address, now.loading, now.progress) = (address, true, 0.1);
                        });
                    })
                })),
                &mut token,
            )?;
            view.web.add_ContentLoading(
                &ContentLoadingEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    with(number, |page| {
                        if page.is_load(|to| args.NavigationId(to)) {
                            page.stands(|now| now.progress = 0.5);
                        }
                    })
                })),
                &mut token,
            )?;
            view.web.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    with(number, |page| {
                        if page.is_load(|to| args.NavigationId(to)) {
                            page.stands(|now| (now.loading, now.progress) = (false, 1.0));
                            page.done(&args);
                        }
                    })
                })),
                &mut token,
            )?;
            view.web.add_SourceChanged(
                &SourceChangedEventHandler::create(Box::new(move |_, _| {
                    with(number, |page| page.stands(|_| {}))
                })),
                &mut token,
            )?;
            view.web.add_HistoryChanged(
                &HistoryChangedEventHandler::create(Box::new(move |_, _| {
                    with(number, |page| page.stands(|_| {}))
                })),
                &mut token,
            )?;
            // A link that opens a new window opens here; a window the page
            // opens by itself does not. One nobody answers for leaves its
            // browser running after the app has gone.
            view.web.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let _ = args.SetHandled(true);
                    if !flag(|to| args.IsUserInitiated(to)) {
                        return Ok(());
                    }
                    let address = text(|to| args.Uri(to));
                    with(number, |page| page.go(Go::To(address)))
                })),
                &mut token,
            )?;
            view.web.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_UNKNOWN_PROCESS_EXITED;
                    let _ = args.ProcessFailedKind(&mut kind);
                    // The browser sees to its own end, and the others start
                    // again by themselves.
                    if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED {
                        return with(number, |page| page.say(Said::Died));
                    }
                    Ok(())
                })),
                &mut token,
            )?;
            if app::all_windows().iter().any(|window| window.unseen) {
                let web: ICoreWebView2_4 = view.web.cast()?;
                web.add_DownloadStarting(
                    &DownloadStartingEventHandler::create(Box::new(|_, args| {
                        args.map_or(Ok(()), |args| args.SetCancel(true))
                    })),
                    &mut token,
                )?;
            }
            if let Some(scheme) = self.how.answered {
                let all = HSTRING::from(format!("{scheme}://*"));
                let any = COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL;
                #[allow(deprecated)]
                view.web.AddWebResourceRequestedFilter(&all, any)?;
                view.web.add_WebResourceRequested(
                    &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else { return Ok(()) };
                        let address = args.Request().map(|it| text(|to| it.Uri(to)))?;
                        let deferral = args.GetDeferral()?;
                        let request = next_number();
                        let asked = Asked {
                            page: number,
                            args,
                            deferral,
                        };
                        PAGES.with(|pages| pages.asked.borrow_mut().insert(request, asked));
                        with(number, |page| page.say(Said::Asks { request, address }))
                    })),
                    &mut token,
                )?;
            }

            view.composed.add_CursorChanged(
                &CursorChangedEventHandler::create(Box::new(move |_, _| with(number, |_| {}))),
                &mut token,
            )?;
            view.controller.add_GotFocus(
                &FocusChangedEventHandler::create(Box::new(move |_, _| {
                    with(number, |page| {
                        if let Some(window) = page.window() {
                            let now = window.content.wants().keyboard;
                            if now != Keyboard::Page(number) {
                                window.told(Input::PageHasKeys(number));
                            }
                        }
                    })
                })),
                &mut token,
            )?;
            view.controller.add_MoveFocusRequested(
                &MoveFocusRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut why = COREWEBVIEW2_MOVE_FOCUS_REASON_NEXT;
                    let _ = args.Reason(&mut why);
                    let _ = args.SetHandled(true);
                    let back = why == COREWEBVIEW2_MOVE_FOCUS_REASON_PREVIOUS;
                    with(number, |page| {
                        if let Some(window) = page.window() {
                            window.told(Input::LeftPage { page: number, back });
                            // With nothing else to go to, round again.
                            if window.content.wants().keyboard == Keyboard::Page(number) {
                                take_keys(number, Some(back));
                            }
                        }
                    })
                })),
                &mut token,
            )?;
            view.controller.add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let (mut kind, mut code, mut l) = (COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP, 0, 0);
                    args.KeyEventKind(&mut kind)?;
                    args.VirtualKey(&mut code)?;
                    args.KeyEventLParam(&mut l)?;
                    let down = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                        || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
                    let window = page(number).and_then(|page| page.window());
                    let (Some(window), Some(key), true) = (window, keys::key(code as u16), down)
                    else {
                        return Ok(());
                    };
                    let press = KeyPress {
                        key,
                        modifiers: keys::modifiers(),
                        repeat: l & (1 << 30) != 0,
                    };
                    if is_shortcut(&window.content.wants().menus, &press) {
                        args.SetHandled(true)?;
                        window.press_key(press);
                        app::settle();
                    }
                    Ok(())
                })),
                &mut token,
            )?;
        }
        Ok(())
    }

    /// Whether what is told is of the load this stands for.
    fn is_load(&self, which: impl FnOnce(*mut u64) -> Result<()>) -> bool {
        let mut load = 0;
        which(&mut load).is_ok() && load == self.load.get()
    }

    /// A load ended, one way or another.
    fn done(&self, args: &ICoreWebView2NavigationCompletedEventArgs) {
        let mut why = COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN;
        let mut status = 0;
        // SAFETY: what the handler was handed.
        let loaded = unsafe {
            let _ = args.WebErrorStatus(&mut why);
            if let Ok(args) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                let _ = args.HttpStatusCode(&mut status);
            }
            flag(|to| args.IsSuccess(to))
        };
        let address = self.standing.borrow().address.clone();
        let answered = self
            .how
            .answered
            .is_some_and(|scheme| address.starts_with(&format!("{scheme}:")));
        // A server's own page about an error is a page. For the app's own
        // scheme it is the app that says what is missing.
        if loaded || (status >= 400 && !answered) {
            return self.say(Said::Loaded);
        }
        if why == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
            return self.say(Said::GaveUp);
        }
        let why = match refused_port(&address) {
            // It says no more of these than that something went wrong.
            Some(port) => format!("Browsers refuse port {port}. Serve the page on another."),
            None => said(why).to_owned(),
        };
        let address = Some(address);
        self.say(Said::Failed { address, why });
    }

    fn window(&self) -> Option<Rc<Inner>> {
        let (window, _) = self.at.get()?;
        app::all_windows().into_iter().find(|it| it.hwnd == window)
    }

    /// Shows it in a window, at a place.
    fn stand(&self, window: HWND, place: PagePlace) {
        let was = self.at.replace(Some((window, place)));
        let Some(view) = self.view.borrow().clone() else {
            return;
        };
        // SAFETY: calls on a view of our own.
        let _ = unsafe {
            if was.is_none_or(|(before, _)| before != window) {
                let _ = view.controller.SetParentWindow(window);
                let _ = view.controller.SetIsVisible(true);
            }
            if was.is_none_or(|(_, before)| before.at != place.at) {
                // Its visual is what puts it here. Its menus, and the list of
                // an input method, go by these.
                let _ = view.controller.SetBounds(RECT {
                    left: place.at.x as i32,
                    top: place.at.y as i32,
                    right: place.at.right() as i32,
                    bottom: place.at.bottom() as i32,
                });
            }
            view.controller.NotifyParentWindowPositionChanged()
        };
        if was.is_none_or(|(before, _)| before != window)
            && let Some(window) = self.window()
        {
            window.page_came(self.number);
        }
    }

    fn hide(&self) {
        if self.at.take().is_some()
            && let Some(view) = &*self.view.borrow()
        {
            // SAFETY: a call on a view of our own.
            let _ = unsafe { view.controller.SetIsVisible(false) };
        }
    }
}

fn is_shortcut(items: &[MenuItem], press: &KeyPress) -> bool {
    items.iter().any(|item| match item {
        // The commands for editing are the page's own while it has the
        // keyboard.
        MenuItem::Item {
            shortcut: Some(keys),
            off: None,
            edit: None,
            ..
        } => (keys.key, keys.modifiers) == (press.key, press.modifiers),
        MenuItem::Under { items, .. } => is_shortcut(items, press),
        _ => false,
    })
}

/// The ports of other services, which no browser opens a page from
/// (<https://fetch.spec.whatwg.org/#port-blocking>).
const REFUSED: &[u16] = &[
    0, 1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101,
    102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427,
    465, 512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636, 989, 990,
    993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566, 6665, 6666, 6667,
    6668, 6669, 6679, 6697, 10080,
];

fn refused_port(address: &str) -> Option<u16> {
    let (_, rest) = address.split_once("://")?;
    let (_, port) = rest.split('/').next()?.rsplit_once(':')?;
    port.parse().ok().filter(|port| REFUSED.contains(port))
}

fn said(why: COREWEBVIEW2_WEB_ERROR_STATUS) -> &'static str {
    match why {
        COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT => "The server took too long to answer.",
        COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => "The server could not be found.",
        COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE => "Could not connect to the server.",
        COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_ABORTED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CONNECTION_RESET
        | COREWEBVIEW2_WEB_ERROR_STATUS_DISCONNECTED => "The connection was lost.",
        COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED
        | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID => {
            "The server’s certificate is not valid."
        }
        _ => "The page could not be loaded.",
    }
}

// What a window asks and tells of its pages.

pub(crate) fn visual(number: u64) -> Option<PageVisual> {
    page(number).map(|page| page.visual.clone())
}

/// A frame of this window's is on screen: its pages are where it says, and
/// those it no longer names are hidden.
pub(crate) fn placed(window: &Inner, frame: &Frame) {
    let mut named = Vec::new();
    for layer in &frame.layers {
        if let Layer::Page(place) = layer {
            named.push(place.page);
            if let Some(page) = page(place.page) {
                page.stand(window.hwnd, *place);
            }
        }
    }
    for page in all() {
        if page.at.get().is_some_and(|(at, _)| at == window.hwnd) && !named.contains(&page.number) {
            page.hide();
        }
    }
}

/// A window went out of sight or came back, or moved, with its pages.
pub(crate) fn window_moved(window: HWND, visible: bool) {
    for page in all() {
        if page.at.get().is_some_and(|(at, _)| at == window)
            && let Some(view) = &*page.view.borrow()
        {
            // SAFETY: calls on a view of our own.
            unsafe {
                let _ = view.controller.SetIsVisible(visible);
                let _ = view.controller.NotifyParentWindowPositionChanged();
            }
        }
    }
}

/// The keyboard goes to a page, once it is there: to where it last was in it, or after Tab to
/// its first control, or after Shift Tab to its last.
pub(crate) fn take_keys(number: u64, back: Option<bool>) {
    let how = match back {
        None => COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC,
        Some(false) => COREWEBVIEW2_MOVE_FOCUS_REASON_NEXT,
        Some(true) => COREWEBVIEW2_MOVE_FOCUS_REASON_PREVIOUS,
    };
    if let Some(view) = view(number) {
        // SAFETY: a call on a view of our own.
        let _ = unsafe { view.controller.MoveFocus(how) };
    }
}

impl Page {
    /// A place in the window, from the page's own corner.
    fn within(&self, at: Point) -> POINT {
        let corner = self
            .at
            .get()
            .map_or(Point::default(), |(_, place)| place.at.at());
        POINT {
            x: (at.x - corner.x) as i32,
            y: (at.y - corner.y) as i32,
        }
    }
}

/// Hands a page what the pointer did, as it came to the window.
pub(crate) fn pointer(number: u64, message: u32, w: WPARAM, at: Point) {
    let (Some(page), Some(view)) = (page(number), view(number)) else {
        return;
    };
    let data = match message {
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => i32::from((w.0 >> 16) as i16) as u32,
        WM_XBUTTONDOWN | WM_XBUTTONUP => u32::from((w.0 >> 16) as u16),
        _ => 0,
    };
    // These have the numbers of the messages they are for.
    let kind = COREWEBVIEW2_MOUSE_EVENT_KIND(message as i32);
    let held = COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS(i32::from(w.0 as u16));
    // SAFETY: a call on a view of our own.
    let _ = unsafe {
        view.composed
            .SendMouseInput(kind, held, data, page.within(at))
    };
}

/// The pointer is over this page, or over none.
pub(crate) fn pointer_over(number: Option<u64>) {
    let was = PAGES.with(|pages| pages.over.replace(number));
    if was != number
        && let Some(view) = was.and_then(view)
    {
        let none = COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE;
        let left = COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE;
        // SAFETY: a call on a view of our own.
        let _ = unsafe {
            view.composed
                .SendMouseInput(left, none, 0, POINT::default())
        };
    }
}

/// The pointer's shape over a page.
pub(crate) fn cursor(number: u64) -> Option<HCURSOR> {
    let mut cursor = HCURSOR::default();
    // SAFETY: a call on a view of our own.
    unsafe { view(number)?.composed.Cursor(&mut cursor) }.ok()?;
    Some(cursor)
}

/// Tells a page of a drag, and what the page would do with what is dragged:
/// nothing, if it is not there to be told.
fn dragged(
    number: u64,
    at: Point,
    offered: DROPEFFECT,
    tell: impl FnOnce(&ICoreWebView2CompositionController3, POINT, *mut u32) -> Result<()>,
) -> DROPEFFECT {
    let (Some(page), Some(view)) = (page(number), view(number)) else {
        return DROPEFFECT_NONE;
    };
    let mut effect = offered.0;
    match tell(&view.composed, page.within(at), &mut effect) {
        Ok(()) => DROPEFFECT(effect),
        Err(_) => DROPEFFECT_NONE,
    }
}

pub(crate) fn drag_came(
    number: u64,
    data: &IDataObject,
    keys: MODIFIERKEYS_FLAGS,
    at: Point,
    offered: DROPEFFECT,
) -> DROPEFFECT {
    // SAFETY: a call on a view of our own, with what the drag came with.
    dragged(number, at, offered, |view, at, effect| unsafe {
        view.DragEnter(data, keys.0, at, effect)
    })
}

pub(crate) fn drag_over(
    number: u64,
    keys: MODIFIERKEYS_FLAGS,
    at: Point,
    offered: DROPEFFECT,
) -> DROPEFFECT {
    // SAFETY: as above.
    dragged(number, at, offered, |view, at, effect| unsafe {
        view.DragOver(keys.0, at, effect)
    })
}

pub(crate) fn drag_left(number: u64) {
    if let Some(view) = view(number) {
        // SAFETY: as above.
        let _ = unsafe { view.composed.DragLeave() };
    }
}

pub(crate) fn dropped(
    number: u64,
    data: &IDataObject,
    keys: MODIFIERKEYS_FLAGS,
    at: Point,
    offered: DROPEFFECT,
) -> DROPEFFECT {
    // SAFETY: as above.
    dragged(number, at, offered, |view, at, effect| unsafe {
        view.Drop(data, keys.0, at, effect)
    })
}

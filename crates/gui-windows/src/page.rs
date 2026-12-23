//! Web pages. The app makes one and says where it goes, by a number of its
//! own; a frame with that number in it says where it shows
//! ([`gui::paint::PagePlace`]). A page no frame names is kept as it stands.
//!
//! A page is drawn by WebView2 into a visual among ours, so what covers it is
//! drawn over it and takes its presses. It has no window of its own: what the
//! pointer does over it is handed on.
//!
//! A page of another device's is sent through that device's proxy and never
//! falls back to this one ([`crate::front`]). Nothing is shown before the
//! browser was seen to keep to that: its arguments can be undone from
//! outside the app, with no error.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gui::geom::Point;
use gui::paint::{Frame, Layer, PagePlace};
use gui::window::{Input, KeyPress, Keyboard, MenuItem};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::{E_FAIL, HWND, POINT, RECT, WPARAM};
use windows::Win32::System::Com::{IDataObject, IStream};
use windows::Win32::System::Ole::DROPEFFECT;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, Result};

use crate::front::{CHECK, Front, Rules};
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

/// A SOCKS proxy on this device for every name under `localhost` and `names`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proxy {
    pub port: u16,
    pub names: Vec<String>,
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
        path: String,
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
/// share what their sites remember.
struct Browser {
    remembered: Option<[u8; 16]>,
    folder: PathBuf,
    front: Front,
    made: RefCell<Option<ICoreWebView2Environment3>>,
    checked: Cell<Check>,
}

#[derive(Clone, Copy, PartialEq)]
enum Check {
    Waits,
    Passed,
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
    /// The page the pointer is over.
    over: Cell<Option<u64>>,
}

thread_local!(static PAGES: Pages = Pages::default());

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

fn folder(remembered: Option<[u8; 16]>) -> PathBuf {
    folders().join(match remembered {
        Some(id) => id.iter().map(|byte| format!("{byte:02x}")).collect(),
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
    let known = PAGES.with(|pages| {
        let browsers = pages.browsers.borrow();
        let same = |it: &&Rc<Browser>| how.remembered.is_some() && it.remembered == how.remembered;
        browsers.iter().find(same).cloned()
    });
    let fresh = known.is_none();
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
                folder: folder(how.remembered),
                front: Front::new(rules).expect("this machine has a port to spare"),
                made: RefCell::default(),
                checked: Cell::new(Check::Waits),
            });
            PAGES.with(|pages| pages.browsers.borrow_mut().push(made.clone()));
            made
        }
    };
    let answered = how.answered;
    let page = Rc::new(Page {
        number,
        browser: browser.clone(),
        how,
        visual,
        view: RefCell::default(),
        waiting: RefCell::default(),
        standing: RefCell::default(),
        at: Cell::default(),
    });
    PAGES.with(|pages| pages.open.borrow_mut().insert(number, page.clone()));
    let started = if fresh {
        browser.start(answered)
    } else if browser.made.borrow().is_some() {
        page.make()
    } else {
        // The browser makes it once it is up itself.
        Ok(())
    };
    if let Err(error) = started {
        page.failed(None, &error.message());
    }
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
        let used = |it: &Rc<Browser>| all().iter().any(|page| Rc::ptr_eq(&page.browser, it));
        pages.browsers.borrow_mut().retain(used);
    });
}

pub(crate) fn close_all() {
    for page in all() {
        close(page.number);
    }
}

pub fn go(number: u64, to: Go) {
    let Some(page) = page(number) else { return };
    if page.browser.checked.get() == Check::Passed && page.view.borrow().is_some() {
        page.go(to);
    } else {
        *page.waiting.borrow_mut() = Some(to);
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
    let used = all()
        .iter()
        .any(|page| page.browser.remembered == Some(remembered));
    let folder = folder(Some(remembered));
    done(!used && (!folder.exists() || std::fs::remove_dir_all(folder).is_ok()));
}

/// What the fronts have to tell, on the app's thread.
pub(crate) fn news() {
    let browsers = PAGES.with(|pages| pages.browsers.borrow().clone());
    for browser in browsers {
        for host in browser.front.called() {
            // Which of the pages that share a browser it was is not known.
            for page in all()
                .iter()
                .filter(|page| Rc::ptr_eq(&page.browser, &browser))
            {
                page.say(Said::CalledThisDevice { host: host.clone() });
            }
        }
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
    fn start(self: &Rc<Self>, answered: Option<&'static str>) -> Result<()> {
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
            if let Some(scheme) = answered {
                let scheme = CoreWebView2CustomSchemeRegistration::new(scheme.into());
                scheme.set_treat_as_secure(true);
                scheme.set_has_authority_component(true);
                options.set_scheme_registrations(vec![Some(scheme.into())]);
            }
        }
        let options: ICoreWebView2EnvironmentOptions = options.into();
        let browser = self.clone();
        let done = move |error: Result<()>, made: Option<ICoreWebView2Environment>| {
            let made = error.and_then(|()| {
                let made = made.ok_or(E_FAIL)?;
                browser.check(&made)?;
                made.cast()
            });
            let pages = all()
                .into_iter()
                .filter(|page| Rc::ptr_eq(&page.browser, &browser));
            match made {
                Ok(made) => {
                    *browser.made.borrow_mut() = Some(made);
                    for page in pages {
                        if let Err(error) = page.make() {
                            page.failed(None, &error.message());
                        }
                    }
                }
                Err(error) => pages.for_each(|page| page.failed(None, &error.message())),
            }
            app::settle();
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

    /// Asks for a name only a check asks for, in a view nobody sees: a page
    /// that had asked would have it to go back to.
    fn check(self: &Rc<Self>, made: &ICoreWebView2Environment) -> Result<()> {
        let browser = self.clone();
        let done = move |error: Result<()>, made: Option<ICoreWebView2Controller>| {
            let asked = error.and_then(|()| browser.ask(made.ok_or(E_FAIL)?));
            if asked.is_err() {
                browser.was_checked();
            }
            Ok(())
        };
        let done = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(done));
        // SAFETY: a window of ours, which outlives the view.
        unsafe { made.CreateCoreWebView2Controller(app::hub_window(), &done) }
    }

    fn ask(self: &Rc<Self>, controller: ICoreWebView2Controller) -> Result<()> {
        let name = gui::paint::new_id() ^ u64::from(std::process::id()) << 20;
        let to = format!("http://{CHECK}{name:x}.localhost:{}/", self.front.port);
        let (browser, view) = (self.clone(), controller.clone());
        let done = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
            browser.was_checked();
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
        let passed = self.front.checked();
        self.checked
            .set(if passed { Check::Passed } else { Check::Failed });
        for page in all().iter().filter(|page| Rc::ptr_eq(&page.browser, self)) {
            page.ready();
        }
        app::settle();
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

    fn make(self: &Rc<Self>) -> Result<()> {
        let browser = self.browser.made.borrow().clone().ok_or(E_FAIL)?;
        let number = self.number;
        let done = move |error: Result<()>, made: Option<ICoreWebView2CompositionController>| {
            // It may have been closed meanwhile.
            if let Some(page) = page(number) {
                let made = error.and_then(|()| page.made(made.ok_or(E_FAIL)?));
                if let Err(error) = made {
                    page.failed(None, &error.message());
                }
                app::settle();
            }
            Ok(())
        };
        let done = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(done));
        // SAFETY: a window of ours, which outlives the page.
        unsafe { browser.CreateCoreWebView2CompositionController(app::hub_window(), &done) }
    }

    fn made(self: &Rc<Self>, composed: ICoreWebView2CompositionController) -> Result<()> {
        let controller: ICoreWebView2Controller = composed.cast()?;
        // SAFETY: calls on a view of our own, on the thread it was made on.
        let web = unsafe {
            composed.SetRootVisualTarget(&self.visual.inner)?;
            controller.SetIsVisible(false)?;
            controller.CoreWebView2()?
        };
        let view = View {
            web,
            controller,
            composed: composed.cast()?,
        };
        self.watch(&view)?;
        *self.view.borrow_mut() = Some(view.clone());
        if let Some((window, place)) = self.at.take() {
            self.stand(window, place);
        }
        self.ready();
        Ok(())
    }

    /// Goes where it was to go, once there is a view and the browser was
    /// checked.
    fn ready(&self) {
        let checked = self.browser.checked.get();
        if checked == Check::Waits || self.view.borrow().is_none() {
            return;
        }
        let first = self.waiting.take();
        if checked == Check::Failed {
            let why = "Something on this PC changes how web pages are opened, so amux can’t keep \
                       this one to its device.";
            return self.failed(None, why);
        }
        if let Some(first) = first {
            self.go(first);
        }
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
                        page.say(Said::Started);
                        page.stands(|now| {
                            (now.address, now.loading, now.progress) = (address, true, 0.1);
                        });
                    })
                })),
                &mut token,
            )?;
            view.web.add_ContentLoading(
                &ContentLoadingEventHandler::create(Box::new(move |_, _| {
                    with(number, |page| page.stands(|now| now.progress = 0.5))
                })),
                &mut token,
            )?;
            view.web.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    with(number, |page| {
                        page.stands(|now| (now.loading, now.progress) = (false, 1.0));
                        page.done(&args);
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
            // A link that opens a new window opens here. One nobody answers
            // for leaves its browser running after the app has gone.
            view.web.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let _ = args.SetHandled(true);
                    let address = text(|to| args.Uri(to));
                    with(number, |page| page.go(Go::To(address)))
                })),
                &mut token,
            )?;
            view.web.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, args| {
                    let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
                    if let Some(args) = args {
                        let _ = args.ProcessFailedKind(&mut kind);
                    }
                    let whole = kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED;
                    let page_too = kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED;
                    if !whole && !page_too {
                        // The others start again by themselves.
                        return Ok(());
                    }
                    with(number, |page| {
                        if whole {
                            // The view went with it. Another from the same
                            // browser starts it again, as it was started.
                            page.view.take();
                            let _ = page.make();
                        }
                        page.say(Said::Died);
                    })
                })),
                &mut token,
            )?;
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
                        with(number, |page| {
                            let path = path(&address);
                            page.say(Said::Asks { request, path });
                        })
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
        self.say(Said::Failed {
            address: Some(address),
            why: said(why).to_owned(),
        });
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
        MenuItem::Item {
            shortcut: Some(keys),
            ..
        } => (keys.key, keys.modifiers) == (press.key, press.modifiers),
        MenuItem::Under { items, .. } => is_shortcut(items, press),
        _ => false,
    })
}

/// The path of an address, as the letters it stands for.
fn path(address: &str) -> String {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let path = rest.find('/').map_or("/", |at| &rest[at..]);
    let path = path.split(['?', '#']).next().unwrap_or_default().as_bytes();
    let mut out = Vec::with_capacity(path.len());
    let mut at = 0;
    while at < path.len() {
        let code = path.get(at + 1..at + 3).filter(|_| path[at] == b'%');
        let code = code.and_then(|it| u8::from_str_radix(std::str::from_utf8(it).ok()?, 16).ok());
        out.push(code.unwrap_or(path[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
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

/// The keyboard goes to a page: to where it last was in it, or after Tab to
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

pub(crate) fn drag_came(
    number: u64,
    data: &IDataObject,
    keys: MODIFIERKEYS_FLAGS,
    at: Point,
    effect: *mut DROPEFFECT,
) {
    if let (Some(page), Some(view)) = (page(number), view(number)) {
        // SAFETY: a call on a view of our own, with what the drag came with.
        let _ = unsafe {
            view.composed
                .DragEnter(data, keys.0, page.within(at), effect.cast())
        };
    }
}

pub(crate) fn drag_over(number: u64, keys: MODIFIERKEYS_FLAGS, at: Point, effect: *mut DROPEFFECT) {
    if let (Some(page), Some(view)) = (page(number), view(number)) {
        // SAFETY: as above.
        let _ = unsafe {
            view.composed
                .DragOver(keys.0, page.within(at), effect.cast())
        };
    }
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
    effect: *mut DROPEFFECT,
) {
    if let (Some(page), Some(view)) = (page(number), view(number)) {
        // SAFETY: as above.
        let _ = unsafe {
            view.composed
                .Drop(data, keys.0, page.within(at), effect.cast())
        };
    }
}

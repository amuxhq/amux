//! Web pages. The app makes one and says where it goes, by a number of its
//! own; a frame with that number in it says where it shows
//! ([`gui::paint::PagePlace`]). A page no frame names is kept as it stands.
//!
//! A page of another device's is sent through that device's proxy and never
//! falls back to this one.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CString, c_char, c_void};
use std::ptr;
use std::rc::Rc;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSModalResponse, NSModalResponseOK, NSOpenPanel,
    NSTextField, NSWindow,
};
use objc2_foundation::*;
use objc2_web_kit::*;

/// How a page is made.
pub struct NewPage {
    /// What its sites are remembered under, the same for pages that share
    /// their sign-ins; nothing is remembered without one.
    pub remembered: Option<[u8; 16]>,
    pub proxy: Option<Proxy>,
    /// Whether it may reach servers on this Mac by a literal loopback
    /// address, which no proxy is asked for.
    pub this_device: bool,
    /// The scheme whose addresses the app answers itself ([`Said::Asks`]).
    pub answered: Option<&'static str>,
    /// Whether the page may go to an address by itself. One it may not is
    /// told ([`Said::Went`]) and goes nowhere.
    pub may_go: Rc<dyn Fn(&str) -> bool>,
    pub said: Rc<dyn Fn(Said)>,
}

/// A SOCKS proxy on this Mac for every name under `localhost` and `names`.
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
    /// It called a literal loopback address, which is this Mac.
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

struct Page {
    web: Retained<WKWebView>,
    /// The web view holds these only weakly.
    watcher: Retained<Watcher>,
    store: Retained<WKWebsiteDataStore>,
    proxy: RefCell<Option<Proxy>>,
    /// Where to go first, while the rules it needs are being read.
    waiting: RefCell<Option<Option<Go>>>,
}

#[derive(Default)]
struct Pages {
    open: RefCell<HashMap<u64, Rc<Page>>>,
    asked: RefCell<HashMap<u64, Retained<ProtocolObject<dyn WKURLSchemeTask>>>>,
    numbered: Cell<u64>,
}

thread_local!(static PAGES: Pages = Pages::default());

fn page(number: u64) -> Option<Rc<Page>> {
    PAGES.with(|pages| pages.open.borrow().get(&number).cloned())
}

/// The view of a page, for the window it shows in.
pub(crate) fn view(number: u64) -> Option<Retained<WKWebView>> {
    page(number).map(|it| it.web.clone())
}

pub fn open(number: u64, how: NewPage) {
    let mtm = MainThreadMarker::new().expect("pages are opened on the first thread");
    let store = unsafe {
        match how.remembered {
            Some(id) => WKWebsiteDataStore::dataStoreForIdentifier(&NSUUID::from_bytes(id), mtm),
            None => WKWebsiteDataStore::nonPersistentDataStore(mtm),
        }
    };
    let watcher = Watcher::alloc(mtm).set_ivars(Watching {
        may_go: how.may_go,
        said: how.said,
        standing: RefCell::default(),
    });
    let watcher: Retained<Watcher> = unsafe { msg_send![super(watcher), init] };
    let configuration = unsafe { WKWebViewConfiguration::new(mtm) };
    let web = unsafe {
        configuration.setWebsiteDataStore(&store);
        let content = configuration.userContentController();
        content.addUserScript(
            &WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(mtm),
                &NSString::from_str(include_str!("loopback.js")),
                WKUserScriptInjectionTime::AtDocumentStart,
                false,
            ),
        );
        content.addScriptMessageHandler_name(
            ProtocolObject::from_ref(&*watcher),
            ns_string!("loopback"),
        );
        if let Some(scheme) = how.answered {
            configuration.setURLSchemeHandler_forURLScheme(
                Some(ProtocolObject::from_ref(&*watcher)),
                &NSString::from_str(scheme),
            );
        }
        let web = WKWebView::initWithFrame_configuration(
            WKWebView::alloc(mtm),
            NSRect::ZERO,
            &configuration,
        );
        web.setNavigationDelegate(Some(ProtocolObject::from_ref(&*watcher)));
        web.setUIDelegate(Some(ProtocolObject::from_ref(&*watcher)));
        web.setInspectable(true);
        // WebKit rests the pages of windows it takes for covered, which one
        // past the edge of every display is.
        #[cfg(feature = "unseen")]
        let _: () = msg_send![&*web, _setWindowOcclusionDetectionEnabled: false];
        for key in WATCHED {
            web.addObserver_forKeyPath_options_context(
                &watcher,
                &NSString::from_str(key),
                NSKeyValueObservingOptions::empty(),
                ptr::null_mut(),
            );
        }
        web
    };
    let made = Rc::new(Page {
        web,
        watcher,
        store,
        proxy: RefCell::default(),
        waiting: RefCell::new((!how.this_device).then_some(None)),
    });
    PAGES.with(|pages| pages.open.borrow_mut().insert(number, made.clone()));
    if let Some(through) = how.proxy {
        proxy(number, through);
    }
    if !how.this_device {
        block_this_device(&made, mtm);
    }
}

/// Lets a page go, and all it holds but what its sites remember.
pub fn close(number: u64) {
    let Some(page) = PAGES.with(|pages| pages.open.borrow_mut().remove(&number)) else {
        return;
    };
    unsafe {
        for key in WATCHED {
            page.web
                .removeObserver_forKeyPath(&page.watcher, &NSString::from_str(key));
        }
        page.web.stopLoading();
        // The configuration holds its handler, and through it the app's.
        page.web
            .configuration()
            .userContentController()
            .removeAllScriptMessageHandlers();
    }
    page.web.removeFromSuperview();
}

pub fn go(number: u64, to: Go) {
    let Some(page) = page(number) else { return };
    if let Some(waiting) = &mut *page.waiting.borrow_mut() {
        *waiting = Some(to);
        return;
    }
    page.go(to);
}

/// Sends a page's names through this proxy from now on.
pub fn proxy(number: u64, through: Proxy) {
    let Some(page) = page(number) else { return };
    if page.proxy.borrow().as_ref() == Some(&through) {
        return;
    }
    let config = unsafe { socks(&through) };
    if let Some(config) = config {
        let all = NSArray::from_retained_slice(&[config]);
        let _: () = unsafe { msg_send![&*page.store, setProxyConfigurations: &*all] };
        page.proxy.replace(Some(through));
    }
}

/// Answers what a page asked for with [`Said::Asks`].
pub fn answer(request: u64, with: Answer) {
    let Some(task) = PAGES.with(|pages| pages.asked.borrow_mut().remove(&request)) else {
        return;
    };
    let asked = unsafe { task.request() };
    let Some(address) = asked.URL() else { return };
    let (status, mime, bytes) = match with {
        Answer::Found { mime, bytes } => (200, mime, bytes),
        // The page itself, rather than something in it: the app says why in
        // its place.
        Answer::Missing if asked.mainDocumentURL().as_deref() == Some(&*address) => {
            let error = NSError::new(NSURLErrorResourceUnavailable, unsafe { NSURLErrorDomain });
            return unsafe { task.didFailWithError(&error) };
        }
        Answer::Missing => (404, "text/plain; charset=utf-8".into(), b"Not found".into()),
    };
    let length = bytes.len().to_string();
    let headers = NSDictionary::from_retained_objects(
        &[ns_string!("Content-Type"), ns_string!("Content-Length")],
        &[NSString::from_str(&mime), NSString::from_str(&length)],
    );
    let response = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
        NSHTTPURLResponse::alloc(),
        &address,
        status,
        Some(ns_string!("HTTP/1.1")),
        Some(&headers),
    );
    unsafe {
        if let Some(response) = response {
            task.didReceiveResponse(&response);
        }
        task.didReceiveData(&NSData::with_bytes(&bytes));
        task.didFinish();
    }
}

/// Removes what sites were remembered under one name. `done` hears whether
/// it went: what an open page still uses does not.
pub fn forget(remembered: [u8; 16], done: impl Fn(bool) + 'static) {
    let mtm = MainThreadMarker::new().expect("pages are kept on the first thread");
    let done = RcBlock::new(move |error: *mut NSError| done(error.is_null()));
    unsafe {
        // WebKit has to be running before a store is removed: touching the
        // stores first crashes on some systems.
        let _ = WKWebsiteDataStore::defaultDataStore(mtm);
        WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(
            &NSUUID::from_bytes(remembered),
            &done,
            mtm,
        );
    }
}

impl Page {
    fn go(&self, to: Go) {
        unsafe {
            match to {
                Go::To(address) => {
                    if let Some(address) = NSURL::URLWithString(&NSString::from_str(&address)) {
                        self.web
                            .loadRequest(&NSURLRequest::requestWithURL(&address));
                    }
                }
                Go::Again => {
                    self.web.reload();
                }
                Go::Back => {
                    self.web.goBack();
                }
                Go::Forward => {
                    self.web.goForward();
                }
            }
        }
    }
}

/// Content rules match without alternation, so each name is its own rule.
const NOT_THIS_DEVICE: &str = r#"[
  {"trigger": {"url-filter": "^[a-z]+://localhost[:/]"}, "action": {"type": "block"}},
  {"trigger": {"url-filter": "^[a-z]+://127\\.[0-9]+\\.[0-9]+\\.[0-9]+[:/]"}, "action": {"type": "block"}},
  {"trigger": {"url-filter": "^[a-z]+://\\[::1\\][:/]"}, "action": {"type": "block"}},
  {"trigger": {"url-filter": "^[a-z]+://0\\.0\\.0\\.0[:/]"}, "action": {"type": "block"}}
]"#;

/// Fails calls to literal loopback addresses, which WebKit never sends
/// through a proxy: another device's page would reach a server here. The
/// page goes nowhere until the rules are in.
fn block_this_device(page: &Rc<Page>, mtm: MainThreadMarker) {
    let page = page.clone();
    let done = RcBlock::new(
        move |rules: *mut WKContentRuleList, error: *mut NSError| unsafe {
            let Some(rules) = rules.as_ref() else {
                let why = error
                    .as_ref()
                    .map(|it| it.localizedDescription().to_string())
                    .unwrap_or_default();
                return page.watcher.say(Said::Failed { address: None, why });
            };
            page.web
                .configuration()
                .userContentController()
                .addContentRuleList(rules);
            let first = page.waiting.take().flatten();
            if let Some(first) = first {
                page.go(first);
            }
        },
    );
    unsafe {
        let store = WKContentRuleListStore::defaultStore(mtm).expect("WebKit keeps rules");
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(ns_string!("not-this-device")),
            Some(&NSString::from_str(NOT_THIS_DEVICE)),
            Some(&done),
        );
    }
}

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_endpoint_create_host(host: *const c_char, port: *const c_char) -> *mut AnyObject;
    fn nw_proxy_config_create_socksv5(at: *const AnyObject) -> *mut AnyObject;
    fn nw_proxy_config_set_failover_allowed(config: *const AnyObject, allowed: bool);
    fn nw_proxy_config_add_match_domain(config: *const AnyObject, name: *const c_char);
}

/// With no failover: a page that cannot reach its device fails rather than
/// loading from somewhere else.
unsafe fn socks(through: &Proxy) -> Option<Retained<AnyObject>> {
    let port = CString::new(through.port.to_string()).ok()?;
    unsafe {
        let at = nw_endpoint_create_host(c"127.0.0.1".as_ptr(), port.as_ptr());
        let at = Retained::from_raw(at)?;
        let config = Retained::from_raw(nw_proxy_config_create_socksv5(&*at))?;
        nw_proxy_config_set_failover_allowed(&*config, false);
        nw_proxy_config_add_match_domain(&*config, c"localhost".as_ptr());
        for name in &through.names {
            if let Ok(name) = CString::new(name.as_str()) {
                nw_proxy_config_add_match_domain(&*config, name.as_ptr());
            }
        }
        Some(config)
    }
}

const WATCHED: [&str; 5] = [
    "URL",
    "estimatedProgress",
    "loading",
    "canGoBack",
    "canGoForward",
];

struct Watching {
    may_go: Rc<dyn Fn(&str) -> bool>,
    said: Rc<dyn Fn(Said)>,
    standing: RefCell<Standing>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxPageWatcher"]
    #[ivars = Watching]
    struct Watcher;

    impl Watcher {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observed(
            &self,
            _: Option<&NSString>,
            web: Option<&AnyObject>,
            _: Option<&AnyObject>,
            _: *mut c_void,
        ) {
            if let Some(web) = web.and_then(|it| it.downcast_ref::<WKWebView>()) {
                self.stands(web);
            }
        }
    }

    unsafe impl NSObjectProtocol for Watcher {}

    unsafe impl WKNavigationDelegate for Watcher {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(
            &self,
            _: &WKWebView,
            action: &WKNavigationAction,
            answer: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            answer.call((self.decided(action),));
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn started(&self, _: &WKWebView, _: Option<&WKNavigation>) {
            self.say(Said::Started);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed_to_start(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            self.failed(error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed_later(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            self.failed(error);
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, _: &WKWebView, _: Option<&WKNavigation>) {
            self.say(Said::Loaded);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn died(&self, _: &WKWebView) {
            self.say(Said::Died);
        }
    }

    unsafe impl WKUIDelegate for Watcher {
        // A link that opens a new window opens here.
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn new_window(
            &self,
            web: &WKWebView,
            _: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            unsafe {
                if action.targetFrame().is_none() {
                    web.loadRequest(&action.request());
                }
            }
            None
        }

        // A page's own dialogs, for which a web view draws nothing itself.
        // A page waits on its dialog, and WebKit ends the app for one that is
        // never answered.

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(&self, web: &WKWebView, words: &NSString, _: &WKFrameInfo, done: &DynBlock<dyn Fn()>) {
            let done = done.copy();
            dialog(web, words, false, None, move |_| done.call(()));
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(
            &self,
            web: &WKWebView,
            words: &NSString,
            _: &WKFrameInfo,
            done: &DynBlock<dyn Fn(objc2::runtime::Bool)>,
        ) {
            let done = done.copy();
            dialog(web, words, true, None, move |it| done.call((it.is_some().into(),)));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompt(
            &self,
            web: &WKWebView,
            words: &NSString,
            first: Option<&NSString>,
            _: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSString)>,
        ) {
            let done = done.copy();
            let first = first.unwrap_or(ns_string!(""));
            dialog(web, words, true, Some(first), move |it| {
                done.call((it.map_or(ptr::null_mut(), Retained::autorelease_return),));
            });
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn choose_files(
            &self,
            web: &WKWebView,
            how: &WKOpenPanelParameters,
            _: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            let Some(window) = asks_over(web, "for files") else {
                return done.call((ptr::null_mut(),));
            };
            let panel = NSOpenPanel::openPanel(self.mtm());
            unsafe {
                panel.setAllowsMultipleSelection(how.allowsMultipleSelection());
                panel.setCanChooseDirectories(how.allowsDirectories());
            }
            let done = done.copy();
            let chosen = panel.clone();
            let answered = RcBlock::new(move |answer: NSModalResponse| {
                let files = (answer == NSModalResponseOK).then(|| chosen.URLs());
                done.call((files.map_or(ptr::null_mut(), Retained::autorelease_return),));
            });
            panel.beginSheetModalForWindow_completionHandler(&window, &answered);
        }
    }

    unsafe impl WKScriptMessageHandler for Watcher {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn called(&self, _: &WKUserContentController, message: &WKScriptMessage) {
            let host = unsafe { message.body() }.downcast::<NSString>();
            if let Ok(host) = host {
                self.say(Said::CalledThisDevice { host: host.to_string() });
            }
        }
    }

    unsafe impl WKURLSchemeHandler for Watcher {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn asked(&self, _: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            let request = PAGES.with(|pages| {
                let request = pages.numbered.get() + 1;
                pages.numbered.set(request);
                pages.asked.borrow_mut().insert(request, objc2::Message::retain(task));
                request
            });
            let address = address(unsafe { task.request() }.URL().as_deref()).unwrap_or_default();
            self.say(Said::Asks { request, address });
        }

        // Given up on, and not to be answered.
        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stopped(&self, _: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            PAGES.with(|pages| pages.asked.borrow_mut().retain(|_, it| !ptr::eq(&**it, task)));
        }
    }
);

impl Watcher {
    fn say(&self, said: Said) {
        (self.ivars().said)(said);
        crate::app::look_round();
    }

    fn stands(&self, web: &WKWebView) {
        let now = unsafe {
            Standing {
                address: address(web.URL().as_deref()).unwrap_or_default(),
                loading: web.isLoading(),
                progress: web.estimatedProgress() as f32,
                back: web.canGoBack(),
                forward: web.canGoForward(),
            }
        };
        if self.ivars().standing.replace(now.clone()) != now {
            self.say(Said::Stands(now));
        }
    }

    fn decided(&self, action: &WKNavigationAction) -> WKNavigationActionPolicy {
        let inside = unsafe { action.targetFrame() }.is_some_and(|it| !unsafe { it.isMainFrame() });
        let to = unsafe { action.request() }.URL();
        let Some(address) = address(to.as_deref()).filter(|_| !inside) else {
            return WKNavigationActionPolicy::Allow;
        };
        if (self.ivars().may_go)(&address) {
            return WKNavigationActionPolicy::Allow;
        }
        let form = unsafe { action.navigationType() } == WKNavigationType::FormSubmitted;
        self.say(Said::Went { address, form });
        WKNavigationActionPolicy::Cancel
    }

    fn failed(&self, error: &NSError) {
        let domain = error.domain().to_string();
        // 102 is WebKit's own for a load a policy ended.
        let gave_up = &*error.domain() == unsafe { NSURLErrorDomain }
            && error.code() == NSURLErrorCancelled
            || domain == "WebKitErrorDomain" && error.code() == 102;
        if gave_up {
            return self.say(Said::GaveUp);
        }
        let failing = error
            .userInfo()
            .objectForKey(unsafe { NSURLErrorFailingURLErrorKey });
        let failing = failing.and_then(|it| it.downcast::<NSURL>().ok());
        self.say(Said::Failed {
            address: address(failing.as_deref()),
            why: error.localizedDescription().to_string(),
        });
    }
}

fn address(url: Option<&NSURL>) -> Option<String> {
    Some(url?.absoluteString()?.to_string())
}

/// The window to ask something over, if anybody would see it.
fn asks_over(web: &WKWebView, _what: &str) -> Option<Retained<NSWindow>> {
    let window = web.window()?;
    // The system may pull a sheet, and its window with it, onto a display.
    #[cfg(feature = "unseen")]
    if crate::unseen::is(&window) {
        println!("a page asks {_what:?}, and nobody answers");
        return None;
    }
    Some(window)
}

/// Asks the person for a page, over its window: `done` is given the field's
/// words, empty without one, or nothing for Cancel. A page with no window to
/// ask over is answered as cancelled.
fn dialog(
    web: &WKWebView,
    words: &NSString,
    cancels: bool,
    field: Option<&NSString>,
    done: impl Fn(Option<Retained<NSString>>) + 'static,
) {
    let Some(window) = asks_over(web, &words.to_string()) else {
        return done(None);
    };
    let mtm = web.mtm();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(words);
    alert.addButtonWithTitle(ns_string!("OK"));
    if cancels {
        alert.addButtonWithTitle(ns_string!("Cancel"));
    }
    let field = field.map(|first| {
        let field = NSTextField::textFieldWithString(first, mtm);
        field.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(260.0, 24.0)));
        alert.setAccessoryView(Some(&field));
        alert.window().setInitialFirstResponder(Some(&field));
        field
    });
    let answered = RcBlock::new(move |pressed: NSModalResponse| {
        let words = field
            .as_ref()
            .map(|it| it.stringValue())
            .unwrap_or_default();
        done((pressed == NSAlertFirstButtonReturn).then_some(words));
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&answered));
}

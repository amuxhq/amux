//! Web pages. The app makes one and says where it goes, by a number of its
//! own; a frame with that number in it says where it shows
//! ([`gui::paint::PagePlace`]). A page no frame names is kept as it stands.
//!
//! A page of another device's sends all it asks for through a proxy of ours,
//! which keeps it from this one ([`page_proxy`]).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CString, c_char, c_void};
use std::net::IpAddr;
use std::ptr;
use std::rc::{Rc, Weak};
use std::sync::Once;

use block2::{DynBlock, RcBlock};
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSModalResponse, NSModalResponseOK, NSOpenPanel,
    NSTextField, NSWindow,
};
use objc2_core_foundation::{CFArray, CFString};
use objc2_foundation::*;
use objc2_web_kit::*;
pub use page_proxy::Proxy;
use page_proxy::{Front, Rules};

/// How a page is made.
pub struct NewPage {
    /// What its sites are remembered under, the same for pages that share
    /// their sign-ins; nothing is remembered without one.
    pub remembered: Option<[u8; 16]>,
    pub proxy: Option<Proxy>,
    /// Whether it may reach servers on this Mac.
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
    /// It called an address that is this Mac, and may not have reached it.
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
    /// What the page calls itself, if anything.
    pub title: String,
}

pub enum Answer {
    Found { mime: String, bytes: Vec<u8> },
    Missing,
}

struct Page {
    web: Retained<WKWebView>,
    /// The web view holds these only weakly.
    watcher: Retained<Watcher>,
    store: Rc<Store>,
    /// Where to go first, while the rules it needs are being read.
    waiting: RefCell<Option<Option<Go>>>,
}

/// What pages that share their sign-ins share.
struct Store {
    id: Option<[u8; 16]>,
    data: Retained<WKWebsiteDataStore>,
    way: Way,
}

/// How its pages reach anything. WebKit is told of a proxy by the store.
enum Way {
    /// Through ours, for pages of another device's.
    Front(Front),
    /// By themselves, but for the names of a proxy's.
    Direct(RefCell<Option<Proxy>>),
}

impl Store {
    fn of(how: &NewPage, mtm: MainThreadMarker) -> Rc<Self> {
        let id = how.remembered.map(|it| store_id(it, how.this_device));
        let known = PAGES.with(|pages| {
            let open = pages.open.borrow();
            let mut stores = open.values().map(|it| &it.store);
            stores.find(|it| id.is_some() && it.id == id).cloned()
        });
        let store = known.unwrap_or_else(|| {
            let data = unsafe {
                match id {
                    Some(id) => WKWebsiteDataStore::dataStoreForIdentifier(&uuid(id), mtm),
                    None => WKWebsiteDataStore::nonPersistentDataStore(mtm),
                }
            };
            let way = if how.this_device {
                Way::Direct(RefCell::default())
            } else {
                let front = Front::new(Rules::default(), || {
                    DispatchQueue::main().exec_async(news);
                });
                let front = front.expect("this Mac has a port to spare");
                send_through(&data, front.port, None);
                Way::Front(front)
            };
            Rc::new(Self { id, data, way })
        });
        if let Some(through) = &how.proxy {
            store.proxy(through.clone());
        }
        store
    }

    fn proxy(&self, through: Proxy) {
        match &self.way {
            Way::Front(front) => front.proxy(through),
            Way::Direct(now) => {
                if now.borrow().as_ref() != Some(&through) {
                    send_through(&self.data, through.port, Some(&through.names));
                    now.replace(Some(through));
                }
            }
        }
    }
}

/// What sites are remembered under. A page that may reach this Mac and one
/// that may not never share it.
fn store_id(mut remembered: [u8; 16], this_device: bool) -> [u8; 16] {
    remembered[0] ^= u8::from(this_device);
    remembered
}

/// Written out for the system to read: the bindings check the types of a call
/// in a build for development, and have those of its bytes wrong.
fn uuid(id: [u8; 16]) -> Retained<NSUUID> {
    let mut text = format!("{:032x}", u128::from_be_bytes(id));
    for at in [20, 16, 12, 8] {
        text.insert(at, '-');
    }
    NSUUID::from_string(&NSString::from_str(&text)).expect("it is written as one")
}

/// What the proxies have to tell.
fn news() {
    let all = all();
    for page in &all {
        let Way::Front(front) = &page.store.way else {
            continue;
        };
        for host in front.called() {
            // Which of the pages that share a store it was is not known.
            for page in all.iter().filter(|it| Rc::ptr_eq(&it.store, &page.store)) {
                page.watcher
                    .say(Said::CalledThisDevice { host: host.clone() });
            }
        }
    }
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

fn all() -> Vec<Rc<Page>> {
    PAGES.with(|pages| pages.open.borrow().values().cloned().collect())
}

/// The view of a page, for the window it shows in.
pub(crate) fn view(number: u64) -> Option<Retained<WKWebView>> {
    page(number).map(|it| it.web.clone())
}

pub fn open(number: u64, how: NewPage) {
    let mtm = MainThreadMarker::new().expect("pages are opened on the first thread");
    let store = Store::of(&how, mtm);
    let watcher = Watcher::alloc(mtm).set_ivars(Watching {
        may_go: how.may_go,
        said: how.said,
        standing: RefCell::default(),
        failed: RefCell::default(),
    });
    let watcher: Retained<Watcher> = unsafe { msg_send![super(watcher), init] };
    let configuration = unsafe { WKWebViewConfiguration::new(mtm) };
    let web = unsafe {
        configuration.setWebsiteDataStore(&store.data);
        if !how.this_device {
            // Calls between browsers (WebRTC) go past any proxy, to whatever
            // address a page names. This has no public name.
            let settings: Retained<AnyObject> = msg_send![&*configuration, preferences];
            if msg_send![&*settings, respondsToSelector: sel!(_setPeerConnectionEnabled:)] {
                let _: () = msg_send![&*settings, _setPeerConnectionEnabled: false];
            }
        }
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
        waiting: RefCell::new((!how.this_device).then_some(None)),
    });
    PAGES.with(|pages| pages.open.borrow_mut().insert(number, made.clone()));
    if !how.this_device {
        follow_addresses();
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

/// Sends a page's names through this proxy from now on, and those of the
/// pages that share its sign-ins.
pub fn proxy(number: u64, through: Proxy) {
    if let Some(page) = page(number) {
        page.store.proxy(through);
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
    // WebKit has to be running before a store is removed: touching the stores
    // first crashes on some systems.
    let _ = unsafe { WKWebsiteDataStore::defaultDataStore(mtm) };
    let stores = [true, false].map(|this_device| store_id(remembered, this_device));
    let (left, kept) = (Cell::new(stores.len()), Cell::new(false));
    let gone = RcBlock::new(move |error: *mut NSError| {
        kept.set(kept.get() || !error.is_null());
        left.set(left.get() - 1);
        if left.get() == 0 {
            done(!kept.get());
        }
    });
    for id in stores {
        unsafe {
            WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(
                &uuid(id),
                &gone,
                mtm,
            );
        }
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
                Go::Back if self.watcher.out_of_failure(&self.web) => {
                    self.web.stopLoading();
                    self.watcher.ivars().failed.take();
                    self.watcher.say(Said::Loaded);
                    self.watcher.stands(&self.web);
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

/// Content rules match without alternation, so each address is its own rule.
/// WebKit writes an address one way however a page did, but for a name and
/// password before it.
fn not_these(own: &[IpAddr]) -> String {
    let fixed = [
        r"localhost\.?[:/]",
        r"127\.[0-9]+\.[0-9]+\.[0-9]+[:/]",
        r"0\.0\.0\.0[:/]",
        r"\[::1?\][:/]",
        // Addresses of the older kind, written as the newer.
        r"\[::ffff:",
    ];
    let own = own.iter().map(|address| match address {
        IpAddr::V4(it) => format!("{}[:/]", it.to_string().replace('.', r"\.")),
        IpAddr::V6(it) => format!(r"\[{it}\][:/]"),
    });
    let all: Vec<_> = fixed
        .map(String::from)
        .into_iter()
        .chain(own)
        .map(|it| {
            let filter = format!("^[a-z]+://([^/]*@)?{it}").replace('\\', r"\\");
            format!(r#"{{"trigger":{{"url-filter":"{filter}"}},"action":{{"type":"block"}}}}"#)
        })
        .collect();
    format!("[{}]", all.join(","))
}

/// Fails calls to this Mac's own addresses as such, which WebKit never sends
/// through a proxy: another device's page would reach a server here. The
/// page goes nowhere until the rules are in, and by then may be closed.
fn block_this_device(page: &Rc<Page>, mtm: MainThreadMarker) {
    let rules = match page_proxy::own_addresses() {
        Ok(own) => not_these(&own),
        Err(error) => {
            let why = error.to_string();
            return page.watcher.say(Said::Failed { address: None, why });
        }
    };
    let page = Rc::downgrade(page);
    let done = RcBlock::new(
        move |rules: *mut WKContentRuleList, error: *mut NSError| unsafe {
            let Some(page) = Weak::upgrade(&page) else {
                return;
            };
            let Some(rules) = rules.as_ref() else {
                let why = error
                    .as_ref()
                    .map(|it| it.localizedDescription().to_string())
                    .unwrap_or_default();
                return page.watcher.say(Said::Failed { address: None, why });
            };
            // In the place of those it had, which have the same name.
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
            Some(&NSString::from_str(&rules)),
            Some(&done),
        );
    }
}

/// Has the pages that may not reach this Mac told of the addresses it has
/// whenever they change, for as long as the app runs.
fn follow_addresses() {
    unsafe extern "C-unwind" fn changed(_: *const c_void, _: *const c_void, _: *mut c_void) {
        let mtm = MainThreadMarker::new().expect("asked for on the first thread");
        for page in all() {
            if let Way::Front(_) = page.store.way {
                block_this_device(&page, mtm);
            }
        }
    }
    static FOLLOWED: Once = Once::new();
    FOLLOWED.call_once(|| unsafe {
        let name = CFString::from_static_str("web pages");
        let store = SCDynamicStoreCreate(ptr::null(), &name, changed, ptr::null());
        let keys = CFString::from_static_str("State:/Network/Interface/.*/IPv[46]");
        let keys = CFArray::from_objects(&[&*keys]);
        let told = SCDynamicStoreSetNotificationKeys(store, ptr::null(), &keys)
            && SCDynamicStoreSetDispatchQueue(store, DispatchQueue::main());
        assert!(told, "the system tells of its addresses");
    });
}

#[link(name = "SystemConfiguration", kind = "framework")]
unsafe extern "C" {
    fn SCDynamicStoreCreate(
        allocator: *const c_void,
        name: &CFString,
        changed: unsafe extern "C-unwind" fn(*const c_void, *const c_void, *mut c_void),
        context: *const c_void,
    ) -> *const c_void;
    fn SCDynamicStoreSetNotificationKeys(
        store: *const c_void,
        keys: *const c_void,
        patterns: &CFArray<CFString>,
    ) -> bool;
    fn SCDynamicStoreSetDispatchQueue(store: *const c_void, queue: &DispatchQueue) -> bool;
}

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_endpoint_create_host(host: *const c_char, port: *const c_char) -> *mut AnyObject;
    fn nw_proxy_config_create_socksv5(at: *const AnyObject) -> *mut AnyObject;
    fn nw_proxy_config_set_failover_allowed(config: *const AnyObject, allowed: bool);
    fn nw_proxy_config_add_match_domain(config: *const AnyObject, name: *const c_char);
}

/// Sends what a store's pages ask for through a SOCKS proxy on this Mac: all
/// of it, or only names under `localhost` and `names`. With no failover: a
/// page that cannot reach its device fails rather than loading from somewhere
/// else.
fn send_through(data: &WKWebsiteDataStore, port: u16, names: Option<&[String]>) {
    let port = CString::new(port.to_string()).expect("digits");
    unsafe {
        let at = nw_endpoint_create_host(c"127.0.0.1".as_ptr(), port.as_ptr());
        let at = Retained::from_raw(at).expect("it is an address");
        let config = Retained::from_raw(nw_proxy_config_create_socksv5(&*at));
        let config = config.expect("it is a proxy");
        nw_proxy_config_set_failover_allowed(&*config, false);
        if let Some(names) = names {
            nw_proxy_config_add_match_domain(&*config, c"localhost".as_ptr());
            for name in names.iter().flat_map(|it| CString::new(it.as_str())) {
                nw_proxy_config_add_match_domain(&*config, name.as_ptr());
            }
        }
        let all = NSArray::from_retained_slice(&[config]);
        let _: () = msg_send![data, setProxyConfigurations: &*all];
    }
}

const WATCHED: [&str; 6] = [
    "URL",
    "title",
    "estimatedProgress",
    "loading",
    "canGoBack",
    "canGoForward",
];

struct Watching {
    may_go: Rc<dyn Fn(&str) -> bool>,
    said: Rc<dyn Fn(Said)>,
    standing: RefCell<Standing>,
    /// The page it still holds from before one that did not load, which is
    /// not in its history: back from that failure is this one again.
    failed: RefCell<Option<Retained<WKBackForwardListItem>>>,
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
        fn failed_to_start(&self, web: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            if let Some(failing) = self.failed(error) {
                let held = unsafe { web.backForwardList().currentItem() };
                let other = held.filter(|it| address(Some(&*unsafe { it.URL() })) != failing);
                self.ivars().failed.replace(other);
                self.stands(web);
            }
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed_later(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            let _ = self.failed(error);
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
        fn alert(&self, web: &WKWebView, words: &NSString, by: &WKFrameInfo, done: &DynBlock<dyn Fn()>) {
            let done = done.copy();
            dialog(web, by, words, false, None, move |_| done.call(()));
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(
            &self,
            web: &WKWebView,
            words: &NSString,
            by: &WKFrameInfo,
            done: &DynBlock<dyn Fn(objc2::runtime::Bool)>,
        ) {
            let done = done.copy();
            dialog(web, by, words, true, None, move |it| done.call((it.is_some().into(),)));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompt(
            &self,
            web: &WKWebView,
            words: &NSString,
            first: Option<&NSString>,
            by: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSString)>,
        ) {
            let done = done.copy();
            let first = first.unwrap_or(ns_string!(""));
            dialog(web, by, words, true, Some(first), move |it| {
                done.call((it.map_or(ptr::null_mut(), Retained::autorelease_return),));
            });
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn choose_files(
            &self,
            web: &WKWebView,
            how: &WKOpenPanelParameters,
            by: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            let asks = format!("{} asks for files", site(by));
            let Some(window) = asks_over(web, &asks) else {
                return done.call((ptr::null_mut(),));
            };
            let panel = NSOpenPanel::openPanel(self.mtm());
            panel.setMessage(Some(&NSString::from_str(&asks)));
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
                back: web.canGoBack() || self.out_of_failure(web),
                forward: web.canGoForward(),
                title: web.title().map_or(String::new(), |it| it.to_string()),
            }
        };
        if self.ivars().standing.replace(now.clone()) != now {
            self.say(Said::Stands(now));
        }
    }

    /// Whether back is out of a failure, to the page it still holds.
    fn out_of_failure(&self, web: &WKWebView) -> bool {
        let held = unsafe { web.backForwardList().currentItem() };
        *self.ivars().failed.borrow() == held && held.is_some()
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

    /// Tells of it, and gives the address that failed, unless the load was
    /// only given up.
    fn failed(&self, error: &NSError) -> Option<Option<String>> {
        let domain = error.domain().to_string();
        // 102 is WebKit's own for a load a policy ended.
        let gave_up = &*error.domain() == unsafe { NSURLErrorDomain }
            && error.code() == NSURLErrorCancelled
            || domain == "WebKitErrorDomain" && error.code() == 102;
        if gave_up {
            self.say(Said::GaveUp);
            return None;
        }
        let failing = error
            .userInfo()
            .objectForKey(unsafe { NSURLErrorFailingURLErrorKey });
        let failing = failing.and_then(|it| it.downcast::<NSURL>().ok());
        let failing = address(failing.as_deref());
        self.say(Said::Failed {
            address: failing.clone(),
            why: error.localizedDescription().to_string(),
        });
        Some(failing)
    }
}

fn address(url: Option<&NSURL>) -> Option<String> {
    Some(url?.absoluteString()?.to_string())
}

/// Whose words a frame's are, for a person to judge them by: they come up in
/// a dialog that looks like the app's own.
fn site(frame: &WKFrameInfo) -> String {
    let (scheme, host, port) = unsafe {
        let origin = frame.securityOrigin();
        (origin.protocol(), origin.host(), origin.port())
    };
    match (&*scheme.to_string(), port) {
        // A file's page, or a frame cut off from its own site.
        (it, _) if !matches!(it, "http" | "https") => "This page".into(),
        (_, 0) => host.to_string(),
        _ => format!("{host}:{port}"),
    }
}

/// The window to ask something over, if the page is in sight there: a person
/// would take what another asks for this one's.
fn asks_over(web: &WKWebView, _what: &str) -> Option<Retained<NSWindow>> {
    let window = web.window().filter(|it| it.isVisible())?;
    if web.isHiddenOrHasHiddenAncestor() {
        return None;
    }
    // The system may pull a sheet, and its window with it, onto a display.
    #[cfg(feature = "unseen")]
    if crate::unseen::is(&window) {
        crate::unseen::asks(_what);
        return None;
    }
    Some(window)
}

/// Asks the person for a page, over its window: `done` is given the field's
/// words, empty without one, or nothing for Cancel. A page out of sight is
/// answered as cancelled.
fn dialog(
    web: &WKWebView,
    by: &WKFrameInfo,
    words: &NSString,
    cancels: bool,
    field: Option<&NSString>,
    done: impl Fn(Option<Retained<NSString>>) + 'static,
) {
    let says = format!("{} says", site(by));
    let Some(window) = asks_over(web, &format!("{says}: {words}")) else {
        return done(None);
    };
    let mtm = web.mtm();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(&says));
    alert.setInformativeText(words);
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

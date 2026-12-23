//! Pages an agent's device serves, and `.html` files it wrote, shown here
//! as a browser shows them, with `localhost` meaning the agent's device and
//! never the one in the person's hand.
//!
//! A page is this app's, named by a number of its own: a tab on a desk, a
//! page over the chat on a phone. Native code draws it in a web view and
//! reports what the web view did; the core says where it goes and why it
//! shows nothing. A preview's page loads through a proxy on this device
//! (one for each workspace, shared by all its pages, as they share one
//! store of web data) that opens every connection on the workspace's
//! device. An `.html` file's page reads each file it asks for from the
//! agent's device, and needs no proxy.
//!
//! Apple's web views never send the literal loopback names to a proxy, so a
//! preview loads the workspace's own name under `.localhost` in their place
//! (`crate::preview_link`), and the address field reads it as `localhost`.

pub mod page_file;
mod proxies;
mod rules;
pub mod target;
mod view;

use std::collections::BTreeMap;

pub use proxies::Proxies;
pub use rules::target;
pub use view::{PageKind, PageView, PreviewsView, ServedPage};

pub use crate::PreviewTarget;
use crate::kit::{Edit, Field, Listening, Ms};

/// What a person does to a chat's pages, and what their web views report.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PreviewsAct {
    /// A link pressed in the chat, or printed by one of its shells.
    Link {
        url: String,
    },
    /// "Open as Preview" from a link's menu: the link as written, its host
    /// sent to the agent's device. For names of the developer's own that
    /// mean their machine (`myapp.test`).
    AsPreview {
        url: String,
    },
    /// A blank page of the agent's workspace.
    Browse,
    /// The person writes in a page's address field.
    Type {
        page: u64,
        edit: Edit,
    },
    /// What the person typed into a page's address field, with Go.
    Go {
        page: u64,
        typed: String,
    },
    /// Reload, or Try Again.
    Reload {
        page: u64,
    },
    Close {
        page: u64,
    },
    CopyAddress {
        page: u64,
    },
    /// The notice, or the word that the page loaded again, put away.
    Dismiss {
        page: u64,
    },
    /// The web view started loading a page in the page's place.
    Started {
        page: u64,
    },
    /// The web view's address moved.
    At {
        page: u64,
        url: String,
    },
    /// The web view finished loading.
    Loaded {
        page: u64,
    },
    /// The web view gave up on a page, naming the address it failed at when
    /// it knows.
    NotLoaded {
        page: u64,
        url: Option<String>,
        why: NotLoaded,
    },
    /// A navigation of the page's own that [`page_may_go`] kept from it;
    /// `post` when it sent a form.
    Went {
        page: u64,
        url: String,
        post: bool,
    },
    /// The page itself called a literal loopback address, which a web view
    /// cannot send to the agent's device.
    Called {
        page: u64,
        address: String,
    },
    /// The page's process went away, as the system does to free memory.
    Stopped {
        page: u64,
    },
    /// The page of an `.html` file asked for a file at this path on the
    /// agent's device, as the platform numbers the request.
    Read {
        page: u64,
        request: u64,
        path: String,
    },
}

/// Why a web view gave up on a page.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NotLoaded {
    /// Another load took its place, or the person stopped it: no failure.
    GivenUp,
    /// In the web view's own words.
    Failed(String),
}

/// What something done to pages means for the rest of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum PreviewsNews {
    /// A page was opened: it goes in front.
    Shown(u64),
    /// A page goes where its address field said, and what is typed next is
    /// for it.
    Visited(u64),
}

/// Why a page shows nothing. Each client words it, naming the device.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PageProblem {
    /// The device answered, and nothing listens on the port.
    NothingListening { port: u16 },
    /// Only the relay reaches the device, and that needs a subscription.
    PlanLapsed,
    /// The address is not the device's own.
    NotTheDevice { address: String },
    /// The device cannot be reached; the page loads by itself once it is.
    Unreachable,
    /// The device refused, in its own words.
    Refused { address: String, said: String },
    /// The web view could not load it, in its own words.
    NotLoaded { said: String },
    /// Its process stopped twice in a row: Reload is the person's to press.
    Stopped,
    /// No proxy could listen on this device, in the system's words.
    NoProxy { said: String },
}

/// Where a page's web view is to go, numbered: a web view does what a
/// number it has not done yet says, and one made afresh (a page shown again
/// on a phone) loads where the page was.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PageGo {
    pub number: u64,
    pub to: PageTo,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PageTo {
    Address(String),
    /// The `.html` file at this path, at the address the platform gives
    /// such files.
    File(String),
    /// The page it is at, loaded again.
    Again,
}

/// The pages of one chat.
#[derive(Debug, Default)]
pub struct Previews {
    pages: Vec<Page>,
    made: u64,
    /// The agent was at work when it was last heard of.
    worked: bool,
}

#[derive(Debug)]
struct Page {
    id: u64,
    of: Of,
    /// What the address field holds: where the page is, but for what the
    /// person writes while the field has the keyboard.
    typed: Field,
    /// What was typed that is no address, while the field still has it.
    mistyped: Option<String>,
    go: Option<PageGo>,
    /// The address last asked for, or that failed: what Reload tries, as
    /// the web view still holds the page before it.
    asked: Option<PageTo>,
    /// Where the web view is.
    at: Option<String>,
    failure: Option<PageProblem>,
    /// When the device that could not be reached is tried again.
    retry: Option<Ms>,
    /// How long the next try waits: it doubles while the device stays out
    /// of reach, since a link can read as up a moment before it is.
    pause: Ms,
    /// A try is under way, and the failure stays up until it loads.
    retrying: bool,
    /// The first literal loopback address the page called since it loaded.
    notice: Option<String>,
    /// It loaded again because the app was away long enough for its
    /// connections to end.
    reloaded: bool,
    /// When its process last stopped.
    stopped: Option<Ms>,
    reads: Vec<PageRead>,
    /// The files an `.html` file's page is made of, by path, as they were
    /// when it read them.
    made_of: BTreeMap<String, FileAsRead>,
    /// Asked after the agent worked, whether any of them is another now.
    looks: Vec<(String, Listening<wire::ReadFileResponse>)>,
}

/// What tells a file from the same one written again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileAsRead {
    size: u64,
    modified_ms: i64,
}

#[derive(Clone, Debug, PartialEq)]
enum Of {
    /// Pages of the workspace, through its proxy.
    Preview(PreviewTarget),
    /// An `.html` file on the agent's device and the files beside it.
    File { path: String },
}

#[derive(Debug)]
struct PageRead {
    request: u64,
    stream: Listening<wire::ReadFileResponse>,
    bytes: Vec<u8>,
    path: String,
}

impl Previews {
    /// Whether closing them would lose anything: a page is the person's.
    pub fn holds(&self) -> bool {
        !self.pages.is_empty()
    }

    pub fn ids(&self) -> impl Iterator<Item = u64> {
        self.pages.iter().map(|page| page.id)
    }

    /// Whether nothing has been opened on the page yet.
    pub fn blank(&self, page: u64) -> bool {
        self.page(page).is_some_and(|page| page.go.is_none())
    }

    /// The workspaces whose proxies its pages use.
    pub(crate) fn workspaces(&self) -> impl Iterator<Item = &PreviewTarget> {
        self.pages.iter().filter_map(|page| match &page.of {
            Of::Preview(target) => Some(target),
            Of::File { .. } => None,
        })
    }

    fn page(&self, id: u64) -> Option<&Page> {
        self.pages.iter().find(|page| page.id == id)
    }

    fn page_mut(&mut self, id: u64) -> Option<&mut Page> {
        self.pages.iter_mut().find(|page| page.id == id)
    }
}

/// Whether a page may go to `url` by itself: a link followed, a redirect,
/// a form sent. Asked by the web view before each navigation of the whole
/// page, which cannot wait for the core; one it may not make is cancelled
/// and handed to [`PreviewsAct::Went`]. The platform's own address for an
/// `.html` file's files is its own, and never asked about.
///
/// A literal loopback address here would mean this device, so the core
/// sends it to the workspace's name instead, or from a file, which has no
/// workspace, to wherever the same link in the chat goes. Only a mail link
/// leaves the app: a page gets no say in opening any other app.
pub fn page_may_go(url: &str) -> bool {
    let scheme = url
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    match scheme.as_deref() {
        Some("http" | "https") => !literal_loopback(url),
        Some("about" | "blob" | "data") => true,
        _ => false,
    }
}

/// Whether `url` names a literal loopback address: `localhost`, a loopback
/// address, or the address a dev server prints when it listens on every
/// interface.
fn literal_loopback(url: &str) -> bool {
    // A re-pointed address differs only where the host was a literal one.
    crate::preview_link(url, "x.localhost").is_some_and(|there| there != url)
}

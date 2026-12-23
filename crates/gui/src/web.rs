//! What an app and a window say to each other of web pages. The system's own
//! browser draws them, each by a number of the app's; a frame says where one
//! shows ([`crate::paint::PagePlace`]).

use std::rc::Rc;

/// How a page is made.
pub struct NewPage {
    /// What its sites are remembered under, the same for pages that share
    /// their sign-ins; nothing is remembered without one.
    pub remembered: Option<[u8; 16]>,
    pub proxy: Option<Proxy>,
    /// Whether it may reach servers on this device.
    pub this_device: bool,
    /// The scheme whose addresses the app answers itself ([`Said::Asks`]).
    pub answered: Option<&'static str>,
    /// Whether the page may go to an address by itself. One it may not is
    /// told ([`Said::Went`]) and goes nowhere.
    pub may_go: Rc<dyn Fn(&str) -> bool>,
    pub said: Rc<dyn Fn(Said)>,
}

/// Another device's SOCKS proxy, on this machine, for every name under
/// `localhost` and `names`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proxy {
    pub port: u16,
    pub names: Vec<String>,
}

/// Where a page is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Visit {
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
    /// It called an address that is this device, and may not have reached it.
    CalledThisDevice {
        host: String,
    },
    /// It wants something under the scheme the app answers for, and waits for
    /// an [`Answer`] with this number.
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

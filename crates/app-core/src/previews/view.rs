//! What a chat's pages show.

use super::rules::{here, target};
use super::{Of, Page, PageGo, PageProblem, PageTo, Previews, PreviewsAct, Proxies};
use crate::kit::{ChatId, Given, Told};
use crate::{Act, Offer};

#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct PreviewsView {
    /// The device the agent's pages open on; none when it cannot be
    /// previewed, so that nothing offers to open one, and the tools say
    /// which experiments the device needs.
    pub device: Option<String>,
    pub pages: Vec<PageView>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PageView {
    pub id: u64,
    pub kind: PageKind,
    /// Where its web view goes; none until there is somewhere to go, and
    /// for a preview until its proxy listens.
    pub go: Option<PageGo>,
    /// As the address field reads it: the workspace's name as `localhost`,
    /// the address that failed after a failure, an `.html` file's name.
    pub address: String,
    /// What its address field holds, which the page's going elsewhere leaves
    /// alone while the person writes there.
    pub typed: Given,
    /// Goes where that says.
    pub visit: Offer,
    /// What was typed, where that is neither a port nor an address.
    pub mistyped: Option<String>,
    pub failure: Option<PageProblem>,
    /// A literal loopback address the page called, which reaches this
    /// device and not the agent's.
    pub notice: Option<String>,
    /// It loaded again because the app was away long enough for its
    /// connections to end.
    pub reloaded: bool,
    /// The agent runs on this device: a literal loopback address reaches
    /// it, and nothing need be kept from the page.
    pub here: bool,
    pub reload: Offer,
    pub copy_address: Offer,
    pub dismiss: Offer,
    pub close: Offer,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PageKind {
    /// Pages of the workspace, sent through the proxy on `port`: names
    /// under `localhost`, and those of the developer's own in `names`.
    /// Its web data is kept under the profile and `workspace_id`.
    Preview {
        device: String,
        workspace_id: String,
        label: String,
        port: Option<u16>,
        names: Vec<String>,
    },
    /// An `.html` file on the agent's device; the files it asks for are
    /// read from beside it.
    File { path: String },
}

impl Previews {
    pub fn view(&self, chat: &ChatId, proxies: &Proxies, told: &Told) -> Option<PreviewsView> {
        let device = target(chat, told).map(|target| target.device);
        if device.is_none() && self.pages.is_empty() {
            return None;
        }
        let here = here(chat, told);
        let pages = self.pages.iter().map(|page| page.view(chat, proxies, here));
        Some(PreviewsView {
            device,
            pages: pages.collect(),
        })
    }
}

impl Previews {
    /// What a page is called: its file, or where it is, from the port on.
    /// Every page is on `localhost`, so that tells none from another.
    pub fn name(&self, page: u64) -> Option<String> {
        let address = self.pages.iter().find(|it| it.id == page)?.address();
        let name = address.strip_prefix("localhost:").unwrap_or(&address);
        (!name.is_empty()).then(|| name.to_owned())
    }
}

impl Page {
    fn view(&self, chat: &ChatId, proxies: &Proxies, here: bool) -> PageView {
        let act = |act| Offer::Ready(Act::Previews(chat.clone(), act));
        let page = self.id;
        let (kind, go, failure) = match &self.of {
            Of::Preview(target) => {
                let proxy = proxies.of(&chat.profile, &target.workspace_id);
                let port = proxy.and_then(|proxy| proxy.port);
                let not_opened = proxy.and_then(|proxy| proxy.not_opened.clone());
                let kind = PageKind::Preview {
                    device: target.device.clone(),
                    workspace_id: target.workspace_id.clone(),
                    label: target.label.clone(),
                    port,
                    names: proxy.map_or(Vec::new(), |proxy| proxy.names.iter().cloned().collect()),
                };
                let failure =
                    (self.failure.clone()).or(not_opened.map(|said| PageProblem::NoProxy { said }));
                (kind, self.go.clone().filter(|_| port.is_some()), failure)
            }
            Of::File { path } => {
                let kind = PageKind::File { path: path.clone() };
                (kind, self.go.clone(), self.failure.clone())
            }
        };
        let can_reload = self.at.is_some() || self.asked.is_some();
        PageView {
            id: page,
            kind,
            go,
            address: self.address(),
            typed: self.typed.given(),
            visit: match self.typed.words().text.trim() {
                "" => Offer::Hidden,
                typed => act(PreviewsAct::Go {
                    page,
                    typed: typed.to_owned(),
                }),
            },
            mistyped: self.mistyped.clone(),
            failure,
            notice: self.notice.clone(),
            reloaded: self.reloaded,
            here,
            reload: match can_reload {
                true => act(PreviewsAct::Reload { page }),
                false => Offer::Hidden,
            },
            copy_address: match &self.at {
                Some(_) => act(PreviewsAct::CopyAddress { page }),
                None => Offer::Hidden,
            },
            dismiss: match self.mistyped.is_some() || self.notice.is_some() || self.reloaded {
                true => act(PreviewsAct::Dismiss { page }),
                false => Offer::Hidden,
            },
            close: act(PreviewsAct::Close { page }),
        }
    }

    pub(super) fn address(&self) -> String {
        let shown = |url: &str| match &self.of {
            Of::Preview(target) => crate::shown_address(url, &target.name),
            Of::File { path } => file_name(path).to_owned(),
        };
        let failed = match (&self.failure, &self.asked) {
            (Some(_), Some(PageTo::Address(url))) => Some(url),
            _ => None,
        };
        match (failed.or(self.at.as_ref()), &self.of, &self.asked) {
            (Some(url), _, _) => shown(url),
            (None, Of::File { path }, _) => file_name(path).to_owned(),
            (None, _, Some(PageTo::Address(url))) => shown(url),
            (None, _, _) => String::new(),
        }
    }
}

/// The last part of a path, on any device.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

//! What is done to pages, and what becomes of them.

use std::collections::BTreeMap;

use wire::FileHead;
use wire::read_file_response::Part;

use super::proxies::host_and_port;
use super::target::typed_port;
use super::{
    FileAsRead, NotLoaded, Of, Page, PageGo, PageProblem, PageRead, PageTo, PreviewTarget,
    Previews, PreviewsAct, PreviewsNews, Proxies, literal_loopback,
};
use crate::kit::{ChatId, Cx, Effect, Field, KeysTarget, Ms, PageFile, Told, Words};
use crate::{TypedAddress, preview_link, typed_address};

/// How long the first quiet try of a device out of reach waits.
const FIRST_TRY: Ms = 500;
const LONGEST_TRY: Ms = 8_000;
/// A page whose process stops again this soon is left for the person to
/// reload: loading it again would only stop it again.
const STOPS_AGAIN: Ms = 10_000;

impl Previews {
    pub fn act(
        &mut self,
        chat: &ChatId,
        act: PreviewsAct,
        proxies: &mut Proxies,
        cx: &mut Cx<'_>,
    ) -> Option<PreviewsNews> {
        if let Some(page) = reported(&act) {
            let here = here(chat, cx.told());
            let page = self.page_mut(page)?;
            let proxy = match &page.of {
                Of::Preview(target) => proxies.of(&chat.profile, &target.workspace_id),
                Of::File { .. } => None,
            };
            page.report(act, here, cx.now, |url| proxy?.problem_about(url));
            return None;
        }
        match act {
            PreviewsAct::Link { url } => return self.link(chat, url, proxies, cx),
            PreviewsAct::AsPreview { url } => {
                let target = target(chat, cx.told())?;
                proxies.open(&chat.profile, &target, cx);
                if let Some((host, _)) = host_and_port(&url) {
                    proxies.allow(&chat.profile, &target.workspace_id, &host);
                }
                let page = self.add(Of::Preview(target));
                page.open(PageTo::Address(url));
                return Some(PreviewsNews::Shown(page.id));
            }
            PreviewsAct::Browse => {
                let target = target(chat, cx.told())?;
                proxies.open(&chat.profile, &target, cx);
                return Some(PreviewsNews::Shown(self.add(Of::Preview(target)).id));
            }
            PreviewsAct::Type { page, edit } => {
                if let Some(page) = self.page_mut(page) {
                    page.typed.edit(edit);
                    page.mistyped = None;
                }
            }
            PreviewsAct::Go { page: id, typed } => {
                let gone = self.typed(chat, id, &typed, proxies, cx);
                let page = self.page_mut(id)?;
                let Some(news) = gone else {
                    page.mistyped = Some(typed.trim().to_owned()).filter(|it| !it.is_empty());
                    return None;
                };
                page.level();
                return news.or(page.go.as_ref().map(|_| PreviewsNews::Visited(id)));
            }
            PreviewsAct::Went { page, url, post } => {
                return self.went(chat, page, url, post, proxies, cx);
            }
            PreviewsAct::Close { page } => self.pages.retain(|it| it.id != page),
            PreviewsAct::Read {
                page,
                request,
                path,
            } => {
                let page = self.page_mut(page);
                if let Some(page) = page.filter(|page| matches!(page.of, Of::File { .. })) {
                    let device = cx.host(&chat.profile, &chat.agent.host);
                    let stream = device.listen(wire::ReadFileRequest { path: path.clone() });
                    page.reads.push(PageRead {
                        request,
                        stream,
                        bytes: Vec::new(),
                        path,
                    });
                }
            }
            PreviewsAct::CopyAddress { page } => {
                let at = self.page(page).and_then(|page| page.at.clone());
                if let Some(at) = at {
                    cx.effect(Effect::Copy(at));
                }
            }
            _ => {}
        }
        None
    }

    /// Opens a pressed link: one that means the agent's device in its
    /// preview, when it has one; a web or mail link anywhere else in the
    /// system's browser.
    fn link(
        &mut self,
        chat: &ChatId,
        url: String,
        proxies: &mut Proxies,
        cx: &mut Cx<'_>,
    ) -> Option<PreviewsNews> {
        let target = target(chat, cx.told());
        let there = (target.as_ref()).and_then(|target| preview_link(&url, &target.name));
        let (Some(target), Some(there)) = (target, there) else {
            if crate::feed::opens(&url) {
                cx.effect(Effect::OpenUrl(url));
            }
            return None;
        };
        proxies.open(&chat.profile, &target, cx);
        let page = self.add(Of::Preview(target));
        page.open(PageTo::Address(there));
        Some(PreviewsNews::Shown(page.id))
    }

    /// Opens an `.html` file of the agent's device as a page.
    pub fn open_file(&mut self, path: String) -> PreviewsNews {
        let page = self.add(Of::File { path: path.clone() });
        page.open(PageTo::File(path));
        PreviewsNews::Shown(page.id)
    }

    fn add(&mut self, of: Of) -> &mut Page {
        self.made += 1;
        self.pages.push(Page::new(self.made, of));
        self.pages.last_mut().expect("just added")
    }

    /// What the person typed into a page's address field: the workspace's
    /// own addresses in the preview, anywhere else in the system's browser.
    /// An `.html` file's page has no workspace: what is typed there goes
    /// where the same address pressed in the chat goes, except that a port
    /// alone never opens on this device. None when it goes nowhere.
    fn typed(
        &mut self,
        chat: &ChatId,
        page: u64,
        typed: &str,
        proxies: &mut Proxies,
        cx: &mut Cx<'_>,
    ) -> Option<Option<PreviewsNews>> {
        let name = match &self.page(page)?.of {
            Of::Preview(target) => {
                match typed_address(typed, &target.name)? {
                    TypedAddress::Preview { url } => {
                        self.page_mut(page)?.open(PageTo::Address(url));
                    }
                    TypedAddress::Elsewhere { url } => cx.effect(Effect::OpenUrl(url)),
                }
                return Some(None);
            }
            Of::File { .. } => target(chat, cx.told()).map(|target| target.name),
        };
        if name.is_none() && typed_port(typed.trim()).is_some() {
            return None;
        }
        let url = match typed_address(typed, name.as_deref().unwrap_or("localhost"))? {
            TypedAddress::Preview { url } | TypedAddress::Elsewhere { url } => url,
        };
        Some(self.link(chat, url, proxies, cx))
    }

    /// A navigation the page could not make by itself.
    fn went(
        &mut self,
        chat: &ChatId,
        page: u64,
        url: String,
        post: bool,
        proxies: &mut Proxies,
        cx: &mut Cx<'_>,
    ) -> Option<PreviewsNews> {
        let scheme = url
            .split_once(':')
            .map(|(scheme, _)| scheme.to_ascii_lowercase());
        if scheme.as_deref() == Some("mailto") {
            cx.effect(Effect::OpenUrl(url));
            return None;
        }
        let web = matches!(scheme.as_deref(), Some("http" | "https"));
        if !web || !literal_loopback(&url) {
            return None;
        }
        let here = here(chat, cx.told());
        let page = self.page_mut(page)?;
        // What a form sent cannot go on by its address alone: it is said
        // not to have gone, as any other call to this device is.
        if post {
            let (host, port) = host_and_port(&url)?;
            page.called(format!("{host}:{port}"), here);
            return None;
        }
        match &page.of {
            Of::Preview(target) => {
                let there = preview_link(&url, &target.name)?;
                page.open(PageTo::Address(there));
                None
            }
            Of::File { .. } => self.link(chat, url, proxies, cx),
        }
    }

    pub fn settle(&mut self, chat: &ChatId, proxies: &Proxies, cx: &mut Cx<'_>) {
        let fleet = cx.told().fleet_so_far(&chat.profile);
        let agent = fleet.and_then(|fleet| fleet.agent(&chat.agent));
        let works = agent.is_some_and(|agent| agent.phase() == wire::Phase::Working);
        let stopped = std::mem::replace(&mut self.worked, works) && !works;
        for page in &mut self.pages {
            if stopped {
                page.look(chat, cx);
            }
            page.looked(cx);
            let writes = KeysTarget::Address(chat.clone(), page.id);
            if cx.keys().at() != Some(&writes) {
                page.level();
            }
            if let Some(at) = page.retry {
                if at <= cx.now {
                    page.retry = None;
                    if page.failure == Some(PageProblem::Unreachable)
                        && let Some(asked) = page.asked.clone()
                    {
                        page.retrying = true;
                        page.load(asked);
                    }
                } else {
                    cx.wake(at);
                }
            }
            if let Of::Preview(target) = &page.of
                && let Some(proxy) = proxies.of(&chat.profile, &target.workspace_id)
                && proxy.cut
                && page.failure.is_none()
                && page.at.is_some()
            {
                page.load(PageTo::Again);
                page.reloaded = true;
            }
            let made_of = &mut page.made_of;
            page.reads.retain_mut(|read| read.settle(made_of, cx));
        }
    }
}

impl Page {
    fn new(id: u64, of: Of) -> Self {
        Self {
            id,
            of,
            typed: Field::default(),
            mistyped: None,
            go: None,
            asked: None,
            at: None,
            failure: None,
            retry: None,
            pause: FIRST_TRY,
            retrying: false,
            notice: None,
            reloaded: false,
            stopped: None,
            reads: Vec::new(),
            made_of: BTreeMap::new(),
            looks: Vec::new(),
        }
    }

    /// Asks how the files it is made of are now that the agent has worked. A
    /// preview's server says itself what changed, where it cares to.
    fn look(&mut self, chat: &ChatId, cx: &mut Cx<'_>) {
        let files = self.made_of.keys().cloned();
        let ask = files.map(|path| {
            let device = cx.host(&chat.profile, &chat.agent.host);
            let stream = device.listen(wire::ReadFileRequest { path: path.clone() });
            (path, stream)
        });
        self.looks = ask.collect();
    }

    /// Loads it again if one of its files was written since. Only how a file
    /// is comes first, and the rest of it is not waited for.
    fn looked(&mut self, cx: &mut Cx<'_>) {
        let mut another = false;
        let made_of = &self.made_of;
        self.looks.retain_mut(|(path, stream)| {
            let Some(part) = cx.next(stream) else {
                return cx.ended(stream).is_none();
            };
            if let Some(Part::Head(head)) = &part.part {
                another |= made_of.get(path) != Some(&FileAsRead::of(head));
            }
            false
        });
        if another {
            self.load(PageTo::Again);
        }
    }

    /// Has the address field say where the page is.
    fn level(&mut self) {
        let address = self.address();
        self.mistyped = None;
        if self.typed.words().text != address {
            self.typed.give(Words::plain(address));
        }
    }

    /// Goes somewhere the person asked for: whatever was being tried again
    /// is not.
    fn open(&mut self, to: PageTo) {
        self.retry = None;
        self.retrying = false;
        self.pause = FIRST_TRY;
        self.load(to);
    }

    fn load(&mut self, to: PageTo) {
        self.made_of.clear();
        self.looks.clear();
        if to != PageTo::Again {
            self.asked = Some(to.clone());
        }
        let number = self.go.as_ref().map_or(1, |go| go.number + 1);
        self.go = Some(PageGo { number, to });
        if !self.retrying {
            self.reloaded = false;
            self.failure = None;
        }
    }

    fn called(&mut self, address: String, here: bool) {
        // A call to this device's own loopback reaches the agent's when the
        // agent runs here.
        if self.notice.is_none() && !here {
            self.notice = Some(address);
        }
    }

    /// What the web view reported. `problem` is the proxy's word on a
    /// connection to an address that failed, when it has one.
    fn report(
        &mut self,
        act: PreviewsAct,
        here: bool,
        now: Ms,
        problem: impl Fn(&str) -> Option<PageProblem>,
    ) {
        match act {
            // The web view still holds the page before one that failed:
            // the address that failed is tried.
            PreviewsAct::Reload { .. } => {
                let to = match (&self.failure, &self.at, &self.asked) {
                    (None, Some(_), _) => PageTo::Again,
                    (_, _, Some(asked)) => asked.clone(),
                    _ => return,
                };
                self.open(to);
            }
            PreviewsAct::Dismiss { .. } => {
                self.mistyped = None;
                self.notice = None;
                self.reloaded = false;
            }
            PreviewsAct::Started { .. } => {
                if !self.retrying {
                    self.failure = None;
                }
                self.notice = None;
            }
            PreviewsAct::At { url, .. } => {
                // A web view made afresh loads where the page was.
                if let Some(go) = &mut self.go {
                    go.to = PageTo::Address(url.clone());
                }
                self.at = Some(url);
            }
            PreviewsAct::Loaded { .. } => {
                self.retrying = false;
                self.retry = None;
                self.pause = FIRST_TRY;
                self.failure = None;
            }
            PreviewsAct::NotLoaded {
                why: NotLoaded::GivenUp,
                ..
            } => {}
            PreviewsAct::NotLoaded {
                url,
                why: NotLoaded::Failed(said),
                ..
            } => {
                self.retrying = false;
                if let Some(url) = &url {
                    self.asked = Some(PageTo::Address(url.clone()));
                }
                let about = url.as_deref().or(match &self.asked {
                    Some(PageTo::Address(url)) => Some(url),
                    _ => None,
                });
                let failure = about.and_then(&problem);
                let failure = failure.unwrap_or(PageProblem::NotLoaded { said });
                if failure == PageProblem::Unreachable && self.retry.is_none() {
                    self.retry = Some(now + self.pause);
                    self.pause = (self.pause * 2).min(LONGEST_TRY);
                }
                self.failure = Some(failure);
            }
            PreviewsAct::Called { address, .. } => self.called(address, here),
            PreviewsAct::Stopped { .. } => {
                let again = self.stopped.is_some_and(|then| now < then + STOPS_AGAIN);
                self.stopped = Some(now);
                if again {
                    if let Some(at) = self.at.clone() {
                        self.asked = Some(PageTo::Address(at));
                    }
                    self.failure = Some(PageProblem::Stopped);
                } else {
                    self.load(PageTo::Again);
                }
            }
            _ => {}
        }
    }
}

impl FileAsRead {
    fn of(head: &FileHead) -> Self {
        Self {
            size: head.size,
            modified_ms: head.modified_ms,
        }
    }
}

impl PageRead {
    /// Takes what came of the file, and answers the page once all of it
    /// has. Says whether it is still coming.
    fn settle(&mut self, made_of: &mut BTreeMap<String, FileAsRead>, cx: &mut Cx<'_>) -> bool {
        while let Some(part) = cx.next(&mut self.stream) {
            match part.part {
                Some(Part::Head(head)) => {
                    made_of.insert(self.path.clone(), FileAsRead::of(&head));
                }
                Some(Part::Bytes(bytes)) => self.bytes.extend(bytes),
                None => {}
            }
        }
        let answer = match cx.ended(&self.stream) {
            None => return true,
            Some(None) => PageFile::Read {
                mime: crate::page_mime(&self.path),
                bytes: std::mem::take(&mut self.bytes),
            },
            Some(Some(why)) => {
                let refused = match &why {
                    crate::kit::Failure::Refused(error) => Some(error),
                    _ => None,
                };
                PageFile::Not(crate::FilesProblem::of(refused, false))
            }
        };
        let request = self.request;
        cx.effect(Effect::PageFile { request, answer });
        false
    }
}

/// The page a report of its web view's, or a press on it, is about.
fn reported(act: &PreviewsAct) -> Option<u64> {
    match act {
        PreviewsAct::Reload { page }
        | PreviewsAct::Dismiss { page }
        | PreviewsAct::Started { page }
        | PreviewsAct::At { page, .. }
        | PreviewsAct::Loaded { page }
        | PreviewsAct::NotLoaded { page, .. }
        | PreviewsAct::Called { page, .. }
        | PreviewsAct::Stopped { page } => Some(*page),
        _ => None,
    }
}

/// Where the chat's agent's pages are previewed, when they can be.
pub fn target(chat: &ChatId, told: &Told) -> Option<PreviewTarget> {
    let fleet = told.fleet_so_far(&chat.profile)?;
    let agent = fleet.agent(&chat.agent)?;
    crate::preview_target(fleet, agent)
}

/// Whether the chat's agent runs on this device, where a literal loopback
/// address reaches it.
pub(super) fn here(chat: &ChatId, told: &Told) -> bool {
    let fleet = told.fleet_so_far(&chat.profile);
    let host = fleet.and_then(|fleet| fleet.host(&chat.agent.host));
    host.is_some_and(wire::HostEntry::here)
}

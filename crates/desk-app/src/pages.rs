//! The web pages open beside chats: each is made once it has somewhere to
//! go, follows what the core says of it, and tells the core what became of
//! it. One stays as it is while other tabs and chats are in front, until its
//! own tab is closed.

use std::cell::{Cell, Ref, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;

use app_core::Act;
use app_core::kit::{ChatId, Input, PageFile};
use app_core::previews::page_file::{page_path, page_url};
use app_core::previews::{NotLoaded, PageKind, PageTo, PageView, PreviewsAct, page_may_go};
use app_desk::{DeskIntent, DeskScreen};
use app_driver::Poster;
use aws_lc_rs::digest::{Context, SHA256};
use desk_ui::{PageNow, Pages};
use gui::web::{Answer, NewPage, Proxy, Said, Visit};

use crate::kept::{self, InOrder};
use crate::system;
use crate::system::page;

/// Where the files of an agent's `.html` pages are, for a page.
const FILES: &str = "amux-page://file";
const SCHEME: &str = "amux-page";

type Key = (ChatId, u64);

pub struct WebPages {
    core: Poster<DeskIntent>,
    open: RefCell<HashMap<Key, Open>>,
    made: Cell<u64>,
    now: Rc<RefCell<Pages>>,
    /// One stands otherwise than it was shown last.
    pub moved: Rc<Cell<bool>>,
    sites: Option<Sites>,
}

/// A page as it was last told to be.
struct Open {
    number: u64,
    /// The last [`app_core::previews::PageGo`] it was sent on.
    went: u64,
    proxy: Option<Proxy>,
}

impl WebPages {
    /// `sites` is where to write down whose sites something is remembered of;
    /// with none nothing is remembered.
    pub fn new(core: Poster<DeskIntent>, files: InOrder, sites: Option<PathBuf>) -> Self {
        Self {
            core,
            open: RefCell::default(),
            made: Cell::default(),
            now: Rc::default(),
            moved: Rc::default(),
            sites: sites.map(|file| Sites::new(file, files)),
        }
    }

    pub fn now(&self) -> Ref<'_, Pages> {
        self.now.borrow()
    }

    /// `open` is every page the core has; the screen has more of those of the
    /// chat it shows.
    pub fn follow(&self, open: &BTreeSet<Key>, screen: &DeskScreen) {
        let gone: Vec<_> = {
            let all = self.open.borrow();
            all.keys()
                .filter(|key| !open.contains(key))
                .cloned()
                .collect()
        };
        for key in gone {
            let closed = self.open.borrow_mut().remove(&key);
            self.now.borrow_mut().remove(&key);
            if let Some(closed) = closed {
                page::close(closed.number);
            }
        }
        for (chat, pane) in &screen.chats {
            for page in pane.previews.iter().flat_map(|it| &it.pages) {
                self.level(chat, page);
            }
        }
    }

    fn level(&self, chat: &ChatId, view: &PageView) {
        let Some(go) = &view.go else { return };
        let through = proxy(&view.kind);
        let key = (chat.clone(), view.id);
        let was = {
            let mut open = self.open.borrow_mut();
            open.get_mut(&key).map(|it| {
                let proxy = std::mem::replace(&mut it.proxy, through.clone());
                (it.number, std::mem::replace(&mut it.went, go.number), proxy)
            })
        };
        let (number, went) = match was {
            Some((number, went, before)) => {
                if let Some(through) = through.filter(|it| before.as_ref() != Some(it)) {
                    page::proxy(number, through);
                }
                (number, went)
            }
            None => {
                let number = self.made.get() + 1;
                self.made.set(number);
                let made = Open {
                    number,
                    went: go.number,
                    proxy: through.clone(),
                };
                self.open.borrow_mut().insert(key.clone(), made);
                let now = PageNow {
                    number,
                    ..PageNow::default()
                };
                self.now.borrow_mut().insert(key, now);
                self.moved.set(true);
                page::open(number, self.made(chat, view, through));
                (number, 0)
            }
        };
        if went != go.number {
            page::go(
                number,
                match &go.to {
                    PageTo::Address(url) => Visit::To(url.clone()),
                    PageTo::File(path) => Visit::To(page_url(FILES, path)),
                    PageTo::Again => Visit::Again,
                },
            );
        }
    }

    fn made(&self, chat: &ChatId, view: &PageView, proxy: Option<Proxy>) -> NewPage {
        let remembered = match (&view.kind, &self.sites) {
            (PageKind::Preview { workspace_id, .. }, Some(sites)) => {
                Some(sites.of(&chat.profile, workspace_id))
            }
            _ => None,
        };
        let is_file = matches!(view.kind, PageKind::File { .. });
        let (core, chat, id) = (self.core.clone(), chat.clone(), view.id);
        let (now, moved) = (self.now.clone(), self.moved.clone());
        let at = RefCell::new(String::new());
        NewPage {
            remembered,
            proxy,
            this_device: view.here,
            answered: is_file.then_some(SCHEME),
            may_go: Rc::new(move |address| {
                is_file && address.starts_with(FILES) || page_may_go(address)
            }),
            said: Rc::new(move |said| {
                if let Said::Stands(stands) = &said {
                    if let Some(now) = now.borrow_mut().get_mut(&(chat.clone(), id)) {
                        now.back = stands.back;
                        now.forward = stands.forward;
                        now.loading = stands.loading.then_some(stands.progress);
                        now.title.clone_from(&stands.title);
                        moved.set(true);
                    }
                    // It tells of every step of a load.
                    let same = at.replace(stands.address.clone()) == stands.address;
                    if same || stands.address.is_empty() {
                        return system::wake();
                    }
                }
                match act(id, said) {
                    Ok(act) => core.post(Input::Intent(Act::Previews(chat.clone(), act).into())),
                    Err(request) => page::answer(request, Answer::Missing),
                }
                system::wake();
            }),
        }
    }

    pub fn answer(&self, request: u64, file: PageFile) {
        let with = match file {
            PageFile::Read { mime, bytes } => Answer::Found { mime, bytes },
            PageFile::Not(_) => Answer::Missing,
        };
        page::answer(request, with);
    }

    /// Forgets what sites of any other of the profile's workspaces left.
    pub fn keep_sites(&self, profile: &[u8], workspaces: &[String]) {
        if let Some(sites) = &self.sites {
            sites.keep(profile, workspaces);
        }
    }
}

/// What the core is told of it, or the request to turn away: one for a file
/// that no path names.
fn act(page: u64, said: Said) -> Result<PreviewsAct, u64> {
    Ok(match said {
        Said::Stands(now) => PreviewsAct::At {
            page,
            url: now.address,
        },
        Said::Started => PreviewsAct::Started { page },
        Said::Loaded => PreviewsAct::Loaded { page },
        Said::Failed { address, why } => PreviewsAct::NotLoaded {
            page,
            url: address,
            why: NotLoaded::Failed(why),
        },
        Said::GaveUp => PreviewsAct::NotLoaded {
            page,
            url: None,
            why: NotLoaded::GivenUp,
        },
        Said::Died => PreviewsAct::Stopped { page },
        Said::Went { address, form } => PreviewsAct::Went {
            page,
            url: address,
            post: form,
        },
        Said::CalledThisDevice { host } => PreviewsAct::Called {
            page,
            address: host,
        },
        Said::Asks { request, address } => {
            let path = address.strip_prefix(FILES);
            let path = path.and_then(|it| it.split(['?', '#']).next());
            let path = path.and_then(page_path).ok_or(request)?;
            PreviewsAct::Read {
                page,
                request,
                path,
            }
        }
    })
}

fn proxy(kind: &PageKind) -> Option<Proxy> {
    match kind {
        PageKind::Preview {
            port: Some(port),
            names,
            ..
        } => Some(Proxy {
            port: *port,
            names: names.clone(),
        }),
        _ => None,
    }
}

/// Which workspaces' sites have something remembered here, sign-ins among
/// it. The system keeps that under numbers of ours, and the numbers are
/// written down so that it can be found again to be removed.
struct Sites {
    file: PathBuf,
    files: InOrder,
    /// The profile and the number, as letters.
    all: Rc<RefCell<BTreeSet<(String, String)>>>,
}

impl Sites {
    fn new(file: PathBuf, files: InOrder) -> Self {
        let kept = std::fs::read_to_string(&file).unwrap_or_default();
        let kept = kept.lines().filter_map(|line| line.split_once(' '));
        let kept = kept.map(|(profile, id)| (profile.to_owned(), id.to_owned()));
        Self {
            file,
            files,
            all: Rc::new(RefCell::new(kept.collect())),
        }
    }

    /// What the sites of a workspace are remembered under: two profiles with
    /// the same one have their own.
    fn of(&self, profile: &[u8], workspace: &str) -> [u8; 16] {
        let id = site(profile, workspace);
        if self.all.borrow_mut().insert((hex(profile), hex(&id))) {
            write(&self.file, &self.files, &self.all.borrow());
        }
        id
    }

    fn keep(&self, profile: &[u8], workspaces: &[String]) {
        let kept: Vec<_> = workspaces
            .iter()
            .map(|it| hex(&site(profile, it)))
            .collect();
        let profile = hex(profile);
        let all = self.all.borrow().clone();
        let gone = all
            .into_iter()
            .filter(|(of, id)| *of == profile && !kept.contains(id));
        for site in gone {
            let Some(id) = unhex(&site.1) else { continue };
            let (file, files, all) = (self.file.clone(), self.files.clone(), self.all.clone());
            // What an open page still uses stays, for another time.
            page::forget(id, move |went| {
                if went && all.borrow_mut().remove(&site) {
                    write(&file, &files, &all.borrow());
                }
            });
        }
    }
}

fn write(file: &std::path::Path, files: &InOrder, all: &BTreeSet<(String, String)>) {
    let lines = all.iter().map(|(profile, id)| format!("{profile} {id}\n"));
    let (file, lines) = (file.to_owned(), lines.collect::<String>());
    files.then(move || {
        if let Err(error) = kept::keep(&file, Some(lines.as_bytes())) {
            eprintln!("could not keep whose sites are remembered: {error}");
        }
    });
}

fn site(profile: &[u8], workspace: &str) -> [u8; 16] {
    let mut hash = Context::new(&SHA256);
    for part in [b"amux pages".as_slice(), profile, workspace.as_bytes()] {
        hash.update(&(part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    let hash = hash.finish();
    hash.as_ref()[..16]
        .try_into()
        .expect("it is longer than that")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<[u8; 16]> {
    u128::from_str_radix(text, 16).ok().map(u128::to_be_bytes)
}

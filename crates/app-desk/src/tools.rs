//! The tool window beside a chat: its tabs, the one in front, and whether
//! it has the chat's room as well. Every chat has its own, kept until its
//! tabs are closed or its agent is settled and left.

use std::collections::BTreeSet;

use app_core::kit::ChatId;
use app_core::previews::PreviewsAct;
use app_core::terminals::TerminalsAct;
use app_core::{Act, Tool};

use crate::start::CodeStep;

/// What a tab shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shows {
    /// The tools there are to open one from.
    Choosing,
    Review,
    /// The folders, with a file beside them.
    Files,
    /// A file opened aside, by itself.
    File(u64),
    Terminal(u64),
    /// A page, of the agent's workspace or an `.html` file.
    Page(u64),
}

impl Shows {
    /// What of the chat it is; none while one is chosen.
    pub fn tool(&self) -> Option<Tool> {
        Some(match *self {
            Shows::Choosing => return None,
            Shows::Review => Tool::Review,
            Shows::Files => Tool::Files,
            Shows::File(id) => Tool::File(id),
            Shows::Terminal(view) => Tool::Terminal(view),
            Shows::Page(id) => Tool::Page(id),
        })
    }

    /// What closing its tab ends of the chat's: a terminal's view, as ✕
    /// does, which ends a shell idle at its prompt; a page, with its
    /// connections.
    pub(crate) fn closing(&self, chat: &ChatId) -> Option<Act> {
        let chat = chat.clone();
        match *self {
            Shows::Terminal(view) => Some(Act::Terminals(chat, TerminalsAct::Close { view })),
            Shows::Page(page) => Some(Act::Previews(chat, PreviewsAct::Close { page })),
            _ => None,
        }
    }
}

/// A page's own text size, in percent, and its bounds and steps, as
/// browsers have them.
const PAGE_USUAL: u32 = 100;
const PAGE_LEAST: u32 = 50;
const PAGE_MOST: u32 = 300;
const PAGE_STEP: u32 = 10;

#[derive(Debug)]
pub(crate) struct Tab {
    pub id: u64,
    pub shows: Shows,
    /// The file open beside the folders, in a tab of files.
    pub file: Option<u64>,
    /// A page's own text size, in percent.
    pub zoom: u32,
    /// When it was last shown, counted in shows: the one in front is the
    /// one shown last.
    looked: u64,
}

impl Tab {
    /// What of the chat the tab puts on screen.
    pub fn tools(&self) -> BTreeSet<Tool> {
        let tool = match self.shows {
            Shows::Choosing => return BTreeSet::new(),
            Shows::Review => Tool::Review,
            Shows::Files => {
                let file = self.file.map(Tool::File);
                return [Tool::Files].into_iter().chain(file).collect();
            }
            Shows::File(file) => Tool::File(file),
            Shows::Terminal(terminal) => Tool::Terminal(terminal),
            Shows::Page(page) => Tool::Page(page),
        };
        BTreeSet::from([tool])
    }

    /// The file it shows.
    pub fn file(&self) -> Option<u64> {
        match self.shows {
            Shows::File(file) => Some(file),
            _ => self.file,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Tools {
    pub open: bool,
    wide: bool,
    /// The list of files stands over what is read. Where there is room it
    /// stands beside it instead, for as long.
    pub list_over: bool,
    /// In the order they were opened.
    pub tabs: Vec<Tab>,
    made: u64,
    looks: u64,
}

impl Tools {
    /// Whether the tool window has the chat's room too, hiding it.
    pub fn wide(&self) -> bool {
        self.open && self.wide
    }

    pub fn widen(&mut self, wide: bool) {
        self.wide = wide && self.open;
    }

    pub fn front(&self) -> Option<&Tab> {
        self.tabs.iter().max_by_key(|tab| tab.looked)
    }

    /// The tab last shown of those that are so.
    pub fn last(&self, of: impl Fn(&Shows) -> bool) -> Option<&Tab> {
        let tabs = self.tabs.iter().filter(|tab| of(&tab.shows));
        tabs.max_by_key(|tab| tab.looked)
    }

    /// Whether closing them would lose anything: a tab chosen is the
    /// person's.
    pub fn holds(&self) -> bool {
        self.tabs.iter().any(|tab| tab.shows != Shows::Choosing)
    }

    /// What is on screen while the tool window is.
    pub fn shown(&self) -> BTreeSet<Tool> {
        match self.front() {
            Some(tab) if self.open => tab.tools(),
            _ => BTreeSet::new(),
        }
    }

    fn look(&mut self, at: usize) {
        self.list_over = false;
        self.looks += 1;
        self.tabs[at].looked = self.looks;
    }

    /// Shows the tab that has this, or opens one. A tab for choosing that
    /// was in front gives way to what is chosen; there is never a second
    /// tab for the same thing, and the Files tab is the one looked at last.
    pub fn show(&mut self, shows: Shows) {
        self.open = true;
        let choosing = self.front().is_some_and(|tab| tab.shows == Shows::Choosing);
        if let Some(id) = self.last(|it| *it == shows).map(|tab| tab.id) {
            if choosing && shows != Shows::Choosing {
                self.tabs.retain(|tab| tab.shows != Shows::Choosing);
            }
            let at = self.at(id);
            self.look(at);
            return;
        }
        if choosing && let Some(front) = self.tabs.iter_mut().max_by_key(|tab| tab.looked) {
            front.shows = shows;
            return;
        }
        self.made += 1;
        self.tabs.push(Tab {
            id: self.made,
            shows,
            file: None,
            zoom: PAGE_USUAL,
            looked: 0,
        });
        self.look(self.tabs.len() - 1);
    }

    /// Shows a file opened: in a tab of its own when it is aside, else in
    /// place of the one beside the folders in the Files tab. What it takes
    /// the place of is given back, being on screen nowhere now.
    pub fn file(&mut self, file: u64, aside: bool) -> Option<u64> {
        self.open = true;
        if aside {
            self.show(Shows::File(file));
            return None;
        }
        self.show(Shows::Files);
        let front = self.tabs.iter_mut().max_by_key(|tab| tab.looked)?;
        front.file.replace(file)
    }

    /// A file closed from inside its tab takes a tab of its own with it,
    /// and leaves the folders where it was beside them.
    pub fn file_closed(&mut self, file: u64) {
        let aside = self.tabs.iter().find(|tab| tab.shows == Shows::File(file));
        if let Some(id) = aside.map(|tab| tab.id) {
            self.close(id);
        }
        for tab in &mut self.tabs {
            tab.file.take_if(|it| *it == file);
        }
    }

    /// Shows one of the tabs open.
    pub fn select(&mut self, id: u64) {
        if self.tabs.iter().any(|tab| tab.id == id) {
            let at = self.at(id);
            self.look(at);
        }
    }

    /// Closes a tab: the one after it shows in its place, else the one
    /// before. The last to close shuts the window.
    pub fn close(&mut self, id: u64) -> Option<Tab> {
        let at = self.tabs.iter().position(|tab| tab.id == id)?;
        let front = self.front().is_some_and(|tab| tab.id == id);
        let tab = self.tabs.remove(at);
        if self.tabs.is_empty() {
            (self.open, self.wide) = (false, false);
        } else if front {
            self.look(at.min(self.tabs.len() - 1));
        }
        Some(tab)
    }

    /// Shows or hides the tool window. One opened with nothing in it shows
    /// what can be opened, not a tool nobody asked for.
    pub fn toggle(&mut self) {
        if self.open {
            (self.open, self.wide) = (false, false);
        } else if self.tabs.is_empty() {
            self.show(Shows::Choosing);
        } else {
            self.open = true;
        }
    }

    /// Steps the size of the page in front, if a page is: only it changes.
    /// Says whether one was.
    pub fn zoom(&mut self, step: CodeStep) -> bool {
        let front = self.tabs.iter_mut().max_by_key(|tab| tab.looked);
        let Some(tab) = front.filter(|tab| self.open && matches!(tab.shows, Shows::Page(_))) else {
            return false;
        };
        tab.zoom = match step {
            CodeStep::Larger => tab.zoom + PAGE_STEP,
            CodeStep::Smaller => tab.zoom.saturating_sub(PAGE_STEP),
            CodeStep::Usual => PAGE_USUAL,
        }
        .clamp(PAGE_LEAST, PAGE_MOST);
        true
    }

    pub fn shut(&mut self) {
        (self.open, self.wide) = (false, false);
    }

    fn at(&self, id: u64) -> usize {
        let at = self.tabs.iter().position(|tab| tab.id == id);
        at.expect("a tab that is there")
    }
}

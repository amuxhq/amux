//! Where the person is: which part of the window is in front, what is in
//! the middle of it, what stands beside it, and which windows are open.

use std::collections::BTreeMap;

use app_core::fleet::FleetAct;
use app_core::kit::{ChatId, Cx, Have, ProfileId, Told};
use app_core::{Act, Attention, Body, ByteKey, Filing, Page, attention};

use crate::files::DeviceFiles;
use crate::history::Walk;
use crate::keys::Keys;
use crate::picker::Picker;
use crate::start::Start;
use crate::tools::Tools;

/// The part of the window the rail has in front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rail {
    /// The list of agents beside a chat or the New Agent page.
    #[default]
    Agents,
    Devices,
    Usage,
    /// Where sandboxes run, and what they have.
    Sandboxes,
    /// The keys and passwords agents may ask for, and which devices open them.
    Secrets,
}

/// One of the app's windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Window {
    #[default]
    Main,
    Settings,
}

#[derive(Debug)]
pub struct Place {
    /// The profile whose place is on screen, as last settled.
    pub(crate) front: Option<ProfileId>,
    pub(crate) rail: Rail,
    pub(crate) walks: BTreeMap<ProfileId, Walk>,
    pub(crate) tools: BTreeMap<ChatId, Tools>,
    /// The person wants the list of agents beside the chat.
    pub(crate) sidebar: bool,
    /// The platform says the list fits beside the chat and its tools.
    pub(crate) fits: bool,
    /// The person asked for the list where it does not fit: it has the
    /// chat's place until they go on to one.
    pub(crate) alone: bool,
    /// The list of agents was on screen as last settled.
    pub(crate) listed: bool,
    pub(crate) main: bool,
    pub(crate) settings: bool,
    /// The window in front of the other, of those open.
    pub(crate) window: Window,
    pub(crate) keys: Keys,
    pub(crate) start: Start,
    pub(crate) device: Option<DeviceFiles>,
    /// A shell a notification named, for its chat once that is there.
    pub(crate) asked: Option<(ChatId, String)>,
    /// The agent of the chat on screen waited for the person, as last
    /// settled.
    waited: bool,
    pub(crate) notices: crate::notices::Notices,
    pub(crate) picker: Picker,
    /// The app was opened only for an ask, and no window has been shown.
    pub(crate) for_ask: bool,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            front: None,
            rail: Rail::Agents,
            walks: BTreeMap::new(),
            tools: BTreeMap::new(),
            sidebar: true,
            fits: true,
            alone: false,
            listed: false,
            main: true,
            settings: false,
            window: Window::Main,
            keys: Keys::default(),
            start: Start::default(),
            device: None,
            asked: None,
            waited: false,
            notices: crate::notices::Notices::default(),
            picker: Picker::default(),
            for_ask: false,
        }
    }
}

impl Place {
    pub(crate) fn walk(&self) -> Option<&Walk> {
        self.walks.get(self.front.as_ref()?)
    }

    fn walk_of(&mut self, profile: &ProfileId) -> &mut Walk {
        self.walks.entry(profile.clone()).or_default()
    }

    /// Where the person is in the profile in front.
    pub(crate) fn walk_mut(&mut self) -> Option<&mut Walk> {
        let front = self.front.clone()?;
        Some(self.walk_of(&front))
    }

    /// The chat in the middle of the window, on screen or not.
    pub(crate) fn centre(&self) -> Option<&ChatId> {
        self.walk()?.centre.as_ref()
    }

    /// The window's own screens are what shows: not the Devices or Usage
    /// part, nor nothing at all.
    pub(crate) fn agents_shown(&self) -> bool {
        self.main && self.rail == Rail::Agents
    }

    /// The chat on screen, with its tools beside it or over it.
    pub(crate) fn chat_shown(&self) -> Option<&ChatId> {
        self.centre().filter(|_| self.agents_shown())
    }

    pub(crate) fn new_agent_shown(&self) -> bool {
        self.agents_shown() && self.front.is_some() && self.centre().is_none()
    }

    /// The list of agents is.
    pub(crate) fn sidebar_shown(&self) -> bool {
        self.agents_shown() && self.sidebar && (self.fits || self.alone)
    }

    /// The list has the chat's place, in a window too narrow for both.
    pub(crate) fn list_alone(&self) -> bool {
        self.sidebar_shown() && !self.fits
    }

    /// The list of the part in front is: only the agents' gives way in a
    /// window too narrow for it.
    pub(crate) fn a_list_shown(&self) -> bool {
        let listed = matches!(self.rail, Rail::Devices | Rail::Usage);
        self.sidebar_shown() || self.main && self.sidebar && listed
    }

    /// The tools beside the chat on screen.
    pub(crate) fn tools_shown(&self) -> Option<(&ChatId, &Tools)> {
        let chat = self.chat_shown()?;
        Some((chat, self.tools.get(chat).filter(|tools| tools.open)?))
    }

    /// The chat on screen is hidden by its tools.
    pub(crate) fn covered(&self) -> bool {
        self.tools_shown().is_some_and(|(_, tools)| tools.wide())
    }

    /// The middle of the window is, by its tools or by the list.
    pub(crate) fn middle_hidden(&self) -> bool {
        self.covered() || self.list_alone()
    }

    pub(crate) fn tools_of(&mut self, chat: &ChatId) -> &mut Tools {
        self.tools.entry(chat.clone()).or_default()
    }

    /// Opens a chat in the middle of the window, in its own profile. One
    /// whose agent itself waits for the person is shown, not hidden by its
    /// tools.
    pub(crate) fn open(&mut self, body: &mut Body, chat: ChatId, told: &Told) {
        body.accounts.switch(chat.profile.clone());
        self.rail = Rail::Agents;
        self.main = true;
        if let Some(tools) = self.tools.get_mut(&chat) {
            tools.list_over = false;
            if waits(&chat, told) {
                tools.widen(false);
            }
        }
        self.walk_of(&chat.profile.clone()).visit(Some(chat));
    }

    pub(crate) fn open_new_agent(&mut self, body: &Body) {
        self.rail = Rail::Agents;
        self.main = true;
        if let Some(profile) = body.accounts.current().cloned() {
            let walk = self.walk_of(&profile);
            walk.visit(None);
            walk.not_made = None;
        }
    }

    pub(crate) fn show(&mut self, rail: Rail) {
        self.rail = rail;
        self.main = true;
    }

    /// Brings back the list of agents. Where the window is too narrow for it
    /// the tools go, and where that is not enough it has the chat's place.
    pub(crate) fn bring_sidebar(&mut self) {
        if !self.fits {
            let chat = self.chat_shown().cloned();
            if let Some(chat) = chat {
                self.tools_of(&chat).shut();
            }
            self.alone = true;
        }
        self.sidebar = true;
    }

    /// The window has room for the list beside the rest, or has it no more.
    pub(crate) fn fit(&mut self, fits: bool) {
        self.fits = fits;
        self.alone &= !fits;
    }

    /// The button does what is visible: hides a list on screen, and brings
    /// back one that is not.
    pub(crate) fn toggle_sidebar(&mut self) {
        if self.list_alone() {
            self.alone = false;
        } else if self.a_list_shown() {
            self.sidebar = false;
        } else {
            self.bring_sidebar();
        }
    }

    /// Setting up has the main window to itself.
    pub(crate) fn setting_up(&self, body: &Body) -> bool {
        let front = self
            .front
            .as_ref()
            .and_then(|front| body.profiles.get(front));
        front.is_some_and(|front| front.setup.running())
    }

    pub(crate) fn pages(&self, body: &Body) -> std::collections::BTreeSet<Page> {
        let mut pages = std::collections::BTreeSet::new();
        if self.settings {
            pages.insert(Page::Settings);
        }
        // Setting up takes the main window while it runs, and home offers
        // what was put off once it is over.
        if self.main {
            pages.insert(Page::Setup);
        }
        if self.setting_up(body) {
            return pages;
        }
        if self.main {
            pages.insert(Page::Accounts);
        }
        if self.sidebar_shown() {
            pages.insert(Page::Fleet);
        }
        if self.new_agent_shown() {
            pages.insert(Page::NewAgent);
        }
        if self.main {
            match self.rail {
                Rail::Agents => {}
                Rail::Devices => {
                    pages.insert(Page::Devices);
                }
                Rail::Usage => {
                    pages.insert(Page::Usage);
                }
                Rail::Sandboxes => {
                    pages.insert(Page::Sandboxes);
                }
                Rail::Secrets => {
                    pages.insert(Page::Secrets);
                }
            }
        }
        pages
    }

    /// Makes good where the person is after everything else has moved.
    /// Says whether it moved.
    pub(crate) fn settle(&mut self, body: &mut Body, cx: &mut Cx<'_>) -> bool {
        let mut moved = false;
        // A profile left is found again on the New Agent page, with Back to
        // where the person was in it.
        let current = body.accounts.current().cloned();
        if current != self.front {
            if let Some(left) = self.front.take() {
                self.walk_of(&left).visit(None);
            }
            self.front = current;
            moved = true;
        }
        // No list is narrowed by words the person cannot see.
        let listed = self.sidebar_shown();
        if self.listed
            && !listed
            && let Some(profile) = self.front.clone()
        {
            body.act(Act::Fleet(ByteKey(profile), FleetAct::ShowAll), cx);
        }
        self.listed = listed;
        let shown = self.chat_shown().cloned();
        // An agent that comes to wait for the person is never hidden by its
        // chat's tools.
        let waits_now = shown.as_ref().is_some_and(|chat| waits(chat, cx.told()));
        if waits_now && !self.waited && self.covered() {
            if let Some(chat) = &shown {
                self.tools_of(chat).widen(false);
            }
            moved = true;
        }
        self.waited = waits_now;
        let gone: Vec<ChatId> = (self.tools.keys())
            .filter(|chat| Some(*chat) != shown.as_ref() && put_away(chat, cx.told()))
            .cloned()
            .collect();
        for chat in gone {
            let tools = self.tools.remove(&chat).into_iter().flat_map(|it| it.tabs);
            for close in tools.filter_map(|tab| tab.shows.closing(&chat)) {
                body.act(close, cx);
            }
            moved = true;
        }
        moved
    }

    /// Whether this chat's agent is still there to go back to.
    pub(crate) fn exists(chat: &ChatId, told: &Told) -> bool {
        let fleet = told.fleet_so_far(&chat.profile);
        fleet.is_none_or(|fleet| fleet.agent(&chat.agent).is_some())
    }
}

/// Whether the agent itself, not one of its subagents, waits for the
/// person.
fn waits(chat: &ChatId, told: &Told) -> bool {
    let fleet = told.fleet_so_far(&chat.profile);
    let agent = fleet.and_then(|fleet| fleet.agent(&chat.agent));
    agent.is_some_and(|agent| attention(agent) == Attention::NeedsYou)
}

/// Whether the agent is settled or gone, as a current list says.
fn put_away(chat: &ChatId, told: &Told) -> bool {
    let Have::Have(fleet) = told.fleet(&chat.profile) else {
        return false;
    };
    fleet
        .agent(&chat.agent)
        .is_none_or(|agent| agent.filing() == Filing::Closed)
}

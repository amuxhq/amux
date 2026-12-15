//! Where the person is: a tab, its stack, and what is over it.

use std::collections::{BTreeMap, BTreeSet};

use app_core::composer::ClientCommand;
use app_core::fleet::Change;
use app_core::kit::{
    Broken, ChatId, Depth, HostFacts, Interest, Offer, ProfileId, SessionWant, Told,
};
use app_core::new_agent::NotMade;
use app_core::reports::ReportView;
use app_core::{Body, FieldId, Gone, Page, Wanted};

use crate::screen::{
    AccountNeeds, GoneAgent, KeysTo, PhoneFrame, PhoneOffer, PhoneOffers, SheetView, TabView,
};
use crate::{PhoneConfig, PhoneIntent, PhonePage, SheetKind, Showing, Tab};

/// A page on a stack, by an id of its own: two pages of the same thing are
/// two pages.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StackPage {
    pub id: u64,
    pub page: PhonePage,
}

#[derive(Debug)]
struct Sheet {
    id: u64,
    kind: SheetKind,
    /// The page it was raised over, which it goes with. None for one of the
    /// whole app's, which stays whatever moves beneath it.
    over: Option<u64>,
}

#[derive(Debug)]
struct GoneNote {
    id: u64,
    name: Option<String>,
    why: Gone,
}

#[derive(Debug)]
pub struct Place {
    config: PhoneConfig,
    tab: Tab,
    agents: Vec<StackPage>,
    devices: Vec<StackPage>,
    sheet: Option<Sheet>,
    /// The account the pages are of.
    profile: Option<ProfileId>,
    not_made: Option<NotMade>,
    gone: Option<GoneNote>,
    keys: Option<KeysTo>,
    /// A shell a notification named, for its chat once that is there.
    asked: Option<(ChatId, String)>,
    ids: u64,
}

impl Place {
    pub(crate) fn new(config: PhoneConfig) -> Self {
        Self {
            config,
            tab: Tab::Agents,
            agents: Vec::new(),
            devices: Vec::new(),
            sheet: None,
            profile: None,
            not_made: None,
            gone: None,
            keys: None,
            asked: None,
            ids: 0,
        }
    }

    fn next(&mut self) -> u64 {
        self.ids += 1;
        self.ids
    }

    fn stack(&self, tab: Tab) -> &Vec<StackPage> {
        match tab {
            Tab::Agents => &self.agents,
            Tab::Devices => &self.devices,
        }
    }

    fn stack_mut(&mut self, tab: Tab) -> &mut Vec<StackPage> {
        match tab {
            Tab::Agents => &mut self.agents,
            Tab::Devices => &mut self.devices,
        }
    }

    fn pages(&self) -> impl Iterator<Item = &StackPage> {
        self.agents.iter().chain(&self.devices)
    }

    fn top(&self) -> Option<&StackPage> {
        self.stack(self.tab).last()
    }

    /// The chat on top, words and field, if one is.
    fn reading(&self) -> Option<&ChatId> {
        self.top().and_then(|top| top.page.reads())
    }

    /// Puts a page on its tab's stack, and goes to that tab. The page on top
    /// already is not put there twice.
    fn push(&mut self, tab: Tab, page: PhonePage) {
        self.tab = tab;
        if self.stack(tab).last().map(|top| &top.page) == Some(&page) {
            return;
        }
        let id = self.next();
        self.stack_mut(tab).push(StackPage { id, page });
    }

    pub(crate) fn raise(&mut self, kind: SheetKind) {
        let id = self.next();
        self.sheet = Some(Sheet {
            id,
            kind,
            over: None,
        });
    }

    fn show(&mut self, showing: Showing, sheet: SheetKind, page: PhonePage) {
        match showing {
            Showing::Sheet => self.raise(sheet),
            Showing::Page => self.push(self.tab, page),
        }
    }

    /// Whether New Agent is on screen.
    fn on_new_agent(&self) -> bool {
        matches!(
            &self.sheet,
            Some(Sheet {
                kind: SheetKind::NewAgent,
                ..
            })
        ) || self
            .top()
            .is_some_and(|top| top.page == PhonePage::NewAgent)
    }

    // --- what the person does ---------------------------------------------

    pub(crate) fn tab(&mut self, tab: Tab) {
        self.gone = None;
        match tab == self.tab {
            true => self.stack_mut(tab).clear(),
            false => self.tab = tab,
        }
    }

    /// Leaves what has this id if nothing is over it: one Back takes one
    /// thing, however many times it was pressed and whatever left by itself
    /// meanwhile.
    pub(crate) fn leave(&mut self, id: u64) {
        if self.gone.as_ref().is_some_and(|gone| gone.id == id) {
            self.gone = None;
            return;
        }
        if let Some(sheet) = &self.sheet {
            if sheet.id == id {
                self.sheet = None;
            }
            return;
        }
        self.gone = None;
        let stack = self.stack_mut(self.tab);
        if stack.last().is_some_and(|top| top.id == id) {
            stack.pop();
        }
    }

    pub(crate) fn open(&mut self, body: &mut Body, page: PhonePage) {
        self.gone = None;
        match page {
            PhonePage::Chat(chat) => self.open_chat(body, chat),
            PhonePage::NewAgent => {
                self.not_made = None;
                let showing = self.config.new_agent;
                self.show(showing, SheetKind::NewAgent, PhonePage::NewAgent);
            }
            PhonePage::Settings => {
                let showing = self.config.settings;
                self.show(showing, SheetKind::Settings, PhonePage::Settings);
            }
            PhonePage::Message(_) | PhonePage::Tool(..) | PhonePage::Usage => {
                self.push(Tab::Agents, page);
            }
        }
    }

    /// Opens a chat, from a list or a notification: whatever else was asked
    /// for is put away, as the latest thing asked for is this. A chat is on
    /// the stack once: where it already is, it comes up, with its own pages
    /// that stood over it, and what else was there stays beneath.
    pub(crate) fn open_chat(&mut self, body: &mut Body, chat: ChatId) {
        self.gone = None;
        if body.accounts.current() != Some(&chat.profile) {
            body.accounts.switch(chat.profile.clone());
        }
        self.account_is(&chat.profile);
        // New Agent keeps what was written in it for when it comes back.
        self.sheet = None;
        for tab in [Tab::Agents, Tab::Devices] {
            self.stack_mut(tab)
                .retain(|at| at.page != PhonePage::NewAgent);
        }
        self.tab = Tab::Agents;
        if self.reading() == Some(&chat) {
            return;
        }
        if let Some(at) =
            (self.agents.iter()).position(|at| at.page == PhonePage::Chat(chat.clone()))
        {
            let run = self.agents[at..]
                .iter()
                .take_while(|over| over.page.chat() == Some(&chat));
            let run = run.count();
            self.agents.drain(at..at + run);
        }
        self.push(Tab::Agents, PhonePage::Chat(chat));
    }

    /// Puts a page over the chat, if the chat is on top.
    pub(crate) fn over_chat(&mut self, chat: &ChatId, page: PhonePage) {
        if self.reading() == Some(chat) {
            self.push(Tab::Agents, page);
        }
    }

    pub(crate) fn ask_terminal(&mut self, chat: ChatId, terminal: String) {
        self.asked = Some((chat, terminal));
    }

    /// The shell a notification named, once its chat is there to show it.
    pub(crate) fn asked_terminal(&mut self, body: &Body) -> Option<(ChatId, String)> {
        (self.asked).take_if(|(chat, _)| body.chats.contains_key(chat))
    }

    /// A page whose view went, wherever it is.
    pub(crate) fn drop_page(&mut self, page: &PhonePage) {
        for tab in [Tab::Agents, Tab::Devices] {
            self.stack_mut(tab).retain(|at| at.page != *page);
        }
    }

    // --- what happened ----------------------------------------------------

    /// The pages are of this account from now. Every page of another goes;
    /// Settings is the phone's, and stays to show how a switch went.
    fn account_is(&mut self, profile: &ProfileId) -> bool {
        if self.profile.as_ref() == Some(profile) {
            return false;
        }
        if self.profile.replace(profile.clone()).is_none() {
            return false;
        }
        for tab in [Tab::Agents, Tab::Devices] {
            self.stack_mut(tab)
                .retain(|at| at.page == PhonePage::Settings);
        }
        if !matches!(
            &self.sheet,
            Some(Sheet {
                kind: SheetKind::Settings,
                ..
            })
        ) {
            self.sheet = None;
        }
        (self.not_made, self.gone, self.keys) = (None, None, None);
        true
    }

    /// The agent was settled from its chat: back to what is beneath the
    /// chat that is not the agent's, the pages its message stood over too.
    pub(crate) fn settled(&mut self, chat: &ChatId) {
        if self.tab != Tab::Agents || self.reading() != Some(chat) {
            return;
        }
        while self
            .agents
            .last()
            .is_some_and(|top| top.page.chat() == Some(chat))
        {
            self.agents.pop();
        }
    }

    /// Every page of the chat goes, wherever it is.
    pub(crate) fn forget(&mut self, chat: &ChatId) {
        for tab in [Tab::Agents, Tab::Devices] {
            self.stack_mut(tab)
                .retain(|at| at.page.chat() != Some(chat));
        }
    }

    pub(crate) fn started(&mut self, chat: ChatId) {
        self.sheet = None;
        for tab in [Tab::Agents, Tab::Devices] {
            self.stack_mut(tab)
                .retain(|at| at.page != PhonePage::NewAgent);
        }
        // Straight over the list it joined.
        self.agents.clear();
        self.push(Tab::Agents, PhonePage::Chat(chat));
    }

    /// What was written comes back where the person was waiting for it.
    /// Anyone busy elsewhere is told, and stays where they are.
    pub(crate) fn not_made(&mut self, not_made: NotMade) {
        let waiting = self.tab == Tab::Agents && self.reading() == Some(&not_made.chat);
        self.forget(&not_made.chat);
        if waiting {
            let showing = self.config.new_agent;
            self.show(showing, SheetKind::NewAgent, PhonePage::NewAgent);
        }
        if !self.on_new_agent() || !not_made.on_page {
            self.not_made = Some(not_made);
        }
    }

    /// The chat's field takes the keys: over a page of the chat's, its
    /// message comes up to be written.
    pub(crate) fn take_keys(&mut self, chat: ChatId) {
        let Some(top) = self.top() else {
            return;
        };
        if top.page.reads() != Some(&chat) {
            if top.page.chat() != Some(&chat) {
                return;
            }
            self.push(self.tab, PhonePage::Message(chat.clone()));
        }
        let ask = self.keys.as_ref().map_or(1, |keys| keys.ask + 1);
        let field = FieldId::Message(chat);
        self.keys = Some(KeysTo { field, ask });
    }

    pub(crate) fn pick(&mut self, chat: ChatId, command: ClientCommand) {
        let Some(top) = self.top().filter(|top| top.page.reads() == Some(&chat)) else {
            return;
        };
        let over = Some(top.id);
        let id = self.next();
        self.sheet = Some(Sheet {
            id,
            kind: SheetKind::Pick(chat, command),
            over,
        });
    }

    /// Made good after everything else has settled. Says whether it moved.
    pub(crate) fn settle(&mut self, body: &Body, told: &Told) -> bool {
        let mut moved = match body.accounts.current() {
            Some(current) => self.account_is(current),
            None => false,
        };
        // Nothing can be done on a page of an agent deleted elsewhere: its
        // pages go wherever they are, and the person is told.
        let mut deleted: BTreeSet<ChatId> = self
            .pages()
            .filter_map(|at| at.page.chat())
            .cloned()
            .collect();
        deleted.retain(|chat| body.chats.get(chat).and_then(|at| at.gone()) == Some(Gone::Deleted));
        for chat in deleted {
            let agent = body.profiles.get(&chat.profile);
            let agent = agent.and_then(|at| at.fleet.agent(&chat, told));
            // Deleted from here: they know.
            if agent
                .as_ref()
                .is_none_or(|agent| agent.doing != Some(Change::Delete))
            {
                let id = self.next();
                let name = agent.map(|agent| agent.name);
                self.gone = Some(GoneNote {
                    id,
                    name,
                    why: Gone::Deleted,
                });
            }
            self.forget(&chat);
            moved = true;
        }
        if let Some(Sheet {
            over: Some(over), ..
        }) = &self.sheet
            && !self.pages().any(|at| at.id == *over)
        {
            self.sheet = None;
            moved = true;
        }
        moved
    }

    // --- what is on screen ------------------------------------------------

    pub(crate) fn wanted(&self, body: &Body, facts: &HostFacts) -> Wanted {
        let mut pages = BTreeSet::from([self.foot()]);
        let shown = self
            .stack(self.tab)
            .iter()
            .filter_map(|at| page_of(&at.page));
        pages.extend(shown);
        if let Some(sheet) = &self.sheet {
            pages.extend(sheet_page(&sheet.kind));
        }
        let mut chats: BTreeMap<ChatId, Interest> = BTreeMap::new();
        for tab in [Tab::Agents, Tab::Devices] {
            let shown = tab == self.tab;
            for at in self.stack(tab) {
                let Some(chat) = at.page.chat() else {
                    continue;
                };
                // A chat on a stack is kept as it was left, ready to be gone
                // back to; one on the tab on show is drawn, for the page
                // beneath shows as a page is swiped away.
                let interest = chats.entry(chat.clone()).or_insert_with(|| Interest {
                    session: SessionWant {
                        depth: Depth::Wide,
                        open: false,
                    },
                    ..Interest::default()
                });
                interest.session.open |= shown;
                if let (true, PhonePage::Tool(_, tool)) = (shown, &at.page) {
                    interest.tools.insert(tool.clone());
                }
            }
        }
        if let Some(chat) = self.reading()
            && self.sees(body, facts)
            && let Some(interest) = chats.get_mut(chat)
        {
            interest.in_front = true;
        }
        Wanted {
            pages,
            chats,
            devices: Default::default(),
        }
    }

    /// Whether what is on top is before the person's eyes: the app on
    /// screen, the phone unlocked, and nothing over the page.
    fn sees(&self, body: &Body, facts: &HostFacts) -> bool {
        let report = body.reports.view(body.accounts.current());
        facts.active
            && facts.foreground
            && !facts.locked
            && self.sheet.is_none()
            && !matches!(report, Some(ReportView::Open(_)))
    }

    /// The page at the foot of the tab on show.
    fn foot(&self) -> Page {
        match self.tab {
            Tab::Agents => Page::Fleet,
            Tab::Devices => Page::Devices,
        }
    }

    pub(crate) fn frame(&self, body: &Body, told: &Told) -> PhoneFrame {
        let front = body.accounts.current();
        let at = front.and_then(|id| body.profiles.get(id));
        let need_you = body.profiles.iter().map(|(profile, at)| AccountNeeds {
            profile: profile.clone(),
            need_you: at.fleet.need_you(),
        });
        PhoneFrame {
            tab: self.tab,
            tabs: [Tab::Agents, Tab::Devices]
                .into_iter()
                .map(|tab| TabView {
                    tab,
                    on: tab == self.tab,
                    select: Offer::Ready(PhoneIntent::Tab(tab)),
                })
                .collect(),
            stack: self.stack(self.tab).clone(),
            back: self.back(body, told),
            sheet: self.sheet.as_ref().map(|sheet| SheetView {
                id: sheet.id,
                kind: sheet.kind.clone(),
                put_away: Offer::Ready(PhoneIntent::Leave(sheet.id)),
            }),
            offers: PhoneOffers {
                new_agent: Offer::Ready(PhoneIntent::Open(PhonePage::NewAgent)),
                settings: Offer::Ready(PhoneIntent::Open(PhonePage::Settings)),
                accounts: Offer::Ready(PhoneIntent::Accounts),
            },
            waiting: at.and_then(|at| at.new_agent.begins()),
            not_made: self.not_made.clone(),
            gone: self.gone.as_ref().map(|gone| GoneAgent {
                name: gone.name.clone(),
                why: gone.why,
                put_away: Offer::Ready(PhoneIntent::Leave(gone.id)),
            }),
            keys: self.keys.clone(),
            need_you: need_you.collect(),
        }
    }

    fn back(&self, body: &Body, told: &Told) -> PhoneOffer {
        if let Some(sheet) = &self.sheet {
            return Offer::Ready(PhoneIntent::Leave(sheet.id));
        }
        if let Some(top) = self.top() {
            return Offer::Ready(PhoneIntent::Leave(top.id));
        }
        if !self.config.system_back {
            return Offer::Hidden;
        }
        match self.tab {
            Tab::Devices => Offer::Ready(PhoneIntent::Tab(Tab::Agents)),
            // A search of the list goes before the app does.
            Tab::Agents => {
                let front = body.accounts.current();
                let list = front.and_then(|id| Some(body.profiles.get(id)?.fleet.view(id, told)));
                match list.map(|list| list.show_all) {
                    Some(Offer::Ready(act)) => Offer::Ready(PhoneIntent::Act(act)),
                    _ => Offer::Hidden,
                }
            }
        }
    }

    pub(crate) fn check(&self, body: &Body, facts: &HostFacts) -> Result<(), Broken> {
        let broken = |what: String| Err(Broken(what));
        let wanted = self.wanted(body, facts);
        match self.top() {
            Some(top) => {
                let shown = match (top.page.chat(), page_of(&top.page)) {
                    (Some(chat), _) => wanted.chats.get(chat).is_some_and(|it| it.session.open),
                    (None, Some(page)) => wanted.pages.contains(&page),
                    (None, None) => false,
                };
                if !shown {
                    return broken(format!("the page on top, {:?}, is not on screen", top.page));
                }
            }
            None if !wanted.pages.contains(&self.foot()) => {
                return broken(format!("the foot of {:?} is not on screen", self.tab));
            }
            None => {}
        }
        if let Some(Sheet {
            over: Some(over),
            kind,
            ..
        }) = &self.sheet
            && !self.pages().any(|at| at.id == *over)
        {
            return broken(format!("{kind:?} is up over a page that is gone"));
        }
        for at in self.pages() {
            let Some(chat) = at.page.chat() else {
                continue;
            };
            if body.chats.get(chat).and_then(|it| it.gone()) == Some(Gone::Deleted) {
                return broken(format!(
                    "{:?} is on a stack, and its agent is deleted",
                    at.page
                ));
            }
            if body
                .accounts
                .current()
                .is_some_and(|current| *current != chat.profile)
            {
                return broken(format!("{:?} is of an account not in front", at.page));
            }
        }
        Ok(())
    }
}

/// The page every app knows that a page of the stack shows.
fn page_of(page: &PhonePage) -> Option<Page> {
    match page {
        PhonePage::Usage => Some(Page::Usage),
        PhonePage::NewAgent => Some(Page::NewAgent),
        PhonePage::Settings => Some(Page::Settings),
        PhonePage::Chat(_) | PhonePage::Message(_) | PhonePage::Tool(..) => None,
    }
}

fn sheet_page(sheet: &SheetKind) -> Option<Page> {
    match sheet {
        SheetKind::NewAgent => Some(Page::NewAgent),
        SheetKind::Settings => Some(Page::Settings),
        SheetKind::Accounts => Some(Page::Accounts),
        SheetKind::Pick(..) => None,
    }
}

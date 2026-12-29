//! Where the person is: a tab, its stack, and what is over it.

use std::collections::{BTreeMap, BTreeSet};

use app_core::accounts::Holder;
use app_core::card::CardAct;
use app_core::files::{FileAct, FileFind, FilesAct, FilesNews, FilesOf};
use app_core::fleet::Change;
use app_core::kit::{
    Broken, ChatId, Depth, Have, HostFacts, Interest, Offer, ProfileId, SessionWant, Told,
};
use app_core::new_agent::NotMade;
use app_core::previews::PreviewsAct;
use app_core::reports::ReportView;
use app_core::review::ReviewAct;
use app_core::sandboxes::SandboxesAct;
use app_core::usage::UsageAct;
use app_core::{Act, Body, ByteKey, FieldId, Gone, Page, Tool, Wanted};

use crate::screen::{
    GoneAgent, KeysTo, PhoneFrame, PhoneOffer, PhoneOffers, PhoneTabView, SheetView,
};
use crate::{PhoneConfig, PhoneIntent, PhonePage, SheetKind, Showing, Tab};

/// A page on a stack, by an id of its own: two pages of the same thing are
/// two pages.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StackPage {
    pub id: u64,
    pub page: PhonePage,
}

/// One of the whole app's, which stays whatever moves beneath it.
#[derive(Debug)]
struct Sheet {
    id: u64,
    kind: SheetKind,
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
    /// Whether the account in front has an offer to answer.
    offered: bool,
    /// The account in front has no other device paired, so its list of
    /// agents is empty and shows the devices it could pair with instead.
    unpaired: bool,
    /// The files open on a page, each let go once its page has gone.
    files: Vec<(FilesOf, u64)>,
    /// A shell a notification named, for its chat once that is there.
    asked: Option<(ChatId, String)>,
    /// The pages open on a page of the stack, each closed once its page has
    /// gone.
    browsed: Vec<(ChatId, u64)>,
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
            offered: false,
            unpaired: false,
            files: Vec::new(),
            asked: None,
            browsed: Vec::new(),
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
    /// already is not put there twice. Any open sheet yields to the pushed page.
    fn push(&mut self, tab: Tab, page: PhonePage) {
        self.sheet = None;
        self.tab = tab;
        if self.stack(tab).last().map(|top| &top.page) == Some(&page) {
            return;
        }
        let id = self.next();
        self.stack_mut(tab).push(StackPage { id, page });
    }

    pub(crate) fn raise(&mut self, kind: SheetKind) {
        let id = self.next();
        self.sheet = Some(Sheet { id, kind });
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
            PhonePage::Message(_)
            | PhonePage::Tool(..)
            | PhonePage::Settled
            | PhonePage::Sandboxes
            | PhonePage::OverSandboxes
            | PhonePage::Secrets
            | PhonePage::Usage
            | PhonePage::UsageAccount => self.push(Tab::Agents, page),
            PhonePage::Pro => self.push(self.tab, page),
            PhonePage::DeviceFiles(..) => self.push(Tab::Devices, page),
        }
    }

    /// Goes where something done to files leads, from a page over their chat
    /// or device. What comes once the person has gone elsewhere is let go.
    pub(crate) fn heard_of(&mut self, body: &mut Body, of: FilesOf, news: FilesNews) {
        let page = |tool| match &of {
            FilesOf::Agent(chat) => PhonePage::Tool(chat.clone(), tool),
            FilesOf::Device { .. } => PhonePage::DeviceFiles(of.clone(), tool),
        };
        match news {
            FilesNews::Folder(path) => {
                self.go_to(body, &of, page(Tool::Folder(path)));
            }
            FilesNews::File { id, .. } => match self.go_to(body, &of, page(Tool::File(id))) {
                true => self.files.push((of, id)),
                false => {
                    if let Some(files) = body.files(&of) {
                        files.close(id);
                    }
                }
            },
            FilesNews::Closed(id) => {
                let closed = page(Tool::File(id));
                for tab in [Tab::Agents, Tab::Devices] {
                    self.stack_mut(tab).retain(|at| at.page != closed);
                }
            }
            // Its page is shown once it is opened.
            FilesNews::Page(_) => {}
            FilesNews::Change { .. } => {
                self.go_to(body, &of, page(Tool::Review));
            }
            // The body has New Agent start there.
            FilesNews::NewAgent { .. } => self.open(body, PhonePage::NewAgent),
            // The words go into the message, which takes the keys itself.
            FilesNews::Refer { .. } => {}
        }
    }

    /// Goes to a page of these files: back to it where it stands among the
    /// pages over their chat or device on top, a folder however it was asked
    /// for, or over them. Says whether it is there.
    fn go_to(&mut self, body: &mut Body, of: &FilesOf, page: PhonePage) -> bool {
        let tab = match of {
            FilesOf::Agent(_) => Tab::Agents,
            FilesOf::Device { .. } => Tab::Devices,
        };
        let stack = self.stack(tab);
        let run = stack.iter().rev().take_while(|at| at.page.of(of)).count();
        if self.tab != tab || run == 0 {
            return false;
        }
        let files = body.files(of);
        let same = |there: &PhonePage| match (folder(there), folder(&page)) {
            (Some(one), Some(other)) => files.as_ref().is_some_and(|it| it.same_folder(one, other)),
            _ => *there == page,
        };
        let from = stack.len() - run;
        match stack[from..].iter().rposition(|at| same(&at.page)) {
            Some(at) => self.stack_mut(tab).truncate(from + at + 1),
            None => self.push(tab, page),
        }
        true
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

    /// A terminal of the chat on top, in place of another of its terminals.
    pub(crate) fn show_terminal(&mut self, chat: &ChatId, view: u64) {
        let page = PhonePage::Tool(chat.clone(), Tool::Terminal(view));
        if self.top().is_some_and(|top| top.page == page) {
            return;
        }
        self.leave_terminal(chat);
        self.over_chat(chat, page);
    }

    /// Puts a page over the chat, if the chat is on top.
    pub(crate) fn over_chat(&mut self, chat: &ChatId, page: PhonePage) {
        if self.reading() == Some(chat) {
            self.push(Tab::Agents, page);
        }
    }

    /// Leaves a terminal page over `chat` back to the chat beneath it, e.g.
    /// after sending a captured command or screen to the composer.
    pub(crate) fn leave_terminal(&mut self, chat: &ChatId) {
        let stack = self.stack_mut(self.tab);
        if matches!(
            stack.last().map(|at| &at.page),
            Some(PhonePage::Tool(c, Tool::Terminal(_))) if c == chat
        ) {
            stack.pop();
        }
    }

    pub(crate) fn ask_terminal(&mut self, chat: ChatId, terminal: String) {
        self.asked = Some((chat, terminal));
    }

    /// The shell a notification named, once its chat is there to show it.
    pub(crate) fn asked_terminal(&mut self, body: &Body) -> Option<(ChatId, String)> {
        (self.asked).take_if(|(chat, _)| body.chats.contains_key(chat))
    }

    /// A page opened from the chat, or from a page over it, goes over them.
    /// What comes once the person has gone elsewhere is closed again.
    pub(crate) fn browse(&mut self, chat: ChatId, page: u64) -> Option<Act> {
        let over = self.top().and_then(|top| top.page.chat()) == Some(&chat);
        if self.tab != Tab::Agents || !over {
            return Some(Act::Previews(chat, PreviewsAct::Close { page }));
        }
        self.push(Tab::Agents, PhonePage::Tool(chat.clone(), Tool::Page(page)));
        self.browsed.push((chat, page));
        None
    }

    /// The pages whose page has gone from every stack, to close: one is
    /// kept while it is beneath another, to come back to where it was.
    pub(crate) fn browsed_gone(&mut self) -> Vec<Act> {
        let mut gone = Vec::new();
        let mut browsed = std::mem::take(&mut self.browsed);
        browsed.retain(|(chat, page)| {
            let shown = PhonePage::Tool(chat.clone(), Tool::Page(*page));
            let there = self.pages().any(|at| at.page == shown);
            if !there {
                let close = PreviewsAct::Close { page: *page };
                gone.push(Act::Previews(chat.clone(), close));
            }
            there
        });
        self.browsed = browsed;
        gone
    }

    /// Whether Usage has an account open.
    fn account_open(body: &Body) -> bool {
        let profile = body.accounts.current();
        let profile = profile.and_then(|id| body.profiles.get(id));
        profile.is_some_and(|at| at.usage.account_open())
    }

    /// Closes the account open in Usage once its page has gone, so Usage
    /// opens on every account again.
    pub(crate) fn account_left(&self, body: &Body) -> Option<Act> {
        let there = self.pages().any(|at| at.page == PhonePage::UsageAccount);
        if there || !Self::account_open(body) {
            return None;
        }
        let profile = ByteKey(body.accounts.current()?.clone());
        Some(Act::Usage(profile, UsageAct::CloseAccount))
    }

    fn over_sandboxes(body: &Body) -> bool {
        let profile = body.accounts.current();
        let profile = profile.and_then(|id| body.profiles.get(id));
        profile.is_some_and(|at| at.sandboxes.is_over())
    }

    /// The same of a page over the one about sandboxes.
    pub(crate) fn over_sandboxes_left(&self, body: &Body) -> Option<Act> {
        let there = self.pages().any(|at| at.page == PhonePage::OverSandboxes);
        if there || !Self::over_sandboxes(body) {
            return None;
        }
        let profile = ByteKey(body.accounts.current()?.clone());
        Some(Act::Sandboxes(profile, SandboxesAct::Back))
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
        self.push(Tab::Agents, PhonePage::Chat(chat.clone()));
        // The person writes to it here, so its message box takes the keys.
        self.take_keys(chat);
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
        let page = self.top().map_or(0, |top| top.id);
        let ask = self.next();
        let field = FieldId::Message(chat);
        self.keys = Some(KeysTo { field, page, ask });
    }

    /// Made good after everything else has settled. Says whether it moved.
    pub(crate) fn settle(&mut self, body: &mut Body, told: &Told) -> bool {
        let mut moved = match body.accounts.current() {
            Some(current) => self.account_is(current),
            None => false,
        };
        // Under another page they are let go, and not asked for again as it
        // goes.
        let top = self.top().map(|top| top.id);
        self.keys.take_if(|keys| top != Some(keys.page));
        let offered = body.accounts.around(Holder::App, told);
        let offered = offered.is_some_and(|around| around.offer.is_some());
        moved |= std::mem::replace(&mut self.offered, offered) != offered;
        let unpaired = body
            .accounts
            .current()
            .is_some_and(|current| match told.fleet(current) {
                Have::Have(fleet) | Have::Reconnecting(fleet) => !fleet
                    .hosts()
                    .any(|host| host.trusted().is_some() && !host.here()),
                Have::Off | Have::Loading | Have::Failed(_) => false,
            });
        moved |= std::mem::replace(&mut self.unpaired, unpaired) != unpaired;
        // An account no device lists any more is closed, and its page goes.
        let account = PhonePage::UsageAccount;
        if !Self::account_open(body) && self.pages().any(|at| at.page == account) {
            self.drop_page(&account);
            moved = true;
        }
        let over = PhonePage::OverSandboxes;
        if !Self::over_sandboxes(body) && self.pages().any(|at| at.page == over) {
            self.drop_page(&over);
            moved = true;
        }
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
        let mut files = std::mem::take(&mut self.files);
        files.retain(|(of, id)| {
            let file = Tool::File(*id);
            let there = self
                .pages()
                .any(|at| at.page.of(of) && tool(&at.page) == Some(&file));
            if !there && let Some(files) = body.files(of) {
                files.close(*id);
            }
            there
        });
        self.files = files;
        moved
    }

    // --- what is on screen ------------------------------------------------

    pub(crate) fn wanted(&self, body: &Body, facts: &HostFacts) -> Wanted {
        let mut pages = BTreeSet::from([self.foot()]);
        if self.tab == Tab::Agents && self.unpaired {
            pages.insert(Page::DevicesPeek);
        }
        if !self.config.system_back && self.tab == Tab::Agents && self.agents.is_empty() {
            pages.insert(Page::Accounts);
        }
        if body
            .accounts
            .current()
            .and_then(|id| body.profiles.get(id))
            .is_some_and(|profile| profile.devices.is_pairing())
        {
            pages.insert(Page::DevicesPeek);
        }
        let shown = self
            .stack(self.tab)
            .iter()
            .filter_map(|at| page_of(&at.page));
        pages.extend(shown);
        if let Some(sheet) = &self.sheet {
            pages.extend(sheet_page(&sheet.kind));
        }
        if pages.contains(&Page::Settings) {
            pages.insert(Page::Accounts);
        }
        let mut chats: BTreeMap<ChatId, Interest> = BTreeMap::new();
        let mut devices: BTreeMap<_, BTreeSet<Tool>> = BTreeMap::new();
        for tab in [Tab::Agents, Tab::Devices] {
            let shown = tab == self.tab;
            for at in self.stack(tab) {
                // A device's files are kept on any stack, and read where they
                // are on show.
                if let PhonePage::DeviceFiles(FilesOf::Device { profile, host }, tool) = &at.page {
                    let tools = (devices.entry((profile.0.clone(), host.0.clone()))).or_default();
                    if shown {
                        tools.insert(tool.clone());
                    }
                }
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
            devices,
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
            && !self.offer_up()
            && self.card_over(body).is_none()
            && !matches!(report, Some(ReportView::Open(_)))
    }

    /// The chat on top, where its card or a list of its settings is pulled
    /// in over it, with how that is put away.
    fn card_over(&self, body: &Body) -> Option<(&ChatId, CardAct)> {
        let chat = self.reading()?;
        Some((chat, body.chats.get(chat)?.card.over_chat()?))
    }

    /// What stands over the page of a review or a file and is put away before
    /// the page is left. Lines picked and a search have a way out of their
    /// own on them, which a phone with a back of its own takes too.
    fn over_tool(&self, body: &Body) -> Option<Act> {
        let system_back = self.config.system_back;
        let of_chat = |chat: &ChatId| FilesOf::Agent(chat.clone());
        let (of, id) = match &self.top()?.page {
            PhonePage::Tool(chat, Tool::Review) => {
                let review = &body.chats.get(chat)?.review;
                let act = match review.map_over() {
                    true => ReviewAct::Map(false),
                    false if system_back && review.picks() => ReviewAct::Unselect,
                    false => return None,
                };
                return Some(Act::Review(chat.clone(), act));
            }
            PhonePage::Tool(chat, Tool::File(id)) => (of_chat(chat), *id),
            PhonePage::DeviceFiles(of, Tool::File(id)) => (of.clone(), *id),
            _ => return None,
        };
        let close = FilesAct::File(id, FileAct::Find(FileFind::Close));
        (system_back && body.searches_file(&of, id)).then_some(Act::Files(of, close))
    }

    /// The chat whose card is still pulled in under a page opened over it.
    /// Going back from that page returns to the chat, not to the card.
    pub(crate) fn card_left(&self, body: &Body) -> Option<ChatId> {
        let PhonePage::Tool(chat, _) = &self.top()?.page else {
            return None;
        };
        let card = &body.chats.get(chat)?.card;
        matches!(card.over_chat(), Some(CardAct::Close)).then(|| chat.clone())
    }

    /// An account offer waits for what the person is busy with: a sheet, or
    /// New Agent or Settings where they are pages.
    fn offer_up(&self) -> bool {
        let busy = self
            .top()
            .is_some_and(|top| matches!(top.page, PhonePage::NewAgent | PhonePage::Settings));
        self.offered && self.sheet.is_none() && !busy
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
        PhoneFrame {
            tab: self.tab,
            tabs: [Tab::Agents, Tab::Devices]
                .into_iter()
                .map(|tab| PhoneTabView {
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
            offer: self.offer_up(),
        }
    }

    fn back(&self, body: &Body, told: &Told) -> PhoneOffer {
        // Only the offer's own buttons answer it.
        if self.offer_up() {
            return Offer::Disabled(());
        }
        let choosing = body.accounts.current().filter(|_| self.on_new_agent());
        let choosing = choosing.and_then(|id| body.profiles.get(id)?.new_agent.back(id, told));
        if let Some(act) = choosing {
            return Offer::Ready(PhoneIntent::Act(act));
        }
        if let Some(sheet) = &self.sheet {
            return Offer::Ready(PhoneIntent::Leave(sheet.id));
        }
        if let Some((chat, put_away)) = self.card_over(body) {
            return Offer::Ready(PhoneIntent::Act(Act::Card(chat.clone(), put_away)));
        }
        if let Some(put_away) = self.over_tool(body) {
            return Offer::Ready(PhoneIntent::Act(put_away));
        }
        if let Some(top) = self.top() {
            return Offer::Ready(PhoneIntent::Leave(top.id));
        }
        if !self.config.system_back {
            return Offer::Hidden;
        }
        match self.tab {
            // An open device's page goes before the tab does.
            Tab::Devices => {
                let front = body.accounts.current();
                let list = front.and_then(|id| {
                    let at = body.profiles.get(id)?;
                    Some(at.devices.view(id, &at.sandboxes, told))
                });
                let close = list.and_then(|list| list.add_device.ready().cloned());
                Offer::Ready(close.map_or(PhoneIntent::Tab(Tab::Agents), PhoneIntent::Act))
            }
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
                let shown = match (&top.page, top.page.chat(), page_of(&top.page)) {
                    (PhonePage::DeviceFiles(FilesOf::Device { profile, host }, tool), ..) => {
                        let tools = wanted.devices.get(&(profile.0.clone(), host.0.clone()));
                        tools.is_some_and(|tools| tools.contains(tool))
                    }
                    (_, Some(chat), _) => wanted.chats.get(chat).is_some_and(|it| it.session.open),
                    (_, None, Some(page)) => wanted.pages.contains(&page),
                    _ => false,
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
        for at in self.pages() {
            let chat = at.page.chat();
            if chat.and_then(|chat| body.chats.get(chat)?.gone()) == Some(Gone::Deleted) {
                return broken(format!(
                    "{:?} is on a stack, and its agent is deleted",
                    at.page
                ));
            }
            let front = body.accounts.current();
            if let (Some(front), Some(profile)) = (front, at.page.profile())
                && front != profile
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
        PhonePage::Settled => Some(Page::Fleet),
        PhonePage::Sandboxes | PhonePage::OverSandboxes => Some(Page::Sandboxes),
        PhonePage::Secrets => Some(Page::Secrets),
        PhonePage::Usage | PhonePage::UsageAccount => Some(Page::Usage),
        PhonePage::Pro => Some(Page::Pro),
        PhonePage::NewAgent => Some(Page::NewAgent),
        PhonePage::Settings => Some(Page::Settings),
        PhonePage::Chat(_)
        | PhonePage::Message(_)
        | PhonePage::Tool(..)
        | PhonePage::DeviceFiles(..) => None,
    }
}

/// What of files, or of a chat, a page shows.
fn tool(page: &PhonePage) -> Option<&Tool> {
    match page {
        PhonePage::Tool(_, tool) | PhonePage::DeviceFiles(_, tool) => Some(tool),
        _ => None,
    }
}

/// The folder a page shows, by the path it was asked for.
fn folder(page: &PhonePage) -> Option<&str> {
    match tool(page)? {
        Tool::Folder(path) => Some(path),
        _ => None,
    }
}

fn sheet_page(sheet: &SheetKind) -> Option<Page> {
    match sheet {
        SheetKind::NewAgent => Some(Page::NewAgent),
        SheetKind::Settings => Some(Page::Settings),
        SheetKind::Accounts => Some(Page::Accounts),
    }
}

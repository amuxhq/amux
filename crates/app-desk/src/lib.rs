//! The desktop app, on macOS and Windows: one window with the list of
//! agents, a chat, and the tools beside it.
//!
//! `place` is where the person is, `history` going back and forward,
//! `tools` the tabs beside each chat, `sidebar` the list's own keys, `keys`
//! which thing should have the keyboard, `menus` what the window offers and
//! shows, `start` what the app comes back to.

mod files;
mod history;
mod keys;
mod menus;
mod notices;
mod picker;
mod place;
mod screen;
mod sidebar;
mod start;
mod tools;

use std::collections::BTreeMap;

use app_core::accounts::Holder;
use app_core::asks::{AsksAct, Questions};
use app_core::card::Overview;
use app_core::composer::ComposerNews;
use app_core::devices::DevicesAct;
use app_core::files::{FileAct, FileFind, FilesAct, FilesNews, FilesOf, FindAct, Finder, Listing};
use app_core::fleet::Walk as Arrow;
use app_core::kit::{
    Broken, ChatId, Cx, Depth, HostFacts, Interest, Keyboard, KeysTarget, Kit, SessionWant, Told,
};
use app_core::new_agent::{Manner, NewAgentNews, NotMade};
use app_core::previews::{PreviewsAct, PreviewsNews};
use app_core::reports::ReportsAct;
use app_core::review::{ReviewAct, ReviewPlace};
use app_core::settings::Switch;
use app_core::terminals::{TerminalsAct, TerminalsNews};
use app_core::usage::UsageAct;
use app_core::{Act, Body, ByteKey, Core, FieldId, News, Page, Screen, Shape, Tool, Wanted};
pub use history::Way;
use keys::Owed;
pub use picker::{
    Beside, NoModels, PickerAct, PickerAgent, PickerBeside, PickerFor, PickerModel, PickerOlder,
    PickerRow, PickerView, PickerWay,
};
pub use place::{Place, Rail, Window};
pub use screen::{
    DeskFrame, DeskNotice, DeskOffer, DeskPart, DeviceFilesView, MenuView, NotMadeNotice, Noticed,
    SidebarView, TabView, ToolsView, UsageAt, Windows,
};
pub use start::{CODE_USUAL, CodeStep};
pub use tools::Shows;

/// The desktop app's core.
pub type DeskCore = Core<Desk>;

pub type DeskScreen = Screen<DeskFrame>;

#[derive(Debug)]
pub enum Desk {}

#[derive(Clone, Debug, Default)]
pub struct DeskConfig {
    pub manner: Manner,
    pub holder: Holder,
    /// The app was opened only to tell the person a device asks to pair:
    /// it shows no window, and quits once no ask waits unless one is shown.
    pub opened_for_ask: bool,
    /// What opens the person's secrets can be kept on this device.
    pub guards_secrets: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DeskIntent {
    Act(Act),
    OpenChat(ChatId),
    /// The New Agent page in the middle of the window, the list of agents
    /// beside it, Devices or Usage in front, or the settings in their own
    /// window.
    OpenPage(Page),
    Go(Way),
    Sidebar(SidebarAct),
    /// To the tool window of the chat it was offered for.
    Tools(ChatId, ToolsAct),
    Window(WindowAct),
    Code(CodeStep),
    /// Puts away the word of an agent that was not started.
    PutAwayNotMade,
    /// Opens Usage at one provider account of the profile in front, by
    /// its key.
    UsageAt(ByteKey),
    /// Shows the command in a terminal that a notice was about.
    OpenCommand(ChatId),
    /// Opens what a notice of a device asking to pair was about.
    OpenAsk {
        profile: ByteKey,
        host: ByteKey,
    },
    /// What [`ToolsAct::Beside`] and [`ToolsAct::Over`] do beside a chat, for
    /// the files of a device.
    DeviceBeside(bool),
    DeviceOver(bool),
    CloseFiles,
    /// In the panel an agent's settings are picked from, while it is open.
    Picker(PickerAct),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SidebarAct {
    /// Hides the list where it shows, brings it back where it does not.
    Toggle,
    /// The platform says whether it fits beside the chat and its tools.
    Fits(bool),
    /// Lists the settled agents in place of the others, or the others.
    Settled(bool),
    /// An arrow pressed in the list: the chat it comes to opens beside it,
    /// and the keys stay in the list.
    Walk(Arrow),
    /// The next or previous agent from wherever the keys are.
    Step(Arrow),
    /// Down from the search into what it found.
    IntoList,
    /// Return in the search: the first agent found opens, and the whole list
    /// is back around it.
    OpenFound,
    /// Return in the list: the keys go to the chat that is open, and the whole
    /// list is back.
    Enter,
    /// Escape in the search: it is cleared, and the list has the keys.
    LeaveSearch,
    /// Find: the list with its search ready to type in.
    Find,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToolsAct {
    /// Shows the tool window, or hides it.
    Toggle,
    /// Gives it the chat's room as well, or gives the chat back.
    Wide(bool),
    /// A tab to choose a tool in.
    NewTab,
    /// Opens this in a tab, or shows the tab that has it.
    Open(Shows),
    Show(u64),
    Close(u64),
    /// Shows the terminal looked at last, or hides the one showing.
    Terminal,
    /// A blank page of the agent's workspace.
    Browser,
    /// Stands the list of files beside a review or an open file, or takes it
    /// away. That is remembered, and is how every later one opens.
    Beside(bool),
    /// Brings the same list up over it, where there is no room beside.
    Over(bool),
    /// Searches what is in front, with the keys: the folders of the Files
    /// tab, the review, or a file aside in its own text.
    Find,
    /// A search for a file of the agent's over the chat, with the keys.
    GoToFile,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WindowAct {
    /// The main window comes back as it was, as from the Dock.
    Show,
    /// The main window is closed. The app stays, with everything in it.
    Close,
    CloseSettings,
    /// The platform says which window the person put in front.
    Front(Window),
}

impl From<Act> for DeskIntent {
    fn from(act: Act) -> Self {
        Self::Act(act)
    }
}

impl Shape for Desk {
    type Config = DeskConfig;
    type Nav = Place;
    type Intent = DeskIntent;
    type Frame = DeskFrame;

    const QUESTIONS: Questions = Questions::Together;
    const OVERVIEW: Overview = Overview::Beside;
    const TERMINAL: bool = false;

    fn new(config: DeskConfig) -> Place {
        let mut place = Place::default();
        (place.main, place.for_ask) = (!config.opened_for_ask, config.opened_for_ask);
        place
    }

    fn holder(config: &DeskConfig) -> Holder {
        config.holder
    }

    fn takes_copied(_: &DeskConfig) -> bool {
        true
    }

    fn guards_secrets(config: &DeskConfig) -> bool {
        config.guards_secrets
    }

    fn manner(config: &DeskConfig) -> Manner {
        config.manner.clone()
    }

    fn go(place: &mut Place, body: &mut Body, intent: DeskIntent, cx: &mut Cx<'_>) {
        let said = matches!(
            intent,
            DeskIntent::Sidebar(SidebarAct::Fits(_)) | DeskIntent::Window(WindowAct::Front(_))
        );
        if !said {
            place.start.touched();
        }
        match intent {
            DeskIntent::Act(act) => {
                // A comment begun, or one to change, takes the keys in its
                // field.
                let writes = matches!(
                    act,
                    Act::Review(
                        _,
                        ReviewAct::Comment
                            | ReviewAct::CommentOn(_)
                            | ReviewAct::Write(_)
                            | ReviewAct::Edit(_)
                    )
                );
                match &act {
                    Act::Review(_, ReviewAct::Step { .. }) => place.keys.by_arrows = true,
                    Act::Review(
                        _,
                        ReviewAct::Tap(_)
                        | ReviewAct::Select(_)
                        | ReviewAct::Extend(_)
                        | ReviewAct::CommentOn(_)
                        | ReviewAct::Edit(_),
                    ) => place.keys.by_arrows = false,
                    // The button that did it goes with the comment.
                    Act::Review(chat, ReviewAct::Save | ReviewAct::Cancel | ReviewAct::GoAhead)
                        if place.keys.by_arrows =>
                    {
                        cx.give_keys(KeysTarget::Review(chat.clone()));
                    }
                    _ => {}
                }
                // A search opened takes them in its own.
                let find = match &act {
                    Act::Files(of, FilesAct::Find(at, FindAct::Open)) => {
                        Some(FieldId::FindFiles(of.clone(), at.clone()))
                    }
                    Act::Files(of, FilesAct::File(id, FileAct::Find(FileFind::Open))) => {
                        Some(FieldId::FileSearch(of.clone(), *id))
                    }
                    _ => None,
                };
                // The choices for a machine to add come up with the keys in
                // what ssh is to be given.
                let ssh = match &act {
                    Act::Devices(profile, DevicesAct::Add(_) | DevicesAct::AddTyped) => {
                        Some(profile.clone())
                    }
                    _ => None,
                };
                // Going to a file is done with the list that led there.
                let left = match &act {
                    Act::Review(chat, ReviewAct::GoTo { .. } | ReviewAct::GoToFound)
                    | Act::Files(FilesOf::Agent(chat), FilesAct::Open { .. }) => Some(chat),
                    _ => None,
                };
                if let Some(tools) = left.and_then(|chat| place.tools.get_mut(chat)) {
                    tools.list_over = false;
                }
                let marks = matches!(act, Act::Reports(ReportsAct::Mark(_)));
                let answers = match &act {
                    Act::Asks(
                        chat,
                        AsksAct::Refuse { ask, .. }
                        | AsksAct::Do { ask, .. }
                        | AsksAct::Key { ask, .. },
                    ) => Some((chat.clone(), ask.clone(), body.opened_on(chat, ask))),
                    _ => None,
                };
                // Whoever turns to a question has its keys on it.
                let turned = match &act {
                    Act::Asks(chat, AsksAct::TurnTo { .. } | AsksAct::Arrow { .. }) => {
                        Some(chat.clone())
                    }
                    _ => None,
                };
                body.act(act, cx);
                if let Some(chat) = turned {
                    cx.give_keys(KeysTarget::Ask(chat));
                }
                // A field somebody opens to say more in is typed in at once.
                if let Some((chat, ask, before)) = answers {
                    let mut now = body.opened_on(&chat, &ask).into_iter();
                    if let Some(new) = now.find(|field| !before.contains(field)) {
                        cx.give_keys(KeysTarget::Field(FieldId::Ask(chat, ask, new)));
                    }
                }
                // What is wrong with a part just marked is typed at once.
                if let Some(mark) = body.reports.last_mark().filter(|_| marks) {
                    cx.give_keys(KeysTarget::Field(FieldId::ReportMark(mark)));
                }
                if writes {
                    place.owe(Owed::Front, cx);
                }
                if let Some(field) = find {
                    if let FieldId::FindFiles(FilesOf::Device { .. }, _) = field {
                        place.device_over(true);
                    }
                    cx.give_keys(KeysTarget::Field(field));
                }
                let chosen = ssh.filter(|profile| {
                    let at = body.profiles.get(&profile.0);
                    at.is_some_and(|at| at.devices.choosing())
                });
                if let Some(profile) = chosen {
                    cx.give_keys(KeysTarget::Field(FieldId::SshConnectsAs(profile)));
                }
            }
            DeskIntent::OpenChat(chat) => {
                place.open(body, chat, cx.told());
                place.owe(Owed::Words, cx);
            }
            DeskIntent::OpenPage(page) => place.open_page(body, page, cx),
            DeskIntent::Go(way) => place.go(way, cx),
            DeskIntent::Sidebar(act) => place.sidebar(body, act, cx),
            DeskIntent::Tools(chat, act) => place.tools_act(body, chat, act, cx),
            DeskIntent::Window(WindowAct::Show) => {
                (place.main, place.window) = (true, Window::Main);
                place.for_ask = false;
            }
            DeskIntent::OpenAsk { profile, host } => place.open_ask(body, profile, host, cx),
            DeskIntent::OpenCommand(command) => place.open_command(body, command, cx),
            DeskIntent::Window(WindowAct::Close) => place.main = false,
            DeskIntent::Window(WindowAct::CloseSettings) => {
                (place.settings, place.window) = (false, Window::Main);
            }
            DeskIntent::Window(WindowAct::Front(window)) => place.window = window,
            // With a page in front only that page changes size.
            DeskIntent::Code(step) => {
                let shown = place.chat_shown().cloned();
                let page = shown.is_some_and(|chat| place.tools_of(&chat).zoom(step));
                if !page {
                    place.start.step_code(step, cx);
                }
            }
            DeskIntent::UsageAt(account) => {
                if let Some(profile) = body.accounts.current().cloned() {
                    let open = UsageAct::OpenAccount(account);
                    body.act(Act::Usage(ByteKey(profile), open), cx);
                    place.show(Rail::Usage);
                }
            }
            DeskIntent::PutAwayNotMade => {
                if let Some(walk) = place.walk_mut() {
                    walk.not_made = None;
                }
            }
            DeskIntent::DeviceBeside(beside) => {
                place.device_over(false);
                place.start.list_beside(beside, cx);
            }
            DeskIntent::DeviceOver(over) => place.device_over(over),
            DeskIntent::CloseFiles => place.device = None,
            DeskIntent::Picker(act) => place.picker_act(body, act, cx),
        }
    }

    fn said(place: &mut Place, body: &mut Body, news: News, cx: &mut Cx<'_>) {
        match news {
            News::Composer(chat, ComposerNews::Sent) => {
                if let Some(at) = body.chats.get_mut(&chat) {
                    at.feed.to_newest(&chat, cx);
                }
            }
            // Words added to the message from a tool: the chat comes back
            // beside the tool, its message taking the keys.
            News::Composer(chat, ComposerNews::TakeKeys) => {
                place.tools_of(&chat).widen(false);
                if place.chat_shown() == Some(&chat) {
                    place.owe(Owed::Words, cx);
                }
            }
            // Nothing on screen belongs to another account: the place follows
            // the profile in front as it settles.
            News::Switched | News::SandboxesConnected { .. } => {}
            // The page they were shared from lists them.
            News::FilesShared(_) => {}
            // The chats it was missed in are told by the body.
            News::SignedIn { .. } => {}
            News::OpenSandboxes => place.show(Rail::Sandboxes),
            News::Composer(_, ComposerNews::Pick(_) | ComposerNews::AskName) => {}
            // The box they are written in says so itself.
            News::WriteTo { .. } => {}
            News::AlwaysReport => body.settings.set(Switch::AutoReports, true),
            News::NewAgent(NewAgentNews::Started(chat)) | News::OpenChat(chat) => {
                place.open(body, chat, cx.told());
                place.owe(Owed::Words, cx);
            }
            News::NewAgent(NewAgentNews::NotMade(not_made)) => place.not_made(not_made),
            News::OpenTerminal(chat, terminal) => {
                place.open(body, chat.clone(), cx.told());
                place.asked = Some((chat, terminal));
            }
            // A terminal's view has a tab, in front with the keys on it.
            News::Terminals(chat, TerminalsNews::Shown(view)) => {
                place.tools_of(&chat).show(Shows::Terminal(view));
                if place.chat_shown() == Some(&chat) {
                    place.owe(Owed::Front, cx);
                }
            }
            News::Terminals(chat, TerminalsNews::Gone(view)) => {
                let tools = place.tools_of(&chat);
                let tab = tools.last(|it| *it == Shows::Terminal(view));
                if let Some(id) = tab.map(|tab| tab.id) {
                    tools.close(id);
                }
            }
            // The chat takes what is sent to it, and the files a path.
            News::Terminals(
                _,
                TerminalsNews::Captured(_)
                | TerminalsNews::OpenFile { .. }
                | TerminalsNews::Link(_),
            ) => {}
            // A page opened has a tab of its own in front; a blank one has
            // the keys in its address field.
            News::Previews(chat, PreviewsNews::Shown(page)) => {
                place.tools_of(&chat).show(Shows::Page(page));
                if place.chat_shown() == Some(&chat) {
                    place.owe(Owed::Front, cx);
                }
            }
            News::Previews(chat, PreviewsNews::Visited(page)) => {
                cx.give_keys(KeysTarget::Page(chat, page));
            }
            // Its tabs go once it is left, and Back passes over it.
            News::Deleted(chat) => {
                if let Some(walk) = place.walks.get_mut(&chat.profile)
                    && walk.centre.as_ref() == Some(&chat)
                {
                    walk.visit(None);
                }
            }
            // The list stands beside the chat, which stays.
            News::Settled(_) => {}
            News::Paired { profile, host } => place.paired_here(profile, host),
            News::OfferAccount { .. } => {}
            News::OpenReview(chat) => {
                place.tools_of(&chat).show(Shows::Review);
                if place.chat_shown() == Some(&chat) && keys::on_no_field(cx) {
                    place.owe(Owed::Front, cx);
                }
            }
            // The review goes to the file's changes as it comes up.
            News::Files(FilesOf::Agent(chat), FilesNews::Change { path, line }) => {
                let place = ReviewPlace { path, line };
                body.act(Act::Review(chat, ReviewAct::Open(Some(place))), cx);
            }
            News::Files(of, news) => place.heard_of_files(body, of, news, cx),
            News::OpenFiles(of, _) => place.device_files(of),
            News::NewAgentOn { .. } | News::NewAgentLike(_) => place.open_new_agent(body),
        }
    }

    fn settle(place: &mut Place, body: &mut Body, cx: &mut Cx<'_>) -> bool {
        let resumed = place.settle_start(body, cx);
        let moved = place.settle(body, cx);
        place.settle_picker(body, cx.told());
        place.settle_notices(body, cx);
        // A shell a notification named shows once its chat is there.
        let asked = (place.asked).take_if(|(chat, _)| body.chats.contains_key(chat));
        if let Some((chat, terminal)) = asked.clone() {
            body.act(Act::Terminals(chat, TerminalsAct::Show { terminal }), cx);
        }
        let moved = moved || asked.is_some();
        place.settle_keys(body, cx);
        resumed || moved
    }

    fn wanted(place: &Place, body: &Body, facts: &HostFacts) -> Wanted {
        let mut chats = place.chats_kept();
        if let Some(chat) = place.chat_shown() {
            let interest = chats.entry(chat.clone()).or_default();
            interest.session = SessionWant {
                depth: Depth::Wide,
                open: true,
            };
            interest.in_front = facts.active
                && !facts.locked
                && place.window == Window::Main
                && !place.middle_hidden();
        }
        let device = place.device_shown().and_then(|device| match &device.of {
            FilesOf::Device { profile, host } => {
                Some(((profile.0.clone(), host.0.clone()), device.tools()))
            }
            FilesOf::Agent(_) => None,
        });
        Wanted {
            pages: place.pages(body),
            chats,
            devices: device.into_iter().collect(),
        }
    }

    fn frame(place: &Place, body: &Body, told: &Told, keys: &Keyboard) -> DeskFrame {
        place.frame(body, told, keys)
    }

    fn leaving(place: &Place, _: &Body, cx: &mut Cx<'_>) {
        place.keep_resume(cx);
    }

    fn check(place: &Place, body: &Body, kit: &Kit) -> Result<(), Broken> {
        for (chat, interest) in place.chats_kept() {
            let tabs = place.tools.get(&chat).into_iter().flat_map(|it| &it.tabs);
            let tabbed: Vec<Tool> = tabs.flat_map(|tab| tab.tools()).collect();
            let untabbed = interest.tools.iter();
            let mut untabbed =
                untabbed.filter(|tool| **tool != Tool::Card && !tabbed.contains(tool));
            if let Some(tool) = untabbed.next() {
                return Err(Broken(format!(
                    "{tool:?} of {chat:?} is on screen with no tab"
                )));
            }
        }
        if let Some(wanted) = kit.keys().wanted()
            && !place.shows(&wanted.target, body, kit.told())
        {
            return Err(Broken(format!(
                "{:?} was asked to take the keys and is not on screen",
                wanted.target
            )));
        }
        Ok(())
    }
}

impl Place {
    /// What each chat is wanted for by the window: the chat on screen with
    /// what is beside it, and the others whose tabs wait.
    fn chats_kept(&self) -> BTreeMap<ChatId, Interest> {
        let mut chats = BTreeMap::new();
        for (chat, tools) in &self.tools {
            if tools.holds() {
                let kept = Interest {
                    keep: true,
                    ..Interest::default()
                };
                chats.insert(chat.clone(), kept);
            }
        }
        if let Some(chat) = self.chat_shown() {
            let interest = chats.entry(chat.clone()).or_default();
            if let Some(tools) = self.tools.get(chat) {
                interest.tools = tools.shown();
            }
            if !self.covered() {
                interest.tools.insert(Tool::Card);
            }
        }
        chats
    }

    fn go(&mut self, way: Way, cx: &mut Cx<'_>) {
        let told = cx.told();
        let Some(walk) = self.front.as_ref().and_then(|it| self.walks.get_mut(it)) else {
            return;
        };
        walk.go(way, |chat| Place::exists(chat, told));
        self.rail = Rail::Agents;
        self.owe(Owed::Words, cx);
    }

    fn open_page(&mut self, body: &mut Body, page: Page, cx: &mut Cx<'_>) {
        match page {
            Page::NewAgent => {
                self.open_new_agent(body);
                self.owe(Owed::Words, cx);
            }
            Page::Fleet => {
                self.show(Rail::Agents);
                self.bring_sidebar();
            }
            Page::Devices => self.show(Rail::Devices),
            Page::Usage => self.show(Rail::Usage),
            Page::Sandboxes => self.show(Rail::Sandboxes),
            Page::Secrets => self.show(Rail::Secrets),
            Page::Settings => (self.settings, self.window) = (true, Window::Settings),
            // Always in the main window, beside the rest.
            Page::Accounts => self.main = true,
            // Setup takes the window by itself; a computer buys Pro on
            // the web.
            Page::Setup | Page::Pro | Page::DevicesPeek => {}
        }
    }

    fn not_made(&mut self, not_made: NotMade) {
        let profile = not_made.chat.profile.clone();
        let waiting = self.front.as_ref() == Some(&profile) && self.new_agent_shown();
        let walk = self.walks.entry(profile).or_default();
        // What was written is shown where the person was waiting for it.
        // Anyone busy elsewhere is told, and stays where they are.
        let there = walk.centre.as_ref() == Some(&not_made.chat);
        if there {
            walk.visit(None);
        }
        if !(waiting || there) || !not_made.on_page {
            walk.not_made = Some(not_made);
        }
    }

    fn tools_act(&mut self, body: &mut Body, chat: ChatId, act: ToolsAct, cx: &mut Cx<'_>) {
        let shown = self.chat_shown() == Some(&chat);
        self.alone = false;
        let tools = self.tools_of(&chat);
        let terminal = |tools: &tools::Tools| {
            let front = tools.front().map(|tab| &tab.shows);
            matches!(front, Some(Shows::Terminal(_)))
        };
        // Whoever opens a review with a button they came to by Tab reads on in
        // it. One pressed with the pointer leaves the keys where they type.
        let nowhere = keys::on_no_field(cx);
        let typed_in = |tools: &tools::Tools| {
            let review = tools.front().is_some_and(|tab| tab.shows == Shows::Review);
            terminal(tools) || (review && nowhere)
        };
        let owed = match act {
            ToolsAct::Toggle => {
                tools.toggle();
                None
            }
            ToolsAct::Wide(wide) => {
                tools.widen(wide);
                (!wide).then_some(Owed::Words)
            }
            ToolsAct::NewTab => {
                tools.show(Shows::Choosing);
                None
            }
            ToolsAct::Open(shows) => {
                tools.show(shows);
                typed_in(tools).then_some(Owed::Front)
            }
            ToolsAct::Show(id) => {
                tools.select(id);
                typed_in(tools).then_some(Owed::Front)
            }
            ToolsAct::Close(id) => {
                let tab = tools.close(id);
                let closing = tab.as_ref().and_then(|tab| tab.shows.closing(&chat));
                if let Some(close) = closing {
                    body.act(close, cx);
                }
                // A review closed opens afresh the next time.
                let review = tab.as_ref().is_some_and(|tab| tab.shows == Shows::Review);
                if let Some(at) = body.chats.get_mut(&chat).filter(|_| review) {
                    at.review.close();
                }
                let file = tab.and_then(|tab| tab.file());
                let files = body.files(&FilesOf::Agent(chat.clone()));
                if let (Some(file), Some(files)) = (file, files) {
                    files.close(file);
                }
                None
            }
            ToolsAct::Beside(beside) => {
                tools.list_over = false;
                self.start.list_beside(beside, cx);
                return;
            }
            ToolsAct::Over(over) => {
                tools.list_over = over;
                return;
            }
            ToolsAct::Browser => {
                body.act(Act::Previews(chat, PreviewsAct::Browse), cx);
                return;
            }
            ToolsAct::Terminal if tools.open && terminal(tools) => {
                tools.shut();
                None
            }
            // A review in front is searched in its own field.
            ToolsAct::Find if tools.front().is_some_and(|tab| tab.shows == Shows::Review) => {
                tools.list_over = true;
                if shown {
                    cx.give_keys(KeysTarget::Field(FieldId::ReviewSearch(chat)));
                }
                return;
            }
            // So is a file aside in front, in its own text.
            ToolsAct::Find
                if let Some(Shows::File(id)) = tools.front().map(|tab| tab.shows.clone()) =>
            {
                let of = FilesOf::Agent(chat);
                let find = FilesAct::File(id, FileAct::Find(FileFind::Open));
                body.act(Act::Files(of.clone(), find), cx);
                if shown {
                    cx.give_keys(KeysTarget::Field(FieldId::FileSearch(of, id)));
                }
                return;
            }
            ToolsAct::Find | ToolsAct::GoToFile => {
                let finder = match act {
                    ToolsAct::Find => Finder::In(Listing::Tree),
                    _ => Finder::Over,
                };
                tools.list_over = act == ToolsAct::Find;
                let of = FilesOf::Agent(chat);
                let find = FilesAct::Find(finder.clone(), FindAct::Open);
                body.act(Act::Files(of.clone(), find), cx);
                if shown {
                    cx.give_keys(KeysTarget::Field(FieldId::FindFiles(of, finder)));
                }
                return;
            }
            ToolsAct::Terminal => {
                let last = tools.last(|it| matches!(it, Shows::Terminal(_)));
                let last = last.map(|tab| tab.shows.clone());
                match last {
                    Some(shows) => {
                        tools.show(shows);
                        Some(Owed::Front)
                    }
                    // With none, the shell used last comes up in a tab of its
                    // own, or a new one, as the terminals say.
                    None => {
                        body.act(Act::Terminals(chat, TerminalsAct::Open), cx);
                        return;
                    }
                }
            }
        };
        if let Some(owed) = owed.filter(|_| shown) {
            self.owe(owed, cx);
        }
    }
}

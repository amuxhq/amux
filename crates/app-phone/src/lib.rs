//! The phone apps, on iPhone and Android: two tabs, each a stack of pages,
//! sheets over them, and Back.
//!
//! The stack is the core's. The native navigation follows it, and says only
//! what the person did: a back gesture that committed, the bar's back button
//! and Android's Back are one [`PhoneIntent::Leave`] of the page on top, so a
//! second press, or a press as the page goes by itself, takes nothing more.
//!
//! The two phones differ only in what [`PhoneConfig`] declares.

uniffi::setup_scaffolding!("amux_app_phone");

mod place;
mod screen;

use app_core::accounts::{AccountsAct, Holder};
use app_core::asks::Questions;
use app_core::card::{CardAct, Overview};
use app_core::composer::ComposerNews;
use app_core::files::FilesOf;
use app_core::kit::{Broken, ChatId, Cx, HostFacts, Keyboard, Kit, ProfileId, Told};
use app_core::new_agent::{Manner, NewAgentAct, NewAgentNews, RunsIn};
use app_core::previews::PreviewsNews;
use app_core::sandboxes::SandboxesAct;
use app_core::settings::Switch;
use app_core::terminals::{TerminalsAct, TerminalsNews};
use app_core::usage::UsageAct;
use app_core::{Act, Body, ByteKey, Core, News, Screen, Shape, Tool, Wanted};
pub use place::{Place, StackPage};
pub use screen::{
    GoneAgent, KeysTo, PhoneChanges, PhoneFrame, PhoneOffer, PhoneOfferView, PhoneOffers,
    PhoneOpened, PhonePart, PhoneTabView, SheetView,
};

/// The phone app's core.
pub type PhoneCore = Core<Phone>;

pub type PhoneScreen = Screen<PhoneFrame>;

#[derive(Debug)]
pub enum Phone {}

/// What one phone does its own way. Everything else is the same on both.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PhoneConfig {
    pub new_agent: Showing,
    pub settings: Showing,
    /// The phone has a Back of its own, which acts at the foot of a tab too:
    /// it clears a search of the list, and goes from Devices to Agents
    /// before it leaves the app.
    pub system_back: bool,
    /// What opens the person's secrets can be kept on this phone. The bridge
    /// says so, which is given the phone's lock.
    #[uniffi(default = false)]
    pub guards_secrets: bool,
}

impl PhoneConfig {
    pub fn iphone() -> Self {
        Self {
            new_agent: Showing::Sheet,
            settings: Showing::Sheet,
            system_back: false,
            guards_secrets: false,
        }
    }

    pub fn android() -> Self {
        Self {
            new_agent: Showing::Page,
            settings: Showing::Page,
            system_back: true,
            guards_secrets: false,
        }
    }
}

/// How something that is not of one tab is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Showing {
    /// Over the tabs, with a way to put it away.
    Sheet,
    /// On the stack of the tab on show.
    Page,
}

/// The tabs, each with a stack of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum Tab {
    /// The list of agents, and their chats over it.
    #[default]
    Agents,
    Devices,
}

/// A page on a stack.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PhonePage {
    Chat(ChatId),
    /// The chat again, over a file or a review of its, with the keys in its
    /// field: going back returns to what was being read.
    Message(ChatId),
    /// Something of the chat's, over it.
    Tool(ChatId, Tool),
    /// A folder or a file of a device's own files, looked through with no
    /// agent: always `FilesOf::Device`.
    DeviceFiles(FilesOf, Tool),
    /// The list of settled agents, over the Agents tab.
    Settled,
    /// What sandboxes run on and share, over the Agents tab.
    Sandboxes,
    /// What every agent in one is told, and their skills, over that.
    OverSandboxes,
    /// The keys and passwords agents may ask for, over the Agents tab.
    Secrets,
    Usage,
    /// The provider account open in Usage, over it.
    UsageAccount,
    NewAgent,
    Settings,
    /// Buying Pro in the phone's own store, over the tab on show.
    Pro,
}

impl PhonePage {
    /// The chat it is of, if it is one's.
    pub fn chat(&self) -> Option<&ChatId> {
        match self {
            PhonePage::Chat(chat) | PhonePage::Message(chat) | PhonePage::Tool(chat, _) => {
                Some(chat)
            }
            PhonePage::DeviceFiles(..)
            | PhonePage::Settled
            | PhonePage::Sandboxes
            | PhonePage::OverSandboxes
            | PhonePage::Secrets
            | PhonePage::Usage
            | PhonePage::UsageAccount
            | PhonePage::Pro
            | PhonePage::NewAgent
            | PhonePage::Settings => None,
        }
    }

    /// The account it is of, if it is one's.
    fn profile(&self) -> Option<&ProfileId> {
        match self {
            PhonePage::DeviceFiles(FilesOf::Device { profile, .. }, _) => Some(&profile.0),
            page => page.chat().map(|chat| &chat.profile),
        }
    }

    /// Whether it is of these files' chat or device.
    fn of(&self, files: &FilesOf) -> bool {
        match (self, files) {
            (PhonePage::DeviceFiles(of, _), _) => of == files,
            (page, FilesOf::Agent(chat)) => page.chat() == Some(chat),
            (_, FilesOf::Device { .. }) => false,
        }
    }

    /// The chat it shows, words and field, if it shows one.
    fn reads(&self) -> Option<&ChatId> {
        match self {
            PhonePage::Chat(chat) | PhonePage::Message(chat) => Some(chat),
            _ => None,
        }
    }
}

/// Where on the phone something is shown. Several are there at once: a page
/// slides over the one beneath, and a sheet stands over both.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PhonePlace {
    /// What a tab's stack stands on.
    Tab(Tab),
    /// The page of one device, over the list of them, where it slides over
    /// that. The core has no page for it: it is the one the list has open.
    Device(ByteKey),
    /// The overview of a chat, which comes in over the chat's page from the
    /// side. There whenever the chat has one: a finger pulls it in before the
    /// core has it open.
    Card(ChatId),
    Page(PhonePage),
    /// Over the tabs and their pages. One sheet can come up as another goes
    /// down, so each has its own number.
    Sheet(u64),
}

/// What is shown over the tabs.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SheetKind {
    NewAgent,
    Settings,
    /// The person's accounts, to switch between.
    Accounts,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PhoneIntent {
    Act(Act),
    /// Goes to a tab, or to the foot of the one on show.
    Tab(Tab),
    Open(PhonePage),
    /// New Agent, for one in a sandbox: with no device paired there is nowhere
    /// else for it to run.
    UseTheCloud,
    /// Raises the list of accounts.
    Accounts,
    /// Leaves the page or the sheet with this id, if it is the one on top.
    Leave(u64),
}

impl From<Act> for PhoneIntent {
    fn from(act: Act) -> Self {
        Self::Act(act)
    }
}

impl Shape for Phone {
    type Config = PhoneConfig;
    type Nav = Place;
    type Intent = PhoneIntent;
    type Frame = PhoneFrame;

    const QUESTIONS: Questions = Questions::OneByOne;
    const OVERVIEW: Overview = Overview::PulledIn;
    const TERMINAL: bool = false;

    fn new(config: PhoneConfig) -> Place {
        Place::new(config)
    }

    /// Start is a button on a phone, pressed on purpose, so an agent may be
    /// started with nothing said to it.
    fn manner(_: &PhoneConfig) -> Manner {
        Manner {
            needs_words: false,
            first_message: false,
            ..Manner::default()
        }
    }

    fn guards_secrets(config: &PhoneConfig) -> bool {
        config.guards_secrets
    }

    /// Each account on a phone has a profile of its own, signed in through
    /// the system's browser.
    fn holder(_: &PhoneConfig) -> Holder {
        Holder::App
    }

    fn go(place: &mut Place, body: &mut Body, intent: PhoneIntent, cx: &mut Cx<'_>) {
        match intent {
            // A phone sells Pro in its own store, never on a page of the
            // web. Any pairing sheet that offered Get Pro steps aside first.
            PhoneIntent::Act(Act::Accounts(AccountsAct::GetPro(profile))) => {
                body.act(
                    Act::Devices(profile, app_core::devices::DevicesAct::PutAwayPairing),
                    cx,
                );
                place.open(body, PhonePage::Pro);
            }
            PhoneIntent::Act(act @ Act::Usage(_, UsageAct::OpenAccount(_))) => {
                body.act(act, cx);
                place.open(body, PhonePage::UsageAccount);
            }
            PhoneIntent::Act(
                act @ Act::Sandboxes(
                    _,
                    SandboxesAct::OpenPersonal | SandboxesAct::OpenRepository(_),
                ),
            ) => {
                body.act(act, cx);
                place.open(body, PhonePage::OverSandboxes);
            }
            PhoneIntent::Act(act) => body.act(act, cx),
            PhoneIntent::Tab(tab) => {
                if let Some(profile) = body.accounts.current().cloned() {
                    body.act(
                        Act::Devices(
                            app_core::ByteKey(profile),
                            app_core::devices::DevicesAct::PutAwayPairing,
                        ),
                        cx,
                    );
                }
                place.tab(tab);
            }
            PhoneIntent::Open(PhonePage::Settled) => {
                place.open(body, PhonePage::Settled);
                if let Some(profile) = body.accounts.current().cloned()
                    && let Some(at) = body.profiles.get_mut(&profile)
                {
                    at.fleet.unfold_closed();
                }
            }
            PhoneIntent::Open(page) => place.open(body, page),
            PhoneIntent::UseTheCloud => {
                if let Some(profile) = body.accounts.current().cloned() {
                    let sandbox = NewAgentAct::RunIn(RunsIn::NewSandbox);
                    body.act(Act::NewAgent(profile.into(), sandbox), cx);
                }
                place.open(body, PhonePage::NewAgent);
            }
            PhoneIntent::Accounts => place.raise(SheetKind::Accounts),
            PhoneIntent::Leave(id) => place.leave(id),
        }
    }

    fn said(place: &mut Place, body: &mut Body, news: News, cx: &mut Cx<'_>) {
        match news {
            News::Composer(chat, ComposerNews::Sent) => {
                if let Some(at) = body.chats.get_mut(&chat) {
                    at.feed.to_newest(&chat, cx);
                }
            }
            News::Composer(chat, ComposerNews::TakeKeys) => place.take_keys(chat),
            // The body has the card pick; it is drawn over the chat.
            News::Composer(_, ComposerNews::Pick(_) | ComposerNews::AskName) => {}
            // The box they are written in says so itself.
            News::WriteTo { .. } => {}
            News::AlwaysReport => body.settings.set(Switch::AutoReports, true),
            News::NewAgent(NewAgentNews::Started(chat)) => place.started(chat),
            News::NewAgent(NewAgentNews::NotMade(not_made)) => place.not_made(not_made),
            News::OpenChat(chat) => place.open_chat(body, chat),
            News::OpenTerminal(chat, terminal) => {
                place.open_chat(body, chat.clone());
                place.ask_terminal(chat, terminal);
            }
            // A terminal shown opens as a page over its chat.
            News::Terminals(chat, TerminalsNews::Shown(view)) => {
                place.show_terminal(&chat, view);
            }
            News::Terminals(chat, TerminalsNews::Gone(view)) => {
                place.drop_page(&PhonePage::Tool(chat, Tool::Terminal(view)));
            }
            // Capturing a command or screen puts it into the chat's composer
            // and returns to that chat.
            News::Terminals(chat, TerminalsNews::Captured(_)) => {
                place.leave_terminal(&chat);
            }
            // Where each of these goes is built with the pages.
            News::Terminals(_, TerminalsNews::OpenFile { .. } | TerminalsNews::Link(_)) => {}
            News::Previews(_, PreviewsNews::Visited(_)) => {}
            News::Previews(chat, PreviewsNews::Shown(page)) => {
                if let Some(close) = place.browse(chat, page) {
                    body.act(close, cx);
                }
            }
            News::OpenReview(chat) => {
                place.open_chat(body, chat.clone());
                place.over_chat(&chat, PhonePage::Tool(chat.clone(), Tool::Review));
            }
            News::Settled(chat) => place.settled(&chat),
            News::Deleted(chat) => place.forget(&chat),
            News::Files(of, news) => place.heard_of(body, of, news),
            News::OpenFiles(of, _) => {
                let root = PhonePage::DeviceFiles(of, Tool::Folder(String::new()));
                place.open(body, root);
            }
            News::NewAgentOn { .. } | News::NewAgentLike(_) => {
                place.open(body, PhonePage::NewAgent)
            }
            // The body makes the offers; nothing here moves.
            News::Paired { .. } | News::OfferAccount { .. } => {}
            News::OpenSandboxes => place.open(body, PhonePage::Sandboxes),
            // Settling follows the account in front, wherever it changed.
            News::Switched | News::SandboxesConnected { .. } => {}
            // It has no checkout to share files from.
            News::FilesShared(_) => {}
            // The chats it was missed in are told by the body.
            News::SignedIn { .. } => {}
        }
    }

    fn settle(place: &mut Place, body: &mut Body, cx: &mut Cx<'_>) -> bool {
        let asked = place.asked_terminal(body);
        if let Some((chat, terminal)) = asked.clone() {
            body.act(Act::Terminals(chat, TerminalsAct::Show { terminal }), cx);
        }
        // The proxy of a page closed here closes as the body settles again.
        let closed = place.browsed_gone();
        let closing = !closed.is_empty();
        for close in closed {
            body.act(close, cx);
        }
        let card = place.card_left(body);
        let covered = card.is_some();
        if let Some(chat) = card {
            body.act(Act::Card(chat, CardAct::Close), cx);
        }
        let closed = [place.account_left(body), place.over_sandboxes_left(body)];
        let left = closed.iter().any(Option::is_some);
        for close in closed.into_iter().flatten() {
            body.act(close, cx);
        }
        place.settle(body, cx.told()) || left || asked.is_some() || closing || covered
    }

    fn wanted(place: &Place, body: &Body, facts: &HostFacts) -> Wanted {
        place.wanted(body, facts)
    }

    fn frame(place: &Place, body: &Body, told: &Told, _: &Keyboard) -> PhoneFrame {
        place.frame(body, told)
    }

    fn check(place: &Place, body: &Body, kit: &Kit) -> Result<(), Broken> {
        place.check(body, kit.facts())
    }
}

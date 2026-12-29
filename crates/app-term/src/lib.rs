//! The terminal client: the list of agents and one chat at a time, filling
//! the terminal, worked entirely from the keyboard and the mouse.
//!
//! The terminal program draws what [`TermScreen`] holds, decodes keys and
//! hands them over as [`Key`]s, and keeps only the text being edited and
//! where a list is scrolled. Who has the keys, the leader key, what a key
//! means where it lands and where the person goes are decided here.

mod flyover;
mod frame;
mod keys;
mod layout;
mod needs;
mod place;
mod review;

use app_core::accounts::Holder;
use app_core::asks::Questions;
use app_core::card::Overview;
use app_core::composer::ComposerNews;
use app_core::files::{FilesNews, FilesOf};
use app_core::kit::{
    ChatId, Cx, Depth, Effect, HostFacts, Interest, Keyboard, Ms, ProfileId, SessionWant, Told,
};
use app_core::new_agent::{Manner, NewAgentNews};
use app_core::review::{ReviewAct, ReviewPlace};
use app_core::settings::Switch;
use app_core::{Act, Body, Core, News, Page, Screen, Shape, Tool, Wanted};
pub use flyover::{Choice, Flyover, Setting, What};
pub use frame::{
    Answer, At, ChatAt, HelpOf, Keys, Leader, Notice, Offer, Selected, Steps, TermFrame, ToolAt,
};
pub use keys::{Code, Key};
pub use needs::Needs;
use place::Place;
pub use place::{REPORT_KEY, SANDBOXES_KEY, SECRETS_KEY, SETTINGS_KEY, USAGE_KEY};

/// The terminal client's core.
pub type TermCore = Core<Term>;

pub type TermScreen = Screen<TermFrame>;

#[derive(Debug)]
pub enum Term {}

#[derive(Clone, Debug)]
pub struct TermConfig {
    /// The folder amux was started in is where a new agent works.
    pub manner: Manner,
    /// The leader's letter: `a` makes Ctrl+A the leader.
    pub leader: char,
    /// The profile the client was started for. Without one, the accounts
    /// put in front the one there was last time, or the best there is.
    pub profile: Option<ProfileId>,
    /// The account service a sign-in goes to; empty is the daemon's own.
    pub service: String,
    /// An agent, by its id, whose chat opens once it is listed: the one
    /// asked for when amux started, or the one it was in before an update
    /// started it again.
    pub open: Option<Vec<u8>>,
    /// How long untouched before an update restarts the client.
    pub idle_before_restart: Ms,
}

impl Default for TermConfig {
    fn default() -> Self {
        Self {
            manner: manner(None),
            leader: 'a',
            profile: None,
            service: String::new(),
            open: None,
            idle_before_restart: app_core::updates::IDLE_MS,
        }
    }
}

/// How the terminal starts agents: never with nothing to say, since a
/// stray Return is easy at a keyboard, and always with the first agent its
/// device offers.
pub fn manner(folder: Option<String>) -> Manner {
    Manner {
        needs_words: true,
        first_message: true,
        last_at_work: false,
        folder,
    }
}

/// Everything a person does in the terminal.
#[derive(Clone, Debug, PartialEq)]
pub enum TermIntent {
    /// Something every app does: what the screen offers, or what a text
    /// field says after an edit.
    Act(Act),
    /// A key no text being edited took.
    Key(Key),
    /// Text pasted, which no field took.
    Paste(String),
    /// Somewhere to go, as a click on what offers it.
    Go(Go),
    /// How wide the terminal is, in cells: as it starts and as it changes.
    Size { cols: u16, rows: u16 },
    /// The words dragged over in a chat, as they read, or none once they
    /// are let go.
    Selected(Option<String>),
    /// Words to copy, as the person asked.
    Copy(String),
}

/// Somewhere to go.
#[derive(Clone, Debug, PartialEq)]
pub enum Go {
    Home,
    NewAgent,
    Page(Page),
    Devices,
    /// The list's search, in its top line.
    Search,
    /// Back one step, or close one thing.
    Back,
    Help,
    /// The leader's panel, at once.
    LeaderPanel,
    /// Opens the chat's overview with the keys, gives it the keys, or shuts
    /// it.
    Overview,
    /// The composer takes the keys.
    Composer,
    Tool(Tool),
    /// A tool's whole width, or back beside the chat.
    ToolSize,
    /// The review at its whole width, its search taking what is typed.
    FindInReview,
    CloseTool,
    Leave,
    CopyOnSelect(bool),
    /// The flyover that changes one setting of the agent being started, or
    /// of the chat's agent.
    Setting(Setting),
}

impl Shape for Term {
    type Config = TermConfig;
    type Nav = Place;
    type Intent = TermIntent;
    type Frame = TermFrame;

    const QUESTIONS: Questions = Questions::OneByOne;
    const OVERVIEW: Overview = Overview::Pane;
    const TERMINAL: bool = true;
    const PAGES: bool = false;

    fn new(config: TermConfig) -> Place {
        Place::new(config)
    }

    fn manner(config: &TermConfig) -> Manner {
        config.manner.clone()
    }

    fn go(place: &mut Place, body: &mut Body, intent: TermIntent, cx: &mut Cx<'_>) {
        match intent {
            TermIntent::Act(act) => place.act(body, act, cx),
            TermIntent::Key(key) => place.key(body, key, cx),
            TermIntent::Paste(_) => place.paste(),
            TermIntent::Go(go) => place.go(body, go, cx),
            TermIntent::Size { cols, .. } => place.size(cols),
            TermIntent::Selected(words) => {
                if let Some(words) = &words
                    && place.copy_on_select()
                {
                    cx.effect(Effect::Copy(words.clone()));
                }
                place.selected(words);
            }
            TermIntent::Copy(words) => cx.effect(Effect::Copy(words)),
        }
    }

    /// The terminal runs beside its daemon, which holds the accounts.
    fn holder(_: &Self::Config) -> Holder {
        Holder::Daemon
    }

    fn service(config: &Self::Config) -> String {
        config.service.clone()
    }

    fn idle_before_restart(config: &Self::Config) -> Ms {
        config.idle_before_restart
    }

    fn said(place: &mut Place, body: &mut Body, news: News, cx: &mut Cx<'_>) {
        match news {
            News::Composer(chat, ComposerNews::Sent) => {
                if let Some(at) = body.chats.get_mut(&chat) {
                    at.feed.to_newest(&chat, cx);
                }
            }
            News::Composer(chat, ComposerNews::TakeKeys) => place.composer_keys(&chat),
            News::Composer(_, ComposerNews::Pick(_) | ComposerNews::AskName) => {}
            // The box they are written in says so itself.
            News::WriteTo { .. } => {}
            News::AlwaysReport => body.settings.set(Switch::AutoReports, true),
            // Its chat opens for whoever waits for it on the page; anyone
            // gone elsewhere stays there.
            News::NewAgent(NewAgentNews::Started(chat)) => {
                if place.on_new_agent() {
                    place.open(body, chat);
                }
            }
            News::NewAgent(NewAgentNews::NotMade(not_made)) => {
                place.not_made(&not_made.chat, cx.now);
            }
            News::OpenChat(chat) | News::OpenTerminal(chat, _) => place.open(body, chat),
            // Settling or deleting the chat the person is in goes back to
            // the list.
            News::Settled(chat) | News::Deleted(chat) => place.left(&chat),
            News::Files(FilesOf::Agent(chat), news) => match news {
                FilesNews::Folder(path) => place.tool_in(&chat, Tool::Folder(path)),
                FilesNews::File { id, .. } => place.tool_in(&chat, Tool::File(id)),
                FilesNews::Closed(id) => place.tool_gone(&chat, &Tool::File(id)),
                FilesNews::Change { path, line } => {
                    let place = ReviewPlace { path, line };
                    body.act(Act::Review(chat, ReviewAct::Open(Some(place))), cx);
                }
                // A page goes to the system's browser, a reference into the
                // message, and a new agent through the body.
                FilesNews::Page(_) | FilesNews::Refer { .. } | FilesNews::NewAgent { .. } => {}
            },
            News::OpenReview(chat) => place.tool_in(&chat, Tool::Review),
            // The terminal browses no device's files, and offers no shells:
            // the person is in one already.
            News::Files(FilesOf::Device { .. }, _)
            | News::OpenFiles(..)
            | News::Terminals(..)
            | News::Previews(..) => {}
            News::NewAgentLike(_) => place.new_agent(),
            // It lists no devices to start one from.
            News::NewAgentOn { .. } => {}
            News::OpenSandboxes => place.page(Page::Sandboxes),
            // A new agent runs on it by the body's doing.
            News::SandboxesConnected { .. } => {}
            News::FilesShared(words) => place.say(Notice::Done(words), cx.now),
            // The chats it was missed in are told by the body.
            News::SignedIn { .. } => {}
            // The body makes the offers; nothing here moves.
            News::Paired { .. } | News::OfferAccount { .. } => {}
            // A chat of an account no longer in front goes back to the list.
            News::Switched => {
                let front = body.accounts.current();
                if let Some(chat) = place.chat().filter(|chat| Some(&chat.profile) != front) {
                    let chat = chat.clone();
                    place.left(&chat);
                }
            }
        }
    }

    fn settle(place: &mut Place, body: &mut Body, cx: &mut Cx<'_>) -> bool {
        place.settle(body, cx)
    }

    fn wanted(place: &Place, body: &Body, facts: &HostFacts) -> Wanted {
        let open = place.chat().map(|chat| {
            let interest = Interest {
                session: SessionWant {
                    depth: Depth::Wide,
                    open: true,
                },
                in_front: facts.active && !facts.locked && place.chat_uncovered(body),
                tools: place.tools(),
                ..Interest::default()
            };
            (chat.clone(), interest)
        });
        Wanted {
            pages: place.pages(),
            chats: open.into_iter().collect(),
            devices: Default::default(),
        }
    }

    fn frame(place: &Place, body: &Body, told: &Told, _: &Keyboard) -> TermFrame {
        place.frame(body, told)
    }
}

/// The chats open: at most one.
pub fn open_chat(screen: &TermScreen) -> Option<&ChatId> {
    match &screen.frame.at {
        At::Chat(at) => Some(&at.chat),
        _ => None,
    }
}

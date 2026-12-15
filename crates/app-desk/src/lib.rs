//! The desktop app, on macOS and Windows: one window with the list of
//! agents, a chat, and the tools beside it.

uniffi::setup_scaffolding!("amux_app_desk");

mod screen;

use std::collections::{BTreeMap, BTreeSet};

use app_core::asks::Questions;
use app_core::composer::ComposerNews;
use app_core::kit::{ChatId, Cx, Depth, HostFacts, Interest, SessionWant, Told};
use app_core::new_agent::{Manner, NewAgentNews, NotMade};
use app_core::settings::Switch;
use app_core::terminals::{TerminalsAct, TerminalsNews};
use app_core::{Act, Body, Core, News, Page, Screen, Shape, Tool, Wanted};
pub use screen::{DeskChanges, DeskFrame, DeskPart};

/// The desktop app's core.
pub type DeskCore = Core<Desk>;

pub type DeskScreen = Screen<DeskFrame>;

#[derive(Debug)]
pub enum Desk {}

#[derive(Clone, Debug, Default)]
pub struct DeskConfig {
    pub manner: Manner,
}

/// Where the person is.
#[derive(Debug, Default)]
pub struct Place {
    chat: Option<ChatId>,
    pages: BTreeSet<Page>,
    not_made: Option<NotMade>,
    /// The terminal showing beside each chat, by its view.
    terminals: BTreeMap<ChatId, u64>,
    /// A shell a notification named, for its chat once it is there.
    asked: Option<(ChatId, String)>,
}

impl Place {
    fn open(&mut self, body: &mut Body, chat: ChatId) {
        body.accounts.switch(chat.profile.clone());
        self.chat = Some(chat);
        self.pages.remove(&Page::NewAgent);
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum DeskIntent {
    Act(Act),
    OpenChat(ChatId),
    CloseChat,
    OpenPage(Page),
    ClosePage(Page),
    /// A terminal's tab chosen.
    ShowTerminal(ChatId, u64),
    /// Another tab chosen: the terminal showing goes out of sight.
    HideTerminal(ChatId),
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
    const RESTARTS_IN_FRONT: bool = false;

    fn new(_: DeskConfig) -> Place {
        Place::default()
    }

    fn manner(config: &DeskConfig) -> Manner {
        config.manner.clone()
    }

    fn go(place: &mut Place, body: &mut Body, intent: DeskIntent, cx: &mut Cx<'_>) {
        match intent {
            DeskIntent::Act(act) => body.act(act, cx),
            DeskIntent::OpenChat(chat) => place.open(body, chat),
            DeskIntent::CloseChat => place.chat = None,
            DeskIntent::OpenPage(page) => {
                if page == Page::NewAgent {
                    place.not_made = None;
                }
                place.pages.insert(page);
            }
            DeskIntent::ClosePage(page) => {
                place.pages.remove(&page);
            }
            DeskIntent::ShowTerminal(chat, view) => {
                place.terminals.insert(chat, view);
            }
            DeskIntent::HideTerminal(chat) => {
                place.terminals.remove(&chat);
            }
        }
    }

    fn said(place: &mut Place, body: &mut Body, news: News, cx: &mut Cx<'_>) {
        match news {
            News::Composer(chat, ComposerNews::Sent) => {
                if let Some(at) = body.chats.get_mut(&chat) {
                    at.feed.to_newest(&chat, cx);
                }
            }
            News::AlwaysReport => body.settings.set(Switch::AutoReports, true),
            News::NewAgent(NewAgentNews::Started(chat)) => place.open(body, chat),
            // What was written is shown where the person was waiting for it.
            // Anyone busy elsewhere is told, and stays where they are.
            News::NewAgent(NewAgentNews::NotMade(not_made)) => {
                if place.chat.as_ref() == Some(&not_made.chat) {
                    place.chat = None;
                    place.pages.insert(Page::NewAgent);
                }
                if !place.pages.contains(&Page::NewAgent) || !not_made.on_page {
                    place.not_made = Some(not_made);
                }
            }
            // The terminal comes up beside it once the window has tabs.
            News::OpenChat(chat) => place.open(body, chat),
            News::OpenTerminal(chat, terminal) => {
                place.open(body, chat.clone());
                place.asked = Some((chat, terminal));
            }
            News::Terminals(chat, TerminalsNews::Shown(view)) => {
                place.terminals.insert(chat, view);
            }
            // The tab beside it shows, or the chat alone.
            News::Terminals(chat, TerminalsNews::Gone(view)) => {
                if place.terminals.get(&chat) == Some(&view) {
                    place.terminals.remove(&chat);
                }
            }
            // Where each of these goes is built with the window.
            News::Terminals(_, TerminalsNews::Captured(_) | TerminalsNews::OpenFile { .. }) => {}
            News::Deleted(chat) => {
                if place.chat.as_ref() == Some(&chat) {
                    place.chat = None;
                }
            }
            // The list stands beside the chat, so there is nowhere to go
            // back to.
            News::Settled(_) => {}
            News::Composer(_, ComposerNews::AskName) => {}
            // Where each of these goes is built with the window.
            News::Composer(_, ComposerNews::Pick(_) | ComposerNews::TakeKeys) => {}
        }
    }

    /// A shell a notification named opens once its chat is there.
    fn settle(place: &mut Place, body: &mut Body, cx: &mut Cx<'_>) -> bool {
        let Some((chat, terminal)) = place.asked.take_if(|(chat, _)| body.chats.contains_key(chat))
        else {
            return false;
        };
        body.act(Act::Terminals(chat, TerminalsAct::Show { terminal }), cx);
        true
    }

    fn wanted(place: &Place, _: &Body, facts: &HostFacts) -> Wanted {
        let interest = Interest {
            session: SessionWant {
                depth: Depth::Wide,
                open: true,
            },
            // The list of agents stands beside the chat, every other page
            // over it.
            in_front: facts.active
                && !facts.locked
                && place.pages.iter().all(|page| *page == Page::Fleet),
            ..Interest::default()
        };
        let open = place.chat.iter().map(|chat| {
            let terminal = place.terminals.get(chat).map(|view| Tool::Terminal(*view));
            let interest = Interest {
                tools: terminal.into_iter().collect(),
                ..interest.clone()
            };
            (chat.clone(), interest)
        });
        Wanted {
            pages: place.pages.clone(),
            chats: open.collect(),
        }
    }

    fn frame(place: &Place, body: &Body, told: &Told) -> DeskFrame {
        let current = body.accounts.current();
        let profile = current.and_then(|id| Some((id, body.profiles.get(id)?)));
        let waiting = profile.and_then(|(_, at)| at.new_agent.begins());
        DeskFrame {
            waiting,
            not_made: place.not_made.clone(),
            chat: place.chat.clone(),
            usage: profile.and_then(|(id, at)| at.usage.accounts(id, told)),
        }
    }
}

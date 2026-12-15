//! The desktop app, on macOS and Windows: one window with the list of
//! agents, a chat, and the tools beside it.

uniffi::setup_scaffolding!("amux_app_desk");

mod screen;

use std::collections::BTreeSet;

use app_core::accounts::Holder;
use app_core::asks::Questions;
use app_core::composer::ComposerNews;
use app_core::kit::{ChatId, Cx, Depth, HostFacts, Interest, SessionWant, Told};
use app_core::new_agent::{Manner, NewAgentNews, NotMade};
use app_core::settings::Switch;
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
    pub holder: Holder,
}

/// Where the person is.
#[derive(Debug, Default)]
pub struct Place {
    chat: Option<ChatId>,
    pages: BTreeSet<Page>,
    /// The chats whose review stands beside them.
    reviews: BTreeSet<ChatId>,
    not_made: Option<NotMade>,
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
    /// Shuts the chat's review. Opening it is the review's own.
    CloseReview(ChatId),
    OpenPage(Page),
    ClosePage(Page),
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

    fn holder(config: &DeskConfig) -> Holder {
        config.holder
    }

    fn manner(config: &DeskConfig) -> Manner {
        config.manner.clone()
    }

    fn go(place: &mut Place, body: &mut Body, intent: DeskIntent, cx: &mut Cx<'_>) {
        match intent {
            DeskIntent::Act(act) => body.act(act, cx),
            DeskIntent::OpenChat(chat) => place.open(body, chat),
            DeskIntent::CloseChat => place.chat = None,
            DeskIntent::CloseReview(chat) => {
                if let Some(chat) = body.chats.get_mut(&chat) {
                    chat.review.close();
                }
                place.reviews.remove(&chat);
            }
            DeskIntent::OpenPage(page) => {
                if page == Page::NewAgent {
                    place.not_made = None;
                }
                place.pages.insert(page);
            }
            DeskIntent::ClosePage(page) => {
                place.pages.remove(&page);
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
            News::OpenChat(chat) | News::OpenTerminal(chat, _) => place.open(body, chat),
            News::OpenReview(chat) => {
                place.reviews.insert(chat);
            }
            News::Deleted(chat) => {
                place.reviews.remove(&chat);
                if place.chat.as_ref() == Some(&chat) {
                    place.chat = None;
                }
            }
            // Nothing on screen belongs to another account. What was written
            // for an agent there is kept.
            News::Switched => {
                let front = body.accounts.current();
                place.chat.take_if(|chat| Some(&chat.profile) != front);
                for page in [Page::NewAgent, Page::Devices, Page::Setup] {
                    place.pages.remove(&page);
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

    fn settle(_: &mut Place, _: &mut Body, _: &mut Cx<'_>) -> bool {
        false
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
        let tools = |chat| {
            let review = place.reviews.contains(chat).then_some(Tool::Review);
            review.into_iter().collect()
        };
        let open = place.chat.iter();
        let open = open.map(|chat| {
            let interest = Interest {
                tools: tools(chat),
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

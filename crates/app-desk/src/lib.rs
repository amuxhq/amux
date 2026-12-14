//! The desktop app, on macOS and Windows: one window with the list of
//! agents, a chat, and the tools beside it.

uniffi::setup_scaffolding!("amux_app_desk");

mod screen;

use std::collections::BTreeSet;

use app_core::composer::ComposerNews;
use app_core::kit::{ChatId, Cx, Depth, HostFacts, Interest, SessionWant, Told};
use app_core::new_agent::{Manner, NewAgentNews, NotMade};
use app_core::{Act, Body, Core, News, Page, Screen, Shape, Wanted};
pub use screen::{DeskFrame, DeskPart};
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
    /// The New Agent page is in the middle, in place of a chat.
    new_agent: bool,
    not_made: Option<NotMade>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum DeskIntent {
    Act(Act),
    OpenChat(ChatId),
    CloseChat,
    /// In the profile that is open.
    NewAgent,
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

    fn new(_: DeskConfig) -> Place {
        Place::default()
    }

    fn manner(config: &DeskConfig) -> Manner {
        config.manner.clone()
    }

    fn go(place: &mut Place, body: &mut Body, intent: DeskIntent, cx: &mut Cx<'_>) {
        match intent {
            DeskIntent::Act(act) => body.act(act, cx),
            DeskIntent::OpenChat(chat) => {
                body.accounts.switch(chat.profile.clone());
                place.chat = Some(chat);
                place.new_agent = false;
            }
            DeskIntent::CloseChat => place.chat = None,
            DeskIntent::NewAgent => {
                place.chat = None;
                place.new_agent = true;
                place.not_made = None;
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
            News::NewAgent(NewAgentNews::Started(chat)) => {
                place.chat = Some(chat);
                place.new_agent = false;
            }
            // What was written is shown where the person was waiting for it.
            // Anyone busy elsewhere is told, and stays where they are.
            News::NewAgent(NewAgentNews::NotMade(not_made)) => {
                let watched = place.chat.as_ref() == Some(&not_made.chat);
                if watched {
                    place.chat = None;
                    place.new_agent = true;
                }
                if !place.new_agent || !not_made.on_page {
                    place.not_made = Some(not_made);
                }
            }
            // Where each of these goes is built with the window.
            News::Composer(
                _,
                ComposerNews::Pick(_) | ComposerNews::AskName | ComposerNews::TakeKeys,
            ) => {}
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
            in_front: facts.active && !facts.locked,
            ..Interest::default()
        };
        let open = place.chat.iter();
        Wanted {
            pages: (place.new_agent.then_some(Page::NewAgent))
                .into_iter()
                .collect(),
            chats: open.map(|chat| (chat.clone(), interest.clone())).collect(),
        }
    }

    fn frame(place: &Place, body: &Body, _: &Told) -> DeskFrame {
        let current = body.accounts.current();
        let waiting = current.and_then(|id| body.profiles.get(id)?.new_agent.begins());
        DeskFrame {
            waiting,
            not_made: place.not_made.clone(),
            chat: place.chat.clone(),
        }
    }
}

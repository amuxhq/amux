//! The desktop app, on macOS and Windows: one window with the list of
//! agents, a chat, and the tools beside it.

uniffi::setup_scaffolding!("amux_app_desk");

mod screen;

use std::collections::BTreeMap;

use app_core::composer::ComposerNews;
use app_core::kit::{ChatId, Cx, Depth, HostFacts, Interest, SessionWant, Told};
use app_core::{Act, Body, Core, News, Shape};
pub use screen::{ChatPane, DeskChange, DeskScreen};

/// The desktop app's core.
pub type DeskCore = Core<Desk>;

#[derive(Debug)]
pub enum Desk {}

#[derive(Clone, Debug, Default)]
pub struct DeskConfig {}

/// Where the person is.
#[derive(Debug, Default)]
pub struct Place {
    chat: Option<ChatId>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum DeskIntent {
    Act(Act),
    OpenChat(ChatId),
    CloseChat,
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
    type Screen = DeskScreen;

    fn new(_: DeskConfig) -> Place {
        Place::default()
    }

    fn go(place: &mut Place, body: &mut Body, intent: DeskIntent, cx: &mut Cx<'_>) {
        match intent {
            DeskIntent::Act(act) => body.act(act, cx),
            DeskIntent::OpenChat(chat) => place.chat = Some(chat),
            DeskIntent::CloseChat => place.chat = None,
        }
    }

    fn said(_: &mut Place, body: &mut Body, news: News, cx: &mut Cx<'_>) {
        match news {
            News::Composer(chat, ComposerNews::Sent) => {
                if let Some(at) = body.chats.get_mut(&chat) {
                    at.feed.to_newest(&chat, cx);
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

    fn interest(place: &Place, facts: &HostFacts) -> BTreeMap<ChatId, Interest> {
        let interest = Interest {
            keep: false,
            session: SessionWant {
                depth: Depth::Wide,
                open: true,
            },
            in_front: facts.active && !facts.locked,
            attach: None,
        };
        let open = place.chat.iter();
        open.map(|chat| (chat.clone(), interest.clone())).collect()
    }

    fn screen(place: &Place, body: &Body, told: &Told) -> DeskScreen {
        DeskScreen {
            chat: place.chat.as_ref().and_then(|chat| {
                Some(screen::ChatPane {
                    id: chat.clone(),
                    rows: body.rows(chat, told)?,
                    feed: body.feed(chat, told)?,
                    ruler: body.ruler(chat, told)?,
                    gone: body.chats.get(chat)?.gone(),
                    composer: body.composer(chat, told)?,
                })
            }),
        }
    }
}

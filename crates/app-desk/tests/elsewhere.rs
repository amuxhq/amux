//! One person at an app which is not the desktop's, as far as the other apps
//! differ in what the desktop's tests cover.

use app_core::accounts::Holder;
use app_core::asks::Questions;
use app_core::card::Overview;
use app_core::kit::{Cx, HostFacts, Keyboard, Told};
use app_core::new_agent::Manner;
use app_core::{Body, ChatPane, Core, News, Offer, Shape, Wanted};
use app_desk::{Desk as DeskShape, DeskConfig, DeskFrame, DeskIntent, Place};
use app_test::TestApp;
use app_world::{Machine, World};
use ui_state::AgentKey;

/// An app that puts questions one after another, as the phones and the
/// terminal do, with the card in a pane as in the terminal or pulled in over
/// the chat as on the phones.
pub enum Small<const PANE: bool> {}

impl<const PANE: bool> Shape for Small<PANE> {
    type Config = DeskConfig;
    type Nav = Place;
    type Intent = DeskIntent;
    type Frame = DeskFrame;

    const QUESTIONS: Questions = Questions::OneByOne;
    const OVERVIEW: Overview = if PANE {
        Overview::Pane
    } else {
        Overview::PulledIn
    };
    const RESTARTS_IN_FRONT: bool = false;

    fn new(config: DeskConfig) -> Place {
        DeskShape::new(config)
    }

    fn holder(config: &DeskConfig) -> Holder {
        DeskShape::holder(config)
    }

    fn manner(config: &DeskConfig) -> Manner {
        DeskShape::manner(config)
    }

    fn go(place: &mut Place, body: &mut Body, intent: DeskIntent, cx: &mut Cx<'_>) {
        DeskShape::go(place, body, intent, cx);
    }

    fn said(place: &mut Place, body: &mut Body, news: News, cx: &mut Cx<'_>) {
        DeskShape::said(place, body, news, cx);
    }

    fn settle(place: &mut Place, body: &mut Body, cx: &mut Cx<'_>) -> bool {
        DeskShape::settle(place, body, cx)
    }

    fn wanted(place: &Place, body: &Body, facts: &HostFacts) -> Wanted {
        DeskShape::wanted(place, body, facts)
    }

    fn frame(place: &Place, body: &Body, told: &Told, keys: &Keyboard) -> DeskFrame {
        DeskShape::frame(place, body, told, keys)
    }
}

/// A person at such an app, in the chat of an agent on the same device.
pub struct Other<const PANE: bool> {
    pub w: World,
    pub studio: Machine,
    pub agent: AgentKey,
    pub app: TestApp<Core<Small<PANE>>>,
}

pub type Phone = Other<false>;

pub fn on_a_phone() -> Phone {
    elsewhere()
}

pub fn in_a_terminal() -> Other<true> {
    elsewhere()
}

fn elsewhere<const PANE: bool>() -> Other<PANE> {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let agent = studio.agent("fix-login");
    let mut app = w.attach::<Core<Small<PANE>>>(studio);
    app.press_stale(DeskIntent::OpenChat(studio.chat(&agent)));
    w.settle();
    Other {
        w,
        studio,
        agent,
        app,
    }
}

impl<const PANE: bool> Other<PANE> {
    /// Opens this agent's chat.
    pub fn open(&mut self, agent: &AgentKey) {
        self.agent = agent.clone();
        let chat = self.studio.chat(agent);
        self.app.press_stale(DeskIntent::OpenChat(chat));
        self.w.settle();
    }

    /// Presses what is on screen, and lets come what comes of it.
    pub fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    pub fn pane(&self) -> &ChatPane {
        &self.app.screen().chats[&self.studio.chat(&self.agent)]
    }
}

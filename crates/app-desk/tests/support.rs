//! One person at one device with one agent: where most tests start.

use app_core::asks::Questions;
use app_core::card::Overview;
use app_core::composer::{ComposerAct, ComposerView, QueuedView, UnderwayView};
use app_core::kit::{ChatId, Cx, Effect, FileBytes, HostFacts, Input, Kind, Offer, Told, Words};
use app_core::message::{MessageAct, Picked};
use app_core::new_agent::Manner;
use app_core::{Act, Body, ChatPane, Core, FieldId, News, Shape, Wanted, Why};
use app_desk::{Desk as DeskShape, DeskConfig, DeskCore, DeskFrame, DeskIntent, Place};
use app_test::TestApp;
use app_world::{Held, Machine, Step, Tool, ToolClass, World};
use ui_state::AgentKey;
use ui_view::{ProsePart, RowKind, Segment};

pub struct Desk {
    pub w: World,
    /// Where the agent runs.
    pub studio: Machine,
    /// Where the person is.
    pub here: Machine,
    pub agent: AgentKey,
    pub chat: ChatId,
    pub app: TestApp<DeskCore>,
}

/// A chat open with an idle agent on this device.
pub fn at_the_desk() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    Desk::start(w, studio, studio)
}

/// A chat open with an idle agent on another device.
pub fn far_away() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    Desk::start(w, studio, laptop)
}

/// The same, with a long chat this device has never opened.
pub fn far_away_after_a_long_chat() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    let agent = long_chat(studio);
    w.pair(studio, laptop);
    Desk::open_at(w, studio, laptop, agent)
}

/// A long chat on the machine the person is at, just opened.
pub fn at_a_long_chat() -> Desk {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let agent = long_chat(studio);
    Desk::open_at(w, studio, studio, agent)
}

/// An agent with more turns than an app loads at once, or a device keeps of
/// another's chat before anybody reads back in it.
fn long_chat(studio: Machine) -> AgentKey {
    let agent = studio.agent("fix-login");
    studio.say(&agent, "the first thing");
    studio.agent_says(&agent, "answer 0");
    for n in 1..=70 {
        studio.say(&agent, &format!("question {n}"));
        studio.agent_says(&agent, &format!("answer {n}"));
    }
    agent
}

/// The same, with the agent in the middle of a turn.
pub fn while_it_works() -> Desk {
    let mut desk = at_the_desk();
    desk.say("start");
    desk
}

impl Desk {
    fn start(w: World, studio: Machine, here: Machine) -> Self {
        let agent = studio.agent("fix-login");
        Self::open_at(w, studio, here, agent)
    }

    fn open_at(mut w: World, studio: Machine, here: Machine, agent: AgentKey) -> Self {
        let app = w.attach::<DeskCore>(here);
        let chat = here.chat(&agent);
        let mut desk = Desk {
            w,
            studio,
            here,
            agent,
            chat: chat.clone(),
            app,
        };
        desk.open(&chat);
        desk
    }

    /// Quits the app and starts it again, with no chat open.
    pub fn quit(mut self) -> Self {
        self.app = self.w.relaunch(self.app);
        self.w.settle();
        self
    }

    pub fn quit_and_open(self) -> Self {
        let mut desk = self.quit();
        let chat = desk.chat.clone();
        desk.open(&chat);
        desk
    }

    /// Another window on the same device, with the same chat open.
    pub fn another(&mut self) -> TestApp<DeskCore> {
        let mut other = self.w.attach::<DeskCore>(self.here);
        other.press_stale(DeskIntent::OpenChat(self.chat.clone()));
        self.w.settle();
        other
    }

    pub fn open(&mut self, chat: &ChatId) {
        self.app.press_stale(DeskIntent::OpenChat(chat.clone()));
        self.w.settle();
    }

    /// Goes back to no chat.
    pub fn leave(&mut self) {
        self.app.press_stale(DeskIntent::CloseChat);
        self.w.settle();
    }

    pub fn act(&mut self, act: ComposerAct) {
        self.app.press_stale(Act::Composer(self.chat.clone(), act));
        self.w.settle();
    }

    pub fn write(&mut self, act: MessageAct) {
        self.act(ComposerAct::Write(act));
    }

    pub fn field(&self) -> FieldId {
        FieldId::Message(self.chat.clone())
    }

    /// Types, without letting anything else happen.
    pub fn type_words(&mut self, text: &str) {
        let field = self.field();
        self.app.type_into(&field, text);
    }

    pub fn written(&self) -> String {
        self.words().text
    }

    pub fn words(&self) -> Words {
        self.app.written(&self.field())
    }

    /// Presses what is on screen, and lets come what comes of it.
    pub fn press(&mut self, offer: &Offer<Act, Why>) {
        self.app.press(offer);
        self.w.settle();
    }

    pub fn pane(&self) -> &ChatPane {
        self.app.screen().chats.get(&self.chat).expect("it is open")
    }

    pub fn composer(&self) -> &ComposerView {
        &self.pane().composer
    }

    /// Presses Send and lets nothing happen yet.
    pub fn press_send(&mut self) {
        let send = self.composer().send.clone();
        self.app.press(&send);
    }

    /// Writes a message and sends it.
    pub fn say(&mut self, text: &str) {
        self.type_words(text);
        self.press_send();
        self.w.settle();
    }

    pub fn agent_says(&mut self, text: &str) {
        self.studio.agent_says(&self.agent, text);
        self.w.settle();
    }

    pub fn agent_does(&mut self, steps: &[Step]) {
        self.studio.agent_does(&self.agent, steps);
        self.w.settle();
    }

    /// What people have said to the agent.
    pub fn heard(&self) -> Vec<String> {
        self.studio.prompts_of(&self.agent)
    }

    pub fn queued(&self) -> Vec<QueuedView> {
        (*self.composer().queue).clone()
    }

    pub fn waiting(&self) -> Vec<String> {
        let rows = self.composer().queue.iter();
        rows.map(|one| said(&one.row.text)).collect()
    }

    pub fn underway(&self) -> Vec<UnderwayView> {
        (*self.composer().underway).clone()
    }

    pub fn landing(&self) -> Vec<String> {
        self.composer()
            .underway
            .iter()
            .map(UnderwayView::words)
            .collect()
    }

    pub fn hold_reply(&mut self, kind: Kind) -> Held {
        let at = self.agent.clone();
        self.w.hold_reply(&self.app, kind, &at)
    }

    pub fn hold_request(&mut self, kind: Kind) -> Held {
        let at = self.agent.clone();
        self.w.hold_request(&self.app, kind, &at)
    }

    /// The person picks a file where the caret is, or at the end.
    pub fn pick(&mut self, name: &str, size: u64, at: Option<u32>) -> Vec<Effect> {
        let file = Picked {
            source: 1,
            name: name.to_owned(),
            mime: "text/plain".to_owned(),
            size,
        };
        self.app.effects();
        self.write(MessageAct::Attach {
            files: vec![file],
            at,
        });
        self.app.effects()
    }

    /// The platform has read the file picked.
    pub fn file_is(&mut self, read: Result<&[u8], &str>) {
        self.app.step(Input::FileRead {
            source: 1,
            read: read
                .map(|bytes| FileBytes::of(bytes.to_vec()))
                .map_err(str::to_owned),
        });
        self.w.settle();
    }

    /// What the chat reads, one line a row, whoever said it.
    pub fn read(&self) -> Vec<String> {
        let rows = self.pane().rows.iter();
        rows.filter_map(|row| match &row.kind {
            RowKind::Prompt { text, .. } => Some(format!("> {}", source(text))),
            RowKind::Prose { text, .. } => Some(source(text)),
            _ => None,
        })
        .collect()
    }
}

/// The agent says this, as one message among others.
pub fn text(words: &str) -> Step {
    Step::Text {
        chunks: vec![words.to_owned()],
    }
}

/// The agent runs something, with nobody asked.
pub fn tool() -> Step {
    Step::Tool(Tool {
        name: None,
        class: ToolClass::Consequential,
        input: None,
        outcome: Default::default(),
        wait_for: None,
    })
}

/// A waiting message's words.
fn said(text: &[Segment]) -> String {
    let words = text.iter().filter_map(|part| match part {
        Segment::Text(words) => Some(words.as_str()),
        Segment::Attachment(_) => None,
    });
    words.collect()
}

fn source(text: &[ProsePart]) -> String {
    text.iter().filter_map(ProsePart::source).collect()
}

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

    fn frame(place: &Place, body: &Body, told: &Told) -> DeskFrame {
        DeskShape::frame(place, body, told)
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
    pub fn press(&mut self, offer: &Offer<Act, Why>) {
        self.app.press(offer);
        self.w.settle();
    }

    pub fn pane(&self) -> &ChatPane {
        &self.app.screen().chats[&self.studio.chat(&self.agent)]
    }
}

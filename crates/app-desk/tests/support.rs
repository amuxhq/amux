//! One person at one device with one agent: where most tests start.

use app_core::accounts::AccountsAct;
use app_core::composer::{ComposerAct, ComposerView, QueuedView, UnderwayView};
use app_core::fleet::{AgentListView, AgentQuestion, AgentRow, AgentView, AgentsView, FleetAct};
use app_core::kit::{ChatId, Effect, FileBytes, Input, Kind, Output, Request, Response, Words};
use app_core::message::{MessageAct, Picked};
use app_core::{Act, ChatPane, FieldId, Offer, Page};
use app_desk::{DeskConfig, DeskCore, DeskFrame, DeskIntent, DeskOffer, Rail};
use app_test::TestApp;
use app_world::{Ask, Held, Machine, Step, Tool, ToolClass, World};
use ui_state::AgentKey;
use ui_view::{AttachmentView, ProsePart, RowKind, Segment};
use wire::ByteKey;
use wire::inventory_event::Of;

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
    let answer = [
        text("having a look"),
        tool(),
        text("answer 0"),
        Step::TurnEnd,
    ];
    studio.agent_does(&agent, &answer);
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
    /// The same, in a world made for the test.
    pub fn start(w: World, studio: Machine, here: Machine) -> Self {
        let agent = studio.agent("fix-login");
        Self::open_at(w, studio, here, agent)
    }

    /// The same, with an agent the test started itself.
    pub fn open_at(mut w: World, studio: Machine, here: Machine, agent: AgentKey) -> Self {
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

    /// Goes to the New Agent page, away from every chat.
    pub fn leave(&mut self) {
        self.app.press_stale(DeskIntent::OpenPage(Page::NewAgent));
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
    pub fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    pub fn pane(&self) -> &ChatPane {
        self.app.screen().chats.get(&self.chat).expect("it is open")
    }

    pub fn composer(&self) -> &ComposerView {
        &self.pane().composer
    }

    /// The names of the files among the words.
    pub fn files(&self) -> Vec<String> {
        let chips = self.composer().chips.iter();
        let names = chips.filter_map(|chip| match &chip.view {
            AttachmentView::File(blob) | AttachmentView::Image(blob) => Some(blob.name.clone()),
            _ => None,
        });
        names.collect()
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
        self.pick_as(name, "text/plain", size, at)
    }

    /// The same, of a type the platform says it is.
    pub fn pick_as(&mut self, name: &str, mime: &str, size: u64, at: Option<u32>) -> Vec<Effect> {
        let file = Picked {
            source: 1,
            name: name.to_owned(),
            mime: mime.to_owned(),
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

/// Somebody with the list of agents in front of them.
pub struct Home {
    pub w: World,
    /// Where the agents run.
    pub studio: Machine,
    /// Where the person is.
    pub here: Machine,
    pub app: TestApp<DeskCore>,
}

/// At the device the agents run on.
pub fn at_home() -> Home {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    Home::start(w, studio, studio)
}

/// At another device.
pub fn home_from_afar() -> Home {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let laptop = w.machine("laptop");
    w.pair(studio, laptop);
    Home::start(w, studio, laptop)
}

impl Home {
    pub fn start(mut w: World, studio: Machine, here: Machine) -> Self {
        let app = look_at_the_list(&mut w, here);
        Home {
            w,
            studio,
            here,
            app,
        }
    }

    /// An app on another of the person's devices, or a second one here.
    pub fn another(&mut self, at: Machine) -> TestApp<DeskCore> {
        look_at_the_list(&mut self.w, at)
    }

    /// Starts an agent a second after the last thing that happened.
    pub fn agent(&mut self, name: &str) -> AgentKey {
        self.w.advance(1000);
        let agent = self.studio.agent(name);
        self.w.settle();
        agent
    }

    /// The agent is given something to do and is at it.
    pub fn works(&mut self, agent: &AgentKey) {
        self.w.advance(1000);
        self.studio.say(agent, "go on");
        self.w.settle();
    }

    /// The agent is given something to do and asks before it goes on.
    pub fn asks(&mut self, agent: &AgentKey) {
        self.works(agent);
        self.does(agent, &[asks_first()]);
    }

    /// The agent is given something to do and does it.
    pub fn finishes(&mut self, agent: &AgentKey, saying: &str) {
        self.works(agent);
        self.studio.agent_says(agent, saying);
        self.w.settle();
    }

    pub fn does(&mut self, agent: &AgentKey, steps: &[Step]) {
        self.studio.agent_does(agent, steps);
        self.w.settle();
    }

    pub fn act(&mut self, act: FleetAct) {
        let profile = ByteKey(self.here.profile());
        self.app.press_stale(Act::Fleet(profile, act));
        self.w.settle();
    }

    pub fn press(&mut self, offer: &Offer) {
        self.app.press(offer);
        self.w.settle();
    }

    pub fn open(&mut self, agent: &AgentKey) {
        let open = row(&self.app, agent).menu.open.clone();
        self.press(&open);
    }

    /// Does something about the window, offered or not.
    pub fn go(&mut self, intent: DeskIntent) {
        self.app.press_stale(intent);
        self.w.settle();
    }

    pub fn press_desk(&mut self, offer: &DeskOffer) {
        self.app.press(offer);
        self.w.settle();
    }

    pub fn frame(&self) -> &DeskFrame {
        &self.app.screen().frame
    }

    /// The agent whose chat is in the middle of the window, as the person
    /// sees it: none on the New Agent page or anywhere else.
    pub fn centre(&self) -> Option<AgentKey> {
        let frame = self.frame();
        let shown = frame.windows.main && frame.rail == Rail::Agents;
        frame.chat.clone().filter(|_| shown).map(|chat| chat.agent)
    }

    pub fn on_new_agent_page(&self) -> bool {
        self.app.screen().pages.new_agent.is_some()
    }

    pub fn search(&mut self, words: &str) {
        let field = FieldId::AgentSearch(ByteKey(self.here.profile()));
        self.app.write_over(&field, words);
        self.w.settle();
    }

    pub fn names(&self) -> Vec<String> {
        names(&self.app)
    }

    pub fn row(&self, agent: &AgentKey) -> &AgentRow {
        row(&self.app, agent)
    }

    pub fn list(&self) -> &AgentListView {
        list(&self.app)
    }

    pub fn around(&self) -> &AgentsView {
        around(&self.app)
    }

    pub fn question(&self) -> &AgentQuestion {
        let question = self.around().question.as_ref();
        question.expect("something is asked")
    }

    /// The agent as its chat, which is open, shows it.
    pub fn in_chat(&self, agent: &AgentKey) -> &AgentView {
        let chats = &self.app.screen().chats;
        let chat = chats.get(&self.here.chat(agent));
        &chat.expect("its chat is open").agent
    }
}

fn look_at_the_list(w: &mut World, at: Machine) -> TestApp<DeskCore> {
    let mut app = w.attach::<DeskCore>(at);
    let profile = AccountsAct::Switch(ByteKey(at.profile()));
    app.press_stale(Act::Accounts(profile));
    app.press_stale(DeskIntent::OpenPage(Page::Fleet));
    w.settle();
    app
}

pub fn list(app: &TestApp<DeskCore>) -> &AgentListView {
    let list = app.screen().pages.fleet.as_ref();
    list.expect("the list is on screen")
}

pub fn around(app: &TestApp<DeskCore>) -> &AgentsView {
    let around = app.screen().pages.agents.as_ref();
    around.expect("there is a profile")
}

/// The agents listed, in order.
pub fn names(app: &TestApp<DeskCore>) -> Vec<String> {
    let rows = app.screen().agents.iter();
    rows.map(|row| row.row.card.name.clone()).collect()
}

pub fn row<'a>(app: &'a TestApp<DeskCore>, agent: &AgentKey) -> &'a AgentRow {
    let mut rows = app.screen().agents.iter();
    rows.find(|row| row.row.card.agent == *agent)
        .expect("the agent is listed")
}

/// The agent asks before it runs something.
pub fn asks_first() -> Step {
    Step::Ask(Ask::Permission(Tool {
        name: None,
        class: ToolClass::Consequential,
        input: None,
        outcome: Default::default(),
        wait_for: None,
    }))
}

/// The agent's provider runs a subagent of its own.
pub fn provider_subagent() -> Step {
    Step::Tool(Tool {
        name: Some("Agent".to_owned()),
        class: ToolClass::Consequential,
        input: None,
        outcome: Default::default(),
        wait_for: None,
    })
}

/// The list in front of somebody whose daemon says this of an agent, which
/// no world can have one be.
pub fn told_of(agent: wire::Agent) -> TestApp<DeskCore> {
    let mut app = TestApp::<DeskCore>::bare(DeskConfig::default());
    let profile = AccountsAct::Switch(ByteKey(vec![1]));
    app.press_stale(Act::Accounts(profile));
    app.press_stale(DeskIntent::OpenPage(Page::Fleet));
    for of in [Of::Agent(agent), Of::CaughtUp(wire::CaughtUp::default())] {
        tell(&mut app, of);
    }
    app
}

/// Its daemon says more of what the list is made from.
pub fn tell(app: &mut TestApp<DeskCore>, of: Of) {
    let follows = |asked: &Output| match asked {
        Output::Open {
            call,
            request: Request::Inventory(_),
            ..
        } => Some(*call),
        _ => None,
    };
    let call = app.asked().iter().find_map(follows);
    let call = call.expect("the app follows the list");
    let event = Some(wire::InventoryEvent { of: Some(of) });
    let told = wire::SubscribeInventoryResponse { event };
    let event = Response::Inventory(Box::new(told));
    app.step(Input::Event { call, event });
}

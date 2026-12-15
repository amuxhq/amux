//! A person with a phone, and a computer their agents run on.

use app_core::accounts::AccountsAct;
use app_core::fleet::FleetAct;
use app_core::kit::{ChatId, HostNews};
use app_core::{Act, FieldId};
use app_phone::{
    PhoneConfig, PhoneCore, PhoneFrame, PhoneIntent, PhoneOffer, PhonePage, SheetKind,
};
use app_test::TestApp;
use app_world::{Ask, Machine, Step, Tool, ToolClass, World};
use ui_state::AgentKey;
use wire::ByteKey;

/// Runs a test on the iPhone, then on Android.
pub fn on_each_phone(test: impl Fn(Pocket)) {
    for config in [PhoneConfig::iphone(), PhoneConfig::android()] {
        test(in_pocket(config));
    }
}

pub struct Pocket {
    pub w: World,
    /// Where the agents run.
    pub studio: Machine,
    pub phone: Machine,
    pub app: TestApp<PhoneCore>,
    pub config: PhoneConfig,
}

/// The list of agents on a phone paired with a computer.
pub fn in_pocket(config: PhoneConfig) -> Pocket {
    let mut w = World::new(1);
    let studio = w.machine("studio");
    let phone = w.phone("phone");
    w.pair(phone, studio);
    let app = w.attach_with::<PhoneCore>(phone, config.clone());
    let mut pocket = Pocket {
        w,
        studio,
        phone,
        app,
        config,
    };
    pocket.go(Act::Accounts(AccountsAct::Switch(pocket.profile())));
    pocket
}

impl Pocket {
    pub fn profile(&self) -> ByteKey {
        ByteKey(self.phone.profile())
    }

    pub fn is_iphone(&self) -> bool {
        self.config == PhoneConfig::iphone()
    }

    /// An agent on the computer, a second after the last thing that
    /// happened.
    pub fn agent(&mut self, name: &str) -> AgentKey {
        self.w.advance(1000);
        let agent = self.studio.agent(name);
        self.w.settle();
        agent
    }

    pub fn chat(&self, agent: &AgentKey) -> ChatId {
        self.phone.chat(agent)
    }

    pub fn go(&mut self, intent: impl Into<PhoneIntent>) {
        self.app.press_stale(intent);
        self.w.settle();
    }

    pub fn press(&mut self, offer: &PhoneOffer) {
        self.app.press(offer);
        self.w.settle();
    }

    pub fn frame(&self) -> &PhoneFrame {
        &self.app.screen().frame
    }

    /// Taps its row in the list.
    pub fn open(&mut self, agent: &AgentKey) {
        let mut rows = self.app.screen().agents.iter();
        let row = rows.find(|row| row.row.card.agent == *agent);
        let open = row.expect("the agent is listed").menu.open.clone();
        self.app.press(&open);
        self.w.settle();
    }

    /// Opens something of the chat on top over it, as its overview does.
    pub fn open_over(&mut self, page: PhonePage) {
        self.go(PhoneIntent::Open(page));
    }

    /// The pages of the tab on show, the last on top.
    pub fn stack(&self) -> Vec<PhonePage> {
        let pages = self.frame().stack.iter();
        pages.map(|at| at.page.clone()).collect()
    }

    pub fn ids(&self) -> Vec<u64> {
        self.frame().stack.iter().map(|at| at.id).collect()
    }

    pub fn sheet(&self) -> Option<SheetKind> {
        self.frame().sheet.as_ref().map(|sheet| sheet.kind.clone())
    }

    /// Goes back, however the phone does it.
    pub fn back(&mut self) {
        let back = self.frame().back.clone();
        self.press(&back);
    }

    /// Taps a notification about the agent, or about a terminal of its.
    pub fn tap_notice(&mut self, chat: &ChatId, terminal: Option<u64>) {
        self.go(notice(chat, terminal));
    }

    /// The chat before the person's eyes, which nothing is notified of.
    pub fn reading(&self) -> Option<ChatId> {
        let agents = self.app.screen().pages.agents.as_ref();
        agents.and_then(|agents| agents.notices.reading.clone())
    }

    pub fn host(&mut self, news: HostNews) {
        self.app.host(news);
        self.w.settle();
    }

    /// Opens New Agent, however the phone shows it.
    pub fn new_agent(&mut self) {
        let open = self.frame().offers.new_agent.clone();
        self.press(&open);
    }

    /// Whether New Agent is on screen, as the phone shows it.
    pub fn on_new_agent(&self) -> bool {
        let shown = match self.is_iphone() {
            true => self.sheet() == Some(SheetKind::NewAgent),
            false => self.stack().last() == Some(&PhonePage::NewAgent),
        };
        assert_eq!(shown, self.app.screen().pages.new_agent.is_some());
        shown
    }

    pub fn write_new_agent(&mut self, text: &str) {
        let field = FieldId::NewAgent(self.profile());
        self.app.type_into(&field, text);
        self.w.settle();
    }

    pub fn new_agent_written(&self) -> String {
        self.app.written(&FieldId::NewAgent(self.profile())).text
    }

    pub fn start(&mut self) {
        let page = self.app.screen().pages.new_agent.as_ref();
        let start = page.expect("New Agent is on screen").start.clone();
        self.app.press(&start);
        self.w.settle();
    }

    /// Quits and starts the app again, as the system does to one put away.
    pub fn killed(mut self) -> Self {
        self.app = self.w.relaunch_with(self.app, self.config.clone());
        // The account on screen is kept with the phone's daemon.
        self.go(Act::Accounts(AccountsAct::Switch(self.profile())));
        self
    }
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

/// What the phone says as a notification about the agent, or about a
/// terminal of its, is tapped.
pub fn notice(chat: &ChatId, terminal: Option<u64>) -> Act {
    let notice = FleetAct::Notice {
        agent: chat.agent.clone(),
        terminal: terminal.map(|id| id.to_string()),
    };
    Act::Fleet(ByteKey(chat.profile.clone()), notice)
}

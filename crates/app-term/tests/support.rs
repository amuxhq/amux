//! One person at a terminal on one device, with its agents.

use app_core::fleet::{AgentListView, AgentQuestion, AgentRow, FleetAct};
use app_core::kit::{ChatId, Effect, HostNews, Words};
use app_core::{Act, ChatPane, FieldId, Page};
use app_term::{
    At, ChatAt, Code, Go, Key, Keys, Leader, TermConfig, TermCore, TermFrame, TermIntent,
};
use app_test::TestApp;
use app_world::{Machine, World};
use ui_state::AgentKey;

pub struct Term {
    pub w: World,
    /// Where the person is, and the agents run.
    pub here: Machine,
    pub app: TestApp<TermCore>,
}

/// amux just started on a device with no agent.
pub fn at_home() -> Term {
    let mut w = World::new(1);
    let here = w.machine("studio");
    Term::start(w, here)
}

/// A chat open with an idle agent.
pub fn in_a_chat() -> (Term, AgentKey) {
    let mut term = at_home();
    let agent = term.agent("fix-login");
    term.open(&agent);
    (term, agent)
}

impl Term {
    pub fn start(mut w: World, here: Machine) -> Self {
        let app = w.attach::<TermCore>(here);
        let mut term = Self { w, here, app };
        term.w.settle();
        term
    }

    pub fn with(mut w: World, here: Machine, config: TermConfig) -> Self {
        let app = w.attach_with::<TermCore>(here, config);
        let mut term = Self { w, here, app };
        term.w.settle();
        term
    }

    /// Quits amux and runs it again.
    pub fn again(mut self) -> Self {
        self.app = self.w.relaunch(self.app);
        self.w.settle();
        self
    }

    pub fn agent(&mut self, name: &str) -> AgentKey {
        let agent = self.here.agent(name);
        self.w.settle();
        agent
    }

    pub fn chat_of(&self, agent: &AgentKey) -> ChatId {
        self.here.chat(agent)
    }

    // --- what the person does ------------------------------------------------

    pub fn key(&mut self, key: Key) {
        self.app.press_stale(TermIntent::Key(key));
        self.w.settle();
    }

    pub fn press(&mut self, c: char) {
        self.key(Key::char(c));
    }

    pub fn code(&mut self, code: Code) {
        self.key(Key::plain(code));
    }

    pub fn ctrl(&mut self, c: char) {
        self.key(Key::ctrl(c));
    }

    /// The leader, then a key.
    pub fn chord(&mut self, c: char) {
        self.ctrl('a');
        self.press(c);
    }

    pub fn go(&mut self, go: Go) {
        self.app.press_stale(TermIntent::Go(go));
        self.w.settle();
    }

    pub fn act(&mut self, act: Act) {
        self.app.press_stale(TermIntent::Act(act));
        self.w.settle();
    }

    pub fn fleet(&mut self, act: FleetAct) {
        self.act(Act::Fleet(self.here.profile().into(), act));
    }

    pub fn offer<I: Clone + Into<TermIntent>>(
        &mut self,
        offer: &app_core::kit::Offer<I, app_core::Why>,
    ) {
        self.app.press(offer);
        self.w.settle();
    }

    /// Highlights an agent and presses Enter on it, as a person on the list
    /// does.
    pub fn open(&mut self, agent: &AgentKey) {
        if self.here.row_of(agent).filing() == wire::Filing::Closed {
            self.unfold_settled();
        }
        self.fleet(FleetAct::Highlight(Some(agent.clone())));
        self.code(Code::Enter);
        assert_eq!(self.chat(), Some(self.chat_of(agent)), "its chat opened");
    }

    pub fn unfold_settled(&mut self) {
        let section = app_core::SectionKind::Closed;
        self.fleet(FleetAct::Fold {
            section,
            folded: false,
        });
    }

    pub fn settled(&self, agent: &AgentKey) -> bool {
        self.here.row_of(agent).filing() == wire::Filing::Closed
    }

    /// Types into the field that has the keys, as the terminal's own editor
    /// does: the core sees only what the field holds after each letter.
    pub fn type_words(&mut self, text: &str) {
        let field = self.typing().expect("a field has the keys");
        self.app.type_into(&field, text);
        self.w.settle();
    }

    /// What Ctrl+C does in the terminal: a field with words is cleared by
    /// its editor; anything else is the core's.
    pub fn ctrl_c(&mut self) {
        let field = self.frame().field.clone();
        match field {
            Some(field) if !self.app.written(&field).is_empty() => {
                self.app.edit_field(&field, Words::default());
                self.w.settle();
            }
            _ => self.ctrl('c'),
        }
    }

    pub fn written(&self, field: &FieldId) -> String {
        self.app.written(field).text
    }

    pub fn focus(&mut self, on: bool) {
        self.app.host(HostNews::Active(on));
        self.w.settle();
    }

    pub fn effects(&mut self) -> Vec<Effect> {
        self.app.effects()
    }

    // --- what the person sees ------------------------------------------------

    pub fn frame(&self) -> &TermFrame {
        &self.app.screen().frame
    }

    pub fn keys(&self) -> &Keys {
        &self.frame().keys
    }

    /// The field typing goes into now.
    pub fn typing(&self) -> Option<FieldId> {
        match self.keys() {
            Keys::Field(field) => Some(field.clone()),
            _ => None,
        }
    }

    pub fn chat(&self) -> Option<ChatId> {
        match &self.frame().at {
            At::Chat(at) => Some(at.chat.clone()),
            _ => None,
        }
    }

    pub fn chat_at(&self) -> &ChatAt {
        match &self.frame().at {
            At::Chat(at) => at,
            other => panic!("not in a chat but {other:?}"),
        }
    }

    pub fn pane(&self) -> &ChatPane {
        let chat = self.chat().expect("in a chat");
        self.app
            .screen()
            .chats
            .get(&chat)
            .expect("its pane is on screen")
    }

    pub fn at_home(&self) -> bool {
        self.frame().at == At::Home
    }

    pub fn on_page(&self) -> Option<Page> {
        match self.frame().at {
            At::Page(page) => Some(page),
            _ => None,
        }
    }

    pub fn leader(&self) -> Leader {
        self.frame().leader
    }

    pub fn list(&self) -> &AgentListView {
        let list = self.app.screen().pages.fleet.as_ref();
        list.expect("the list is on screen")
    }

    pub fn rows(&self) -> Vec<&AgentRow> {
        self.app.screen().agents.iter().map(|row| &**row).collect()
    }

    pub fn names(&self) -> Vec<String> {
        self.rows()
            .iter()
            .map(|row| row.row.card.name.clone())
            .collect()
    }

    pub fn highlighted(&self) -> Option<AgentKey> {
        self.list().highlighted.clone()
    }

    pub fn question(&self) -> Option<&AgentQuestion> {
        let agents = self.app.screen().pages.agents.as_ref()?;
        agents.question.as_ref()
    }

    pub fn message(&self) -> FieldId {
        FieldId::Message(self.chat().expect("in a chat"))
    }

    pub fn ended(&self) -> bool {
        self.frame().ended
    }
}

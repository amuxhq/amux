//! Where every screen is made: one person at one device with one agent, and
//! whoever looks at the screens.

use std::sync::Arc;

use app_core::composer::ComposerAct;
use app_core::kit::{ChatId, FileBytes, Input};
use app_core::message::{MessageAct, Picked};
use app_core::{Act, FieldId};
use app_desk::{DeskCore, DeskIntent};
use app_test::TestApp;
use app_world::{Machine, Step, World};
use ui_state::AgentKey;

/// Makes some of the screens, one going on from another, and nobody else's.
pub type Scene = fn(&Screens);

type See = dyn Fn(&str, &mut World, &mut TestApp<DeskCore>) + Send + Sync;

/// Somebody who looks at each screen as it is made, while the app is still
/// there.
#[derive(Clone)]
pub struct Screens(Arc<See>);

impl Screens {
    pub fn to(
        see: impl Fn(&str, &mut World, &mut TestApp<DeskCore>) + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(see))
    }

    /// Shows what `app` shows, under `name`.
    pub fn show(&self, name: &str, w: &mut World, app: &mut TestApp<DeskCore>) {
        (self.0)(name, w, app);
    }
}

/// One person at one device with one agent.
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

impl Desk {
    /// With its agent on this device and no chat open.
    pub fn begin(name: &str) -> Self {
        let mut w = World::new(1);
        let studio = w.machine("Studio");
        Self::at(w, studio, studio, name)
    }

    /// In a world made for the screen, with its agent on `studio` and the
    /// app on `here`.
    pub fn at(w: World, studio: Machine, here: Machine, name: &str) -> Self {
        let agent = studio.agent(name);
        Self::with(w, studio, here, agent)
    }

    /// The same, with an agent made for the screen.
    pub fn with(mut w: World, studio: Machine, here: Machine, agent: AgentKey) -> Self {
        let app = w.attach::<DeskCore>(here);
        let chat = here.chat(&agent);
        w.settle();
        Self {
            w,
            studio,
            here,
            agent,
            chat,
            app,
        }
    }

    pub fn open(name: &str) -> Self {
        let mut desk = Self::begin(name);
        desk.go(DeskIntent::OpenChat(desk.chat.clone()));
        desk
    }

    pub fn open_from_afar(name: &str) -> Self {
        let mut w = World::new(1);
        let studio = w.machine("Studio");
        let laptop = w.machine("Laptop");
        w.pair(studio, laptop);
        let mut desk = Self::at(w, studio, laptop, name);
        desk.go(DeskIntent::OpenChat(desk.chat.clone()));
        desk
    }

    /// Does something on screen whether or not it is offered, and lets come
    /// what comes of it.
    pub fn go(&mut self, intent: impl Into<DeskIntent>) {
        self.app.press_stale(intent.into());
        self.w.settle();
    }

    pub fn act(&mut self, act: ComposerAct) {
        self.go(Act::Composer(self.chat.clone(), act));
    }

    pub fn type_words(&mut self, text: &str) {
        self.app
            .type_into(&FieldId::Message(self.chat.clone()), text);
    }

    pub fn say(&mut self, text: &str) {
        self.type_words(text);
        self.act(ComposerAct::Send);
    }

    /// The agent does these steps, and everything comes of them.
    pub fn agent_does(&mut self, steps: &[Step]) {
        self.studio.agent_does(&self.agent, steps);
        self.w.settle();
    }

    pub fn pick(&mut self, source: u64, name: &str, mime: &str) {
        self.pick_of(source, name, mime, 48_230);
    }

    pub fn pick_of(&mut self, source: u64, name: &str, mime: &str, size: u64) {
        let file = Picked {
            source,
            name: name.to_owned(),
            mime: mime.to_owned(),
            size,
        };
        let files = vec![file];
        self.act(ComposerAct::Write(MessageAct::Attach {
            files,
            at: None,
            over: 0,
        }));
    }

    pub fn file_is(&mut self, source: u64, bytes: &[u8]) {
        let read = Ok(FileBytes::of(bytes.to_vec()));
        self.app.step(Input::FileRead { source, read });
        self.w.settle();
    }

    pub fn show(&mut self, screens: &Screens, name: &str) {
        screens.show(name, &mut self.w, &mut self.app);
    }
}

/// One white pixel.
pub const PICTURE: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 0, 0, 0, 0, 0x3a, 0x7e, 0x9b, 0x55, 0, 0, 0, 0x0a, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x9c, 0x63, 0xf8, 0x0f, 0, 1, 1, 1, 0, 0xb1, 0x38, 0xf6, 0x14, 0, 0, 0, 0, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

//! Runs an app's core in a test, as the person using it and the platform
//! under it would.
//!
//! [`TestApp`] holds a core, a clock only the test moves, and a copy of the
//! screen kept level by what the core hands over, as a native app keeps
//! one: what a test reads is what a person would see. After every step the
//! copy is compared with a screen built from nothing, and the app's own
//! always-true rules are checked.
//!
//! On its own a test app has no daemon: what the core asks for is parked
//! where the test can see it. `app-world` carries it to a real one.

use std::collections::BTreeMap;
use std::fmt::Debug;

use app_core::kit::{
    App, Control, Effect, Given, Handed, HostNews, Input, Ms, Offer, Output, Seed, Words,
    without_memos,
};
use app_core::{Act, FieldId, HasFields};

/// Where a test's clock starts.
pub const START: Ms = 1_700_000_000_000;

pub struct TestApp<A: App> {
    core: A,
    now: Ms,
    copy: Option<A::Screen>,
    /// The native text fields on screen, each holding what was last given
    /// to it or typed.
    fields: BTreeMap<FieldId, Given>,
    /// What the core asked for and nobody has carried yet.
    asked: Vec<Output>,
    effects: Vec<Effect>,
    wake: Option<Ms>,
    story: Vec<String>,
}

impl<A: App> TestApp<A>
where
    A::Screen: Handed + HasFields + Debug,
    A::Intent: Debug + Clone + From<Act>,
{
    /// An app with no daemon to talk to.
    pub fn bare(config: A::Config) -> Self {
        Self::seeded([7; 32], config)
    }

    pub fn seeded(seed: Seed, config: A::Config) -> Self {
        let mut app = Self {
            core: A::new(seed, config),
            now: START,
            copy: None,
            fields: BTreeMap::new(),
            asked: Vec::new(),
            effects: Vec::new(),
            wake: None,
            story: Vec::new(),
        };
        app.step(Input::Start);
        app
    }

    pub fn now(&self) -> Ms {
        self.now
    }

    /// Steps the core, brings the copy of the screen level, and checks what
    /// always holds.
    pub fn step(&mut self, input: Input<A::Intent>) -> &mut Self {
        self.story
            .push(format!("{:>8} ms  {input:?}", self.now - START));
        let mut out = Vec::new();
        self.core.step(self.now, input, &mut out);
        for output in out {
            self.story.push(format!("{:>14}  {output:?}", "->"));
            match output {
                Output::Wake(at) => self.wake = at,
                Output::Effect(effect) => self.effects.push(effect),
                asked => self.asked.push(asked),
            }
        }
        let handed = self.core.screen();
        let changes = handed.since(self.copy.as_ref());
        self.copy = A::Screen::apply(self.copy.take(), changes);
        let fresh = without_memos(|| self.core.screen());
        assert!(
            self.copy.as_ref() == Some(&fresh),
            "what a native app would show is not what the core shows\nshown: {:#?}\ncore: {fresh:#?}",
            self.copy
        );
        if let Err(broken) = self.core.check() {
            panic!("{}", broken.0);
        }
        self.fields_follow();
        self
    }

    /// As native fields do: one that comes on screen takes the words, and
    /// one whose count moved replaces its own.
    fn fields_follow(&mut self) {
        let on_screen: BTreeMap<_, _> = self.screen().fields().into_iter().collect();
        self.fields.retain(|id, _| on_screen.contains_key(id));
        for (id, given) in on_screen {
            let field = self.fields.entry(id.clone()).or_insert_with(|| given.clone());
            if field.rev != given.rev {
                *field = given.clone();
            }
            assert_eq!(
                *field.words, *given.words,
                "the field {id:?} shows something else than the core holds"
            );
        }
    }

    /// The person types at the end of a field, as a native field would say
    /// it: one letter at a time.
    pub fn type_into(&mut self, id: &FieldId, text: &str) -> &mut Self {
        for letter in text.chars() {
            let field = self.fields.get(id).expect("the field is on screen");
            let mut words = (*field.words).clone();
            words.text.push(letter);
            self.edit_field(id, words);
        }
        self
    }

    /// The person replaces everything in a field.
    pub fn write_over(&mut self, id: &FieldId, text: &str) -> &mut Self {
        self.edit_field(id, Words::plain(text))
    }

    pub fn edit_field(&mut self, id: &FieldId, words: Words) -> &mut Self {
        let field = self.fields.get_mut(id).expect("the field is on screen");
        field.words = app_core::kit::Shared::new(words.clone());
        let typed = id.typed(words, field.rev);
        self.step(Input::Intent(typed.into()))
    }

    /// The person does something the screen offers.
    pub fn press<I, W>(&mut self, offer: &Offer<I, W>) -> &mut Self
    where
        I: Clone + Into<A::Intent>,
        W: Debug,
    {
        match offer {
            Offer::Ready(act) => self.step(Input::Intent(act.clone().into())),
            Offer::Hidden => panic!("it is not on screen"),
            Offer::Disabled(why) => panic!("it is disabled: {why:?}"),
        }
    }

    pub fn press_control<I, W>(&mut self, control: &Control<I, W>) -> &mut Self
    where
        I: Clone + Into<A::Intent>,
        W: Debug,
    {
        self.press(&control.offer)
    }

    /// Does something the screen may no longer offer, on purpose: a press
    /// that was on its way as the screen changed.
    pub fn press_stale(&mut self, act: impl Into<A::Intent>) -> &mut Self {
        self.step(Input::Intent(act.into()))
    }

    pub fn host(&mut self, news: HostNews) -> &mut Self {
        self.step(Input::Host(news))
    }

    /// When the app next wants to run by the clock.
    pub fn wakes_at(&self) -> Option<Ms> {
        self.wake
    }

    /// Runs the app if its time has come.
    pub fn due(&mut self) -> bool {
        let due = self.wake.is_some_and(|at| at <= self.now);
        if due {
            self.wake = None;
            self.step(Input::Due);
        }
        due
    }

    /// Moves the clock without running anything.
    pub fn set_now(&mut self, now: Ms) {
        self.now = self.now.max(now);
    }

    /// Passes time, stopping at each moment the app asked for.
    pub fn advance(&mut self, ms: Ms) -> &mut Self {
        let until = self.now + ms;
        while let Some(at) = self.wake.filter(|at| *at <= until) {
            self.set_now(at);
            self.due();
        }
        self.now = until;
        self
    }

    /// Throws the native copy of the screen away and builds it again, as a
    /// window closed and opened does. Nothing is done twice for it.
    pub fn remount(&mut self) -> &mut Self {
        self.copy = A::Screen::apply(None, self.core.screen().since(None));
        self.fields.clear();
        self.fields_follow();
        self
    }

    /// What a native app shows now.
    pub fn screen(&self) -> &A::Screen {
        self.copy.as_ref().expect("a started app has a screen")
    }

    /// What the app asked of the platform since this was last read.
    pub fn effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// The calls nobody has carried yet, oldest first.
    pub fn asked(&self) -> &[Output] {
        &self.asked
    }

    /// Takes them, to carry.
    pub fn take_asked(&mut self) -> Vec<Output> {
        std::mem::take(&mut self.asked)
    }
}

/// A failing test says what happened, step by step.
impl<A: App> Drop for TestApp<A> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            const SHOWN: usize = 60;
            let from = self.story.len().saturating_sub(SHOWN);
            eprintln!("what happened (the last {SHOWN} lines):");
            for line in &self.story[from..] {
                let line: String = line.chars().take(240).collect();
                eprintln!("{line}");
            }
        }
    }
}

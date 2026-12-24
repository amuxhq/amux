//! Runs an app's core in a test, as the person using it and the platform
//! under it would.
//!
//! [`TestApp`] holds a core, a clock only the test moves, and the screen as
//! the app last took it: what a test reads is what a person would see. After
//! every step it is compared with a screen built from nothing, the copy that
//! native code has of it is checked to be level, and so are the app's own
//! always-true rules. A step that changed nothing on screen is
//! compared later, when the screen is next read or a step changes it: an
//! app that wakes every second, or hears its devices as often, would
//! otherwise build each screen twice that often. A part gone stale for a
//! few quiet steps and right again by then goes unseen.
//!
//! On its own a test app has no daemon: what the core asks for is parked
//! where the test can see it. `app-world` carries it to a real one.

mod kept;
mod story;

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::rc::Rc;

use app_core::kit::{
    App, Control, Edit, Effect, Given, Handed, HostNews, Input, KeysTarget, Ms, Offer, Output,
    ProfileId, Seed, Shared, Tally, UsageEvent, Words, without_memos,
};
use app_core::{Act, FieldId};
use kept::Kept;
pub use story::{Story, Who};

/// Where a test's clock starts.
pub const START: Ms = 1_700_000_000_000;

/// What an app keeps on its device, by name.
pub type Disk = BTreeMap<String, Vec<u8>>;

/// An app, held by the test that uses it and, in a world, by the world that
/// answers it.
pub struct TestApp<A: App> {
    inside: Rc<RefCell<Inside<A>>>,
    /// The screens and calls read since this was last used, so what a test
    /// reads stays as it was read while a world steps the app.
    screens: Kept<A::Screen>,
    calls: Kept<Vec<Output>>,
}

struct Inside<A: App> {
    /// What the story calls it, when it is one of several.
    name: String,
    /// Whether a world carries its calls and moves its clock.
    carried: bool,
    core: A,
    now: Ms,
    screen: Option<Rc<A::Screen>>,
    /// The one before it.
    was: Option<Rc<A::Screen>>,
    /// The native text fields on screen, each holding what was last given
    /// to it or typed.
    fields: BTreeMap<FieldId, Given>,
    /// Whoever drives the app has real fields, and none are kept here.
    fields_elsewhere: bool,
    /// What the core asked for and nobody has carried yet.
    asked: Rc<Vec<Output>>,
    effects: Vec<Effect>,
    recorded: Vec<(Option<ProfileId>, UsageEvent)>,
    /// What the app keeps on this device between its runs.
    disk: Disk,
    /// What has the keyboard, as a platform would say.
    keys: Option<KeysTarget>,
    /// The last request for the keyboard carried out.
    obeyed: u64,
    /// Requests for the keyboard wait, as they do for a view that is not
    /// drawn yet.
    keys_wait: bool,
    wake: Option<Ms>,
    story: Story,
    /// The comparison with a screen built from nothing that a step which
    /// changed nothing on screen put off.
    unchecked: Option<fn(&mut Self)>,
    /// The native side takes what changed only when the test says, as a
    /// busy main thread does.
    takes_held: bool,
    /// Takes that changed something are compared with a screen built from
    /// nothing one in this many.
    check_every: u64,
    /// Takes that changed something, as counted for `check_every`.
    takes: u64,
    /// The next take is compared whatever `check_every` says.
    check_next: bool,
    /// No take is compared: a benchmark times the app, not the check.
    never_check: bool,
    /// What was handed over since the test last asked.
    handed: Tally,
}

impl<A: App> TestApp<A>
where
    A::Screen: Handed + Debug,
    A::Intent: Debug + Clone + 'static,
{
    /// An app with no daemon to talk to.
    pub fn bare(config: A::Config) -> Self {
        Self::seeded([7; 32], config)
    }

    pub fn seeded(seed: Seed, config: A::Config) -> Self {
        Self::start(seed, config, START, Story::default(), None, Disk::new())
    }

    /// An app a world carries, called `name` in the story they share, on a
    /// device that holds `disk` from its last run.
    pub fn carried(
        seed: Seed,
        config: A::Config,
        now: Ms,
        story: Story,
        name: &str,
        disk: Disk,
    ) -> Self {
        Self::start(seed, config, now, story, Some(name), disk)
    }

    fn start(
        seed: Seed,
        config: A::Config,
        now: Ms,
        story: Story,
        name: Option<&str>,
        disk: Disk,
    ) -> Self {
        let mut app = Self {
            inside: Rc::new(RefCell::new(Inside {
                name: name.map_or_else(String::new, |name| format!("{name}: ")),
                carried: name.is_some(),
                core: A::new(seed, config),
                now,
                screen: None,
                was: None,
                fields: BTreeMap::new(),
                fields_elsewhere: false,
                asked: Rc::default(),
                effects: Vec::new(),
                recorded: Vec::new(),
                disk,
                keys: None,
                obeyed: 0,
                keys_wait: false,
                wake: None,
                story,
                unchecked: None,
                takes_held: false,
                check_every: 1,
                takes: 0,
                check_next: false,
                never_check: false,
                handed: Tally::default(),
            })),
            screens: Kept::default(),
            calls: Kept::default(),
        };
        app.step(Input::Start);
        app
    }

    /// Another hold on the same app.
    pub fn handle(&self) -> Self {
        Self {
            inside: self.inside.clone(),
            screens: Kept::default(),
            calls: Kept::default(),
        }
    }

    pub fn is(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inside, &other.inside)
    }

    /// The app, what was read of it let go.
    fn inside(&mut self) -> std::cell::RefMut<'_, Inside<A>> {
        self.screens = Kept::default();
        self.calls = Kept::default();
        self.inside.borrow_mut()
    }

    pub fn now(&self) -> Ms {
        self.inside.borrow().now
    }

    /// Steps the core, takes the screen, and checks what
    /// always holds.
    pub fn step(&mut self, input: Input<A::Intent>) -> &mut Self {
        self.inside().step(input);
        self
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

    /// Whether an app that is ending may end now.
    pub fn saved(&self) -> bool {
        self.inside.borrow().core.saved()
    }

    /// When the app next wants to run by the clock.
    pub fn wakes_at(&self) -> Option<Ms> {
        self.inside.borrow().wake
    }

    /// Runs the app if its time has come.
    pub fn due(&mut self) -> bool {
        let mut inside = self.inside();
        let due = inside.wake.is_some_and(|at| at <= inside.now);
        if due {
            inside.wake = None;
            inside.step(Input::Due);
        }
        due
    }

    /// Moves the clock without running anything.
    pub fn set_now(&mut self, now: Ms) {
        let mut inside = self.inside();
        inside.now = inside.now.max(now);
    }

    /// Passes time, stopping at each moment the app asked for.
    pub fn advance(&mut self, ms: Ms) -> &mut Self {
        assert!(
            !self.inside.borrow().carried,
            "an app in a world has the world's clock: pass time with World::advance"
        );
        let until = self.now() + ms;
        while let Some(at) = self.wakes_at().filter(|at| *at <= until) {
            self.set_now(at);
            self.due();
        }
        self.set_now(until);
        self
    }

    /// Throws the screen away and takes it again whole, as a
    /// window closed and opened does. Nothing is done twice for it.
    pub fn remount(&mut self) -> &mut Self {
        let mut inside = self.inside();
        inside.check_put_off();
        inside.screen = Some(Rc::new(inside.core.screen()));
        inside.was = None;
        inside.fields.clear();
        inside.fields_follow();
        drop(inside);
        self
    }

    /// Looks at what a native app takes from the core beside its screen:
    /// what is too large to be on one.
    pub fn beside<R>(&self, look: impl FnOnce(&A) -> R) -> R {
        look(&self.inside.borrow().core)
    }

    /// What a native app shows now.
    pub fn screen(&self) -> &A::Screen {
        self.inside.borrow_mut().check_put_off();
        let inside = self.inside.borrow();
        let screen = inside.screen.as_ref();
        self.screens
            .keep(screen.expect("a started app has a screen"))
    }

    /// What the app keeps on its device, for its next run.
    pub fn disk(&self) -> Disk {
        self.inside.borrow().disk.clone()
    }

    /// What has the keyboard.
    pub fn keys(&self) -> Option<KeysTarget> {
        self.inside.borrow().keys.clone()
    }

    /// The person clicks into something, or somewhere that takes no keys.
    pub fn click_into(&mut self, at: Option<KeysTarget>) -> &mut Self {
        let mut inside = self.inside();
        inside.keys.clone_from(&at);
        inside.step(Input::Host(HostNews::Keys { at, asked: None }));
        drop(inside);
        self
    }

    /// From now on the app's requests for the keyboard are carried out
    /// (`false`), or wait until this is called again with `false`.
    pub fn keys_wait(&mut self, wait: bool) -> &mut Self {
        let mut inside = self.inside();
        inside.keys_wait = wait;
        inside.keys_follow();
        drop(inside);
        self
    }

    /// From now on only one take in `every` that changed something is
    /// compared with a screen built from nothing, and the rest when
    /// [`Self::check_next_take`] says. Building it costs as much as the screen
    /// itself; for a long seeded run, where a memo that kept a part it should
    /// not have goes on showing it until its key moves, a sample and a last
    /// look find it as surely at a fraction of the cost.
    pub fn check_one_take_in(&mut self, every: u64) -> &mut Self {
        self.inside().check_every = every.max(1);
        self
    }

    /// No take is compared with a screen built from nothing from now on, for
    /// a benchmark, whose numbers would otherwise be the check's.
    pub fn never_check(&mut self) -> &mut Self {
        let mut inside = self.inside();
        inside.never_check = true;
        inside.unchecked = None;
        drop(inside);
        self
    }

    /// The fields on screen are real ones, which send the core what is typed
    /// and where the keyboard is themselves.
    pub fn fields_elsewhere(&mut self) -> &mut Self {
        self.inside().fields_elsewhere = true;
        self
    }

    /// The next take is compared with a screen built from nothing, however
    /// many went by unchecked and whether or not it changes anything.
    pub fn check_next_take(&mut self) -> &mut Self {
        self.inside().check_next = true;
        self
    }

    /// From now on the native side takes what changed only at [`Self::take`],
    /// and its screen stays as it was between.
    pub fn hold_takes(&mut self) -> &mut Self {
        let mut inside = self.inside();
        inside.check_put_off();
        inside.takes_held = true;
        drop(inside);
        self
    }

    /// The native side takes what changed since it last took: what that
    /// carried.
    pub fn take(&mut self) -> Tally {
        self.inside().take()
    }

    /// Everything handed over since this was last asked, at every take.
    pub fn handed(&mut self) -> Tally {
        std::mem::take(&mut self.inside().handed)
    }

    /// What the app asked of the platform since this was last read, but for
    /// what it keeps and reads back, which is done as it asks.
    pub fn effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.inside().effects)
    }

    /// Usage events the app recorded since this was last read.
    pub fn recorded(&mut self) -> Vec<(Option<ProfileId>, UsageEvent)> {
        std::mem::take(&mut self.inside().recorded)
    }

    /// The calls nobody has carried yet, oldest first.
    pub fn asked(&self) -> &[Output] {
        self.calls.keep(&self.inside.borrow().asked)
    }

    /// Takes them, to carry.
    pub fn take_asked(&mut self) -> Vec<Output> {
        Rc::unwrap_or_clone(std::mem::take(&mut self.inside().asked))
    }
}

impl<A: App> Inside<A>
where
    A::Screen: Handed + Debug,
    A::Intent: Debug + Clone + 'static,
{
    fn step(&mut self, input: Input<A::Intent>) {
        let mut out = Vec::new();
        let mut read = Vec::new();
        // Told first, so the story of a step that panics has it.
        let asked = self.tell(input.clone());
        self.core.step(self.now, input, &mut out);
        let _ = asked.set(out.clone());
        for output in out {
            match output {
                Output::Wake(at) => self.wake = at,
                Output::Record { profile, event } => self.recorded.push((profile, event)),
                Output::Effect(Effect::Keep { name, bytes }) => {
                    let inside = |a: &str, b: &str| a.strip_prefix(b)?.strip_prefix('/').map(drop);
                    for kept in self.disk.keys() {
                        let clash = inside(kept, &name).or(inside(&name, kept));
                        assert!(clash.is_none(), "{name} and {kept}: a file and its folder");
                    }
                    match bytes {
                        Some(bytes) => self.disk.insert(name, bytes),
                        None => self.disk.remove(&name),
                    };
                }
                Output::Effect(Effect::ReadKept { name }) => read.push(name),
                Output::Effect(effect) => self.effects.push(effect),
                asked => Rc::make_mut(&mut self.asked).push(asked),
            }
        }
        if let Err(broken) = self.core.check() {
            panic!("{}", broken.0);
        }
        if !self.takes_held {
            self.take();
        }
        for name in read {
            let bytes = self.disk.get(&name).cloned();
            self.step(Input::Kept { name, bytes });
        }
    }

    /// Takes the core's screen, as an app does, and says what of it crossed to
    /// native code.
    fn take(&mut self) -> Tally {
        let screen = Rc::new(self.core.screen());
        let tally = A::Screen::tally(&screen.since(self.screen.as_deref()));
        self.handed += tally;
        self.was = self.screen.replace(screen);
        let sampled = !self.never_check && self.was != self.screen && {
            self.takes += 1;
            self.takes.is_multiple_of(self.check_every)
        };
        let checked = !self.never_check && (std::mem::take(&mut self.check_next) || sampled);
        match checked {
            false if self.never_check => {}
            false => self.unchecked = Some(Self::check_screen),
            true => {
                self.unchecked = None;
                self.check_screen();
            }
        }
        // Fields and the keyboard follow what was taken, not what the core
        // holds meanwhile.
        self.fields_follow();
        self.keys_follow();
        tally
    }

    /// As a native window does: each request for the keyboard is carried out
    /// once, and a field that goes takes the keys with it.
    fn keys_follow(&mut self) {
        if self.fields_elsewhere {
            return;
        }
        let screen = self.screen.as_ref().expect("a started app has a screen");
        if let Some(KeysTarget::Field(id)) = &self.keys
            && !screen.fields().iter().any(|(field, _)| field == id)
        {
            self.keys = None;
            self.step(Input::Host(HostNews::Keys {
                at: None,
                asked: None,
            }));
            return;
        }
        let screen = self.screen.as_ref().expect("a started app has a screen");
        let Some(wanted) = screen.keys().filter(|it| it.asked > self.obeyed) else {
            return;
        };
        if self.keys_wait {
            return;
        }
        self.obeyed = wanted.asked;
        self.keys = Some(wanted.target.clone());
        self.step(Input::Host(HostNews::Keys {
            at: Some(wanted.target),
            asked: Some(wanted.asked),
        }));
    }

    /// The screen is what one built from nothing is: no memo kept a part that
    /// what it was built from has since changed. And the copy a native app
    /// has of the one before is level with it once it takes what changed.
    fn check_screen(&mut self) {
        let fresh = without_memos(|| self.core.screen());
        let screen = self.screen.as_deref();
        assert!(
            screen == Some(&fresh),
            "what the app shows is not what the core holds\nshown: {screen:#?}\ncore: {fresh:#?}",
        );
        let whole = |of: &A::Screen| A::Screen::apply(None, of.since(None));
        let was = self.was.as_deref();
        let copy = A::Screen::apply(was.and_then(whole), fresh.since(was));
        assert_eq!(copy, whole(&fresh), "a native app's copy is not level");
    }

    /// A screen that is behind the core's since is not compared.
    fn check_put_off(&mut self) {
        if let Some(check) = self.unchecked.take()
            && !self.takes_held
        {
            check(self);
        }
    }

    /// As native fields do: one that comes on screen takes the words, and
    /// one whose count moved replaces its own.
    fn fields_follow(&mut self) {
        if self.fields_elsewhere {
            return;
        }
        let screen = self.screen.as_ref().expect("a started app has a screen");
        let on_screen: BTreeMap<_, _> = screen.fields().into_iter().collect();
        self.fields.retain(|id, _| on_screen.contains_key(id));
        for (id, given) in on_screen {
            let field = self
                .fields
                .entry(id.clone())
                .or_insert_with(|| given.clone());
            if field.rev != given.rev {
                *field = given.clone();
            }
            assert_eq!(
                *field.words, *given.words,
                "the field {id:?} shows something else than the core holds"
            );
        }
    }

    /// Puts a step in the story, and returns where what it asks for goes.
    fn tell(&self, input: Input<A::Intent>) -> Rc<OnceCell<Vec<Output>>> {
        let who = match &input {
            Input::Intent(_) | Input::Host(_) | Input::FileRead { .. } | Input::Kept { .. } => {
                Who::Person
            }
            Input::Proxy { .. } => Who::World,
            Input::Start | Input::Due => Who::App,
            Input::Answer { .. } | Input::Event { .. } | Input::Ended { .. } => Who::Host,
        };
        let name = self.name.clone();
        let asked = Rc::new(OnceCell::new());
        let out = asked.clone();
        self.story.say(self.now, who, move || {
            let what = match &input {
                Input::Intent(intent) => format!("{intent:?}"),
                input => format!("{input:?}"),
            };
            let out: Vec<String> = out
                .get()
                .into_iter()
                .flatten()
                .map(|output: &Output| format!("{output:?}"))
                .collect();
            match out.is_empty() {
                true => format!("{name}{what}"),
                false => format!("{name}{what}  -> {}", out.join("; ")),
            }
        });
        asked
    }
}

/// Writing, as a native text field passes it on.
impl<A: App> TestApp<A>
where
    A::Screen: Handed + Debug,
    A::Intent: Debug + Clone + From<Act> + 'static,
{
    /// The person types at the end of a field, one letter at a time.
    pub fn type_into(&mut self, id: &FieldId, text: &str) -> &mut Self {
        for letter in text.chars() {
            let mut words = self.written(id);
            words.text.push(letter);
            self.edit_field(id, words);
        }
        self
    }

    /// The person replaces everything in a field.
    pub fn write_over(&mut self, id: &FieldId, text: &str) -> &mut Self {
        self.edit_field(id, Words::plain(text))
    }

    /// What a field on screen holds.
    pub fn written(&self, id: &FieldId) -> Words {
        (*self.given(id).words).clone()
    }

    /// The same, and the count of the words the core last gave it.
    pub fn given(&self, id: &FieldId) -> Given {
        let inside = self.inside.borrow();
        let field = inside.fields.get(id).expect("the field is on screen");
        field.clone()
    }

    /// The person leaves this in a field.
    pub fn edit_field(&mut self, id: &FieldId, words: Words) -> &mut Self {
        let edit = self.given(id).edit(&words);
        self.edited(id, edit, words)
    }

    /// A field sends this, and holds these words now.
    pub fn edited(&mut self, id: &FieldId, edit: Edit, words: Words) -> &mut Self {
        let mut inside = self.inside();
        let field = inside.fields.get_mut(id).expect("the field is on screen");
        field.words = Shared::new(words);
        inside.step(Input::Intent(id.typed(edit).into()));
        drop(inside);
        self
    }
}

/// A test that ends on a quiet step still has its screen compared.
impl<A: App> Drop for Inside<A> {
    fn drop(&mut self) {
        if !std::thread::panicking()
            && let Some(check) = self.unchecked.take()
            && !self.takes_held
        {
            check(self);
        }
    }
}

/// A failing test says what happened, step by step. A world tells the story
/// of the apps it carries.
impl<A: App> Drop for TestApp<A> {
    fn drop(&mut self) {
        if std::thread::panicking()
            && Rc::strong_count(&self.inside) == 1
            && let Ok(inside) = self.inside.try_borrow()
            && !inside.carried
        {
            inside.story.tell();
        }
    }
}

#[cfg(test)]
mod tests;

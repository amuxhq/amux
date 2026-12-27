//! One core behind one lock, between a main thread and a core thread.
//!
//! The main thread steps the core for what the person does and has the
//! screen it changed in the same turn, so it must never wait long for the
//! lock. Three things keep the wait short:
//!
//! - The core thread holds the lock for one step, or for one building of the
//!   screen, and then gives it up.
//! - It does not take it again while the main thread waits: a lock that is
//!   free goes to whoever is running, which is the thread that just let go.
//! - What can be done without the core is done without the lock. What came
//!   back is decoded by the driver's threads, and screens are values, so the
//!   core thread compares two of them with the lock free.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use app_core::kit::{App, Effect, FileBytes, Handed, HostNews, Input, Output, Seed};

use crate::driver::{Driver, SAVES_WITHIN};
use crate::wake::Woken;

/// What the main thread does to be level with the core: first its copy of
/// the screen, then what only the platform can do, in the order the core
/// asked.
#[derive(Clone, Debug, PartialEq)]
pub struct Changes<C> {
    pub screen: Vec<C>,
    pub effects: Vec<Effect>,
}

impl<C> Changes<C> {
    pub fn is_empty(&self) -> bool {
        self.screen.is_empty() && self.effects.is_empty()
    }
}

type ChangeOf<A> = <<A as App>::Screen as Handed>::Change;

/// An app running against a daemon.
pub struct Runner<A: App>
where
    A::Screen: Handed,
{
    core: Mutex<Core<A>>,
    /// The main thread waits for the lock.
    waiting: AtomicBool,
    driver: Driver<A::Intent>,
}

struct Core<A: App>
where
    A::Screen: Handed,
{
    app: A,
    out: Vec<Output>,
    /// What only the platform can do and has not been handed over, each
    /// with the screen it goes with.
    effects: Vec<(u64, Effect)>,
    /// How many screens were built.
    built: u64,
    /// The core was stepped since the last was.
    moved: bool,
    /// The screen the main thread holds.
    shown: Shown<A::Screen>,
    /// What takes the main thread's screen to a newer one.
    ready: Option<Ready<A::Screen>>,
}

struct Ready<S: Handed> {
    screen: Shown<S>,
    changes: Vec<S::Change>,
}

/// A screen, and how many had been built when it was.
struct Shown<S> {
    number: u64,
    screen: Option<Arc<S>>,
}

impl<S> Clone for Shown<S> {
    fn clone(&self) -> Self {
        Self {
            number: self.number,
            screen: self.screen.clone(),
        }
    }
}

impl<S: Handed> Shown<S> {
    fn since(&self, was: &Self) -> Vec<S::Change> {
        match &self.screen {
            Some(screen) => screen.since(was.screen.as_deref()),
            None => Vec::new(),
        }
    }
}

impl<A> Core<A>
where
    A: App,
    A::Intent: Send + 'static,
    A::Screen: Handed,
{
    fn step(&mut self, driver: &Driver<A::Intent>, input: Input<A::Intent>) {
        // Read here rather than as the input came, so time never runs
        // backwards between one step and the next.
        self.app.step(driver.now(), input, &mut self.out);
        self.moved = true;
        for output in self.out.drain(..) {
            if let Some(effect) = driver.carry(output) {
                self.effects.push((self.built + 1, effect));
            }
        }
    }

    fn build(&mut self) -> Shown<A::Screen> {
        self.moved = false;
        self.built += 1;
        Shown {
            number: self.built,
            screen: Some(Arc::new(self.app.screen())),
        }
    }

    /// The main thread holds this screen from now.
    fn hand(&mut self, ready: Ready<A::Screen>) -> Changes<ChangeOf<A>> {
        let Ready { screen, changes } = ready;
        let with = self
            .effects
            .partition_point(|(number, _)| *number <= screen.number);
        self.shown = screen;
        Changes {
            screen: changes,
            effects: self.effects.drain(..with).map(|(_, e)| e).collect(),
        }
    }
}

impl<A> Runner<A>
where
    A: App + Send,
    A::Intent: Send + 'static,
    A::Screen: Handed + Send + Sync,
    ChangeOf<A>: Send,
{
    /// Starts the app. The first [`Runner::take`] hands over its whole
    /// screen.
    pub fn start(seed: Seed, config: A::Config, driver: Driver<A::Intent>) -> Self {
        let mut core = Core {
            app: A::new(seed, config),
            out: Vec::new(),
            effects: Vec::new(),
            built: 0,
            moved: false,
            shown: Shown {
                number: 0,
                screen: None,
            },
            ready: None,
        };
        core.step(&driver, Input::Start);
        let first = core.build();
        let changes = first.since(&core.shown);
        core.ready = Some(Ready {
            screen: first,
            changes,
        });
        Self {
            core: Mutex::new(core),
            waiting: AtomicBool::new(false),
            driver,
        }
    }

    // --- the main thread ---------------------------------------------------

    /// The person did something. Everything that changed and was not handed
    /// over yet comes back, so it is on screen in the same turn.
    pub fn send(&self, intent: A::Intent) -> Changes<ChangeOf<A>> {
        self.act(Input::Intent(intent))
    }

    /// The platform said something.
    pub fn host(&self, news: HostNews) -> Changes<ChangeOf<A>> {
        self.act(Input::Host(news))
    }

    /// The app is ending: waits for what the person wrote to be kept, and for
    /// no longer than the person would. The core thread goes on meanwhile.
    pub fn quit(&self) -> Changes<ChangeOf<A>> {
        let mut changes = self.host(HostNews::Quitting);
        self.until_saved();
        // What the platform is to keep, too.
        let core = &mut *self.first();
        changes
            .effects
            .extend(core.effects.drain(..).map(|(_, effect)| effect));
        changes
    }

    fn until_saved(&self) {
        let by = Instant::now() + SAVES_WITHIN;
        while !self.next().app.saved() && Instant::now() < by {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn act(&self, input: Input<A::Intent>) -> Changes<ChangeOf<A>> {
        let mut core = self.first();
        core.step(&self.driver, input);
        // This screen holds what the last one that was ready did.
        core.ready = None;
        let screen = core.build();
        let changes = screen.since(&core.shown);
        core.hand(Ready { screen, changes })
    }

    /// What the core thread made ready. It was built and compared there, so
    /// this costs the main thread next to nothing.
    pub fn take(&self) -> Changes<ChangeOf<A>> {
        let mut core = self.first();
        match core.ready.take() {
            Some(ready) => core.hand(ready),
            None => Changes {
                screen: Vec::new(),
                effects: Vec::new(),
            },
        }
    }

    /// The screen last handed over, whole, for what draws from the value
    /// itself rather than from a copy kept level.
    pub fn shown(&self) -> Option<Arc<A::Screen>> {
        self.first().shown.screen.clone()
    }

    /// Reads something of the app too large to be on its screen, such as an
    /// attachment's bytes. The core thread waits meanwhile, so `read` is to
    /// copy out no more than a handle to it.
    pub fn with<T>(&self, read: impl FnOnce(&A) -> T) -> T {
        read(&self.first().app)
    }

    /// Takes the lock ahead of the core thread.
    fn first(&self) -> MutexGuard<'_, Core<A>> {
        self.waiting.store(true, Ordering::SeqCst);
        let core = self.core.lock().expect("the core broke");
        self.waiting.store(false, Ordering::SeqCst);
        core
    }

    // --- the core thread ---------------------------------------------------

    /// Steps the core with everything that came back, and makes what
    /// changed ready. Says whether there is something to take.
    pub fn pump(&self) -> bool {
        for input in self.driver.poll() {
            self.next().step(&self.driver, input);
        }
        let (screen, mut was) = {
            let mut core = self.next();
            if !core.moved {
                return core.ready.is_some();
            }
            (core.build(), core.shown.clone())
        };
        loop {
            let changes = screen.since(&was);
            let mut core = self.next();
            if core.shown.number > screen.number {
                // The person did something meanwhile, and what that handed
                // over held all of this.
                return false;
            }
            if core.shown.number == was.number {
                // A page is drawn from the screen itself, and shows much that
                // no change speaks of.
                let something = !changes.is_empty()
                    || !core.effects.is_empty()
                    || core.shown.screen != screen.screen;
                core.ready = something.then_some(Ready { screen, changes });
                return something;
            }
            // The main thread took the one before: this is compared with
            // what it holds now.
            was = core.shown.clone();
        }
    }

    /// Takes the lock once the main thread does not want it.
    fn next(&self) -> MutexGuard<'_, Core<A>> {
        while self.waiting.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        self.core.lock().expect("the core broke")
    }

    /// Waits until there is something to [`Runner::pump`], for at most
    /// `timeout_ms`, or for as long as it takes when that is negative.
    pub fn wait_wake(&self, timeout_ms: i32) -> Woken {
        self.driver.wake().wait(timeout_ms)
    }

    // --- any thread --------------------------------------------------------

    /// The phone is about to suspend the app: waits for what has not gone to
    /// be kept as something still being written, and for no longer than
    /// [`Runner::quit`] does. Not for the main thread, which takes what this
    /// changed as it takes everything else.
    pub fn suspend(&self) {
        self.next()
            .step(&self.driver, Input::Host(HostNews::Suspending));
        self.driver.wake().ring();
        self.until_saved();
    }

    /// What became of a file the app had the platform read. It waits for the
    /// next [`Runner::pump`], as what the daemon says does, so whoever read
    /// the file never steps the core.
    pub fn file_read(&self, source: u64, read: Result<FileBytes, String>) {
        self.driver.post(Input::FileRead { source, read });
    }

    /// What the platform keeps under a name the app had it read, and none
    /// when that is nothing. Waits its turn like [`Runner::file_read`].
    pub fn kept(&self, name: String, bytes: Option<Vec<u8>>) {
        self.driver.post(Input::Kept { name, bytes });
    }

    /// Lets every call go, and tells whoever waits for a wake to stop.
    pub fn stop(&self) {
        self.driver.stop();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use app_core::kit::{Broken, CallId, Ms};
    use client::{Installation, Surface, SystemClock};

    use super::*;
    use crate::wake::Wake;

    /// Counts what it heard from each side, and asks the platform to copy
    /// every count of the person's.
    struct Counter {
        heard: u64,
        acted: u64,
        during: During,
    }

    /// Runs inside a step that hears the daemon, holding the lock.
    type During = Arc<OnceLock<Box<dyn Fn(u64) + Send + Sync>>>;

    #[derive(Clone, Debug, Default, PartialEq)]
    struct Counts {
        heard: u64,
        acted: u64,
    }

    impl Handed for Counts {
        /// What was held, and what is.
        type Change = (Option<Counts>, Counts);
        type Copy = Self;

        fn since(&self, was: Option<&Self>) -> Vec<Self::Change> {
            match was == Some(self) {
                true => Vec::new(),
                false => vec![(was.cloned(), self.clone())],
            }
        }

        fn apply(copy: Option<Self>, changes: Vec<Self::Change>) -> Option<Self> {
            changes.into_iter().fold(copy, |copy, (was, now)| {
                assert_eq!(copy, was, "a change of some other screen");
                Some(now)
            })
        }
    }

    type Changed = Changes<ChangeOf<Counter>>;

    impl App for Counter {
        type Config = During;
        type Intent = ();
        type Screen = Counts;

        fn new(_: Seed, during: During) -> Self {
            Self {
                heard: 0,
                acted: 0,
                during,
            }
        }

        fn step(&mut self, _: Ms, input: Input<()>, out: &mut Vec<Output>) {
            let told = match input {
                Input::Intent(()) => {
                    self.acted += 1;
                    format!("acted {}", self.acted)
                }
                Input::Ended { .. } => {
                    self.heard += 1;
                    if let Some(during) = self.during.get() {
                        during(self.heard);
                    }
                    format!("heard {}", self.heard)
                }
                Input::FileRead { source, read } => format!("read {source}: {read:?}"),
                Input::Kept { name, bytes } => format!("kept {name}: {bytes:?}"),
                _ => return,
            };
            out.push(Output::Effect(Effect::Copy(told)));
        }

        fn screen(&self) -> Counts {
            Counts {
                heard: self.heard,
                acted: self.acted,
            }
        }

        fn check(&self) -> Result<(), Broken> {
            Ok(())
        }
    }

    fn start(during: During) -> (tokio::runtime::Runtime, Runner<Counter>) {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let nobody = tower::service_fn(async |_| {
            Ok::<_, std::convert::Infallible>(tonic::Status::unavailable("nobody").into_http())
        });
        let installation = Installation::in_memory(nobody, Surface::Terminal, |_| unreachable!());
        let driver = Driver::new(
            installation,
            runtime.handle().clone(),
            Arc::new(SystemClock),
            Wake::new(),
        );
        (runtime, Runner::start([0; 32], during, driver))
    }

    fn news(runner: &Runner<Counter>) {
        let call = CallId(1);
        runner.driver.post(Input::Ended { call, why: None });
    }

    fn told(changes: &Changed) -> Vec<&str> {
        changes
            .effects
            .iter()
            .map(|effect| match effect {
                Effect::Copy(words) => words.as_str(),
                other => panic!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn what_the_core_thread_made_ready_is_handed_over_once() {
        let (_runtime, runner) = start(During::default());
        let first = runner.take();
        assert_eq!(first.screen, [(None, Counts::default())]);
        assert!(runner.take().is_empty());
        assert!(!runner.pump(), "nothing came");

        news(&runner);
        news(&runner);
        assert!(runner.pump());
        news(&runner);
        assert!(runner.pump(), "more came before the first was taken");
        let taken = runner.take();
        let heard = |heard| Counts { heard, acted: 0 };
        assert_eq!(taken.screen, [(Some(heard(0)), heard(3))]);
        assert_eq!(told(&taken), ["heard 1", "heard 2", "heard 3"]);
        assert!(runner.take().is_empty());
    }

    #[test]
    fn what_the_person_does_brings_everything_not_handed_over_with_it() {
        let (_runtime, runner) = start(During::default());
        runner.take();
        news(&runner);
        assert!(runner.pump());
        let sent = runner.send(());
        let now = Counts { heard: 1, acted: 1 };
        assert_eq!(sent.screen, [(Some(Counts::default()), now)]);
        assert_eq!(told(&sent), ["heard 1", "acted 1"]);
        assert!(runner.take().is_empty(), "it was all handed over");
    }

    #[test]
    fn what_was_read_off_the_main_thread_waits_for_the_core_thread() {
        let (_runtime, runner) = start(During::default());
        runner.take();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                runner.file_read(3, Ok(FileBytes::of(vec![1, 2])));
                runner.kept("a".to_owned(), None);
            });
        });
        assert!(runner.take().is_empty(), "nobody stepped it yet");
        assert_eq!(runner.wait_wake(0), Woken::Rung);
        assert!(runner.pump());
        assert_eq!(
            told(&runner.take()),
            ["read 3: Ok(2 bytes)", "kept a: None"]
        );
    }

    #[test]
    fn a_read_of_the_core_hears_what_was_stepped() {
        let (_runtime, runner) = start(During::default());
        news(&runner);
        runner.pump();
        assert_eq!(runner.with(|app| app.heard), 1);
        assert_eq!(runner.take().screen.len(), 1, "and takes nothing");
    }

    /// The person's act is stepped next, however much of what the daemon
    /// said is still waiting.
    #[test]
    fn the_main_thread_gets_in_between_two_steps_of_a_burst() {
        let during = During::default();
        let (_runtime, runner) = start(during.clone());
        let runner = Arc::new(runner);
        let (held, holds) = std::sync::mpsc::channel();
        let waiting = Arc::downgrade(&runner);
        let hold = move |heard| {
            if heard == 1 {
                held.send(()).unwrap();
                let runner = waiting.upgrade().unwrap();
                while !runner.waiting.load(Ordering::SeqCst) {
                    std::thread::yield_now();
                }
            }
        };
        assert!(during.set(Box::new(hold)).is_ok());
        for _ in 0..1_000 {
            news(&runner);
        }
        let pumped = runner.clone();
        let pump = std::thread::spawn(move || pumped.pump());
        holds.recv().unwrap();
        let sent = runner.send(());
        assert_eq!(sent.screen[0].1, Counts { heard: 1, acted: 1 });
        pump.join().unwrap();
        assert_eq!(runner.take().screen[0].1.heard, 1_000);
    }

    /// Whichever way the two threads meet, a copy kept by what is handed
    /// over is the core's screen, and each effect comes once and in order.
    #[test]
    fn a_copy_stays_level_while_both_threads_are_busy() {
        const EACH: u64 = 2_000;
        let (_runtime, runner) = start(During::default());
        let mut copy = None;
        let mut acted = 0;
        let mut heard = 0;
        let mut level = |changes: Changed| {
            for words in told(&changes) {
                let (who, number) = words.split_once(' ').unwrap();
                let last = match who {
                    "acted" => &mut acted,
                    _ => &mut heard,
                };
                *last += 1;
                assert_eq!(*last, number.parse::<u64>().unwrap());
            }
            copy = Counts::apply(copy.take(), changes.screen);
            copy.clone().unwrap()
        };
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..EACH {
                    news(&runner);
                }
            });
            scope.spawn(|| {
                while runner.wait_wake(-1) == Woken::Rung {
                    runner.pump();
                }
            });
            for _ in 0..EACH {
                level(runner.send(()));
                level(runner.take());
            }
            while level(runner.take()).heard < EACH {
                std::thread::yield_now();
            }
            runner.stop();
        });
        assert_eq!(
            level(runner.take()),
            Counts {
                heard: EACH,
                acted: EACH
            }
        );
        assert_eq!((acted, heard), (EACH, EACH));
    }

    #[test]
    fn a_burst_rings_once() {
        let (_runtime, runner) = start(During::default());
        for _ in 0..40 {
            news(&runner);
        }
        assert_eq!(runner.wait_wake(0), Woken::Rung);
        assert_eq!(runner.wait_wake(0), Woken::Late);
        runner.pump();
        assert_eq!(runner.take().effects.len(), 40);
        news(&runner);
        assert_eq!(runner.wait_wake(0), Woken::Rung);
        runner.stop();
        assert_eq!(runner.wait_wake(-1), Woken::Stopped);
    }
}

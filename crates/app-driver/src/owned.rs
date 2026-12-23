//! One core on the thread that draws it.
//!
//! A client in Rust reads its screen where the core builds it, so nothing is
//! copied, compared field by field or handed over, and there is no lock,
//! because nobody shares the core. What must not hold that thread up is done
//! elsewhere and comes back as an input ([`Poster`]).
//!
//! The thread does this for each frame: what the person did, first; then
//! what came back, for a small part of the frame ([`Owned::work`]); then the
//! screen, if anything was stepped ([`Owned::screen`]), and what only the
//! platform can do ([`Owned::effects`]).

use std::time::{Duration, Instant};

use app_core::kit::{App, Effect, HostNews, Input, Output, Seed};

use crate::driver::{Driver, Poster};

/// An app and the daemon it runs against, held by one thread.
pub struct Owned<A: App> {
    app: A,
    driver: Driver<A::Intent>,
    out: Vec<Output>,
    effects: Vec<Effect>,
    /// The core was stepped since its screen was last built.
    stepped: bool,
}

impl<A> Owned<A>
where
    A: App,
    A::Intent: Send + 'static,
{
    /// Starts the app. The driver's bell says when there is something to
    /// [`Owned::work`] through.
    pub fn start(seed: Seed, config: A::Config, driver: Driver<A::Intent>) -> Self {
        let mut owned = Self {
            app: A::new(seed, config),
            driver,
            out: Vec::new(),
            effects: Vec::new(),
            stepped: false,
        };
        owned.step(Input::Start);
        owned
    }

    /// The person did something.
    pub fn send(&mut self, intent: A::Intent) {
        self.step(Input::Intent(intent));
    }

    /// The platform said something.
    pub fn host(&mut self, news: HostNews) {
        self.step(Input::Host(news));
    }

    /// Steps the core with what came back, oldest first, until `most` has
    /// gone. True when there may be more: the bell does not ring again for
    /// what was already waiting.
    pub fn work(&mut self, most: Duration) -> bool {
        let began = Instant::now();
        while let Some(input) = self.driver.next() {
            self.step(input);
            if began.elapsed() >= most {
                return true;
            }
        }
        false
    }

    /// The screen, when the core was stepped since this was last asked. It
    /// is the caller's: kept until the next one, it says which parts are
    /// unchanged, since parts are compared by value and the long lists in
    /// them ([`Shared`](app_core::kit::Shared)) by whether they are the same
    /// one.
    pub fn screen(&mut self) -> Option<A::Screen> {
        std::mem::take(&mut self.stepped).then(|| self.app.screen())
    }

    /// What only the platform can do, in the order the core asked. It goes
    /// with the screen as it is now.
    pub fn effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// The app, to read what is too large to be on its screen.
    pub fn app(&self) -> &A {
        &self.app
    }

    /// Brings back what another thread did.
    pub fn poster(&self) -> Poster<A::Intent> {
        self.driver.poster()
    }

    fn step(&mut self, input: Input<A::Intent>) {
        self.app.step(self.driver.now(), input, &mut self.out);
        self.stepped = true;
        let outputs = self.out.drain(..);
        self.effects
            .extend(outputs.filter_map(|output| self.driver.carry(output)));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use app_core::kit::{Broken, Ms};
    use client::{Installation, Surface, SystemClock};

    use super::*;
    use crate::wake::Wake;

    /// Writes down what it was told, and asks the platform to copy it.
    struct Listener(Vec<String>);

    impl App for Listener {
        type Config = ();
        type Intent = &'static str;
        type Screen = Vec<String>;

        fn new(_: Seed, (): ()) -> Self {
            Self(Vec::new())
        }

        fn step(&mut self, _: Ms, input: Input<&'static str>, out: &mut Vec<Output>) {
            let told = match input {
                Input::Intent(words) => words.to_owned(),
                Input::Kept { name, .. } => name,
                _ => return,
            };
            self.0.push(told.clone());
            out.push(Output::Effect(Effect::Copy(told)));
        }

        fn screen(&self) -> Vec<String> {
            self.0.clone()
        }

        fn check(&self) -> Result<(), Broken> {
            Ok(())
        }
    }

    fn came(name: &str) -> Input<&'static str> {
        Input::Kept {
            name: name.to_owned(),
            bytes: None,
        }
    }

    #[test]
    fn a_flood_is_worked_through_in_parts_with_the_person_in_between() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let nobody = tower::service_fn(async |_| {
            Ok::<_, std::convert::Infallible>(tonic::Status::unavailable("nobody").into_http())
        });
        let rings = Arc::new(AtomicUsize::new(0));
        let rung = rings.clone();
        let driver = Driver::new(
            Installation::in_memory(nobody, Surface::Terminal, |_| unreachable!()),
            runtime.handle().clone(),
            Arc::new(SystemClock),
            Wake::calling(move || {
                rung.fetch_add(1, Ordering::SeqCst);
            }),
        );
        let mut owned = Owned::<Listener>::start([0; 32], (), driver);
        assert_eq!(owned.screen(), Some(Vec::new()));
        assert_eq!(owned.screen(), None, "nothing was stepped since");

        let elsewhere = owned.poster();
        std::thread::spawn(move || {
            for name in ["one", "two", "three"] {
                elsewhere.post(came(name));
            }
        })
        .join()
        .unwrap();
        assert_eq!(rings.load(Ordering::SeqCst), 1, "once for a burst");

        assert!(
            owned.work(Duration::ZERO),
            "one step takes the time there is"
        );
        owned.send("typed");
        assert!(owned.work(Duration::ZERO));
        let screen = owned.screen().expect("it was stepped");
        assert_eq!(screen, ["one", "typed", "two"]);
        assert!(!owned.work(Duration::MAX), "nothing is left");
        assert_eq!(owned.screen().unwrap().last().unwrap(), "three");
        let copied = owned.effects().into_iter().map(|effect| match effect {
            Effect::Copy(words) => words,
            other => panic!("{other:?}"),
        });
        assert_eq!(copied.collect::<Vec<_>>(), ["one", "typed", "two", "three"]);

        owned.poster().post(came("four"));
        assert_eq!(rings.load(Ordering::SeqCst), 2, "for what came after");
    }
}

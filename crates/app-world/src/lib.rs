//! Whole devices in memory, for a test to attach apps to.
//!
//! A [`World`] is a few [`Machine`]s, each with amux's own daemon core over
//! a real store, its own agent cores and a real folder of files, and the
//! links between them. An app attached to one asks it what it would ask the
//! daemon of a real device, and is answered by the code that answers there:
//! nothing in a world makes up a reply. What stands in for the outside is
//! the provider, which a test says the words of, and the network, which a
//! test may hold, lose or cut.
//!
//! Nothing waits on a clock or a thread. Whatever is ready to happen next,
//! a message between two daemons, a call on its way, an answer coming back,
//! is picked by the world's seed, so one seed is one run and another seed
//! another order of the same events. Messages of one call keep their order.
//!
//! A test that fails prints what happened, step by step, with what was
//! still held and the seed.

mod answer;
mod approvals;
mod carry;
mod cloud;
mod gits;
mod ground;
mod here;
mod hold;
mod inside;
mod install;
mod machine;
mod pairing;
mod provider;
mod reports;
mod sandboxes;
mod says;
mod secrets;
pub mod seeds;
mod shell;
mod terminals;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use app_core::accounts::SignedIn;
use app_core::kit::{App, Handed, Kind, Ms};
use app_test::{Disk, TestApp};
pub use approvals::{Approvals, shown as asked};
use cloud::Cloud;
pub use cloud::CloudAccount;
use daemon_core::payload::Status;
use hold::Way;
pub use hold::{At, Held};
use inside::{Inside, Next};
pub use machine::Machine;
pub use models::net::{Ask, Step, Tool, ToolClass};
use node::account_service::AccountError;
pub use provider::{ProviderAccount, SESSION, WEEK};
pub use reports::{SentReport, Service};
pub use sandboxes::{KEY_PAGE, Sandboxes, shown};
pub use secrets::{Secrets, VAULT, secret};
pub use settings::experiments::{self, Experiment};
pub use terminals::Terminal;

/// How much may happen before everything has come to rest. Far more than any
/// test's story, so running out means two things answer each other for ever.
const MOST_STEPS: usize = 200_000;

/// Some devices, what connects them, and the apps on them.
pub struct World {
    place: Place,
}

impl World {
    /// An empty world, in which what is ready at once happens in an order
    /// `seed` decides.
    pub fn new(seed: u64) -> Self {
        Self {
            place: Place::make(Inside::new(seed)),
        }
    }

    /// Adds a device and starts its daemon.
    pub fn machine(&mut self, name: &str) -> Machine {
        self.machine_running(name, &[])
    }

    /// The same, its daemon running these experiments.
    pub fn machine_running(&mut self, name: &str, running: &[&'static Experiment]) -> Machine {
        self.add(name, running, wire::Platform::Macos)
    }

    /// Adds a phone: it has a daemon of its own, and runs no agents.
    pub fn phone(&mut self, name: &str) -> Machine {
        self.add(name, &[], wire::Platform::Ios)
    }

    /// Adds a Linux machine.
    pub fn server(&mut self, name: &str) -> Machine {
        self.add(name, &[], wire::Platform::Linux)
    }

    pub fn windows(&mut self, name: &str) -> Machine {
        self.add(name, &[], wire::Platform::Windows)
    }

    fn add(
        &mut self,
        name: &str,
        running: &[&'static Experiment],
        platform: wire::Platform,
    ) -> Machine {
        let add = |inside: &mut Inside| inside.add_machine(name, running, platform);
        let at = self.place.with(add);
        self.settle();
        Machine::new(self.place, at)
    }

    /// Makes the two trust each other, and connects them directly.
    pub fn pair(&mut self, a: Machine, b: Machine) {
        let calls = self.place.with(|inside| inside.pair(a.at, b.at));
        self.settle();
        for (at, call) in calls {
            let ended = self.place.with(|inside| inside.ended(at, call));
            assert_eq!(ended, Some(Status::Ok), "the two are paired");
        }
        let connected = self.place.with(|inside| inside.connected(a.at, b.at));
        assert!(connected, "two that pair are connected");
    }

    /// Nobody has said on `here` whose its paired device `there` is.
    pub fn nobody_said_whose(&mut self, here: Machine, there: Machine) {
        self.place
            .with(|inside| inside.says_whose(here.at, there.at, None));
        self.place.work();
        self.settle();
    }

    /// Puts the two on one local network, where each finds the other, paired
    /// or not.
    pub fn nearby(&mut self, a: Machine, b: Machine) {
        self.place.with(|inside| inside.nearby(a.at, b.at));
        // What the two daemons now list goes to the apps already listening.
        self.place.work();
        self.settle();
    }

    /// Lets the person at `from` reach `to` over SSH, by its name. ssh puts
    /// each of `asks` to them first, and goes on for one reply alone.
    pub fn reaches_over_ssh(&mut self, from: Machine, to: Machine, asks: &[(&str, &str)]) {
        self.place
            .with(|inside| inside.reaches_over_ssh(from.at, to.at, asks));
    }

    /// Changes an account as its provider has it, which the devices signed
    /// in to it know once they next ask.
    pub fn at_provider(
        &mut self,
        provider: &str,
        email: &str,
        change: impl FnOnce(&mut ProviderAccount),
    ) {
        self.place
            .with(|inside| change(inside.provider_account(provider, email)));
    }

    /// The person approves the newest sign-in code on show, as the account
    /// under this email.
    pub fn approve_sign_in(&mut self, email: &str) {
        self.at_account_service(|cloud| cloud.answer(Ok(cloud.session(email))));
    }

    /// The person turns it down.
    pub fn refuse_sign_in(&mut self) {
        let refused = AccountError::Refused("access_denied".to_owned());
        self.at_account_service(|cloud| cloud.answer(Err(refused)));
    }

    /// The person signs in to the account under this email in a phone's
    /// browser, which hands the app this.
    pub fn sign_in_a_browser(&mut self, email: &str) -> SignedIn {
        SignedIn {
            service: cloud::SERVICE.to_owned(),
            subject: cloud::subject(email),
            email: email.to_owned(),
            session_token: self.place.with(|inside| inside.cloud.session(email)),
        }
    }

    /// Changes an account as its service has it.
    pub fn at_account(&mut self, email: &str, change: impl FnOnce(&mut CloudAccount)) {
        self.at_account_service(|cloud| cloud.change(email, change));
    }

    /// The service ends every sign-in to the account.
    pub fn end_sign_ins(&mut self, email: &str) {
        self.at_account_service(|cloud| cloud.end_sessions(email));
    }

    /// Nobody reaches the account service from now on, or everybody again.
    pub fn account_service_is_down(&mut self, down: bool) {
        self.at_account_service(|cloud| cloud.goes_down(down));
    }

    fn at_account_service(&mut self, change: impl FnOnce(&Cloud)) {
        self.place.with(|inside| {
            change(&inside.cloud);
            inside.accounts_moved();
            inside.heard_net();
        });
        self.place.work();
        self.settle();
    }

    /// What the account service does with reports from now on.
    pub fn reports_go_to(&mut self, service: Service) {
        self.place.with(|inside| inside.service = service);
    }

    /// The reports the account service took, oldest first.
    pub fn sent_reports(&self) -> Vec<SentReport> {
        self.place.with(|inside| inside.sent_reports.clone())
    }

    /// Opens an app on `to`.
    pub fn attach<A>(&mut self, to: Machine) -> TestApp<A>
    where
        A: App + 'static,
        A::Config: Default,
        A::Screen: Handed + Debug,
        A::Intent: Debug + Clone + 'static,
    {
        self.attach_with(to, A::Config::default())
    }

    pub fn attach_with<A>(&mut self, to: Machine, config: A::Config) -> TestApp<A>
    where
        A: App + 'static,
        A::Screen: Handed + Debug,
        A::Intent: Debug + Clone + 'static,
    {
        self.place
            .with(|inside| inside.attach(to.at, config, Disk::new()))
    }

    /// Opens an app on `to` whose first call of `kind` is held before its
    /// host sees it: one it makes as it starts.
    pub fn attach_holding<A>(
        &mut self,
        to: Machine,
        config: A::Config,
        kind: Kind,
    ) -> (TestApp<A>, Held)
    where
        A: App + 'static,
        A::Screen: Handed + Debug,
        A::Intent: Debug + Clone + 'static,
    {
        let app = self.attach_with(to, config);
        let at = At::from(to);
        let (held, gone) = self
            .place
            .with(|inside| inside.hold(&app, kind, at, Way::Request, true));
        drop(gone);
        (app, held)
    }

    /// Closes the app and opens it again on the same device, with nothing
    /// kept but what its daemon holds and what it kept there itself.
    pub fn relaunch<A>(&mut self, app: TestApp<A>) -> TestApp<A>
    where
        A: App + 'static,
        A::Config: Default,
        A::Screen: Handed + Debug,
        A::Intent: Debug + Clone + 'static,
    {
        self.relaunch_with(app, A::Config::default())
    }

    /// The same, for an app made in a way of its own.
    pub fn relaunch_with<A>(&mut self, app: TestApp<A>, config: A::Config) -> TestApp<A>
    where
        A: App + 'static,
        A::Screen: Handed + Debug,
        A::Intent: Debug + Clone + 'static,
    {
        let (at, calls) = self.place.with(|inside| inside.close(&app));
        drop(calls);
        self.place
            .with(|inside| inside.attach(at, config, app.disk()))
    }

    /// The same, its first call of `kind` held as [`World::attach_holding`]
    /// holds it.
    pub fn relaunch_holding<A>(&mut self, app: TestApp<A>, kind: Kind) -> (TestApp<A>, Held)
    where
        A: App + 'static,
        A::Config: Default,
        A::Screen: Handed + Debug,
        A::Intent: Debug + Clone + 'static,
    {
        let (at, calls) = self.place.with(|inside| inside.close(&app));
        drop(calls);
        self.place.with(|inside| {
            let app = inside.attach(at, A::Config::default(), app.disk());
            let (held, gone) = inside.hold(&app, kind, At::Machine(at), Way::Request, true);
            drop(gone);
            (app, held)
        })
    }

    /// Lets everything that is ready happen, until nothing is. No time
    /// passes.
    pub fn settle(&mut self) {
        self.place.settle();
    }

    /// Lets things happen until `what` is so. Fails if they come to rest
    /// first.
    pub fn until(&mut self, what: impl Fn(&Self) -> bool) {
        for _ in 0..MOST_STEPS {
            if what(self) {
                return;
            }
            // The last look may itself have made it so: a call is held as it
            // is picked up.
            assert!(
                self.place.step() || what(self),
                "everything came to rest, and what was waited for is not so"
            );
        }
        panic!("what was waited for is still not so after {MOST_STEPS} steps");
    }

    /// Lets the one thing the seed picks among those ready happen: whether
    /// anything was.
    pub fn step(&mut self) -> bool {
        self.place.step()
    }

    /// Passes time, stopping at each moment something was waiting for.
    pub fn advance(&mut self, ms: Ms) {
        self.place.advance(ms);
    }

    /// Cuts every connection between the two: what was on its way is lost.
    pub fn cut(&mut self, a: Machine, b: Machine) {
        let lost = self.place.with(|inside| inside.cut(a.at, b.at));
        drop(lost);
        self.settle();
    }

    /// Lets the two connect again.
    pub fn mend(&mut self, a: Machine, b: Machine) {
        self.place.with(|inside| inside.mend(a.at, b.at));
        self.settle();
    }

    /// What `of` tells `told` of its agents waits on the way, as on a slow
    /// link: the link stays up, and `told` goes on reading `of`'s agents as
    /// caught up with what it heard before.
    pub fn lag(&mut self, of: Machine, told: Machine) {
        self.place.with(|inside| inside.lag(of.at, told.at, true));
    }

    /// What waited of `of`'s agents reaches `told`, and so does the rest.
    pub fn catch_up(&mut self, of: Machine, told: Machine) {
        self.place.with(|inside| inside.lag(of.at, told.at, false));
        self.settle();
    }

    /// The machine's daemon dies and is started again. Its agents go on
    /// without it.
    pub fn restart_daemon(&mut self, machine: Machine) {
        let lost = self.place.with(|inside| inside.restart(machine.at));
        drop(lost);
        self.settle();
    }

    /// Stops the next `kind` of call `app` makes of `at` before its host
    /// has heard of it.
    pub fn hold_request<A>(&mut self, app: &TestApp<A>, kind: Kind, at: impl Into<At>) -> Held
    where
        A: App + 'static,
        A::Screen: Handed + Debug,
        A::Intent: Debug + Clone + 'static,
    {
        self.hold(app, kind, at.into(), Way::Request)
    }

    /// Stops the answer to the next `kind` of call `app` makes of `at`: the
    /// host has done it, and the app has not heard.
    pub fn hold_reply<A>(&mut self, app: &TestApp<A>, kind: Kind, at: impl Into<At>) -> Held
    where
        A: App + 'static,
        A::Screen: Handed + Debug,
        A::Intent: Debug + Clone + 'static,
    {
        self.hold(app, kind, at.into(), Way::Reply)
    }

    fn hold<A>(&mut self, app: &TestApp<A>, kind: Kind, at: At, way: Way) -> Held
    where
        A: App + 'static,
        A::Screen: Handed + Debug,
        A::Intent: Debug + Clone + 'static,
    {
        let (held, gone) = self
            .place
            .with(|inside| inside.hold(app, kind, at, way, false));
        drop(gone);
        held
    }

    /// Lets things happen until what is to be held is.
    pub fn until_held(&mut self, held: &Held) {
        self.until(|world| world.holds(held));
    }

    /// Whether the call to hold has been made, and is held.
    pub fn holds(&self, held: &Held) -> bool {
        self.place.with(|inside| inside.holds_now(held))
    }

    /// Lets the held call go on as it was.
    pub fn release(&mut self, held: Held) {
        self.place.with(|inside| inside.release(&held));
    }

    /// What carries the held call breaks. Its app reads that nobody knows
    /// what came of it; the host has done what it had done.
    pub fn lose(&mut self, held: Held) {
        let lost = self.place.with(|inside| inside.lose(&held));
        drop(lost);
    }

    /// Everything that happened so far, a line each.
    pub fn story(&self) -> Vec<String> {
        self.place.with(|inside| inside.lines())
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let Some(inside) = self.place.take() else {
            return;
        };
        if std::thread::panicking() {
            inside.borrow().tell();
        }
        // What the calls hold tells the world's hosts to let go as it is
        // dropped, and finds no world.
        drop(inside);
    }
}

/// Where a world is, for what outlives a borrow of it: a machine a test
/// passes about, and the work a call left under way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place(u64);

thread_local! {
    static WORLDS: RefCell<BTreeMap<u64, Rc<RefCell<Inside>>>> = const { RefCell::new(BTreeMap::new()) };
    static MADE: Cell<u64> = const { Cell::new(0) };
}

impl Place {
    fn make(inside: Inside) -> Self {
        let place = Place(MADE.replace(MADE.get() + 1));
        WORLDS.with_borrow_mut(|worlds| worlds.insert(place.0, Rc::new(RefCell::new(inside))));
        place
    }

    fn take(self) -> Option<Rc<RefCell<Inside>>> {
        WORLDS.with_borrow_mut(|worlds| worlds.remove(&self.0))
    }

    /// The world, or none once it is gone.
    pub(crate) fn if_there<R>(self, f: impl FnOnce(&mut Inside) -> R) -> Option<R> {
        let inside = WORLDS.with_borrow(|worlds| worlds.get(&self.0).cloned())?;
        let mut inside = inside.borrow_mut();
        Some(f(&mut inside))
    }

    pub(crate) fn with<R>(self, f: impl FnOnce(&mut Inside) -> R) -> R {
        self.if_there(f).expect("the world this is of is gone")
    }

    pub(crate) fn settle(self) {
        for _ in 0..MOST_STEPS {
            if !self.step() {
                return;
            }
        }
        panic!("nothing came to rest in {MOST_STEPS} steps");
    }

    /// Lets things happen until `work` is done, and what it came to.
    pub(crate) fn finish<T>(self, work: impl Future<Output = T>) -> T {
        let mut work = pin!(work);
        let mut cx = Context::from_waker(Waker::noop());
        for _ in 0..MOST_STEPS {
            if let Poll::Ready(done) = work.as_mut().poll(&mut cx) {
                return done;
            }
            assert!(self.step(), "everything came to rest, and this is not done");
        }
        panic!("this is still not done after {MOST_STEPS} steps");
    }

    /// Lets one thing happen; false when nothing is ready to.
    pub(crate) fn step(self) -> bool {
        // Dropped outside the world, as letting a call go tells its host.
        let gone = self.with(Inside::collect);
        let let_go = !gone.is_empty();
        drop(gone);
        let next = self.with(Inside::next);
        match next {
            None => return false,
            Some(Next::Net(lane)) => self.with(|inside| inside.deliver(lane)),
            Some(Next::Arrive(call)) => self.arrive(call),
            Some(Next::Write(call)) => self.with(|inside| inside.write(call)),
            Some(Next::Hear(call)) => drop(self.with(|inside| inside.hear(call))),
            Some(Next::Post(at)) => self.with(|inside| inside.post(at)),
            Some(Next::Due(app)) => self.with(|inside| inside.due(app)),
        }
        // What the hosts answer is worked on until it rests after every
        // step, and it reads nothing an app holds: after a step only an app
        // took, with no call let go, working on it again comes to the same.
        // That is most steps, and polling every answer is a good part of one.
        let only_an_app = matches!(next, Some(Next::Hear(_) | Next::Due(_)));
        if let_go || !only_an_app {
            self.work();
        }
        true
    }

    pub(crate) fn advance(self, ms: Ms) {
        self.settle();
        let until = self.with(|inside| inside.now()) + ms;
        while let Some(at) = self
            .with(|inside| inside.next_due())
            .filter(|at| *at <= until)
        {
            self.with(|inside| inside.pass_to(at));
            self.work();
            self.settle();
        }
        self.with(|inside| inside.pass_to(until));
    }
}

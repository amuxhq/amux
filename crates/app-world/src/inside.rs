//! Everything a world holds, changed one step at a time.

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use app_core::kit::{App, Handed, Input, Ms, Output, Seed};
use app_test::{Disk, START, Story, TestApp, Who};
use daemon_core::payload::{ClientRequest, Status};
use daemon_core::trust::{Reachability, TrustChange};
use daemon_core::{AgentId, CallId, HostId};
use models::net::{Alive, Lane, Net, START_MS};
use models::rng::Rng;
use node::{ProfileId, profiles};
use settings::experiments::Experiment;
use store::Sqlite;
use uuid::Uuid;

use crate::carry::{Call, Came, Failed, Key, Stage};
use crate::cloud::{Cloud, Post};
use crate::ground::Files;
use crate::hold::{At, Held, Hold, Way};
use crate::install::Install;
use crate::pairing::Ssh;
use crate::provider::Providers;
use crate::reports::{SentReport, Service};
use crate::shell::{Shell, Shells};
use crate::terminals;

/// A device as one of its profiles, which is a host of its own to every
/// other: a device with two profiles is two of these, sharing what its
/// [`Install`] holds.
pub(crate) struct Device {
    pub(crate) shell: Rc<Shell>,
}

impl Device {
    /// The profile's id, which is the one other hosts know it by.
    pub(crate) fn profile(&self) -> Vec<u8> {
        self.shell.id.0.to_vec()
    }

    /// Whether the profile was deleted.
    pub(crate) fn gone(&self) -> bool {
        !self.shell.install.has(Uuid::from_bytes(self.shell.id.0))
    }
}

/// An app and the device it is on.
struct Opened {
    app: Box<dyn Attached>,
    on: usize,
}

/// What the world does with an app, whichever app it is.
trait Attached: Any {
    fn take_asked(&mut self) -> Vec<Output>;
    fn hear(&mut self, key: Key, came: Came, stream: bool);
    fn wakes_at(&self) -> Option<Ms>;
    fn set_now(&mut self, now: Ms);
    fn due(&mut self);
}

impl<A: App + 'static> Attached for TestApp<A>
where
    A::Screen: Handed + Debug,
    A::Intent: Debug + Clone + 'static,
{
    fn take_asked(&mut self) -> Vec<Output> {
        if TestApp::asked(self).is_empty() {
            return Vec::new();
        }
        TestApp::take_asked(self)
    }

    fn hear(&mut self, key: Key, came: Came, stream: bool) {
        let call = key.call;
        self.step(match (came, stream) {
            (Came::Said(event), true) => Input::Event { call, event },
            (Came::Ended(why), true) => Input::Ended { call, why },
            (Came::Said(answer), false) => Input::Answer {
                call,
                result: Ok(answer),
            },
            (Came::Ended(why), false) => Input::Answer {
                call,
                result: Err(why.expect("a call that ends well has an answer")),
            },
        });
    }

    fn wakes_at(&self) -> Option<Ms> {
        TestApp::wakes_at(self)
    }

    fn set_now(&mut self, now: Ms) {
        TestApp::set_now(self, now);
    }

    fn due(&mut self) {
        TestApp::due(self);
    }
}

/// What may happen next.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Next {
    /// A delivery between the daemons, their agents and their work.
    Net(Lane),
    /// A call sets off for the host it is for.
    Arrive(Key),
    /// The next thing said on a call that goes both ways reaches its host.
    Write(Key),
    /// Something a host answered reaches the app.
    Hear(Key),
    /// What one profile said to another about signing in arrives.
    Post(usize),
    /// An app's own time has come.
    Due(usize),
}

pub(crate) struct Inside {
    seed: u64,
    pub(crate) rng: Rng,
    pub(crate) net: Net<Alive<Files>>,
    pub(crate) devices: Vec<Device>,
    shells: Shells,
    /// None once closed.
    apps: Vec<Option<Opened>>,
    pub(crate) calls: BTreeMap<Key, Call>,
    /// The devices on one local network, two by two.
    pub(crate) near: Vec<(usize, usize)>,
    pub(crate) ssh: Vec<Ssh>,
    pub(crate) terminals: terminals::Shells,
    holds: BTreeMap<u64, Hold>,
    held: u64,
    /// What one device tells another of its agents that waits: the device
    /// told, and the one telling.
    lagging: BTreeSet<(usize, usize)>,
    /// Moves whenever a host that answers a call changes something here.
    pub(crate) asked: u64,
    /// When what is being answered next wants to look at the clock.
    pub(crate) sleeping: BTreeSet<Ms>,
    pub(crate) story: Story,
    /// What the agents have written to their providers, taken as a test
    /// asks for it.
    pub(crate) written: Vec<(AgentId, Vec<u8>)>,
    pub(crate) providers: Providers,
    pub(crate) cloud: Cloud,
    pub(crate) posts: Vec<Post>,
    pub(crate) service: Service,
    /// What the account service took, oldest first.
    pub(crate) sent_reports: Vec<SentReport>,
    /// The devices' files, each under its own id.
    root: PathBuf,
    /// Last, so that nothing here still uses a file as they go.
    _files: tempfile::TempDir,
}

fn world_dir() -> tempfile::TempDir {
    // Buck2 local genrules point TMPDIR into buck-out inside this repository's
    // checkout, which would make `git_facts::working_tree` treat every plain
    // folder in a world as inside a git repository.
    let default = std::env::temp_dir();
    if git_facts::working_tree(&default).is_some() {
        let tmp = Path::new("/tmp");
        if tmp.is_dir() && git_facts::working_tree(tmp).is_none() {
            return tempfile::tempdir_in(tmp).expect("a folder for the world");
        }
    }
    tempfile::tempdir().expect("a folder for the world")
}

impl Inside {
    pub(crate) fn new(seed: u64) -> Self {
        let files = world_dir();
        // One spelling of every path, as a host gives its own.
        let root = os::fs::canonical(files.path()).expect("the folder is there");
        let shells = Shells::default();
        let files_of = Files::new(root.clone(), shells.clone());
        let mut net = Net::of(Alive::new(root.clone(), files_of), true);
        // The apps' clock and the daemons' are one.
        net.advance(START as u64 - START_MS);
        Self {
            seed,
            rng: Rng::new(seed),
            net,
            devices: Vec::new(),
            shells,
            apps: Vec::new(),
            calls: BTreeMap::new(),
            near: Vec::new(),
            ssh: Vec::new(),
            terminals: terminals::Shells::default(),
            holds: BTreeMap::new(),
            held: 0,
            lagging: BTreeSet::new(),
            asked: 0,
            sleeping: BTreeSet::new(),
            story: Story::default(),
            written: Vec::new(),
            providers: Providers::default(),
            cloud: Cloud::default(),
            posts: Vec::new(),
            service: Service::default(),
            sent_reports: Vec::new(),
            root,
            _files: files,
        }
    }

    pub(crate) fn now(&self) -> Ms {
        self.net.now_ms() as Ms
    }

    pub(crate) fn say(&self, what: impl Fn() -> String + 'static) {
        self.story.say(self.now(), Who::World, what);
    }

    /// Puts what the daemons just did in the story, and stops at a step
    /// none of them should have taken.
    pub(crate) fn heard_net(&mut self) {
        self.say_entries();
        self.links_moved();
        let now = self.now();
        for line in self.net.take_trace() {
            self.story.say(now, Who::Host, move || line.clone());
        }
        for (at, device) in self.devices.iter().enumerate() {
            for root in device.shell.emptied.take() {
                self.terminals.end(now, at, Some(&root));
            }
        }
        if let Some(failure) = self.net.failure() {
            panic!("a daemon or an agent broke: {failure}");
        }
    }

    // --- devices ----------------------------------------------------------

    pub(crate) fn add_machine(
        &mut self,
        name: &str,
        running: &[&'static Experiment],
        platform: wire::Platform,
    ) -> usize {
        assert!(
            self.devices
                .iter()
                .all(|device| device.shell.install.name != name),
            "two machines are named {name}"
        );
        let home = self.root.join(name);
        let install = Install::new(name, &home, running, platform, self.cloud.clone());
        self.add_profile(&Rc::new(install), "default")
    }

    /// Adds a profile to the device, and starts its daemon.
    pub(crate) fn add_profile(&mut self, install: &Rc<Install>, label: &str) -> usize {
        let first = install.profiles.borrow().is_empty();
        let id = match first {
            true => models::net::host_id(&install.name),
            false => HostId(self.rng.bytes()),
        };
        let entry = {
            let others = install.profiles.borrow();
            profiles::made(&others, Uuid::from_bytes(id.0), label, self.now())
        };
        let name = match first {
            true => install.name.clone(),
            false => format!("{} ({})", install.name, entry.label),
        };
        install.profiles.borrow_mut().push(entry);
        let at = self.net.add_host(&name, id, Vec::new());
        let own = self.root.join(interpret::to_hex(&id.0));
        let shell = Rc::new(Shell::new(&name, id, &own, install.clone()));
        self.shells.borrow_mut().insert(id, shell.clone());
        self.devices.push(Device { shell });
        self.start(at);
        self.profiles_moved(install);
        at
    }

    /// Where the profile is, once deleted too.
    pub(crate) fn device_of(&self, profile: ProfileId) -> Option<usize> {
        let mut devices = self.devices.iter();
        devices.position(|device| device.shell.id.0 == *profile.as_bytes())
    }

    /// The device's profiles: where each is.
    pub(crate) fn of_install(&self, install: &Rc<Install>) -> Vec<usize> {
        let is = |at: &usize| {
            let device = &self.devices[*at];
            Rc::ptr_eq(&device.shell.install, install) && !device.gone()
        };
        (0..self.devices.len()).filter(is).collect()
    }

    /// Tells the apps and each of the device's profiles which it now has.
    fn profiles_moved(&mut self, install: &Rc<Install>) {
        install.moved();
        let all = self.of_install(install);
        for &at in &all {
            let others = all.iter().filter(|other| **other != at);
            let hosts = others.map(|at| self.devices[*at].shell.id).collect();
            self.net.feed(at, daemon_core::Input::OwnProfiles { hosts });
        }
        self.look_around();
    }

    /// Whether the device's daemon runs.
    pub(crate) fn is_up(&self, install: &Rc<Install>) -> bool {
        let all = self.of_install(install);
        all.into_iter().any(|at| self.net.is_up(at))
    }

    /// The device's daemon stops, as it was asked to. What it has answered
    /// is on its way; what it was still answering is lost.
    pub(crate) fn shut_down(&mut self, install: &Rc<Install>) -> Vec<Stage> {
        let all = self.of_install(install);
        for &at in &all {
            self.net.stop_host(at);
        }
        self.lose_calls(|call| {
            matches!(call.stage, Stage::Answering(_))
                && (all.contains(&call.from) || all.contains(&call.to))
        })
    }

    /// Whether the profile has agents running.
    pub(crate) fn agents_run(&self, profile: ProfileId) -> bool {
        let at = self.device_of(profile);
        let mut processes = self.net.processes().iter();
        processes.any(|process| process.running && Some(process.host) == at)
    }

    /// The profile goes, its daemon and what was under way with it.
    pub(crate) fn delete_profile(
        &mut self,
        install: &Rc<Install>,
        profile: ProfileId,
    ) -> Vec<Stage> {
        let at = self.device_of(profile).expect("the profile is there");
        self.net.stop_host(at);
        self.terminals.end(self.now(), at, None);
        install
            .profiles
            .borrow_mut()
            .retain(|entry| entry.id != profile);
        self.profiles_moved(install);
        self.lose_calls(|call| !call.of_install() && (call.from == at || call.to == at))
    }

    fn start(&mut self, at: usize) {
        let entropy = self.rng.bytes();
        self.net.start_host(at, entropy);
        self.terminals.dialled(self.now(), at);
        self.devices[at].shell.started();
        self.accounts_moved();
        self.heard_net();
    }

    /// Has each device whose settings, folders or providers moved say so in
    /// its own entry, as its daemon would.
    pub(crate) fn say_entries(&mut self) {
        for (at, device) in self.devices.iter().enumerate() {
            if !self.net.is_up(at) || !device.shell.has_moved() {
                continue;
            }
            let recent = self.net.read_held(at, |store| store.recent_directories());
            let recent = recent.expect("the store reads");
            let entry = device.shell.entry(self.net.generation(at), &recent);
            self.net
                .feed(at, daemon_core::Input::OwnHost(Box::new(entry)));
        }
    }

    /// Has each trust the other; the two calls that say so.
    pub(crate) fn pair(&mut self, a: usize, b: usize) -> [(usize, CallId); 2] {
        self.connect(a, b);
        let calls = [(a, b), (b, a)].map(|(here, there)| {
            let id = self.devices[there].shell.id;
            self.says_whose(here, there, Some(true));
            let shown = self.devices[there].shown();
            let trust = TrustChange::Pair {
                host: uuid::Uuid::from_bytes(id.0),
                platform: shown.platform(),
                pubkey: shown.pubkey,
                name: shown.name,
                reachability: Some(Reachability::Direct {
                    addrs: vec![models::net::address_of(id)],
                }),
                introduced_by: None,
            };
            let trust = ClientRequest::ChangeTrust(trust);
            (here, self.net.client_call(here, trust))
        });
        self.heard_net();
        calls
    }

    /// What the person said on `here` of whose device `there` is.
    pub(crate) fn says_whose(&mut self, here: usize, there: usize, yours: Option<bool>) {
        let there = self.devices[there].shell.id;
        let said = {
            let mut said = self.devices[here].shell.said_yours.borrow_mut();
            said.remove(&there);
            said.extend(yours.map(|yours| (there, yours)));
            said.clone()
        };
        let said = daemon_core::Input::SaidYours { devices: said };
        self.net.feed(here, said);
    }

    /// How a call the world itself made ended.
    pub(crate) fn ended(&mut self, at: usize, call: CallId) -> Option<Status> {
        self.net.take_client(at, call)?.ended().cloned()
    }

    /// Whether one is the device `a` is and the other the device `b` is, in
    /// any of their profiles.
    fn between(&self, a: usize, b: usize, ends: (usize, usize)) -> bool {
        let same = |one: usize, other: usize| {
            let install = |at: usize| &self.devices[at].shell.install;
            Rc::ptr_eq(install(one), install(other))
        };
        let (one, other) = ends;
        (same(one, a) && same(other, b)) || (same(one, b) && same(other, a))
    }

    /// The links between the two devices, one for each two profiles paired.
    fn links(&self, a: usize, b: usize) -> Vec<usize> {
        let links = (0..self.net.links()).filter(|l| self.between(a, b, self.net.link_ends(*l)));
        let links: Vec<usize> = links.collect();
        let name = |at: usize| &self.devices[at].shell.install.name;
        assert!(
            !links.is_empty(),
            "{} and {} are not paired",
            name(a),
            name(b)
        );
        links
    }

    /// Whether a call may leave the one for the other.
    pub(crate) fn connected(&self, a: usize, b: usize) -> bool {
        (0..self.net.links())
            .any(|l| [(a, b), (b, a)].contains(&self.net.link_ends(l)) && self.net.is_live(l))
    }

    pub(crate) fn cut(&mut self, a: usize, b: usize) -> Vec<Stage> {
        let (here, there) = (
            self.devices[a].shell.install.name.clone(),
            self.devices[b].shell.install.name.clone(),
        );
        self.say(move || format!("{here} and {there} are cut off"));
        let links = self.links(a, b);
        let ends: Vec<(usize, usize)> = links.iter().map(|l| self.net.link_ends(*l)).collect();
        for link in links {
            self.net.sever(link);
        }
        self.heard_net();
        self.lose_calls(|call| {
            let (from, to) = (call.from, call.to);
            ends.contains(&(from, to)) || ends.contains(&(to, from))
        })
    }

    pub(crate) fn mend(&mut self, a: usize, b: usize) {
        let (here, there) = (
            self.devices[a].shell.install.name.clone(),
            self.devices[b].shell.install.name.clone(),
        );
        self.say(move || format!("{here} and {there} can connect again"));
        for link in self.links(a, b) {
            self.net.restore(link);
        }
        self.heard_net();
    }

    pub(crate) fn restart(&mut self, at: usize) -> Vec<Stage> {
        let install = self.devices[at].shell.install.clone();
        let name = install.name.clone();
        self.say(move || format!("{name}'s daemon dies and starts again"));
        self.restart_over(at, |_| ())
    }

    /// The same, with `change` made to the device's store while its daemon
    /// is down.
    pub(crate) fn restart_over(
        &mut self,
        at: usize,
        change: impl FnOnce(&mut Sqlite),
    ) -> Vec<Stage> {
        let install = self.devices[at].shell.install.clone();
        let all = self.of_install(&install);
        for &at in &all {
            self.net.stop_host(at);
        }
        self.net.write_held(at, change);
        self.heard_net();
        let lost = self.lose_calls(|call| all.contains(&call.from) || all.contains(&call.to));
        for &at in &all {
            self.start(at);
        }
        self.profiles_moved(&install);
        lost
    }

    // --- apps -------------------------------------------------------------

    pub(crate) fn attach<A: App + 'static>(
        &mut self,
        on: usize,
        config: A::Config,
        disk: Disk,
    ) -> TestApp<A>
    where
        A::Screen: Handed + Debug,
        A::Intent: Debug + Clone + 'static,
    {
        let seed: Seed = self.rng.bytes();
        let install = &self.devices[on].shell.install;
        install.apps.set(install.apps.get() + 1);
        let name = match install.apps.get() {
            1 => install.name.clone(),
            nth => format!("{} app {nth}", install.name),
        };
        let app = TestApp::carried(seed, config, self.now(), self.story.clone(), &name, disk);
        self.apps.push(Some(Opened {
            app: Box::new(app.handle()),
            on,
        }));
        app
    }

    /// Which of the world's apps this is.
    fn find<A: App + 'static>(&self, app: &TestApp<A>) -> usize
    where
        A::Screen: Handed + Debug,
        A::Intent: Debug + Clone + 'static,
    {
        let is = |opened: &Option<Opened>| {
            let opened: &dyn Any = opened.as_ref()?.app.as_ref();
            Some(opened.downcast_ref::<TestApp<A>>()?.is(app))
        };
        self.apps
            .iter()
            .position(|opened| is(opened) == Some(true))
            .expect("the app was attached to this world and is still open")
    }

    /// The app is gone, with every call it had under way; where it was.
    pub(crate) fn close<A: App + 'static>(&mut self, app: &TestApp<A>) -> (usize, Vec<Call>)
    where
        A::Screen: Handed + Debug,
        A::Intent: Debug + Clone + 'static,
    {
        let mut gone = self.collect();
        let at = self.find(app);
        let opened = self.apps[at].take().expect("it is still open");
        gone.extend(
            self.calls
                .extract_if(.., |key, _| key.app == at)
                .map(|(_, call)| call),
        );
        let name = self.devices[opened.on].shell.install.name.clone();
        self.say(move || format!("an app on {name} is closed"));
        (opened.on, gone)
    }

    /// Takes what the apps asked for since the last step; what they let go
    /// of is returned, to be dropped once nothing borrows the world.
    pub(crate) fn collect(&mut self) -> Vec<Call> {
        let mut gone = Vec::new();
        for app in 0..self.apps.len() {
            let Some(opened) = &mut self.apps[app] else {
                continue;
            };
            let from = opened.on;
            for output in opened.app.take_asked() {
                match output {
                    Output::Call { call, to, request } => {
                        let key = Key { app, call };
                        self.sets_off(key, Call::new(&self.devices, from, to, request, false));
                    }
                    Output::Open { call, to, request } => {
                        let key = Key { app, call };
                        self.sets_off(key, Call::new(&self.devices, from, to, request, true));
                    }
                    Output::Cancel { call } => gone.extend(self.calls.remove(&Key { app, call })),
                    Output::Write { call, request } => {
                        let call = self.calls.get_mut(&Key { app, call });
                        if let Some(call) = call {
                            call.writing.push_back(request);
                        }
                    }
                    Output::Wake(_) | Output::Effect(_) | Output::Record { .. } => {
                        unreachable!("the test app keeps these itself")
                    }
                }
            }
        }
        gone
    }

    fn sets_off(&mut self, key: Key, call: Call) {
        if let Stage::Leaving(request) = &call.stage {
            let net = &self.net;
            let folder_of_agent = |agent: &app_core::AgentKey| {
                let key = store::AgentKey {
                    host: agent.host.clone(),
                    agent: agent.agent.clone(),
                };
                net.read_held(call.to, |store| {
                    store.agent(&key).ok().flatten().map(|row| row.folder)
                })
            };
            let caught = |hold: &&mut Hold| hold.catches(key, request, call.to, folder_of_agent);
            if let Some(hold) = self.holds.values_mut().find(caught) {
                hold.caught = Some(key);
            }
        }
        self.calls.insert(key, call);
    }

    // --- holds ------------------------------------------------------------

    pub(crate) fn hold<A: App + 'static>(
        &mut self,
        app: &TestApp<A>,
        kind: app_core::kit::Kind,
        at: At,
        way: Way,
        before: bool,
    ) -> (Held, Vec<Call>)
    where
        A::Screen: Handed + Debug,
        A::Intent: Debug + Clone + 'static,
    {
        // What was asked for before is not what is held, but where the call
        // to hold is one the app made as it started.
        let gone = match before {
            true => Vec::new(),
            false => self.collect(),
        };
        let app = self.find(app);
        self.held += 1;
        self.say(move || match way {
            Way::Request => format!("the next {kind:?} is to be held before its host sees it"),
            Way::Reply => format!("the next {kind:?} is to be held once its host has done it"),
        });
        self.holds.insert(
            self.held,
            Hold {
                app,
                kind,
                at,
                way,
                caught: None,
            },
        );
        (Held(self.held), gone)
    }

    /// Whether the hold has stopped what it is to hold.
    pub(crate) fn holds_now(&self, held: &Held) -> bool {
        let hold = &self.holds[&held.0];
        let call = hold.caught.and_then(|key| self.calls.get(&key));
        call.is_some_and(|call| match hold.way {
            Way::Request => matches!(call.stage, Stage::Leaving(_)),
            Way::Reply => !call.coming.is_empty(),
        })
    }

    pub(crate) fn release(&mut self, held: &Held) -> Hold {
        let hold = self.holds.remove(&held.0).expect("a hold is let go once");
        let kind = hold.kind;
        self.say(move || format!("the held {kind:?} goes on"));
        hold
    }

    /// What carries the call breaks: the app cannot know what came of it.
    pub(crate) fn lose(&mut self, held: &Held) -> Vec<Stage> {
        let hold = self.holds.remove(&held.0).expect("a hold is let go once");
        let kind = hold.kind;
        let key = hold.caught.filter(|key| self.calls.contains_key(key));
        let key = key.unwrap_or_else(|| panic!("no {kind:?} was made to lose"));
        self.say(move || format!("the held {kind:?} is lost"));
        let call = self.calls.get_mut(&key).expect("it is there");
        let name = &self.devices[call.to].shell.name;
        vec![call.fail(match call.from == call.to {
            true => Failed::Broke,
            false => Failed::Uncertain(name.clone()),
        })]
    }

    fn stopped(&self, key: Key, way: Way) -> bool {
        self.holds
            .values()
            .any(|hold| hold.way == way && hold.caught == Some(key))
    }

    // --- what happens next ------------------------------------------------

    pub(crate) fn next(&mut self) -> Option<Next> {
        let lags = |lane: Lane| {
            let mut lagging = self.lagging.iter();
            lagging.any(|&(told, of)| {
                matches!(lane, Lane::Answer(at, _) if at == told) && self.net.tells_agents(lane, of)
            })
        };
        let lanes = self
            .net
            .deliverable()
            .into_iter()
            .filter(|lane| !lags(*lane));
        let mut ready: Vec<Next> = lanes.map(Next::Net).collect();
        for (&key, call) in &self.calls {
            if matches!(call.stage, Stage::Leaving(_)) && !self.stopped(key, Way::Request) {
                ready.push(Next::Arrive(key));
            }
            if matches!(call.stage, Stage::Answering(_)) && !call.writing.is_empty() {
                ready.push(Next::Write(key));
            }
            if !call.coming.is_empty() && !self.stopped(key, Way::Reply) {
                ready.push(Next::Hear(key));
            }
        }
        ready.extend(self.posted().map(Next::Post));
        let now = self.now();
        for (at, opened) in self.apps.iter().enumerate() {
            let wakes = opened.as_ref().and_then(|opened| opened.app.wakes_at());
            if wakes.is_some_and(|at| at <= now) {
                ready.push(Next::Due(at));
            }
        }
        match ready.len() {
            0 => None,
            many => Some(ready[self.rng.below(many)]),
        }
    }

    /// What `of` tells `told` of its agents waits, or goes on again.
    pub(crate) fn lag(&mut self, of: usize, told: usize, lagging: bool) {
        let (of_name, told_name) = (
            self.devices[of].shell.install.name.clone(),
            self.devices[told].shell.install.name.clone(),
        );
        match lagging {
            true => {
                self.lagging.insert((told, of));
                self.say(move || {
                    format!("what {of_name} says of its agents waits on its way to {told_name}")
                });
            }
            false => {
                self.lagging.remove(&(told, of));
                self.say(move || {
                    format!("what {of_name} says of its agents reaches {told_name} again")
                });
            }
        }
    }

    pub(crate) fn deliver(&mut self, lane: Lane) {
        self.net.deliver(lane);
        self.heard_net();
    }

    pub(crate) fn write(&mut self, key: Key) {
        self.calls.get_mut(&key).expect("the call is there").write();
    }

    /// The app hears the next thing its call brought. The call, once that
    /// was the last.
    pub(crate) fn hear(&mut self, key: Key) -> Option<Call> {
        let call = self.calls.get_mut(&key).expect("the call is there");
        let stream = call.stream;
        let came = call.coming.pop_front().expect("something came back");
        let last = !stream || matches!(came, Came::Ended(_));
        let done = last.then(|| self.calls.remove(&key)).flatten();
        let opened = self.apps[key.app].as_mut();
        opened
            .expect("a closed app has no calls")
            .app
            .hear(key, came, stream);
        done
    }

    pub(crate) fn due(&mut self, app: usize) {
        self.apps[app].as_mut().expect("it is open").app.due();
    }

    // --- time -------------------------------------------------------------

    /// When something next waits for the clock.
    pub(crate) fn next_due(&self) -> Option<Ms> {
        let net = self.net.next_due().map(|at| at as Ms);
        let apps = self
            .apps
            .iter()
            .flatten()
            .filter_map(|opened| opened.app.wakes_at());
        let sleeping = self.sleeping.first().copied();
        let terminals = self.terminals.wakes_at();
        let alone = net.into_iter().chain(sleeping).chain(terminals);
        alone.chain(apps).min()
    }

    pub(crate) fn pass_to(&mut self, at: Ms) {
        let now = self.now();
        self.net.advance(at.saturating_sub(now).max(0) as u64);
        self.terminals.due(self.now());
        self.heard_net();
        self.sleeping = self.sleeping.split_off(&(self.now() + 1));
        for opened in self.apps.iter_mut().flatten() {
            opened.app.set_now(at);
        }
    }

    /// What happened, a line each.
    pub(crate) fn lines(&self) -> Vec<String> {
        self.in_names(self.story.lines())
    }

    /// The lines as a person reads them: devices and agents by name, and
    /// files by where they are on their device.
    fn in_names(&self, lines: Vec<String>) -> Vec<String> {
        let names = self.names();
        let named = |line: String| {
            let name = |line: String, (id, name): &(String, String)| line.replace(id, name);
            names.iter().fold(line, name)
        };
        lines.into_iter().map(named).collect()
    }

    /// How a call's bytes are written for each device, its profile and its
    /// agents, and what a test calls it.
    fn names(&self) -> Vec<(String, String)> {
        let mut names = Vec::new();
        for (at, device) in self.devices.iter().enumerate() {
            names.push((
                format!("{:?}", device.shell.id.0),
                device.shell.name.clone(),
            ));
            let home = device.shell.home().display().to_string();
            let escaped = home.replace('\\', "\\\\");
            if escaped != home {
                names.push((escaped, "~".to_owned()));
            }
            let rows = self
                .net
                .read_held(at, |store| store.agents().unwrap_or_default());
            for row in rows {
                let workspace = wire::workspace_id(&device.shell.id.0, &row.folder).to_string();
                let folder = row.folder.replace(&home, "~");
                names.push((
                    workspace,
                    format!("workspace({}:{folder})", device.shell.name),
                ));
                // The net writes the start of an agent's id.
                let short = interpret::to_hex(&row.agent.agent[..4]);
                names.push((short, row.name.clone()));
                names.push((format!("{:?}", row.agent.agent), row.name));
            }
            names.push((home, "~".to_owned()));
        }
        names
    }

    /// Says everything that happened, for a test that failed.
    pub(crate) fn tell(&self) {
        /// As many lines as tell how a test came to fail, each as much as a
        /// terminal shows of it.
        const SHOWN: usize = 80;
        const WIDTH: usize = 300;
        let lines = self.lines();
        let from = lines.len().saturating_sub(SHOWN);
        eprintln!("what happened (the last {SHOWN} lines):");
        for line in &lines[from..] {
            eprintln!(" {}", line.chars().take(WIDTH).collect::<String>());
        }
        for hold in self.holds.values() {
            let Hold {
                kind,
                at,
                way,
                caught,
                ..
            } = hold;
            let state = match caught {
                Some(key) if self.calls.contains_key(key) => "held",
                Some(_) => "over",
                None => "not made yet",
            };
            let line = format!("still holding the {way:?} of {kind:?} at {at:?}: {state}");
            eprintln!("{}", self.in_names(vec![line]).concat());
        }
        eprintln!("seed: {}", self.seed);
    }
}

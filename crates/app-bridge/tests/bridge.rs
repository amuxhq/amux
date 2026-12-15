//! The UniFFI bridge as the phone and desktop apps call it, against a desk
//! served in process: the test holds the typed handles, watches the wake
//! descriptor, steps on its own thread the way the app's queue does, and
//! mirrors every delta it hands over.

#![cfg(unix)] // Unix only by nature: the wake descriptor the apps' queue polls

#[path = "desk.rs"]
mod desk;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use app_bridge::{
    AmuxChat, AmuxProfile, AmuxRuntime, EdgeOverrides, ProfileId, StartConfig, Surface,
    agent_name_problem, attachment_limit, command_matches, form_problems, new_agent_pick,
    new_agent_settings, onboarding_next, runtime_start, version,
};
use app_values::{
    AccountBinding, ActOutcome, ActResult, AddMachine, AddProgress, AgentAct, AskAnswer,
    BridgeError, ChatDelta, ChatFrame, CommandOutcome, Draft, Found, HostView, InviteProgress,
    KeysMoved, Lifecycle, OnboardingAnswer, OnboardingState, PageOutcome, PairProgress, PairTarget,
    ProfileView, ReviewChange, ReviewChoice, ReviewOutcome, SettingsChange, SignInAnswer,
    SignInCodeView, StepState, Stepped, WaitingAsk,
};
use net_harness::pairing::YES;
use net_harness::{AgentDecl, FakeKind, HostDecl, Net, Topology};
use node::SourcePolicy;
use node::link_log::LinkTransition;
use provider_fakes::script::{Ask, Question, Step, Tool, ToolClass};
use serde_json::{Value, json};
use ui_state::{AgentKey, Attention};
use ui_view::{
    AddStepState, AskBody, AskCard, ChoiceOutcome, CommandView, DevicePlace, FieldProblem,
    FleetView, FormField, FormFieldKind, FormProblem, FormValue, NewAgentChoices, NewAgentPick,
    Overview, QuestionResponse, ReviewBanner, ReviewPage, ReviewView, Row, SentReviewRef, SetupRun,
    SetupStep,
};
use wire::{AgentNameProblem, ByteKey, Catalogue, OfferedModel};

const PATIENCE: Duration = Duration::from_secs(30);

/// Starts the installation as `runtime_start` does, with the overrides a test
/// chooses, such as serving links on loopback.
fn start(config: &StartConfig, overrides: EdgeOverrides) -> Result<Arc<AmuxRuntime>, String> {
    app_bridge::start(config, overrides, Surface::Ios).map(Arc::new)
}

/// Attaches as `runtime_attach` does, to the daemon answering on a front door
/// the test chooses.
fn attach(front_door: &Path) -> Result<Arc<AmuxRuntime>, String> {
    app_bridge::attach(front_door).map(Arc::new)
}

fn text_step(text: &str) -> Step {
    Step::Text {
        chunks: vec![text.to_owned()],
    }
}

fn topology() -> Topology {
    let steps = vec![
        text_step("turn one"),
        Step::TurnEnd,
        Step::Ask(Ask::Permission(Tool {
            name: None,
            class: ToolClass::Consequential,
            input: None,
            outcome: Default::default(),
            wait_for: None,
        })),
        text_step("ran it"),
        Step::TurnEnd,
        Step::Ask(Ask::Question {
            questions: vec![Question {
                question: "Which suite?".into(),
                header: "Suite".into(),
                options: vec!["unit".into(), "full".into()],
                multi_select: false,
                other: false,
                secret: false,
            }],
        }),
        text_step("answered"),
        Step::TurnEnd,
    ];
    Topology::new()
        .host_decl(HostDecl {
            name: "desk".into(),
            lan: true,
            ..HostDecl::default()
        })
        .agent(
            AgentDecl::new("worker", "desk")
                .kind(FakeKind::Claude)
                .steps(steps)
                .prompt("go"),
        )
}

/// A chat as the phone's model holds it: opened whole, then moved only by
/// the deltas the steps hand over.
struct Mirror {
    keys: Vec<String>,
    /// Each row the deltas handed over, by id, as the latest one left it.
    rows: HashMap<String, Row>,
    frame: Option<ChatFrame>,
    ask: Option<AskCard>,
    overview: Option<Overview>,
    /// The review page open on the chat, as the deltas last carried it.
    review: Option<ReviewPage>,
}

impl Mirror {
    fn opened(opening: &ChatDelta) -> Mirror {
        let mut mirror = Mirror {
            keys: Vec::new(),
            rows: HashMap::new(),
            frame: None,
            ask: None,
            overview: None,
            review: None,
        };
        assert!(
            matches!(opening.keys, Some(KeysMoved::Reload(_))),
            "{opening:?}"
        );
        mirror.apply(opening);
        mirror
    }

    fn apply(&mut self, delta: &ChatDelta) {
        match &delta.keys {
            Some(KeysMoved::Reload(keys)) => {
                self.keys = keys.clone();
            }
            Some(KeysMoved::Splices(splices)) => {
                for splice in splices {
                    let at = splice.after.as_deref().map_or(0, |after| {
                        self.keys
                            .iter()
                            .position(|key| key == after)
                            .expect("after a held row")
                            + 1
                    });
                    assert_eq!(
                        self.keys[at..at + splice.removed.len()],
                        splice.removed[..],
                        "a splice removes the rows after its anchor"
                    );
                    self.keys
                        .splice(at..at + splice.removed.len(), splice.inserted.clone());
                }
            }
            None => {}
        }
        for row in &delta.rows {
            self.rows.insert(row.id.clone(), row.clone());
        }
        if let Some(frame) = &delta.frame {
            self.frame = Some(frame.clone());
        }
        if let Some(ask) = &delta.ask {
            self.ask = ask.card.clone();
        }
        if let Some(overview) = &delta.overview {
            self.overview = Some(overview.clone());
        }
        if let Some(review) = &delta.review {
            self.review = Some(review.clone());
        }
    }
}

/// What the steps handed the app and it has not dealt with yet.
#[derive(Default)]
struct Seen {
    /// The fleets (chat 0) and chats that moved, by their numbers, in the
    /// order the steps handed them over.
    moved: VecDeque<(u64, u64)>,
    /// Each open fleet's view and hosts, as the deltas left them.
    fleets: HashMap<u64, (FleetView, Vec<HostView>)>,
    /// Each open chat, by its fleet's number and its own.
    chats: HashMap<(u64, u64), Mirror>,
    /// The acts' answers, in the order they came.
    answers: VecDeque<(u64, ActResult)>,
    /// The profile list the latest step that carried one handed over.
    profiles: Option<Vec<ProfileView>>,
    /// How the pairings started stand, in the order the steps said so.
    pairing: VecDeque<(u64, PairProgress)>,
    invites: VecDeque<(u64, InviteProgress)>,
}

/// The app's queue: a thread that watches the wake descriptor and steps
/// whenever it is readable, handing each step's [`Stepped`] to the test.
struct Queue {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    stepped: std::sync::mpsc::Receiver<Stepped>,
}

impl Queue {
    fn start(runtime: Arc<AmuxRuntime>) -> Queue {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let (steps, stepped) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            // A bounded wait, to see the test's stop between wakes.
            while !stopping.load(Ordering::SeqCst) {
                match runtime.wait_wake(50) {
                    1 => {
                        if let Some(step) = runtime.step() {
                            let _ = steps.send(step);
                        }
                    }
                    0 => continue,
                    _ => break,
                }
            }
        });
        Queue {
            stop,
            thread: Some(thread),
            stepped,
        }
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The phone's side: the handles, and the queue its loop steps on.
struct Phone {
    runtime: Arc<AmuxRuntime>,
    /// The one profile a fresh installation has, opened.
    profile: Arc<AmuxProfile>,
    fleet: u64,
    id: String,
    seen: RefCell<Seen>,
    queue: Option<Queue>,
    /// The tickets of the acts started and not yet answered.
    tickets: RefCell<HashSet<u64>>,
    dir: tempfile::TempDir,
}

impl Phone {
    fn start() -> Phone {
        let dir = tempfile::tempdir().unwrap();
        let config = StartConfig {
            data_dir: dir.path().join("data").to_string_lossy().into_owned(),
            device_name: "phone".into(),
            log_path: None,
            discovery_scope: String::new(),
            lan: true,
            lan_bind: None,
            relay_tcp: None,
            relay_quic: None,
            relay_root: None,
            telemetry: true,
            auto_reports: false,
        };
        let overrides = EdgeOverrides {
            lan_bind: ([127, 0, 0, 1], 0).into(),
            ..EdgeOverrides::default()
        };
        let runtime = start(&config, overrides).unwrap();
        let queue = Queue::start(Arc::clone(&runtime));
        // The list comes with a step once the registry's watch has caught up.
        let profiles = loop {
            let stepped = queue
                .stepped
                .recv_timeout(PATIENCE)
                .expect("a step hands over the profile list");
            if let Some(profiles) = stepped.profiles {
                break profiles;
            }
        };
        assert_eq!(profiles.len(), 1, "{profiles:?}");
        let id = profiles[0].id.clone();
        let profile = runtime.open_profile(id.clone()).unwrap();
        let fleet = profile.fleet_id();
        let opening = profile.fleet_opening().unwrap();
        let mut seen = Seen::default();
        seen.fleets.insert(
            fleet,
            (
                opening.view.unwrap_or_default(),
                opening.hosts.unwrap_or_default(),
            ),
        );
        Phone {
            runtime,
            profile,
            fleet,
            id,
            seen: RefCell::new(seen),
            queue: Some(queue),
            tickets: RefCell::default(),
            dir,
        }
    }

    /// Opens a profile's fleet as the app does: its opening whole, then
    /// moved by the deltas the steps hand over.
    fn open_profile(&self, id: &str) -> (Arc<AmuxProfile>, u64) {
        let profile = self.runtime.open_profile(id.to_owned()).unwrap();
        let fleet = profile.fleet_id();
        let opening = profile.fleet_opening().unwrap();
        self.seen.borrow_mut().fleets.insert(
            fleet,
            (
                opening.view.unwrap_or_default(),
                opening.hosts.unwrap_or_default(),
            ),
        );
        (profile, fleet)
    }

    /// Opens a chat as the app's model does.
    fn open_chat(
        &self,
        profile: &AmuxProfile,
        agent: AgentKey,
    ) -> Result<Arc<AmuxChat>, BridgeError> {
        let chat = profile.open_chat(agent)?;
        let fleet = profile.fleet_id();
        let id = chat.id();
        let opening = chat.opening()?;
        self.seen
            .borrow_mut()
            .chats
            .insert((fleet, id), Mirror::opened(&opening));
        Ok(chat)
    }

    /// Home's sections as the phone's own fleet's deltas left them.
    fn view(&self) -> FleetView {
        self.seen.borrow().fleets[&self.fleet].0.clone()
    }

    fn hosts(&self, fleet: u64) -> Vec<HostView> {
        self.seen.borrow().fleets[&fleet].1.clone()
    }

    /// An open chat of the phone's own fleet, as the deltas left it.
    fn chat<T>(&self, chat: &AmuxChat, read: impl FnOnce(&Mirror) -> T) -> T {
        read(&self.seen.borrow().chats[&(self.fleet, chat.id())])
    }

    /// Keeps what the queue's steps handed back, waiting for the first
    /// until `deadline`: whether one came. What the phone shows moves only
    /// with a step, so nothing is looked at again before one.
    fn pump(&self, deadline: Instant) -> bool {
        let queue = self.queue.as_ref().expect("stepping");
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(first) = queue.stepped.recv_timeout(left) else {
            return false;
        };
        for stepped in std::iter::once(first).chain(queue.stepped.try_iter()) {
            self.keep(stepped);
        }
        true
    }

    fn keep(&self, stepped: Stepped) {
        let mut seen = self.seen.borrow_mut();
        if let Some(profiles) = stepped.profiles {
            seen.profiles = Some(profiles);
        }
        for moved in stepped.fleets {
            let held = seen
                .fleets
                .get_mut(&moved.fleet)
                .expect("an open fleet moved");
            if let Some(view) = moved.delta.view {
                held.0 = view;
            }
            if let Some(hosts) = moved.delta.hosts {
                held.1 = hosts;
            }
            seen.moved.push_back((moved.fleet, 0));
        }
        for moved in stepped.chats {
            let chat = moved.delta.chat;
            if let Some(mirror) = seen.chats.get_mut(&(moved.fleet, chat)) {
                mirror.apply(&moved.delta);
            }
            seen.moved.push_back((moved.fleet, chat));
        }
        for answer in stepped.answers {
            seen.answers.push_back((answer.ticket, answer.result));
        }
        for moved in stepped.pairing {
            seen.pairing.push_back((moved.ticket, moved.progress));
        }
        for moved in stepped.invites {
            seen.invites.push_back((moved.ticket, moved.progress));
        }
    }

    /// The next thing `next` takes from what the steps handed over.
    fn next<T>(&self, what: &str, next: impl Fn(&mut Seen) -> Option<T>) -> T {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(found) = next(&mut self.seen.borrow_mut()) {
                return found;
            }
            assert!(self.pump(deadline), "never saw {what}");
        }
    }

    /// What the pairing `ticket` names says next.
    fn pairing(&self, ticket: u64) -> PairProgress {
        self.next("the pairing move on", |seen| {
            seen.pairing.pop_front().map(|(of, progress)| {
                assert_eq!(of, ticket, "one pairing at a time");
                progress
            })
        })
    }

    /// Holds on to an act's ticket for [`Phone::result`].
    fn started(&self, ticket: u64) {
        assert_ne!(ticket, 0, "the act did not start");
        assert!(self.tickets.borrow_mut().insert(ticket), "a ticket twice");
    }

    /// The next answer to come of the acts started, whichever ends first.
    fn result(&self) -> ActResult {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let next = self.seen.borrow_mut().answers.pop_front();
            if let Some((ticket, answer)) = next {
                assert!(
                    self.tickets.borrow_mut().remove(&ticket),
                    "an act nobody started"
                );
                return answer;
            }
            assert!(self.pump(deadline), "the act never answered");
        }
    }

    /// The next view of `fleet` that moved (0 for the fleet itself),
    /// within `within`.
    fn redrawn(&self, fleet: u64, within: Duration) -> Option<u64> {
        let deadline = Instant::now() + within;
        loop {
            {
                let mut seen = self.seen.borrow_mut();
                if let Some(at) = seen.moved.iter().position(|(of, _)| *of == fleet) {
                    return seen.moved.remove(at).map(|(_, chat)| chat);
                }
            }
            if !self.pump(deadline) {
                return None;
            }
        }
    }

    /// Keeps what the steps hand over until `check` holds.
    fn until(&self, what: &str, check: impl Fn() -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !check() {
            assert!(self.pump(deadline), "never saw {what}");
        }
    }

    /// The profile list the steps handed over since it was last taken,
    /// waiting for one.
    fn profiles_after_a_wake(&self) -> Vec<ProfileView> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(profiles) = self.seen.borrow_mut().profiles.take() {
                return profiles;
            }
            assert!(self.pump(deadline), "the profile list never moved");
        }
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        drop(self.queue.take());
        self.profile.shutdown();
        self.runtime.stop();
    }
}

/// Waits for the desk to have done `what`. It is a daemon of its own in the
/// test's net, and writing its store wakes nothing on the phone, so the
/// store is looked at again every 20 ms.
fn on_the_desk(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "the desk never had {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Pairs the phone with the desk by the code it shows.
fn pair_desk(phone: &Phone, net: &Net, tokio: &tokio::runtime::Runtime) {
    let code = tokio.block_on(async {
        let mut desk = net.pairer("desk").await.unwrap();
        desk.invite(wire::InviteRequest::default()).await.unwrap()
    });
    let ticket = phone.profile.pair(PairTarget::Link(code.link.clone()));
    assert_eq!(phone.pairing(ticket), PairProgress::Connecting);
    let token = match phone.pairing(ticket) {
        // The code proved the desk: there is no number to compare.
        PairProgress::Compare {
            token,
            device,
            digits: None,
            others,
        } => {
            assert_eq!(others.names, Vec::<String>::new());
            assert_eq!(device.name, "desk");
            token
        }
        other => panic!("expected the desk's name, got {other:?}"),
    };
    phone.started(phone.runtime.answer_ask(
        phone.id.clone(),
        token,
        AskAnswer::Pair { introduce: false },
    ));
    assert_eq!(phone.result(), ActResult::Unit);
    let paired = phone.pairing(ticket);
    let PairProgress::Paired(device) = &paired else {
        panic!("expected the desk paired, got {paired:?}");
    };
    phone.until("the desk among the paired devices", || {
        phone
            .hosts(phone.fleet)
            .iter()
            .any(|host| host.host_id == device.host_id && host.place == DevicePlace::Paired)
    });
}

/// Whether the rows the phone holds say `wanted`; the deltas handed over a
/// row for every id it holds, so it reads none.
fn says(phone: &Phone, chat: &AmuxChat, wanted: &str) -> bool {
    phone.chat(chat, |mirror| {
        mirror.keys.iter().any(|key| {
            let row = mirror
                .rows
                .get(key)
                .unwrap_or_else(|| panic!("no row handed over for {key}"));
            serde_json::to_string(row)
                .expect("row serializes")
                .contains(wanted)
        })
    })
}

fn card(phone: &Phone, chat: &AmuxChat) -> Option<AskCard> {
    phone.chat(chat, |mirror| mirror.ask.clone())
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn the_phone_pairs_opens_a_chat_answers_its_asks_and_pages_through_the_bridge() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let net = tokio.block_on(Net::start(topology())).unwrap();
    let phone = Phone::start();
    assert!(version().starts_with(node::version()));

    pair_desk(&phone, &net, &tokio);
    let desk = net.host("desk").unwrap();

    // The profile that paired it is the one that trusts it.
    phone.started(
        phone
            .runtime
            .trusting_profiles(ByteKey(desk.host_id.as_bytes().to_vec())),
    );
    assert_eq!(phone.result(), ActResult::Strings(vec![phone.id.clone()]));

    // The roster names this phone, and the desk by the desk's own key.
    phone.started(phone.profile.roster());
    let roster = match phone.result() {
        ActResult::Roster(roster) => roster,
        other => panic!("expected Roster, got {other:?}"),
    };
    assert_eq!(roster.identity.name, "phone", "{roster:?}");
    assert_eq!(roster.peers[0].name, "desk", "{roster:?}");
    let identity = tokio
        .block_on(async {
            let mut desk = net.admin("desk").await.unwrap();
            desk.get_device_identity(wire::GetDeviceIdentityRequest {})
                .await
        })
        .unwrap()
        .into_inner()
        .identity
        .unwrap();
    assert_eq!(
        roster.peers[0].fingerprint,
        app_values::fingerprint(&identity.pubkey)
    );

    // Never signed in: the profile lends no bearer.
    let profile = phone.id.clone();
    phone.started(phone.runtime.access_token(profile.clone()));
    assert!(matches!(phone.result(), ActResult::Err(_)));
    // Nor can it ask what an account buys.
    phone.started(phone.runtime.refresh_entitlement(profile.clone()));
    assert!(matches!(phone.result(), ActResult::Err(_)));

    // The profile's host id is the one the desk pinned, and a key said to
    // it reaches the desk, which keeps it for when the phone's links are
    // closed; taking the wish back takes the key.
    phone.started(phone.runtime.host_id(profile.clone()));
    let phone_host = match phone.result() {
        ActResult::Bytes(bytes) => bytes.0,
        other => panic!("expected Bytes, got {other:?}"),
    };
    let kept_on_the_desk = || {
        tokio
            .block_on(
                net.runtime("desk")
                    .unwrap()
                    .read_store(|store| store.trusted_hosts().unwrap()),
            )
            .unwrap()
            .into_iter()
            .find(|row| row.host_id == phone_host)
            .and_then(|row| row.push_key)
    };
    phone.started(
        phone
            .runtime
            .want_notifications(profile.clone(), Some(ByteKey(vec![5; 32]))),
    );
    assert_eq!(phone.result(), ActResult::Unit);
    on_the_desk("the key kept", || kept_on_the_desk() == Some(vec![5; 32]));
    phone.started(phone.runtime.want_notifications(profile.clone(), None));
    assert_eq!(phone.result(), ActResult::Unit);
    on_the_desk("the key forgotten", || kept_on_the_desk().is_none());

    // What the phone's own browser found is handed over whole; one this
    // runtime cannot read is left out.
    phone.runtime.discovered(vec![Found {
        host_id: ByteKey(vec![1, 2, 3]),
        name: "unreadable".into(),
        addrs: vec!["127.0.0.1:1".into()],
        scope: String::new(),
        os: "linux".into(),
    }]);

    // The desk's agent reaches the fleet from this device's own rows.
    let worker = net.agent("worker").unwrap();
    let agent = AgentKey {
        host: worker.host_id.as_bytes().to_vec(),
        agent: worker.id.as_bytes().to_vec(),
    };
    phone.until("the desk's agent", || {
        phone
            .view()
            .sections
            .first()
            .is_some_and(|section| section.rows.len() == 1)
    });
    let card_view = phone.profile.card(agent.clone()).expect("worker card");
    assert_eq!(card_view.name, "worker");
    assert_eq!(card_view.host, "desk");
    let warning = phone
        .profile
        .settle_warning(agent.clone())
        .expect("settle warning");
    assert_eq!(warning.background_jobs, 0, "{warning:?}");
    let hosts = phone.hosts(phone.fleet);
    assert_eq!(hosts[0].place, DevicePlace::ThisDevice, "{hosts:?}");
    assert!(hosts.iter().any(|host| host.name == "desk"), "{hosts:?}");
    phone.started(phone.profile.directories(
        ByteKey(desk.host_id.as_bytes().to_vec()),
        String::new(),
        20,
    ));
    // Answered either way; the desk may not list its repositories.
    let directories = phone.result();
    assert!(
        matches!(directories, ActResult::Directories(_) | ActResult::Err(_)),
        "{directories:?}"
    );

    // Renamed from outside its chat, the card follows.
    let named = |name: &str| {
        phone
            .profile
            .card(agent.clone())
            .is_some_and(|card| card.name == name)
    };
    phone.started(
        phone
            .profile
            .agent_act(agent.clone(), AgentAct::Rename("builder".into())),
    );
    assert_eq!(phone.result(), ActResult::Unit);
    phone.until("the new name", || named("builder"));
    phone.started(
        phone
            .profile
            .agent_act(agent.clone(), AgentAct::Rename("worker".into())),
    );
    assert_eq!(phone.result(), ActResult::Unit);
    phone.until("the name back", || named("worker"));

    // Called from a thread outside the pool, as the app's main thread is.
    phone.runtime.list_sources(None);
    let embedded = phone.runtime.embedded().expect("hosted");
    let id: ProfileId = phone.id.parse().unwrap();
    assert_eq!(embedded.source_policy(id).unwrap(), SourcePolicy::OnDemand);
    assert!(!phone.runtime.source_policy_listed(profile.clone()));
    phone.runtime.list_sources(Some(profile.clone()));
    assert_eq!(embedded.source_policy(id).unwrap(), SourcePolicy::Listed);
    assert!(phone.runtime.source_policy_listed(profile.clone()));

    // A chat: rows by key, a prompt, a permission answered by position.
    let chat = phone.open_chat(&phone.profile, agent.clone()).unwrap();
    // The rows can be on screen before the chat is caught up: the switch to
    // on-demand above may have closed the replica's source, and the one
    // reopened for listed agents serves the held rows as detached until its
    // catch-up lands.
    phone.until("the first turn, caught up", || {
        says(&phone, &chat, "turn one")
            && phone.chat(&chat, |held| {
                held.frame.as_ref().is_some_and(|frame| frame.caught_up)
            })
    });
    let frame = phone.chat(&chat, |held| held.frame.clone().unwrap());
    assert_eq!(frame.name, "worker", "{frame:?}");
    let overview = phone.chat(&chat, |held| held.overview.clone());
    assert!(overview.is_some(), "{overview:?}");
    let before = phone.chat(&chat, |held| held.keys.clone());

    phone.started(chat.send(Draft::words("please run it")));
    let sent = match phone.result() {
        ActResult::SendOutcome(sent) => sent,
        other => panic!("expected SendOutcome, got {other:?}"),
    };
    assert!(!sent.input_id.0.is_empty(), "{sent:?}");
    phone.until("the permission ask", || card(&phone, &chat).is_some());
    let ask = card(&phone, &chat).unwrap();
    let allow = ask
        .choices
        .iter()
        .position(|choice| choice.outcome == ChoiceOutcome::AllowOnce)
        .expect("allow once is offered");
    phone.started(chat.answer(ask.key, allow as u32, String::new()));
    assert_eq!(phone.result(), ActResult::ActOutcome(ActOutcome::Done));
    phone.until("the call to run", || {
        card(&phone, &chat).is_none() && says(&phone, &chat, "ran it")
    });
    // The new rows arrived above the newest the phone held.
    let after = phone.chat(&chat, |held| held.keys.clone());
    assert!(
        after.len() > before.len() && after.starts_with(&before),
        "{before:?} then {after:?}"
    );

    // A question, answered with picks.
    phone.started(chat.send(Draft::words("ask me")));
    let _ = phone.result();
    phone.until("the question", || card(&phone, &chat).is_some());
    let ask = card(&phone, &chat).unwrap();
    assert!(matches!(ask.body, AskBody::Question(_)), "{ask:?}");
    let responses = vec![QuestionResponse {
        picked: vec![1],
        other: None,
        note: String::new(),
    }];
    phone.started(chat.answer_questions(ask.key, responses));
    assert_eq!(phone.result(), ActResult::ActOutcome(ActOutcome::Done));
    phone.until("the answer", || says(&phone, &chat, "answered"));

    // A draft naming one of the client's own commands answers with the
    // command's outcome itself, which is what the phone decodes.
    phone.started(chat.command(Draft::words("/rename")));
    assert_eq!(
        phone.result(),
        ActResult::CommandOutcome(CommandOutcome::AskName)
    );
    chat.shutdown();

    // The same chat as a feed: finished turns folded to their lines, and a
    // turn opened by its id splices its work in under its line.
    let feed = phone.open_chat(&phone.profile, agent.clone()).unwrap();
    let line = "turn-line:2";
    // Every turn folded, the last too: until its end reaches this chat its
    // work is drawn whole, then folds under its line, which would move the
    // rows the comparison below holds still.
    phone.until("the turns' lines", || {
        phone.chat(&feed, |held| {
            [line, "turn-line:3"]
                .iter()
                .all(|wanted| held.keys.iter().any(|key| key == wanted))
        })
    });
    let folded = phone.chat(&feed, |held| held.keys.clone());
    feed.toggle_turn(2);
    phone.until("the turn's work under its line", || {
        phone.chat(&feed, |held| held.keys.len() > folded.len())
    });
    let opened = phone.chat(&feed, |held| held.keys.clone());
    let at = opened.iter().position(|key| key == line).unwrap();
    assert_eq!(opened[..=at], folded[..=at], "nothing above the line moved");
    assert_eq!(
        opened[opened.len() - (folded.len() - at - 1)..],
        folded[at + 1..],
        "the answer and what follows stay below"
    );
    feed.shutdown();

    // A live agent's session stays with the fleet once its chat closes; an
    // exited one's goes, and a chat opened on it again holds its history
    // whole: nothing older is left to page in.
    phone.started(phone.profile.agent_act(agent.clone(), AgentAct::Close));
    assert_eq!(phone.result(), ActResult::Unit);
    phone.until("the agent exited", || {
        phone
            .profile
            .card(agent.clone())
            .is_some_and(|card| card.attention == Attention::Exited)
    });
    let chat = phone.open_chat(&phone.profile, agent.clone()).unwrap();
    // The opening holds only what was buffered when it was taken: the rows
    // can still be on their way, in a delta after it.
    phone.until("the history, caught up", || {
        says(&phone, &chat, "turn one")
            && phone.chat(&chat, |held| {
                held.frame.as_ref().is_some_and(|frame| frame.caught_up)
            })
    });
    assert!(!phone.chat(&chat, |held| held.frame.as_ref().unwrap().has_older));
    phone.started(chat.page_older());
    assert_eq!(
        phone.result(),
        ActResult::PageOutcome(PageOutcome::Arrived(0))
    );

    // A dump carries the fleet and the open chat.
    phone.started(phone.profile.dump("asked for in a test".into()));
    let bundle = match phone.result() {
        ActResult::Text(path) => std::path::PathBuf::from(path),
        other => panic!("expected dump path, got {other:?}"),
    };
    assert!(bundle.join("client/fleet/state.txt").is_file());
    assert!(bundle.join("client/sessions").is_dir());

    chat.shutdown();
    drop(phone);
    tokio.block_on(net.shutdown()).unwrap();
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn nothing_closed_is_handed_over_while_its_acts_are_in_flight() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let net = tokio.block_on(Net::start(topology())).unwrap();
    let phone = Phone::start();
    pair_desk(&phone, &net, &tokio);
    let worker = net.agent("worker").unwrap();
    let agent = AgentKey {
        host: worker.host_id.as_bytes().to_vec(),
        agent: worker.id.as_bytes().to_vec(),
    };
    phone.until("the desk's agent", || {
        phone
            .view()
            .sections
            .first()
            .is_some_and(|section| section.rows.len() == 1)
    });

    // A second handle on the same profile, the one to close, redrawn under
    // a number of its own; the phone's first handle watches the same moves.
    let (closing, closing_fleet) = phone.open_profile(&phone.id);
    assert_ne!(closing_fleet, phone.fleet);
    let chat = phone.open_chat(&closing, agent.clone()).unwrap();
    let watching = phone.open_chat(&phone.profile, agent.clone()).unwrap();

    // With the agent frozen, a send waits on it for seconds, holding the
    // chat past its close.
    net.freeze("worker").unwrap();
    phone.started(chat.send(Draft::words("are you there")));
    settle(&phone, closing_fleet);
    chat.shutdown();
    rename(&phone, &agent, &watching, "renamed");
    // The fleet moved too, and may be handed over; the chat may not.
    while let Some(moved) = phone.redrawn(closing_fleet, Duration::from_secs(1)) {
        assert_eq!(moved, 0, "a closed chat was handed over");
    }

    // And a stop waits on it too, holding the fleet past its close.
    phone.started(closing.agent_act(agent.clone(), AgentAct::Close));
    settle(&phone, closing_fleet);
    closing.shutdown();
    assert!(
        phone.seen.borrow().answers.is_empty(),
        "the acts are still in flight"
    );
    rename(&phone, &agent, &watching, "worker");
    assert_eq!(
        phone.redrawn(closing_fleet, Duration::from_secs(1)),
        None,
        "a closed profile was handed over"
    );

    // The acts are still answered once the agent answers.
    net.thaw("worker").unwrap();
    let _ = phone.result();
    let _ = phone.result();
    watching.shutdown();
    drop(phone);
    tokio.block_on(net.shutdown()).unwrap();
}

/// Keeps what moved in a fleet until nothing has for half a second.
fn settle(phone: &Phone, fleet: u64) {
    while phone.redrawn(fleet, Duration::from_millis(500)).is_some() {}
}

/// Renames the agent from the phone's own handle and waits until its fleet
/// and its open chat both show the name.
fn rename(phone: &Phone, agent: &AgentKey, chat: &AmuxChat, name: &str) {
    phone.started(
        phone
            .profile
            .agent_act(agent.clone(), AgentAct::Rename(name.to_owned())),
    );
    assert_eq!(phone.result(), ActResult::Unit);
    phone.until("the chat renamed", || {
        phone.chat(chat, |held| {
            held.frame.as_ref().is_some_and(|frame| frame.name == name)
        })
    });
    phone.until("the fleet renamed", || {
        phone
            .profile
            .card(agent.clone())
            .is_some_and(|card| card.name == name)
    });
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn the_profile_registry_through_the_bridge() {
    let phone = Phone::start();
    let my_id = phone.id.clone();
    phone.started(phone.runtime.create_profile());
    let created = match phone.result() {
        ActResult::Profile(profile) => profile,
        other => panic!("expected Profile, got {other:?}"),
    };
    assert!(
        phone.seen.borrow().profiles.is_some(),
        "the list the act left comes no later than its answer"
    );
    let other_id = created.id.clone();
    assert_eq!(
        created.account.binding,
        AccountBinding::Unbound,
        "{created:?}"
    );
    assert_eq!(created.subject, "", "{created:?}");
    let profiles = phone.profiles_after_a_wake();
    assert_eq!(profiles.len(), 2, "{profiles:?}");
    assert_eq!(profiles[0].id, phone.id, "oldest first");

    // Each profile has its own identity and its own source policy.
    let (opened, theirs_fleet) = phone.open_profile(&other_id);
    let (mine, theirs) = (phone.hosts(phone.fleet), phone.hosts(theirs_fleet));
    assert_ne!(mine[0].host_id, theirs[0].host_id, "{mine:?} {theirs:?}");
    phone.runtime.list_sources(Some(my_id.clone()));
    assert!(!phone.runtime.source_policy_listed(other_id.clone()));
    assert!(phone.runtime.source_policy_listed(my_id.clone()));
    opened.shutdown();

    phone.started(phone.runtime.delete_profile(other_id));
    assert_eq!(phone.result(), ActResult::Unit);
    let profiles = phone.profiles_after_a_wake();
    assert_eq!(profiles.len(), 1, "{profiles:?}");
    // The installation keeps at least one.
    phone.started(phone.runtime.delete_profile(my_id));
    assert!(matches!(phone.result(), ActResult::Err(_)));
    // Nobody trusts a host nobody paired.
    phone.started(phone.runtime.trusting_profiles(ByteKey(vec![7; 16])));
    assert_eq!(phone.result(), ActResult::Strings(Vec::new()));
    // A profile id that does not parse is refused.
    phone.started(phone.runtime.sign_out("not a profile".into()));
    assert!(matches!(phone.result(), ActResult::Err(_)));
}

/// Answering an offer of an account no machine made is a refusal, not a
/// machine out of reach: only an offerer that cannot be reached is said
/// apart, since the person's next step is on that machine.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn answering_an_offer_nobody_made_is_refused_through_the_bridge() {
    let phone = Phone::start();
    for accept in [true, false] {
        phone.started(phone.profile.answer_sign_in_offer(SignInAnswer {
            host_id: ByteKey(vec![7u8; 16]),
            accept,
        }));
        let answered = phone.result();
        assert!(
            matches!(answered, ActResult::Err(_)),
            "accept {accept}: {answered:?}"
        );
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn a_suspending_input_checkpoints_every_profile_before_it_returns() {
    let phone = Phone::start();
    let ring = phone
        .dir
        .path()
        .join("data")
        .join(node::PROFILES)
        .join(&phone.id)
        .join(node::CORE_RING);
    // Each ring segment is headed by the checkpoint it starts at; the
    // start wrote the first.
    let checkpoints = |ring: &Path| {
        std::fs::read_dir(ring)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|entry| entry.file_name().to_string_lossy().ends_with(".checkpoint"))
                    .count()
            })
            .unwrap_or(0)
    };
    let before = checkpoints(&ring);
    phone.runtime.feed(Lifecycle::Suspending).unwrap();
    assert!(
        checkpoints(&ring) > before,
        "no new segment headed by a checkpoint in {}",
        ring.display()
    );
    phone.runtime.feed(Lifecycle::Foreground).unwrap();
    phone.runtime.feed(Lifecycle::Suspending).unwrap();
    phone.runtime.feed(Lifecycle::Woken).unwrap();
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn network_changed_rebinds_the_link_socket_and_tells_every_path_machine() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let net = tokio.block_on(Net::start(topology())).unwrap();
    let phone = Phone::start();
    pair_desk(&phone, &net, &tokio);
    let profile: ProfileId = phone.id.parse().unwrap();
    let embedded = phone.runtime.embedded().expect("hosted");
    let host = node::HostId::from_slice(&embedded.host_id(profile).unwrap()).unwrap();
    assert_eq!(net_harness::link_log::rebinds(host), vec![]);
    // The pairing's link to the desk is up at the phone. The transport
    // writes the link log without waking the phone's queue, so it is read
    // again every 20 ms.
    let desk = net.host("desk").unwrap().host_id;
    let deadline = Instant::now() + PATIENCE;
    while !net_harness::link_log::captured(host)
        .iter()
        .any(|event| event.peer == desk && event.event == LinkTransition::Up)
    {
        assert!(
            Instant::now() < deadline,
            "the phone's link to the desk never came up"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    phone.runtime.feed(Lifecycle::NetworkChanged).unwrap();

    // The feed returns once every profile was told, and the link log says
    // what it did: the phone's own socket bound afresh, and the desk's
    // path machine told.
    let rebinds = net_harness::link_log::rebinds(host);
    println!("the phone's link log after the change: {rebinds:?}");
    let [rebind] = rebinds[..] else {
        panic!("one rebind line, not {rebinds:?}");
    };
    assert!(rebind.rebound, "{rebind:?}");
    assert!(rebind.machines_told >= 1, "{rebind:?}");
    // Put away, the phone lets go of its link; back at the front, it binds
    // its socket afresh and dials the desk again.
    let ups = || {
        net_harness::link_log::captured(host)
            .iter()
            .filter(|event| event.peer == desk && event.event == LinkTransition::Up)
            .count()
    };
    let before = ups();
    phone.runtime.feed(Lifecycle::Suspending).unwrap();
    phone.runtime.feed(Lifecycle::Foreground).unwrap();
    assert_eq!(net_harness::link_log::rebinds(host).len(), 2);
    let deadline = Instant::now() + PATIENCE;
    while ups() == before {
        assert!(
            Instant::now() < deadline,
            "the phone never linked the desk again"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(phone);
    tokio.block_on(net.shutdown()).unwrap();
}

/// What the loop's shape promises: the cores step on the app's queue and
/// nowhere else.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn the_cores_step_only_on_the_queue_that_steps() {
    let dir = tempfile::tempdir().unwrap();
    let config = StartConfig {
        data_dir: dir.path().join("data").to_string_lossy().into_owned(),
        device_name: "phone".into(),
        log_path: None,
        discovery_scope: String::new(),
        lan: false,
        lan_bind: None,
        relay_tcp: None,
        relay_quic: None,
        relay_root: None,
        telemetry: false,
        auto_reports: false,
    };
    let runtime = runtime_start(config).expect("start runtime");
    let queue = std::thread::current().id();
    // Stepped until the profile list came and nothing waits, the descriptor
    // reads quiet.
    let deadline = Instant::now() + PATIENCE;
    let mut profiles: Option<Vec<ProfileView>> = None;
    loop {
        let stepped = runtime.step().expect("live");
        if stepped.profiles.is_some() {
            profiles = stepped.profiles;
        }
        let quiet = runtime.wait_wake(200) == 0;
        if quiet && profiles.is_some() {
            break;
        }
        assert!(Instant::now() < deadline, "the runtime never went quiet");
    }
    let profile: ProfileId = profiles.unwrap()[0].id.parse().unwrap();

    // Another thread posts work onto the profile's core and waits on it.
    let (stepped_on, stepped) = std::sync::mpsc::channel();
    let embedded = runtime.embedded().expect("hosted");
    let handle = runtime.handle().expect("live handle");
    let poster = std::thread::spawn(move || {
        handle.spawn(async move {
            let ran_on = embedded
                .between_steps(profile, || std::thread::current().id())
                .await;
            let _ = stepped_on.send(ran_on);
        });
    });
    // With nobody stepping, the core does nothing, and the descriptor says
    // something waits for it.
    assert_eq!(runtime.wait_wake(5_000), 1, "nothing woke");
    // What must not happen has no wake to wait on: a while is given for it.
    std::thread::sleep(Duration::from_millis(300));
    assert!(stepped.try_recv().is_err(), "the core stepped by itself");
    // A step on this thread drains it, and the work ran here.
    let deadline = Instant::now() + PATIENCE;
    let ran_on = loop {
        let _ = runtime.step();
        if let Ok(ran_on) = stepped.recv_timeout(Duration::from_millis(100)) {
            break ran_on;
        }
        assert!(Instant::now() < deadline, "the step never drained it");
    };
    assert_eq!(ran_on.unwrap(), queue);
    poster.join().unwrap();
    runtime.stop();
}

/// A stop is a clean shutdown every time, not only when the profile-list
/// watch happens to have let go of the installation first: the generation
/// file says so, and the next start would otherwise read a crash.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn every_stop_leaves_the_installation_marked_clean() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let config = StartConfig {
        data_dir: data_dir.to_string_lossy().into_owned(),
        device_name: "phone".into(),
        log_path: None,
        discovery_scope: String::new(),
        lan: false,
        lan_bind: None,
        relay_tcp: None,
        relay_quic: None,
        relay_root: None,
        telemetry: false,
        auto_reports: false,
    };
    for run in 1..=10 {
        let runtime =
            runtime_start(config.clone()).unwrap_or_else(|error| panic!("run {run}: {error}"));
        runtime.stop();
        let generation: Value =
            serde_json::from_slice(&std::fs::read(data_dir.join("generation")).unwrap()).unwrap();
        assert_eq!(
            generation["clean"],
            json!(true),
            "run {run} left {generation}"
        );
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn the_review_page_moves_with_the_chats_deltas_through_the_bridge() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let net = tokio.block_on(Net::start(topology())).unwrap();
    let phone = Phone::start();
    pair_desk(&phone, &net, &tokio);
    let worker = net.agent("worker").unwrap();
    let agent = AgentKey {
        host: worker.host_id.as_bytes().to_vec(),
        agent: worker.id.as_bytes().to_vec(),
    };
    phone.until("the desk's agent", || {
        phone
            .view()
            .sections
            .first()
            .is_some_and(|section| section.rows.len() == 1)
    });

    // Opening a chat for an unknown agent is refused cleanly.
    let nobody = AgentKey {
        host: vec![1],
        agent: vec![2],
    };
    let error = phone
        .open_chat(&phone.profile, nobody)
        .err()
        .expect("unknown agent refused");
    assert!(error.to_string().contains("no agent"), "{error}");

    let chat = phone.open_chat(&phone.profile, agent).unwrap();
    phone.until("the chat's frame", || {
        phone.chat(&chat, |mirror| mirror.frame.is_some())
    });
    assert!(
        phone.chat(&chat, |mirror| mirror
            .frame
            .as_ref()
            .unwrap()
            .review_chip
            .is_none()),
        "the row has no review"
    );
    assert_eq!(chat.review_page(), None);
    // With no page open there is nothing to fetch or to draw.
    phone.started(chat.review_files(Vec::new()));
    assert!(matches!(
        phone.result(),
        ActResult::ReviewOutcome(ReviewOutcome::Failed(_))
    ));
    assert_eq!(chat.review_anchor(0, 0), None);

    // The agent works in no repository: the page says so, from the chat's
    // deltas, and before the open's answer.
    phone.started(chat.open_review(None, false));
    assert_eq!(
        phone.result(),
        ActResult::ReviewOutcome(ReviewOutcome::Unavailable)
    );
    let page = phone.chat(&chat, |mirror| mirror.review.clone().unwrap());
    assert_eq!(page.banners, vec![ReviewBanner::NotARepository], "{page:?}");
    assert!(!page.opening);
    assert_eq!(chat.review_page().as_ref(), Some(&page));
    assert_eq!(chat.review_anchor(0, 3), None);
    chat.choose_in_review(ReviewChoice::View(ReviewView::All));
    let comment = ReviewChange::Comment {
        anchor: ui_view::ReviewAnchor {
            commit: "4f2a".into(),
            path: "notes.md".into(),
            start: 1,
            end: 1,
        },
        text: "Nowhere to keep this.".into(),
    };
    phone.started(chat.edit_review(vec![comment]));
    assert!(matches!(
        phone.result(),
        ActResult::ReviewOutcome(ReviewOutcome::Failed(_))
    ));

    // A sent review's round opens apart from the page; an agent with no
    // review holds no round, so the chip shows its text.
    phone.started(chat.review_round(SentReviewRef {
        review_id: ByteKey(vec![1, 2]),
        round: 1,
        input_id: ByteKey(vec![3]),
    }));
    assert_eq!(phone.result(), ActResult::ReviewPage(None));
    assert_eq!(
        phone.chat(&chat, |mirror| mirror.review.clone()),
        Some(page),
        "the open page did not move"
    );

    // A send with the review sends nothing when there is none to read.
    phone.started(chat.send_with_review(Draft::words("see the review")));
    assert!(matches!(phone.result(), ActResult::Err(_)));
    assert!(phone.chat(&chat, |mirror| {
        mirror.frame.as_ref().unwrap().underway.is_empty()
    }));

    chat.close_review();
    assert_eq!(chat.review_page(), None);
    chat.shutdown();
    drop(phone);
    tokio.block_on(net.shutdown()).unwrap();
}

#[test]
fn a_name_field_hears_the_hosts_rule_while_it_is_typed() {
    assert_eq!(agent_name_problem("fix-login".into()), None);
    assert_eq!(
        agent_name_problem("fix login".into()),
        Some(AgentNameProblem::Characters)
    );
    assert_eq!(
        agent_name_problem(String::new()),
        Some(AgentNameProblem::Empty)
    );
}

#[test]
fn a_new_agents_settings_and_picks_come_from_the_shared_view() {
    let catalogue = Catalogue {
        models: vec![
            OfferedModel {
                value: "astra".into(),
                display_name: "Astra".into(),
                description: String::new(),
                efforts: vec!["low".into(), "high".into()],
                default_effort: Some("low".into()),
                ..Default::default()
            },
            OfferedModel {
                value: "sol".into(),
                display_name: String::new(),
                description: String::new(),
                efforts: vec!["low".into(), "medium".into()],
                default_effort: Some("medium".into()),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let chosen = NewAgentChoices {
        model: Some("astra".into()),
        effort: Some("high".into()),
        permission: None,
        mode: None,
    };
    let view = new_agent_settings(catalogue.clone(), chosen.clone());
    assert_eq!(view.models[1].display_name, "sol");
    assert!(view.changeable.effort);
    let next = new_agent_pick(catalogue, chosen, NewAgentPick::Model(Some("sol".into())));
    assert_eq!(next.model.as_deref(), Some("sol"));
    assert_eq!(
        next.effort, None,
        "another model: its effort is not the person's pick"
    );
}

#[test]
fn a_forms_problems_come_from_the_shared_view() {
    let fields = vec![
        FormField {
            name: "title".into(),
            title: "Title".into(),
            description: String::new(),
            required: true,
            kind: FormFieldKind::Text {
                min_length: None,
                max_length: None,
            },
            initial: FormValue::Text(String::new()),
        },
        FormField {
            name: "estimate".into(),
            title: "Estimate".into(),
            description: String::new(),
            required: false,
            kind: FormFieldKind::Number {
                integer: true,
                minimum: Some(1.0),
                maximum: None,
            },
            initial: FormValue::Text(String::new()),
        },
        FormField {
            name: "urgent".into(),
            title: "Urgent".into(),
            description: String::new(),
            required: true,
            kind: FormFieldKind::Toggle,
            initial: FormValue::Toggle(false),
        },
    ];
    assert_eq!(
        form_problems(
            fields.clone(),
            vec![FormValue::Text(" ".into()), FormValue::Text("2.5".into())],
        ),
        vec![
            FormProblem {
                field: 0,
                problem: FieldProblem::Required,
            },
            FormProblem {
                field: 1,
                problem: FieldProblem::NotWholeNumber,
            },
        ],
        "an untouched required toggle is answered, off"
    );
    assert_eq!(
        form_problems(
            fields,
            vec![
                FormValue::Text("Flake".into()),
                FormValue::Text("3".into()),
                FormValue::Toggle(true),
            ],
        ),
        Vec::new()
    );
}

#[test]
fn the_composers_rules_come_from_the_shared_view() {
    let commands = vec![
        CommandView {
            name: "compact".into(),
            description: String::new(),
            argument_hint: String::new(),
            source: String::new(),
            sigil: "/".into(),
            anywhere: false,
        },
        CommandView {
            name: "autopilot".into(),
            description: String::new(),
            argument_hint: String::new(),
            source: String::new(),
            sigil: "$".into(),
            anywhere: true,
        },
    ];
    let matches = command_matches(commands, "please use $auto".into());
    assert_eq!(matches[0].command.name, "autopilot");
    assert_eq!(matches[0].picked, "please use $autopilot ");
    assert_eq!(attachment_limit(), wire::ATTACHMENT_SIZE_LIMIT as u64);
}

/// An attached daemon restarts under the app (an update, a stop and a
/// start); the profile list keeps following it afterwards.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn an_attached_app_hears_the_profile_list_again_after_the_daemon_restarts() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    // A real daemon process, whose exit drops the app's connection as an
    // update or a stop does.
    let topology = Topology::new().host_decl(HostDecl {
        name: "desk".into(),
        process: true,
        ..HostDecl::default()
    });
    let mut net = tokio
        .block_on(Net::start_with(
            topology,
            net_harness::NetOptions {
                clock: net_harness::ClockMode::Wall,
                ..net_harness::NetOptions::default()
            },
        ))
        .unwrap();
    let door = net.host("desk").unwrap().front_door.clone();
    let runtime = attach(&door).unwrap();
    let queue = Queue::start(Arc::clone(&runtime));
    let listed = |queue: &Queue, count: usize| {
        let deadline = Instant::now() + PATIENCE;
        loop {
            assert!(
                Instant::now() < deadline,
                "the app never heard {count} profiles"
            );
            if let Ok(stepped) = queue.stepped.recv_timeout(Duration::from_millis(200))
                && stepped
                    .profiles
                    .as_ref()
                    .is_some_and(|listed| listed.len() == count)
            {
                return;
            }
        }
    };
    listed(&queue, 1);

    tokio.block_on(net.stop_daemon("desk")).unwrap();
    tokio.block_on(net.restart_daemon("desk")).unwrap();
    // Made by another client once the daemon is back, so only a stream
    // opened again after the restart can tell the app.
    tokio.block_on(async {
        let other = client::Installation::connect(&door, Surface::Terminal)
            .await
            .unwrap();
        other
            .create_profile(wire::CreateProfileRequest { label: None })
            .await
            .unwrap();
    });
    listed(&queue, 2);

    drop(queue);
    runtime.stop();
    tokio.block_on(net.shutdown()).unwrap();
}

/// A code on show is shown again once a restarted daemon is back, as another
/// code: the one before died with the daemon that made it.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn an_attached_app_shows_a_new_code_after_the_daemon_restarts() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let topology = Topology::new().host_decl(HostDecl {
        name: "desk".into(),
        process: true,
        ..HostDecl::default()
    });
    let mut net = tokio
        .block_on(Net::start_with(
            topology,
            net_harness::NetOptions {
                clock: net_harness::ClockMode::Wall,
                ..net_harness::NetOptions::default()
            },
        ))
        .unwrap();
    let door = net.host("desk").unwrap().front_door.clone();
    let runtime = attach(&door).unwrap();
    let queue = Queue::start(Arc::clone(&runtime));
    let id = net.host("desk").unwrap().profile.to_string();
    let profile = runtime.open_profile(id).unwrap();
    let fleet = profile.fleet_id();
    let mut kept = Kept::default();
    let ticket = profile.show_code(true);
    let first = kept.code(&queue, fleet, ticket);

    tokio.block_on(net.stop_daemon("desk")).unwrap();
    tokio.block_on(net.restart_daemon("desk")).unwrap();
    let second = kept.code(&queue, fleet, ticket);
    assert_ne!(first, second);

    drop(queue);
    profile.shutdown();
    runtime.stop();
    tokio.block_on(net.shutdown()).unwrap();
}

/// The Mac app and a person at another computer pair by a number: an ask
/// from either side shows on the other, the app answers through the daemon,
/// and a device it ignores leaves the list and asks nothing more.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn an_attached_app_asks_answers_and_ignores() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let nearby = |name: &str| HostDecl {
        name: name.into(),
        lan: true,
        discovery: true,
        scope: Some("home".into()),
        ..HostDecl::default()
    };
    let topology = Topology::new()
        .host_decl(nearby("desk"))
        .host_decl(nearby("laptop"))
        .host_decl(nearby("stranger"));
    let net = tokio.block_on(Net::start(topology)).unwrap();
    let door = net.host("desk").unwrap().front_door.clone();
    let runtime = attach(&door).unwrap();
    let queue = Queue::start(Arc::clone(&runtime));
    let id = net.host("desk").unwrap().profile.to_string();
    let profile = runtime.open_profile(id.clone()).unwrap();
    let fleet = profile.fleet_id();
    let mut kept = Kept::default();
    let key = |name: &str| ByteKey(net.host(name).unwrap().host_id.as_bytes().to_vec());
    let listed = |kept: &mut Kept, name: &str, place: DevicePlace| {
        kept.until(&queue, fleet, "the device listed", |_| {
            let opening = profile.fleet_opening().ok()?;
            let hosts = opening.hosts.unwrap_or_default();
            let host = hosts.iter().find(|host| host.name == name)?;
            (host.place == place).then_some(())
        });
    };
    for name in ["laptop", "stranger"] {
        listed(&mut kept, name, DevicePlace::Ready);
    }

    // The app asks, and the laptop's person says yes too.
    let mut laptop = tokio.block_on(net.pairer("laptop")).unwrap();
    let ticket = profile.pair(PairTarget::Device(key("laptop")));
    let (token, digits) = kept.until(&queue, fleet, "a number", |kept| {
        kept.pairing.iter().find_map(|progress| match progress {
            PairProgress::Compare {
                token,
                digits: Some(digits),
                ..
            } => Some((token.clone(), digits.clone())),
            _ => None,
        })
    });
    let asked = tokio.block_on(laptop.asked()).unwrap();
    assert_eq!(digits, ui_view::pairing_digits(asked.number));
    let yes = runtime.answer_ask(id.clone(), token, AskAnswer::Pair { introduce: false });
    tokio.block_on(laptop.answer(&asked.token, YES)).unwrap();
    assert_eq!(kept.answer(&queue, fleet, yes), ActResult::Unit);
    kept.until(&queue, fleet, "the laptop paired", |kept| {
        let paired = |progress: &PairProgress| matches!(progress, PairProgress::Paired(_));
        kept.pairing.iter().any(paired).then_some(())
    });
    listed(&mut kept, "laptop", DevicePlace::Paired);
    profile.stop_pairing(ticket);

    // The stranger asks, and is ignored from the ask itself.
    let mut stranger = tokio.block_on(net.pairer("stranger")).unwrap();
    let desk = wire::ask_to_pair_request::Of::HostId(key("desk").0);
    let mut asking = tokio.block_on(stranger.ask(desk)).unwrap();
    tokio.block_on(asking.compare()).unwrap();
    let ask = kept.until(&queue, fleet, "the stranger's ask", |kept| {
        kept.asks
            .iter()
            .find(|ask| ask.device.name == "stranger")
            .cloned()
    });
    assert_eq!(ask.profile, id);
    // Saying yes would pair it with the laptop too.
    assert_eq!(ask.others.names, ["laptop"]);
    let ignore = runtime.answer_ask(id, ask.token, AskAnswer::Ignore);
    assert_eq!(kept.answer(&queue, fleet, ignore), ActResult::Unit);
    tokio.block_on(asking.paired()).expect_err("it was ignored");
    kept.until(&queue, fleet, "the ask gone", |kept| {
        kept.asks.is_empty().then_some(())
    });
    listed(&mut kept, "stranger", DevicePlace::Ignored);

    drop(queue);
    profile.shutdown();
    runtime.stop();
    tokio.block_on(net.shutdown()).unwrap();
}

/// A desktop app attaches to the daemon on its machine instead of hosting
/// an installation: the daemon's profiles arrive with the first step, a
/// profile's fleet opens with the daemon's agents, and a call only an
/// installation hosted here could answer says so instead of failing
/// silently.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn an_attached_app_lists_the_daemons_profiles_and_the_agents_of_one() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let net = tokio.block_on(Net::start(topology())).unwrap();
    let door = net.host("desk").unwrap().front_door.clone();
    let runtime = attach(&door).unwrap();
    let queue = Queue::start(Arc::clone(&runtime));
    let profiles = loop {
        let stepped = queue
            .stepped
            .recv_timeout(PATIENCE)
            .expect("a step hands over the profile list");
        if let Some(profiles) = stepped.profiles {
            break profiles;
        }
    };
    assert_eq!(profiles.len(), 1, "{profiles:?}");
    let desk_profile = net.host("desk").unwrap().profile.to_string();
    assert_eq!(profiles[0].id, desk_profile);
    assert_eq!(profiles[0].account.binding, AccountBinding::Unbound);

    let profile = runtime.open_profile(desk_profile).unwrap();
    let fleet = profile.fleet_id();
    let mut shown = serde_json::to_string(&profile.fleet_opening().unwrap()).unwrap();
    let deadline = Instant::now() + PATIENCE;
    while !shown.contains("worker") {
        assert!(
            Instant::now() < deadline,
            "the fleet never showed the worker: {shown}"
        );
        if let Ok(stepped) = queue.stepped.recv_timeout(Duration::from_millis(200)) {
            for moved in stepped.fleets {
                if moved.fleet == fleet {
                    shown = serde_json::to_string(&moved.delta).unwrap();
                }
            }
        }
    }

    // An attached app's device calls reach the daemon it attached to.
    let ticket = profile.roster();
    let answer = loop {
        let stepped = queue
            .stepped
            .recv_timeout(PATIENCE)
            .expect("an answer comes with a step");
        if let Some(answer) = stepped
            .answers
            .into_iter()
            .find(|answer| answer.ticket == ticket)
        {
            break answer.result;
        }
    };
    let ActResult::Roster(roster) = answer else {
        panic!("{answer:?}");
    };
    assert_eq!(roster.identity.name, "desk");
    assert!(roster.peers.is_empty(), "{roster:?}");

    drop(queue);
    profile.shutdown();
    runtime.stop();
    tokio.block_on(net.shutdown()).unwrap();
}

/// An app attached to the daemon, as the Mac's is, unpairs a device there:
/// the call goes to the daemon like any other client's, and the device
/// leaves the list.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn an_attached_app_unpairs_a_device() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let topology = Topology::new()
        .host("desk")
        .host("laptop")
        .link("desk", "laptop");
    let net = tokio.block_on(Net::start(topology)).unwrap();
    let desk = net.host("desk").unwrap();
    let laptop = net.host("laptop").unwrap().host_id.as_bytes().to_vec();
    let runtime = attach(&desk.front_door).unwrap();
    let queue = Queue::start(Arc::clone(&runtime));
    let profile = runtime.open_profile(desk.profile.to_string()).unwrap();
    let places = || -> Vec<(String, DevicePlace)> {
        let hosts = profile.fleet_opening().unwrap().hosts.unwrap();
        hosts
            .into_iter()
            .map(|host| (host.name, host.place))
            .collect()
    };
    let deadline = Instant::now() + PATIENCE;
    let until = |places: &dyn Fn() -> Vec<(String, DevicePlace)>, paired: bool| {
        while places().contains(&("laptop".to_owned(), DevicePlace::Paired)) != paired {
            assert!(Instant::now() < deadline, "{:?}", places());
            let _ = queue.stepped.recv_timeout(Duration::from_millis(100));
        }
    };
    until(&places, true);
    let ticket = profile.unpair(ByteKey(laptop), false);
    let answer = loop {
        let stepped = queue
            .stepped
            .recv_timeout(PATIENCE)
            .expect("an answer comes with a step");
        let answered = stepped.answers.into_iter();
        if let Some(answer) = answered.into_iter().find(|answer| answer.ticket == ticket) {
            break answer.result;
        }
    };
    assert!(matches!(answer, ActResult::Unit), "{answer:?}");
    until(&places, false);

    drop(queue);
    profile.shutdown();
    runtime.stop();
    tokio.block_on(net.shutdown()).unwrap();
}

/// An app attached to the daemon adds a machine SSH reaches: every step is
/// handed over as it is done, and the machine is paired at the end. One that
/// SSH cannot reach ends with why.
#[cfg(not(windows))] // out of scope on Windows: SSH with a Windows machine at the far end
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn an_attached_app_adds_a_machine_over_ssh() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let net = tokio
        .block_on(Net::start(Topology::new().host("desk").host("nova")))
        .unwrap();
    let desk = net.host("desk").unwrap();
    let runtime = attach(&desk.front_door).unwrap();
    let queue = Queue::start(Arc::clone(&runtime));
    let profile = runtime.open_profile(desk.profile.to_string()).unwrap();
    let add = |target: String| {
        let ticket = profile.add_over_ssh(AddMachine {
            target,
            user: "ada".into(),
            name: "attic".into(),
            introduce: true,
            account: None,
            start_at_boot: true,
        });
        let deadline = Instant::now() + PATIENCE;
        loop {
            assert!(Instant::now() < deadline, "the add never ended");
            let Ok(stepped) = queue.stepped.recv_timeout(Duration::from_millis(200)) else {
                continue;
            };
            for moved in stepped.adding {
                assert_eq!(moved.ticket, ticket, "one machine at a time");
                if moved.progress.added.is_some() || moved.progress.failed.is_some() {
                    return moved.progress;
                }
            }
        }
    };
    let done = add(format!("ada@{}", net.ssh_target("nova").unwrap()));
    let added = done.added.as_ref().unwrap_or_else(|| panic!("{done:?}"));
    assert_eq!(added.name, "nova", "it keeps the name it had");
    let nova = net.host("nova").unwrap().host_id;
    assert_eq!(added.host_id.0, nova.as_bytes());
    let steps = |progress: &AddProgress| -> Vec<(AddStepState, String)> {
        let steps = progress.steps.iter();
        steps.map(|step| (step.state, step.words.clone())).collect()
    };
    assert!(
        steps(&done)
            .iter()
            .all(|(state, _)| *state == AddStepState::Done),
        "{done:?}"
    );
    let missed = add("ada@/nowhere".into());
    assert!(missed.failed.is_some(), "{missed:?}");
    assert_eq!(
        steps(&missed)[0],
        (AddStepState::Failed, "Connecting over SSH".to_owned())
    );

    drop(queue);
    profile.shutdown();
    runtime.stop();
    tokio.block_on(net.shutdown()).unwrap();
}

/// What an attached app's queue handed back, kept until a test reads it.
#[derive(Default)]
struct Kept {
    answers: HashMap<u64, ActResult>,
    onboarding: Vec<OnboardingState>,
    pairing: Vec<PairProgress>,
    invites: Vec<(u64, InviteProgress)>,
    /// The asks waiting, as the latest step that carried them said.
    asks: Vec<WaitingAsk>,
    sign_in_codes: Vec<SignInCodeView>,
}

impl Kept {
    fn keep(&mut self, stepped: Stepped, fleet: u64) {
        for answer in stepped.answers {
            self.answers.insert(answer.ticket, answer.result);
        }
        for moved in stepped.onboarding {
            assert_eq!(moved.fleet, fleet, "only the open profile is followed");
            self.onboarding.push(moved.onboarding);
        }
        for moved in stepped.pairing {
            self.pairing.push(moved.progress);
        }
        for moved in stepped.invites {
            self.invites.push((moved.ticket, moved.progress));
        }
        if let Some(asks) = stepped.asks {
            self.asks = asks;
        }
        if let Some(code) = stepped.sign_in_code {
            self.sign_in_codes.push(code);
        }
    }

    /// The next code the ticket's show puts up.
    fn code(&mut self, queue: &Queue, fleet: u64, ticket: u64) -> String {
        self.until(queue, fleet, "a code", |kept| {
            kept.invites
                .drain(..)
                .find_map(|(of, progress)| match progress {
                    InviteProgress::Open { link, .. } if of == ticket => Some(link),
                    _ => None,
                })
        })
    }

    /// Keeps what the queue hands back until `check` finds what it wants.
    fn until<T>(
        &mut self,
        queue: &Queue,
        fleet: u64,
        what: &str,
        mut check: impl FnMut(&mut Kept) -> Option<T>,
    ) -> T {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(found) = check(self) {
                return found;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let stepped = queue.stepped.recv_timeout(left);
            self.keep(
                stepped.unwrap_or_else(|_| panic!("never saw {what}")),
                fleet,
            );
        }
    }

    fn answer(&mut self, queue: &Queue, fleet: u64, ticket: u64) -> ActResult {
        assert_ne!(ticket, 0, "the act did not start");
        self.until(queue, fleet, "the act's answer", |kept| {
            kept.answers.remove(&ticket)
        })
    }
}

/// The Mac app sets the Mac up through the attached runtime: it is counted
/// as the Mac app opening, follows the daemon's steps and answers them as
/// the Mac app, reads and changes the settings, and shows a code a phone
/// pairs by.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn an_attached_mac_app_sets_up_through_the_bridge() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let recording = analytics::Recording::new();
    let net = tokio
        .block_on(Net::start_with(
            topology(),
            net_harness::NetOptions {
                analytics: Some(node::Telemetry::Record(recording.clone())),
                ..net_harness::NetOptions::default()
            },
        ))
        .unwrap();
    let door = net.host("desk").unwrap().front_door.clone();
    let runtime = attach(&door).unwrap();
    let queue = Queue::start(Arc::clone(&runtime));
    let id = net.host("desk").unwrap().profile.to_string();
    let profile = runtime.open_profile(id.clone()).unwrap();
    let fleet = profile.fleet_id();
    let mut kept = Kept::default();

    // Opening the fleet counts the Mac app opening, by the header the
    // attached runtime sends.
    kept.until(&queue, fleet, "the Mac app counted as opened", |_| {
        recording
            .named("client_opened")
            .contains(&analytics::Event::ClientOpened {
                client: analytics::Client::Mac,
            })
            .then_some(())
    });

    // The steps as the daemon keeps them, with where onboarding opens.
    profile.watch_onboarding();
    let first = kept.until(&queue, fleet, "the steps", |kept| kept.onboarding.pop());
    assert_eq!(first.view.opens_at, Some(SetupStep::Welcome), "{first:?}");
    assert!(first.open.contains(&SetupStep::PairPhone));
    // The shared rules say what follows a step.
    // Keeping the desk reachable is not needed without a supervisor.
    assert_eq!(
        onboarding_next(
            first.clone(),
            Some(SetupStep::PairPhone),
            SetupRun::default()
        ),
        Some(SetupStep::SignIn),
        "{first:?}"
    );
    // None starts from the beginning.
    assert_eq!(
        onboarding_next(first, None, SetupRun::default()),
        Some(SetupStep::Welcome)
    );

    // Answers are counted as the Mac app's, and the steps after each come
    // back with it and with the next step.
    for answer in [
        OnboardingAnswer::Shown(SetupStep::PairPhone),
        OnboardingAnswer::Skip(SetupStep::Repositories),
    ] {
        let ticket = profile.answer_onboarding(answer);
        let answered = kept.answer(&queue, fleet, ticket);
        assert!(
            matches!(&answered, ActResult::Onboarding(state) if !state.steps.is_empty()),
            "{answered:?}"
        );
    }
    kept.until(&queue, fleet, "the repositories skipped", |kept| {
        kept.onboarding
            .iter()
            .flat_map(|state| &state.steps)
            .any(|step| step.step == SetupStep::Repositories && step.state == StepState::Skipped)
            .then_some(())
    });
    assert!(
        recording
            .named("onboarding_step")
            .iter()
            .any(|event| matches!(
                event,
                analytics::Event::OnboardingStep {
                    surface: analytics::Client::Mac,
                    ..
                }
            )),
        "{:?}",
        recording.named("onboarding_step")
    );

    // The settings, read and changed at once.
    let settings = match kept.answer(&queue, fleet, runtime.settings()) {
        ActResult::Settings(settings) => settings,
        other => panic!("expected Settings, got {other:?}"),
    };
    assert!(!settings.host_name.is_empty(), "{settings:?}");
    let changed = match kept.answer(
        &queue,
        fleet,
        runtime.update_settings(SettingsChange {
            keep_awake: Some(false),
            ..SettingsChange::default()
        }),
    ) {
        ActResult::Settings(settings) => settings,
        other => panic!("expected Settings, got {other:?}"),
    };
    assert!(!changed.keep_awake, "{changed:?}");

    let ticket = profile.show_code(true);
    let link = kept.code(&queue, fleet, ticket);
    assert!(link.contains("/p#"), "{link}");
    profile.stop_pairing(ticket);

    // The browser's sign-in link needs an account.
    let link = kept.answer(&queue, fleet, runtime.web_sign_in_link(id, "/offer".into()));
    assert!(
        matches!(link, ActResult::Err(_)),
        "a signed-out profile: {link:?}"
    );

    drop(queue);
    profile.shutdown();
    runtime.stop();
    tokio.block_on(net.shutdown()).unwrap();
}

/// The Mac app signs in through the daemon's `InstallationService.SignIn`
/// device flow (`AmuxRuntime::sign_in`), receives the browser approval URL
/// in `step().sign_in_code`, can cancel an in-flight sign-in, and completes
/// sign-in when the user approves the code in their default browser.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn an_attached_mac_app_signs_in_through_device_flow_and_can_cancel() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let net = tokio
        .block_on(Net::start(Topology::new().relay(&["ada"]).host("desk")))
        .unwrap();
    let relay = net.relay().unwrap();
    let door = net.host("desk").unwrap().front_door.clone();
    let runtime = attach(&door).unwrap();
    let queue = Queue::start(Arc::clone(&runtime));
    let profile = Some(net.host("desk").unwrap().profile.to_string());
    let cloud_url = Some(relay.url().to_owned());
    let mut kept = Kept::default();

    // First attempt: receives a browser approval code, then cancels cleanly.
    let cancelled_ticket = runtime.sign_in(profile.clone(), cloud_url.clone());
    assert_ne!(cancelled_ticket, 0);
    let code = kept.until(&queue, 0, "first device code", |kept| {
        kept.sign_in_codes.pop()
    });
    assert_eq!(code.ticket, cancelled_ticket);
    assert!(
        code.verification_uri_complete.contains("userCode="),
        "{code:?}"
    );
    runtime.cancel_sign_in();
    let cancelled = kept.answer(&queue, 0, cancelled_ticket);
    assert_eq!(
        cancelled,
        ActResult::Err("cancelled".into()),
        "{cancelled:?}"
    );

    // Second attempt: approved in the browser, signs the profile in.
    let ticket = runtime.sign_in(profile, cloud_url);
    assert_ne!(ticket, 0);
    let code = kept.until(&queue, 0, "second device code", |kept| {
        kept.sign_in_codes.pop()
    });
    assert_eq!(code.ticket, ticket);
    relay.approve_device(&code.user_code, "ada");
    let signed_in = match kept.answer(&queue, 0, ticket) {
        ActResult::Profile(profile) => profile,
        other => panic!("expected Profile, got {other:?}"),
    };
    assert_eq!(
        signed_in.account.binding,
        AccountBinding::SignedIn,
        "{signed_in:?}"
    );
    assert_eq!(signed_in.account.email, "ada@example.com", "{signed_in:?}");

    drop(queue);
    runtime.stop();
    tokio.block_on(net.shutdown()).unwrap();
}

/// This process's resident memory, in KiB.
fn resident_kib() -> u64 {
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .unwrap();
    String::from_utf8(output.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

/// A blocking SOCKS5 connect through the preview's proxy, as a web view
/// sends it: the reply code and the stream.
fn socks_blocking(proxy: u16, host: &str, port: u16) -> (u8, std::net::TcpStream) {
    use std::io::{Read as _, Write as _};
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", proxy)).unwrap();
    stream.write_all(&[5, 1, 0]).unwrap();
    let mut chosen = [0u8; 2];
    stream.read_exact(&mut chosen).unwrap();
    let mut request = vec![5, 1, 0, 3, u8::try_from(host.len()).unwrap()];
    request.extend_from_slice(host.as_bytes());
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request).unwrap();
    let mut reply = [0u8; 10];
    stream.read_exact(&mut reply).unwrap();
    (reply[1], stream)
}

/// A server on this loopback that writes `size` bytes to each connection
/// and closes it, or writes until the reader goes.
fn page_server(size: usize) -> u16 {
    use std::io::Write as _;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for accepted in listener.incoming() {
            let Ok(mut accepted) = accepted else { return };
            std::thread::spawn(move || {
                let piece = vec![7u8; 64 * 1024];
                let mut left = size;
                while left > 0 {
                    let now = left.min(piece.len());
                    if accepted.write_all(&piece[..now]).is_err() {
                        return;
                    }
                    left = left.saturating_sub(now);
                }
            });
        }
    });
    port
}

fn median(mut samples: Vec<Duration>) -> Duration {
    samples.sort();
    samples[samples.len() / 2]
}

/// The phone carries a preview's pages on the same single transport thread
/// as its chats. Measured here: an act's round trip to the desk and back
/// (a rename, seen on the phone's own row) alone and while a large page
/// loads through the preview, and what the phone's memory grows by for
/// the tunnel channel, idle connections, and a connection nobody reads.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn a_large_page_through_a_preview_leaves_the_phones_chats_responsive() {
    use std::io::Read as _;
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let options = net_harness::NetOptions {
        launch: Some(Arc::new(|host: &str, launch: &mut node::Launch| {
            if host == "desk" {
                launch.experiments =
                    settings::experiments::Enabled::of(&[&settings::experiments::TUNNELS]);
            }
        })),
        ..net_harness::NetOptions::default()
    };
    let net = tokio
        .block_on(Net::start_with(topology(), options))
        .unwrap();
    let phone = Phone::start();
    pair_desk(&phone, &net, &tokio);
    let desk = net.host("desk").unwrap();
    let worker = net.agent("worker").unwrap();
    let agent = AgentKey {
        host: worker.host_id.as_bytes().to_vec(),
        agent: worker.id.as_bytes().to_vec(),
    };
    phone.until("the desk's agent", || {
        phone.profile.card(agent.clone()).is_some()
    });
    let mut renamed = 0;
    let mut round_trip = || {
        renamed += 1;
        let name = format!("worker-{renamed}");
        let started = Instant::now();
        phone.started(
            phone
                .profile
                .agent_act(agent.clone(), AgentAct::Rename(name.clone())),
        );
        assert_eq!(phone.result(), ActResult::Unit);
        phone.until("the fleet renamed", || {
            phone
                .profile
                .card(agent.clone())
                .is_some_and(|card| card.name == name)
        });
        started.elapsed()
    };
    for _ in 0..3 {
        round_trip();
    }
    let alone: Vec<Duration> = (0..15).map(|_| round_trip()).collect();

    let before_preview = resident_kib();
    phone.started(
        phone
            .profile
            .open_preview(ByteKey(desk.host_id.as_bytes().to_vec())),
    );
    let proxy = match phone.result() {
        ActResult::Preview(proxy) => proxy,
        other => panic!("expected Preview, got {other:?}"),
    };
    // The channel opens with the first connection.
    let small = page_server(1024);
    let (code, mut first) = socks_blocking(proxy.port, "localhost", small);
    assert_eq!(code, 0);
    std::io::copy(&mut first, &mut std::io::sink()).unwrap();
    let with_channel = resident_kib();

    // A page with no end loads at full speed while the phone acts on its
    // chat, and stops being read once the acts are done.
    let endless = page_server(usize::MAX);
    let loaded = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let (reading, stopping) = (loaded.clone(), done.clone());
    let load = std::thread::spawn(move || {
        let (code, mut page) = socks_blocking(proxy.port, "localhost", endless);
        assert_eq!(code, 0);
        let mut buffer = vec![0u8; 256 * 1024];
        while !stopping.load(Ordering::SeqCst) {
            let read = page.read(&mut buffer).unwrap();
            assert_ne!(read, 0, "the page has no end");
            reading.fetch_add(read, Ordering::SeqCst);
        }
    });
    while loaded.load(Ordering::SeqCst) < 8 << 20 {
        std::thread::sleep(Duration::from_millis(5));
    }
    let (from, started) = (loaded.load(Ordering::SeqCst), Instant::now());
    let loading: Vec<Duration> = (0..15).map(|_| round_trip()).collect();
    let rate = (loaded.load(Ordering::SeqCst) - from) as f64 / started.elapsed().as_secs_f64();
    done.store(true, Ordering::SeqCst);
    load.join().unwrap();

    // Idle connections, then one whose reader never reads.
    let idle: Vec<_> = (0..50)
        .map(|_| {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let (code, stream) = socks_blocking(proxy.port, "localhost", port);
            assert_eq!(code, 0);
            (listener, stream)
        })
        .collect();
    std::thread::sleep(Duration::from_millis(500));
    let with_idle = resident_kib();
    let stalled_port = page_server(64 << 20);
    let (code, stalled) = socks_blocking(proxy.port, "localhost", stalled_port);
    assert_eq!(code, 0);
    std::thread::sleep(Duration::from_secs(2));
    let with_stalled = resident_kib();

    eprintln!(
        "MEASURED round trip alone: median {:?} max {:?}",
        median(alone.clone()),
        alone.iter().max().unwrap()
    );
    eprintln!(
        "MEASURED round trip while a page loads at {:.0} MiB/s: median {:?} max {:?}",
        rate / f64::from(1 << 20),
        median(loading.clone()),
        loading.iter().max().unwrap()
    );
    // Both ends of the channel live in this process: the desk runs here too.
    eprintln!(
        "MEASURED resident KiB, both ends: before preview {before_preview}, tunnel channel open \
         {with_channel} (+{}), 50 idle connections {with_idle} (+{}), a connection nobody reads \
         {with_stalled} (+{})",
        with_channel as i64 - before_preview as i64,
        with_idle as i64 - with_channel as i64,
        with_stalled as i64 - with_idle as i64
    );
    // Loose bounds, far from what was measured, so a slow machine passes
    // and a regression of kind does not: acts queued behind the page's
    // bytes would take as long as the page, and a reader nobody drains
    // buffering without a bound would hold the 64 MiB the server wrote.
    assert!(
        median(loading) < Duration::from_millis(250),
        "acts waited behind the page"
    );
    assert!(
        with_stalled.saturating_sub(with_idle) < 16 << 10,
        "a connection nobody reads held {} KiB",
        with_stalled.saturating_sub(with_idle)
    );
    drop((idle, stalled, first));
    phone.profile.close_preview(proxy.preview);
    drop(phone);
    tokio.block_on(net.shutdown()).unwrap();
}

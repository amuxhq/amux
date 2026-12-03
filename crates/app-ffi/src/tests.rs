//! The C ABI as the phone calls it, against a desk served in process: the
//! test holds the pointers, parses the JSON, watches the wake descriptor
//! and steps on its own thread the way the app's queue does.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{CStr, CString, c_char};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use app_runtime::values::{
    ActOutcome, CommandOutcome, PageOutcome, RuntimeAct, RuntimeRequest, StatelessRequest,
};
use net_harness::{AgentDecl, FakeKind, HostDecl, Net, Topology};
use node::SourcePolicy;
use node::link_log::LinkTransition;
use provider_fakes::script::{Ask, Question, Step, Tool, ToolClass};
use serde_json::{Value, json};
use wire::{Empty, StartPairingRequest, start_pairing_request};

use super::*;

const PATIENCE: Duration = Duration::from_secs(30);

// What the tests reach the runtime through; a child module sees its field.
impl AmuxRuntime {
    fn embedded(&self) -> Option<&Arc<app_bridge::EmbeddedRuntime>> {
        self.0.embedded()
    }

    fn handle(&self) -> &tokio::runtime::Handle {
        self.0.handle()
    }
}

/// Starts the installation as `amux_runtime_start` does, with the overrides
/// a test chooses, such as serving links on loopback.
fn start(config: &StartConfig, overrides: EdgeOverrides) -> Result<Box<AmuxRuntime>, String> {
    app_bridge::start(config, overrides, app_bridge::Surface::Ios)
        .map(|runtime| Box::new(AmuxRuntime(runtime)))
}

/// Attaches as `amux_runtime_attach` does, to the daemon answering on a
/// front door the test chooses.
fn attach(front_door: &std::path::Path) -> Result<Box<AmuxRuntime>, String> {
    app_bridge::attach(front_door).map(|runtime| Box::new(AmuxRuntime(runtime)))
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

/// Takes a returned string and frees it.
fn take(text: *mut c_char) -> Value {
    assert!(!text.is_null(), "the call failed");
    // SAFETY: the library returned it.
    let value = serde_json::from_str(unsafe { CStr::from_ptr(text) }.to_str().unwrap()).unwrap();
    // SAFETY: returned by the library, freed once.
    unsafe { amux_string_free(text) };
    value
}

/// Answers a request that needs no handle, as `amux_request` does.
fn ask(request: impl serde::Serialize) -> Value {
    let request = c(&serde_json::to_string(&request).unwrap());
    // SAFETY: the string lives for the call.
    take(unsafe { amux_request(request.as_ptr()) })
}

/// Answers a request on the runtime, as `amux_runtime_request` does.
fn runtime_request(runtime: *const AmuxRuntime, request: impl serde::Serialize) -> Value {
    let request = c(&serde_json::to_string(&request).unwrap());
    // SAFETY: the runtime is live or null; the string lives for the call.
    take(unsafe { amux_runtime_request(runtime, request.as_ptr()) })
}

/// Starts an act on the runtime, as `amux_runtime_act` does.
fn runtime_act(runtime: *const AmuxRuntime, act: impl serde::Serialize) -> u64 {
    let act = c(&serde_json::to_string(&act).unwrap());
    // SAFETY: the runtime is live or null; the string lives for the call.
    unsafe { amux_runtime_act(runtime, act.as_ptr()) }
}

/// Starts a `ChatAct` on an open chat.
fn chat_act(chat: *const AmuxChat, act: Value) -> u64 {
    let act = c(&act.to_string());
    // SAFETY: the chat is open; the string lives for the call.
    unsafe { amux_session_act(chat, act.as_ptr()) }
}

fn c(text: &str) -> CString {
    CString::new(text).unwrap()
}

/// A chat as the phone's model holds it: opened whole, then moved only by
/// the deltas the steps hand over.
struct Mirror {
    keys: Vec<String>,
    /// Each row the deltas handed over, by id, as the latest one left it.
    rows: HashMap<String, Value>,
    frame: Value,
    ask: Value,
    overview: Value,
    /// The review page open on the chat, as the deltas last carried it.
    review: Value,
}

impl Mirror {
    fn opened(opening: &Value) -> Mirror {
        let mut mirror = Mirror {
            keys: Vec::new(),
            rows: HashMap::new(),
            frame: Value::Null,
            ask: Value::Null,
            overview: Value::Null,
            review: Value::Null,
        };
        assert!(opening["keys"]["Reload"].is_array(), "{opening}");
        mirror.apply(opening);
        mirror
    }

    fn apply(&mut self, delta: &Value) {
        let keys =
            |keys: &Value| -> Vec<String> { serde_json::from_value(keys.clone()).expect("keys") };
        let moved = &delta["keys"];
        if moved["Reload"].is_array() {
            self.keys = keys(&moved["Reload"]);
        } else if let Some(splices) = moved["Splices"].as_array() {
            for splice in splices {
                let at = splice["after"].as_str().map_or(0, |after| {
                    self.keys
                        .iter()
                        .position(|key| key == after)
                        .expect("after a held row")
                        + 1
                });
                let removed = keys(&splice["removed"]);
                assert_eq!(
                    self.keys[at..at + removed.len()],
                    removed[..],
                    "a splice removes the rows after its anchor"
                );
                self.keys
                    .splice(at..at + removed.len(), keys(&splice["inserted"]));
            }
        }
        for row in delta["rows"].as_array().into_iter().flatten() {
            let id = row["id"].as_str().expect("a row's id").to_owned();
            self.rows.insert(id, row.clone());
        }
        if !delta["frame"].is_null() {
            self.frame = delta["frame"].clone();
        }
        if !delta["ask"].is_null() {
            self.ask = delta["ask"]["card"].clone();
        }
        if !delta["overview"].is_null() {
            self.overview = delta["overview"].clone();
        }
        if !delta["review"].is_null() {
            self.review = delta["review"].clone();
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
    fleets: HashMap<u64, (Value, Value)>,
    /// Each open chat, by its fleet's number and its own.
    chats: HashMap<(u64, u64), Mirror>,
    /// The acts' answers, in the order they came.
    answers: VecDeque<(u64, Value)>,
    /// The profile list the latest step that carried one handed over.
    profiles: Option<Value>,
}

/// A runtime handed to the queue's thread, which uses it only until the
/// phone stops the queue.
struct Live(*const AmuxRuntime);

// SAFETY: the library's handles may be used from any thread.
unsafe impl Send for Live {}

/// The app's queue: a thread that watches the wake descriptor and steps
/// whenever it is readable, handing each step's JSON to the test.
struct Queue {
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    stepped: std::sync::mpsc::Receiver<Value>,
}

impl Queue {
    fn start(runtime: *const AmuxRuntime) -> Queue {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopping = stop.clone();
        let (steps, stepped) = std::sync::mpsc::channel();
        let live = Live(runtime);
        let thread = std::thread::spawn(move || {
            let live = live;
            // SAFETY: the runtime is live until the queue stops.
            let fd = unsafe { amux_runtime_wake_fd(live.0) };
            while !stopping.load(Ordering::SeqCst) {
                let mut watched = libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: one live pollfd.
                if unsafe { libc::poll(&mut watched, 1, 50) } <= 0 {
                    continue;
                }
                // SAFETY: as above.
                let _ = steps.send(take(unsafe { amux_runtime_step(live.0) }));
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

/// The phone's side: the pointers, and the queue its loop steps on.
struct Phone {
    runtime: *mut AmuxRuntime,
    /// The one profile a fresh installation has, opened.
    profile: *mut AmuxProfile,
    fleet: u64,
    id: CString,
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
            data_dir: dir.path().join("data"),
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
        let runtime = Box::into_raw(start(&config, overrides).unwrap());
        let queue = Queue::start(runtime);
        // The list comes with a step once the registry's watch has caught up.
        let profiles = loop {
            let stepped = queue
                .stepped
                .recv_timeout(PATIENCE)
                .expect("a step hands over the profile list");
            if !stepped["profiles"].is_null() {
                break stepped["profiles"].clone();
            }
        };
        assert_eq!(profiles.as_array().unwrap().len(), 1, "{profiles}");
        let id = c(profiles[0]["id"].as_str().unwrap());
        let mut phone = Phone {
            runtime,
            profile: std::ptr::null_mut(),
            fleet: 0,
            id,
            seen: RefCell::default(),
            queue: Some(queue),
            tickets: RefCell::default(),
            dir,
        };
        (phone.profile, phone.fleet) = phone.open_profile(&phone.id.clone());
        phone
    }

    /// Opens a profile's fleet as the app does: its opening whole, then
    /// moved by the deltas the steps hand over.
    fn open_profile(&self, id: &CStr) -> (*mut AmuxProfile, u64) {
        let mut error = std::ptr::null_mut();
        // SAFETY: the runtime is live; the strings live for the call.
        let profile = unsafe { amux_profile_open(self.runtime, id.as_ptr(), &mut error) };
        assert!(!profile.is_null());
        // SAFETY: the profile is open.
        let fleet = unsafe { amux_profile_fleet_id(profile) };
        // SAFETY: as above.
        let opening = take(unsafe { amux_fleet_opening(profile) });
        self.seen
            .borrow_mut()
            .fleets
            .insert(fleet, (opening["view"].clone(), opening["hosts"].clone()));
        (profile, fleet)
    }

    /// Opens a chat as the app's model does; null when it does not open.
    fn open_chat(&self, profile: *const AmuxProfile, agent: &CStr) -> *mut AmuxChat {
        let mut error = std::ptr::null_mut();
        // SAFETY: the profile is open; the strings live for the call.
        let chat = unsafe { amux_session_open(profile, agent.as_ptr(), &mut error) };
        if chat.is_null() {
            return chat;
        }
        // SAFETY: the chat is open.
        let (fleet, id) = unsafe { (amux_profile_fleet_id(profile), amux_session_id(chat)) };
        // SAFETY: as above.
        let opening = take(unsafe { amux_session_opening(chat) });
        self.seen
            .borrow_mut()
            .chats
            .insert((fleet, id), Mirror::opened(&opening));
        chat
    }

    /// Home's sections as the phone's own fleet's deltas left them.
    fn view(&self) -> Value {
        self.seen.borrow().fleets[&self.fleet].0.clone()
    }

    /// An open chat of the phone's own fleet, as the deltas left it.
    fn chat<T>(&self, chat: *const AmuxChat, read: impl FnOnce(&Mirror) -> T) -> T {
        // SAFETY: the chat is open.
        let id = unsafe { amux_session_id(chat) };
        read(&self.seen.borrow().chats[&(self.fleet, id)])
    }

    /// Keeps what the queue's steps handed back, waiting up to `within`
    /// for the first.
    fn pump(&self, within: Duration) {
        let queue = self.queue.as_ref().expect("stepping");
        let Ok(first) = queue.stepped.recv_timeout(within) else {
            return;
        };
        for stepped in std::iter::once(first).chain(queue.stepped.try_iter()) {
            self.keep(&stepped);
        }
    }

    fn keep(&self, stepped: &Value) {
        let mut seen = self.seen.borrow_mut();
        if !stepped["profiles"].is_null() {
            seen.profiles = Some(stepped["profiles"].clone());
        }
        for moved in stepped["fleets"].as_array().unwrap() {
            let fleet = moved["fleet"].as_u64().unwrap();
            let delta = &moved["delta"];
            let held = seen.fleets.get_mut(&fleet).expect("an open fleet moved");
            if !delta["view"].is_null() {
                held.0 = delta["view"].clone();
            }
            if !delta["hosts"].is_null() {
                held.1 = delta["hosts"].clone();
            }
            seen.moved.push_back((fleet, 0));
        }
        for moved in stepped["chats"].as_array().unwrap() {
            let fleet = moved["fleet"].as_u64().unwrap();
            let delta = &moved["delta"];
            let chat = delta["chat"].as_u64().unwrap();
            if let Some(mirror) = seen.chats.get_mut(&(fleet, chat)) {
                mirror.apply(delta);
            }
            seen.moved.push_back((fleet, chat));
        }
        for answer in stepped["answers"].as_array().unwrap() {
            let json = serde_json::from_str(answer["json"].as_str().unwrap()).unwrap();
            seen.answers
                .push_back((answer["ticket"].as_u64().unwrap(), json));
        }
    }

    /// Holds on to an act's ticket for [`Phone::result`].
    fn started(&self, ticket: u64) {
        assert_ne!(ticket, 0, "the act did not start");
        assert!(self.tickets.borrow_mut().insert(ticket), "a ticket twice");
    }

    /// The next answer to come of the acts started, whichever ends first.
    fn result(&self) -> Value {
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
            assert!(Instant::now() < deadline, "the act never answered");
            self.pump(Duration::from_millis(100));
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
            if Instant::now() >= deadline {
                return None;
            }
            self.pump(Duration::from_millis(50));
        }
    }

    /// Keeps what the steps hand over until `check` holds.
    fn until(&self, what: &str, check: impl Fn() -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !check() {
            assert!(Instant::now() < deadline, "never saw {what}");
            self.pump(Duration::from_millis(50));
        }
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        drop(self.queue.take());
        // SAFETY: from `amux_profile_open` and `start`, not used again.
        unsafe {
            amux_profile_close(self.profile);
            amux_runtime_stop(self.runtime);
        }
    }
}

fn pin(net: &Net, tokio: &tokio::runtime::Runtime) -> (String, Vec<String>) {
    let started = tokio.block_on(async {
        net.admin("desk")
            .await
            .unwrap()
            .start_pairing(StartPairingRequest {
                method: Some(start_pairing_request::Method::Pin(Empty {})),
                ttl_seconds: None,
            })
            .await
            .unwrap()
            .into_inner()
            .window
            .unwrap()
    });
    let Some(pin) = started.pin else {
        panic!("the desk shows a PIN");
    };
    (pin, started.addrs)
}

/// Pairs the phone with the desk by the PIN it shows; returns the desk's
/// fingerprint.
fn pair_desk(phone: &Phone, net: &Net, tokio: &tokio::runtime::Runtime) -> String {
    let (pin, addrs) = pin(net, tokio);
    let desk = net.host("desk").unwrap();
    let request = c(&json!({"Pin": {
        "host_id": desk.host_id.as_bytes().to_vec(),
        "pin": pin,
        "addrs": addrs,
    }})
    .to_string());
    // SAFETY: the runtime is live; the strings live for the call.
    phone.started(unsafe { amux_profile_begin_pair(phone.profile, request.as_ptr()) });
    let pending = phone.result();
    assert_eq!(pending["Ok"]["name"], "desk", "{pending}");
    assert_eq!(pending["Ok"]["via"], "Direct", "{pending}");
    let fingerprint = pending["Ok"]["fingerprint"].as_str().unwrap().to_owned();
    assert_eq!(fingerprint.len(), 64, "{pending}");
    let token = c(&pending["Ok"]["token"].to_string());
    // SAFETY: the runtime is live; the strings live for the call.
    phone.started(unsafe { amux_profile_confirm_pair(phone.profile, token.as_ptr()) });
    let paired = phone.result();
    assert!(paired.get("Ok").is_some(), "{paired}");
    fingerprint
}

/// Whether the rows the phone holds say `wanted`; the deltas handed over a
/// row for every id it holds, so it reads none.
fn says(phone: &Phone, chat: *const AmuxChat, wanted: &str) -> bool {
    phone.chat(chat, |mirror| {
        mirror.keys.iter().any(|key| {
            mirror
                .rows
                .get(key)
                .unwrap_or_else(|| panic!("no row handed over for {key}"))
                .to_string()
                .contains(wanted)
        })
    })
}

fn card(phone: &Phone, chat: *const AmuxChat) -> Value {
    phone.chat(chat, |mirror| mirror.ask.clone())
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn the_phone_pairs_opens_a_chat_answers_its_asks_and_pages_through_the_c_abi() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let net = tokio.block_on(Net::start(topology())).unwrap();
    let phone = Phone::start();
    let version = unsafe { CStr::from_ptr(amux_version()) }.to_str().unwrap();
    assert!(version.starts_with(node::version()));

    let fingerprint = pair_desk(&phone, &net, &tokio);
    let desk = net.host("desk").unwrap();

    // The profile that paired it is the one that trusts it.
    phone.started(runtime_act(
        phone.runtime,
        RuntimeAct::TrustingProfiles {
            host_id: desk.host_id.as_bytes().to_vec(),
        },
    ));
    let trusting = phone.result();
    assert_eq!(
        trusting["Ok"],
        json!([phone.id.to_str().unwrap()]),
        "{trusting}"
    );

    // The roster names this phone and the desk by the same fingerprint.
    // SAFETY: the runtime is live.
    phone.started(unsafe { amux_profile_roster(phone.profile) });
    let roster = phone.result();
    assert_eq!(roster["Ok"]["identity"]["name"], "phone", "{roster}");
    assert_eq!(roster["Ok"]["peers"][0]["name"], "desk", "{roster}");
    assert_eq!(
        roster["Ok"]["peers"][0]["fingerprint"],
        fingerprint.as_str()
    );

    // Never signed in: the profile lends no bearer.
    let profile = phone.id.to_str().unwrap().to_owned();
    phone.started(runtime_act(
        phone.runtime,
        RuntimeAct::AccessToken {
            profile: profile.clone(),
        },
    ));
    assert!(phone.result()["Err"].is_string());
    // Nor can it ask what an account buys.
    phone.started(runtime_act(
        phone.runtime,
        RuntimeAct::RefreshEntitlement {
            profile: profile.clone(),
        },
    ));
    assert!(phone.result()["Err"].is_string());

    // The profile's host id is the one the desk pinned, and a key said to
    // it reaches the desk, which keeps it for when the phone's links are
    // closed; taking the wish back takes the key.
    phone.started(runtime_act(
        phone.runtime,
        RuntimeAct::HostId {
            profile: profile.clone(),
        },
    ));
    let host_id = phone.result();
    let phone_host: Vec<u8> = serde_json::from_value(host_id["Ok"].clone()).expect("its bytes");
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
    phone.started(runtime_act(
        phone.runtime,
        RuntimeAct::WantNotifications {
            profile: profile.clone(),
            key: Some(vec![5; 32]),
        },
    ));
    assert!(phone.result()["Ok"].is_null());
    phone.until("the desk to keep the key", || {
        kept_on_the_desk() == Some(vec![5; 32])
    });
    phone.started(runtime_act(
        phone.runtime,
        RuntimeAct::WantNotifications {
            profile: profile.clone(),
            key: None,
        },
    ));
    assert!(phone.result()["Ok"].is_null());
    phone.until("the desk to forget the key", || {
        kept_on_the_desk().is_none()
    });
    // A key that isn't one is refused rather than taken for no wish at all.
    phone.started(runtime_act(
        phone.runtime,
        json!({"WantNotifications": {"profile": profile, "key": "not bytes"}}),
    ));
    let refused = phone.result();
    assert!(
        refused["Err"]
            .as_str()
            .is_some_and(|reason| reason.starts_with("the request is not a RuntimeAct")),
        "{refused}"
    );

    // What the phone's own browser found is handed over whole; one this
    // runtime cannot read is left out.
    let discovered = runtime_request(
        phone.runtime,
        json!({"Discovered": [{
            "host_id": [1, 2, 3],
            "name": "unreadable",
            "version": 1,
            "addrs": ["127.0.0.1:1"],
            "scope": "",
        }]}),
    );
    assert!(discovered["Ok"].is_null(), "{discovered}");

    // The desk's agent reaches the fleet from this device's own rows.
    let worker = net.agent("worker").unwrap();
    let agent = json!({
        "host": worker.host_id.as_bytes().to_vec(),
        "agent": worker.id.as_bytes().to_vec(),
    });
    let agent_c = c(&agent.to_string());
    phone.until("the desk's agent", || {
        phone.view()["sections"][0]["rows"]
            .as_array()
            .is_some_and(|rows| rows.len() == 1)
    });
    // SAFETY: the runtime is live; the string lives for the call.
    let card_json = take(unsafe { amux_fleet_card(phone.profile, agent_c.as_ptr()) });
    assert_eq!(card_json["name"], "worker");
    assert_eq!(card_json["host"], "desk");
    // SAFETY: the runtime is live; the string lives for the call.
    let warning = take(unsafe { amux_fleet_settle_warning(phone.profile, agent_c.as_ptr()) });
    assert_eq!(warning["background_jobs"], 0, "{warning}");
    assert!(warning["resumable"].is_boolean(), "{warning}");
    let hosts = phone.seen.borrow().fleets[&phone.fleet].1.clone();
    assert_eq!(hosts[0]["local"], true, "{hosts}");
    assert!(hosts.to_string().contains("\"desk\""));
    let desk_id = c(&json!(desk.host_id.as_bytes().to_vec()).to_string());
    // SAFETY: the runtime is live; the strings live for the call.
    phone.started(unsafe {
        amux_profile_directories(phone.profile, desk_id.as_ptr(), std::ptr::null(), 20)
    });
    // Answered either way; the desk may not list its repositories.
    let directories = phone.result();
    assert!(
        directories["Ok"]["recent"].is_array() || directories["Err"].is_string(),
        "{directories}"
    );

    // Renamed from outside its chat, the card follows.
    let rename = c(&json!({"Rename": "builder"}).to_string());
    // SAFETY: the runtime is live; the strings live for the call.
    phone.started(unsafe {
        amux_profile_agent_act(phone.profile, agent_c.as_ptr(), rename.as_ptr())
    });
    assert!(phone.result().get("Ok").is_some());
    phone.until("the new name", || {
        // SAFETY: the runtime is live; the string lives for the call.
        take(unsafe { amux_fleet_card(phone.profile, agent_c.as_ptr()) })["name"] == "builder"
    });
    let rename = c(&json!({"Rename": "worker"}).to_string());
    // SAFETY: the runtime is live; the strings live for the call.
    phone.started(unsafe {
        amux_profile_agent_act(phone.profile, agent_c.as_ptr(), rename.as_ptr())
    });
    assert!(phone.result().get("Ok").is_some());
    phone.until("the name back", || {
        // SAFETY: the runtime is live; the string lives for the call.
        take(unsafe { amux_fleet_card(phone.profile, agent_c.as_ptr()) })["name"] == "worker"
    });

    // Called from a thread outside the pool, as the app's main thread is.
    runtime_request(phone.runtime, RuntimeRequest::ListSources { profile: None });
    // SAFETY: the runtime is live and not stopped until the phone drops.
    let embedded = unsafe { &*phone.runtime }
        .embedded()
        .expect("hosted")
        .clone();
    let id: ProfileId = phone.id.to_str().unwrap().parse().unwrap();
    assert_eq!(embedded.source_policy(id).unwrap(), SourcePolicy::OnDemand);
    let listed = |profile: &str| {
        runtime_request(
            phone.runtime,
            RuntimeRequest::SourcePolicyListed {
                profile: profile.to_owned(),
            },
        )["Ok"]
            == true
    };
    assert!(!listed(&profile));
    runtime_request(
        phone.runtime,
        RuntimeRequest::ListSources {
            profile: Some(profile.clone()),
        },
    );
    assert_eq!(embedded.source_policy(id).unwrap(), SourcePolicy::Listed);

    // A chat: rows by key, a prompt, a permission answered by position.
    let chat = phone.open_chat(phone.profile, &agent_c);
    assert!(!chat.is_null());
    // The rows can be on screen before the chat is caught up: the switch to
    // on-demand above may have closed the replica's source, and the one
    // reopened for listed agents serves the held rows as detached until its
    // catch-up lands.
    phone.until("the first turn, caught up", || {
        says(&phone, chat, "turn one") && phone.chat(chat, |held| held.frame["caught_up"] == true)
    });
    let frame = phone.chat(chat, |held| held.frame.clone());
    assert_eq!(frame["name"], "worker", "{frame}");
    let overview = phone.chat(chat, |held| held.overview.clone());
    assert!(overview.is_object(), "{overview}");
    let before = phone.chat(chat, |held| held.keys.clone());

    phone.started(chat_act(
        chat,
        json!({"Send": {"parts": [{"Text": "please run it"}]}}),
    ));
    let sent = phone.result();
    assert!(sent["Ok"]["input_id"].is_array(), "{sent}");
    phone.until("the permission ask", || !card(&phone, chat).is_null());
    let ask = card(&phone, chat);
    let allow = ask["choices"]
        .as_array()
        .unwrap()
        .iter()
        .position(|choice| choice["outcome"] == "AllowOnce")
        .expect("allow once is offered");
    phone.started(chat_act(
        chat,
        json!({"Answer": {"ask": ask["key"], "choice": allow, "note": ""}}),
    ));
    let acted: ActOutcome = outcome(phone.result());
    assert_eq!(acted, ActOutcome::Done);
    phone.until("the call to run", || {
        card(&phone, chat).is_null() && says(&phone, chat, "ran it")
    });
    // The new rows arrived above the newest the phone held.
    let after = phone.chat(chat, |held| held.keys.clone());
    assert!(
        after.len() > before.len() && after.starts_with(&before),
        "{before:?} then {after:?}"
    );

    // A question, answered with picks.
    phone.started(chat_act(
        chat,
        json!({"Send": {"parts": [{"Text": "ask me"}]}}),
    ));
    phone.result();
    phone.until("the question", || !card(&phone, chat).is_null());
    let ask = card(&phone, chat);
    assert!(ask["body"]["Question"].is_array(), "{ask}");
    let responses = json!([{"pick": {"Options": [1]}}]);
    phone.started(chat_act(
        chat,
        json!({"AnswerQuestions": {"ask": ask["key"], "responses": responses}}),
    ));
    assert_eq!(outcome::<ActOutcome>(phone.result()), ActOutcome::Done);
    phone.until("the answer", || says(&phone, chat, "answered"));

    // A draft naming one of the client's own commands answers with the
    // command's outcome itself, which is what the phone decodes.
    phone.started(chat_act(
        chat,
        json!({"Command": {"parts": [{"Text": "/rename"}]}}),
    ));
    assert_eq!(
        outcome::<CommandOutcome>(phone.result()),
        CommandOutcome::AskName
    );
    // An act that does not parse is refused without running.
    phone.started(chat_act(chat, json!({"Command": []})));
    assert!(phone.result()["Err"].is_string());
    // SAFETY: the chat is open, and closed once.
    unsafe { amux_session_close(chat) };

    // The same chat as a feed: finished turns folded to their lines, and a
    // turn opened by its id splices its work in under its line.
    let feed = phone.open_chat(phone.profile, &agent_c);
    assert!(!feed.is_null());
    let line = "turn-line:2";
    phone.until("the second turn's line", || {
        phone.chat(feed, |held| held.keys.iter().any(|key| key == line))
    });
    let folded = phone.chat(feed, |held| held.keys.clone());
    // SAFETY: the chat is open.
    unsafe { amux_session_toggle_turn_id(feed, 2) };
    phone.until("the turn's work under its line", || {
        phone.chat(feed, |held| held.keys.len() > folded.len())
    });
    let opened = phone.chat(feed, |held| held.keys.clone());
    let at = opened.iter().position(|key| key == line).unwrap();
    assert_eq!(opened[..=at], folded[..=at], "nothing above the line moved");
    assert_eq!(
        opened[opened.len() - (folded.len() - at - 1)..],
        folded[at + 1..],
        "the answer and what follows stay below"
    );
    // SAFETY: the chat is open, and closed once.
    unsafe { amux_session_close(feed) };

    // A live agent's session stays with the fleet once its chat closes; an
    // exited one's goes, and a chat opened on it again holds its history
    // whole: nothing older is left to page in.
    let stop = c(&json!("Close").to_string());
    // SAFETY: the runtime is live; the strings live for the call.
    phone
        .started(unsafe { amux_profile_agent_act(phone.profile, agent_c.as_ptr(), stop.as_ptr()) });
    assert!(phone.result().get("Ok").is_some());
    phone.until("the agent exited", || {
        // SAFETY: the runtime is live; the string lives for the call.
        let card = take(unsafe { amux_fleet_card(phone.profile, agent_c.as_ptr()) });
        card.to_string().contains("Exited")
    });
    let chat = phone.open_chat(phone.profile, &agent_c);
    assert!(!chat.is_null());
    // The opening holds only what was buffered when it was taken: the rows
    // can still be on their way, in a delta after it.
    phone.until("the history, caught up", || {
        says(&phone, chat, "turn one") && phone.chat(chat, |held| held.frame["caught_up"] == true)
    });
    assert_eq!(
        phone.chat(chat, |held| held.frame["has_older"].clone()),
        false
    );
    phone.started(chat_act(chat, json!("PageOlder")));
    assert_eq!(
        outcome::<PageOutcome>(phone.result()),
        PageOutcome::Arrived(0)
    );

    // A dump carries the fleet and the open chat.
    let reason = c("asked for in a test");
    // SAFETY: the runtime is live; the string lives for the call.
    phone.started(unsafe { amux_profile_dump(phone.profile, reason.as_ptr()) });
    let dumped = phone.result();
    let bundle = std::path::PathBuf::from(dumped["Ok"].as_str().expect("a bundle"));
    assert!(bundle.join("client/fleet/state.txt").is_file());
    assert!(bundle.join("client/sessions").is_dir());

    // SAFETY: the chat is open, and closed once.
    unsafe { amux_session_close(chat) };
    assert_eq!(CAUGHT.with(std::cell::Cell::get), 0, "a call panicked");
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
    let agent = c(&json!({
        "host": worker.host_id.as_bytes().to_vec(),
        "agent": worker.id.as_bytes().to_vec(),
    })
    .to_string());
    phone.until("the desk's agent", || {
        phone.view()["sections"][0]["rows"]
            .as_array()
            .is_some_and(|rows| rows.len() == 1)
    });

    // A second handle on the same profile, the one to close, redrawn under
    // a number of its own; the phone's first handle watches the same moves.
    let (closing, closing_fleet) = phone.open_profile(&phone.id);
    assert_ne!(closing_fleet, phone.fleet);
    let chat = phone.open_chat(closing, &agent);
    assert!(!chat.is_null());
    let watching = phone.open_chat(phone.profile, &agent);
    assert!(!watching.is_null());

    // With the agent frozen, a send waits on it for seconds, holding the
    // chat past its close.
    net.freeze("worker").unwrap();
    phone.started(chat_act(
        chat,
        json!({"Send": {"parts": [{"Text": "are you there"}]}}),
    ));
    settle(&phone, closing_fleet);
    // SAFETY: from `amux_session_open`, not used again.
    unsafe { amux_session_close(chat) };
    rename(&phone, &agent, watching, "renamed");
    // The fleet moved too, and may be handed over; the chat may not.
    while let Some(moved) = phone.redrawn(closing_fleet, Duration::from_secs(1)) {
        assert_eq!(moved, 0, "a closed chat was handed over");
    }

    // And a stop waits on it too, holding the fleet past its close.
    let stop = c(&json!("Close").to_string());
    // SAFETY: the profile is open; the strings live for the call.
    phone.started(unsafe { amux_profile_agent_act(closing, agent.as_ptr(), stop.as_ptr()) });
    settle(&phone, closing_fleet);
    // SAFETY: from `amux_profile_open`, not used again.
    unsafe { amux_profile_close(closing) };
    assert!(
        phone.seen.borrow().answers.is_empty(),
        "the acts are still in flight"
    );
    rename(&phone, &agent, watching, "worker");
    assert_eq!(
        phone.redrawn(closing_fleet, Duration::from_secs(1)),
        None,
        "a closed profile was handed over"
    );

    // The acts are still answered once the agent answers.
    net.thaw("worker").unwrap();
    phone.result();
    phone.result();
    // SAFETY: the chat is open, and closed once.
    unsafe { amux_session_close(watching) };
    assert_eq!(CAUGHT.with(std::cell::Cell::get), 0, "a call panicked");
    drop(phone);
    tokio.block_on(net.shutdown()).unwrap();
}

/// Keeps what moved in a fleet until nothing has for half a second.
fn settle(phone: &Phone, fleet: u64) {
    while phone.redrawn(fleet, Duration::from_millis(500)).is_some() {}
}

/// Renames the agent from the phone's own handle and waits until its fleet
/// and its open chat both show the name.
fn rename(phone: &Phone, agent: &CStr, chat: *const AmuxChat, name: &str) {
    let act = c(&json!({ "Rename": name }).to_string());
    // SAFETY: the runtime is live; the strings live for the call.
    phone.started(unsafe { amux_profile_agent_act(phone.profile, agent.as_ptr(), act.as_ptr()) });
    assert!(phone.result().get("Ok").is_some());
    phone.until("the chat renamed", || {
        phone.chat(chat, |held| held.frame["name"] == name)
    });
    phone.until("the fleet renamed", || {
        // SAFETY: the runtime is live; the string lives for the call.
        take(unsafe { amux_fleet_card(phone.profile, agent.as_ptr()) })["name"] == name
    });
}

impl Phone {
    /// The profile list the steps handed over since it was last taken,
    /// waiting for one.
    fn profiles_after_a_wake(&self) -> Value {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(profiles) = self.seen.borrow_mut().profiles.take() {
                return profiles;
            }
            assert!(Instant::now() < deadline, "the profile list never moved");
            self.pump(Duration::from_millis(100));
        }
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn the_profile_registry_through_the_c_abi() {
    let phone = Phone::start();
    let my_id = phone.id.to_str().unwrap().to_owned();
    phone.started(runtime_act(phone.runtime, RuntimeAct::CreateProfile));
    let created = phone.result();
    assert!(
        phone.seen.borrow().profiles.is_some(),
        "the list the act left comes no later than its answer"
    );
    let other_id = created["Ok"]["id"].as_str().unwrap().to_owned();
    let other = c(&other_id);
    assert_eq!(created["Ok"]["account"]["binding"], "Unbound", "{created}");
    assert_eq!(created["Ok"]["subject"], "", "{created}");
    let profiles = phone.profiles_after_a_wake();
    assert_eq!(profiles.as_array().unwrap().len(), 2, "{profiles}");
    assert_eq!(
        profiles[0]["id"],
        phone.id.to_str().unwrap(),
        "oldest first"
    );

    // Each profile has its own identity and its own source policy.
    let (opened, theirs) = phone.open_profile(&other);
    let hosts = |fleet| phone.seen.borrow().fleets[&fleet].1.clone();
    let (mine, theirs) = (hosts(phone.fleet), hosts(theirs));
    assert_ne!(mine[0]["host_id"], theirs[0]["host_id"], "{mine} {theirs}");
    runtime_request(
        phone.runtime,
        RuntimeRequest::ListSources {
            profile: Some(my_id.clone()),
        },
    );
    let listed = |profile: &str| {
        runtime_request(
            phone.runtime,
            RuntimeRequest::SourcePolicyListed {
                profile: profile.to_owned(),
            },
        )["Ok"]
            == true
    };
    assert!(!listed(&other_id));
    assert!(listed(&my_id));
    // SAFETY: opened above, not used again.
    unsafe { amux_profile_close(opened) };

    // Only a driving build offers pairing from the phone.
    phone.started(runtime_act(
        phone.runtime,
        RuntimeAct::OfferPairing {
            profile: other_id.clone(),
        },
    ));
    let offered = phone.result();
    assert_eq!(
        offered["Ok"].is_string(),
        cfg!(feature = "debug-tools"),
        "{offered}"
    );

    phone.started(runtime_act(
        phone.runtime,
        RuntimeAct::DeleteProfile { profile: other_id },
    ));
    let deleted = phone.result();
    assert!(deleted["Ok"].is_null(), "{deleted}");
    let profiles = phone.profiles_after_a_wake();
    assert_eq!(profiles.as_array().unwrap().len(), 1, "{profiles}");
    // The installation keeps at least one.
    phone.started(runtime_act(
        phone.runtime,
        RuntimeAct::DeleteProfile { profile: my_id },
    ));
    assert!(phone.result()["Err"].is_string());
    // Nobody trusts a host nobody paired.
    phone.started(runtime_act(
        phone.runtime,
        RuntimeAct::TrustingProfiles {
            host_id: vec![7; 16],
        },
    ));
    let trusting = phone.result();
    assert_eq!(trusting["Ok"], json!([]), "{trusting}");
    // A profile id that does not parse is refused.
    phone.started(runtime_act(
        phone.runtime,
        RuntimeAct::SignOut {
            profile: "not a profile".into(),
        },
    ));
    assert!(phone.result()["Err"].is_string());
}

/// Answering an offer of an account no machine made is a refusal, not a
/// machine out of reach: only an offerer that cannot be reached is said
/// apart, since the person's next step is on that machine.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn answering_an_offer_nobody_made_is_refused_through_the_c_abi() {
    let phone = Phone::start();
    for accept in [true, false] {
        let answer = c(&json!({"host_id": vec![7u8; 16], "accept": accept}).to_string());
        // SAFETY: the profile is open; the string lives for the call.
        phone.started(unsafe { amux_profile_answer_sign_in_offer(phone.profile, answer.as_ptr()) });
        let answered = phone.result();
        assert!(answered["Err"].is_string(), "accept {accept}: {answered}");
    }
    let nonsense = c("not an answer");
    // SAFETY: as above.
    phone.started(unsafe { amux_profile_answer_sign_in_offer(phone.profile, nonsense.as_ptr()) });
    assert!(phone.result()["Err"].is_string());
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
        .join(phone.id.to_str().unwrap())
        .join(node::CORE_RING);
    // Each ring segment is headed by the checkpoint it starts at; the
    // start wrote the first.
    let checkpoints = |ring: &std::path::Path| {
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
    let mut error = std::ptr::null_mut();
    // SAFETY: the runtime is live; the strings live for the call.
    assert!(unsafe { amux_runtime_feed(phone.runtime, c"\"Suspending\"".as_ptr(), &mut error) });
    assert!(
        checkpoints(&ring) > before,
        "no new segment headed by a checkpoint in {}",
        ring.display()
    );
    // SAFETY: as above.
    assert!(unsafe { amux_runtime_feed(phone.runtime, c"\"Foreground\"".as_ptr(), &mut error) });
    // SAFETY: as above.
    assert!(unsafe { amux_runtime_feed(phone.runtime, c"\"Suspending\"".as_ptr(), &mut error) });
    // SAFETY: as above.
    assert!(unsafe { amux_runtime_feed(phone.runtime, c"\"Woken\"".as_ptr(), &mut error) });
    // SAFETY: as above.
    assert!(!unsafe { amux_runtime_feed(phone.runtime, c"\"Asleep\"".as_ptr(), &mut error) });
    assert!(!error.is_null());
    // SAFETY: returned by the library, freed once.
    unsafe { amux_string_free(error) };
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
    let profile: ProfileId = phone.id.to_str().unwrap().parse().unwrap();
    // SAFETY: the runtime is live until the phone drops.
    let embedded = unsafe { &*phone.runtime }.embedded().expect("hosted");
    let host = node::HostId::from_slice(&embedded.host_id(profile).unwrap()).unwrap();
    assert_eq!(net_harness::link_log::rebinds(host), vec![]);
    // The pairing's link to the desk is up at the phone.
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
    let mut error = std::ptr::null_mut();
    // SAFETY: the runtime is live; the strings live for the call.
    let fed =
        unsafe { amux_runtime_feed(phone.runtime, c"\"NetworkChanged\"".as_ptr(), &mut error) };
    assert!(
        fed,
        "{:?}",
        (!error.is_null()).then(|| unsafe { CStr::from_ptr(error) })
    );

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
    // SAFETY: the runtime and inputs remain live for these calls.
    assert!(unsafe { amux_runtime_feed(phone.runtime, c"\"Suspending\"".as_ptr(), &mut error) });
    // SAFETY: as above.
    assert!(unsafe { amux_runtime_feed(phone.runtime, c"\"Foreground\"".as_ptr(), &mut error) });
    assert_eq!(net_harness::link_log::rebinds(host).len(), 2);
    let deadline = Instant::now() + PATIENCE;
    while ups() == before {
        assert!(
            Instant::now() < deadline,
            "the phone never linked the desk again"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn malformed_calls_are_refused_rather_than_crashing() {
    let phone = Phone::start();
    let mut error = std::ptr::null_mut();
    let not_json = c("not json");
    // SAFETY: the runtime is live; the string lives for the call.
    let chat = unsafe { amux_session_open(phone.profile, not_json.as_ptr(), &mut error) };
    assert!(chat.is_null());
    assert!(!error.is_null());
    // SAFETY: returned by the library, freed once.
    unsafe { amux_string_free(error) };
    let nobody = c(&json!({"host": [1], "agent": [2]}).to_string());
    let mut error = std::ptr::null_mut();
    // SAFETY: the runtime is live; the string lives for the call.
    let chat = unsafe { amux_session_open(phone.profile, nobody.as_ptr(), &mut error) };
    assert!(chat.is_null());
    // SAFETY: returned by the library.
    let reason = unsafe { CStr::from_ptr(error) }
        .to_str()
        .unwrap()
        .to_owned();
    assert!(reason.contains("no agent"), "{reason}");
    // SAFETY: returned by the library, freed once.
    unsafe { amux_string_free(error) };
    // SAFETY: the runtime is live; the strings live for the call.
    phone.started(unsafe {
        amux_profile_host_catalogue(phone.profile, not_json.as_ptr(), c"\"Claude\"".as_ptr())
    });
    assert!(phone.result()["Err"].is_string());
    // SAFETY: the runtime is live; the string lives for the call.
    phone.started(unsafe { amux_profile_begin_pair(phone.profile, not_json.as_ptr()) });
    assert!(phone.result()["Err"].is_string());
    // SAFETY: the runtime is live; the string lives for the call.
    phone.started(unsafe { amux_profile_answer_onboarding(phone.profile, not_json.as_ptr()) });
    assert!(phone.result()["Err"].is_string());
    // SAFETY: the runtime is live; the string lives for the call.
    phone.started(unsafe { amux_runtime_act(phone.runtime, not_json.as_ptr()) });
    assert!(phone.result()["Err"].is_string());
    // SAFETY: the runtime is live; the string lives for the call.
    let refused = take(unsafe { amux_runtime_request(phone.runtime, not_json.as_ptr()) });
    assert!(refused["Err"].is_string(), "{refused}");
    // SAFETY: the string lives for the call.
    let refused = take(unsafe { amux_request(not_json.as_ptr()) });
    assert!(refused["Err"].is_string(), "{refused}");
    // A handle that is gone answers so, at once or by a ticket no act answers.
    let gone = runtime_request(std::ptr::null(), RuntimeRequest::CancelSignIn);
    assert_eq!(gone["Err"], "the runtime has stopped", "{gone}");
    assert_eq!(runtime_act(std::ptr::null(), RuntimeAct::Settings), 0);
    let config = c("{}");
    let mut error = std::ptr::null_mut();
    // SAFETY: the strings live for the call.
    let runtime = unsafe { amux_runtime_start(config.as_ptr(), &mut error) };
    assert!(runtime.is_null());
    // SAFETY: returned by the library, freed once.
    unsafe { amux_string_free(error) };
}

fn outcome<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

/// What the loop's shape promises: the cores step on the app's queue and
/// nowhere else, and nothing calls into the app.
mod confinement {
    use super::*;

    #[test]
    #[cfg_attr(
        miri,
        ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
    )]
    fn the_cores_step_only_on_the_queue_that_steps_and_nothing_calls_the_app() {
        // Nothing in the library can call into the app: its header declares
        // no function type, and the loop's three calls are there.
        let header = include_str!(concat!(env!("OUT_DIR"), "/amux_app.h"));
        assert!(!header.contains("(*"), "a function type in the header");
        for call in [
            "amux_runtime_wake_fd(",
            "amux_runtime_step(",
            "amux_runtime_feed(",
        ] {
            assert!(header.contains(call), "{call} is missing");
        }

        // The app's queue is this thread, and nothing else steps.
        let dir = tempfile::tempdir().unwrap();
        let config = c(&json!({
            "data_dir": dir.path().join("data"),
            "device_name": "phone",
            "log_path": null,
            "discovery_scope": "",
            "lan": false,
            "lan_bind": null,
            "relay_tcp": null,
            "relay_quic": null,
            "relay_root": null,
            "tail": 50,
            "telemetry": false,
        })
        .to_string());
        let mut error = std::ptr::null_mut();
        // SAFETY: the strings live for the call.
        let runtime = unsafe { amux_runtime_start(config.as_ptr(), &mut error) };
        // A sandbox that refuses every socket fails here, even without
        // the LAN: the edge still binds a socket to dial the relay from.
        assert!(!runtime.is_null(), "{:?}", {
            // SAFETY: set by the failed start.
            unsafe { CStr::from_ptr(error) }
        });
        let queue = std::thread::current().id();
        // SAFETY: the runtime is live.
        let fd = unsafe { amux_runtime_wake_fd(runtime) };
        let readable = |within: i32| {
            let mut watched = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one live pollfd.
            unsafe {
                libc::poll(&mut watched, 1, within) == 1 && watched.revents & libc::POLLIN != 0
            }
        };
        // Stepped until the profile list came and nothing waits, the
        // descriptor reads quiet.
        let deadline = Instant::now() + PATIENCE;
        let mut profiles = Value::Null;
        loop {
            // SAFETY: the runtime is live.
            let stepped = take(unsafe { amux_runtime_step(runtime) });
            if !stepped["profiles"].is_null() {
                profiles = stepped["profiles"].clone();
            }
            let quiet = !readable(200);
            if quiet && !profiles.is_null() {
                break;
            }
            assert!(Instant::now() < deadline, "the runtime never went quiet");
        }
        let profile = profiles[0]["id"]
            .as_str()
            .unwrap()
            .parse::<ProfileId>()
            .unwrap();

        // Another thread posts work onto the profile's core and waits on it.
        let (stepped_on, stepped) = std::sync::mpsc::channel();
        // SAFETY: the runtime is live for the test.
        let (embedded, handle) = {
            let live = unsafe { live_runtime(runtime) }.unwrap();
            (
                live.embedded().expect("hosted").clone(),
                live.handle().clone(),
            )
        };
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
        assert!(readable(5_000), "nothing woke");
        std::thread::sleep(Duration::from_millis(300));
        assert!(stepped.try_recv().is_err(), "the core stepped by itself");
        // A step on this thread drains it, and the work ran here.
        let deadline = Instant::now() + PATIENCE;
        let ran_on = loop {
            // SAFETY: the runtime is live.
            take(unsafe { amux_runtime_step(runtime) });
            if let Ok(ran_on) = stepped.recv_timeout(Duration::from_millis(100)) {
                break ran_on;
            }
            assert!(Instant::now() < deadline, "the step never drained it");
        };
        assert_eq!(ran_on.unwrap(), queue);
        poster.join().unwrap();
        // SAFETY: from `amux_runtime_start`, not used again.
        unsafe { amux_runtime_stop(runtime) };
    }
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
    let config = c(&json!({
        "data_dir": data_dir,
        "device_name": "phone",
        "log_path": null,
        "discovery_scope": "",
        "lan": false,
        "lan_bind": null,
        "relay_tcp": null,
        "relay_quic": null,
        "relay_root": null,
        "tail": 50,
        "telemetry": false,
    })
    .to_string());
    for run in 1..=10 {
        let mut error = std::ptr::null_mut();
        // SAFETY: the strings live for the call.
        let runtime = unsafe { amux_runtime_start(config.as_ptr(), &mut error) };
        assert!(!runtime.is_null(), "run {run}: {:?}", {
            // SAFETY: set by the failed start.
            unsafe { CStr::from_ptr(error) }
        });
        // SAFETY: from `amux_runtime_start`, not used again.
        unsafe { amux_runtime_stop(runtime) };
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
fn the_review_page_moves_with_the_chats_deltas_through_the_c_abi() {
    let tokio = tokio::runtime::Runtime::new().unwrap();
    let net = tokio.block_on(Net::start(topology())).unwrap();
    let phone = Phone::start();
    pair_desk(&phone, &net, &tokio);
    let worker = net.agent("worker").unwrap();
    let agent = c(&json!({
        "host": worker.host_id.as_bytes().to_vec(),
        "agent": worker.id.as_bytes().to_vec(),
    })
    .to_string());
    phone.until("the desk's agent", || {
        phone.view()["sections"][0]["rows"]
            .as_array()
            .is_some_and(|rows| rows.len() == 1)
    });
    let chat = phone.open_chat(phone.profile, &agent);
    assert!(!chat.is_null());
    phone.until("the chat's frame", || {
        phone.chat(chat, |mirror| !mirror.frame.is_null())
    });
    assert!(
        phone.chat(chat, |mirror| mirror.frame["review_chip"].is_null()),
        "the row has no review"
    );
    // SAFETY: the chat is open.
    assert_eq!(take(unsafe { amux_review_page(chat) }), Value::Null);
    // With no page open there is nothing to fetch or to draw.
    // SAFETY: the chat is open.
    phone.started(unsafe { amux_review_files(chat, std::ptr::null()) });
    assert!(phone.result()["Failed"].is_string());
    // SAFETY: the chat is open.
    assert_eq!(take(unsafe { amux_review_anchor(chat, 0, 0) }), Value::Null);

    // The desk runs no reviews: the page says so, from the chat's deltas,
    // and before the open's answer.
    // SAFETY: the chat is open.
    phone.started(unsafe { amux_review_open(chat, std::ptr::null(), false) });
    assert_eq!(phone.result(), json!("Unavailable"));
    let page = phone.chat(chat, |mirror| mirror.review.clone());
    assert_eq!(page["banners"], json!(["NotOffered"]), "{page}");
    assert_eq!(page["opening"], false);
    // SAFETY: the chat is open.
    assert_eq!(take(unsafe { amux_review_page(chat) }), page);
    // SAFETY: the chat is open.
    assert_eq!(take(unsafe { amux_review_anchor(chat, 0, 3) }), Value::Null);
    let choice = c(&json!({"View": "All"}).to_string());
    // SAFETY: the chat is open; the string lives for the call.
    unsafe { amux_review_choose(chat, choice.as_ptr()) };
    // SAFETY: the chat is open; the string lives for the call.
    unsafe { amux_review_choose(chat, c"not json".as_ptr()) };
    let discard = c(&json!(["DiscardDrafts"]).to_string());
    // SAFETY: the chat is open; the string lives for the call.
    phone.started(unsafe { amux_review_edit(chat, discard.as_ptr()) });
    assert_eq!(phone.result(), json!("Unavailable"));
    // SAFETY: the chat is open; the string lives for the call.
    phone.started(unsafe { amux_review_edit(chat, c"[\"Nonsense\"]".as_ptr()) });
    assert!(phone.result()["Failed"].is_string());
    // SAFETY: the chat is open; the string lives for the call.
    phone.started(unsafe { amux_review_context(chat, c"{}".as_ptr()) });
    assert!(phone.result()["Failed"].is_string());

    // A sent review's round opens apart from the page; a host with no
    // reviews holds no round, so the chip shows its text.
    let sent = c(&json!({
        "review_id": [1, 2],
        "round": 1,
        "snapshot": "5".repeat(40),
        "comments": [{"id": [3], "revision": 1}],
    })
    .to_string());
    // SAFETY: the chat is open; the string lives for the call.
    phone.started(unsafe { amux_review_round(chat, sent.as_ptr()) });
    assert_eq!(phone.result(), Value::Null);
    // SAFETY: the chat is open; the string lives for the call.
    phone.started(unsafe { amux_review_round(chat, c"{}".as_ptr()) });
    assert_eq!(phone.result(), Value::Null);
    assert_eq!(
        phone.chat(chat, |mirror| mirror.review.clone()),
        page,
        "the open page did not move"
    );

    // A send with the review sends nothing when there is none to read.
    phone.started(chat_act(
        chat,
        json!({"SendWithReview": {"parts": [{"Text": "see the review"}]}}),
    ));
    assert!(phone.result()["Err"].is_string());
    assert!(phone.chat(chat, |mirror| {
        mirror.frame["underway"]
            .as_array()
            .is_some_and(Vec::is_empty)
    }));

    // SAFETY: the chat is open.
    unsafe { amux_review_close(chat) };
    // SAFETY: the chat is open.
    assert_eq!(take(unsafe { amux_review_page(chat) }), Value::Null);
    // SAFETY: the chat is open, and closed once.
    unsafe { amux_session_close(chat) };
    assert_eq!(CAUGHT.with(std::cell::Cell::get), 0, "a call panicked");
    drop(phone);
    tokio.block_on(net.shutdown()).unwrap();
}

#[test]
fn null_handles_read_as_nothing_and_null_results_free_as_nothing() {
    // SAFETY: null chats and fleets read as nothing.
    assert!(unsafe { amux_session_opening(std::ptr::null()) }.is_null());
    // SAFETY: as above.
    assert!(unsafe { amux_fleet_opening(std::ptr::null()) }.is_null());
    // SAFETY: a null chat or fleet ignores what it is told.
    unsafe { amux_session_toggle_run(std::ptr::null(), c"k".as_ptr()) };
    // SAFETY: as above.
    unsafe { amux_session_toggle_turn_id(std::ptr::null(), 1) };
    // SAFETY: as above.
    unsafe { amux_fleet_toggle_family(std::ptr::null(), c"[1]".as_ptr()) };
    // SAFETY: as above.
    let blob = unsafe { amux_session_blob(std::ptr::null(), c"[1]".as_ptr()) };
    assert!(blob.data.is_null() && blob.len == 0);
    // SAFETY: a null chat has no review page.
    assert!(unsafe { amux_review_page(std::ptr::null()) }.is_null());
    // SAFETY: as above.
    assert!(unsafe { amux_review_anchor(std::ptr::null(), 0, 0) }.is_null());
    // SAFETY: as above.
    unsafe { amux_review_choose(std::ptr::null(), c"{\"View\":\"All\"}".as_ptr()) };
    // SAFETY: as above.
    unsafe { amux_review_close(std::ptr::null()) };
    // SAFETY: a null chat starts no act.
    assert_eq!(
        unsafe { amux_review_open(std::ptr::null(), std::ptr::null(), false) },
        0
    );
    // SAFETY: as above.
    assert_eq!(
        unsafe { amux_review_files(std::ptr::null(), std::ptr::null()) },
        0
    );
    // SAFETY: as above.
    assert_eq!(
        unsafe { amux_review_round(std::ptr::null(), c"{}".as_ptr()) },
        0
    );
    // SAFETY: a null profile is ignored.
    unsafe { amux_profile_set_foreground(std::ptr::null(), false) };
    // SAFETY: as above.
    unsafe { amux_profile_watch_onboarding(std::ptr::null()) };
    // SAFETY: a null profile or runtime starts no act.
    assert_eq!(unsafe { amux_profile_open_pairing(std::ptr::null(), 0) }, 0);
    assert_eq!(runtime_act(std::ptr::null(), RuntimeAct::Settings), 0);
    // SAFETY: null results free as nothing.
    unsafe { amux_bytes_free(blob) };
    // SAFETY: as above.
    unsafe { amux_string_free(std::ptr::null_mut()) };
}

#[test]
fn bytes_handed_out_read_whole_and_free_once() {
    let bytes = AmuxBytes::leak(b"an attachment");
    // SAFETY: the library just handed out these bytes.
    let read = unsafe { std::slice::from_raw_parts(bytes.data, bytes.len) };
    assert_eq!(read, b"an attachment");
    // SAFETY: freed once.
    unsafe { amux_bytes_free(bytes) };
    let none = AmuxBytes::leak(&[]);
    assert_eq!(none.len, 0);
    // SAFETY: an empty slice frees like any other.
    unsafe { amux_bytes_free(none) };
}

#[test]
fn the_version_is_one_string_for_the_life_of_the_library() {
    let first = amux_version();
    // SAFETY: the library's static string.
    let version = unsafe { CStr::from_ptr(first) }.to_str().unwrap();
    assert!(!version.is_empty());
    assert_eq!(amux_version(), first, "the same pointer every time");
}

#[test]
fn a_name_field_hears_the_hosts_rule_while_it_is_typed() {
    let problem =
        |name: &str| ask(StatelessRequest::AgentNameProblem(name.to_owned()))["Ok"].clone();
    assert_eq!(problem("fix-login"), Value::Null);
    assert_eq!(problem("fix login"), json!("Characters"));
    assert_eq!(problem(""), json!("Empty"));
}

#[test]
fn a_new_agents_settings_and_picks_come_from_the_shared_view() {
    let catalogue = json!({
        "hash": [1],
        "models": [
            {"value": "astra", "display_name": "Astra", "description": "", "efforts": ["low", "high"],
             "default_effort": "low", "resolved_model": ""},
            {"value": "sol", "display_name": "", "description": "", "efforts": ["low", "medium"],
             "default_effort": "medium", "resolved_model": ""},
        ],
        "commands": [],
        "permissions": [],
        "modes": [],
        "skills": [],
    });
    let chosen = json!({"model": "astra", "effort": "high", "permission": null, "mode": null});
    let view = ask(json!({"NewAgentSettings": {"catalogue": catalogue, "chosen": chosen}}));
    let view = &view["Ok"];
    assert_eq!(view["models"][1]["display_name"], json!("sol"));
    assert_eq!(view["changeable"]["effort"], json!(true));
    let next = ask(json!({"NewAgentPick": {
        "catalogue": catalogue, "chosen": chosen, "pick": {"Model": "sol"},
    }}));
    let next = &next["Ok"];
    assert_eq!(next["model"], json!("sol"));
    assert_eq!(
        next["effort"],
        json!(null),
        "another model: its effort is not the person's pick"
    );
    let broken = ask(json!({"NewAgentSettings": {"catalogue": "{", "chosen": chosen}}));
    assert!(broken["Err"].is_string(), "{broken}");
}

#[test]
fn a_forms_problems_come_from_the_shared_view() {
    let fields = json!([
        {"name": "title", "title": "Title", "description": "", "required": true,
         "kind": {"Text": {"min_length": null, "max_length": null}}, "initial": {"Text": ""}},
        {"name": "estimate", "title": "Estimate", "description": "", "required": false,
         "kind": {"Number": {"integer": true, "minimum": 1.0, "maximum": null}}, "initial": {"Text": ""}},
        {"name": "urgent", "title": "Urgent", "description": "", "required": true,
         "kind": "Toggle", "initial": {"Toggle": false}},
    ]);
    let problems =
        |values: Value| ask(json!({"FormProblems": {"fields": fields, "values": values}}));
    assert_eq!(
        problems(json!([{"Text": " "}, {"Text": "2.5"}]))["Ok"],
        json!([
            {"field": 0, "problem": "Required"},
            {"field": 1, "problem": "NotWholeNumber"},
        ]),
        "an untouched required toggle is answered, off"
    );
    let none = problems(json!([{"Text": "Flake"}, {"Text": "3"}, {"Toggle": true}]));
    assert_eq!(none["Ok"], json!([]));
    assert!(problems(json!("{"))["Err"].is_string());
}

#[test]
fn the_composers_rules_come_from_the_shared_view() {
    let commands = json!([
        {"name": "compact", "description": "", "argument_hint": "", "source": "", "sigil": "/", "anywhere": false},
        {"name": "autopilot", "description": "", "argument_hint": "", "source": "", "sigil": "$", "anywhere": true},
    ]);
    let matches =
        ask(json!({"CommandMatches": {"commands": commands, "draft": "please use $auto"}}));
    assert_eq!(matches["Ok"][0]["command"]["name"], json!("autopilot"));
    assert_eq!(matches["Ok"][0]["picked"], json!("please use $autopilot "));
    let broken = ask(json!({"CommandMatches": {"commands": "{", "draft": "please use $auto"}}));
    assert!(broken["Err"].is_string());
    let pastes = |text: String| ask(StatelessRequest::PastesAsAttachment(text))["Ok"].clone();
    assert_eq!(pastes("line\n".repeat(8)), json!(true));
    assert_eq!(pastes("two\nlines".into()), json!(false));
    assert_eq!(
        ask(StatelessRequest::AttachmentLimit)["Ok"],
        wire::ATTACHMENT_SIZE_LIMIT
    );
}

#[test]
#[cfg_attr(
    miri,
    ignore = "colours through tree-sitter's grammars, which are C code Miri cannot run; \
              the pointers the highlight calls take and return are checked by \
              highlight_calls_take_and_return_their_strings"
)]
fn code_is_coloured_by_the_shared_view() {
    // Grammars build in the background on first use; built here, every
    // answer is settled and coloured.
    ui_code::Highlighter::shared().preload();
    let block = ask(StatelessRequest::HighlightBlock {
        code: "fn main() {}\n// done\n".into(),
        info: "rust title=main.rs".into(),
        streaming: false,
    });
    let block = &block["Ok"];
    assert_eq!(block["settled"], json!(true));
    assert_eq!(block["lines"].as_array().unwrap().len(), 2);
    assert_eq!(
        block["lines"][0][0],
        json!({"text": "fn", "kind": "Keyword"})
    );
    assert_eq!(
        block["lines"][1][0],
        json!({"text": "// done", "kind": "Comment"})
    );

    let hunks = json!([
        {"start": {"old": 3, "new": 3}, "lines": [
            {"number": 3, "kind": "Removed", "text": "    s = \"\"\""},
            {"number": 3, "kind": "Added", "text": "    n = 1"},
            {"number": 4, "kind": "Added", "text": "    t = \"\"\""},
        ]},
        {"start": {"old": 40, "new": 40}, "lines": [
            {"number": 40, "kind": "Added", "text": "    m = 2"},
        ]},
    ]);
    let patch = ask(json!({"HighlightPatch": {"path": "src/pair.py", "hunks": hunks}}));
    let patch = &patch["Ok"];
    assert_eq!(patch["settled"], json!(true));
    assert_eq!(
        patch["lines"].as_array().unwrap().len(),
        4,
        "a line for each of the hunks' lines, hunk after hunk"
    );
    let has = |line: usize, run: serde_json::Value| {
        patch["lines"][line].as_array().unwrap().contains(&run)
    };
    // The added line is read as the new file reads, outside the string the
    // removed line opened.
    assert!(has(1, json!({"text": "1", "kind": "Number"})), "{patch}");
    // The string the first hunk leaves open does not reach the second,
    // which is elsewhere in the file.
    assert!(has(3, json!({"text": "2", "kind": "Number"})), "{patch}");
}

/// The request calls' strings in and out, on paths that need no grammar,
/// so the pointer checks still cover them.
#[test]
fn request_calls_take_and_return_their_strings() {
    // No language is plain, and settled: nothing will colour it.
    let plain = ask(StatelessRequest::HighlightBlock {
        code: "fn main() {}\n// done\n".into(),
        info: String::new(),
        streaming: true,
    });
    assert_eq!(plain["Ok"]["settled"], json!(true));
    assert_eq!(
        plain["Ok"]["lines"][0],
        json!([{"text": "fn main() {}", "kind": "Plain"}])
    );
    let broken = ask(json!({"HighlightPatch": {"path": "src/pair.py", "hunks": "{"}}));
    assert!(broken["Err"].is_string(), "{broken}");
    // SAFETY: a null request is answered, not read.
    let none = take(unsafe { amux_request(std::ptr::null()) });
    assert!(none["Err"].is_string(), "{none}");
    // SAFETY: as above.
    let none = take(unsafe { amux_runtime_request(std::ptr::null(), std::ptr::null()) });
    assert!(none["Err"].is_string(), "{none}");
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
    let runtime = Box::into_raw(attach(&door).unwrap());
    let queue = Queue::start(runtime);
    let listed = |queue: &Queue, count: usize| {
        let deadline = Instant::now() + PATIENCE;
        loop {
            assert!(
                Instant::now() < deadline,
                "the app never heard {count} profiles"
            );
            if let Ok(stepped) = queue.stepped.recv_timeout(Duration::from_millis(200))
                && stepped["profiles"]
                    .as_array()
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
        let other = client::Installation::connect(&door, client::Surface::Terminal)
            .await
            .unwrap();
        other
            .create_profile(wire::CreateProfileRequest { label: None })
            .await
            .unwrap();
    });
    listed(&queue, 2);

    drop(queue);
    // SAFETY: from `attach`, not used again.
    unsafe { amux_runtime_stop(runtime) };
    tokio.block_on(net.shutdown()).unwrap();
}

/// The profile's pairing window is followed across a daemon restart: a
/// window opened again afterwards is handed over as open, as the Mac app
/// needs to say when a phone pairs with it.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn an_attached_app_follows_its_pairing_window_after_the_daemon_restarts() {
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
    let runtime = Box::into_raw(attach(&door).unwrap());
    let queue = Queue::start(runtime);
    let id = c(&net.host("desk").unwrap().profile.to_string());
    let mut error = std::ptr::null_mut();
    // SAFETY: the runtime is live; the strings live for the call.
    let profile = unsafe { amux_profile_open(runtime, id.as_ptr(), &mut error) };
    assert!(!profile.is_null());
    // SAFETY: the profile is open.
    let fleet = unsafe { amux_profile_fleet_id(profile) };
    let mut kept = Kept::default();
    let open = |kept: &mut Kept| {
        kept.until(&queue, fleet, "the window open", |kept| {
            kept.pairing
                .iter()
                .any(|status| status["active"] == true)
                .then_some(())
        });
    };
    // SAFETY: the profile is open.
    let window = kept.answer(&queue, fleet, unsafe {
        amux_profile_open_pairing(profile, 60)
    });
    assert!(window["Ok"]["pin"].is_string(), "{window}");
    open(&mut kept);

    tokio.block_on(net.stop_daemon("desk")).unwrap();
    tokio.block_on(net.restart_daemon("desk")).unwrap();
    kept.pairing.clear();
    // The window went with the daemon; the app renews it.
    let renewed = loop {
        // SAFETY: the profile is open.
        let answered = kept.answer(&queue, fleet, unsafe {
            amux_profile_open_pairing(profile, 60)
        });
        if answered["Ok"].is_object() {
            break answered;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(renewed["Ok"]["pin"].is_string(), "{renewed}");
    open(&mut kept);

    drop(queue);
    // SAFETY: from `amux_profile_open` and `attach`, not used again.
    unsafe {
        amux_profile_close(profile);
        amux_runtime_stop(runtime);
    }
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
    let runtime = Box::into_raw(attach(&door).unwrap());
    let queue = Queue::start(runtime);
    let profiles = loop {
        let stepped = queue
            .stepped
            .recv_timeout(PATIENCE)
            .expect("a step hands over the profile list");
        if !stepped["profiles"].is_null() {
            break stepped["profiles"].clone();
        }
    };
    let profiles = profiles.as_array().unwrap().clone();
    assert_eq!(profiles.len(), 1, "{profiles:?}");
    let desk_profile = net.host("desk").unwrap().profile.to_string();
    assert_eq!(profiles[0]["id"], desk_profile);
    assert_eq!(profiles[0]["account"]["binding"], "Unbound");

    let id = c(&desk_profile);
    let mut error = std::ptr::null_mut();
    // SAFETY: the runtime is live; the strings live for the call.
    let profile = unsafe { amux_profile_open(runtime, id.as_ptr(), &mut error) };
    assert!(!profile.is_null());
    // SAFETY: the profile is open.
    let fleet = unsafe { amux_profile_fleet_id(profile) };
    // SAFETY: as above.
    let mut shown = take(unsafe { amux_fleet_opening(profile) }).to_string();
    let deadline = Instant::now() + PATIENCE;
    while !shown.contains("worker") {
        assert!(
            Instant::now() < deadline,
            "the fleet never showed the worker: {shown}"
        );
        if let Ok(stepped) = queue.stepped.recv_timeout(Duration::from_millis(200)) {
            for moved in stepped["fleets"].as_array().into_iter().flatten() {
                if moved["fleet"] == fleet {
                    shown = moved["delta"].to_string();
                }
            }
        }
    }

    // The roster is the hosted installation's own, which a daemon keeps.
    // SAFETY: the profile is open.
    let ticket = unsafe { amux_profile_roster(profile) };
    let answer = loop {
        let stepped = queue
            .stepped
            .recv_timeout(PATIENCE)
            .expect("the roster's answer comes with a step");
        if let Some(answer) = stepped["answers"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|answer| answer["ticket"] == ticket)
        {
            break answer["json"].as_str().unwrap().to_owned();
        }
    };
    assert!(answer.contains("attached to amux"), "{answer}");

    drop(queue);
    // SAFETY: from `amux_profile_open` and `attach`, not used again.
    unsafe {
        amux_profile_close(profile);
        amux_runtime_stop(runtime);
    }
    tokio.block_on(net.shutdown()).unwrap();
}

/// What an attached app's queue handed back, kept until a test reads it.
#[derive(Default)]
struct Kept {
    answers: HashMap<u64, Value>,
    onboarding: Vec<Value>,
    pairing: Vec<Value>,
    sign_in_codes: Vec<Value>,
}

impl Kept {
    fn keep(&mut self, stepped: &Value, fleet: u64) {
        for answer in stepped["answers"].as_array().into_iter().flatten() {
            let json = serde_json::from_str(answer["json"].as_str().unwrap()).unwrap();
            self.answers
                .insert(answer["ticket"].as_u64().unwrap(), json);
        }
        for moved in stepped["onboarding"].as_array().into_iter().flatten() {
            assert_eq!(moved["fleet"], fleet, "only the open profile is followed");
            self.onboarding.push(moved["onboarding"].clone());
        }
        for moved in stepped["pairing"].as_array().into_iter().flatten() {
            assert_eq!(moved["fleet"], fleet);
            self.pairing.push(moved["status"].clone());
        }
        if !stepped["sign_in_code"].is_null() {
            self.sign_in_codes.push(stepped["sign_in_code"].clone());
        }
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
            assert!(Instant::now() < deadline, "never saw {what}");
            if let Ok(stepped) = queue.stepped.recv_timeout(Duration::from_millis(100)) {
                self.keep(&stepped, fleet);
            }
        }
    }

    fn answer(&mut self, queue: &Queue, fleet: u64, ticket: u64) -> Value {
        assert_ne!(ticket, 0, "the act did not start");
        self.until(queue, fleet, "the act's answer", |kept| {
            kept.answers.remove(&ticket)
        })
    }
}

/// The Mac app sets the Mac up through the attached runtime: it is counted
/// as the Mac app opening, follows the daemon's steps and answers them as
/// the Mac app, reads and changes the settings, and holds a pairing window
/// that takes the PIN or the QR code's link while it follows its status.
#[test]
#[cfg_attr(
    miri,
    ignore = "starts an installation: SQLite's C code, files and sockets, which Miri cannot run"
)]
fn an_attached_mac_app_sets_up_through_the_c_abi() {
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
    let runtime = Box::into_raw(attach(&door).unwrap());
    let queue = Queue::start(runtime);
    let id = c(&net.host("desk").unwrap().profile.to_string());
    let mut error = std::ptr::null_mut();
    // SAFETY: the runtime is live; the strings live for the call.
    let profile = unsafe { amux_profile_open(runtime, id.as_ptr(), &mut error) };
    assert!(!profile.is_null());
    // SAFETY: the profile is open.
    let fleet = unsafe { amux_profile_fleet_id(profile) };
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
    // SAFETY: the profile is open.
    unsafe { amux_profile_watch_onboarding(profile) };
    let first = kept.until(&queue, fleet, "the steps", |kept| kept.onboarding.pop());
    assert_eq!(first["view"]["opens_at"], "pair_phone", "{first}");
    assert!(
        first["open"]
            .as_array()
            .unwrap()
            .contains(&json!("pair_phone"))
    );
    // The shared rules say what follows a step.
    let next = |after: Value| {
        ask(json!({"OnboardingNext": {"onboarding": first, "after": after, "finishing": false}}))
            ["Ok"]
            .clone()
    };
    // Keeping the desk reachable is not needed without a supervisor.
    assert_eq!(next(json!("pair_phone")), "sign_in", "{first}");
    // None starts from the beginning.
    assert_eq!(next(Value::Null), "pair_phone");

    // Answers are counted as the Mac app's, and the steps after each come
    // back with it and with the next step.
    for answer in [
        json!({"Shown": "pair_phone"}),
        json!({"Skip": "repositories"}),
    ] {
        let answer = c(&answer.to_string());
        // SAFETY: the profile is open; the string lives for the call.
        let ticket = unsafe { amux_profile_answer_onboarding(profile, answer.as_ptr()) };
        let answered = kept.answer(&queue, fleet, ticket);
        assert!(answered["Ok"]["steps"].is_array(), "{answered}");
    }
    kept.until(&queue, fleet, "the repositories skipped", |kept| {
        kept.onboarding
            .iter()
            .flat_map(|state| state["steps"].as_array().into_iter().flatten())
            .any(|step| step["step"] == "repositories" && step["state"] == "skipped")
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
    let settings = kept.answer(&queue, fleet, runtime_act(runtime, RuntimeAct::Settings));
    assert!(
        !settings["Ok"]["host_name"].as_str().unwrap().is_empty(),
        "{settings}"
    );
    let changed = kept.answer(
        &queue,
        fleet,
        runtime_act(runtime, json!({"UpdateSettings": {"keep_awake": false}})),
    );
    assert_eq!(changed["Ok"]["keep_awake"], false, "{changed}");

    // One window takes the PIN or the QR code's link, and its status is
    // handed over while it is open.
    // SAFETY: the profile is open.
    let window = kept.answer(&queue, fleet, unsafe {
        amux_profile_open_pairing(profile, 60)
    });
    let pin = window["Ok"]["pin"].as_str().unwrap();
    assert_eq!(pin.len(), 6, "{window}");
    assert!(
        window["Ok"]["qr_link"].as_str().unwrap().contains("/p#"),
        "{window}"
    );
    kept.until(&queue, fleet, "the window open", |kept| {
        kept.pairing
            .iter()
            .any(|status| status["active"] == true)
            .then_some(())
    });
    // SAFETY: the profile is open.
    let closed = kept.answer(&queue, fleet, unsafe {
        amux_profile_close_pairing(profile)
    });
    assert!(closed["Err"].is_null(), "{closed}");

    // The browser's sign-in link needs an account.
    let link = kept.answer(
        &queue,
        fleet,
        runtime_act(
            runtime,
            RuntimeAct::WebSignInLink {
                profile: id.to_str().unwrap().to_owned(),
                path: "/offer".into(),
            },
        ),
    );
    assert!(link["Err"].is_string(), "a signed-out profile: {link}");

    drop(queue);
    // SAFETY: from `amux_profile_open` and `attach`, not used again.
    unsafe {
        amux_profile_close(profile);
        amux_runtime_stop(runtime);
    }
    tokio.block_on(net.shutdown()).unwrap();
}

/// The Mac app signs in through the daemon's `InstallationService.SignIn`
/// device flow (`RuntimeAct::SignIn`), receives the browser approval URL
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
    let runtime = Box::into_raw(attach(&door).unwrap());
    let queue = Queue::start(runtime);
    let sign_in = RuntimeAct::SignIn {
        profile: Some(net.host("desk").unwrap().profile.to_string()),
        cloud_url: Some(relay.url().to_owned()),
    };
    let mut kept = Kept::default();

    // First attempt: receives a browser approval code, then cancels cleanly.
    let cancelled_ticket = runtime_act(runtime, &sign_in);
    assert_ne!(cancelled_ticket, 0);
    let code = kept.until(&queue, 0, "first device code", |kept| {
        kept.sign_in_codes.pop()
    });
    assert_eq!(code["ticket"], cancelled_ticket);
    assert!(
        code["verification_uri_complete"]
            .as_str()
            .unwrap()
            .contains("userCode="),
        "{code}"
    );
    let cancelling = runtime_request(runtime, RuntimeRequest::CancelSignIn);
    assert!(cancelling["Ok"].is_null(), "{cancelling}");
    let cancelled = kept.answer(&queue, 0, cancelled_ticket);
    assert_eq!(cancelled["Err"], "cancelled", "{cancelled}");

    // Second attempt: approved in the browser, signs the profile in.
    let ticket = runtime_act(runtime, &sign_in);
    assert_ne!(ticket, 0);
    let code = kept.until(&queue, 0, "second device code", |kept| {
        kept.sign_in_codes.pop()
    });
    assert_eq!(code["ticket"], ticket);
    let user_code = code["user_code"].as_str().unwrap().to_owned();
    relay.approve_device(&user_code, "ada");
    let signed_in = kept.answer(&queue, 0, ticket);
    assert_eq!(
        signed_in["Ok"]["account"]["binding"], "SignedIn",
        "{signed_in}"
    );
    assert_eq!(
        signed_in["Ok"]["account"]["email"], "ada@example.com",
        "{signed_in}"
    );

    drop(queue);
    // SAFETY: from `attach`, not used again.
    unsafe { amux_runtime_stop(runtime) };
    tokio.block_on(net.shutdown()).unwrap();
}

//! The phone journey driver: starts a served topology with `testnet serve`,
//! installs the debug app fresh on the leased simulator and launches it with
//! its door, the net's discovery scope, a loopback direct-link listener and,
//! when the net has one, the served relay. It then acts only as a person
//! would, through door verbs a person's action maps to: tap, type, paste,
//! and pair by the link or code the machine printed. It judges
//! by what the hosts recorded (the served net's Chat, Inventory and
//! ProviderInput verbs) and by compared screens: what VoiceOver says of them
//! against `journeys/goldens/phone/<story>/<label>.said.txt`. Each compared
//! screen is photographed too, into the run's `actual/`, for a person to look
//! at; no picture is compared, since a simulator's display depends on the Mac
//! drawing it. Stories supply the acts and the assertions;
//! `UPDATE_JOURNEY_GOLDENS=1` rewrites the records that differ. The
//! accessibility audit and the performance suite drive the app through the
//! same driver.

use std::fs::File;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{OnceLock, mpsc};
use std::time::{Duration, Instant};

use net_harness::Binaries;
use net_harness::door::{Control, Readiness};
use serde_json::{Value, json};

use super::device::Phone;
use super::driver::{Client, Driver, Tab};
use super::golden::{self, Goldens};
use super::{Record, Story, door, root};

pub(crate) const BUNDLE_ID: &str = "sh.amux.app";

pub(crate) fn device_bundle_id() -> String {
    std::env::var("AMUX_IOS_BUNDLE_ID")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| BUNDLE_ID.to_owned())
}

pub(crate) fn device_app_name() -> &'static str {
    if device_bundle_id() != BUNDLE_ID {
        "AmuxPerf.app"
    } else {
        "Amux.app"
    }
}
/// The pinned simulator kind every phone journey runs on.
const SIMULATOR: &str = "golden";
/// One fixed place, so every path the phone draws (an agent's working
/// directory, an ask's scope) is the same on every run and every machine.
/// Short: daemons bind Unix sockets under it. Journeys in other checkouts
/// wait for it on the lock.
pub(crate) const SCRATCH_DIR: &str = "/tmp/amux-phone-journey";
const SCRATCH_LOCK: &str = "/tmp/amux-phone-journey.lock";
/// The served machines say what they did with each link and stream, so a
/// reconciliation that took longer than its round trips can be read from
/// their side too; a caller's own filter wins.
const RUST_LOG: &str = "info,link_layer::link=debug,node::services::reachability=debug,link_layer::routing=debug,node::sources=debug,link_layer::dispatcher=debug,node::edge::peer=debug";

/// What a driven launch is told: its door, the net's discovery scope and
/// the machines its browser may report, loopback direct links and, when the
/// net has one, the served relay by both its carriers. A `relay_quic` address stands in for the relay's own, a gate in
/// front of it, and leaves the plaintext TCP carrier out: a measurement
/// wants the carrier a phone away from home uses, and the fallback, dialled
/// a moment later on loopback, would win the race against a gated dial.
fn launch_arguments(
    ready: &Readiness,
    scope: &str,
    found: &[String],
    door_port: u16,
    relay_quic: Option<&str>,
) -> Vec<String> {
    let mut arguments = vec!["-amux-door-port".to_owned(), door_port.to_string()];
    arguments.extend([
        "-amux-discovery-scope".to_owned(),
        scope.to_owned(),
        "-amux-discover-only".to_owned(),
        found.join(","),
        "-amux-lan-bind".to_owned(),
        "127.0.0.1:0".to_owned(),
        // The fleet's offer of notifications, put away as a person who
        // answered it once would have: the screens the journeys read are
        // the list's.
        "-notificationsOfferDeclined".to_owned(),
        "YES".to_owned(),
    ]);
    if let Some(cloud) = &ready.cloud_url
        && (ready.relay_tcp.is_some() || ready.relay_quic.is_some())
    {
        arguments.extend([
            "-amux-scripted-cloud".to_owned(),
            "-amux-relay".to_owned(),
            cloud.clone(),
        ]);
        if let Some(tcp) = ready.relay_tcp
            && relay_quic.is_none()
        {
            arguments.extend(["-amux-relay-tcp".to_owned(), tcp.to_string()]);
        }
        if let (Some(quic), Some(root)) = (ready.relay_quic, &ready.relay_root) {
            arguments.extend([
                "-amux-relay-quic".to_owned(),
                relay_quic.map_or_else(|| quic.to_string(), str::to_owned),
                "-amux-relay-root".to_owned(),
                root.clone(),
            ]);
        }
    }
    arguments
}

/// What a screen reader finds on the screen, in the order it reads it.
///
/// A name asked for is the whole of what an element is called, or the part
/// before the first comma: an agent's row, "work, Working, desk", is "work".
/// Where several things are called the same, one that does something comes
/// before words.
#[derive(Clone, Debug, Default)]
pub(crate) struct Drawn {
    page: String,
    elements: Vec<Value>,
}

impl Drawn {
    /// What the app's door reported.
    pub(crate) fn new(state: &Value) -> Drawn {
        Drawn {
            page: state["screen"].as_str().unwrap_or_default().to_owned(),
            elements: state["elements"].as_array().cloned().unwrap_or_default(),
        }
    }

    /// Which page the app says is in front: `agents`, `hosts`,
    /// `conversation` and so on.
    pub(crate) fn page(&self) -> &str {
        &self.page
    }

    pub(crate) fn on(&self, page: &str) -> bool {
        self.page == page
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Value> {
        self.elements.iter()
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.iter().map(called)
    }

    /// Everything called `name`, in reading order.
    pub(crate) fn all(&self, name: &str) -> impl Iterator<Item = &Value> {
        self.iter().filter(move |element| {
            called(element)
                .strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(", "))
        })
    }

    pub(crate) fn get(&self, name: &str) -> Option<&Value> {
        self.all(name)
            .min_by_key(|element| (is_words(element), called(element) != name))
    }

    /// What an element of this screen is called in full, and which it is of
    /// those called just that: how the door is told of it.
    pub(crate) fn place<'a>(&'a self, found: &'a Value) -> (&'a str, usize) {
        let same = self.iter().filter(|it| called(it) == called(found));
        let nth = same.take_while(|it| !std::ptr::eq(*it, found)).count();
        (called(found), nth)
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// What is said of `name` beside what it is called: a field's text.
    pub(crate) fn value(&self, name: &str) -> &str {
        self.get(name)
            .and_then(|element| element["value"].as_str())
            .unwrap_or_default()
    }

    /// It is drawn, and not off.
    pub(crate) fn enabled(&self, name: &str) -> bool {
        self.get(name)
            .is_some_and(|element| element["enabled"] != false)
    }

    pub(crate) fn selected(&self, name: &str) -> bool {
        self.get(name)
            .is_some_and(|element| element["selected"] == true)
    }

    /// Whether what folds out under `name` is out; None where nothing does.
    pub(crate) fn open(&self, name: &str) -> Option<bool> {
        self.get(name)?["open"].as_bool()
    }

    /// Something on the screen says `text`.
    pub(crate) fn says(&self, text: &str) -> bool {
        self.count(text) > 0
    }

    /// How many elements say `text`.
    pub(crate) fn count(&self, text: &str) -> usize {
        self.iter()
            .filter(|element| {
                [&element["name"], &element["value"]]
                    .iter()
                    .any(|said| said.as_str().is_some_and(|said| said.contains(text)))
            })
            .count()
    }

    /// The screen as its golden holds it.
    pub(crate) fn record(&self) -> String {
        golden::screen(&self.elements)
    }
}

fn called(element: &Value) -> &str {
    element["name"].as_str().unwrap_or_default()
}

fn is_words(element: &Value) -> bool {
    matches!(element["role"].as_str(), Some("text" | "heading"))
}

/// How a request to the app's door failed: refused by the app, or never
/// answered.
#[derive(Debug)]
pub(crate) enum AppError {
    Refused(String),
    Unreachable(String),
}

impl From<AppError> for String {
    fn from(error: AppError) -> String {
        match error {
            AppError::Refused(said) | AppError::Unreachable(said) => said,
        }
    }
}

/// `command`'s output, or its failure, within `timeout`.
pub(crate) fn run_within(mut command: Command, timeout: Duration) -> Result<String, String> {
    let described = format!("{command:?}");
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("{described}: {error}"))?;
    let read = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut said = String::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_string(&mut said);
            }
            said
        })
    };
    let stdout = read(
        child
            .stdout
            .take()
            .map(|pipe| Box::new(pipe) as Box<dyn std::io::Read + Send>),
    );
    let stderr = read(
        child
            .stderr
            .take()
            .map(|pipe| Box::new(pipe) as Box<dyn std::io::Read + Send>),
    );
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "{described} took longer than {}s",
                timeout.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let (stdout, stderr) = (
        stdout.join().unwrap_or_default(),
        stderr.join().unwrap_or_default(),
    );
    if status.success() {
        Ok(stdout)
    } else {
        Err(format!("{described}: {status}: {}", stderr.trim()))
    }
}

pub(crate) fn simctl(args: &[&str], timeout: Duration) -> Result<String, String> {
    let mut command = Command::new("xcrun");
    command.arg("simctl").args(args);
    run_within(command, timeout)
}

/// The udid of the device the golden kind means: the one this command
/// leased, present, booted and pinned by the simulator pool's own tool.
pub(crate) fn golden_udid() -> Result<String, String> {
    golden_device().map(|(_, udid)| udid)
}

/// The golden device's name and udid.
pub(crate) fn golden_device() -> Result<(String, String), String> {
    let mut command = Command::new(root().join("scripts/py"));
    command
        .args(["-B", "apps/apple/Tools/ios_simulators.py", SIMULATOR])
        .current_dir(root());
    let said = run_within(command, Duration::from_secs(1800))?;
    // `golden (amux-iphone-1): <udid> (iOS 27.2, booted, ...)`
    said.lines()
        .find_map(|line| {
            let rest = line.strip_prefix(&format!("{SIMULATOR} ("))?;
            let (name, rest) = rest.split_once("): ")?;
            let udid = rest.split_whitespace().next()?;
            Some((name.to_owned(), udid.to_owned()))
        })
        .ok_or_else(|| format!("the simulator pool named no {SIMULATOR} device: {said}"))
}

/// The debug app built for the simulator.
pub(crate) fn debug_app() -> PathBuf {
    root().join("target/ios/Debug-iphonesimulator/Amux.app")
}

fn free_port() -> Result<u16, String> {
    let probe = TcpListener::bind("127.0.0.1:0").map_err(|error| error.to_string())?;
    probe
        .local_addr()
        .map(|address| address.port())
        .map_err(|error| error.to_string())
}

/// What must be undone when a run is stopped from outside, by the bound its
/// recipe puts on it or by Ctrl+C: the app on its simulator and the served net.
static UNDO: OnceLock<std::sync::Mutex<Option<(Target, SocketAddr)>>> = OnceLock::new();

fn undo_on_terminate() {
    let undo = UNDO.get_or_init(|| std::sync::Mutex::new(None));
    static WATCHING: OnceLock<()> = OnceLock::new();
    WATCHING.get_or_init(|| {
        std::thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            if runtime.block_on(os::signal::terminated()).is_err() {
                return;
            }
            if let Some((target, control)) = undo.lock().ok().and_then(|held| held.clone()) {
                let _ = target.terminate();
                let _ = door(control, &Control::Shutdown, Duration::from_secs(10));
            }
            std::process::exit(143);
        });
    });
}

/// Something other than devicectl that launches the app on a phone with the
/// arguments and environment given: Instruments, to record the launch.
pub(crate) type Launcher = Box<dyn FnOnce(&[String], &[(&str, &str)]) -> Result<(), String>>;

/// What a run drives the app on: a simulator by its udid, or the phone
/// plugged into this Mac.
#[derive(Clone, Debug)]
pub(crate) enum Target {
    Simulator(String),
    Phone(Phone),
}

impl Target {
    fn terminate(&self) -> Result<(), String> {
        match self {
            Target::Simulator(udid) => {
                simctl(&["terminate", udid, BUNDLE_ID], Duration::from_secs(60)).map(|_| ())
            }
            Target::Phone(phone) => phone.terminate(),
        }
    }
}

/// Where a run serves its net from, writes what it found and finds its
/// goldens, and the build it installs.
pub(crate) struct Setup {
    pub topology: PathBuf,
    pub output: PathBuf,
    pub goldens: PathBuf,
    pub app: PathBuf,
}

pub(crate) struct PhoneJourney {
    /// The simulator's udid, or the phone's as xctrace names it.
    pub udid: String,
    /// The phone plugged in, when the run drives one rather than a
    /// simulator.
    pub phone: Option<Phone>,
    pub output: PathBuf,
    goldens: Goldens,
    /// Whether every launch turns the app's reduce-transparency setting on,
    /// so each frosted surface is drawn flat. The render server finishes
    /// glass after the app has drawn, on its own schedule, and a photograph
    /// at any fixed moment shows one stage or another of that work; drawn
    /// flat, a journey's pictures show each screen finished. A run that
    /// measures the app as it ships turns this off before it launches.
    pub flat: bool,
    /// The build installed: the debug app, or the optimised one the
    /// performance suite measures.
    build: PathBuf,
    topology: Value,
    /// The binaries the served net runs, which a person at one of its
    /// machines runs too.
    binaries: Binaries,
    _lock: File,
    process: Option<Child>,
    pub ready: Readiness,
    pub record: Record,
    /// The app's door's port: on this Mac's loopback for a simulator, on
    /// the phone's link address for a phone.
    pub port: u16,
    /// The process id the app was launched as, on this Mac for a simulator
    /// or on the phone, for a profile to attach to or be filtered by.
    pub pid: u32,
    /// What launches the app on a phone next time, once, in devicectl's place.
    through: Option<Launcher>,
}

impl PhoneJourney {
    /// A gate in front of a host's LAN listener, to be dialled in its place.
    pub(crate) fn gate(&mut self, host: &str) -> Result<String, String> {
        let gate = Control::LanGate {
            host: host.to_owned(),
        };
        let reply = self.request(gate, None)?;
        let addr = reply["addr"].as_str().ok_or("the gate has no address")?;
        Ok(addr.to_owned())
    }

    /// Pairs with a host by the link it prints, with its gate's address in
    /// place of its own, so the pairing and every link after it cross the gate.
    pub(crate) fn pair_through(&mut self, host: &str, gate: &str) -> Result<(), String> {
        let (mut pairing, link) = self.pairing_link(host)?;
        let gated = gated_link(&link, gate)?;
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut warned = false;
        loop {
            match self.pair(&gated) {
                Ok(_) => break,
                Err(AppError::Refused(error)) => {
                    if Instant::now() > deadline {
                        pairing.kill();
                        return Err(error);
                    }
                    if !warned {
                        eprintln!(
                            "waiting for phone to discover {host} over Bonjour (if Local Network prompt is shown, tap Allow)..."
                        );
                        warned = true;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
                Err(error) => {
                    pairing.kill();
                    return Err(error.into());
                }
            }
        }
        pairing.wait(Duration::from_secs(30))
    }

    pub(crate) fn start(story: &Story, target: &Target) -> Result<PhoneJourney, String> {
        let root = root();
        let declared = story
            .phone_topology
            .as_deref()
            .or(story.topology.as_deref())
            .ok_or("the story names no topology")?;
        PhoneJourney::serve(
            Setup {
                topology: root.join(declared),
                output: root.join("target/journeys/phone").join(&story.id),
                goldens: root.join("journeys/goldens/phone").join(&story.id),
                app: match target {
                    Target::Simulator(_) => debug_app(),
                    Target::Phone(_) => root.join("target/ios/Debug-iphoneos/Amux.app"),
                },
            },
            target,
        )
    }

    pub(crate) fn serve(setup: Setup, target: &Target) -> Result<PhoneJourney, String> {
        let root = root();
        let topology_path = setup.topology;
        let named = |error: &dyn std::fmt::Display| format!("{}: {error}", topology_path.display());
        let topology: Value = serde_json::from_str(
            &std::fs::read_to_string(&topology_path).map_err(|error| named(&error))?,
        )
        .map_err(|error| named(&error))?;
        let output = setup.output;
        let _ = std::fs::remove_dir_all(&output);
        std::fs::create_dir_all(&output).map_err(|error| error.to_string())?;
        let lock = File::create(SCRATCH_LOCK).map_err(|error| error.to_string())?;
        lock.lock().map_err(|error| error.to_string())?;
        let scratch = Path::new(SCRATCH_DIR);
        let _ = std::fs::remove_dir_all(scratch);
        std::fs::create_dir_all(scratch).map_err(|error| error.to_string())?;
        let binaries = Binaries::for_driver()?;
        let testnet = std::env::current_exe().map_err(|error| error.to_string())?;
        let mut command = Command::new(&testnet);
        command
            .arg("serve")
            .arg(&topology_path)
            .arg("--root-in")
            .arg(scratch)
            .current_dir(&root)
            .env_remove("AMUX_LOG")
            .env_remove("AMUX_CONFIG")
            .env("TMPDIR", scratch)
            .env("TMP", scratch)
            .env("TEMP", scratch)
            .env("AMUX_TEST_DISCOVERY_MODE", "disabled")
            // Terminals run one shell on every Mac, not this one's.
            .env("SHELL", "/bin/zsh")
            .env("ZDOTDIR", root.join("journeys/fixtures/shell"))
            .env("RUST_LOG", rust_log())
            .env(net_harness::PREBUILT_ENV, binaries.dir())
            .stdout(Stdio::piped())
            .stderr(File::create(output.join("testnet.log")).map_err(|error| error.to_string())?);
        if let Target::Phone(phone) = target {
            // What the phone dials (the machines' gates, the relay's, the
            // account service) listens on the Mac's side of its USB link.
            // Each host is advertised at a gate on that address too: the
            // hosts listen on loopback, which the phone cannot reach.
            command
                .arg("--client-ip")
                .arg(phone.mac_address.to_string())
                .arg("--gated-lan");
        }
        let mut process = command
            .spawn()
            .map_err(|error| format!("testnet serve: {error}"))?;
        let stdout = process.stdout.take().expect("piped");
        let (sent, readiness) = mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = BufReader::new(stdout).read_line(&mut line);
            let _ = sent.send(line);
        });
        let ready = match readiness.recv_timeout(Duration::from_secs(120)) {
            Ok(line) if !line.is_empty() => serde_json::from_str::<Readiness>(&line)
                .map_err(|error| format!("readiness: {error}")),
            Ok(_) => Err("testnet exited before readiness".to_owned()),
            Err(_) => Err("testnet readiness timed out".to_owned()),
        };
        let ready = match ready {
            Ok(ready) => ready,
            Err(error) => {
                let _ = process.kill();
                let _ = process.wait();
                return Err(error);
            }
        };
        undo_on_terminate();
        if let Some(undo) = UNDO.get()
            && let Ok(mut held) = undo.lock()
        {
            *held = Some((target.clone(), ready.control));
        }
        let mut record = Record::default();
        record
            .actions
            .push(format!("ready control={}", ready.control));
        let (udid, phone) = match target {
            Target::Simulator(udid) => (udid.clone(), None),
            Target::Phone(phone) => (phone.udid.clone(), Some(phone.clone())),
        };
        // The goldens are the simulator's screen; a phone's is another size.
        let goldens = Goldens::new(&output, phone.is_none().then_some(setup.goldens));
        Ok(PhoneJourney {
            udid,
            phone,
            goldens,
            flat: true,
            build: setup.app,
            output,
            topology,
            binaries,
            _lock: lock,
            process: Some(process),
            ready,
            record,
            port: 0,
            pid: 0,
            through: None,
        })
    }

    // --- the phone -------------------------------------------------------

    /// The app, installed fresh so no earlier run's identity or trust is on
    /// the phone, launched against this net.
    pub(crate) fn launch(&mut self, launch: Launch) -> Result<(), String> {
        if let Some(phone) = &self.phone {
            phone.terminate()?;
            phone.install(&self.build)?;
            let mut launch = launch;
            launch
                .extra
                .extend(super::device::FRESH_START.map(str::to_owned));
            return self.relaunch(launch);
        }
        if self.running() {
            simctl(
                &["terminate", &self.udid, BUNDLE_ID],
                Duration::from_secs(60),
            )?;
        }
        let _ = simctl(
            &["uninstall", &self.udid, BUNDLE_ID],
            Duration::from_secs(120),
        );
        simctl(
            &["install", &self.udid, self.build.to_string_lossy().as_ref()],
            Duration::from_secs(300),
        )?;
        self.relaunch(launch)
    }

    /// The same installation launched again, as a person reopens it. Its
    /// browser reports the machines named in `found`, every one of the
    /// net's when nothing is said. A `relay_quic` address is dialled in the
    /// relay's place, QUIC only. When the topology puts any host behind a
    /// router, on a network of its own, the phone dials the relay through
    /// the net's gate unless told otherwise: the relay then sees the phone
    /// at the gate's socket, which takes datagrams from the relay alone, so
    /// no host punches to it.
    pub(crate) fn relaunch(&mut self, launch: Launch) -> Result<(), String> {
        let mut relay_quic = launch.relay_quic;
        let routed = self.topology["hosts"]
            .as_array()
            .is_some_and(|hosts| hosts.iter().any(|host| truthy(&host["router"])));
        if relay_quic.is_none() && routed {
            let reply = self.request(Control::RelayGate {}, None)?;
            relay_quic = reply["addr"].as_str().map(str::to_owned);
        }
        let scope = self.topology["scope"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let found = launch.found.unwrap_or_else(|| {
            self.ready
                .hosts
                .iter()
                .map(|host| host.host_id.to_string())
                .collect()
        });
        self.port = free_port()?;
        let mut arguments = launch_arguments(
            &self.ready,
            &scope,
            &found,
            self.port,
            relay_quic.as_deref(),
        );
        if !launch.first_run {
            arguments.extend(["-localNetworkExplained".to_owned(), "YES".to_owned()]);
        }
        arguments.extend(launch.extra);
        if let Some(phone) = &self.phone {
            // The phone's link socket dials out from where it is bound, so it
            // binds the phone's address on the USB link, and the door listens
            // there for the Mac.
            let address = SocketAddr::from((phone.address, 0)).to_string();
            if let Some(bind) = arguments
                .iter()
                .position(|argument| argument == "-amux-lan-bind")
            {
                arguments[bind + 1] = address;
            }
            arguments.extend(["-amux-door-bind".to_owned(), phone.address.to_string()]);
            let log = rust_log();
            let environment = [("RUST_LOG", log.as_str())];
            let phone = phone.clone();
            match self.through.take() {
                Some(through) => {
                    through(&arguments, &environment)?;
                    self.record.actions.push("launch the app".to_owned());
                    self.await_door()?;
                    self.pid = phone.running()?.unwrap_or_default();
                    return Ok(());
                }
                None => self.pid = phone.launch(&arguments, &environment)?,
            }
            self.record.actions.push("launch the app".to_owned());
            return self.await_door();
        }
        let mut command = Command::new("xcrun");
        command
            .args([
                "simctl",
                "launch",
                "--terminate-running-process",
                &self.udid,
                BUNDLE_ID,
            ])
            .args(&arguments)
            // The phone's runtime logs under the same filter as the served
            // hosts, so one run's two logs can be read side by side.
            .env("SIMCTL_CHILD_RUST_LOG", rust_log());
        let launched = run_within(command, Duration::from_secs(120))?;
        // `simctl launch` prints `<bundle id>: <pid>`.
        self.pid = launched
            .rsplit(':')
            .next()
            .and_then(|pid| pid.trim().parse().ok())
            .unwrap_or(0);
        self.record.actions.push("launch the app".to_owned());
        self.await_door()
    }

    /// The door answering is the launch; what a capture needs settled it
    /// settles itself.
    fn await_door(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if self.app(json!({"kind": "signposts"})).is_ok() {
                break;
            }
            if Instant::now() > deadline {
                return Err("the app's door did not open within a minute".to_owned());
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        if self.flat {
            // Motion stays as the run has it: the door's own default, off.
            self.app(json!({"kind": "assist", "motion": false, "transparency": true}))?;
            self.record
                .actions
                .push("reduce transparency on".to_owned());
        }
        Ok(())
    }

    /// The same, launched on the phone by `through` rather than devicectl.
    pub(crate) fn relaunch_through(
        &mut self,
        launch: Launch,
        through: Launcher,
    ) -> Result<(), String> {
        self.through = Some(through);
        let launched = self.relaunch(launch);
        self.through = None;
        launched
    }

    /// The app closed, as a person swipes it away.
    pub(crate) fn quit(&mut self) -> Result<(), String> {
        self.target().terminate()?;
        self.record.actions.push("quit the app".to_owned());
        Ok(())
    }

    fn target(&self) -> Target {
        match &self.phone {
            Some(phone) => Target::Phone(phone.clone()),
            None => Target::Simulator(self.udid.clone()),
        }
    }

    fn running(&self) -> bool {
        simctl(
            &["spawn", &self.udid, "launchctl", "list"],
            Duration::from_secs(60),
        )
        .is_ok_and(|listed| listed.contains(BUNDLE_ID))
    }

    /// Where the app's door listens, for a request made off this driver's
    /// thread.
    pub(crate) fn door(&self) -> SocketAddr {
        match &self.phone {
            Some(phone) => phone.door(self.port),
            None => SocketAddr::from(([127, 0, 0, 1], self.port)),
        }
    }

    // --- screens ---------------------------------------------------------

    /// What the app draws once it holds still, photographed as `label`.
    fn look(&mut self, label: &str) -> Result<Drawn, String> {
        self.app(json!({"kind": "settle"}))?;
        let state = self.query()?;
        // The simulator's tools cannot photograph a phone.
        if self.phone.is_none() {
            self.steady_display(&self.goldens.picture(label)?)?;
        }
        Ok(Drawn::new(&state))
    }

    /// The display once two photographs a moment apart agree, so a picture
    /// for a person is not caught mid-transition; or, for a screen that never
    /// holds still, whatever the last photograph caught.
    fn steady_display(&self, png: &Path) -> Result<(), String> {
        let mut previous = Vec::new();
        for _ in 0..20 {
            simctl(
                &[
                    "io",
                    &self.udid,
                    "screenshot",
                    "--type=png",
                    png.to_string_lossy().as_ref(),
                ],
                Duration::from_secs(120),
            )?;
            let taken = std::fs::read(png).map_err(|error| error.to_string())?;
            if taken == previous {
                return Ok(());
            }
            previous = taken;
            std::thread::sleep(Duration::from_millis(300));
        }
        Ok(())
    }

    // --- the end ---------------------------------------------------------

    pub(crate) fn finish(&self, proved: &[String]) {
        let lines: String = proved.iter().map(|line| format!("- {line}\n")).collect();
        self.record.write(&self.output, &format!("PASS\n{lines}"));
    }

    pub(crate) fn fail(&mut self, error: &str) {
        // The display as the story stopped, beside what it says it drew.
        let failed = self.output.join("failed.png");
        if self.phone.is_some() {
            self.record
                .actions
                .push("no picture of the failure: the run drove a phone".to_owned());
        } else if let Err(missed) = simctl(
            &[
                "io",
                &self.udid,
                "screenshot",
                "--type=png",
                failed.to_string_lossy().as_ref(),
            ],
            Duration::from_secs(120),
        ) {
            self.record
                .actions
                .push(format!("no picture of the failure: {missed}"));
        }
        self.record
            .write(&self.output, &format!("FAIL\n- {error}\n"));
    }

    pub(crate) fn close(mut self) -> Result<(), String> {
        let _ = self.target().terminate();
        let mut result = Ok(());
        if let Some(mut process) = self.process.take()
            && process.try_wait().ok().flatten().is_none()
        {
            let _ = door(
                self.ready.control,
                &Control::Shutdown,
                Duration::from_secs(10),
            );
            let deadline = Instant::now() + Duration::from_secs(60);
            while process.try_wait().ok().flatten().is_none() {
                if Instant::now() >= deadline {
                    let _ = process.kill();
                    let _ = process.wait();
                    result = Err("testnet did not shut down within a minute".to_owned());
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        if let Some(undo) = UNDO.get()
            && let Ok(mut held) = undo.lock()
        {
            *held = None;
        }
        let _ = std::fs::write(
            self.output.join("actions.txt"),
            self.record.actions.join("\n") + "\n",
        );
        let _ = std::fs::remove_dir_all(SCRATCH_DIR);
        result
    }
}

impl Driver for PhoneJourney {
    const CLIENT: Client = Client::Iphone;

    fn ready(&self) -> &Readiness {
        &self.ready
    }
    fn record(&mut self) -> &mut Record {
        &mut self.record
    }
    fn output(&self) -> &Path {
        &self.output
    }
    fn binaries(&self) -> &Binaries {
        &self.binaries
    }
    fn scratch(&self) -> &Path {
        Path::new(SCRATCH_DIR)
    }
    /// Settings comes to the front over the app, and the app comes back:
    /// what a person switching to another app and back does.
    fn away(&mut self, pause: Duration) -> Result<(), String> {
        const SETTINGS: &str = "com.apple.Preferences";
        match &self.phone {
            Some(phone) => {
                phone.bring(SETTINGS)?;
                std::thread::sleep(pause);
                phone.bring(&device_bundle_id())?;
            }
            None => {
                simctl(&["launch", &self.udid, SETTINGS], Duration::from_secs(60))?;
                self.app(json!({"kind": "awaitBackground", "seconds": 20}))?;
                std::thread::sleep(pause);
                simctl(&["launch", &self.udid, BUNDLE_ID], Duration::from_secs(60))?;
            }
        }
        self.record
            .actions
            .push(format!("away for {} s", pause.as_secs()));
        Ok(())
    }
    fn launch(&mut self, launch: Launch) -> Result<(), String> {
        PhoneJourney::launch(self, launch)
    }
    fn relaunch(&mut self, launch: Launch) -> Result<(), String> {
        PhoneJourney::relaunch(self, launch)
    }
    fn quit(&mut self) -> Result<(), String> {
        PhoneJourney::quit(self)
    }
    fn app_within(&self, request: Value, timeout: Duration) -> Result<Value, AppError> {
        ask(self.door(), &request, timeout)
    }
    fn goldens(&self) -> &Goldens {
        &self.goldens
    }
    fn look(&mut self, label: &str) -> Result<Drawn, String> {
        PhoneJourney::look(self, label)
    }
    /// A menu's items are never the app's to hear, so the door finds them by
    /// the button that opened it.
    fn choose(&mut self, label: &str) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match self.app(json!({"kind": "choose", "label": label})) {
                Ok(_) => break,
                Err(AppError::Refused(_)) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(200));
                }
                Err(error) => return Err(error.into()),
            }
        }
        self.record.actions.push(format!("choose {label:?}"));
        Ok(())
    }
    /// The account disc on the agent list, then Settings in its menu. They
    /// open as a sheet over the tabs.
    fn settings(&mut self) -> Result<(), String> {
        self.tab(Tab::Agents)?;
        self.tap(ACCOUNTS)?;
        self.choose("Settings")?;
        self.wait(|drawn| drawn.on("settings"), "Settings")?;
        Ok(())
    }
    fn close_settings(&mut self) -> Result<(), String> {
        self.tap("Close")?;
        self.wait(|drawn| !drawn.on("settings"), "Settings put away")?;
        Ok(())
    }
    /// The activity bar slides while a turn runs; under reduced motion it
    /// stands still. Transparency stays reduced, as every launch has it.
    fn reduce_motion(&mut self, on: bool) -> Result<(), String> {
        self.app(json!({"kind": "assist", "motion": on, "transparency": true}))?;
        Ok(())
    }
    fn large_text(&mut self) -> Result<String, String> {
        self.app(json!({"kind": "dynamicType", "size": ACCESSIBLE_SIZE}))?;
        let size = self.query()?["typeSize"].clone();
        if size != ACCESSIBLE_SIZE {
            return Err(format!("the app says it draws at {size}"));
        }
        Ok(ACCESSIBLE_SIZE.to_owned())
    }
}

/// The largest of iOS's accessibility text sizes the journeys read at.
const ACCESSIBLE_SIZE: &str = "accessibility3";

/// How a launch is told to start, beyond the net it is launched against.
#[derive(Default)]
pub(crate) struct Launch {
    pub extra: Vec<String>,
    /// Launched as on a phone that never looked for hosts: the line that
    /// explains the local network comes before any browsing. Every other
    /// launch starts with it answered, as a person past their first run
    /// would, so the screens the journeys read are the list's.
    pub first_run: bool,
    pub found: Option<Vec<String>>,
    pub relay_quic: Option<String>,
}

impl Launch {
    pub(crate) fn plain() -> Launch {
        Launch::default()
    }
}

/// A command still running on a served machine, and the lines it printed.
pub(crate) struct Printing {
    child: Child,
    lines: mpsc::Receiver<String>,
}

impl Printing {
    pub(crate) fn new(child: Child, lines: mpsc::Receiver<String>) -> Self {
        Self { child, lines }
    }

    /// The first printed line `matches` reads something from, within
    /// `timeout`; None once the command ends or the time is up.
    pub(crate) fn find<T>(
        &mut self,
        timeout: Duration,
        matches: impl Fn(&str) -> Option<T>,
    ) -> Option<T> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.checked_duration_since(Instant::now())?;
            match self
                .lines
                .recv_timeout(left.min(Duration::from_millis(500)))
            {
                Ok(line) => {
                    if let Some(found) = matches(&line) {
                        return Some(found);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    /// Waits for the command to end.
    pub(crate) fn wait(mut self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        loop {
            if self
                .child
                .try_wait()
                .map_err(|error| error.to_string())?
                .is_some()
            {
                return Ok(());
            }
            if Instant::now() >= deadline {
                self.kill();
                return Err(format!(
                    "the command did not end within {}s",
                    timeout.as_secs()
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub(crate) fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The disc that shows whose agents these are, and switches between accounts.
pub(crate) const ACCOUNTS: &str = "Switch Account";

/// The open chat says its agent is at work: in a line of its own, or, where
/// the step it is at says so itself, by offering to interrupt it.
pub(crate) fn at_work(drawn: &Drawn) -> bool {
    drawn.has("Interrupt") || drawn.names().any(|name| name.starts_with("Working"))
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

/// The served machines' and the phone's log filter: the caller's own, else
/// the links' and streams' debug lines.
pub(crate) fn rust_log() -> String {
    std::env::var("RUST_LOG").unwrap_or_else(|_| RUST_LOG.to_owned())
}

/// One request to the app's door at `address` and its reply. The door
/// answers each connection on a thread of its own, so a request that waits
/// (a measurement) does not hold up another made meanwhile.
pub(crate) fn ask(
    address: SocketAddr,
    request: &Value,
    timeout: Duration,
) -> Result<Value, AppError> {
    // Which request went unanswered is half of what a failure says: a read
    // that times out reads "Resource temporarily unavailable" on its own.
    let kind = request["kind"].as_str().unwrap_or("request").to_owned();
    let unreachable = |error: std::io::Error| {
        AppError::Unreachable(format!("the app's door, asked {kind:?}: {error}"))
    };
    let mut stream = TcpStream::connect_timeout(&address, timeout).map_err(unreachable)?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(unreachable)?;
    writeln!(stream, "{request}").map_err(unreachable)?;
    let mut line = String::new();
    BufReader::new(&stream)
        .read_line(&mut line)
        .map_err(unreachable)?;
    if line.is_empty() {
        return Err(AppError::Refused(format!(
            "the app's door closed on {request}"
        )));
    }
    let reply: Value = serde_json::from_str(&line)
        .map_err(|error| AppError::Unreachable(format!("the app's reply: {error}: {line}")))?;
    if reply["kind"] == "error" {
        return Err(AppError::Refused(format!(
            "the app refused {request}: {}",
            reply["message"].as_str().unwrap_or_default()
        )));
    }
    Ok(reply)
}

/// The pairing link with the gate's address in place of the machine's.
pub(crate) fn gated_link(link: &str, gate: &str) -> Result<String, String> {
    let (page, _) = link
        .split_once("/p#")
        .ok_or_else(|| format!("the pairing link {link} is no pairing page"))?;
    let mut invitation =
        node::parse_pair_link(link).map_err(|error| format!("the pairing link: {error}"))?;
    let gate: SocketAddr = gate
        .parse()
        .map_err(|error| format!("the gate {gate}: {error}"))?;
    match gate {
        SocketAddr::V4(gate) => {
            invitation.port = gate.port();
            invitation.addrs = vec![*gate.ip()];
        }
        SocketAddr::V6(_) => {
            // Binary QR links carry IPv4 addresses only; over the USB IPv6
            // link, FrontAdvert advertises each host's gate over Bonjour.
            invitation.port = 0;
            invitation.addrs.clear();
        }
    }
    Ok(node::qr_link(page, &invitation))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESK: &str = "0f2c7a52-6f0a-4c1a-9d0e-3b1a6a0c1d2e";

    fn ready(relay: bool) -> Readiness {
        let mut ready = json!({
            "control": "127.0.0.1:1", "root": "/net", "gates": "/gates", "hosts": [], "agents": [],
        });
        if relay {
            ready["cloud_url"] = json!("http://127.0.0.1:9");
            ready["relay_tcp"] = json!("127.0.0.1:8");
            ready["relay_quic"] = json!("127.0.0.1:7");
            ready["relay_root"] = json!("3082");
        }
        serde_json::from_value(ready).expect("readiness")
    }

    fn after<'a>(arguments: &'a [String], flag: &str) -> Option<&'a str> {
        let at = arguments.iter().position(|argument| argument == flag)?;
        arguments.get(at + 1).map(String::as_str)
    }

    #[test]
    fn a_launch_names_its_door_scope_found_machines_and_loopback_links_and_puts_the_offer_away() {
        let arguments =
            launch_arguments(&ready(false), "phone-reach", &[DESK.to_owned()], 4711, None);
        assert_eq!(
            arguments,
            [
                "-amux-door-port",
                "4711",
                "-amux-discovery-scope",
                "phone-reach",
                "-amux-discover-only",
                DESK,
                "-amux-lan-bind",
                "127.0.0.1:0",
                "-notificationsOfferDeclined",
                "YES",
            ]
        );
    }

    #[test]
    fn a_net_with_a_relay_hands_the_launch_its_cloud_and_carriers() {
        let arguments = launch_arguments(&ready(true), "", &[], 1, None);
        assert!(arguments.contains(&"-amux-scripted-cloud".to_owned()));
        assert_eq!(after(&arguments, "-amux-relay"), Some("http://127.0.0.1:9"));
        assert_eq!(after(&arguments, "-amux-relay-tcp"), Some("127.0.0.1:8"));
        assert_eq!(after(&arguments, "-amux-relay-quic"), Some("127.0.0.1:7"));
        assert_eq!(after(&arguments, "-amux-relay-root"), Some("3082"));
    }

    #[test]
    fn a_gated_relay_is_dialled_by_quic_alone() {
        let arguments = launch_arguments(&ready(true), "", &[], 1, Some("127.0.0.1:6"));
        assert_eq!(after(&arguments, "-amux-relay-quic"), Some("127.0.0.1:6"));
        assert!(!arguments.contains(&"-amux-relay-tcp".to_owned()));
    }

    fn drawn(elements: Value) -> Drawn {
        Drawn::new(&json!({"screen": "agents", "elements": elements}))
    }

    #[test]
    fn a_name_is_all_of_it_or_what_comes_before_the_comma() {
        let drawn = drawn(json!([
            {"name": "desk-work, Working, desk", "role": "button"},
            {"name": "desk, Connected", "role": "button", "enabled": false},
        ]));
        let place = |name| drawn.get(name).map(|found| drawn.place(found));
        assert_eq!(place("desk-work"), Some(("desk-work, Working, desk", 0)));
        assert_eq!(place("desk"), Some(("desk, Connected", 0)));
        assert!(!drawn.enabled("desk"));
        assert!(!drawn.has("des"));
    }

    #[test]
    fn what_does_something_comes_before_the_words_beside_it() {
        let drawn = drawn(json!([
            {"name": "Allow", "role": "text"},
            {"name": "Allow", "role": "button", "value": "once"},
            {"name": "Allow", "role": "button"},
            {"name": "Agent", "role": "heading"},
            {"name": "Agent, Claude", "role": "button"},
        ]));
        assert_eq!(
            drawn.place(drawn.get("Agent").expect("a row")).0,
            "Agent, Claude"
        );
        let allow = drawn.get("Allow").expect("a button");
        assert_eq!(drawn.place(allow), ("Allow", 1));
        assert_eq!(drawn.value("Allow"), "once");
        assert_eq!(drawn.count("Allow"), 3);
    }
}

//! Every machine on the computer, and what is asked of them.
//!
//! ```text
//! <root>/config.json   what the person allowed
//! <root>/pool          the file everything below is in, where the computer's
//!                      own filesystem can't clone
//! <root>/store/        machines/ copies/ images/ tools/
//! ```

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context as _, Result, anyhow};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tokio::sync::futures::OwnedNotified;
use vm_core::{Amounts, Ended, Process, Stage, State, Want};
use wire::MachinesPreparing;

use crate::host::PLACES;
use crate::machine::{self, Host, Machine, Made, Shared, Size, clear};
use crate::{guest, setup};

mod room;

use room::Found;
pub use room::{Looked, Watched};

pub const FIRECRACKER: &str = "1.19.0";
/// More than this helps no build.
const MOST_CPUS: u32 = 8;

/// What was decided when this was turned on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub memory_mib: u64,
    /// What sandboxes may take on disk, as the person said it.
    pub disk_bytes: u64,
    pub network: [u8; 2],
    /// The sandbox image, by a name that never changes what it means.
    pub image: String,
    /// Who may ask: the user the computer's amux runs as.
    pub owner: u32,
    pub account: String,
    /// Somebody else set this up for that account, and changes it.
    pub by_administrator: bool,
    /// The channel whose releases this takes from that account's amux.
    pub channel: String,
}

impl Config {
    pub fn read(root: &Path) -> Result<Self> {
        Ok(serde_json::from_slice(&fs::read(
            root.join("config.json"),
        )?)?)
    }

    pub fn write(&self, root: &Path) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)?;
        os::fs::write_durably(&root.join("config.json"), &bytes)?;
        let state = State {
            owner: self.owner,
            account: self.account.clone(),
            by_administrator: self.by_administrator,
            amounts: self.amounts(),
            stage: Stage::On,
        };
        setup::say(root, &state)
    }

    pub fn amounts(&self) -> Amounts {
        Amounts {
            memory_gb: (self.memory_mib >> 10) as u32,
            disk_gb: (self.disk_bytes >> 30) as u32,
        }
    }
}

/// Why something wasn't done.
#[derive(Debug)]
pub enum Failed {
    Gone,
    /// Another has to sleep first.
    Full(String),
    /// The person, or the caller, has to ask for something else.
    Refused(String),
    Later(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for Failed {
    fn from(error: E) -> Self {
        Failed::Later(error.into())
    }
}

pub type Done<T> = std::result::Result<T, Failed>;

pub struct Service {
    pub root: PathBuf,
    shared: Shared,
    config: Mutex<Config>,
    machines: Mutex<BTreeMap<String, Arc<Held>>>,
    /// One machine at a time asks whether it fits, or is made.
    door: Mutex<()>,
    /// What a machine needs to start, once it is here.
    ready: Mutex<Ready>,
    /// When there was last too little room for one, or for those awake.
    short_at: Mutex<Option<Instant>>,
    /// There is too little memory for those that are awake.
    is_tight: AtomicBool,
    /// What images, copies and tools have on the disk.
    others_bytes: AtomicU64,
    /// What the computer's own system holds machines to, in MiB, once that
    /// was said.
    held_to: AtomicU64,
    /// The file machines are in grows once at a time.
    growing: Mutex<()>,
    ended: Mutex<Ended>,
}

#[derive(Default)]
struct Ready {
    image: Option<PathBuf>,
    tools: Option<PathBuf>,
    /// How far getting them is.
    so_far: MachinesPreparing,
}

struct Held {
    machine: Machine,
    made: Mutex<Made>,
    work: Mutex<Work>,
    found: Mutex<Found>,
    settled: Condvar,
    /// One thread at a time takes steps.
    turn: Mutex<()>,
    /// Told when its connections are to end.
    cut: Arc<Notify>,
}

struct Work {
    want: Want,
    /// Threads on their way to it.
    under_way: usize,
    /// It passed the door, and its process may not be there yet.
    counted: bool,
    problem: String,
    /// The kernel ended it for want of memory since it last slept.
    ran_out: bool,
}

pub struct Told {
    pub name: String,
    pub power: Power,
    pub size: Size,
    pub problem: String,
    pub made_at_ms: i64,
    pub repository: String,
    pub held_mib: u64,
    pub disk_bytes: u64,
    pub ran_out: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Starting,
    Running,
    Stopping,
    Asleep,
    /// It was stopped to make room, and goes on by itself.
    Paused,
    Broken,
}

/// What the kept disk in `copy` takes. Clones share what neither has changed,
/// which counts in both.
fn taken_by(copy: &Path) -> Result<u64> {
    Ok(fs::metadata(copy.join("disk"))?.blocks() * 512)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Held {
    fn new(machine: Machine, made: Made) -> Arc<Held> {
        Arc::new(Held {
            machine,
            made: Mutex::new(made),
            work: Mutex::new(Work {
                want: Want::Asleep,
                under_way: 0,
                counted: false,
                problem: String::new(),
                ran_out: false,
            }),
            found: Mutex::default(),
            settled: Condvar::new(),
            turn: Mutex::new(()),
            cut: Arc::default(),
        })
    }

    fn power(&self) -> Power {
        let work = lock(&self.work);
        let is_paused = work.want == Want::Asleep && self.machine.paused_since().is_some();
        match (work.under_way, work.want) {
            _ if is_paused => Power::Paused,
            (1.., Want::Awake) => Power::Starting,
            (1.., Want::Asleep) => Power::Stopping,
            _ if self.machine.is_alive() => Power::Running,
            _ if self.machine.has_disk() => Power::Asleep,
            _ => Power::Broken,
        }
    }

    fn ended_by_itself(&self) -> bool {
        let work = lock(&self.work);
        work.want == Want::Awake && work.under_way == 0 && !self.machine.is_alive()
    }

    fn is_counted(&self) -> bool {
        lock(&self.work).counted || self.machine.is_alive()
    }

    /// Waits until nothing is under way, and answers whether it is awake.
    fn settle(&self) -> bool {
        let work = lock(&self.work);
        let _settled = self
            .settled
            .wait_while(work, |work| work.under_way > 0)
            .unwrap_or_else(PoisonError::into_inner);
        self.machine.is_alive()
    }

    fn told(&self) -> Told {
        let (size, made_at_ms, repository) = {
            let made = lock(&self.made);
            (made.size, made.at_ms, made.repository.clone())
        };
        let (held_mib, disk_bytes) = {
            let found = lock(&self.found);
            (found.held_mib, found.disk_bytes)
        };
        let (problem, ran_out) = {
            let work = lock(&self.work);
            (work.problem.clone(), work.ran_out)
        };
        Told {
            name: self.machine.name.clone(),
            power: self.power(),
            size,
            problem,
            made_at_ms,
            repository,
            held_mib,
            disk_bytes,
            ran_out,
        }
    }
}

impl Service {
    /// Opens what is on this computer and carries on whatever was under way
    /// when the last service ended. `on` makes ready what the machines in its
    /// folder are on.
    pub fn open(
        root: &Path,
        fingerprint: String,
        on: impl FnOnce(&Path, &Config) -> Result<Arc<dyn Host>>,
    ) -> Result<Arc<Service>> {
        let config = Config::read(root).context("sandboxes aren't turned on here")?;
        let store = root.join("store");
        for dir in ["machines", "copies", "images", "tools"] {
            fs::create_dir_all(store.join(dir))?;
            // What a crash left half made or half deleted.
            for entry in fs::read_dir(store.join(dir))? {
                let entry = entry?;
                if entry.file_name().as_encoded_bytes().starts_with(b".") {
                    clear(&entry.path())?;
                }
            }
        }
        let shared = Shared {
            machines: store.join("machines"),
            host: on(&store, &config)?,
            fingerprint,
        };
        let ended = Ended::new(shared.host.ended_for_memory());
        let service = Arc::new(Service {
            root: root.to_owned(),
            shared,
            config: Mutex::new(config),
            machines: Mutex::default(),
            door: Mutex::default(),
            ready: Mutex::default(),
            short_at: Mutex::default(),
            is_tight: AtomicBool::default(),
            others_bytes: AtomicU64::default(),
            held_to: AtomicU64::default(),
            growing: Mutex::default(),
            ended: Mutex::new(ended),
        });
        for entry in fs::read_dir(&service.shared.machines)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            let (machine, made) =
                Machine::open(&service.shared, &name).with_context(|| name.clone())?;
            let held = Held::new(machine, made);
            lock(&service.machines).insert(name, held.clone());
            service.carry_on(&held);
        }
        Ok(service)
    }

    fn store(&self) -> PathBuf {
        self.root.join("store")
    }

    pub fn config(&self) -> Config {
        lock(&self.config).clone()
    }

    /// One may have all that sandboxes have between them.
    fn largest(&self) -> Size {
        let cpus = std::thread::available_parallelism().map_or(1, |cpus| cpus.get() as u32);
        Size {
            cpus: cpus.min(MOST_CPUS),
            memory_mib: u32::try_from(self.config().memory_mib).unwrap_or(u32::MAX),
        }
    }

    /// The account these are for is somebody's whose agents could ask too, so
    /// an administrator's word is kept here and not only by who asks.
    fn changeable(&self) -> Done<()> {
        match self.config().by_administrator {
            true => Err(Failed::Refused(
                "An administrator of this computer set its sandboxes up, and changes them.".into(),
            )),
            false => Ok(()),
        }
    }

    pub fn turn_off(&self) -> Done<()> {
        self.changeable()?;
        let account = self.config().account;
        Ok(self.shared.host.begin_turning_off(&self.root, &account)?)
    }

    fn held(&self, name: &str) -> Done<Arc<Held>> {
        lock(&self.machines).get(name).cloned().ok_or(Failed::Gone)
    }

    pub fn names(&self) -> Vec<String> {
        lock(&self.machines).keys().cloned().collect()
    }

    pub fn list(&self) -> Vec<Told> {
        let machines: Vec<_> = lock(&self.machines).values().cloned().collect();
        machines.iter().map(|held| held.told()).collect()
    }

    /// The kept disks, by name, and what each takes.
    pub fn copies(&self) -> Result<Vec<(String, u64)>> {
        let mut copies = Vec::new();
        for entry in fs::read_dir(self.store().join("copies"))? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with('.') {
                copies.push((name, taken_by(&entry.path())?));
            }
        }
        Ok(copies)
    }

    /// Finds the machines that ended by themselves, and whether that was for
    /// want of memory.
    pub fn find_ended(&self) {
        let ended: Vec<_> = {
            let machines = lock(&self.machines);
            let ended = machines.values().filter(|held| held.ended_by_itself());
            ended.cloned().collect()
        };
        if ended.is_empty() {
            return;
        }
        // Read once they have ended, so that they are in it.
        let count = self.shared.host.ended_for_memory();
        let ran_out = lock(&self.ended).for_memory(count);
        for held in ended {
            if ran_out {
                tracing::warn!(machine = held.machine.name, "ended for want of memory");
            }
            let mut work = lock(&held.work);
            work.want = Want::Asleep;
            work.ran_out = ran_out;
        }
    }

    /// Brings a machine to `want` on a thread of its own, from here on: a
    /// thread already on its way there changes course.
    fn carry(self: &Arc<Self>, held: &Arc<Held>, want: Want) {
        {
            let mut work = lock(&held.work);
            work.want = want;
            work.under_way += 1;
            work.ran_out &= want == Want::Awake;
        }
        self.go(held, |_| Ok(()));
    }

    /// Finishes what the last service was doing with a machine. One that was
    /// falling asleep goes on to; anything else with a process stays awake.
    /// It may take a while to say which it is, when it is being saved.
    fn carry_on(self: &Arc<Self>, held: &Arc<Held>) {
        {
            let mut work = lock(&held.work);
            work.under_way += 1;
            if held.machine.is_alive() {
                work.want = Want::Awake;
            }
        }
        self.go(held, |held| {
            if held.machine.process()? == Process::Paused {
                lock(&held.work).want = Want::Asleep;
            }
            Ok(())
        });
    }

    fn go(
        self: &Arc<Self>,
        held: &Arc<Held>,
        first: impl FnOnce(&Held) -> Result<()> + Send + 'static,
    ) {
        let (service, held) = (self.clone(), held.clone());
        std::thread::spawn(move || {
            let done = first(&held).and_then(|()| service.drive(&held));
            let mut work = lock(&held.work);
            work.under_way -= 1;
            work.counted = false;
            work.problem = match done {
                Ok(()) => String::new(),
                Err(error) => {
                    tracing::warn!(machine = held.machine.name, "{error:#}");
                    format!("{error:#}")
                }
            };
            drop(work);
            held.settled.notify_all();
        });
    }

    fn drive(&self, held: &Held) -> Result<()> {
        let _turn = lock(&held.turn);
        let made = lock(&held.made).clone();
        let tools = lock(&self.ready).tools.clone();
        machine::drive(
            &held.machine,
            &self.shared,
            &made,
            tools.as_deref(),
            || lock(&held.work).want,
            || self.is_short(),
            || {
                let _door = lock(&self.door);
                match self.admit(&held.machine.name, made.size) {
                    Ok(()) => {
                        held.is_let_in();
                        Ok(())
                    }
                    Err(Failed::Full(said) | Failed::Refused(said)) => Err(anyhow!(said)),
                    Err(Failed::Later(error)) => Err(error),
                    Err(Failed::Gone) => Err(anyhow!("it is gone")),
                }
            },
        )?;
        // Before anything else has its turn: stopped again to make room, it is
        // to go on again.
        if lock(&held.work).want == Want::Awake {
            held.went_on()?;
        }
        Ok(())
    }

    pub fn create(
        self: &Arc<Self>,
        name: &str,
        copy: Option<&str>,
        repository: &str,
        asked: Size,
    ) -> Done<Told> {
        check_name(name)?;
        let from = {
            let ready = lock(&self.ready);
            let (Some(image), Some(_)) = (&ready.image, &ready.tools) else {
                let MachinesPreparing {
                    downloaded_percent,
                    problem,
                } = &ready.so_far;
                return Err(Failed::Later(match downloaded_percent {
                    _ if !problem.is_empty() => anyhow!("{problem}"),
                    Some(done) => anyhow!("Still getting ready, {done}% downloaded"),
                    None => anyhow!("Still getting ready"),
                }));
            };
            match copy {
                None => image.clone(),
                Some(copy) => {
                    check_name(copy)?;
                    self.store().join("copies").join(copy)
                }
            }
        };
        let _door = lock(&self.door);
        if let Ok(held) = self.held(name) {
            let made = lock(&held.made).clone();
            if made.asked != asked || made.copy.as_deref() != copy {
                return Err(Failed::Refused(
                    "There is a sandbox of that name, made differently.".into(),
                ));
            }
            return Ok(held.told());
        }
        if !from.exists() {
            return Err(Failed::Gone);
        }
        let size = self.fit(asked)?;
        self.admit(name, size)?;
        let taken: Vec<u16> = {
            let machines = lock(&self.machines);
            machines.values().map(|held| held.machine.number).collect()
        };
        let number = (0..PLACES)
            .find(|number| !taken.contains(number))
            .context("no more machines fit in the network")?;
        let made = Made {
            number,
            copy: copy.map(str::to_owned),
            repository: repository.to_owned(),
            asked,
            size,
            at_ms: SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |since| since.as_millis() as i64),
            links_to: None,
        };
        let machine = Machine::make(&self.shared, name, &made, &from)?;
        let held = Held::new(machine, made);
        held.is_let_in();
        // On its way before anybody finds it: it would look asleep, and what
        // is to run on it once it is up be refused.
        self.carry(&held, Want::Awake);
        lock(&self.machines).insert(name.to_owned(), held.clone());
        Ok(held.told())
    }

    /// A size this computer can give. Zero asks for what suits most.
    fn fit(&self, asked: Size) -> Result<Size> {
        let largest = self.largest();
        let within = |asked: u32, usual: u32, most: u32| match asked {
            0 => usual.min(most),
            asked => asked.min(most),
        };
        Ok(Size {
            cpus: within(asked.cpus, MOST_CPUS, largest.cpus),
            memory_mib: within(asked.memory_mib, self.usual_mib()?, largest.memory_mib),
        })
    }

    pub fn start(self: &Arc<Self>, name: &str, asked: Size) -> Done<()> {
        let held = self.held(name)?;
        self.find_ended();
        let size = self.fit(asked)?;
        if !held.machine.is_alive() {
            {
                let _door = lock(&self.door);
                self.admit(name, size)?;
            }
            self.resize(&held, size)?;
        }
        self.carry(&held, Want::Awake);
        Ok(())
    }

    /// Changes what a sleeping machine starts with, from its disk.
    fn resize(&self, held: &Held, size: Size) -> Result<()> {
        let _turn = lock(&held.turn);
        let mut made = lock(&held.made);
        if made.size == size || held.machine.is_alive() {
            return Ok(());
        }
        let new = Made {
            size,
            ..made.clone()
        };
        held.machine.resize(&new)?;
        *made = new;
        lock(&held.work).ran_out = false;
        Ok(())
    }

    pub fn stop(self: &Arc<Self>, name: &str) -> Done<()> {
        let held = self.held(name)?;
        // Somebody would have it asleep, and not only until there is room.
        held.machine.is_to_go_on(false)?;
        self.carry(&held, Want::Asleep);
        Ok(())
    }

    /// Puts every machine to sleep, and waits until none is on its way there.
    pub fn sleep_all(self: &Arc<Self>) {
        // None is waited for to give back memory.
        *lock(&self.short_at) = Some(Instant::now());
        let machines: Vec<_> = lock(&self.machines).values().cloned().collect();
        for held in &machines {
            // Nor does one that was stopped for want of room go on in what the
            // others leave.
            if let Err(error) = held.machine.is_to_go_on(false) {
                tracing::warn!(machine = held.machine.name, "{error:#}");
            }
            if lock(&held.work).want == Want::Awake || held.machine.is_alive() {
                self.carry(held, Want::Asleep);
            }
        }
        for held in &machines {
            if held.settle() {
                tracing::warn!(machine = held.machine.name, "it is still awake");
            }
        }
    }

    pub fn delete(&self, name: &str) -> Done<()> {
        let Ok(held) = self.held(name) else {
            return Ok(());
        };
        // A wake under way gives up as soon as it looks.
        lock(&held.work).want = Want::Asleep;
        let _turn = lock(&held.turn);
        held.machine.delete(&self.shared)?;
        lock(&self.machines).remove(name);
        Ok(())
    }

    pub fn run(&self, name: &str, script: &str, input: &[u8]) -> Done<guest::Output> {
        let held = self.held(name)?;
        if !held.settle() {
            let problem = lock(&held.work).problem.clone();
            return Err(Failed::Later(if problem.is_empty() {
                anyhow!("The sandbox is asleep.")
            } else {
                anyhow!(problem)
            }));
        }
        Ok(guest::run(&held.machine.socket("vsock")?, script, input)?)
    }

    /// Answers what it takes.
    pub fn save_copy(&self, name: &str, copy: &str) -> Done<u64> {
        check_name(copy)?;
        let held = self.held(name)?;
        let copies = self.store().join("copies");
        if !copies.join(copy).exists() {
            held.settle();
            let _turn = lock(&held.turn);
            held.machine.copy_to(&copies, copy)?;
        }
        Ok(taken_by(&copies.join(copy))?)
    }

    pub fn delete_copy(&self, copy: &str) -> Done<()> {
        check_name(copy)?;
        let copies = self.store().join("copies");
        let (from, gone) = (copies.join(copy), copies.join(format!(".gone-{copy}")));
        if !from.exists() {
            return Ok(());
        }
        clear(&gone)?;
        fs::rename(&from, &gone)?;
        Ok(clear(&gone)?)
    }

    /// How far getting the image and the tools is, until both are here.
    pub fn preparing(&self) -> Option<MachinesPreparing> {
        let ready = lock(&self.ready);
        let is_ready = ready.image.is_some() && ready.tools.is_some();
        (!is_ready).then(|| ready.so_far.clone())
    }

    pub fn downloaded(&self, percent: Option<u32>) {
        lock(&self.ready).so_far = MachinesPreparing {
            downloaded_percent: percent,
            problem: String::new(),
        };
    }

    pub fn went_wrong(&self, problem: String) {
        lock(&self.ready).so_far = MachinesPreparing {
            downloaded_percent: None,
            problem,
        };
    }

    pub fn image_is(&self, image: PathBuf) {
        lock(&self.ready).image = Some(image);
    }

    pub fn tools_are(&self, tools: PathBuf) {
        lock(&self.ready).tools = Some(tools);
    }

    /// Where the connections that the machine called `name` makes to `port`
    /// of its computer come out.
    pub fn socket(&self, name: &str, port: u32) -> Option<PathBuf> {
        let held = self.held(name).ok()?;
        held.machine.socket(&format!("vsock_{port}")).ok()
    }

    /// The machine called `name` links to the profile that takes links on
    /// `socket` from now on.
    pub fn link_to(&self, name: &str, socket: PathBuf) -> Done<()> {
        let held = self.held(name)?;
        let mut made = lock(&held.made);
        if made.links_to.as_ref() != Some(&socket) {
            made.links_to = Some(socket);
            held.machine.write_made(&made)?;
        }
        Ok(())
    }

    /// Where the machine called `name` links to, and what is told when a
    /// connection made from now on is to end.
    pub fn links_to(&self, name: &str) -> Option<(PathBuf, OwnedNotified)> {
        let held = self.held(name).ok()?;
        let cut = held.cut.clone().notified_owned();
        let socket = lock(&held.made).links_to.clone()?;
        Some((socket, cut))
    }

    pub fn hand_over(&self, path: &Path) -> std::io::Result<()> {
        self.shared.host.hand_over(path)
    }

    pub fn host(&self) -> &dyn Host {
        &*self.shared.host
    }

    /// Sets every awake machine's clock.
    pub fn set_clocks(&self) {
        let machines: Vec<_> = lock(&self.machines).values().cloned().collect();
        for held in machines {
            // One that is being put to sleep holds its disk still, which
            // asking would undo. It hears the time as it wakes.
            let Ok(_turn) = held.turn.try_lock() else {
                continue;
            };
            if held.machine.is_alive()
                && let Ok(socket) = held.machine.socket("vsock")
            {
                guest::answers(&socket);
            }
        }
    }
}

/// Names become folders and host names.
fn check_name(name: &str) -> Done<()> {
    let right = (1..=63).contains(&name.len())
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'-'));
    if right {
        Ok(())
    } else {
        Err(Failed::Refused("That isn't a sandbox's name.".into()))
    }
}

/// How long until the newest amux and agents are looked for again.
pub const TOOLS_EVERY: Duration = Duration::from_secs(12 * 60 * 60);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_could_leave_its_folder_is_refused() {
        assert!(check_name("amux-ab12-c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4c4-00000007").is_ok());
        for name in ["", "..", "a/b", "-rf", ".new-a", "A", &"a".repeat(64)] {
            assert!(check_name(name).is_err(), "{name}");
        }
    }
}

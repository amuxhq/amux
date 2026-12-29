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
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context as _, Result, anyhow};
use serde::{Deserialize, Serialize};
use vm_core::{Admission, Amounts, Asleep, Ended, Full, Limits, Process, Stage, State, Want};
use wire::MachinesPreparing;

use crate::host::PLACES;
use crate::machine::{self, Host, Machine, Made, Shared, Size, clear};
use crate::{guest, setup};

pub const FIRECRACKER: &str = "1.19.0";
/// More than this helps no build, and takes its memory from other machines.
const LARGEST: Size = Size {
    cpus: 8,
    memory_mib: 8192,
};

/// What was decided when this was turned on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub memory_mib: u64,
    /// What sandboxes may take on disk, as the person said it.
    pub disk_bytes: u64,
    /// What was free beyond that where the machines are, and stays free:
    /// none in a filesystem of their own. What is free is what is checked,
    /// because clones share blocks and adding up files would count them many
    /// times.
    pub leave_free: u64,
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
    fn limits(&self) -> Limits {
        Limits {
            memory_mib: self.memory_mib,
            disk_bytes: self.disk_bytes,
            leave_free: self.leave_free,
        }
    }

    pub fn read(root: &Path) -> Result<Self> {
        Ok(serde_json::from_slice(&fs::read(
            root.join("config.json"),
        )?)?)
    }

    /// Gives sandboxes other limits, making the room for them now.
    pub fn resize(&mut self, root: &Path, memory_mib: u64, disk_bytes: u64) -> Done<()> {
        if disk_bytes < self.disk_bytes {
            return Err(Failed::Refused(
                "The disk sandboxes have can only be made larger.".into(),
            ));
        }
        if disk_bytes != self.disk_bytes {
            if root.join("pool").exists() {
                setup::grow_pool(root, disk_bytes)?;
            } else {
                // The same change, seen from what stays free.
                self.leave_free = (self.leave_free + self.disk_bytes).saturating_sub(disk_bytes);
            }
        }
        self.memory_mib = memory_mib;
        self.disk_bytes = disk_bytes;
        Ok(())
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
    settled: Condvar,
    /// One thread at a time takes steps.
    turn: Mutex<()>,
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
    pub address: String,
    pub problem: String,
    pub made_at_ms: i64,
    pub repository: String,
    pub ran_out: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Starting,
    Running,
    Stopping,
    Asleep,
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
            settled: Condvar::new(),
            turn: Mutex::new(()),
        })
    }

    fn power(&self) -> Power {
        let work = lock(&self.work);
        match (work.under_way, work.want) {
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
        let (problem, ran_out) = {
            let work = lock(&self.work);
            (work.problem.clone(), work.ran_out)
        };
        Told {
            name: self.machine.name.clone(),
            power: self.power(),
            size,
            address: self.machine.address(),
            problem,
            made_at_ms,
            repository,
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

    pub fn largest(&self) -> Size {
        let cpus = std::thread::available_parallelism().map_or(1, |cpus| cpus.get() as u32);
        let memory = lock(&self.config).memory_mib.min(LARGEST.memory_mib.into());
        Size {
            cpus: cpus.min(LARGEST.cpus),
            memory_mib: memory as u32,
        }
    }

    /// Changes what sandboxes may have. What is awake stays awake.
    pub fn set_limits(&self, memory_mib: u64, disk_bytes: u64) -> Done<()> {
        self.changeable()?;
        let mut config = self.config();
        config.resize(&self.root, memory_mib, disk_bytes)?;
        config.write(&self.root)?;
        *lock(&self.config) = config;
        Ok(())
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

    pub fn awake_mib(&self) -> u64 {
        let machines = lock(&self.machines);
        let awake = machines.values().filter(|held| held.is_counted());
        awake
            .map(|held| u64::from(lock(&held.made).size.memory_mib))
            .sum()
    }

    /// What is free on the filesystem the machines are on.
    fn free(&self) -> Result<u64> {
        Ok(self.shared.host.free_disk(&self.store())?)
    }

    pub fn used(&self) -> Result<u64> {
        let config = self.config();
        let left = self.free()?.saturating_sub(config.leave_free);
        Ok(config.disk_bytes.saturating_sub(left))
    }

    /// Whether somebody waits for what a machine on its way to sleep gives up.
    fn is_short(&self) -> bool {
        lock(&self.short_at).is_some_and(|at| at.elapsed() < SHORT_FOR)
    }

    /// Whether `held` may start beside those awake, making room for it if
    /// that takes only memory files nobody has woken for a day.
    fn admit(&self, except: &str, size: Size) -> Done<()> {
        let config = self.config();
        let limits = config.limits();
        let others: Vec<_> = {
            let machines = lock(&self.machines);
            let others = machines.values().filter(|held| held.machine.name != except);
            others.cloned().collect()
        };
        let awake = others
            .iter()
            .filter(|held| held.is_counted())
            .map(|held| u64::from(lock(&held.made).size.memory_mib))
            .sum();
        let machines: Vec<_> = others.iter().map(|held| &held.machine).collect();
        let now = SystemTime::now();
        let asleep: Vec<(&Arc<Held>, Asleep)> = others
            .iter()
            .filter_map(|held| {
                let (at, bytes) = held.machine.asleep_with()?;
                let since = now.duration_since(at).unwrap_or_default();
                Some((held, Asleep { since, bytes }))
            })
            .collect();
        let files: Vec<Asleep> = asleep.iter().map(|(_, file)| *file).collect();
        let admission = vm_core::admit(
            limits,
            awake,
            self.shared.host.free_memory_mib(&machines)?,
            &files,
            self.free()?,
            size.memory_mib.into(),
        );
        if let Admission::Wait(Full::Memory | Full::Computer) = admission {
            *lock(&self.short_at) = Some(Instant::now());
        }
        match admission {
            Admission::Go => Ok(()),
            Admission::Drop(which) => {
                for at in which {
                    let held = asleep[at].0;
                    // One that is busy is on its way to waking.
                    let Ok(_turn) = held.turn.try_lock() else {
                        continue;
                    };
                    if held.machine.asleep_with().is_some() {
                        held.machine.drop_memory()?;
                    }
                }
                Ok(())
            }
            Admission::Wait(Full::Memory) => Err(Failed::Full(format!(
                "Your sandboxes are using all the memory they may, {} GB. This starts when \
                 another sleeps.",
                config.memory_mib.div_ceil(1024)
            ))),
            Admission::Wait(Full::Computer) => Err(Failed::Full(
                "This computer's memory is in use by its other programs. This starts when \
                 there is room."
                    .into(),
            )),
            Admission::Wait(Full::Disk) => Err(Failed::Full(format!(
                "Your sandboxes have used {} of {} GB on this computer's disk. This starts when \
                 another is deleted.",
                self.used()? >> 30,
                config.disk_bytes >> 30
            ))),
        }
    }

    /// Puts every machine to sleep when the disk is about to run out. None
    /// wakes again until something is deleted.
    pub fn keep_room(self: &Arc<Self>) -> Result<()> {
        let awake: Vec<_> = {
            let machines = lock(&self.machines);
            let awake = machines
                .values()
                .filter(|held| lock(&held.work).want == Want::Awake && held.machine.is_alive());
            awake.cloned().collect()
        };
        let sizes = awake.iter().map(|held| lock(&held.made).size.memory_mib);
        let mib = sizes.map(u64::from).sum();
        if !vm_core::is_running_out(self.config().limits(), mib, self.free()?) {
            return Ok(());
        }
        *lock(&self.short_at) = Some(Instant::now());
        for held in &awake {
            tracing::warn!(machine = held.machine.name, "asleep: the disk is full");
            self.carry(held, Want::Asleep);
        }
        Ok(())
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
                        lock(&held.work).counted = true;
                        Ok(())
                    }
                    Err(Failed::Full(said) | Failed::Refused(said)) => Err(anyhow!(said)),
                    Err(Failed::Later(error)) => Err(error),
                    Err(Failed::Gone) => Err(anyhow!("it is gone")),
                }
            },
        )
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
        let size = self.fit(asked);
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
        lock(&held.work).counted = true;
        lock(&self.machines).insert(name.to_owned(), held.clone());
        self.carry(&held, Want::Awake);
        Ok(held.told())
    }

    /// A size this computer can give. Zero asks for its largest.
    fn fit(&self, asked: Size) -> Size {
        let largest = self.largest();
        let within = |asked: u32, most: u32| if asked == 0 { most } else { asked.min(most) };
        Size {
            cpus: within(asked.cpus, largest.cpus),
            memory_mib: within(asked.memory_mib, largest.memory_mib),
        }
    }

    pub fn start(self: &Arc<Self>, name: &str, asked: Size) -> Done<()> {
        let held = self.held(name)?;
        self.find_ended();
        let size = self.fit(asked);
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
        self.carry(&self.held(name)?, Want::Asleep);
        Ok(())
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

    pub fn links_to(&self, name: &str) -> Option<PathBuf> {
        let held = self.held(name).ok()?;
        lock(&held.made).links_to.clone()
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
/// How long after somebody was told to wait for room they are taken to still:
/// a device asks again within a minute.
const SHORT_FOR: Duration = Duration::from_secs(60);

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

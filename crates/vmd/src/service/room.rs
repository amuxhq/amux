//! Memory and disk: what machines have of both, whether another fits, and
//! what is done when it gets tight. `vm-core` decides it.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use vm_core::{Admission, Asleep, Awake, DiskRelief, Full, Paused, Relief, Room, Want};

use super::{Config, Done, Failed, Held, Service, lock};
use crate::machine::{Size, bytes_in};
use crate::{guest, setup};

/// How often steps are taken, and those that are awake have their disks
/// looked at.
const STEPS_EVERY: Duration = Duration::from_secs(1);
/// How often everything that is on the disk is.
const LOOKS_AT_ALL_EVERY: Duration = Duration::from_secs(10);
/// Two looks closer than this say nothing of how fast something grows.
const TELLS_GROWTH: Duration = Duration::from_millis(50);
/// How long after somebody was told to wait for room they are taken to still:
/// a device asks again within a minute.
const SHORT_FOR: Duration = Duration::from_secs(60);

/// What was last found of a machine, and what was done to it to make room.
#[derive(Default)]
pub(super) struct Found {
    pub(super) held_mib: u64,
    grows_mib: u64,
    at: Option<Instant>,
    pub(super) disk_bytes: u64,
    /// When it was let in. None for one that was awake before this service.
    since: Option<Instant>,
    slept_with_mib: Option<u64>,
    trimmed: Option<Instant>,
    asked: Option<Instant>,
    went_on: Option<Instant>,
    /// How many devices hold it for somebody who looks at it.
    watchers: usize,
}

/// When what is done every now and then was last.
#[derive(Default)]
pub struct Looked {
    step: Option<Instant>,
    at_all: Option<Instant>,
}

/// Room that somebody waits for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Short {
    /// How much has to go from the disk before one more fits.
    pub disk_bytes: u64,
    /// What is to be free on it by then, where the computer itself is short
    /// and it is not for what the person allows.
    pub wanted_free: u64,
}

/// Holds a machine for somebody who looks at it, until it is dropped.
pub struct Watched(Arc<Held>);

impl Drop for Watched {
    fn drop(&mut self) {
        lock(&self.0.found).watchers -= 1;
    }
}

fn ago(at: Option<Instant>) -> Option<Duration> {
    at.map(|at| at.elapsed())
}

fn is_due(at: &mut Option<Instant>, every: Duration) -> bool {
    let due = at.is_none_or(|at| at.elapsed() >= every);
    if due {
        *at = Some(Instant::now());
    }
    due
}

impl Found {
    /// What leaves only gives back. A Mac counts what is read of a machine to
    /// save it once more, up to all of it, and others would be stopped for
    /// memory that nobody took.
    fn holds(&mut self, held_mib: u64, is_leaving: bool) {
        let held_mib = match is_leaving {
            true => held_mib.min(self.held_mib),
            false => held_mib,
        };
        let now = Instant::now();
        if let Some(at) = self.at {
            let since = now - at;
            if since < TELLS_GROWTH {
                return;
            }
            let more = held_mib.saturating_sub(self.held_mib);
            self.grows_mib = (more as f64 / since.as_secs_f64()) as u64;
        }
        (self.held_mib, self.at) = (held_mib, Some(now));
    }
}

impl Held {
    /// It passed the door, and is about to have memory.
    pub(super) fn is_let_in(&self) {
        lock(&self.work).counted = true;
        let slept_with_mib = self.machine.slept_with();
        let mut found = lock(&self.found);
        *found = Found {
            since: Some(Instant::now()),
            slept_with_mib,
            disk_bytes: found.disk_bytes,
            went_on: found.went_on,
            watchers: found.watchers,
            ..Found::default()
        };
    }

    /// It runs again, and by itself no more.
    pub(super) fn went_on(&self) -> Result<()> {
        if self.machine.paused_since().is_some() {
            lock(&self.found).went_on = Some(Instant::now());
            self.machine.is_to_go_on(false)?;
        }
        Ok(())
    }

    /// One that was made when they had more is as large as all they have now.
    fn size_mib(&self, most: u64) -> u64 {
        most.min(lock(&self.made).size.memory_mib.into())
    }

    fn is_leaving(&self) -> bool {
        let work = lock(&self.work);
        work.want == Want::Asleep && work.under_way > 0
    }

    fn starting(&self, most: u64) -> Awake {
        Awake {
            is_watched: lock(&self.found).watchers > 0,
            ..Awake::starting(self.size_mib(most), self.machine.slept_with())
        }
    }

    fn awake(&self, most: u64) -> Awake {
        let is_leaving = self.is_leaving();
        let size_mib = self.size_mib(most);
        let found = lock(&self.found);
        Awake {
            size_mib,
            held_mib: found.held_mib,
            grows_mib: found.grows_mib,
            slept_with_mib: found.slept_with_mib,
            since: ago(found.since).unwrap_or(Duration::MAX),
            trimmed: ago(found.trimmed),
            asked: ago(found.asked),
            just_went_on: ago(found.went_on).is_some_and(|ago| ago < SHORT_FOR),
            is_watched: found.watchers > 0,
            is_leaving,
        }
    }
}

impl Service {
    fn all(&self) -> Vec<Arc<Held>> {
        lock(&self.machines).values().cloned().collect()
    }

    /// Looks what each machine has of the memory.
    fn look_at_memory(&self) {
        for held in self.all() {
            let mib = match held.machine.is_alive() {
                true => self.shared.host.held_mib(&held.machine),
                false => Some(0),
            };
            // One that only just started may not be found yet.
            if let Some(mib) = mib {
                lock(&held.found).holds(mib, held.is_leaving());
            }
        }
    }

    /// Looks what machines have on the disk, those asleep only `at_all`.
    fn look_at_disk(&self, at_all: bool) {
        for held in self.all() {
            if at_all || held.is_counted() {
                let bytes = held.machine.disk_bytes();
                lock(&held.found).disk_bytes = bytes;
            }
        }
        if !at_all {
            return;
        }
        let store = self.store();
        let taken = |_: &std::path::Path, meta: &std::fs::Metadata| {
            std::os::unix::fs::MetadataExt::blocks(meta) * 512
        };
        let images = bytes_in(&store.join("images"), &taken);
        // A copy is a machine's disk, which began as an image's. What
        // machines made from it still share with it is only the copy's own.
        let copies = std::fs::read_dir(store.join("copies"));
        let copies = copies.into_iter().flatten().flatten().map(|copy| {
            let disk = copy.path().join("disk");
            let own = self.shared.host.own_size(&disk).unwrap_or(0);
            let all = disk.metadata().map_or(0, |meta| taken(&disk, &meta));
            own.max(all.saturating_sub(images))
        });
        let others = images + bytes_in(&store.join("tools"), &taken) + copies.sum::<u64>();
        self.others_bytes.store(others, Ordering::Relaxed);
    }

    /// Everything that is awake but the machine called `except`.
    fn awake(&self, except: &str) -> (Vec<Arc<Held>>, Vec<Awake>) {
        let most = self.config().memory_mib;
        let awake = self.all().into_iter();
        let awake = awake.filter(|held| held.machine.name != except && held.is_counted());
        awake.map(|held| (held.clone(), held.awake(most))).unzip()
    }

    fn asleep(&self, except: &str) -> (Vec<Arc<Held>>, Vec<Asleep>) {
        let now = SystemTime::now();
        let asleep = self.all().into_iter();
        let asleep = asleep.filter(|held| held.machine.name != except && !held.is_counted());
        let files = asleep.filter_map(|held| {
            let paused = held.machine.paused_since();
            let (since, bytes) = held.machine.asleep_with().or(paused.map(|at| (at, 0)))?;
            let file = Asleep {
                since: now.duration_since(since).unwrap_or_default(),
                bytes,
                is_paused: paused.is_some(),
            };
            Some((held, file))
        });
        files.unzip()
    }

    fn paused(&self) -> (Vec<Arc<Held>>, Vec<Paused>) {
        let (now, most) = (SystemTime::now(), self.config().memory_mib);
        let paused = self.all().into_iter().filter(|held| !held.is_counted());
        let paused = paused.filter_map(|held| {
            let since = held.machine.paused_since()?;
            let paused = Paused {
                since: now.duration_since(since).unwrap_or_default(),
                one: held.starting(most),
            };
            Some((held, paused))
        });
        paused.unzip()
    }

    fn room(&self) -> Result<Room> {
        let config = self.config();
        let machines = self.all();
        let found = |of: fn(&Held) -> u64| machines.iter().map(|held| of(held)).sum::<u64>();
        let (free_mib, pressure) = self.shared.host.free_memory()?;
        let free = self.shared.host.free_disk(&self.store())?;
        let (held_bytes, free_bytes) = match setup::pool_size(&self.root) {
            // It says itself what is on it, and takes more as it needs to.
            Some(pool) => (
                pool.saturating_sub(free),
                free + self.shared.host.free_disk(&self.root)?,
            ),
            None => {
                let machines = found(|held| lock(&held.found).disk_bytes);
                (machines + self.others_bytes.load(Ordering::Relaxed), free)
            }
        };
        Ok(Room {
            memory_mib: config.memory_mib,
            computer_mib: free_mib + found(|held| lock(&held.found).held_mib),
            pressure,
            disk_bytes: config.disk_bytes,
            held_bytes,
            free_bytes,
        })
    }

    /// What awake machines hold between them, in MiB.
    pub fn held_mib(&self) -> u64 {
        let machines = self.all();
        machines.iter().map(|held| lock(&held.found).held_mib).sum()
    }

    /// What machines, copies and images have on the disk.
    pub fn used(&self) -> Result<u64> {
        Ok(self.room()?.held_bytes)
    }

    /// The memory of a machine nobody chose a size for.
    pub(super) fn usual_mib(&self) -> Result<u32> {
        let all_mib = self.shared.host.all_memory()? >> 20;
        let given_gb = self.config().amounts().memory_gb;
        Ok(vm_core::sizes(given_gb, all_mib).1 << 10)
    }

    /// The next that is likely to start: who waits to go on, or one more.
    fn one_more(&self, paused: &[Paused]) -> Result<Awake> {
        let next = vm_core::next_to_go_on(paused).map(|at| paused[at].one);
        next.map_or_else(|| Ok(Awake::starting(self.usual_mib()?.into(), None)), Ok)
    }

    /// What there is too little of for one more.
    pub fn short(&self) -> Result<Short> {
        let (_, awake) = self.awake("");
        let (room, one) = (self.room()?, self.one_more(&self.paused().1)?);
        let short = vm_core::short_of_disk(&room, &awake, &one);
        Ok(short.map_or(Short::default(), |(disk_bytes, full)| Short {
            disk_bytes,
            wanted_free: match full {
                Full::ComputersDisk => room.wants_free(one.size_mib),
                _ => 0,
            },
        }))
    }

    /// Whether somebody waits for what a machine on its way to sleep gives up.
    pub(super) fn is_short(&self) -> bool {
        self.is_tight.load(Ordering::Relaxed) || self.is_waited_for()
    }

    fn is_waited_for(&self) -> bool {
        lock(&self.short_at).is_some_and(|at| at.elapsed() < SHORT_FOR)
    }

    /// Whether the machine called `name` may start beside those awake, making
    /// room for it if that takes only memory files nobody has woken for a
    /// while.
    pub(super) fn admit(&self, name: &str, size: Size) -> Done<()> {
        self.look_at_memory();
        let (_, awake) = self.awake(name);
        let config = self.config();
        let size_mib = config.memory_mib.min(size.memory_mib.into());
        let one = match self.held(name) {
            Ok(held) => Awake {
                size_mib,
                ..held.starting(size_mib)
            },
            Err(_) => Awake::starting(size_mib, None),
        };
        let (paused, waiting) = self.paused();
        let next = vm_core::next_to_go_on(&waiting).map(|at| &*paused[at].machine.name);
        self.grow_pool(&awake, one.size_mib)?;
        let (files, asleep) = self.asleep(name);
        let room = self.room()?;
        let turn = one.is_watched || next == Some(name);
        let full = match vm_core::admit(&room, &awake, &one, &asleep, turn) {
            Admission::Go => return Ok(()),
            Admission::Drop(which) => return Ok(drop_memory(&files, which)?),
            Admission::Wait(full) => full,
        };
        *lock(&self.short_at) = Some(Instant::now());
        let it = if cfg!(target_os = "macos") {
            "Mac"
        } else {
            "computer"
        };
        Err(Failed::Full(match full {
            Full::Memory => format!(
                "Sandboxes are using all the memory they may, {} GB. This starts when another \
                 sandbox sleeps.",
                config.memory_mib.div_ceil(1024)
            ),
            Full::ComputersMemory => {
                format!("This {it} is short of memory. This starts when another sandbox sleeps.")
            }
            Full::Disk => format!(
                "Sandboxes use {} of the {} GB you allow. To start this one, delete a sandbox or allow more.",
                gb(room.held_bytes),
                gb(config.disk_bytes)
            ),
            Full::ComputersDisk => format!(
                "This {it}’s disk is nearly full. Sandboxes stay asleep until {} GB is free. \
                 They’re using {} GB.",
                gb(room.wants_free(one.size_mib)),
                gb(room.held_bytes)
            ),
        }))
    }

    /// Takes the next step there is for memory and disk, and answers whether
    /// to look again at once.
    pub fn keep_room(self: &Arc<Self>, looked: &mut Looked) -> Result<bool> {
        self.look_at_memory();
        let is_time = is_due(&mut looked.step, STEPS_EVERY);
        if is_time {
            self.look_at_disk(is_due(&mut looked.at_all, LOOKS_AT_ALL_EVERY));
        }
        let (machines, awake) = self.awake("");
        let (paused, waiting) = self.paused();
        let one = self.one_more(&waiting)?;
        if is_time {
            // The disk running out is worse than its file not growing.
            if let Err(error) = self.grow_pool(&awake, one.size_mib) {
                tracing::warn!("the disk for machines doesn't grow: {error:#}");
            }
            self.keep_disk(&machines, &awake)?;
        }
        let room = self.room()?;
        self.hold_to(room.memory_mib)?;
        let waits = self.is_waited_for() || !waiting.is_empty();
        let step = vm_core::relief(&room, &awake, &one, waits);
        let is_tight = matches!(step, Some(Relief::AskToSleep(_) | Relief::Pause(_)));
        self.is_tight.store(is_tight, Ordering::Relaxed);
        match step {
            Some(Relief::Pause(at)) => self.pause(&machines[at])?,
            _ if !is_time => {}
            Some(Relief::Trim(at)) => {
                lock(&machines[at].found).trimmed = Some(Instant::now());
                has(&machines[at], "trimmed", |socket| {
                    guest::trim(socket).map(drop)
                });
            }
            Some(Relief::AskToSleep(at)) => {
                lock(&machines[at].found).asked = Some(Instant::now());
                has(&machines[at], "resting", guest::rest);
            }
            None => {
                if let Some(at) = vm_core::next_to_go_on(&waiting) {
                    self.go_on(&paused[at]);
                }
            }
        }
        Ok(vm_core::is_tight(&room, &awake))
    }

    /// Has the computer's own system know what machines may have, once they
    /// have no more than that: it would end one of them at once.
    fn hold_to(&self, mib: u64) -> Result<()> {
        if self.held_to.load(Ordering::Relaxed) == mib || self.held_mib() > mib {
            return Ok(());
        }
        // A system that can't is not asked each second.
        self.held_to.store(mib, Ordering::Relaxed);
        self.shared.host.hold_to(mib)
    }

    /// Makes room on the disk, and puts every machine to sleep when it is
    /// about to run out. None wakes again until there is some.
    fn keep_disk(self: &Arc<Self>, machines: &[Arc<Held>], awake: &[Awake]) -> Result<()> {
        let room = self.room()?;
        if vm_core::disk_relief(&room, awake, &[]).is_none() {
            return Ok(());
        }
        let (files, asleep) = self.asleep("");
        match vm_core::disk_relief(&room, awake, &asleep) {
            Some(DiskRelief::Drop(which)) => drop_memory(&files, which)?,
            Some(DiskRelief::AllSleep) => {
                *lock(&self.short_at) = Some(Instant::now());
                for held in machines {
                    if lock(&held.work).want == Want::Awake {
                        tracing::warn!(machine = held.machine.name, "asleep: the disk is full");
                        self.carry(held, Want::Asleep);
                    }
                }
            }
            None => {}
        }
        Ok(())
    }

    /// Has the file that machines are in, where there is one, be as large as
    /// one more of `size_mib` takes.
    fn grow_pool(&self, awake: &[Awake], size_mib: u64) -> Result<()> {
        let Some(size) = setup::pool_size(&self.root) else {
            return Ok(());
        };
        let _one = lock(&self.growing);
        let free = self.shared.host.free_disk(&self.store())?;
        match vm_core::pool(&self.room()?, size, free, awake, size_mib) {
            Some(to) => setup::grow_pool(&self.root, to),
            None => Ok(()),
        }
    }

    /// Stops a machine where it is, which takes milliseconds, and saves it.
    fn pause(self: &Arc<Self>, held: &Arc<Held>) -> Result<()> {
        // One that is busy is on its way somewhere already.
        let Ok(turn) = held.turn.try_lock() else {
            return Ok(());
        };
        if lock(&held.work).want == Want::Asleep || !held.machine.is_alive() {
            return Ok(());
        }
        tracing::warn!(machine = held.machine.name, "stopped to make room");
        held.machine.is_to_go_on(true)?;
        if let Err(error) = self.shared.host.set_running(&held.machine, false) {
            held.machine.is_to_go_on(false)?;
            return Err(error);
        }
        // Its devices would wait for an answer until they gave up on one, and
        // say nothing of why it stands still.
        held.cut.notify_waiters();
        drop(turn);
        self.carry(held, Want::Asleep);
        Ok(())
    }

    fn go_on(self: &Arc<Self>, held: &Arc<Held>) {
        let size = lock(&held.made).size;
        let fits = {
            let _door = lock(&self.door);
            self.admit(&held.machine.name, size)
        };
        if fits.is_ok() {
            self.carry(held, Want::Awake);
        }
    }

    /// Counts somebody as looking at the machine called `name` until what this
    /// answers is dropped.
    pub fn watch(&self, name: &str) -> Done<Watched> {
        let held = self.held(name)?;
        lock(&held.found).watchers += 1;
        Ok(Watched(held))
    }

    /// Changes what sandboxes may have. What is awake stays awake, unless it
    /// has more than that.
    pub fn set_limits(&self, memory_mib: u64, disk_bytes: u64) -> Done<()> {
        self.changeable()?;
        let used = self.used()?;
        let mut config = self.config();
        if disk_bytes < config.disk_bytes && disk_bytes < used {
            return Err(Failed::Refused(format!(
                "Sandboxes have {} GB on the disk already.",
                gb(used)
            )));
        }
        config.give(&self.root, memory_mib, disk_bytes)?;
        config.write(&self.root)?;
        *lock(&self.config) = config;
        Ok(())
    }
}

impl Config {
    /// Gives sandboxes this much from now on.
    pub fn give(&mut self, root: &std::path::Path, memory_mib: u64, disk_bytes: u64) -> Done<()> {
        let pool = setup::pool_size(root).unwrap_or(0);
        if disk_bytes < self.disk_bytes && disk_bytes < pool {
            return Err(Failed::Refused(format!(
                "{} GB of the disk are set aside for sandboxes already.",
                gb(pool)
            )));
        }
        (self.memory_mib, self.disk_bytes) = (memory_mib, disk_bytes);
        Ok(())
    }
}

/// To the nearest, as people are told of them.
fn gb(bytes: u64) -> u64 {
    (bytes + (1 << 29)) >> 30
}

/// Has what is said to a machine that runs be said without waiting for it.
fn has(
    held: &Arc<Held>,
    what: &'static str,
    say: impl FnOnce(&std::path::Path) -> Result<()> + Send + 'static,
) {
    let held = held.clone();
    std::thread::spawn(move || {
        let socket = held.machine.socket("vsock").map_err(Into::into);
        if let Err(error) = socket.and_then(|socket| say(&socket)) {
            tracing::info!(machine = held.machine.name, "not {what}: {error:#}");
        }
    });
}

fn drop_memory(files: &[Arc<Held>], which: Vec<usize>) -> Result<()> {
    for held in which.into_iter().map(|at| &files[at]) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_that_is_being_saved_never_counts_for_more() {
        let long_ago = Instant::now() - Duration::from_secs(1);
        let mut found = Found {
            held_mib: 1700,
            at: Some(long_ago),
            ..Found::default()
        };
        found.holds(2900, true);
        assert_eq!((found.held_mib, found.grows_mib), (1700, 0));
        found.at = Some(long_ago);
        found.holds(400, true);
        assert_eq!(found.held_mib, 400);
        found.at = Some(long_ago);
        found.holds(900, false);
        assert_eq!(found.held_mib, 900);
        assert!(
            (400..=500).contains(&found.grows_mib),
            "{}",
            found.grows_mib
        );
    }

    /// A disk that is set aside in one file never gets smaller, and to say it
    /// had would leave its person looking for the room.
    #[test]
    fn less_disk_is_given_only_where_none_is_set_aside() {
        let root = std::env::temp_dir().join(format!("vmd-give-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut config = Config {
            memory_mib: 8 << 10,
            disk_bytes: 100 << 30,
            network: [10, 213],
            image: String::new(),
            owner: 0,
            account: String::new(),
            by_administrator: false,
            channel: String::new(),
        };
        config.give(&root, 8 << 10, 60 << 30).unwrap();
        let pool = std::fs::File::create(root.join("pool")).unwrap();
        pool.set_len(40 << 30).unwrap();
        config.give(&root, 8 << 10, 50 << 30).unwrap();
        let refused = config.give(&root, 8 << 10, 30 << 30);
        assert!(matches!(refused, Err(Failed::Refused(said)) if said.contains("40 GB")));
        assert_eq!(config.disk_bytes, 50 << 30);
        std::fs::remove_dir_all(&root).unwrap();
    }
}

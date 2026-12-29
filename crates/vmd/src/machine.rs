//! One machine: its files, its process, and carrying out the steps
//! `vm-core` picks.
//!
//! ```text
//! machines/<name>/
//!   made.json      how it was asked for, and its number on this computer
//!   disk           the whole disk, a clone of an image's or a copy's
//!   kernel         what it boots, which its disk has the modules of
//!   disk.before    the disk as it was before a wake that isn't over
//!   tools          the disk amux and the agents are on, as it was at boot
//!   memory/        what it slept with: memory, state, made-on, used, and
//!                  how many MiB it held
//!   paused         it was stopped to make room, and goes on by itself
//!   api, vsock     the running process's sockets
//! ```

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context as _, Result, bail};
use futures_util::future::BoxFuture;
use os::fs::{exchange, sync_dir, write_durably};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use vm_core::{Answer, Memory, Pressure, Process, Seen, Step, Want};

use crate::guest;
use crate::image::hex;
use crate::service::{Config, Done};
use crate::update::Parts;

/// A machine that was loaded answers in under a second, unless a busy computer
/// or a slow disk is late with its memory. Giving up costs its programs.
const WAKES_WITHIN: Duration = Duration::from_secs(30);
/// A disk to check, or a computer busy with others, makes a start slow.
const STARTS_WITHIN: Duration = Duration::from_secs(120);
/// A machine's kernel gives back memory it no longer uses every two seconds,
/// about 500 MB at a time. It is done when none came back for a while.
const GIVES_BACK_EVERY: Duration = Duration::from_millis(2600);
const GIVES_BACK_WITHIN: Duration = Duration::from_secs(30);
/// Less than this comes and goes by itself.
const FALL_MIB: u64 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub cpus: u32,
    pub memory_mib: u32,
}

/// How a machine was asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    pub number: u16,
    /// The copy it started from, or none for the plain image.
    pub copy: Option<String>,
    /// As it was asked for, so that asking again can be told from asking
    /// for something else.
    pub asked: Size,
    /// What it starts with next.
    pub size: Size,
    pub at_ms: i64,
    /// Where the profile that has it takes links.
    pub links_to: Option<PathBuf>,
}

/// How a machine's process starts.
#[derive(Clone, Copy, Debug)]
pub enum First<'a> {
    /// From its disk.
    Boot(&'a Made),
    /// With nothing, until it is told what to load.
    Empty,
}

/// What machines need of what they are on, which is a Linux computer with
/// Firecracker or a Mac with amux's own engine. Each has a process for every
/// machine, which outlives this service.
pub trait Host: Send + Sync {
    /// Makes `to` a copy of a disk or a memory file that takes no room until
    /// one of the two is written to.
    fn clone_file(&self, from: &Path, to: &Path) -> io::Result<()> {
        os::fs::clone_file(from, to)
    }
    /// What is free on the disk that `folder` is on.
    fn free_disk(&self, folder: &Path) -> io::Result<u64> {
        os::fs::free_space(folder)
    }
    /// What a file has on the disk that no other file shares.
    fn own_size(&self, file: &Path) -> io::Result<u64> {
        os::fs::own_size(file)
    }
    /// Where the machine is on its network.
    fn address(&self, machine: &Machine) -> String;
    /// Whether the machine's process, or anything it left, is alive.
    fn is_alive(&self, machine: &Machine) -> bool;
    fn spawn(&self, machine: &Machine, first: First<'_>) -> Result<()>;
    /// Ends the process, as pulling the plug would.
    fn end(&self, machine: &Machine) -> Result<()>;
    /// What a live process is doing. One that was only just started is given
    /// time to answer.
    fn state(&self, machine: &Machine) -> Result<Process>;
    fn set_running(&self, machine: &Machine, running: bool) -> Result<()>;
    /// Writes a machine that is held still into `folder`: `state`, and the
    /// pages in use into `memory`, leaving what else is in that file. After
    /// a wake the rest of them are only there.
    fn save(&self, machine: &Machine, folder: &Path) -> Result<()>;
    /// Does that backwards, and runs it.
    fn load(&self, machine: &Machine, folder: &Path) -> Result<()>;
    /// What the machine has of the computer's memory now, in MiB: what is
    /// written nowhere, and so what a sleep saves and gives back.
    fn held_mib(&self, machine: &Machine) -> Option<u64>;
    /// Readies `memory`, a clone of the file the machine was loaded from,
    /// for what `save` writes into it.
    fn before_save(&self, machine: &Machine, memory: &Path) -> Result<()>;
    fn network_is_open(&self, machine: &Machine) -> bool;
    fn set_network(&self, machine: &Machine, open: bool) -> Result<()>;
    /// Sets again what machines need of the computer's own network, where that
    /// changed. Asked every minute.
    fn keep_network(&self) -> Result<()> {
        Ok(())
    }
    /// Removes what the machine has here outside its folder.
    fn forget(&self, machine: &Machine);
    /// Gives a file to whom the machines' processes run as, and to nobody
    /// else.
    fn hand_over(&self, path: &Path) -> io::Result<()>;
    /// What is free of the computer's memory, in MiB, beside what the
    /// machines hold, and what its system says of that.
    fn free_memory(&self) -> Result<(u64, Pressure)>;
    /// All the memory the computer has.
    fn all_memory(&self) -> io::Result<u64> {
        os::system::total_memory_bytes()
    }
    /// Has the computer's own system hold all machines to `mib` between them,
    /// where it can.
    fn hold_to(&self, _mib: u64) -> Result<()> {
        Ok(())
    }
    /// How many machines the kernel ended for want of memory, ever. Zero on a
    /// computer whose kernel doesn't say.
    fn ended_for_memory(&self) -> u64 {
        0
    }

    /// The folder with the disk and kernel machines start from, which `name`
    /// names, made ready in `images`. `downloaded` hears how far it is.
    fn image<'a>(
        &'a self,
        images: &'a Path,
        name: &'a str,
        downloaded: &'a (dyn Fn(Option<u32>) + Send + Sync),
    ) -> BoxFuture<'a, Result<PathBuf>>;
    /// The disk in `tools` with the newest amux and agents for machines that
    /// start from `image`, made unless it is there.
    fn tools<'a>(&'a self, tools: &'a Path, image: &'a Path) -> BoxFuture<'a, Result<PathBuf>>;

    /// Has a service that is an amux of its own, `version`, go on as the
    /// newer one whoever has it hands over.
    fn take_up<'a>(
        &'a self,
        version: &'a Version,
        config: &'a Config,
        parts: Parts,
    ) -> BoxFuture<'a, Done<()>>;
    /// Has the service, its machines and all they have go.
    fn begin_turning_off(&self, root: &Path, account: &str) -> Result<()>;
}

/// What every machine on this computer shares.
#[derive(Clone)]
pub struct Shared {
    pub machines: PathBuf,
    pub host: Arc<dyn Host>,
    /// The computer as a memory file depends on it: one saved on anything else
    /// starts from its disk instead.
    pub fingerprint: String,
}

pub struct Machine {
    pub name: String,
    pub dir: PathBuf,
    pub number: u16,
    host: Arc<dyn Host>,
}

impl Machine {
    pub fn open(shared: &Shared, name: &str) -> Result<(Machine, Made)> {
        let dir = shared.machines.join(name);
        let made: Made = serde_json::from_slice(&fs::read(dir.join("made.json"))?)?;
        let machine = Machine {
            name: name.to_owned(),
            dir,
            number: made.number,
            host: shared.host.clone(),
        };
        Ok((machine, made))
    }

    pub fn is_alive(&self) -> bool {
        self.host.is_alive(self)
    }

    /// What the system inside is known by, for as long as the machine lives.
    pub fn id(&self) -> String {
        hex(&Sha256::digest(self.name.as_bytes())[..16])
    }

    pub fn address(&self) -> String {
        self.host.address(self)
    }

    /// Makes a machine whole or not at all, from the disk and kernel in the
    /// folder `from`.
    pub fn make(shared: &Shared, name: &str, made: &Made, from: &Path) -> Result<Machine> {
        let new = shared.machines.join(format!(".new-{name}"));
        clear(&new)?;
        fs::create_dir(&new)?;
        (shared.host)
            .clone_file(&from.join("disk"), &new.join("disk"))
            .context("the disk could not be cloned")?;
        fs::hard_link(from.join("kernel"), new.join("kernel"))?;
        write_durably(&new.join("made.json"), &serde_json::to_vec(made)?)?;
        for own in [&new, &new.join("disk")] {
            shared.host.hand_over(own)?;
        }
        File::open(new.join("disk"))?.sync_all()?;
        sync_dir(&new)?;
        fs::rename(&new, shared.machines.join(name))?;
        sync_dir(&shared.machines)?;
        Ok(Machine::open(shared, name)?.0)
    }

    pub fn write_made(&self, made: &Made) -> Result<()> {
        Ok(write_durably(
            &self.dir.join("made.json"),
            &serde_json::to_vec(made)?,
        )?)
    }

    /// Has it start with what `made` says from now on. Its memory is of the
    /// size it had, and goes first: cut off in between, it starts from its
    /// disk at that size, and is asked again.
    pub fn resize(&self, made: &Made) -> Result<()> {
        self.drop_memory()?;
        self.write_made(made)
    }

    /// Has it start from its disk next. Its memory goes whole or not at all.
    pub fn drop_memory(&self) -> Result<()> {
        let old = self.file("memory.old");
        clear(&old)?;
        match fs::rename(self.file("memory"), &old) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            moved => moved?,
        }
        sync_dir(&self.dir)?;
        Ok(clear(&old)?)
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// What to bind or dial for one of the machine's sockets, whose own path
    /// may be longer than those may be.
    pub fn socket(&self, name: &str) -> io::Result<PathBuf> {
        agent_dir::local_socket::address(&self.file(name))
    }

    pub fn has_disk(&self) -> bool {
        self.file("disk").exists() || self.file("disk.before").exists()
    }

    pub fn memory(&self) -> Memory {
        let memory = self.file("memory");
        if !memory.exists() {
            Memory::None
        } else if memory.join("used").exists() {
            Memory::Used
        } else {
            Memory::Ready
        }
    }

    /// When it went to sleep and the bytes that go with its memory, for one
    /// that sleeps with it.
    pub fn asleep_with(&self) -> Option<(SystemTime, u64)> {
        if self.memory() != Memory::Ready || self.is_alive() {
            return None;
        }
        let memory = self.file("memory/memory");
        let since = fs::metadata(&memory).ok()?.modified().ok()?;
        Some((since, self.host.own_size(&memory).ok()?))
    }

    /// What it held of the computer's memory as it last fell asleep, in MiB,
    /// where it wakes with that.
    pub fn slept_with(&self) -> Option<u64> {
        let held = fs::read_to_string(self.file("memory/held")).ok()?;
        held.parse().ok().filter(|_| self.memory() == Memory::Ready)
    }

    /// Since when it has waited to go on, for one that was stopped to make
    /// room.
    pub fn paused_since(&self) -> Option<SystemTime> {
        fs::metadata(self.file("paused")).ok()?.modified().ok()
    }

    pub fn is_to_go_on(&self, by_itself: bool) -> io::Result<()> {
        match by_itself {
            true => write_durably(&self.file("paused"), b""),
            false => clear(&self.file("paused")),
        }
    }

    /// What its files have on the disk that no other has. One that several
    /// share is counted in parts.
    pub fn disk_bytes(&self) -> u64 {
        bytes_in(&self.dir, &|file, _| self.host.own_size(file).unwrap_or(0))
    }

    pub fn process(&self) -> Result<Process> {
        if !self.is_alive() {
            return Ok(Process::None);
        }
        match self.host.state(self) {
            Ok(state) => Ok(state),
            // It ended while it was asked, or it is no use to anyone.
            Err(_) => {
                self.host.end(self)?;
                Ok(Process::None)
            }
        }
    }

    /// Looks at everything the next step depends on. `asked` is when this
    /// machine was first seen running and not answering.
    pub fn look(
        &self,
        shared: &Shared,
        asked: &mut Option<Instant>,
        failed: Option<Step>,
    ) -> Result<Seen> {
        let process = self.process()?;
        let before = self.file("disk.before").exists();
        let answer = if process != Process::Running {
            *asked = None;
            Answer::NotYet
        } else if guest::answers(&self.socket("vsock")?) {
            *asked = None;
            Answer::Yes
        } else {
            let within = if before { WAKES_WITHIN } else { STARTS_WITHIN };
            if asked.get_or_insert_with(Instant::now).elapsed() > within {
                Answer::TooLate
            } else {
                Answer::NotYet
            }
        };
        Ok(Seen {
            process,
            memory: self.memory(),
            fits: fs::read_to_string(self.file("memory/made-on"))
                .is_ok_and(|on| on == shared.fingerprint),
            before,
            network: self.host.network_is_open(self),
            answer,
            failed,
        })
    }

    pub fn take(
        &self,
        step: Step,
        shared: &Shared,
        made: &Made,
        tools: Option<&Path>,
    ) -> Result<()> {
        let disk = self.file("disk");
        let before = self.file("disk.before");
        let memory = self.file("memory");
        match step {
            Step::KeepDisk => {
                let new = self.file("disk.new");
                clear(&new)?;
                self.host.clone_file(&disk, &new)?;
                self.host.hand_over(&new)?;
                fs::rename(&new, &before)?;
                sync_dir(&self.dir)?;
            }
            Step::PutDiskBack => {
                fs::rename(&before, &disk)?;
                sync_dir(&self.dir)?;
            }
            Step::DropKept => {
                fs::remove_file(&before)?;
                sync_dir(&self.dir)?;
            }
            Step::DropMemory => self.drop_memory()?,
            Step::Boot => {
                let own = self.file("tools");
                // A computer that has only just started may still be looking for
                // a newer one: the machine keeps the one it has.
                if let Some(tools) = tools {
                    clear(&own)?;
                    fs::hard_link(tools, &own)?;
                }
                self.spawn(First::Boot(made))?;
            }
            Step::Spawn => self.spawn(First::Empty)?,
            Step::MarkUsed => {
                File::create(memory.join("used"))?.sync_all()?;
                sync_dir(&memory)?;
            }
            Step::Load => self.host.load(self, &memory)?,
            Step::OpenNetwork => self.host.set_network(self, true)?,
            Step::ShutNetwork => self.host.set_network(self, false)?,
            Step::Wait => std::thread::sleep(Duration::from_millis(20)),
            Step::Pause => {
                // Its memory and its disk are of one moment either way. This
                // is for a start from the disk alone.
                if let Err(error) = guest::freeze(&self.socket("vsock")?) {
                    tracing::warn!(machine = self.name, "not frozen: {error:#}");
                }
                self.host.set_running(self, false)?;
            }
            Step::Resume => self.host.set_running(self, true)?,
            Step::Save => self.save(shared)?,
            Step::End => self.host.end(self)?,
        }
        Ok(())
    }

    fn spawn(&self, first: First<'_>) -> Result<()> {
        for socket in ["api", "vsock"] {
            clear(&self.file(socket))?;
        }
        self.host.spawn(self, first)
    }

    /// Has the machine give back the memory its files take, so that a sleep
    /// has less to save, and waits until it has or `is_time` says there is none.
    /// It sleeps without this, too.
    fn trim(&self, is_time: impl Fn() -> bool) {
        let trimmed = self.socket("vsock").map_err(Into::into);
        match trimmed.and_then(|socket| guest::trim(&socket)) {
            Ok(false) => return,
            Ok(true) => {}
            Err(error) => {
                tracing::warn!(machine = self.name, "not trimmed: {error:#}");
                return;
            }
        }
        let trimmed = Instant::now();
        let mut falls = Falls::default();
        while is_time()
            && let Some(held) = self.host.held_mib(self)
            && falls.go_on(held, trimmed.elapsed())
        {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Writes the memory beside the last one and swaps the two. The new one
    /// starts as a clone of the last, because a machine that was loaded only
    /// has the pages it touched since.
    fn save(&self, shared: &Shared) -> Result<()> {
        let memory = self.file("memory");
        let new = self.file("memory.new");
        clear(&new)?;
        fs::create_dir(&new)?;
        self.host.hand_over(&new)?;
        let had = memory.exists();
        if had {
            (self.host).clone_file(&memory.join("memory"), &new.join("memory"))?;
            self.host.hand_over(&new.join("memory"))?;
            // It is only larger with them.
            if let Err(error) = self.host.before_save(self, &new.join("memory")) {
                tracing::warn!(machine = self.name, "its memory file: {error:#}");
            }
        }
        let held = self.host.held_mib(self);
        if let Err(error) = self.host.save(self, &new) {
            clear(&new)?;
            return Err(error);
        }
        if let Some(held) = held {
            fs::write(new.join("held"), held.to_string())?;
        }
        write_durably(&new.join("made-on"), shared.fingerprint.as_bytes())?;
        File::open(self.file("disk"))?.sync_all()?;
        sync_dir(&new)?;
        if had {
            exchange(&new, &memory)?;
        } else {
            fs::rename(&new, &memory)?;
        }
        sync_dir(&self.dir)?;
        // The running process still has the last file open, and is about to
        // end.
        Ok(clear(&new)?)
    }

    /// Clones the machine's disk, awake or asleep, for others to start from.
    pub fn copy_to(&self, copies: &Path, name: &str) -> Result<()> {
        let new = copies.join(format!(".new-{name}"));
        clear(&new)?;
        fs::create_dir_all(&new)?;
        let running = self.process()? == Process::Running;
        if running {
            guest::freeze(&self.socket("vsock")?)?;
        }
        let cloned = (self.host).clone_file(&self.file("disk"), &new.join("disk"));
        // It undoes its own freeze if this doesn't reach it.
        if running {
            guest::answers(&self.socket("vsock")?);
        }
        cloned?;
        fs::hard_link(self.file("kernel"), new.join("kernel"))?;
        File::open(new.join("disk"))?.sync_all()?;
        sync_dir(&new)?;
        fs::rename(&new, copies.join(name))?;
        Ok(sync_dir(copies)?)
    }

    /// Deletes the machine, whatever it is doing.
    pub fn delete(&self, shared: &Shared) -> Result<()> {
        self.host.end(self)?;
        self.host.forget(self);
        let gone = shared.machines.join(format!(".gone-{}", self.name));
        clear(&gone)?;
        fs::rename(&self.dir, &gone)?;
        sync_dir(&shared.machines)?;
        Ok(clear(&gone)?)
    }
}

/// What a machine holds, as it gives memory back.
#[derive(Default)]
struct Falls {
    /// The least it held, and when it first did.
    least: Option<(u64, Duration)>,
}

impl Falls {
    /// Whether to look again, `at` this long after it was trimmed.
    fn go_on(&mut self, held_mib: u64, at: Duration) -> bool {
        let (least, since) = *self.least.get_or_insert((held_mib, at));
        if held_mib + FALL_MIB <= least {
            self.least = Some((held_mib, at));
            return at < GIVES_BACK_WITHIN;
        }
        at < GIVES_BACK_WITHIN && at < since + GIVES_BACK_EVERY
    }
}

/// What the files in `folder` come to by `size`, which is asked of each. One
/// with several names counts for each of them by its share.
pub fn bytes_in(folder: &Path, size: &dyn Fn(&Path, &fs::Metadata) -> u64) -> u64 {
    use std::os::unix::fs::MetadataExt as _;

    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    // One that goes meanwhile has nothing.
    let all = entries.filter_map(|entry| {
        let meta = entry.metadata().ok()?;
        Some(match () {
            () if meta.is_dir() => bytes_in(&entry.path(), size),
            () if meta.is_file() => size(&entry.path(), &meta) / meta.nlink().max(1),
            () => 0,
        })
    });
    all.sum()
}

/// Removes a file or a folder, or nothing where there is none.
pub fn clear(path: &Path) -> io::Result<()> {
    let removed = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    match removed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Carries a machine to what `want` says until it is there, or says why it
/// can't be. `is_short` while others wait for the room it would give up.
pub fn drive(
    machine: &Machine,
    shared: &Shared,
    made: &Made,
    tools: Option<&Path>,
    want: impl Fn() -> Want,
    is_short: impl Fn() -> bool,
    may_start: impl Fn() -> Result<()>,
) -> Result<()> {
    let mut asked = None;
    let mut failed = None;
    let mut booted = false;
    let mut allowed = false;
    let mut trimmed = false;
    loop {
        let seen = machine.look(shared, &mut asked, failed)?;
        let Some(step) = vm_core::next(want(), &seen) else {
            return Ok(());
        };
        if !allowed && seen.process == Process::None && want() == Want::Awake {
            may_start()?;
            allowed = true;
        }
        if step == Step::Boot && std::mem::replace(&mut booted, true) {
            bail!("the machine does not start");
        }
        if step == Step::Pause && !std::mem::replace(&mut trimmed, true) {
            machine.trim(|| want() == Want::Asleep && !is_short());
            // It may be wanted by now.
            continue;
        }
        if step != Step::Wait {
            tracing::debug!(machine = machine.name, ?step, "step");
        }
        match machine.take(step, shared, made, tools) {
            Ok(()) => failed = None,
            Err(error) if matches!(step, Step::Load | Step::Save | Step::Pause) => {
                tracing::warn!(machine = machine.name, ?step, "{error:#}");
                failed = Some(step);
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Machine {
        pub(crate) fn of_a_test(dir: PathBuf) -> Machine {
            Machine {
                name: "one".into(),
                dir,
                number: 0,
                host: Arc::new(crate::host::Computer {
                    network: [10, 213],
                    firecracker: PathBuf::new(),
                    machines: PathBuf::new(),
                    user: (0, 0),
                    net: Default::default(),
                }),
            }
        }
    }

    /// When it stops waiting for a machine that holds this many MB after each
    /// second.
    fn waits(held: impl Fn(u64) -> u64) -> Duration {
        let mut falls = Falls::default();
        let looks = (0..2_000).map(|look| Duration::from_millis(look * 20));
        let mut looks = looks.filter(|at| !falls.go_on(held(at.as_secs()), *at));
        looks.next().expect("it ends")
    }

    #[test]
    fn a_machine_is_waited_for_while_it_gives_memory_back() {
        // One of 8 GB, as it was measured: nothing for a moment, and then
        // some every two seconds.
        let steps = |second: u64| 4567 - 500 * (second / 2).min(7);
        let took = waits(steps);
        assert!((16..17).contains(&took.as_secs()), "{took:?}");
        // Nothing comes back, but for what comes and goes by itself.
        assert_eq!(waits(|second| 700 - second % 2 * 8).as_secs(), 2);
        assert_eq!(waits(|second| 90_000 - 500 * second), GIVES_BACK_WITHIN);
    }

    /// Whatever stops a change of size, the memory of the old one is never
    /// there with the new one written down: it would wake with more than is
    /// counted.
    #[test]
    fn a_change_of_size_cut_off_leaves_no_memory_of_another() {
        let dir = std::env::temp_dir().join(format!("vmd-size-{}", std::process::id()));
        clear(&dir).unwrap();
        fs::create_dir_all(dir.join("memory")).unwrap();
        let machine = Machine::of_a_test(dir.clone());
        let size = |memory_mib| Size {
            cpus: 2,
            memory_mib,
        };
        let mut made = Made {
            number: 0,
            copy: None,
            asked: size(8192),
            size: size(4096),
            at_ms: 0,
            links_to: None,
        };
        // It can't be written over a folder.
        fs::create_dir_all(dir.join("made.json/in-the-way")).unwrap();
        assert_eq!(machine.memory(), Memory::Ready);
        machine.resize(&made).unwrap_err();
        assert_eq!(machine.memory(), Memory::None);

        clear(&dir.join("made.json")).unwrap();
        made.size = size(2048);
        machine.resize(&made).unwrap();
        let written = fs::read(dir.join("made.json")).unwrap();
        assert_eq!(serde_json::from_slice::<Made>(&written).unwrap(), made);
        clear(&dir).unwrap();
    }
}

//! What machines need of a Mac: amux's own engine (`crates/mac-vm`), a
//! process for each machine. Nothing here takes root, so the service is a part
//! of the person's amux and ends with it. The machines don't.
//!
//! ```text
//! <root>/config.json, state.json   as on a Linux computer
//! <root>/service.sock              what answers for the machines
//! <root>/store/amux/<version>      what goes into machines as their amux
//! <root>/store/machines/<name>/    as on a Linux computer, and:
//!   machine.json                   what the engine is told to start
//!   process, pid                   locked for as long as it lives, and which
//!   console, log                   what the system inside and the engine said
//! ```

use std::collections::HashMap;
use std::fs::{self, File, TryLockError};
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, anyhow, bail};
use futures_util::future::BoxFuture;
use os::fs::sync_dir;
use os::process::ProcessRef;
use semver::Version;
use serde_json::json;
use sha2::{Digest as _, Sha256};
use tokio::sync::Notify;
use vm_core::{Amounts, Pressure, Process};

use crate::host::command;
use crate::image::{self, hex};
use crate::machine::{First, Host, Machine, clear};
use crate::serve::{answer_on, listen_on};
use crate::service::{Config, Done, Failed, Service};
use crate::setup::set_mode;
use crate::{tools, update};

mod inside;

pub use inside::Inside;

/// How long what is counted twice of a machine's memory is taken to be the
/// same, and how long once it has so much more: a machine that reads many files
/// has all of them counted twice.
const COUNTS_AGAIN_EVERY: Duration = Duration::from_secs(20);
const COUNTS_SOON: Duration = Duration::from_secs(1);
const IS_MUCH_MORE: u64 = 128 << 20;
/// The network every machine on a Mac believes it is on. No two meet, so
/// each has the same address in it.
const NETWORK: [u8; 2] = [10, 213];
/// Saving a large machine to a busy disk takes a while.
const PATIENCE: Duration = Duration::from_secs(120);
/// From a process starting to its socket answering.
const STARTS_WITHIN: Duration = Duration::from_secs(5);
const ENDS_WITHIN: Duration = Duration::from_secs(30);
/// Making the tools' disk copies a few hundred megabytes.
const MAKES_TOOLS_WITHIN: Duration = Duration::from_secs(120);
/// How often it is looked whether somebody turned sandboxes on by hand.
const LOOKS_EVERY: Duration = Duration::from_secs(15);

/// What sandboxes on a Mac are made of.
#[derive(Clone, Debug)]
pub struct Parts {
    /// The amux that is each machine's process, and which one it is.
    pub amux: PathBuf,
    pub version: Version,
    /// The amux inside.
    pub inside: Inside,
    /// What machines start from: the name of a published image, or a folder.
    pub image: String,
}

/// The Mac this is on.
struct Mac {
    parts: Parts,
    /// Where the amux for machines is kept.
    kept: PathBuf,
    is_over: Arc<Notify>,
    /// What macOS counts twice of each machine's process, by which that is.
    twice: Mutex<HashMap<u32, Twice>>,
}

/// What was found of a process at some time.
struct Twice {
    at: Instant,
    /// All that macOS said it has.
    bytes: u64,
    twice: u64,
}

impl Mac {
    /// How much of the `bytes` that macOS says `pid` has are there once and
    /// counted twice: what the machine uses and its devices touched too, some
    /// hundreds of MB once it is up. To find out takes a tenth of a second,
    /// and it changes slowly.
    fn counted_twice(&self, pid: u32, bytes: u64) -> u64 {
        let lock = || self.twice.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = lock().get(&pid) {
            let lasts = match bytes > found.bytes + IS_MUCH_MORE {
                true => COUNTS_SOON,
                false => COUNTS_AGAIN_EVERY,
            };
            if found.at.elapsed() < lasts {
                return found.twice;
            }
        }
        let twice = os::system::written_memory(pid).map_or(0, |once| bytes.saturating_sub(once));
        let mut all = lock();
        all.retain(|_, found| found.at.elapsed() < 2 * COUNTS_AGAIN_EVERY);
        let at = Instant::now();
        all.insert(pid, Twice { at, bytes, twice });
        twice
    }

    /// Starts the engine on `folder`, which holds `lock` for as long as it
    /// lives: whoever finds the lock free finds the process gone.
    fn engine(&self, folder: &Path, asleep: bool) -> Result<Command> {
        let log = File::create(folder.join("log"))?;
        let mut engine = Command::new(&self.parts.amux);
        engine.args(["internal", "machine"]).arg(folder);
        engine.args(asleep.then_some("--asleep"));
        engine.current_dir("/").stdout(Stdio::null()).stderr(log);
        // A daemon that is stopped with everything it started leaves it.
        os::process::own_session(&mut engine);
        Ok(engine)
    }

    /// A Mac can't make a Linux filesystem. A machine that starts from the
    /// image can, before anything else in it runs.
    fn make_tools(&self, image: &Path, from: &Path, disk: &Path, mib: u64) -> Result<()> {
        let folder = disk.with_extension("machine");
        clear(&folder)?;
        fs::create_dir(&folder)?;
        os::fs::clone_file(&image.join("disk"), &folder.join("disk"))?;
        fs::hard_link(image.join("kernel"), folder.join("kernel"))?;
        File::create(folder.join("tools"))?.set_len(mib << 20)?;
        let files = folder.join("files");
        let packed = Command::new("tar")
            // Else there are files of the Mac's own among them.
            .args([
                "--no-xattrs",
                "--no-mac-metadata",
                "--uid",
                "0",
                "--gid",
                "0",
            ])
            .arg("-cf")
            .arg(&files)
            .arg("-C")
            .args([from.as_os_str(), ".".as_ref()])
            .status()?;
        if !packed.success() {
            bail!("the tools could not be packed");
        }
        // The disk is named last, so one that has its name is whole.
        let script = format!(
            "export PATH=/usr/sbin:/usr/bin; set -e; mkfs.ext4 -q -F -m 1 /dev/vdb; \
             mount /dev/vdb /mnt; tar -xf /dev/vdc -C /mnt; umount /mnt; \
             e2label /dev/vdb {}; sync; mount -t proc proc /proc; \
             echo o > /proc/sysrq-trigger; sleep 9",
            tools::LABEL
        );
        let config = json!({
            "processors": 2,
            "memory_mib": 1024,
            "kernel": "kernel",
            "arguments": format!(
                "root=/dev/vda rw console=hvc0 quiet panic=1 init=/bin/sh -- -c \"{script}\""
            ),
            "drives": [
                { "file": "disk", "is_read_only": false },
                { "file": "tools", "is_read_only": false },
                { "file": "files", "is_read_only": true },
            ],
        });
        fs::write(folder.join("machine.json"), config.to_string())?;
        let mut engine = self.engine(&folder, false)?;
        let mut engine = engine
            .stdin(Stdio::null())
            .spawn()
            .context("the machine that makes the tools' disk")?;
        let started = Instant::now();
        let ended = loop {
            if let Some(ended) = engine.try_wait()? {
                break ended.to_string();
            }
            if started.elapsed() > MAKES_TOOLS_WITHIN {
                engine.kill()?;
                engine.wait()?;
                break format!("not within {} s", MAKES_TOOLS_WITHIN.as_secs());
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        if label(&folder.join("tools"))? != tools::LABEL {
            // What the system inside said, and the engine.
            let said = ["console", "log"]
                .map(|name| fs::read_to_string(folder.join(name)).unwrap_or_default());
            bail!(
                "the tools' disk was not made ({ended}): {}",
                said.join("\n").trim()
            );
        }
        fs::rename(folder.join("tools"), disk)?;
        Ok(clear(&folder)?)
    }
}

/// The answer to one line said to a machine's process.
fn ask(machine: &Machine, line: &str) -> Result<String> {
    let mut stream = UnixStream::connect(machine.socket("api")?)
        .context("the machine's process isn't answering")?;
    stream.set_read_timeout(Some(PATIENCE))?;
    writeln!(stream, "{line}")?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer)?;
    match answer.trim_end().split_once(": ") {
        _ if answer.is_empty() => bail!("the machine's process ended"),
        Some(("failed", why)) => bail!("{why}"),
        _ => Ok(answer.trim_end().to_owned()),
    }
}

/// What the process is told with a folder is a name inside the machine's.
fn inside<'a>(machine: &Machine, folder: &'a Path) -> Result<&'a str> {
    let inside = folder.strip_prefix(&machine.dir)?;
    inside.to_str().context("a path isn't text")
}

/// Whether the machine in `folder` has a process.
fn is_alive(folder: &Path) -> bool {
    File::open(folder.join("process"))
        .is_ok_and(|lock| matches!(lock.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

/// Ends that process, as pulling the plug would.
fn end(folder: &Path) -> Result<()> {
    let started = Instant::now();
    while is_alive(folder) {
        // It writes down which it is before it does anything else.
        let pid = fs::read_to_string(folder.join("pid")).ok();
        if let Some(pid) = pid.and_then(|pid| pid.trim().parse().ok())
            && let Ok(process) = ProcessRef::open(pid)
            && is_alive(folder)
        {
            let _ = process.kill();
        }
        if started.elapsed() > ENDS_WITHIN {
            bail!("the machine's process does not end");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// Ends what still runs of the sandboxes in `root`, for an amux that stops for
/// good and has nobody hold them after it. Their files stay, and they start
/// from those.
pub fn end_all(root: &Path) -> Result<()> {
    let mut all = Ok(());
    for entry in fs::read_dir(root.join("store/machines"))? {
        let folder = entry?.path();
        if is_alive(&folder) {
            tracing::warn!(machine = %folder.display(), "ended where it was, not asleep in time");
            all = all.and(end(&folder));
        }
    }
    all
}

impl Host for Mac {
    fn is_alive(&self, machine: &Machine) -> bool {
        is_alive(&machine.dir)
    }

    fn spawn(&self, machine: &Machine, first: First<'_>) -> Result<()> {
        if let First::Boot(made) = first {
            // There is no clock in the machine to read the time from.
            let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
            let arguments = format!(
                "root=/dev/vda rw console=hvc0 quiet loglevel=3 panic=1 arm64.nosme \
                 systemd.show_status=no systemd.hostname={} systemd.machine_id={} \
                 systemd.clock_usec={}",
                machine.name,
                machine.id(),
                now.as_micros(),
            );
            let config = json!({
                "processors": made.size.cpus,
                "memory_mib": made.size.memory_mib,
                "kernel": "kernel",
                "arguments": arguments,
                "drives": [
                    { "file": "disk", "is_read_only": false },
                    { "file": "tools", "is_read_only": true },
                ],
            });
            // One that wakes is told the same again.
            fs::write(machine.file("machine.json"), config.to_string())?;
        }
        clear(&machine.file("pid"))?;
        let lock = File::create(machine.file("process"))?;
        // Whoever looks holds it for a moment too.
        lock.lock()?;
        let mut engine = self.engine(&machine.dir, matches!(first, First::Empty))?;
        let mut engine = engine
            .stdin(lock)
            .spawn()
            .context("the machine's process")?;
        std::thread::spawn(move || engine.wait());
        Ok(())
    }

    fn end(&self, machine: &Machine) -> Result<()> {
        end(&machine.dir)
    }

    fn state(&self, machine: &Machine) -> Result<Process> {
        let started = Instant::now();
        let said = loop {
            match ask(machine, "state") {
                Ok(said) => break said,
                Err(error) if started.elapsed() > STARTS_WITHIN || !self.is_alive(machine) => {
                    return Err(error);
                }
                Err(_) => std::thread::sleep(Duration::from_millis(2)),
            }
        };
        match said.as_str() {
            "empty" => Ok(Process::Empty),
            "paused" => Ok(Process::Paused),
            "running" => Ok(Process::Running),
            other => bail!("the machine's process says it is {other:?}"),
        }
    }

    fn set_running(&self, machine: &Machine, running: bool) -> Result<()> {
        ask(machine, if running { "resume" } else { "pause" })?;
        Ok(())
    }

    fn save(&self, machine: &Machine, folder: &Path) -> Result<()> {
        ask(machine, &format!("save {}", inside(machine, folder)?))?;
        Ok(())
    }

    fn load(&self, machine: &Machine, folder: &Path) -> Result<()> {
        ask(machine, &format!("load {}", inside(machine, folder)?))?;
        Ok(())
    }

    fn held_mib(&self, machine: &Machine) -> Option<u64> {
        if !self.is_alive(machine) {
            return None;
        }
        let pid = fs::read_to_string(machine.file("pid")).ok()?;
        let pid = pid.trim().parse().ok()?;
        let bytes = os::system::process_memory(pid).ok()?.bytes;
        Some(bytes.saturating_sub(self.counted_twice(pid, bytes)) >> 20)
    }

    /// The engine knows what was given back, and empties it itself.
    fn before_save(&self, _: &Machine, _: &Path) -> Result<()> {
        Ok(())
    }

    /// The process is the machine's network: it opens every connection.
    fn network_is_open(&self, machine: &Machine) -> bool {
        self.is_alive(machine)
    }

    fn set_network(&self, _: &Machine, _: bool) -> Result<()> {
        Ok(())
    }

    fn forget(&self, machine: &Machine) {
        agent_dir::local_socket::forget_short_addresses(&machine.dir);
    }

    /// They run as this does.
    fn hand_over(&self, path: &Path) -> io::Result<()> {
        set_mode(path, if path.is_dir() { 0o700 } else { 0o600 })
    }

    fn free_memory(&self) -> Result<(u64, Pressure)> {
        // What macOS itself goes by when it asks programs for memory back.
        let level = os::system::memory_level()?;
        let free = os::system::total_memory_bytes()? / 100 * u64::from(level.free_percent);
        let pressure = match level {
            _ if level.is_critical => Pressure::Critical,
            _ if level.is_warning => Pressure::Warning,
            _ => Pressure::None,
        };
        Ok((free >> 20, pressure))
    }

    fn image<'a>(
        &'a self,
        images: &'a Path,
        name: &'a str,
        downloaded: &'a (dyn Fn(Option<u32>) + Send + Sync),
    ) -> BoxFuture<'a, Result<PathBuf>> {
        let from = PathBuf::from(name);
        if !from.is_absolute() {
            return Box::pin(image::ready_made(images, name, downloaded));
        }
        let images = images.to_owned();
        Box::pin(async move { tokio::task::spawn_blocking(move || take_in(&images, &from)).await? })
    }

    fn tools<'a>(&'a self, tools: &'a Path, image: &'a Path) -> BoxFuture<'a, Result<PathBuf>> {
        Box::pin(async move {
            let make = |from: &Path, disk: &Path, mib| self.make_tools(image, from, disk, mib);
            let amux = self
                .parts
                .inside
                .ready(&self.kept, &self.parts.version)
                .await?;
            tools::ready(tools, &amux, &tools::ARM, make).await
        })
    }

    fn take_up<'a>(
        &'a self,
        _: &'a Version,
        _: &'a Config,
        _: update::Parts,
    ) -> BoxFuture<'a, Done<()>> {
        let is_its_amux = Failed::Refused("This service is its amux.".into());
        Box::pin(std::future::ready(Err(is_its_amux)))
    }

    fn begin_turning_off(&self, root: &Path, _: &str) -> Result<()> {
        // First, so that nobody takes them for being on while they go, and so
        // that they go even if this ends here.
        clear(&root.join(vm_core::STATE))?;
        self.is_over.notify_one();
        Ok(())
    }
}

/// The name an ext4 filesystem was given.
fn label(disk: &Path) -> Result<String> {
    use std::os::unix::fs::FileExt as _;

    let mut name = [0; 16];
    File::open(disk)?.read_exact_at(&mut name, 1024 + 120)?;
    let name = name.split(|&byte| byte == 0).next().unwrap_or_default();
    Ok(String::from_utf8_lossy(name).into_owned())
}

/// Takes the image in the folder `from` in, its `disk` and `kernel`, unless it
/// is here. One that was made anew there is another.
fn take_in(images: &Path, from: &Path) -> Result<PathBuf> {
    const FILES: [&str; 2] = ["disk", "kernel"];
    let mut hash = Sha256::new();
    for name in FILES {
        let path = from.join(name);
        let meta = fs::metadata(&path).with_context(|| format!("{}", path.display()))?;
        let at = meta.modified()?.duration_since(UNIX_EPOCH)?;
        hash.update(format!("{} {} {at:?}\n", path.display(), meta.len()));
    }
    let image = images.join(&hex(&hash.finalize())[..32]);
    if image.exists() {
        return Ok(image);
    }
    let new = images.join(".new");
    clear(&new)?;
    fs::create_dir_all(&new)?;
    for name in FILES {
        // Copied where it can't be cloned, as from another disk.
        os::fs::stage_file(&from.join(name), None, &new.join(name), false)?;
    }
    sync_dir(&new)?;
    fs::rename(&new, &image)?;
    Ok(image)
}

/// What a memory file depends on, beside the engine that wrote it: macOS
/// keeps the interrupt controller in a form of its own.
fn fingerprint() -> Result<String> {
    let saved = vm_devices::VERSION;
    let of = |name| command("sysctl", &["-n", name]);
    Ok(format!(
        "saved {saved}\n{}{}",
        of("kern.osversion")?,
        of("machdep.cpu.brand_string")?
    ))
}

/// What the service of the sandboxes in `root` answers on.
pub fn socket(root: &Path) -> io::Result<PathBuf> {
    agent_dir::local_socket::address(&root.join("service.sock"))
}

/// Turns sandboxes on for this Mac, in `root`: the amux that runs here takes
/// it from there. `image` is what machines start from.
pub fn turn_on(root: &Path, amounts: Amounts, image: &str) -> Result<()> {
    if let Ok(config) = Config::read(root) {
        let has = config.amounts();
        bail!(
            "Sandboxes are on here already, with {} GB of memory and {} GB of disk.",
            has.memory_gb,
            has.disk_gb
        );
    }
    os::fs::create_private_dir(root)?;
    // Machines come and go by the gigabyte, and what is worth keeping of them
    // is pushed.
    if let Err(error) = os::fs::leave_out_of_backups(root) {
        tracing::warn!("sandboxes will be in this Mac's backups: {error}");
    }
    let disk_bytes = u64::from(amounts.disk_gb) << 30;
    let id = |flag| command("id", &[flag]);
    Config {
        memory_mib: u64::from(amounts.memory_gb) << 10,
        disk_bytes,
        network: NETWORK,
        image: image.to_owned(),
        owner: id("-u")?.trim().parse()?,
        account: id("-un")?.trim().to_owned(),
        by_administrator: false,
        channel: String::new(),
    }
    .write(root)
}

/// Holds this Mac's sandboxes in `root` whenever they are on, until it is
/// dropped. `changed` says that they may be on now.
pub async fn hold(root: PathBuf, parts: Parts, changed: Arc<Notify>) {
    loop {
        match held(&root, &parts).await {
            Ok(()) => {}
            Err(error) => tracing::warn!("sandboxes aren't held: {error:#}"),
        }
        let _ = tokio::time::timeout(LOOKS_EVERY, changed.notified()).await;
    }
}

/// Returns once they are off, with nothing left of them. A disk that can't be
/// read doesn't say that they are.
async fn held(root: &Path, parts: &Parts) -> Result<()> {
    if !root.join("config.json").try_exists()? {
        return Ok(());
    }
    let is_on = root.join(vm_core::STATE).try_exists()?;
    let mut config = Config::read(root)?;
    // A newer amux may come with a newer image.
    if parts.image != config.image && is_on {
        config.image.clone_from(&parts.image);
        config.write(root)?;
    }
    let mac = Arc::new(Mac {
        parts: parts.clone(),
        kept: root.join("store/amux"),
        is_over: Arc::new(Notify::new()),
        twice: Mutex::default(),
    });
    let is_over = mac.is_over.clone();
    let service = {
        let (root, mac) = (root.to_owned(), mac.clone());
        tokio::task::spawn_blocking(move || Service::open(&root, fingerprint()?, |_, _| Ok(mac)))
            .await??
    };
    // Else they were turned off, and that was cut off before they were gone.
    if is_on {
        let socket = listen_on(&socket(root)?, service.config().owner)?;
        tokio::select! {
            answered = answer_on(socket, service.clone(), parts.version.clone()) => {
                answered?;
                bail!("nobody answers for them any more");
            }
            () = is_over.notified() => {}
        }
    }
    let root = root.to_owned();
    tokio::task::spawn_blocking(move || {
        for name in service.names() {
            service
                .delete(&name)
                .map_err(|_| anyhow!("{name} could not be deleted"))?;
        }
        Ok(clear(&root)?)
    })
    .await?
}

#[cfg(test)]
#[path = "mac_tests.rs"]
mod tests;

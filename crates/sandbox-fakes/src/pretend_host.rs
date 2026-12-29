//! A computer for `vmd` to hold machines on, each a folder of programs on this
//! one ([`crate::programs`]).
//!
//! `vmd` clones and moves a machine's disk as one file. Here that is an
//! archive of the folder, written whenever a real disk would have everything on
//! it: as the machine is held still, saved or ended. One that sleeps keeps its
//! folder, where its programs stand still, and its memory file only names them:
//! without that file it starts from what is in the archive.
//!
//! What a machine has of the memory and the disk is what a story says of it.

use std::collections::BTreeMap;
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use futures_util::StreamExt as _;
use futures_util::future::BoxFuture;
use semver::Version;
use tokio::sync::{Notify, watch};
use vm_core::{Pressure, Process};
use vmd::guest::Own;
use vmd::{Config, Done, First, Host, Machine, Parts};
use wire::MachinesPreparing;
use wire::update_machine_service_request::Part;

use crate::programs::{Inside, Programs, lock};

#[derive(Clone)]
pub struct PretendHost(Arc<Shared>);

struct Shared {
    dir: PathBuf,
    programs: OnceLock<Programs>,
    machines: Mutex<BTreeMap<String, One>>,
    has: Mutex<Has>,
    preparing: watch::Sender<Option<MachinesPreparing>>,
    handed: Mutex<Option<(Vec<u8>, Vec<u8>)>>,
    is_over: Notify,
}

/// What the computer has to give, with no machine on it.
#[derive(Clone, Copy)]
pub struct Has {
    pub all_memory_mib: u64,
    pub memory_mib: u64,
    pub pressure: Pressure,
    pub free_disk: u64,
}

/// What an idle machine has.
const IDLE_MIB: u64 = 1024;

/// What a machine has.
#[derive(Clone, Copy)]
struct Uses {
    memory_mib: u64,
    /// How much more each second while it runs, up to its size.
    grows_mib: u64,
    since: Instant,
    most_mib: u64,
    disk: u64,
}

impl Default for Uses {
    fn default() -> Self {
        Uses {
            memory_mib: IDLE_MIB,
            grows_mib: 0,
            since: Instant::now(),
            most_mib: IDLE_MIB,
            disk: 0,
        }
    }
}

impl Uses {
    fn mib(&self, runs: bool) -> u64 {
        let ran = if runs {
            self.since.elapsed()
        } else {
            Duration::ZERO
        };
        let more = (self.grows_mib as f64 * ran.as_secs_f64()) as u64;
        (self.memory_mib + more).min(self.most_mib)
    }
}

#[derive(Default)]
struct One {
    /// None until something is done with it. A test may say what it has as
    /// soon as it was made, which is before that.
    folder: Option<PathBuf>,
    process: Option<Process>,
    network: bool,
    boot: u32,
    /// Its programs stand still for its disk to be read.
    is_frozen: bool,
    /// The memory file its programs wait for, once it was saved.
    saved: Option<String>,
    line: Option<Line>,
    uses: Uses,
}

impl One {
    fn mib(&self) -> u64 {
        self.uses.mib(self.process == Some(Process::Running))
    }

    fn becomes(&mut self, process: Process) {
        self.uses.memory_mib = self.mib();
        self.uses.since = Instant::now();
        self.process = Some(process);
    }
}

/// What answers for a machine that runs.
struct Line {
    at: PathBuf,
    is_cut: Arc<AtomicBool>,
}

impl Drop for Line {
    fn drop(&mut self) {
        self.is_cut.store(true, Ordering::Relaxed);
        // It looks at that once it has somebody to answer.
        let _ = UnixStream::connect(&self.at);
    }
}

impl PretendHost {
    /// `dir` has the machines whose programs nobody chose.
    pub fn new(dir: PathBuf, has: Has) -> Self {
        PretendHost(Arc::new(Shared {
            dir,
            programs: OnceLock::new(),
            machines: Mutex::default(),
            has: Mutex::new(has),
            preparing: watch::Sender::default(),
            handed: Mutex::default(),
            is_over: Notify::new(),
        }))
    }

    /// Has its machines, from the first on, be folders in `root` with `inside`.
    pub fn runs(&self, root: &Path, inside: Inside) -> io::Result<()> {
        let is_first = self.0.programs.set(Programs::new(root, inside)?).is_ok();
        assert!(is_first, "it has machines already");
        Ok(())
    }

    fn programs(&self) -> &Programs {
        self.0.programs.get_or_init(|| {
            let inside = Inside {
                amux: "/nowhere/amux".into(),
                programs: self.0.dir.join("bin"),
                environment: Vec::new(),
            };
            Programs::new(&self.0.dir, inside).expect("a folder for its machines")
        })
    }

    pub fn has(&self) -> MutexGuard<'_, Has> {
        lock(&self.0.has)
    }

    /// Has the machine called `name` have this much memory now, and
    /// `grows_mib` more each second it runs.
    pub fn has_memory(&self, name: &str, memory_mib: u64, grows_mib: u64) {
        let mut machines = self.machines();
        let uses = &mut machines.entry(name.to_owned()).or_default().uses;
        (uses.memory_mib, uses.grows_mib) = (memory_mib, grows_mib);
        uses.since = Instant::now();
    }

    /// Has it have this much on the disk for itself.
    pub fn has_disk(&self, name: &str, bytes: u64) {
        let mut machines = self.machines();
        machines.entry(name.to_owned()).or_default().uses.disk = bytes;
    }

    /// How far getting its image is; none once it is ready.
    pub fn prepares(&self, preparing: Option<MachinesPreparing>) {
        self.0.preparing.send_replace(preparing);
    }

    /// The manifest and the program it was last handed.
    pub fn handed(&self) -> Option<(Vec<u8>, Vec<u8>)> {
        lock(&self.0.handed).take()
    }

    /// Returns once somebody had it turned off.
    pub async fn over(&self) {
        self.0.is_over.notified().await;
    }

    /// The folder of the machine called `name`, once it was started.
    pub fn folder(&self, name: &str) -> Option<PathBuf> {
        let machines = self.machines();
        machines.get(name)?.folder.clone()
    }

    /// Kills every program on a machine, which runs on without them.
    pub fn kill_programs(&self, name: &str) {
        if let Some(folder) = self.folder(name) {
            self.programs().signal(&folder, "KILL");
        }
    }

    /// Ends every machine, for good.
    pub fn end(&self) {
        let machines = std::mem::take(&mut *self.machines());
        if let Some(programs) = self.0.programs.get() {
            programs.end(machines.into_values().filter_map(|one| one.folder));
        }
    }

    fn machines(&self) -> MutexGuard<'_, BTreeMap<String, One>> {
        lock(&self.0.machines)
    }

    /// Changes what is known of `machine`, and answers its folder.
    fn with(&self, machine: &Machine, change: impl FnOnce(&mut One)) -> PathBuf {
        let mut machines = self.machines();
        let one = machines.entry(machine.name.clone()).or_default();
        change(one);
        let folder = || self.programs().root().join(format!("m{}", machine.number));
        one.folder.get_or_insert_with(folder).clone()
    }

    fn process(&self, machine: &Machine) -> Option<Process> {
        self.machines().get(&machine.name)?.process
    }

    /// Has everything in `folder` be on `disk`.
    fn write_out(&self, folder: &Path, disk: &Path) -> Result<()> {
        let new = disk.with_extension("writing");
        tar(&["-cf", text(&new)?, "-C", text(folder)?, "."])?;
        Ok(std::fs::rename(new, disk)?)
    }

    /// Holds the programs of `machine` still with all they wrote on its disk.
    fn hold(&self, name: &str, disk: &Path) -> Result<()> {
        let (folder, is_held) = {
            let mut machines = self.machines();
            let one = machines.get_mut(name).context("it is gone")?;
            (
                one.folder.clone().context("it never started")?,
                std::mem::replace(&mut one.is_frozen, true),
            )
        };
        if !is_held {
            self.programs().signal(&folder, "STOP");
            self.write_out(&folder, disk)?;
        }
        Ok(())
    }

    fn let_go(&self, name: &str) {
        let folder = {
            let mut machines = self.machines();
            let Some(one) = machines.get_mut(name) else {
                return;
            };
            if !std::mem::take(&mut one.is_frozen) {
                return;
            }
            one.folder.clone()
        };
        if let Some(folder) = folder {
            self.programs().signal(&folder, "CONT");
        }
    }

    /// Answers on the machine's socket as what runs commands in one does.
    fn listen(&self, machine: &Machine) -> Result<()> {
        let at = machine.socket("vsock")?;
        let listener = UnixListener::bind(&at)?;
        let is_cut = Arc::new(AtomicBool::new(false));
        let line = Line {
            at,
            is_cut: is_cut.clone(),
        };
        self.with(machine, |one| one.line = Some(line));
        let (host, name, disk) = (self.clone(), machine.name.clone(), machine.file("disk"));
        std::thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept()
                && !is_cut.load(Ordering::Relaxed)
            {
                let (host, name, disk) = (host.clone(), name.clone(), disk.clone());
                let is_cut = is_cut.clone();
                std::thread::spawn(move || host.answer(&name, &disk, stream, &is_cut));
            }
        });
        Ok(())
    }

    fn answer(
        &self,
        name: &str,
        disk: &Path,
        stream: UnixStream,
        is_cut: &AtomicBool,
    ) -> Result<()> {
        let mut asked = BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        asked.read_line(&mut line)?;
        writeln!(&stream, "OK 1")?;
        line.clear();
        asked.read_line(&mut line)?;
        let (script, input) = line.trim().split_once(' ').context("two lengths")?;
        let mut read = |length: &str| -> Result<Vec<u8>> {
            let mut bytes = vec![0; length.parse()?];
            asked.read_exact(&mut bytes)?;
            Ok(bytes)
        };
        let script = String::from_utf8(read(script)?)?;
        let input = read(input)?;
        let ran = match Own::of(&script) {
            Some(Own::Wake) => {
                self.let_go(name);
                Ok(Default::default())
            }
            Some(Own::Freeze) => self.hold(name, disk).map(|()| Default::default()),
            Some(Own::Trim) => Ok(Default::default()),
            None => {
                let (folder, boot) = {
                    let machines = self.machines();
                    let one = machines.get(name).context("it is gone")?;
                    let folder = one.folder.clone().context("it never started")?;
                    (folder, format!("{name}-{}", one.boot))
                };
                let is_cut = || is_cut.load(Ordering::Relaxed);
                let ran = self.programs().run(&folder, &boot, &script, &input, is_cut);
                ran.map_err(Into::into)
            }
        }?;
        let sandbox_core::provider::RunOutput {
            exit_code,
            stdout,
            stderr,
        } = ran;
        writeln!(&stream, "{exit_code} {} {}", stdout.len(), stderr.len())?;
        (&stream).write_all(&stdout)?;
        Ok((&stream).write_all(&stderr)?)
    }
}

fn text(path: &Path) -> Result<&str> {
    path.to_str().context("a path isn't text")
}

fn tar(args: &[&str]) -> Result<()> {
    let ran = Command::new("tar")
        .args(args)
        // Else a Mac adds files of its own.
        .env("COPYFILE_DISABLE", "1")
        .output()?;
    // GNU's says so where a file changed as it was read, or was a socket.
    if !ran.status.success() && ran.status.code() != Some(1) {
        bail!("tar: {}", String::from_utf8_lossy(&ran.stderr));
    }
    Ok(())
}

impl Host for PretendHost {
    /// Most Linux filesystems can't.
    fn clone_file(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::copy(from, to).map(drop)
    }

    fn free_disk(&self, _: &Path) -> io::Result<u64> {
        let machines = self.machines();
        let asleep = |one: &One| one.saved.as_ref().map_or(0, |_| one.mib() << 20);
        let taken: u64 = machines
            .values()
            .map(|one| one.uses.disk + asleep(one))
            .sum();
        Ok(self.has().free_disk.saturating_sub(taken))
    }

    fn own_size(&self, file: &Path) -> io::Result<u64> {
        let named = |up: usize| file.ancestors().nth(up)?.file_name()?.to_str();
        let machines = self.machines();
        let of = |name: Option<&str>| machines.get(name?);
        Ok(match named(0) {
            Some("disk") => of(named(1)).map_or(0, |one| one.uses.disk),
            Some("memory") => of(named(2)).map_or(0, |one| one.mib() << 20),
            _ => 0,
        })
    }

    fn address(&self, machine: &Machine) -> String {
        format!("10.213.0.{}", machine.number)
    }

    fn is_alive(&self, machine: &Machine) -> bool {
        self.process(machine).is_some()
    }

    fn spawn(&self, machine: &Machine, first: First<'_>) -> Result<()> {
        let First::Boot(made) = first else {
            self.with(machine, |one| one.process = Some(Process::Empty));
            return Ok(());
        };
        let folder = self.with(machine, |one| {
            (one.saved, one.is_frozen) = (None, false);
            // What was said of it before its first start is of that one.
            let had = match one.boot {
                0 => one.uses,
                _ => Uses::default(),
            };
            one.boot += 1;
            one.uses = Uses {
                most_mib: made.size.memory_mib.into(),
                disk: one.uses.disk,
                since: Instant::now(),
                ..had
            };
        });
        if folder.exists() {
            self.programs().erase(&folder)?;
        }
        // What all of them are in is gone once a test ended them, and none
        // that was only on its way comes after that.
        std::fs::create_dir(&folder)?;
        tar(&["-xf", text(&machine.file("disk"))?, "-C", text(&folder)?])?;
        // Where what it says to its computer comes out.
        let computer = folder.join("computer");
        let _ = std::fs::remove_file(&computer);
        std::os::unix::fs::symlink(&machine.dir, computer)?;
        self.with(machine, |one| one.process = Some(Process::Running));
        self.listen(machine)
    }

    fn end(&self, machine: &Machine) -> Result<()> {
        let mut had = None;
        let mut is_asleep = false;
        let folder = self.with(machine, |one| {
            had = one.process.take();
            is_asleep = one.saved.is_some();
            one.line = None;
        });
        if had.is_none_or(|had| had == Process::Empty) || is_asleep {
            return Ok(());
        }
        self.programs().signal(&folder, "KILL");
        self.write_out(&folder, &machine.file("disk"))
    }

    fn state(&self, machine: &Machine) -> Result<Process> {
        self.process(machine).context("it has no process")
    }

    fn set_running(&self, machine: &Machine, running: bool) -> Result<()> {
        if running {
            self.let_go(&machine.name);
        } else {
            self.hold(&machine.name, &machine.file("disk"))?;
        }
        self.with(machine, |one| {
            one.becomes(match running {
                true => Process::Running,
                false => Process::Paused,
            });
            if running {
                one.saved = None;
            }
        });
        Ok(())
    }

    fn save(&self, machine: &Machine, folder: &Path) -> Result<()> {
        let mut boot = 0;
        self.with(machine, |one| boot = one.boot);
        let saved = format!("{} {boot}", machine.name);
        std::fs::write(folder.join("state"), "")?;
        std::fs::write(folder.join("memory"), &saved)?;
        self.with(machine, |one| one.saved = Some(saved));
        Ok(())
    }

    fn load(&self, machine: &Machine, folder: &Path) -> Result<()> {
        let memory = std::fs::read_to_string(folder.join("memory"))?;
        let mut is_it = false;
        self.with(machine, |one| {
            is_it = one.saved.take().is_some_and(|saved| saved == memory);
        });
        if !is_it {
            bail!("nothing waits for that memory");
        }
        self.listen(machine)?;
        self.set_running(machine, true)
    }

    fn held_mib(&self, machine: &Machine) -> Option<u64> {
        let machines = self.machines();
        let one = machines.get(&machine.name)?;
        one.process.map(|_| one.mib())
    }

    fn all_memory(&self) -> io::Result<u64> {
        Ok(self.has().all_memory_mib << 20)
    }

    fn before_save(&self, _: &Machine, _: &Path) -> Result<()> {
        Ok(())
    }

    fn network_is_open(&self, machine: &Machine) -> bool {
        self.machines()
            .get(&machine.name)
            .is_some_and(|one| one.network)
    }

    fn set_network(&self, machine: &Machine, open: bool) -> Result<()> {
        self.with(machine, |one| one.network = open);
        Ok(())
    }

    fn forget(&self, machine: &Machine) {
        let one = self.machines().remove(&machine.name);
        if let Some(folder) = one.and_then(|one| one.folder)
            && folder.exists()
        {
            let _ = self.programs().erase(&folder);
        }
    }

    fn hand_over(&self, _: &Path) -> io::Result<()> {
        Ok(())
    }

    fn free_memory(&self) -> Result<(u64, Pressure)> {
        let held: u64 = {
            let machines = self.machines();
            let alive = machines.values().filter(|one| one.process.is_some());
            alive.map(One::mib).sum()
        };
        let has = self.has();
        Ok((has.memory_mib.saturating_sub(held), has.pressure))
    }

    fn image<'a>(
        &'a self,
        images: &'a Path,
        name: &'a str,
        downloaded: &'a (dyn Fn(Option<u32>) + Send + Sync),
    ) -> BoxFuture<'a, Result<PathBuf>> {
        Box::pin(async move {
            let mut preparing = self.0.preparing.subscribe();
            loop {
                match preparing.borrow_and_update().clone() {
                    None => break,
                    Some(so_far) if !so_far.problem.is_empty() => bail!(so_far.problem),
                    Some(so_far) => downloaded(so_far.downloaded_percent),
                }
                preparing.changed().await?;
            }
            let image = images.join(name);
            let empty = image.join("empty");
            self.programs().make(&empty)?;
            self.write_out(&empty, &image.join("disk"))?;
            std::fs::write(image.join("kernel"), "")?;
            Ok(image)
        })
    }

    fn tools<'a>(&'a self, tools: &'a Path, _: &'a Path) -> BoxFuture<'a, Result<PathBuf>> {
        let disk = tools.join("pretend.disk");
        let made = std::fs::write(&disk, "").map(|()| disk);
        Box::pin(std::future::ready(made.map_err(Into::into)))
    }

    fn take_up<'a>(
        &'a self,
        _: &'a Version,
        _: &'a Config,
        mut parts: Parts,
    ) -> BoxFuture<'a, Done<()>> {
        Box::pin(async move {
            let mut handed = (Vec::new(), Vec::new());
            while let Some(part) = parts.next().await {
                match part?.part {
                    Some(Part::Manifest(manifest)) => handed.0 = manifest,
                    Some(Part::Program(bytes)) => handed.1.extend(bytes),
                    None => {}
                }
            }
            *lock(&self.0.handed) = Some(handed);
            Ok(())
        })
    }

    fn begin_turning_off(&self, root: &Path, _: &str) -> Result<()> {
        std::fs::remove_file(root.join(vm_core::STATE))?;
        self.0.is_over.notify_one();
        Ok(())
    }
}

//! One machine: what it is made of, and what it is told to do through the
//! socket `api` in its folder.
//!
//! A program connects, says one line and hears one:
//!
//! ```text
//! state                 empty, paused or running
//! pause                 stops the processors
//! resume                lets them go on
//! save <folder>         writes a paused machine into it: memory and state
//! load <folder>         does that backwards, and runs it
//! ```

use std::fs::{self, File};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::FileExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use vm_devices::plan::{self, Described, FIRST_FILES, KERNEL, MEMORY, TREE};
use vm_devices::{Memory as _, Power, Reader, Writer, Wrong};

use crate::board::{Board, Given};
use crate::crew::{Crew, Start};
use crate::events::{Event, Events};
use crate::hv::{self, Registers};
use crate::lines::{self, Lines};
use crate::ram::Ram;

/// How long a program that connected may take to say its line.
const PATIENCE: Duration = Duration::from_secs(5);
const API: usize = lines::TAKEN;

/// What a machine is made of. Files are named from its folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub processors: usize,
    pub memory_mib: u64,
    pub kernel: PathBuf,
    pub arguments: String,
    /// What the kernel unpacks as its first files, for one that makes a disk.
    #[serde(default)]
    pub first_files: Option<PathBuf>,
    pub drives: Vec<Drive>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drive {
    pub file: PathBuf,
    pub is_read_only: bool,
}

/// What a process does with its machine first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum First {
    Boot,
    /// Nothing, until it is told what to load.
    Wait,
}

struct Machine {
    board: &'static Board,
    crew: Arc<Crew>,
}

struct Engine {
    folder: PathBuf,
    config: Config,
    events: &'static Events,
    machine: Option<Machine>,
}

/// Runs the machine in `folder` for as long as it is on. This process is the
/// machine's alone, and works in its folder: the sockets there may have
/// longer paths than sockets can.
pub fn serve(folder: &Path, first: First) -> Result<()> {
    // A Mac that shuts down asks every program to end, some seconds before it
    // ends them. In those the machine is put to sleep by whoever holds it.
    // SAFETY: this changes what happens on a signal, and runs nothing then.
    unsafe { libc::signal(libc::SIGTERM, libc::SIG_IGN) };
    let folder = folder.canonicalize()?;
    std::env::set_current_dir(&folder)?;
    // For whoever has to end it, before it can do anything.
    fs::write("pid", std::process::id().to_string())?;
    let config: Config = serde_json::from_slice(&fs::read("machine.json")?)?;
    let events: &'static Events = Box::leak(Box::new(Events::new()?));
    let mut lines = Lines::new(Path::new("vsock"), events)?;
    let mut engine = Engine {
        folder,
        config,
        events,
        machine: None,
    };
    if first == First::Boot {
        engine.boot()?;
    }
    let api = lines::listen(Path::new("api"))?;
    api.set_nonblocking(true)?;
    events.watch(api.as_raw_fd(), API)?;

    let mut moved = Vec::with_capacity(lines::TAKEN);
    loop {
        moved.clear();
        events.wait(|event| {
            if let Event::Moved(number) = event {
                moved.push(number);
            }
        })?;
        for &number in &moved {
            if number == API {
                while let Ok((stream, _)) = api.accept() {
                    engine.hear(&stream);
                }
            } else if let Some(machine) = &engine.machine {
                lines.moved(number, machine.board, events);
            }
        }
        if let Some(machine) = &engine.machine
            && !machine.crew.is_paused()
        {
            lines.open();
            lines.serve(machine.board, events);
        }
    }
}

impl Engine {
    fn hear(&mut self, stream: &UnixStream) {
        let heard = (|| {
            stream.set_nonblocking(false)?;
            stream.set_read_timeout(Some(PATIENCE))?;
            let mut line = String::new();
            BufReader::new(stream).read_line(&mut line)?;
            self.told(line.trim_end())
        })();
        let answer = match heard {
            Ok(answer) => answer,
            Err(error) => format!("failed: {error:#}"),
        };
        // Whoever asked may have gone.
        let _ = writeln!(&mut &*stream, "{answer}");
    }

    fn told(&mut self, line: &str) -> Result<String> {
        let (what, with) = line.split_once(' ').unwrap_or((line, ""));
        let with = self.folder.join(with);
        let there = || self.machine.as_ref().context("there is no machine yet");
        match what {
            "state" => {
                return Ok(match &self.machine {
                    None => "empty",
                    Some(machine) if machine.crew.is_paused() => "paused",
                    Some(_) => "running",
                }
                .to_owned());
            }
            "pause" => there()?.pause(),
            "resume" => {
                let machine = there()?;
                if machine.crew.is_paused() {
                    machine.crew.resume();
                    self.events.wake();
                }
            }
            "save" => {
                let saved = there()?.save(&with)?;
                return Ok(format!("ok {saved}"));
            }
            "check" => {
                let file = File::open(with.join("memory"))?;
                let differs = there()?.board.ram.differs(&file)?;
                return Ok(format!("ok {}", differs.len()));
            }
            "load" => self.load(&with)?,
            _ => bail!("{what:?} is nothing to ask"),
        }
        Ok("ok".to_owned())
    }

    fn board(&self, ram: Ram) -> Result<&'static Board> {
        let mut drives = Vec::with_capacity(self.config.drives.len());
        for drive in &self.config.drives {
            let path = self.folder.join(&drive.file);
            let file = File::options()
                .read(true)
                .write(!drive.is_read_only)
                .open(&path)
                .with_context(|| format!("{}", path.display()))?;
            drives.push(Given {
                file,
                is_read_only: drive.is_read_only,
            });
        }
        let events = self.events;
        let wake = Box::new(move || events.wake());
        let board = Board::new(ram, drives, &self.folder.join("console"), wake)?;
        // It is there for as long as the process is, as its machine is.
        let board: &'static Board = Box::leak(Box::new(board));
        board.start();
        Ok(board)
    }

    fn memory(&self) -> u64 {
        self.config.memory_mib << 20
    }

    /// Makes the machine, with memory and an interrupt controller and nothing
    /// in either.
    fn make(ram: &Ram) -> Result<u64> {
        hv::make_machine()?;
        // SAFETY: a machine's memory stays for as long as the process does.
        unsafe { hv::map(ram.start(), MEMORY, ram.size())? };
        hv::make_controller()
    }

    fn boot(&mut self) -> Result<()> {
        let ram = Ram::new(self.memory(), None)?;
        let redistributor = Self::make(&ram)?;
        put_kernel(&ram, &self.folder.join(&self.config.kernel)).context("the kernel")?;
        let mut first_files = 0;
        if let Some(path) = &self.config.first_files {
            let files = File::open(self.folder.join(path)).context("the first files")?;
            first_files = put_file(&ram, FIRST_FILES, files)?;
        }
        let board = self.board(ram)?;
        let mut random = [0; 64];
        // SAFETY: there is room for as many bytes as it is told.
        let got = unsafe { libc::getentropy(random.as_mut_ptr().cast(), random.len()) };
        assert_eq!(got, 0, "the Mac has random numbers");
        let tree = plan::describe(&Described {
            memory: self.memory(),
            processors: self.config.processors,
            devices: board.devices(),
            redistributor,
            arguments: &self.config.arguments,
            first_files,
            random: &random,
        });
        put(&board.ram, TREE, &tree)?;
        let start = Start::Kernel {
            at: KERNEL,
            with: TREE,
        };
        let crew = Crew::new(self.config.processors, start, board)?;
        crew.resume();
        self.machine = Some(Machine { board, crew });
        Ok(())
    }

    fn load(&mut self, from: &Path) -> Result<()> {
        if self.machine.is_some() {
            bail!("there is a machine here already");
        }
        let state = fs::read(from.join("state")).context("the saved state")?;
        let memory = File::open(from.join("memory")).context("the saved memory")?;
        let ram = Ram::new(self.memory(), Some(&memory))?;
        let wrong = |_: Wrong| anyhow!("the saved machine can't be read");
        let mut state = Reader::new(&state).map_err(wrong)?;
        Self::make(&ram)?;
        let board = self.board(ram)?;
        let start = read_start(&mut state, self.config.processors).map_err(wrong)?;
        board.load(&mut state).map_err(wrong)?;
        state.finish().map_err(wrong)?;
        let crew = Crew::new(self.config.processors, start, board)?;
        board.wake();
        crew.resume();
        self.machine = Some(Machine { board, crew });
        Ok(())
    }
}

impl Machine {
    fn pause(&self) {
        self.crew.pause();
        self.board.rest();
    }

    /// Writes the machine into `folder`. A memory file that is there already
    /// is a copy of the one this machine was loaded from.
    fn save(&self, folder: &Path) -> Result<u64> {
        if !self.crew.is_paused() {
            bail!("it still runs");
        }
        let memory = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(folder.join("memory"))?;
        let saved = self.board.ram.save(&memory)?;
        let mut state = Writer::default();
        let (power, processors, clock) = self.crew.saved()?;
        write_start(&mut state, &power, &processors, clock)?;
        self.board.save(&mut state);
        let mut file = File::create(folder.join("state"))?;
        file.write_all(&state.finish())?;
        file.sync_all()?;
        memory.sync_all()?;
        Ok(saved)
    }
}

fn write_start(to: &mut Writer, power: &Power, processors: &[Registers], clock: u64) -> Result<()> {
    power.save(to);
    to.u64(clock);
    to.bytes(&hv::save_controller()?);
    for one in processors {
        for &value in &one.general {
            to.u64(value);
        }
        for &value in &one.vectors {
            to.u128(value);
        }
        for &value in one.system.iter().chain(&one.controller) {
            to.u64(value);
        }
    }
    Ok(())
}

fn read_start(from: &mut Reader<'_>, count: usize) -> Result<Start, Wrong> {
    let mut power = Power::new(count);
    power.load(from)?;
    let clock = from.u64()?;
    let controller = from.bytes()?.to_vec();
    let mut processors = Vec::with_capacity(count);
    for _ in 0..count {
        let mut one = Registers::default();
        for value in &mut one.general {
            *value = from.u64()?;
        }
        for value in &mut one.vectors {
            *value = from.u128()?;
        }
        for value in one.system.iter_mut().chain(&mut one.controller) {
            *value = from.u64()?;
        }
        processors.push(one);
    }
    Ok(Start::Saved {
        power,
        processors,
        clock,
        controller,
    })
}

fn put(ram: &Ram, at: u64, bytes: &[u8]) -> Result<()> {
    if !ram.holds(at, bytes.len() as u64) {
        bail!("the machine has too little memory to start");
    }
    ram.write(at, bytes);
    Ok(())
}

/// Puts all of `file` there, and answers how long it is. A piece at a time:
/// this process would keep the room that all of it took for as long as the
/// machine runs.
fn put_file(ram: &Ram, at: u64, mut file: File) -> Result<u64> {
    let mut piece = vec![0; 256 << 10];
    let mut done = 0;
    loop {
        let read = file.read(&mut piece)?;
        if read == 0 {
            return Ok(done);
        }
        put(ram, at + done, &piece[..read])?;
        done += read as u64;
    }
}

/// Puts an arm64 Linux kernel, as it is once unpacked, where it starts.
fn put_kernel(ram: &Ram, kernel: &Path) -> Result<()> {
    let file = File::open(kernel)?;
    let mut kernel = [0; 64];
    file.read_exact_at(&mut kernel, 0)?;
    if kernel.get(56..60) != Some(b"ARM\x64") {
        bail!("that is no arm64 Linux kernel");
    }
    let number = |at: usize| u64::from_le_bytes(kernel[at..at + 8].try_into().unwrap());
    let (offset, size) = (number(8), number(16));
    // Kernels since 2020 go to the start of a place aligned to 2 MB.
    if offset != 0 || KERNEL + size > FIRST_FILES {
        bail!("that kernel wants to be somewhere else in memory");
    }
    put_file(ram, KERNEL, file)?;
    Ok(())
}

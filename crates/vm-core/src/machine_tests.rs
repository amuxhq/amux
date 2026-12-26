//! Every order of steps, kills, power cuts and failures of one machine.

use std::collections::{HashSet, VecDeque};

use super::*;

/// How many times a run may go wrong or change its mind.
const EVENTS: u8 = 4;

/// The machine as it really is. The disk is a count of the writes made to
/// it, and a memory file knows the disk it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct World {
    want: Want,
    disk: u8,
    before: Option<u8>,
    memory: Option<File>,
    process: Process,
    /// The programs inside have run since the last start from disk.
    programs: bool,
    network: bool,
    answers: Answer,
    /// Writes someone outside may know of.
    promised: u8,
    fits: bool,
    failed: Option<Step>,
    /// The power went, or something other than the service failed.
    excused: bool,
    events: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct File {
    disk: u8,
    used: bool,
    loaded: bool,
}

impl World {
    fn new() -> Self {
        World {
            want: Want::Awake,
            disk: 0,
            before: None,
            memory: None,
            process: Process::None,
            programs: false,
            network: false,
            answers: Answer::NotYet,
            promised: 0,
            fits: true,
            failed: None,
            excused: false,
            events: 0,
        }
    }

    fn seen(&self) -> Seen {
        Seen {
            process: self.process,
            memory: match self.memory {
                None => Memory::None,
                Some(file) if file.used => Memory::Used,
                Some(_) => Memory::Ready,
            },
            fits: self.fits,
            before: self.before.is_some(),
            network: self.network,
            answer: self.answers,
            failed: self.failed,
        }
    }

    fn write(&mut self) {
        self.disk += 1;
        if self.network {
            self.promised = self.disk;
        }
    }

    fn do_step(&mut self, step: Step) {
        self.failed = None;
        match step {
            Step::KeepDisk => self.before = Some(self.disk),
            Step::PutDiskBack => self.disk = self.before.take().expect("a disk to put back"),
            Step::DropKept => self.before = None,
            Step::DropMemory => {
                assert!(
                    self.process == Process::None,
                    "a process still reads its memory file"
                );
                if self.programs && !self.memory.expect("a file").used {
                    assert!(!self.fits, "threw away good memory");
                }
                self.memory = None;
                self.programs = false;
            }
            Step::Boot => {
                assert!(self.memory.is_none(), "booted beside a memory file");
                self.process = Process::Running;
                self.programs = true;
                self.answers = Answer::NotYet;
            }
            Step::Spawn => self.process = Process::Empty,
            Step::MarkUsed => self.memory.as_mut().expect("a file").used = true,
            Step::Load => {
                let file = self.memory.as_mut().expect("a file");
                assert!(file.used, "loaded an unmarked file");
                assert!(!file.loaded, "loaded a file twice");
                assert_eq!(file.disk, self.disk, "memory and disk differ");
                assert_eq!(self.before, Some(self.disk), "loaded without a clone");
                assert!(!self.network, "loaded with the network open");
                file.loaded = true;
                self.process = Process::Running;
                self.answers = Answer::NotYet;
            }
            Step::OpenNetwork => {
                assert!(self.before.is_none(), "reachable while it can be undone");
                self.network = true;
                self.promised = self.disk;
            }
            Step::ShutNetwork => self.network = false,
            Step::Wait => self.answers = Answer::Yes,
            Step::Pause => self.process = Process::Paused,
            Step::Resume => {
                assert!(
                    self.memory.is_none_or(|file| file.used),
                    "ran on beside a file that looks fresh"
                );
                self.process = Process::Running;
            }
            Step::Save => {
                self.memory = Some(File {
                    disk: self.disk,
                    used: false,
                    loaded: false,
                });
            }
            Step::End => self.end(),
        }
    }

    fn end(&mut self) {
        self.process = Process::None;
        if self.memory.is_none_or(|file| file.used) {
            self.programs = false;
        }
    }

    /// Everything that can happen besides the next step.
    fn events(&self) -> Vec<World> {
        if self.events == EVENTS {
            return Vec::new();
        }
        let mut now = *self;
        now.events += 1;
        let mut out = Vec::new();
        let mut add = |change: &dyn Fn(&mut World)| {
            let mut world = now;
            change(&mut world);
            out.push(world);
        };
        add(&|w| {
            w.want = match w.want {
                Want::Awake => Want::Asleep,
                Want::Asleep => Want::Awake,
            }
        });
        // The service is killed: only what it remembered of a failure goes.
        if self.failed.is_some() {
            add(&|w| w.failed = None);
        }
        // The power goes, or the machine's process dies.
        add(&|w| {
            w.excused = true;
            w.end();
            w.network = false;
            w.failed = None;
        });
        // A new kernel, which takes a restart.
        add(&|w| {
            w.excused = true;
            w.end();
            w.network = false;
            w.fits = false;
        });
        if self.process == Process::Running {
            add(&World::write);
            if self.answers == Answer::NotYet {
                add(&|w| {
                    w.excused = true;
                    w.answers = Answer::TooLate;
                });
            }
        }
        // The step fails, and its process may end with it.
        if let Some(step @ (Step::Load | Step::Save | Step::Pause)) = next(self.want, &self.seen())
        {
            add(&|w| {
                w.excused = true;
                w.failed = Some(step);
            });
        }
        out
    }

    fn check(&self) {
        assert!(
            self.disk >= self.promised,
            "lost a file someone knew of: {self:?}"
        );
        if !self.excused {
            assert!(
                self.programs || (self.memory.is_none() && self.process == Process::None),
                "lost programs though only the service was killed: {self:?}"
            );
        }
    }

    fn check_settled(&self) {
        assert_eq!(self.before, None, "{self:?}");
        match self.want {
            Want::Awake => assert_eq!(self.process, Process::Running, "{self:?}"),
            Want::Asleep => assert_eq!(self.process, Process::None, "{self:?}"),
        }
    }
}

/// A run that breaks a rule stops at the assertion, so reaching the end is
/// the proof. Every state also gets where it is wanted once nothing more
/// goes wrong.
#[test]
fn no_order_of_events_loses_a_disk_or_loads_memory_twice() {
    let mut queue = VecDeque::from([World::new()]);
    let mut seen: HashSet<World> = queue.iter().copied().collect();
    let mut settled = 0;
    while let Some(world) = queue.pop_front() {
        assert!(seen.len() < 1_000_000, "the walk has no end");
        let mut then = world.events();
        if let Some(step) = next(world.want, &world.seen()) {
            let mut after = world;
            after.do_step(step);
            after.check();
            then.push(after);
        } else {
            world.check_settled();
            settled += 1;
        }
        arrives(world);
        queue.extend(then.into_iter().filter(|world| seen.insert(*world)));
    }
    assert!(settled > 100, "the walk settled {settled} times");
}

fn arrives(mut world: World) {
    let start = world;
    for _ in 0..20 {
        match next(world.want, &world.seen()) {
            Some(step) => world.do_step(step),
            None => return,
        }
    }
    panic!("never arrives from {start:#?}");
}

fn asleep(memory: Memory) -> Seen {
    Seen {
        process: Process::None,
        memory,
        fits: true,
        before: false,
        network: false,
        answer: Answer::NotYet,
        failed: None,
    }
}

/// A new kernel costs the programs, never the disk.
#[test]
fn memory_from_another_kernel_is_dropped_and_the_disk_boots() {
    let mut seen = asleep(Memory::Ready);
    seen.fits = false;
    assert_eq!(next(Want::Awake, &seen), Some(Step::DropMemory));
    seen.memory = Memory::None;
    assert_eq!(next(Want::Awake, &seen), Some(Step::Boot));
}

/// Someone types while the memory is still being written.
#[test]
fn a_sleep_that_is_no_longer_wanted_stops_where_it_is() {
    let mut seen = asleep(Memory::Used);
    seen.process = Process::Paused;
    seen.network = true;
    assert_eq!(next(Want::Awake, &seen), Some(Step::Resume));
}

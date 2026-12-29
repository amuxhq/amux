//! The machine's processors, each on a thread of its own, and stopping all of
//! them between two instructions.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::{Result, anyhow};
use vm_devices::{Called, Power};

use crate::board::Board;
use crate::hv::{self, Processor, Registers, Stopped};

/// How long a processor is given to stop before it is told again: one that
/// wasn't running yet may have missed it.
const TOLD_AGAIN: Duration = Duration::from_millis(5);

pub struct Crew {
    state: Mutex<State>,
    moved: Condvar,
}

struct State {
    power: Power,
    /// Each processor, once it is there.
    ids: Vec<u64>,
    /// None runs, or is to.
    is_paused: bool,
    /// What each held as it stopped.
    held: Vec<Option<Registers>>,
    /// Where one that was turned on starts, and with what.
    starts: Vec<Option<(u64, u64)>>,
    /// What each is to hold before it first runs.
    loads: Vec<Option<Registers>>,
    /// How far the machine's clock is behind the Mac's.
    behind: u64,
}

/// What the machine starts with.
pub enum Start {
    /// The first processor at the kernel, with where its description is.
    Kernel { at: u64, with: u64 },
    /// Every processor as it was, and the clock where it stopped.
    Saved {
        power: Power,
        processors: Vec<Registers>,
        clock: u64,
        controller: Vec<u8>,
    },
}

impl Crew {
    /// Makes `count` processors, which wait to be let run.
    pub fn new(count: usize, start: Start, board: &'static Board) -> Result<Arc<Self>> {
        let mut state = State {
            power: Power::new(count),
            ids: Vec::new(),
            is_paused: true,
            held: vec![None; count],
            starts: vec![None; count],
            loads: vec![None; count],
            behind: hv::now(),
        };
        let mut saved = None;
        match start {
            Start::Kernel { at, with } => state.starts[0] = Some((at, with)),
            Start::Saved {
                power,
                processors,
                clock,
                controller,
            } => {
                assert_eq!(processors.len(), count);
                state.power = power;
                state.behind = hv::now().wrapping_sub(clock);
                saved = Some((processors, controller));
            }
        }
        let crew = Arc::new(Crew {
            state: Mutex::new(state),
            moved: Condvar::new(),
        });
        for number in 0..count {
            let theirs = crew.clone();
            std::thread::Builder::new()
                .name(format!("processor {number}"))
                .spawn(move || {
                    give_way();
                    if let Err(error) = theirs.serve(number, board) {
                        eprintln!("processor {number}: {error:#}");
                        std::process::exit(1);
                    }
                })?;
            // One after another, so that each has the number it is given.
            let mut state = crew.lock();
            while state.ids.len() <= number {
                state = crew.wait(state);
            }
        }
        if let Some((processors, controller)) = saved {
            hv::load_controller(&controller)?;
            let mut state = crew.lock();
            state.loads = processors.into_iter().map(Some).collect();
            crew.moved.notify_all();
        }
        Ok(crew)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.moved
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn is_paused(&self) -> bool {
        self.lock().is_paused
    }

    /// Stops every processor, and comes back once none runs.
    pub fn pause(&self) {
        let mut state = self.lock();
        state.is_paused = true;
        self.moved.notify_all();
        while state.held.iter().any(Option::is_none) {
            hv::stop(&state.ids);
            state = self
                .moved
                .wait_timeout(state, TOLD_AGAIN)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    pub fn resume(&self) {
        let mut state = self.lock();
        assert!(state.is_paused);
        state.is_paused = false;
        state.held.fill(None);
        self.moved.notify_all();
    }

    /// Which processors are on, what each holds, and what the machine's clock
    /// says. It is paused.
    pub fn saved(&self) -> Result<(Power, Vec<Registers>, u64)> {
        let state = self.lock();
        assert!(state.is_paused);
        let held: Option<Vec<_>> = state.held.iter().cloned().collect();
        let held = held.ok_or_else(|| anyhow!("a processor still runs"))?;
        Ok((state.power, held, hv::now().wrapping_sub(state.behind)))
    }

    fn serve(&self, number: usize, board: &Board) -> Result<()> {
        let processor = Processor::new(number)?;
        {
            let mut state = self.lock();
            assert_eq!(state.ids.len(), number);
            processor.set_clock(state.behind)?;
            state.ids.push(processor.id());
            self.moved.notify_all();
        }
        loop {
            self.wait_to_run(number, &processor)?;
            match processor.run()? {
                Stopped::Asked | Stopped::Register => {}
                Stopped::Read { at, width, into } => {
                    processor.answer(into, board.read(at, width))?;
                }
                Stopped::Write { at, value } => board.write(at, value),
                Stopped::Called(with) => {
                    let mut state = self.lock();
                    match state.power.call(number, with) {
                        Called::Answer(answer) => processor.answer(0, answer as u64)?,
                        Called::Start {
                            processor: other,
                            at,
                            with,
                        } => {
                            state.starts[other] = Some((at, with));
                            self.moved.notify_all();
                            processor.answer(0, 0)?;
                        }
                        Called::Off => {}
                        // The machine is off or starts over: either way this
                        // process is done, and its disk has everything.
                        Called::End { .. } => std::process::exit(0),
                    }
                }
            }
        }
    }

    /// Comes back when this processor is on and the machine isn't paused.
    fn wait_to_run(&self, number: usize, processor: &Processor) -> Result<()> {
        let mut state = self.lock();
        loop {
            if let Some(all) = state.loads[number].take() {
                processor.load(&all)?;
                state.held[number] = None;
            }
            if !state.is_paused && state.power.is_on(number) {
                if let Some((at, with)) = state.starts[number].take() {
                    processor.start(at, with)?;
                }
                return Ok(());
            }
            if state.is_paused && state.held[number].is_none() {
                // One turned on while the machine was being paused starts
                // from where it was to.
                if let Some((at, with)) = state.starts[number].take() {
                    processor.start(at, with)?;
                }
                state.held[number] = Some(processor.save()?);
                self.moved.notify_all();
            }
            state = self.wait(state);
        }
    }
}

/// What a person does on the Mac comes first, a build of their own included,
/// which runs at the class above.
fn give_way() {
    // SAFETY: it is about this thread only.
    unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0) };
}

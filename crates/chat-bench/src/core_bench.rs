//! What a person typing waits for while a long chat streams: the desktop
//! app's core run by `app-driver` as the app runs it, its main thread
//! stepping it for every key and taking what the core thread made ready,
//! against the benchmark chats on a served host.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use app_core::Act;
use app_core::composer::ComposerAct;
use app_core::feed::FeedAct;
use app_core::kit::{App, Broken, ChatId, Handed, Input, Ms, Output, Seed, Words};
use app_core::message::MessageAct;
use app_core::pane::ChatPane;
use app_desk::{DeskConfig, DeskCore, DeskIntent, DeskScreen};
use app_driver::{Driver, Runner, Wake, Woken};
use client::{Installation, Surface, SystemClock};
use net_harness::door::Control;
use test_chats::Chat;
use test_chats::bench::{Recorder, median};
use ui_state::AgentKey;

use crate::screen::ms;
use crate::served::{Agent, Served};

const OPEN_PATIENCE: Duration = Duration::from_secs(60);
/// Between two keys, on average: a fast typist's pace, with the same
/// unevenness every run.
const KEY_EVERY_MS: u64 = 80;

/// What the core measures of itself, in milliseconds.
#[derive(Default)]
struct Times {
    /// From the main thread's `send` to the core being its own.
    waits: Vec<f64>,
    /// How long the core was held for one step of the daemon's news, and
    /// for one building of the screen.
    steps: Vec<f64>,
    screens: Vec<f64>,
    /// What each took of the processor: on a busy machine the rest is the
    /// scheduler's.
    steps_cpu: Vec<f64>,
    screens_cpu: Vec<f64>,
}

/// How long this thread has run, in milliseconds; nothing where the system
/// does not say.
fn cpu() -> f64 {
    os::system::thread_time().map_or(0.0, ms)
}

/// The desktop app's core, saying how long it is held.
struct Timed {
    core: DeskCore,
    times: Arc<Mutex<Times>>,
}

struct Sent {
    at: Instant,
    intent: DeskIntent,
}

impl App for Timed {
    type Config = Arc<Mutex<Times>>;
    type Intent = Sent;
    type Screen = DeskScreen;

    fn new(seed: Seed, times: Self::Config) -> Self {
        Self {
            core: DeskCore::new(seed, DeskConfig::default()),
            times,
        }
    }

    fn step(&mut self, now: Ms, input: Input<Sent>, out: &mut Vec<Output>) {
        let began = Instant::now();
        let input = match input {
            Input::Intent(Sent { at, intent }) => {
                let wait = began.saturating_duration_since(at);
                self.times.lock().unwrap().waits.push(ms(wait));
                return self.core.step(now, Input::Intent(intent), out);
            }
            Input::Start => Input::Start,
            Input::Answer { call, result } => Input::Answer { call, result },
            Input::Event { call, event } => Input::Event { call, event },
            Input::Ended { call, why } => Input::Ended { call, why },
            Input::Due => Input::Due,
            Input::Host(news) => Input::Host(news),
            Input::FileRead { source, read } => Input::FileRead { source, read },
            Input::Kept { name, bytes } => Input::Kept { name, bytes },
            Input::Proxy { proxy, said } => Input::Proxy { proxy, said },
        };
        let ran = cpu();
        self.core.step(now, input, out);
        let (took, ran) = (ms(began.elapsed()), cpu() - ran);
        let mut times = self.times.lock().unwrap();
        times.steps.push(took);
        times.steps_cpu.push(ran);
    }

    fn screen(&self) -> DeskScreen {
        let (began, ran) = (Instant::now(), cpu());
        let screen = self.core.screen();
        let (took, ran) = (ms(began.elapsed()), cpu() - ran);
        let mut times = self.times.lock().unwrap();
        times.screens.push(took);
        times.screens_cpu.push(ran);
        screen
    }

    fn check(&self) -> Result<(), Broken> {
        self.core.check()
    }
}

/// The app's main thread: its copy of the screen, and how long each thing
/// it asked of the core kept it.
struct Main<'a> {
    runner: &'a Runner<Timed>,
    /// The core thread says there is something to take.
    ready: mpsc::Receiver<()>,
    copy: Option<DeskScreen>,
    sends: Vec<f64>,
    takes: Vec<f64>,
}

impl Main<'_> {
    fn send(&mut self, intent: DeskIntent) {
        let at = Instant::now();
        let changes = self.runner.send(Sent { at, intent });
        self.sends.push(ms(at.elapsed()));
        self.copy = DeskScreen::apply(self.copy.take(), changes.screen);
    }

    fn take(&mut self) {
        let at = Instant::now();
        let changes = self.runner.take();
        self.takes.push(ms(at.elapsed()));
        self.copy = DeskScreen::apply(self.copy.take(), changes.screen);
    }

    fn pane(&self) -> Option<&ChatPane> {
        self.copy.as_ref()?.chats.values().next()
    }

    fn rows(&self) -> usize {
        self.pane().map_or(0, |pane| pane.rows.len())
    }

    fn at_first_turn(&self) -> bool {
        let oldest = self.pane().and_then(|pane| pane.rows.first());
        oldest.is_some_and(|row| format!("{row:?}").contains("Turn 1. "))
    }

    /// Whether the newest rows show these words.
    fn shows(&self, words: &str) -> bool {
        self.pane().is_some_and(|pane| {
            let mut newest = pane.rows.iter().rev().take(5);
            newest.any(|row| format!("{row:?}").contains(words))
        })
    }

    /// Takes what comes until the core has been left alone a while.
    fn settle(&mut self, times: &Mutex<Times>) -> Result<()> {
        let steps = || times.lock().unwrap().steps.len();
        let mut was = usize::MAX;
        while std::mem::replace(&mut was, steps()) != was {
            self.until(Instant::now() + Duration::from_millis(500))?;
        }
        Ok(())
    }

    /// Takes what comes until it is time, or the core thread is gone.
    fn until(&mut self, at: Instant) -> Result<()> {
        loop {
            let left = at.saturating_duration_since(Instant::now());
            match self.ready.recv_timeout(left) {
                Ok(()) => self.take(),
                Err(RecvTimeoutError::Timeout) => return Ok(()),
                Err(RecvTimeoutError::Disconnected) => bail!("the core thread ended"),
            }
        }
    }
}

pub async fn run(recorder: &mut Recorder) -> Result<()> {
    let long = test_chats::long();
    let stream = Chat {
        name: "stream".to_owned(),
        seed: test_chats::SEED,
        turns: vec![test_chats::stream()],
    };
    let mut served = Served::start(
        &["desk"],
        &[],
        &[Agent::new(
            "long",
            "desk",
            vec![long.clone(), stream.clone()],
        )],
    )?;
    served.play("long", &long, 0)?;
    let host = served.host("desk")?;
    let door = host.front_door.clone();
    let chat = ChatId {
        profile: host.profile.as_bytes().to_vec(),
        agent: AgentKey {
            host: host.host_id.as_bytes().to_vec(),
            agent: served.agent_id("long")?,
        },
    };
    let times = Arc::new(Mutex::new(Times::default()));
    let driver = Driver::new(
        Installation::connect(&door, Surface::Mac).await?,
        tokio::runtime::Handle::current(),
        Arc::new(SystemClock),
        Wake::new(),
    );
    let runner = Runner::start([7; 32], times.clone(), driver);
    let (tell, ready) = mpsc::channel();
    let mut main = Main {
        runner: &runner,
        ready,
        copy: None,
        sends: Vec::new(),
        takes: Vec::new(),
    };
    main.take();
    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            while runner.wait_wake(-1) != Woken::Stopped {
                if runner.pump() && tell.send(()).is_err() {
                    break;
                }
            }
        });
        let result = type_through(recorder, &mut main, &mut served, &chat, &stream, &times);
        runner.stop();
        result
    });
    result?;
    served.shutdown()
}

fn type_through(
    recorder: &mut Recorder,
    main: &mut Main<'_>,
    served: &mut Served,
    chat: &ChatId,
    stream: &Chat,
    times: &Mutex<Times>,
) -> Result<()> {
    let read = |act| DeskIntent::Act(Act::Feed(chat.clone(), act));
    main.settle(times)?;
    *times.lock().unwrap() = Times::default();
    main.send(DeskIntent::OpenChat(chat.clone()));
    let opening = Instant::now();
    while main.rows() == 0 {
        ensure!(opening.elapsed() < OPEN_PATIENCE, "the chat did not open");
        main.until(Instant::now() + Duration::from_millis(20))?;
    }
    main.settle(times)?;
    held(recorder, "open long", times);
    // Read all of it, then go back to following the newest row: the most a
    // person holds while an answer streams.
    main.send(read(FeedAct::Reading {
        newest: false,
        at: None,
    }));
    let reading = Instant::now();
    while !main.at_first_turn() {
        let rows = main.rows();
        ensure!(reading.elapsed() < OPEN_PATIENCE, "read back {rows} rows");
        main.send(read(FeedAct::Older));
        main.until(Instant::now() + Duration::from_millis(20))?;
    }
    main.settle(times)?;
    held(recorder, "read back long", times);
    main.send(read(FeedAct::ToNewest));
    let case = "type into a stream";
    recorder.add(case, "rows held", main.rows() as f64, "count");
    *times.lock().unwrap() = Times::default();
    (main.sends, main.takes) = (Vec::new(), Vec::new());

    let turn = &stream.turns[0];
    served.call(Control::Send {
        agent: "long".to_owned(),
        text: turn.prompt.clone(),
    })?;
    let began = Instant::now();
    let most = Duration::from_secs(test_chats::STREAM_SECONDS as u64 * 4);
    let mut next = began;
    let mut keys = 0u64;
    let mut typed = String::new();
    while !main.shows(&turn.mark) {
        ensure!(began.elapsed() < most, "the stream did not end");
        // Between half the pace and one and a half times it.
        next += Duration::from_millis(KEY_EVERY_MS / 2 + (keys * 37) % KEY_EVERY_MS);
        main.until(next)?;
        keys += 1;
        typed.push(if keys.is_multiple_of(6) { ' ' } else { 'a' });
        let field = main.pane().and_then(|pane| pane.composer.field.as_ref());
        let write = MessageAct::Typed {
            words: Words::plain(typed.clone()),
            rev: field.context("nowhere to write")?.rev,
        };
        let write = ComposerAct::Write(write);
        main.send(DeskIntent::Act(Act::Composer(chat.clone(), write)));
    }

    typed_into(recorder, case, keys, main, &times.lock().unwrap());

    // The daemon starts again under a new generation, and the chat is sent
    // anew in place of all that was read back.
    main.settle(times)?;
    *times.lock().unwrap() = Times::default();
    let host = || "desk".to_owned();
    let quiet = |main: &Main<'_>| main.pane().is_some_and(|pane| pane.feed.problem.is_none());
    served.call(Control::KillDaemon { host: host() })?;
    for current in [false, true] {
        if current {
            served.call(Control::RestartDaemon { host: host() })?;
        }
        let began = Instant::now();
        while quiet(main) != current {
            ensure!(began.elapsed() < OPEN_PATIENCE, "the restart went unseen");
            main.until(Instant::now() + Duration::from_millis(20))?;
        }
    }
    main.settle(times)?;
    recorder.add("reset long", "rows held", main.rows() as f64, "count");
    held(recorder, "reset long", times);
    Ok(())
}

/// The longest the core was held at a time since this was last asked.
fn held(recorder: &mut Recorder, case: &str, times: &Mutex<Times>) {
    let times = std::mem::take(&mut *times.lock().unwrap());
    let longest = |samples: &[f64]| samples.iter().copied().fold(0.0, f64::max);
    recorder.add(case, "steps", times.steps.len() as f64, "count");
    recorder.add(case, "longest step", longest(&times.steps), "ms");
    recorder.add(case, "longest screen", longest(&times.screens), "ms");
}

fn typed_into(recorder: &mut Recorder, case: &str, keys: u64, main: &Main<'_>, times: &Times) {
    recorder.add(case, "keys", keys as f64, "count");
    recorder.add(case, "steps", times.steps.len() as f64, "count");
    for (what, samples) in [
        ("wait for the core", &times.waits),
        ("send", &main.sends),
        ("take", &main.takes),
        ("core held for a step", &times.steps),
        ("core held for a screen", &times.screens),
        ("a step's CPU", &times.steps_cpu),
        ("a screen's CPU", &times.screens_cpu),
    ] {
        let mut sorted = samples.clone();
        sorted.sort_by(f64::total_cmp);
        let at = (sorted.len() * 99 / 100).min(sorted.len().saturating_sub(1));
        recorder.add(case, &format!("{what}, median"), median(samples), "ms");
        recorder.add(case, &format!("{what}, 99th"), sorted[at], "ms");
        recorder.add(
            case,
            &format!("{what}, longest"),
            *sorted.last().unwrap_or(&0.0),
            "ms",
        );
    }
}

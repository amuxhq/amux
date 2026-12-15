//! The event loop. The core runs on a thread of its own against the
//! daemon; this one waits for a key, for the core to have something new,
//! or for the clock while something on screen moves with it, then draws
//! once.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use app_core::kit::{HostNews, Seed};
use app_driver::{Changes, Driver, Runner, Wake, Woken};
use app_term::{TermConfig, TermCore, TermIntent};
use client::{Installation, SystemClock};
use crossterm::event::EventStream;
use futures_util::StreamExt as _;
use ratatui::Terminal;
use ratatui::backend::{Backend as _, ClearType};
use tokio::sync::mpsc;

use crate::dotted::DottedBackend;
use crate::face::{Face, Out};
use crate::host::{Done, Host};
use crate::terminal::TerminalGuard;
use crate::theme::Theme;
use crate::update::{Ended, SelfUpdate};

/// How often the client looks for a newer amux in place of its own.
const LOOK_FOR_UPDATE: Duration = Duration::from_secs(30);

/// How long a moving thing on screen waits before it is drawn again.
const TICK: Duration = Duration::from_secs(1);

/// How the terminal client runs.
pub struct TuiConfig {
    pub theme: Theme,
    pub term: TermConfig,
    /// This build's version.
    pub version: String,
    /// Where what the client keeps between runs lives.
    pub kept: PathBuf,
    /// Copies go to the system's clipboard too. Over SSH that clipboard is
    /// another machine's, and only the terminal's own reaches the person.
    pub system_clipboard: bool,
    /// The binary to start again once a newer amux replaced it; none for a
    /// client that never restarts.
    pub self_update: Option<SelfUpdate>,
}

/// Runs the terminal client on the daemon behind `installation` until the
/// person quits, or until it is time to start again as a newer amux.
pub async fn run(installation: Installation, config: TuiConfig) -> Result<Ended> {
    let driver = Driver::new(
        installation,
        tokio::runtime::Handle::current(),
        Arc::new(SystemClock),
        Wake::new(),
    );
    let leader = config.term.leader;
    let runner = Arc::new(Runner::<TermCore>::start(seed()?, config.term.clone(), driver));
    let (ready, mut readied) = mpsc::unbounded_channel();
    let pump = {
        let runner = runner.clone();
        std::thread::Builder::new()
            .name("amux-core".into())
            .spawn(move || {
                while runner.wait_wake(-1) != Woken::Stopped {
                    if runner.pump() && ready.send(()).is_err() {
                        break;
                    }
                }
            })?
    };
    let mut face = Face::new(config.theme, leader, false);
    let mut host = Host::new(config.kept.clone(), config.system_clipboard);
    let ended = session(&runner, &mut face, &mut host, &mut readied, &config).await;
    runner.stop();
    let _ = pump.join();
    let restart = ended?;
    Ok(if restart {
        Ended::Restart {
            chat: app_term::open_chat(&face.screen).map(|chat| chat.agent.agent.clone()),
        }
    } else {
        Ended::Quit
    })
}

fn seed() -> Result<Seed> {
    let mut seed = Seed::default();
    aws_lc_rs::rand::fill(&mut seed)
        .map_err(|_| anyhow::anyhow!("this machine gives no random numbers"))?;
    Ok(seed)
}

/// The next input event if one is already waiting, without waiting for
/// one. A zero timeout still polls the stream once, with this task's own
/// waker, so nothing is lost when none is ready.
pub async fn ready(events: &mut EventStream) -> Option<io::Result<crossterm::event::Event>> {
    tokio::time::timeout(Duration::ZERO, events.next())
        .await
        .ok()
        .flatten()
}

/// Where the loop stands between turns.
struct Turn<'a> {
    runner: &'a Runner<TermCore>,
    face: &'a mut Face,
    host: &'a mut Host,
    restart: bool,
}

impl Turn<'_> {
    fn level(&mut self, changes: Changes<app_core::ScreenMoved<app_term::TermFrame, app_term::TermFrame>>) {
        self.face.level(changes.screen);
        for effect in changes.effects {
            match self.host.effect(effect) {
                Done::Nothing => {}
                Done::Kept(name, bytes) => self.runner.kept(name, bytes),
                Done::FileRead(source, read) => self.runner.file_read(source, read),
                Done::Restart => self.restart = true,
                Done::Notice(words) => self.face.notice(words),
            }
        }
    }

    fn out(&mut self, outs: Vec<Out>) {
        for out in outs {
            let changes = match out {
                Out::Do(intent) => self.runner.send(intent),
                Out::Host(news) => self.runner.host(news),
                Out::Clipboard(field) => match self.host.clipboard() {
                    crate::host::Clipboard::File(picked) => {
                        match self.face.attach(&field, picked) {
                            Some(act) => self.runner.send(TermIntent::Act(act)),
                            None => continue,
                        }
                    }
                    crate::host::Clipboard::Text(text) => {
                        let outs = self.face.input(crossterm::event::Event::Paste(text));
                        self.out(outs);
                        continue;
                    }
                    crate::host::Clipboard::Nothing => continue,
                },
            };
            self.level(changes);
        }
    }
}

/// The client on the alternate screen, until the person quits, or until it
/// is time to restart into a newer amux, when it returns true.
async fn session(
    runner: &Runner<TermCore>,
    face: &mut Face,
    host: &mut Host,
    readied: &mut mpsc::UnboundedReceiver<()>,
    config: &TuiConfig,
) -> Result<bool> {
    let guard = TerminalGuard::enter()?;
    let mut terminal = Terminal::new(DottedBackend::new(io::stdout()))?;
    // A fresh terminal's buffers are blank, so a blank screen matches them.
    // `Terminal::clear` would also ask the terminal where its cursor is and
    // fail if no reply comes in time.
    terminal.backend_mut().clear_region(ClearType::All)?;
    let mut events = EventStream::new();
    let mut turn = Turn {
        runner,
        face,
        host,
        restart: false,
    };
    let size = terminal.size()?;
    let first = runner.take();
    turn.level(first);
    let mut outs = vec![
        Out::Host(HostNews::Version(config.version.clone())),
        Out::Host(HostNews::Active(true)),
    ];
    outs.extend(turn.face.resize(size.width, size.height));
    turn.out(outs);
    let mut update = tokio::time::interval(LOOK_FOR_UPDATE);
    update.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut updated = false;
    loop {
        if turn.restart || turn.face.ended() {
            break;
        }
        crate::terminal::write_begin_frame(terminal.backend_mut())?;
        let now = jiff::Timestamp::now().as_millisecond();
        let mut said = Vec::new();
        terminal.draw(|frame| said = turn.face.draw(frame, now))?;
        crate::terminal::write_end_frame(terminal.backend_mut())?;
        turn.out(said);
        let ticks = turn.face.moving();
        tokio::select! {
            event = events.next() => match event {
                Some(Ok(event)) => {
                    let touched = !matches!(
                        event,
                        crossterm::event::Event::FocusGained | crossterm::event::Event::FocusLost
                    );
                    let mut outs = turn.face.input(event);
                    // Whatever input is already waiting (a trackpad's burst
                    // of wheel events) applies before the one redraw.
                    while let Some(event) = ready(&mut events).await {
                        outs.extend(turn.face.input(event?));
                    }
                    if touched {
                        outs.push(Out::Host(HostNews::Touched));
                    }
                    turn.out(outs);
                }
                Some(Err(error)) => return Err(error.into()),
                None => break,
            },
            Some(()) = readied.recv() => {
                let changes = runner.take();
                turn.level(changes);
            }
            _ = update.tick(), if !updated => {
                if let Some(self_update) = &config.self_update
                    && self_update.replaced()
                {
                    updated = true;
                    let version = newer_version(self_update);
                    let changes = runner.host(HostNews::Update(Some(version)));
                    turn.level(changes);
                }
            }
            _ = tokio::time::sleep(TICK), if ticks => {}
        }
    }
    drop(events);
    drop(terminal);
    guard.restore();
    Ok(turn.restart)
}

/// The version of the amux that took this one's place, as it says itself.
fn newer_version(update: &SelfUpdate) -> String {
    let said = std::process::Command::new(update.binary())
        .arg("--version")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    said.ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .and_then(|words| words.split_whitespace().last().map(str::to_owned))
        .unwrap_or_else(|| "a newer amux".to_owned())
}

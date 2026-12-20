//! The event loop. The core runs on a thread of its own against the
//! daemon; this one waits for a key, for the core to have something new,
//! or for the clock while something on screen moves with it, then draws
//! once.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use app_core::Act;
use app_core::feed::FeedAct;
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
pub use crate::host::Host;
use crate::host::{Clipboard, Done};
use crate::terminal::TerminalGuard;
use crate::theme::Theme;
use crate::update::{Ended, SelfUpdate};

/// How often the client looks for a newer amux in place of its own.
const LOOK_FOR_UPDATE: Duration = Duration::from_secs(30);

/// How long a moving thing on screen waits before it is drawn again.
const TICK: Duration = Duration::from_secs(1);
/// How often the screen is drawn again while a drag is held past the
/// feed's edge, each frame scrolling it on.
const EDGE_TICK: Duration = Duration::from_millis(50);
/// How often the core hears the person is still at it while they go on.
const TOUCHED_EVERY: Duration = Duration::from_secs(1);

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
    let mut client = Client::start(
        installation,
        config.term.clone(),
        config.theme,
        Host::new(config.kept.clone(), config.system_clipboard),
    )?;
    let ended = session(&mut client, &config).await;
    let chat = app_term::open_chat(&client.face.screen).map(|chat| chat.agent.agent.clone());
    client.stop();
    Ok(if ended? {
        Ended::Restart { chat }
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

/// The terminal client's core running against the daemon, and its face:
/// what the event loop drives, and what a benchmark drives in its place.
pub struct Client {
    runner: Arc<Runner<TermCore>>,
    pump: Option<std::thread::JoinHandle<()>>,
    readied: mpsc::UnboundedReceiver<()>,
    pub face: Face,
    /// Pictures decoded off the draw loop, by their hash.
    decoded: mpsc::UnboundedReceiver<(Vec<u8>, Option<image::DynamicImage>)>,
    decode: mpsc::UnboundedSender<(Vec<u8>, Option<image::DynamicImage>)>,
    host: Host,
    restart: bool,
    /// This build's version, as a report names it.
    version: String,
}

impl Client {
    /// Starts the core on a thread of its own, making its calls on the
    /// runtime this is called from.
    pub fn start(
        installation: Installation,
        term: TermConfig,
        theme: Theme,
        host: Host,
    ) -> Result<Client> {
        let driver = Driver::new(
            installation,
            tokio::runtime::Handle::current(),
            Arc::new(SystemClock),
            Wake::new(),
        );
        let leader = term.leader;
        let runner = Arc::new(Runner::<TermCore>::start(seed()?, term, driver));
        let (ready, readied) = mpsc::unbounded_channel();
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
        let (decode, decoded) = mpsc::unbounded_channel();
        let mut client = Client {
            runner,
            pump: Some(pump),
            readied,
            face: Face::new(theme, leader, crate::terminal::image_picker()),
            decoded,
            decode,
            host,
            restart: false,
            version: String::new(),
        };
        let first = client.runner.take();
        client.level(first);
        Ok(client)
    }

    /// Waits for the core to have something new, or for a picture to be
    /// decoded.
    pub async fn changed(&mut self) {
        tokio::select! {
            readied = self.readied.recv() => {
                if readied.is_none() {
                    std::future::pending::<()>().await;
                }
            }
            Some((hash, image)) = self.decoded.recv() => self.face.decoded(hash, image),
        }
    }

    /// Takes what the core made ready.
    pub fn take(&mut self) {
        let changes = self.runner.take();
        self.level(changes);
    }

    /// Something the person did at the terminal.
    pub fn input(&mut self, event: crossterm::event::Event) {
        let outs = self.face.input(event);
        self.out(outs);
    }

    /// Something only this machine knows.
    pub fn host_news(&mut self, news: HostNews) {
        if let HostNews::Version(version) = &news {
            self.version = version.clone();
        }
        let changes = self.runner.host(news);
        self.level(changes);
    }

    pub fn send(&mut self, intent: TermIntent) {
        let changes = self.runner.send(intent);
        self.level(changes);
    }

    /// Draws the screen, and tells the core what drawing found.
    pub fn draw(&mut self, frame: &mut ratatui::Frame<'_>) {
        let now = jiff::Timestamp::now().as_millisecond();
        let runner = &self.runner;
        self.face
            .hold_files(|key| runner.with(|core| core.file(key)));
        let said = self.face.draw(frame, now);
        self.out(said);
        self.fetch_pictures();
    }

    /// Starts what the pictures just drawn asked for: fetching bytes that
    /// are not here, and decoding those that are, off the draw loop.
    fn fetch_pictures(&mut self) {
        let Some((pixels, wanted)) = self.face.wanted_pictures() else {
            return;
        };
        for (chat, hash) in wanted {
            let Some(bytes) = self.runner.with(|core| core.blob(&hash)) else {
                // Its row changes when the bytes land, which brings it
                // round again.
                let fetch = FeedAct::Fetch(wire::ByteKey(hash));
                self.send(TermIntent::Act(Act::Feed(chat, fetch)));
                continue;
            };
            self.face.decoding(hash.clone());
            let decode = self.decode.clone();
            tokio::task::spawn_blocking(move || {
                let image = crate::face::decode_picture(&bytes, pixels);
                let _ = decode.send((hash, image));
            });
        }
    }

    /// Something on screen moves with the clock.
    pub fn moving(&self) -> bool {
        self.face.moving()
    }

    /// The person left, or a newer amux is to take this one's place.
    pub fn over(&self) -> bool {
        self.restart || self.face.ended()
    }

    pub fn stop(mut self) {
        self.runner.stop();
        if let Some(pump) = self.pump.take() {
            let _ = pump.join();
        }
    }

    fn level(
        &mut self,
        changes: Changes<app_core::ScreenMoved<app_term::TermFrame, app_term::TermFrame>>,
    ) {
        self.face.level(changes.screen);
        for effect in changes.effects {
            // A file of the chat's opens from the bytes the core holds.
            if let app_core::kit::Effect::ShowFile(file) = &effect {
                let bytes = self.runner.with(|core| core.blob(&file.hash));
                if let Some(Err(error)) = bytes.map(|bytes| crate::open::show(&file.name, &bytes)) {
                    self.face
                        .notice(format!("could not open the file: {error}"));
                }
                continue;
            }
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
            match out {
                Out::Do(intent) => self.send(intent),
                Out::Typed { id, words, rev } => self.send(TermIntent::Act(id.typed(words, rev))),
                Out::Host(news) => self.host_news(news),
                Out::Clipboard(field) => match self.host.clipboard() {
                    Clipboard::File(picked) => {
                        if let Some(act) = self.face.attach(&field, picked) {
                            self.send(TermIntent::Act(act));
                        }
                    }
                    Clipboard::Text(text) => self.input(crossterm::event::Event::Paste(text)),
                    Clipboard::Nothing => {}
                },
                Out::Freeze(frame) => {
                    let begin = self.host.freeze(frame, self.face.theme(), &self.version);
                    self.send(TermIntent::Act(begin));
                }
            }
        }
    }
}

/// The client on the alternate screen, until the person quits, or until it
/// is time to restart into a newer amux, when it returns true.
async fn session(client: &mut Client, config: &TuiConfig) -> Result<bool> {
    let guard = TerminalGuard::enter()?;
    let mut terminal = Terminal::new(DottedBackend::new(io::stdout()))?;
    // A fresh terminal's buffers are blank, so a blank screen matches them.
    // `Terminal::clear` would also ask the terminal where its cursor is and
    // fail if no reply comes in time.
    terminal.backend_mut().clear_region(ClearType::All)?;
    let mut events = EventStream::new();
    let size = terminal.size()?;
    client.host_news(HostNews::Version(config.version.clone()));
    client.host_news(HostNews::Active(true));
    let outs = client.face.resize(size.width, size.height);
    client.out(outs);
    let mut update = tokio::time::interval(LOOK_FOR_UPDATE);
    update.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut updated = false;
    let mut touched_at: Option<std::time::Instant> = None;
    while !client.over() {
        crate::terminal::write_begin_frame(terminal.backend_mut())?;
        terminal.draw(|frame| client.draw(frame))?;
        crate::terminal::write_end_frame(terminal.backend_mut())?;
        let ticks = client.moving();
        tokio::select! {
            event = events.next() => match event {
                Some(Ok(event)) => {
                    use crossterm::event::{Event, MouseEvent, MouseEventKind};
                    // Pressing, clicking and scrolling touch the app; the
                    // mouse passing over it does not. Said now and then while
                    // the person goes on, not on every key: each is a step of
                    // the core.
                    let touched = !matches!(
                        event,
                        Event::FocusGained
                            | Event::FocusLost
                            | Event::Mouse(MouseEvent {
                                kind: MouseEventKind::Moved,
                                ..
                            })
                    ) && touched_at.is_none_or(|at| at.elapsed() >= TOUCHED_EVERY);
                    client.input(event);
                    // Whatever input is already waiting (a trackpad's burst
                    // of wheel events) applies before the one redraw.
                    while let Some(event) = ready(&mut events).await {
                        client.input(event?);
                    }
                    if touched {
                        touched_at = Some(std::time::Instant::now());
                        client.host_news(HostNews::Touched);
                    }
                }
                Some(Err(error)) => return Err(error.into()),
                None => break,
            },
            () = client.changed() => client.take(),
            _ = update.tick(), if !updated => {
                if let Some(self_update) = &config.self_update
                    && self_update.replaced()
                {
                    updated = true;
                    client.host_news(HostNews::Update(Some(newer_version(self_update))));
                }
            }
            () = tokio::time::sleep(TICK), if ticks => {}
            () = tokio::time::sleep(EDGE_TICK), if client.face.edging() => {}
        }
    }
    drop(events);
    drop(terminal);
    guard.restore();
    Ok(client.restart)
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

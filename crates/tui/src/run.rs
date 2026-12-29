//! The event loop, and the one thread that holds the core, its screen and
//! the face. It waits for a key, for something to come back from the
//! daemon or from work done elsewhere, or for the clock while something on
//! screen moves with it. What the person did goes first; then what came
//! back has a small part of the frame, so a flood never holds up typing;
//! then it draws once.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use app_core::Act;
use app_core::feed::FeedAct;
use app_core::kit::{Effect, HostNews, Input, Seed};
use app_driver::{Driver, Owned, SAVES_WITHIN, Wake};
use app_term::{TermConfig, TermCore, TermIntent};
use client::{Installation, SystemClock};
use crossterm::event::EventStream;
use futures_util::StreamExt as _;
use ratatui::Terminal;
use ratatui::backend::{Backend as _, ClearType};
use tokio::sync::{Notify, mpsc};

use crate::dotted::DottedBackend;
use crate::face::{Face, Made, Out};
pub use crate::host::Host;
use crate::host::{Clipboard, Done};
use crate::terminal::TerminalGuard;
use crate::theme::Theme;
use crate::update::{Ended, SelfUpdate};

/// How often the client looks for a newer amux in place of its own.
const LOOK_FOR_UPDATE: Duration = Duration::from_secs(30);

/// How much of a frame goes to what came back. A frame at 120 Hz has 8.3 ms;
/// the rest is for what the person did, the screen and drawing it.
const WORK: Duration = Duration::from_millis(4);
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
    client.quit().await;
    let chat = app_term::open_chat(&client.face.screen).map(|chat| chat.agent.agent.clone());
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
    core: Owned<TermCore>,
    /// Rung when something came back: for the core, or for the face to draw.
    bell: Arc<Notify>,
    /// There is something to take without waiting for the bell.
    more: bool,
    pub face: Face,
    /// Something but the screen moved, and is not drawn yet.
    stale: bool,
    /// What was made off this thread for the face to draw.
    made: mpsc::UnboundedReceiver<Made>,
    making: mpsc::UnboundedSender<Made>,
    host: Host,
    restart: bool,
    /// This build's version, as a report names it.
    version: String,
}

impl Client {
    /// Starts the core, making its calls on the runtime this is called
    /// from.
    pub fn start(
        installation: Installation,
        term: TermConfig,
        theme: Theme,
        host: Host,
    ) -> Result<Client> {
        let bell = Arc::new(Notify::new());
        let ring = bell.clone();
        let driver = Driver::new(
            installation,
            tokio::runtime::Handle::current(),
            Arc::new(SystemClock),
            Wake::calling(move || ring.notify_one()),
        );
        let leader = term.leader;
        let (making, made) = mpsc::unbounded_channel();
        let mut client = Client {
            core: Owned::start(seed()?, term, driver),
            bell,
            more: false,
            face: Face::new(theme, leader, crate::terminal::image_picker()),
            stale: false,
            made,
            making,
            host,
            restart: false,
            version: String::new(),
        };
        client.level();
        Ok(client)
    }

    /// Waits until there is something to [`Client::take`].
    pub async fn changed(&mut self) {
        if !self.more {
            self.bell.notified().await;
        }
    }

    /// Works through what came back, for a part of a frame at most. True
    /// when there is something new to draw.
    pub fn take(&mut self) -> bool {
        while let Ok(made) = self.made.try_recv() {
            self.face.made(made);
            self.stale = true;
        }
        self.more = self.core.work(WORK);
        self.level();
        std::mem::take(&mut self.stale)
    }

    /// The client is ending: waits for what the person wrote to be kept, and
    /// for no longer than the person would.
    async fn quit(&mut self) {
        self.host_news(HostNews::Quitting);
        let saved = async {
            while !self.core.saved() {
                self.changed().await;
                self.take();
            }
        };
        let _ = tokio::time::timeout(SAVES_WITHIN, saved).await;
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
        self.core.host(news);
        self.level();
    }

    pub fn send(&mut self, intent: TermIntent) {
        self.core.send(intent);
        self.level();
    }

    /// Draws the screen, and tells the core what drawing found.
    pub fn draw(&mut self, frame: &mut ratatui::Frame<'_>) {
        let now = jiff::Timestamp::now().as_millisecond();
        let core = self.core.app();
        self.face.hold_files(|key| core.file(key));
        let said = self.face.draw(frame, now);
        self.stale = false;
        self.out(said);
        // Another frame follows at once when what drawing found moved the
        // screen.
        self.more |= self.stale;
        self.start_jobs();
    }

    /// Starts what was just drawn asked for, off this thread: pictures and
    /// files that are here are made ready to draw. A picture whose bytes
    /// are not here is fetched.
    fn start_jobs(&mut self) {
        let core = self.core.app();
        let (jobs, missing) = self.face.jobs(|hash| core.blob(hash));
        for (chat, hash) in missing {
            // Its row changes when the bytes land, which brings it round
            // again.
            let fetch = FeedAct::Fetch(wire::ByteKey(hash));
            self.send(TermIntent::Act(Act::Feed(chat, fetch)));
        }
        for job in jobs {
            let (making, bell) = (self.making.clone(), self.bell.clone());
            std::thread::spawn(move || {
                let _ = making.send(job.run());
                bell.notify_one();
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

    /// Shows the core's screen as it stands, then does what the core asked
    /// of this machine.
    fn level(&mut self) {
        if let Some(screen) = self.core.screen() {
            self.stale |= self.face.show(screen);
        }
        for effect in self.core.effects() {
            // A file of the chat's opens from the bytes the core holds.
            let done = match effect {
                Effect::ShowFile(file) => {
                    let bytes = self.core.app().blob(&file.hash);
                    match bytes.map(|bytes| crate::open::show(&file.name, &bytes)) {
                        Some(Err(error)) => {
                            Done::Notice(format!("could not open the file: {error}"))
                        }
                        _ => Done::Nothing,
                    }
                }
                effect => self.host.effect(effect),
            };
            match done {
                Done::Nothing => {}
                Done::Kept(name, bytes) => {
                    self.core.poster().post(Input::Kept { name, bytes });
                }
                Done::Read(source, read) => self.elsewhere(move || Input::FileRead {
                    source,
                    read: read(),
                }),
                Done::Restart => self.restart = true,
                Done::Notice(words) => {
                    self.face.notice(words);
                    self.stale = true;
                }
            }
        }
    }

    /// Does what takes a while off this thread, and has the core hear of
    /// it. On a thread nobody waits for, unlike the runtime's own, which
    /// would keep a client that was quit alive until it is done.
    fn elsewhere(&self, work: impl FnOnce() -> Input<TermIntent> + Send + 'static) {
        let core = self.core.poster();
        std::thread::spawn(move || core.post(work()));
    }

    fn out(&mut self, outs: Vec<Out>) {
        for out in outs {
            match out {
                Out::Do(intent) => self.send(intent),
                Out::Typed { id, edit } => self.send(TermIntent::Act(id.typed(edit))),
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
    let mut drawn_at = tokio::time::Instant::now();
    let mut draw = true;
    while !client.over() {
        if draw {
            paint(&mut terminal, client)?;
            drawn_at = tokio::time::Instant::now();
        }
        draw = true;
        let ticks = client.moving();
        tokio::select! {
            biased;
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
                    // of wheel events) applies before the one redraw. But
                    // what a key does is what is drawn, so what the input
                    // before it changed is drawn first: Enter typed right
                    // after a field's first letter presses the button that
                    // letter made ready.
                    while let Some(event) = ready(&mut events).await {
                        let event = event?;
                        if client.stale && !matches!(event, Event::Mouse(_)) {
                            paint(&mut terminal, client)?;
                        }
                        client.input(event);
                    }
                    if touched {
                        touched_at = Some(std::time::Instant::now());
                        client.host_news(HostNews::Touched);
                    }
                }
                Some(Err(error)) => return Err(error.into()),
                None => break,
            },
            () = client.changed() => draw = false,
            _ = update.tick(), if !updated => {
                if let Some(self_update) = &config.self_update
                    && self_update.replaced()
                {
                    updated = true;
                    let version = newer_version(self_update);
                    client.elsewhere(|| Input::Host(HostNews::Update(Some(version()))));
                }
                draw = false;
            }
            () = tokio::time::sleep_until(drawn_at + TICK), if ticks => {}
            () = tokio::time::sleep_until(drawn_at + EDGE_TICK), if client.face.edging() => {}
        }
        draw |= client.take();
    }
    drop(events);
    drop(terminal);
    guard.restore();
    Ok(client.restart)
}

fn paint(terminal: &mut Terminal<DottedBackend<io::Stdout>>, client: &mut Client) -> Result<()> {
    crate::terminal::write_begin_frame(terminal.backend_mut())?;
    terminal.draw(|frame| client.draw(frame))?;
    crate::terminal::write_end_frame(terminal.backend_mut())?;
    Ok(())
}

/// Asks the amux that took this one's place for its version, which means
/// running it.
fn newer_version(update: &SelfUpdate) -> impl FnOnce() -> String + Send + 'static {
    let mut asks = std::process::Command::new(update.binary());
    asks.arg("--version")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    move || {
        let said = asks.output().ok();
        said.and_then(|out| String::from_utf8(out.stdout).ok())
            .and_then(|words| words.split_whitespace().last().map(str::to_owned))
            .unwrap_or_else(|| "a newer amux".to_owned())
    }
}

//! The terminal client, in this process, drawing to a terminal of a fixed
//! size, run the way its event loop runs it (`tui::run`): wait for a key,
//! the core to have something new, or the next tick; handle it; draw once.
//! Each pass is timed whole, as the loop's thread is busy for it, and what
//! it drew is kept as text so a benchmark can tell what the screen shows
//! without knowing how the client builds it.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use app_core::Act;
use app_term::{Go, TermConfig, TermIntent};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::{Terminal, TerminalOptions, Viewport};
use tui::{Client, ColorMode, Host, Theme};

/// The terminal measured: a common size for a person's window.
pub const WIDTH: u16 = 120;
pub const HEIGHT: u16 = 40;

/// How long something moving on screen waits to be drawn again, as the
/// client's loop waits.
const TICK: Duration = Duration::from_secs(1);

/// One pass of the loop.
#[derive(Clone, Copy, Debug)]
pub struct Pass {
    pub start: Instant,
    pub busy: Duration,
    /// How much of that the thread ran for.
    pub ran: Duration,
}

/// Times a pass.
struct Timer {
    start: Instant,
    ran: Duration,
}

impl Timer {
    fn start() -> Timer {
        Timer {
            start: Instant::now(),
            ran: os::system::thread_time().unwrap_or_default(),
        }
    }

    fn pass(&self) -> Pass {
        let ran = os::system::thread_time().unwrap_or_default();
        Pass {
            start: self.start,
            busy: self.start.elapsed(),
            ran: ran.saturating_sub(self.ran),
        }
    }
}

pub struct Screen {
    pub client: Client,
    terminal: Terminal<CrosstermBackend<Sink>>,
    pub passes: Vec<Pass>,
    rows: Vec<String>,
    /// Bytes the client wrote to its terminal.
    written: Arc<AtomicU64>,
    /// How to open each agent the list has shown, by its id: the list is
    /// not on screen in a chat, and opening one from another is a
    /// benchmark of its own.
    opens: HashMap<Vec<u8>, Act>,
}

impl Screen {
    /// The terminal client of the installation behind its front door
    /// `door`, with its first frame drawn. Its profile's calls ride
    /// `socket`, so a proxy there sees them all.
    pub async fn connect(door: &Path, socket: &Path) -> Result<Screen> {
        let profile = client::Client::connect(socket, client::Surface::Terminal).await?;
        let installation = client::Installation::connect(door, client::Surface::Terminal)
            .await?
            .opening(move |_| Ok(profile.clone()));
        let term = TermConfig {
            manner: app_term::manner(Some("/".to_owned())),
            ..TermConfig::default()
        };
        let kept = tempfile::tempdir()?.keep();
        let mut client = Client::start(
            installation,
            term,
            Theme::dark(ColorMode::TrueColor),
            Host::new(kept, false),
        )?;
        client.input(Event::Resize(WIDTH, HEIGHT));
        let written = Arc::new(AtomicU64::new(0));
        let terminal = Terminal::with_options(
            CrosstermBackend::new(Sink(written.clone())),
            TerminalOptions {
                viewport: Viewport::Fixed(Rect::new(0, 0, WIDTH, HEIGHT)),
            },
        )?;
        let mut screen = Screen {
            client,
            terminal,
            passes: Vec::new(),
            rows: Vec::new(),
            written,
            opens: HashMap::new(),
        };
        screen.step(|_| {});
        Ok(screen)
    }

    /// One pass: `act` on the client, then one frame, timed together.
    pub fn step(&mut self, act: impl FnOnce(&mut Client)) {
        let timer = Timer::start();
        act(&mut self.client);
        self.draw(&timer);
    }

    /// Draws one frame, which ends the pass `timer` times.
    fn draw(&mut self, timer: &Timer) {
        let client = &mut self.client;
        let drawn = self
            .terminal
            .draw(|frame| client.draw(frame))
            .expect("drawing to memory");
        let buffer = drawn.buffer;
        let width = usize::from(buffer.area.width.max(1));
        self.rows = buffer
            .content
            .chunks(width)
            .map(|row| row.iter().map(|cell| cell.symbol()).collect())
            .collect();
        self.passes.push(timer.pass());
        for row in self.client.face.screen.agents.iter() {
            if let Some(open) = row.menu.open.ready() {
                let id = row.row.card.agent.agent.clone();
                self.opens.entry(id).or_insert_with(|| open.clone());
            }
        }
    }

    /// Waits for what the loop wakes for, then takes one pass; false if
    /// nothing came before `deadline`.
    pub async fn next(&mut self, deadline: Instant) -> bool {
        let ticks = self.client.moving();
        let client = &mut self.client;
        let changed = tokio::select! {
            () = client.changed() => true,
            () = tokio::time::sleep(TICK), if ticks => false,
            () = tokio::time::sleep_until(deadline.into()) => return false,
        };
        let timer = Timer::start();
        match self.client.take() || !changed {
            true => self.draw(&timer),
            // Nothing to draw, but the thread was busy.
            false => self.passes.push(timer.pass()),
        }
        true
    }

    /// Runs the loop until `done` holds of the screen, and answers when the
    /// pass that made it hold ended.
    pub async fn until(
        &mut self,
        what: &str,
        patience: Duration,
        done: impl Fn(&Screen) -> bool,
    ) -> Result<Instant> {
        let deadline = Instant::now() + patience;
        loop {
            if done(self) {
                return Ok(self.last_end());
            }
            if !self.next(deadline).await {
                bail!(
                    "waited {patience:?} for {what}; the screen shows:\n{}",
                    self.rows.join("\n")
                );
            }
        }
    }

    /// Runs the loop until `count` (bytes on a socket) has not moved for
    /// `quiet`, or for `cap` at most.
    pub async fn settle(&mut self, count: impl Fn() -> u64, quiet: Duration, cap: Duration) {
        let end = Instant::now() + cap;
        let mut last = count();
        let mut since = Instant::now();
        while Instant::now() < end {
            let deadline = (since + quiet).min(end);
            self.next(deadline).await;
            let now = count();
            if now != last {
                last = now;
                since = Instant::now();
            } else if since.elapsed() >= quiet {
                return;
            }
        }
    }

    /// Runs the event loop for `duration` with nothing arriving, to measure
    /// idle redraws and CPU.
    pub async fn run_for(&mut self, duration: Duration) {
        let deadline = Instant::now() + duration;
        while self.next(deadline).await {}
    }

    /// Opens a chat as a click on its home row does, from wherever the
    /// client is.
    pub fn open(&mut self, agent: &[u8]) {
        let open = self.opens.get(agent).cloned();
        self.step(|client| {
            if let Some(act) = open {
                client.send(TermIntent::Act(act));
            }
        });
    }

    /// Back to the fleet.
    pub fn home(&mut self) {
        self.step(|client| client.send(TermIntent::Go(Go::Home)));
    }

    pub fn press(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.step(|client| client.input(Event::Key(KeyEvent::new(code, modifiers))));
    }

    /// A click at a cell: press and release, delivered in one pass as a
    /// terminal reports them together.
    pub fn click(&mut self, column: u16, row: u16) {
        let mouse = |kind| {
            Event::Mouse(MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::NONE,
            })
        };
        self.step(|client| {
            client.input(mouse(MouseEventKind::Down(MouseButton::Left)));
            client.input(mouse(MouseEventKind::Up(MouseButton::Left)));
        });
    }

    pub fn lists(&self, agent: &[u8]) -> bool {
        let rows = &self.client.face.screen.agents;
        rows.iter().any(|row| row.row.card.agent.agent == agent)
    }

    pub fn shows(&self, words: &str) -> bool {
        self.rows.iter().any(|row| row.contains(words))
    }

    pub fn rows(&self) -> &[String] {
        &self.rows
    }

    pub fn last_end(&self) -> Instant {
        self.passes
            .last()
            .map_or_else(Instant::now, |pass| pass.start + pass.busy)
    }

    pub fn passes_since(&self, from: Instant) -> impl Iterator<Item = &Pass> {
        self.passes.iter().filter(move |pass| pass.start >= from)
    }

    /// Writes what the screen shows to `<label>.txt` in the folder
    /// `CHAT_BENCH_SCREENS` names, when it names one: for checking a run
    /// measured what it says.
    pub fn keep(&self, label: &str) {
        if let Some(dir) = std::env::var_os("CHAT_BENCH_SCREENS") {
            let dir = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join(format!("{label}.txt")), self.rows.join("\n"));
        }
    }

    pub fn written(&self) -> u64 {
        self.written.load(Ordering::Relaxed)
    }
}

/// The terminal: escape codes counted and dropped.
struct Sink(Arc<AtomicU64>);

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.fetch_add(bytes.len() as u64, Ordering::Relaxed);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

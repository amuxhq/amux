//! The terminal client, in this process, drawing to a terminal of a fixed
//! size, run the way its event loop runs it (`tui::run`): wait for a key,
//! a driver's change, a finished task or the next tick; handle it; draw
//! once. Each pass is timed whole, as the loop's thread is busy for it, and
//! what it drew is kept as text so a benchmark can tell what the screen
//! shows without knowing how the client builds it.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::Rect;
use ratatui::{Terminal, TerminalOptions, Viewport};
use tokio::sync::watch;
use tui::{ColorMode, Theme, TuiConfig};

/// The terminal measured: a common size for a person's window.
pub const WIDTH: u16 = 120;
pub const HEIGHT: u16 = 40;

/// One pass of the loop.
#[derive(Clone, Copy, Debug)]
pub struct Pass {
    pub start: Instant,
    pub busy: Duration,
}

/// What a pass woke for.
enum Wake {
    Fleet,
    FleetGone,
    Chat,
    Event(Box<tui::app::AppEvent>),
    Tick,
}

pub struct Screen {
    pub app: tui::App,
    terminal: Terminal<CrosstermBackend<Sink>>,
    fleet_changed: Option<watch::Receiver<()>>,
    chat: Option<(Vec<u8>, watch::Receiver<()>)>,
    pub passes: Vec<Pass>,
    rows: Vec<String>,
    /// Bytes the client wrote to its terminal.
    written: Arc<AtomicU64>,
}

impl Screen {
    /// The terminal client of the profile behind `socket`, on host
    /// `local_host`, with its first frame drawn.
    pub async fn connect(socket: &Path, local_host: Vec<u8>) -> Result<Screen> {
        let client = client::Client::connect(socket, client::Surface::Terminal).await?;
        let fleet = ui_runtime::Fleet::connect(client.clone(), client::SystemClock).await?;
        let config = TuiConfig {
            working_dir: "/".into(),
            leader: 'a',
            theme: Theme::dark(ColorMode::TrueColor),
            initial_chat: None,
            version: String::new(),
            local_host,
            layout: None,
            system_clipboard: false,
            self_update: None,
        };
        let app = tui::App::new(client, fleet, config);
        let fleet_changed = Some(app.fleet.changed());
        let written = Arc::new(AtomicU64::new(0));
        let terminal = Terminal::with_options(
            CrosstermBackend::new(Sink(written.clone())),
            TerminalOptions {
                viewport: Viewport::Fixed(Rect::new(0, 0, WIDTH, HEIGHT)),
            },
        )?;
        let mut screen = Screen {
            app,
            terminal,
            fleet_changed,
            chat: None,
            passes: Vec::new(),
            rows: Vec::new(),
            written,
        };
        // As the loop starts: a first chat whose row arrived already opens
        // from what is there.
        screen.step(|app| app.fleet_changed());
        Ok(screen)
    }

    /// One pass: `act` on the client, then its housekeeping and one frame,
    /// timed together.
    pub fn step(&mut self, act: impl FnOnce(&mut tui::App)) {
        let start = Instant::now();
        act(&mut self.app);
        self.app.housekeep();
        let open = self
            .app
            .chat
            .as_ref()
            .map(|chat| chat.view.agent_id.clone());
        if self.chat.as_ref().map(|(id, _)| id) != open.as_ref() {
            self.chat = self
                .app
                .chat
                .as_ref()
                .map(|open| (open.view.agent_id.clone(), open.session.changed()));
        }
        let app = &mut self.app;
        let drawn = self
            .terminal
            .draw(|frame| app.draw(frame))
            .expect("drawing to memory");
        let buffer = drawn.buffer;
        let width = usize::from(buffer.area.width.max(1));
        self.rows = buffer
            .content
            .chunks(width)
            .map(|row| row.iter().map(|cell| cell.symbol()).collect())
            .collect();
        self.app.fetch_thumbnails();
        self.passes.push(Pass {
            start,
            busy: start.elapsed(),
        });
    }

    /// Waits for what the loop wakes for, then takes one pass; false if
    /// nothing came before `deadline`.
    pub async fn next(&mut self, deadline: Instant) -> bool {
        let tick = self.app.next_tick();
        let fleet = &mut self.fleet_changed;
        let chat = &mut self.chat;
        let receiver = &mut self.app.receiver;
        let wake = tokio::select! {
            changed = async {
                match fleet.as_mut() {
                    Some(fleet) => fleet.changed().await,
                    None => std::future::pending().await,
                }
            } => if changed.is_ok() { Wake::Fleet } else { Wake::FleetGone },
            _ = async {
                match chat.as_mut() {
                    Some((_, changed)) => { let _ = changed.changed().await; }
                    None => std::future::pending::<()>().await,
                }
            } => Wake::Chat,
            Some(event) = receiver.recv() => Wake::Event(Box::new(event)),
            _ = async {
                match tick {
                    Some(at) => tokio::time::sleep_until(at.into()).await,
                    None => std::future::pending::<()>().await,
                }
            } => Wake::Tick,
            _ = tokio::time::sleep_until(deadline.into()) => return false,
        };
        if matches!(wake, Wake::FleetGone) {
            self.fleet_changed = None;
        }
        self.step(|app| match wake {
            Wake::Fleet => app.fleet_changed(),
            Wake::Event(event) => {
                app.event(*event);
            }
            Wake::Tick => {
                app.tick();
            }
            Wake::FleetGone | Wake::Chat => {}
        });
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

    /// Runs the loop until `count` has not moved for `quiet`, or for `cap`
    /// at most.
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

    /// Opens a chat as Enter on its home row does.
    pub fn open(&mut self, agent: &[u8]) {
        let agent = agent.to_vec();
        self.step(|app| {
            app.config.initial_chat = Some(agent);
            app.fleet_changed();
        });
    }

    /// Back to the fleet.
    pub fn home(&mut self) {
        self.step(|app| app.close_chat());
    }

    pub fn press(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.step(|app| {
            app.input(Event::Key(KeyEvent::new(code, modifiers)));
        });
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
        self.step(|app| {
            app.input(mouse(MouseEventKind::Down(MouseButton::Left)));
            app.input(mouse(MouseEventKind::Up(MouseButton::Left)));
        });
    }

    pub fn lists(&self, agent: &[u8]) -> bool {
        self.app.fleet.state().find(agent).is_some()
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

    /// The longest pass since `from`: the longest the loop's thread was
    /// busy at a stretch, so the longest a key could wait.
    pub fn stretch_since(&self, from: Instant) -> Duration {
        self.passes_since(from)
            .map(|pass| pass.busy)
            .max()
            .unwrap_or_default()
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

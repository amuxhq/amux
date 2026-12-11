//! The terminal's loop: the shell's output into the emulator, frames out to
//! each view at the pace it acks, input from any view into the shell, and
//! the daemon's control connection.
//!
//! Everything runs on one task, which owns the emulator (libghostty-vt's
//! handles are single-threaded). Each connection has a reader task, which
//! turns its messages into [`Input`]s, and a writer task, which the loop
//! feeds through a channel and which closes the connection when the loop
//! drops its sender.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent_dir::local_socket::{Closer, LocalListener, LocalStream};
use agent_dir::{read_message, write_message};
use ghostty_vt::{
    Event, Key, KeyPress, MarkId, Mods, MouseAction, MouseButton, MouseEvent, Screen, Terminal,
};
use prost::Message;
use tokio::io::{ReadHalf, WriteHalf};
use tokio::sync::mpsc;
use tokio::time::Instant;
use wire::experimental::{
    TerminalCapture, TerminalCaptureRequest, TerminalClientMessage, TerminalCommandMark,
    TerminalConnect, TerminalControlAnswer, TerminalControlEvent, TerminalControlRequest,
    TerminalCursor, TerminalCursorShape, TerminalExited, TerminalFetchRows, TerminalFrame,
    TerminalHostMessage, TerminalInput, TerminalKey, TerminalKeyCode, TerminalModes, TerminalMouse,
    TerminalMouseAction, TerminalMouseButton, TerminalOpen, TerminalOutputRows, TerminalPoint,
    TerminalRow, TerminalRowRange, TerminalRows, TerminalSize, TerminalSpec, TerminalState,
    TerminalStyle, TerminalSummary, TerminalViewState, terminal_capture_request,
    terminal_client_message, terminal_connect, terminal_control_event, terminal_control_request,
    terminal_host_message, terminal_input,
};

use crate::commands::Commands;
use crate::grid::{self, Styles};
use crate::pty::{ExitCode, Pty};
use crate::{shell, theme};

/// How the loop paces itself. Tests shorten them.
#[derive(Debug, Clone)]
pub struct Timing {
    /// The least time between two frames to one view.
    pub frame: Duration,
    /// How long a new size waits for the next before the terminal takes it:
    /// each resize reflows the history and tells the program.
    pub resize: Duration,
    /// The least time between two summaries to the daemon.
    pub summary: Duration,
    /// How often a shell without integration is checked for being at its
    /// prompt.
    pub poll: Duration,
    /// How long a program may hold frames back (synchronized output).
    pub hold: Duration,
    /// How long after the shell exits its last output may still arrive.
    pub linger: Duration,
    /// How long after a hang-up the shell is killed.
    pub kill: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            frame: Duration::from_millis(16),
            resize: Duration::from_millis(60),
            summary: Duration::from_millis(250),
            poll: Duration::from_secs(1),
            hold: Duration::from_secs(1),
            linger: Duration::from_millis(300),
            kill: Duration::from_secs(3),
        }
    }
}

/// How a terminal runs beyond its spec.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub timing: Timing,
    /// Set in the shell's environment, after amux's own.
    pub env: Vec<(String, String)>,
}

const DEFAULT_SIZE: (u16, u16) = (80, 24);
const DEFAULT_SCROLLBACK: usize = 10_000;
/// Rows a view may fetch at once.
const MAX_FETCH: u32 = 1_000;
/// Rows of output a capture's card shows.
const CARD_ROWS: usize = 8;

enum Input {
    Exited(ExitCode),
    Control(u64, mpsc::UnboundedSender<TerminalControlEvent>),
    ControlRequest(TerminalControlRequest),
    ControlClosed(u64),
    ViewOpened(
        u64,
        Box<TerminalOpen>,
        mpsc::UnboundedSender<TerminalHostMessage>,
    ),
    View(u64, TerminalClientMessage),
    ViewClosed(u64),
}

struct View {
    id: u64,
    device: String,
    size: (u16, u16),
    dark: bool,
    tx: mpsc::UnboundedSender<TerminalHostMessage>,
    styles: Styles,
    /// The hash of each screen row as the view last got it.
    rows: Vec<u64>,
    full: bool,
    /// The screen version of the last frame sent.
    sent: u64,
    /// The view's standing among the views changed since its last frame.
    stale: bool,
    unacked: Option<u64>,
    number: u64,
    next_at: Instant,
}

/// The screen as of one version, with what every frame of it shares.
struct Snapshot {
    version: u64,
    screen: Screen,
    marks: Vec<Option<TerminalCommandMark>>,
    hashes: Vec<u64>,
    scrollback: u64,
    title: String,
    cwd: String,
    modes: TerminalModes,
    input_start: Option<TerminalPoint>,
    last_line: String,
}

struct Host {
    id: String,
    root: PathBuf,
    shell: String,
    timing: Timing,
    term: Terminal,
    pty: Pty,
    commands: Commands,
    /// In stack order: the last is the top, whose size the terminal has.
    views: Vec<View>,
    control: Option<(u64, mpsc::UnboundedSender<TerminalControlEvent>)>,
    version: u64,
    snapshot: Option<Snapshot>,
    generation: u64,
    /// Tracks history row 0: when it moves, history rows have shifted.
    anchor: Option<MarkId>,
    size: (u16, u16),
    pending_size: Option<((u16, u16), Instant)>,
    dark: Option<bool>,
    held_since: Option<Instant>,
    name: Option<String>,
    used_at: SystemTime,
    summary_sent: Option<TerminalSummary>,
    summary_dirty: bool,
    summary_next: Instant,
    poll_next: Instant,
    /// What the last poll found, for a shell whose marks do not say.
    polled_at_prompt: Option<bool>,
    output_done: bool,
    shell_exit: Option<(ExitCode, Instant)>,
    kill_at: Option<Instant>,
}

/// Runs the terminal described by `spec` until its shell exits, serving
/// views and the daemon on `listener`. Answers the shell's exit status.
pub async fn run(
    dir: &Path,
    id: String,
    spec: TerminalSpec,
    listener: LocalListener,
    options: Options,
) -> io::Result<ExitCode> {
    let Options { timing, env } = options;
    let (inputs_tx, mut inputs) = mpsc::unbounded_channel();
    let (output_tx, mut output) = mpsc::channel(16);
    let size = spec
        .size
        .filter(|s| s.cols > 0 && s.rows > 0)
        .map_or(DEFAULT_SIZE, |s| (clamp(s.cols), clamp(s.rows)));
    let scrollback = if spec.scrollback_lines == 0 {
        DEFAULT_SCROLLBACK
    } else {
        spec.scrollback_lines as usize
    };
    let mut term = Terminal::new(size.0, size.1, scrollback).map_err(io::Error::other)?;
    term.set_colors(&theme::colors(true))
        .map_err(io::Error::other)?;
    let shell = if spec.shell.is_empty() {
        os::paths::interactive_shell()
            .to_string_lossy()
            .into_owned()
    } else {
        spec.shell.clone()
    };
    // A shell shows its folder as it was given it.
    let root = os::fs::plain(PathBuf::from(&spec.root));
    let (mut cmd, _) = shell::command(&shell, &root, &dir.join(agent_dir::terminal::SHELL))?;
    for (name, value) in env {
        cmd.env(name, value);
    }
    let exited = inputs_tx.clone();
    let pty = Pty::start(cmd, size.0, size.1, output_tx, move |code| {
        let _ = exited.send(Input::Exited(code));
    })?;
    tokio::spawn(accept(listener, inputs_tx));
    let now = Instant::now();
    let mut host = Host {
        id,
        root,
        shell,
        timing,
        term,
        pty,
        commands: Commands::default(),
        views: Vec::new(),
        control: None,
        version: 1,
        snapshot: None,
        generation: 1,
        anchor: None,
        size,
        pending_size: None,
        dark: None,
        held_since: None,
        name: None,
        used_at: SystemTime::now(),
        summary_sent: None,
        summary_dirty: true,
        summary_next: now,
        poll_next: now,
        polled_at_prompt: None,
        output_done: false,
        shell_exit: None,
        kill_at: None,
    };
    host.reanchor();
    loop {
        let wake = host.wake(Instant::now());
        tokio::select! {
            biased;
            input = inputs.recv() => match input {
                Some(input) => host.input(input),
                None => break,
            },
            bytes = output.recv(), if !host.output_done => match bytes {
                Some(bytes) => host.output(&bytes),
                None => host.output_done = true,
            },
            () = tokio::time::sleep_until(wake) => {}
        }
        // Take what else is ready before drawing, so a burst of output is one
        // frame rather than one per read.
        for _ in 0..64 {
            match output.try_recv() {
                Ok(bytes) => host.output(&bytes),
                Err(_) => break,
            }
        }
        if let Some(code) = host.tick(Instant::now()) {
            host.finish(code);
            // Give the writers a moment to deliver the last frames.
            tokio::time::sleep(Duration::from_millis(100)).await;
            return Ok(code);
        }
    }
    Ok(None)
}

fn clamp(n: u32) -> u16 {
    n.clamp(1, 1000) as u16
}

fn millis(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

async fn accept(mut listener: LocalListener, inputs: mpsc::UnboundedSender<Input>) {
    let mut next = 1u64;
    loop {
        let Ok(stream) = listener.accept().await else {
            continue;
        };
        tokio::spawn(serve(stream, next, inputs.clone()));
        next += 1;
    }
}

async fn serve(stream: LocalStream, id: u64, inputs: mpsc::UnboundedSender<Input>) {
    let closer = stream.closer();
    let (mut read, write) = tokio::io::split(stream);
    let first: Option<TerminalConnect> = read_message(&mut read).await.ok().flatten();
    match first.and_then(|c| c.of) {
        Some(terminal_connect::Of::Control(_)) => {
            let (tx, rx) = mpsc::unbounded_channel();
            tokio::spawn(write_all(rx, write, closer));
            if inputs.send(Input::Control(id, tx)).is_err() {
                return;
            }
            relay(&mut read, Input::ControlRequest, &inputs).await;
            let _ = inputs.send(Input::ControlClosed(id));
        }
        Some(terminal_connect::Of::View(open)) => {
            let (tx, rx) = mpsc::unbounded_channel();
            tokio::spawn(write_all(rx, write, closer));
            if inputs
                .send(Input::ViewOpened(id, Box::new(open), tx))
                .is_err()
            {
                return;
            }
            relay(&mut read, |m| Input::View(id, m), &inputs).await;
            let _ = inputs.send(Input::ViewClosed(id));
        }
        None => closer.close(),
    }
}

async fn relay<M: Message + Default>(
    read: &mut ReadHalf<LocalStream>,
    wrap: impl Fn(M) -> Input,
    inputs: &mpsc::UnboundedSender<Input>,
) {
    while let Ok(Some(message)) = read_message::<_, M>(read).await {
        if inputs.send(wrap(message)).is_err() {
            return;
        }
    }
}

async fn write_all<M: Message>(
    mut rx: mpsc::UnboundedReceiver<M>,
    mut write: WriteHalf<LocalStream>,
    closer: Closer,
) {
    while let Some(message) = rx.recv().await {
        if write_message(&mut write, &message).await.is_err() {
            break;
        }
    }
    closer.close();
}

impl Host {
    fn input(&mut self, input: Input) {
        match input {
            Input::Exited(code) => {
                tracing::info!(?code, "the shell exited");
                self.shell_exit = Some((code, Instant::now() + self.timing.linger));
                self.summary_dirty = true;
            }
            Input::Control(id, tx) => {
                // A new daemon replaces the old one's connection.
                self.control = Some((id, tx));
                self.summary_sent = None;
                self.summary_dirty = true;
                self.summary_next = Instant::now();
            }
            Input::ControlRequest(request) => self.control_request(request),
            Input::ControlClosed(id) => {
                if self.control.as_ref().is_some_and(|(c, _)| *c == id) {
                    self.control = None;
                }
            }
            Input::ViewOpened(id, open, tx) => self.open_view(id, *open, tx),
            Input::View(id, message) => self.view_message(id, message),
            Input::ViewClosed(id) => self.close_view(id),
        }
    }

    fn output(&mut self, bytes: &[u8]) {
        self.term.write(bytes);
        let replies = self.term.take_replies();
        self.pty.write(replies);
        let now = SystemTime::now();
        for event in self.term.take_events() {
            match event {
                Event::Prompt { prompt, mark, x } => {
                    let cwd = self.cwd();
                    self.commands.on(&mut self.term, prompt, mark, x, now, cwd);
                }
                Event::RenderHold(held) => {
                    self.held_since = held.then(Instant::now);
                }
            }
        }
        self.version += 1;
        self.summary_dirty = true;
        // A full-screen program has a screen of its own and no history: the
        // history it covers is looked at again once it leaves.
        if !self.term.alt_screen() && self.anchor.and_then(|a| self.term.mark_row(a)) != Some(0) {
            self.reanchor();
            self.generation += 1;
        }
    }

    /// Marks history row 0 afresh; nothing under a full-screen program,
    /// whose own first row says nothing of the history.
    fn reanchor(&mut self) {
        if let Some(old) = self.anchor.take() {
            self.term.unmark(old);
        }
        if !self.term.alt_screen() {
            self.anchor = self.term.mark_history_row(0).ok();
        }
    }

    // ---- views -------------------------------------------------------------

    fn open_view(
        &mut self,
        id: u64,
        open: TerminalOpen,
        tx: mpsc::UnboundedSender<TerminalHostMessage>,
    ) {
        let size = open
            .size
            .filter(|s| s.cols > 0 && s.rows > 0)
            .map_or(self.size, |s| (clamp(s.cols), clamp(s.rows)));
        let dark = open.appearance != wire::experimental::TerminalAppearance::Light as i32;
        tracing::info!(id, device = %open.device, ?size, "a view opened");
        self.views.push(View {
            id,
            device: open.device,
            size,
            dark,
            tx,
            styles: Styles::default(),
            rows: Vec::new(),
            full: true,
            sent: 0,
            stale: true,
            unacked: None,
            number: 0,
            next_at: Instant::now(),
        });
        self.used_at = SystemTime::now();
        self.stack_changed();
    }

    fn close_view(&mut self, id: u64) {
        let Some(index) = self.views.iter().position(|v| v.id == id) else {
            return;
        };
        tracing::info!(id, "a view left");
        let was_top = index + 1 == self.views.len();
        self.views.remove(index);
        if was_top {
            self.stack_changed();
        } else {
            for view in &mut self.views {
                view.stale = true;
            }
            self.summary_dirty = true;
        }
    }

    /// Moves a view to the top: the terminal takes its size and appearance.
    fn raise(&mut self, id: u64) {
        let Some(index) = self.views.iter().position(|v| v.id == id) else {
            return;
        };
        self.used_at = SystemTime::now();
        self.summary_dirty = true;
        if index + 1 != self.views.len() {
            let view = self.views.remove(index);
            self.views.push(view);
            self.stack_changed();
        }
    }

    fn stack_changed(&mut self) {
        for view in &mut self.views {
            view.stale = true;
        }
        self.summary_dirty = true;
        let Some(top) = self.views.last() else {
            return;
        };
        let (size, dark) = (top.size, top.dark);
        self.want_size(size);
        self.set_dark(dark);
    }

    fn want_size(&mut self, size: (u16, u16)) {
        if size == self.size {
            self.pending_size = None;
        } else {
            self.pending_size = Some((size, Instant::now() + self.timing.resize));
        }
    }

    fn set_dark(&mut self, dark: bool) {
        if self.dark == Some(dark) {
            return;
        }
        self.dark = Some(dark);
        if let Err(error) = self.term.set_colors(&theme::colors(dark)) {
            tracing::warn!(%error, "setting the terminal's colours");
        }
        match self.term.set_dark(dark) {
            Ok(report) => self.pty.write(report),
            Err(error) => tracing::warn!(%error, "reporting the colour scheme"),
        }
    }

    fn apply_size(&mut self, (cols, rows): (u16, u16)) {
        self.pending_size = None;
        if (cols, rows) == self.size {
            return;
        }
        if let Err(error) = self.term.resize(cols, rows) {
            tracing::warn!(%error, "resizing the emulator");
            return;
        }
        self.pty.resize(cols, rows);
        self.size = (cols, rows);
        self.generation += 1;
        self.version += 1;
        self.reanchor();
        for view in &mut self.views {
            view.full = true;
        }
        self.summary_dirty = true;
    }

    fn view_message(&mut self, id: u64, message: TerminalClientMessage) {
        use terminal_client_message::Of;
        let Some(of) = message.of else { return };
        match of {
            Of::Open(_) => {}
            Of::Ack(number) => {
                if let Some(view) = self.view(id)
                    && view.unacked == Some(number)
                {
                    view.unacked = None;
                }
            }
            // A view left alone does not take the size from the one gone to,
            // and only the view that has it speaks for the keyboard.
            Of::Input(TerminalInput {
                of: Some(terminal_input::Of::Focus(false)),
            }) => {
                if self.views.last().is_some_and(|v| v.id == id) {
                    self.pty
                        .write(self.term.encode_focus(false).unwrap_or_default());
                }
            }
            Of::Input(input) => {
                self.raise(id);
                // The program reads the keys at the size of the view they
                // were typed in, so a pending size is taken first.
                if let Some((size, _)) = self.pending_size {
                    self.apply_size(size);
                }
                self.input_to_shell(input);
            }
            Of::Resize(size) => {
                let size = (clamp(size.cols), clamp(size.rows));
                let top = self.views.last().is_some_and(|v| v.id == id);
                if let Some(view) = self.view(id) {
                    view.size = size;
                }
                if top {
                    self.want_size(size);
                }
            }
            Of::Appearance(appearance) => {
                let dark = appearance != wire::experimental::TerminalAppearance::Light as i32;
                let top = self.views.last().is_some_and(|v| v.id == id);
                if let Some(view) = self.view(id) {
                    view.dark = dark;
                }
                if top {
                    self.set_dark(dark);
                }
            }
            Of::Raise(true) => self.raise(id),
            Of::Raise(false) => {}
            Of::Fetch(fetch) => self.fetch(id, fetch),
            Of::Output(row) => self.output_rows(id, row),
            Of::Close(true) => {
                let alone = self.views.len() == 1 && self.views[0].id == id;
                if alone && self.at_prompt() {
                    tracing::info!("the last view closed at the prompt: ending");
                    self.end();
                } else if let Some(index) = self.views.iter().position(|v| v.id == id) {
                    // Dropping its sender ends the call.
                    self.views.remove(index);
                    self.stack_changed();
                }
            }
            Of::Close(false) => {}
        }
    }

    fn view(&mut self, id: u64) -> Option<&mut View> {
        self.views.iter_mut().find(|v| v.id == id)
    }

    fn input_to_shell(&mut self, input: TerminalInput) {
        use terminal_input::Of;
        let bytes = match input.of {
            Some(Of::Key(key)) => self.encode_key(&key),
            Some(Of::Text(text)) => text.into_bytes(),
            Some(Of::Paste(text)) => self.term.encode_paste(&text).unwrap_or_default(),
            Some(Of::Mouse(mouse)) => self.encode_mouse(&mouse),
            Some(Of::Focus(gained)) => self.term.encode_focus(gained).unwrap_or_default(),
            None => Vec::new(),
        };
        self.pty.write(bytes);
    }

    fn encode_key(&mut self, key: &TerminalKey) -> Vec<u8> {
        let mods = Mods {
            shift: key.mods & 1 != 0,
            ctrl: key.mods & 2 != 0,
            alt: key.mods & 4 != 0,
            super_: key.mods & 8 != 0,
        };
        let code = TerminalKeyCode::try_from(key.code).unwrap_or(TerminalKeyCode::Unspecified);
        let (k, text) = match code {
            TerminalKeyCode::Character => {
                let Some(c) = key.text.chars().next() else {
                    return Vec::new();
                };
                let k = if c.is_ascii_alphabetic() {
                    Key::Letter(c)
                } else if c.is_ascii_digit() {
                    Key::Digit(c)
                } else if c == ' ' {
                    Key::Space
                } else {
                    Key::Other(0)
                };
                (k, key.text.as_str())
            }
            TerminalKeyCode::Enter => (Key::Enter, "\r"),
            TerminalKeyCode::Tab => (Key::Tab, "\t"),
            TerminalKeyCode::Backspace => (Key::Backspace, ""),
            TerminalKeyCode::Escape => (Key::Escape, ""),
            TerminalKeyCode::Up => (Key::Up, ""),
            TerminalKeyCode::Down => (Key::Down, ""),
            TerminalKeyCode::Left => (Key::Left, ""),
            TerminalKeyCode::Right => (Key::Right, ""),
            TerminalKeyCode::Home => (Key::Home, ""),
            TerminalKeyCode::End => (Key::End, ""),
            TerminalKeyCode::PageUp => (Key::PageUp, ""),
            TerminalKeyCode::PageDown => (Key::PageDown, ""),
            TerminalKeyCode::Delete => (Key::Delete, ""),
            TerminalKeyCode::Insert => (Key::Insert, ""),
            TerminalKeyCode::Unspecified => return Vec::new(),
            f => (
                Key::F((f as i32 - TerminalKeyCode::F1 as i32 + 1) as u8),
                "",
            ),
        };
        let encoded = self
            .term
            .encode_key(&KeyPress { key: k, mods, text })
            .unwrap_or_default();
        if encoded.is_empty() && code == TerminalKeyCode::Character && !mods.ctrl && !mods.alt {
            return key.text.clone().into_bytes();
        }
        encoded
    }

    fn encode_mouse(&mut self, mouse: &TerminalMouse) -> Vec<u8> {
        let action = match TerminalMouseAction::try_from(mouse.action) {
            Ok(TerminalMouseAction::Press) => MouseAction::Press,
            Ok(TerminalMouseAction::Release) => MouseAction::Release,
            Ok(TerminalMouseAction::Motion) => MouseAction::Motion,
            _ => return Vec::new(),
        };
        let button = match TerminalMouseButton::try_from(mouse.button) {
            Ok(TerminalMouseButton::Left) => Some(MouseButton::Left),
            Ok(TerminalMouseButton::Middle) => Some(MouseButton::Middle),
            Ok(TerminalMouseButton::Right) => Some(MouseButton::Right),
            Ok(TerminalMouseButton::WheelUp) => Some(MouseButton::WheelUp),
            Ok(TerminalMouseButton::WheelDown) => Some(MouseButton::WheelDown),
            _ => None,
        };
        let event = MouseEvent {
            action,
            button,
            mods: Mods {
                shift: mouse.mods & 1 != 0,
                ctrl: mouse.mods & 2 != 0,
                alt: mouse.mods & 4 != 0,
                super_: mouse.mods & 8 != 0,
            },
            col: mouse.col.min(u32::from(u16::MAX)) as u16,
            row: mouse.row.min(u32::from(u16::MAX)) as u16,
        };
        self.term.encode_mouse(&event).unwrap_or_default()
    }

    fn fetch(&mut self, id: u64, fetch: TerminalFetchRows) {
        let marks: HashMap<u32, TerminalCommandMark> =
            self.commands.marks_by_row(&self.term).into_iter().collect();
        let count = fetch.count.min(MAX_FETCH);
        let mut rows = Vec::new();
        let mut decoded = Vec::new();
        for y in fetch.first..fetch.first.saturating_add(u64::from(count)) {
            let Ok(y32) = u32::try_from(y) else { break };
            let Some(row) = self.term.history_row(y32) else {
                break;
            };
            decoded.push((y, row, marks.get(&y32).cloned()));
        }
        let generation = self.generation;
        let Some(view) = self.view(id) else { return };
        let mut sent = Vec::new();
        for (y, row, mark) in &decoded {
            rows.push(grid::encode_row(
                *y,
                row,
                mark.clone(),
                &mut view.styles,
                &mut sent,
            ));
        }
        let message = terminal_host_message::Of::Rows(TerminalRows {
            generation,
            rows,
            styles: sent,
        });
        let _ = view.tx.send(TerminalHostMessage { of: Some(message) });
    }

    fn output_rows(&mut self, id: u64, row: u64) {
        let last_row = self.last_row();
        let rows = u32::try_from(row)
            .ok()
            .and_then(|row| self.commands.output_of(&self.term, row, last_row))
            .and_then(|(_, rows)| rows)
            .map(|(first, last)| TerminalRowRange {
                first: u64::from(first),
                last: u64::from(last),
            });
        let generation = self.generation;
        let Some(view) = self.view(id) else { return };
        let message = terminal_host_message::Of::Output(TerminalOutputRows {
            generation,
            row,
            rows,
        });
        let _ = view.tx.send(TerminalHostMessage { of: Some(message) });
    }

    fn last_row(&self) -> u32 {
        self.term.scrollback_rows() as u32 + u32::from(self.size.1) - 1
    }

    // ---- control -----------------------------------------------------------

    fn control_request(&mut self, request: TerminalControlRequest) {
        use terminal_control_request::Of;
        let mut answer = TerminalControlAnswer {
            id: request.id,
            ..Default::default()
        };
        match request.of {
            Some(Of::End(true)) => {
                self.end();
                answer.ended = true;
            }
            Some(Of::End(false)) | None => {}
            Some(Of::Rename(name)) => {
                let name = name.trim().to_string();
                self.name = (!name.is_empty()).then_some(name);
                self.summary_dirty = true;
            }
            Some(Of::Capture(capture)) => match self.capture(&capture) {
                Ok((text, card)) => {
                    answer.text = text;
                    answer.capture = Some(card);
                }
                Err(error) => answer.error = error,
            },
        }
        self.tell_control(terminal_control_event::Of::Answer(answer));
    }

    fn tell_control(&mut self, event: terminal_control_event::Of) {
        if let Some((_, tx)) = &self.control {
            let _ = tx.send(TerminalControlEvent { of: Some(event) });
        }
    }

    /// Hangs up on the shell; it is killed if it has not exited when the
    /// time runs out. Its exit ends the terminal.
    fn end(&mut self) {
        if self.kill_at.is_none() {
            self.pty.end();
            self.kill_at = Some(Instant::now() + self.timing.kill);
        }
    }

    fn capture(
        &mut self,
        request: &TerminalCaptureRequest,
    ) -> Result<(String, TerminalCapture), String> {
        use terminal_capture_request::What;
        let scrollback = self.term.scrollback_rows() as u32;
        let last_row = self.last_row();
        let cwd = self.cwd();
        let (header, card, rows) = match &request.what {
            Some(What::CommandRow(row)) => {
                let row = u32::try_from(*row).map_err(|_| "no such row".to_string())?;
                let (command, rows) = self
                    .commands
                    .output_of(&self.term, row, last_row)
                    .ok_or_else(|| "no command starts on that row".to_string())?;
                let mut status = Vec::new();
                if !command.cwd.is_empty() {
                    status.push(format!("in {}", command.cwd));
                }
                match (command.exit_code, command.duration_ms()) {
                    (Some(code), Some(ms)) => {
                        status.push(format!("exit {code} after {}", duration(ms)))
                    }
                    (Some(code), None) => status.push(format!("exit {code}")),
                    (None, _) if command.ended.is_none() => {
                        status.push("still running".to_string())
                    }
                    (None, _) => {}
                }
                let header = if status.is_empty() {
                    format!("$ {}\n", command.line)
                } else {
                    format!("$ {}   ({})\n", command.line, status.join(", "))
                };
                let card = TerminalCapture {
                    command: command.line.clone(),
                    exit_code: command.exit_code,
                    duration_ms: command.duration_ms(),
                    cwd: if command.cwd.is_empty() {
                        cwd
                    } else {
                        command.cwd.clone()
                    },
                    tail: Vec::new(),
                    styles: Vec::new(),
                };
                (header, card, rows)
            }
            Some(What::Rows(range)) => {
                let first = u32::try_from(range.first).map_err(|_| "no such row".to_string())?;
                let last = u32::try_from(range.last)
                    .map_err(|_| "no such row".to_string())?
                    .min(last_row);
                let card = TerminalCapture {
                    cwd,
                    ..Default::default()
                };
                (
                    String::new(),
                    card,
                    (first <= last).then_some((first, last)),
                )
            }
            Some(What::Screen(_)) | None => {
                let card = TerminalCapture {
                    cwd,
                    ..Default::default()
                };
                (String::new(), card, Some((scrollback, last_row)))
            }
        };
        let mut card = card;
        let body = match rows {
            Some((first, last)) => {
                (card.tail, card.styles) = self.tail(first, last);
                self.term
                    .text_between(first, last)
                    .map_err(|e| e.to_string())?
            }
            None => String::new(),
        };
        let body = body.trim_end_matches(['\n', ' ']);
        Ok((format!("{header}{body}"), card))
    }

    /// The last rows with text of `first..=last`, styled, for a card.
    fn tail(&self, first: u32, last: u32) -> (Vec<TerminalRow>, Vec<TerminalStyle>) {
        let mut styles = Styles::default();
        let mut sent = Vec::new();
        let mut rows = Vec::new();
        let mut y = last;
        while rows.len() < CARD_ROWS && y >= first {
            if let Some(row) = self.term.history_row(y)
                && !row.trimmed().is_empty()
            {
                rows.push((y, row));
            }
            if y == 0 {
                break;
            }
            y -= 1;
        }
        rows.reverse();
        let rows = rows
            .iter()
            .enumerate()
            .map(|(i, (_, row))| grid::encode_row(i as u64, row, None, &mut styles, &mut sent))
            .collect();
        (rows, sent)
    }

    // ---- state -------------------------------------------------------------

    fn at_prompt(&self) -> bool {
        // A shell that marks its prompts but not its commands' starts (bash
        // before 4.4) never says a command runs: ask the terminal then too.
        // One that has run nothing yet looks the same, and Windows cannot be
        // asked, so there its prompt is believed.
        if self.commands.outputs {
            !self.commands.running
        } else {
            self.pty
                .shell_in_foreground()
                .unwrap_or(self.commands.integrated && !self.commands.running)
        }
    }

    /// The shell's folder: what it last reported (OSC 7), else where it
    /// started.
    fn cwd(&self) -> String {
        self.term
            .pwd()
            .and_then(|url| path_of_file_url(&url))
            .unwrap_or_else(|| self.root.display().to_string())
    }

    fn summary(&mut self) -> TerminalSummary {
        let state = if self.shell_exit.is_some() {
            TerminalState::Exited
        } else if self.at_prompt() {
            TerminalState::Prompt
        } else {
            TerminalState::Running
        };
        let last = self.commands.last();
        let running = self.commands.running;
        let command = last.map(|c| c.line.clone()).unwrap_or_default();
        let exit_code = if running {
            None
        } else {
            last.and_then(|c| c.exit_code)
        };
        let running_since_ms = if running {
            last.and_then(|c| c.started).map_or(0, millis)
        } else {
            0
        };
        let cwd = self.cwd();
        let name = match &self.name {
            Some(name) => name.clone(),
            None if state == TerminalState::Running && !command.is_empty() => command.clone(),
            None => folder_name(&cwd)
                .unwrap_or_else(|| folder_name(&self.shell).unwrap_or_else(|| self.shell.clone())),
        };
        let last_line = self
            .snapshot
            .as_ref()
            .map(|s| s.last_line.clone())
            .unwrap_or_default();
        TerminalSummary {
            id: self.id.clone(),
            name,
            named: self.name.is_some(),
            state: state as i32,
            command,
            exit_code,
            cwd,
            last_line,
            size: Some(TerminalSize {
                cols: u32::from(self.size.0),
                rows: u32::from(self.size.1),
            }),
            views: self.views.len() as u32,
            used_at_ms: millis(self.used_at),
            running_since_ms,
            integrated: self.commands.integrated,
        }
    }

    fn snapshot(&mut self) {
        if self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.version == self.version)
        {
            return;
        }
        let screen = match self.term.screen() {
            Ok(screen) => screen,
            Err(error) => {
                tracing::warn!(%error, "reading the screen");
                return;
            }
        };
        let scrollback = self.term.scrollback_rows() as u64;
        let marks_by_row: HashMap<u32, TerminalCommandMark> =
            self.commands.marks_by_row(&self.term).into_iter().collect();
        let marks: Vec<Option<TerminalCommandMark>> = (0..screen.rows.len())
            .map(|y| marks_by_row.get(&((scrollback + y as u64) as u32)).cloned())
            .collect();
        let hashes = screen
            .rows
            .iter()
            .zip(&marks)
            .map(|(row, mark)| grid::row_hash(row, mark.as_ref()))
            .collect();
        let input_start = self.commands.input_start(&self.term).and_then(|(row, x)| {
            let y = u64::from(row).checked_sub(scrollback)?;
            (y < screen.rows.len() as u64).then_some(TerminalPoint {
                x: u32::from(x),
                y: y as u32,
            })
        });
        // At a prompt, what was said last is above it.
        let said = self
            .commands
            .waiting_at(&self.term)
            .and_then(|row| u64::from(row).checked_sub(scrollback))
            .map_or(screen.rows.len(), |y| screen.rows.len().min(y as usize));
        let last_line = screen.rows[..said]
            .iter()
            .rev()
            .map(|row| row.trimmed())
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default();
        let password = screen.cursor.is_some_and(|c| c.password_input);
        self.snapshot = Some(Snapshot {
            version: self.version,
            marks,
            hashes,
            scrollback,
            title: self.term.title().unwrap_or_default(),
            cwd: self.cwd(),
            modes: TerminalModes {
                alt_screen: self.term.alt_screen(),
                mouse: self.term.mouse_tracking() != ghostty_vt::MouseTracking::None,
                password,
                bracketed_paste: self.term.bracketed_paste(),
            },
            input_start,
            last_line,
            screen,
        });
    }

    // ---- the clock -----------------------------------------------------------

    /// When the loop next has something to do with nothing arriving.
    fn wake(&self, now: Instant) -> Instant {
        let mut wake = now + Duration::from_secs(60);
        let mut at = |t: Instant| wake = wake.min(t.max(now));
        if let Some((_, t)) = self.pending_size {
            at(t);
        }
        if let Some((_, t)) = self.shell_exit {
            at(t);
        }
        if let Some(t) = self.kill_at {
            at(t);
        }
        if let Some(t) = self.held_since {
            at(t + self.timing.hold);
        }
        if self.control.is_some() && self.summary_dirty {
            at(self.summary_next);
        }
        if (self.control.is_some() || !self.views.is_empty()) && !self.commands.outputs {
            at(self.poll_next);
        }
        let held = self.held(now);
        for view in &self.views {
            if !held
                && view.unacked.is_none()
                && (view.sent != self.version || view.stale || view.full)
            {
                at(view.next_at);
            }
        }
        wake
    }

    fn held(&self, now: Instant) -> bool {
        self.held_since.is_some_and(|t| now < t + self.timing.hold)
    }

    /// Does what is due; answers the shell's exit once the terminal is done.
    fn tick(&mut self, now: Instant) -> Option<ExitCode> {
        if let Some((size, at)) = self.pending_size
            && now >= at
        {
            self.apply_size(size);
        }
        if let Some(at) = self.kill_at
            && now >= at
            && self.shell_exit.is_none()
        {
            tracing::warn!("the shell outlived its hang-up: killing it");
            self.pty.kill();
            self.kill_at = Some(now + self.timing.kill);
        }
        if let Some((code, at)) = self.shell_exit
            && (self.output_done || now >= at)
        {
            return Some(code);
        }
        if !self.commands.outputs && now >= self.poll_next {
            self.poll_next = now + self.timing.poll;
            self.summary_dirty = true;
            // Without marks nothing on the screen need change as a command
            // starts or ends, so what the poll finds is sent to the views
            // too.
            let at_prompt = self.at_prompt();
            if self.polled_at_prompt != Some(at_prompt) {
                self.polled_at_prompt = Some(at_prompt);
                for view in &mut self.views {
                    view.stale = true;
                }
            }
        }
        let held = self.held(now);
        if !held {
            // A program that died mid-update never ends its hold.
            self.held_since = None;
        }
        let due: Vec<usize> = self
            .views
            .iter()
            .enumerate()
            .filter(|(_, v)| {
                !held
                    && v.unacked.is_none()
                    && now >= v.next_at
                    && (v.sent != self.version || v.stale || v.full)
            })
            .map(|(i, _)| i)
            .collect();
        if !due.is_empty()
            || (self.control.is_some() && self.summary_dirty && now >= self.summary_next)
        {
            self.snapshot();
        }
        if !due.is_empty() {
            let summary = self.summary();
            for i in due {
                self.send_frame(i, &summary, now);
            }
        }
        if self.control.is_some() && self.summary_dirty && now >= self.summary_next {
            self.summary_dirty = false;
            let summary = self.summary();
            if self.summary_sent.as_ref() != Some(&summary) {
                self.summary_sent = Some(summary.clone());
                self.summary_next = now + self.timing.summary;
                self.tell_control(terminal_control_event::Of::Summary(summary));
            }
        }
        None
    }

    fn send_frame(&mut self, index: usize, summary: &TerminalSummary, now: Instant) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let top = self.views.last().map(|v| (v.id, v.device.clone()));
        let count = self.views.len() as u32;
        let size = self.size;
        let generation = self.generation;
        let frame_gap = self.timing.frame;
        let version = self.version;
        let view = &mut self.views[index];
        if view.styles.full() {
            view.full = true;
        }
        let full = view.full || view.rows.len() != snapshot.hashes.len();
        if full {
            // A full frame starts the view's styles afresh (the proto says so).
            view.styles.clear();
        }
        let mut styles = Vec::new();
        let mut rows = Vec::new();
        for (y, row) in snapshot.screen.rows.iter().enumerate() {
            if full || view.rows[y] != snapshot.hashes[y] {
                rows.push(grid::encode_row(
                    y as u64,
                    row,
                    snapshot.marks[y].clone(),
                    &mut view.styles,
                    &mut styles,
                ));
            }
        }
        view.rows = snapshot.hashes.clone();
        view.full = false;
        view.stale = false;
        view.sent = version;
        view.number += 1;
        view.unacked = Some(view.number);
        view.next_at = now + frame_gap;
        let sized_here = top.as_ref().is_some_and(|(id, _)| *id == view.id);
        let frame = TerminalFrame {
            number: view.number,
            size: Some(TerminalSize {
                cols: u32::from(size.0),
                rows: u32::from(size.1),
            }),
            full,
            rows,
            styles,
            cursor: snapshot.screen.cursor.map(|c| TerminalCursor {
                x: u32::from(c.x),
                y: u32::from(c.y),
                shape: match c.shape {
                    ghostty_vt::CursorShape::Bar => TerminalCursorShape::Bar,
                    ghostty_vt::CursorShape::Underline => TerminalCursorShape::Underline,
                    _ => TerminalCursorShape::Block,
                } as i32,
                blinking: c.blinking,
            }),
            title: snapshot.title.clone(),
            cwd: snapshot.cwd.clone(),
            modes: Some(snapshot.modes),
            scrollback: snapshot.scrollback,
            generation,
            view: Some(TerminalViewState {
                sized_here,
                sized_for: if sized_here {
                    String::new()
                } else {
                    top.map(|(_, d)| d).unwrap_or_default()
                },
                views: count,
            }),
            input_start: snapshot.input_start,
            summary: Some(summary.clone()),
        };
        let _ = view.tx.send(TerminalHostMessage {
            of: Some(terminal_host_message::Of::Frame(frame)),
        });
    }

    /// The shell has exited: a last frame and the exit to every view, the
    /// exit to the daemon, and every connection closed.
    fn finish(&mut self, code: ExitCode) {
        self.version += 1;
        self.snapshot();
        let summary = self.summary();
        let now = Instant::now();
        for i in 0..self.views.len() {
            self.views[i].unacked = None;
            self.send_frame(i, &summary, now);
        }
        let exited = TerminalExited { exit_code: code };
        for view in self.views.drain(..) {
            let _ = view.tx.send(TerminalHostMessage {
                of: Some(terminal_host_message::Of::Exited(exited)),
            });
        }
        self.tell_control(terminal_control_event::Of::Summary(summary));
        self.tell_control(terminal_control_event::Of::Exited(exited));
        self.control = None;
    }
}

/// The path a `file://host/path` URL names, decoded; on Windows a drive
/// path (`/C:/Users`) as Windows writes it.
pub fn path_of_file_url(url: &str) -> Option<String> {
    let rest = url.strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) =
                u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?, 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    let path = String::from_utf8_lossy(&out).into_owned();
    let drive = path.len() >= 3 && path.as_bytes()[0] == b'/' && path.as_bytes()[2] == b':';
    if drive {
        return Some(path[1..].replace('/', "\\"));
    }
    Some(path)
}

fn folder_name(path: &str) -> Option<String> {
    let name = path
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()?;
    (!name.is_empty()).then(|| name.to_string())
}

/// A duration as a person reads it: `850ms`, `12s`, `3m12s`, `1h04m`.
pub fn duration(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0 => format!("{ms}ms"),
        1..60 => format!("{s}s"),
        60..3600 => format!("{}m{:02}s", s / 60, s % 60),
        _ => format!("{}h{:02}m", s / 3600, (s % 3600) / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_file_urls_from_the_shell() {
        assert_eq!(
            path_of_file_url("file://mac/Users/me/my%20dir").as_deref(),
            Some("/Users/me/my dir")
        );
        assert_eq!(
            path_of_file_url("file://PC/C:/Users/me").as_deref(),
            Some("C:\\Users\\me")
        );
        assert_eq!(path_of_file_url("file:///tmp").as_deref(), Some("/tmp"));
        assert_eq!(path_of_file_url("http://x/y"), None);
    }

    #[test]
    fn writes_durations_for_people() {
        assert_eq!(duration(850), "850ms");
        assert_eq!(duration(12_400), "12s");
        assert_eq!(duration(192_000), "3m12s");
        assert_eq!(duration(3_840_000), "1h04m");
    }

    #[test]
    fn names_folders() {
        assert_eq!(folder_name("/Users/me/src/amux/").as_deref(), Some("amux"));
        assert_eq!(folder_name("C:\\src\\amux").as_deref(), Some("amux"));
        assert_eq!(folder_name("/"), None);
    }
}

//! One terminal as one function of its state and an input: the shell's
//! output into the emulator, frames out to each view at the pace it acks,
//! input from any view into the shell, and what the daemon asks of it.
//!
//! [`TerminalCore::step`] takes one [`In`] (bytes the shell printed, a view
//! opening, a message from it, the shell's exit) and appends the [`Out`]s it
//! wants done. The pseudo-terminal, the sockets and the clock are the
//! driver's, which the `terminal` crate is in the terminal's process; a test
//! is one too, with a shell made up of the bytes it feeds in.
//!
//! A driver does three things beyond carrying out each [`Out`]:
//!
//! - Steps [`In::Due`] when [`TerminalCore::wake_at`] has come. Frames and
//!   summaries go out only then, so a driver with more of the shell's output
//!   at hand steps that first, and a burst is one frame rather than one per
//!   read.
//! - Answers [`Out::AskForeground`] with [`In::Foreground`].
//! - Stops at [`Out::Ended`]: the terminal is over.

#![forbid(unsafe_code)]

mod commands;
pub mod grid;
#[cfg(test)]
mod tests;
mod theme;

use std::collections::HashMap;
use std::time::Duration;

use ghostty_vt::{
    Event, Key, KeyPress, MarkId, Mods, MouseAction, MouseButton, MouseEvent, Screen, Terminal,
};
use wire::{
    AttachTerminalRequest, AttachTerminalResponse, CaptureTerminalRequest, TerminalCapture,
    TerminalClosed, TerminalCommandMark, TerminalControlAnswer, TerminalControlEvent,
    TerminalControlRequest, TerminalCursor, TerminalCursorShape, TerminalExited, TerminalFetchRows,
    TerminalFrame, TerminalInput, TerminalKey, TerminalKeyCode, TerminalModes, TerminalMouse,
    TerminalMouseAction, TerminalMouseButton, TerminalOpen, TerminalOutputRows, TerminalPoint,
    TerminalRow, TerminalRowRange, TerminalRows, TerminalSize, TerminalSpec, TerminalState,
    TerminalStyle, TerminalSummary, TerminalViewState, attach_terminal_request,
    attach_terminal_response, capture_terminal_request, terminal_control_event,
    terminal_control_request, terminal_input,
};

use crate::commands::Commands;
use crate::grid::Styles;

/// How the terminal paces itself. Tests shorten them.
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

/// The time of a step. Two clocks, since neither does for both: pacing needs
/// one that never jumps, and a person is told when a command started by the
/// one on the wall, which goes on while the device sleeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    /// Milliseconds since any fixed moment, never going back.
    pub ms: u64,
    /// Milliseconds since the Unix epoch.
    pub unix_ms: u64,
}

/// One connection to the terminal, a view's or the daemon's, as the driver
/// numbers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ConnId(pub u64);

/// How the shell ended: its exit status, or none when a signal ended it.
pub type ExitCode = Option<i32>;

/// Everything that can happen to a terminal.
#[derive(Debug, Clone, PartialEq)]
pub enum In {
    ViewOpened(ConnId, TerminalOpen),
    FromView(ConnId, AttachTerminalRequest),
    /// A view's connection closed. Says nothing of why: a view closed on
    /// purpose says so first, in a message.
    ViewGone(ConnId),
    /// The daemon connected. A new daemon replaces the old one's connection.
    DaemonOpened(ConnId),
    FromDaemon(ConnId, TerminalControlRequest),
    DaemonGone(ConnId),
    /// What the shell and what it runs wrote to the pseudo-terminal.
    Bytes(Vec<u8>),
    /// The pseudo-terminal has no more to say.
    OutputEnded,
    /// The answer to [`Out::AskForeground`]: whether the shell itself has the
    /// pseudo-terminal, rather than a command it started. None where the
    /// system cannot say (Windows).
    Foreground(Option<bool>),
    /// The shell exited. Its last output may still arrive.
    Exited(ExitCode),
    /// The time [`TerminalCore::wake_at`] named has come. Early, or with
    /// nothing due, it does nothing.
    Due,
}

/// Everything a terminal wants done, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    ToView(ConnId, AttachTerminalResponse),
    ToDaemon(ConnId, TerminalControlEvent),
    /// Close this connection once what was sent on it is delivered; the core
    /// has let go of it.
    Close(ConnId),
    /// Type these into the pseudo-terminal.
    WritePty(Vec<u8>),
    Resize {
        cols: u16,
        rows: u16,
    },
    /// Say whether the shell has the pseudo-terminal, as [`In::Foreground`].
    /// What the core does with the answer it does in the step that brings it,
    /// so an answer should be as fresh as the driver can make it.
    AskForeground,
    /// Hang up on the shell, as closing a terminal window does.
    HangUp,
    /// Kill the shell and its process group: it outlived the hang-up.
    Kill,
    /// The shell has exited and every connection has been told. The terminal
    /// takes no more steps.
    Ended(ExitCode),
}

const DEFAULT_SIZE: (u16, u16) = (80, 24);
const DEFAULT_SCROLLBACK: usize = 10_000;
/// Rows a view may fetch at once.
const MAX_FETCH: u32 = 1_000;
/// Rows of output a capture's card shows.
const CARD_ROWS: usize = 8;

struct View {
    id: ConnId,
    device: String,
    size: (u16, u16),
    dark: bool,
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
    next_at: u64,
}

impl View {
    /// Whether the view lacks anything the next frame would bring it.
    fn behind(&self, version: u64) -> bool {
        self.sent != version || self.stale || self.full
    }
}

/// Who asked for the terminal to end if nobody uses it.
#[derive(Clone, Copy)]
enum Closer {
    /// A view the person closed, itself the one view that does not count.
    View(ConnId),
    /// The daemon, for a person with no view of it, by its request.
    Daemon(ConnId, u64),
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

/// The terminal. Its one entry point is [`TerminalCore::step`].
pub struct TerminalCore {
    /// The time of the step under way.
    now: Now,
    id: Vec<u8>,
    root: String,
    shell: String,
    timing: Timing,
    term: Terminal,
    commands: Commands,
    /// In stack order: the last is the top, whose size the terminal has.
    views: Vec<View>,
    daemon: Option<ConnId>,
    version: u64,
    snapshot: Option<Snapshot>,
    generation: u64,
    /// Tracks history row 0: when it moves, history rows have shifted.
    anchor: Option<MarkId>,
    size: (u16, u16),
    pending_size: Option<((u16, u16), u64)>,
    dark: Option<bool>,
    /// When a program held its frames back.
    held_since: Option<u64>,
    name: Option<String>,
    used_at_ms: u64,
    summary_sent: Option<TerminalSummary>,
    summary_dirty: bool,
    summary_next: u64,
    poll_next: u64,
    /// The last answer to [`Out::AskForeground`].
    foreground: Option<bool>,
    /// An answer is on its way.
    asked: bool,
    /// Closes waiting for that answer.
    closing: Vec<Closer>,
    /// What the last poll found, for a shell whose marks do not say.
    polled_at_prompt: Option<bool>,
    output_ended: bool,
    shell_exit: Option<(ExitCode, u64)>,
    kill_at: Option<u64>,
}

fn clamp(n: u32) -> u16 {
    n.clamp(1, 1000) as u16
}

/// A size asked for, if it is one.
fn size_of(size: Option<TerminalSize>) -> Option<(u16, u16)> {
    size.filter(|s| s.cols > 0 && s.rows > 0)
        .map(|s| (clamp(s.cols), clamp(s.rows)))
}

fn millis(wait: Duration) -> u64 {
    wait.as_millis() as u64
}

impl TerminalCore {
    /// The terminal `spec` describes, before its shell has said anything.
    /// `spec.shell` and `spec.root` are only names here: the driver starts
    /// the shell, on a pseudo-terminal of [`TerminalCore::size`].
    pub fn new(
        now: Now,
        id: Vec<u8>,
        spec: TerminalSpec,
        timing: Timing,
    ) -> ghostty_vt::Result<TerminalCore> {
        let size = size_of(spec.size).unwrap_or(DEFAULT_SIZE);
        let scrollback = if spec.scrollback_lines == 0 {
            DEFAULT_SCROLLBACK
        } else {
            spec.scrollback_lines as usize
        };
        let mut term = Terminal::new(size.0, size.1, scrollback)?;
        term.set_colors(&theme::colors(true))?;
        let mut core = TerminalCore {
            now,
            id,
            root: spec.root,
            shell: spec.shell,
            timing,
            term,
            commands: Commands::default(),
            views: Vec::new(),
            daemon: None,
            version: 1,
            snapshot: None,
            generation: 1,
            anchor: None,
            size,
            pending_size: None,
            dark: None,
            held_since: None,
            name: None,
            used_at_ms: now.unix_ms,
            summary_sent: None,
            summary_dirty: true,
            summary_next: now.ms,
            poll_next: now.ms,
            foreground: None,
            asked: false,
            closing: Vec::new(),
            polled_at_prompt: None,
            output_ended: false,
            shell_exit: None,
            kill_at: None,
        };
        core.reanchor();
        Ok(core)
    }

    /// The terminal's columns and rows.
    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    /// Takes `input` in at `now`, and appends to `out` what is to be done.
    pub fn step(&mut self, now: Now, input: In, out: &mut Vec<Out>) {
        self.now = now;
        match input {
            In::ViewOpened(id, open) => self.open_view(id, open, out),
            In::FromView(id, message) => self.view_message(id, message, out),
            In::ViewGone(id) => self.view_gone(id, out),
            In::DaemonOpened(id) => {
                if let Some(old) = self.daemon.replace(id) {
                    out.push(Out::Close(old));
                }
                self.summary_sent = None;
                self.summary_dirty = true;
                self.summary_next = now.ms;
            }
            In::FromDaemon(id, request) => self.control_request(id, request, out),
            In::DaemonGone(id) => {
                if self.daemon == Some(id) {
                    self.daemon = None;
                    out.push(Out::Close(id));
                }
            }
            In::Bytes(bytes) => self.output(&bytes, out),
            In::OutputEnded => self.output_ended = true,
            In::Foreground(foreground) => {
                self.asked = false;
                self.foreground = foreground;
                for closer in std::mem::take(&mut self.closing) {
                    self.close(closer, out);
                }
                self.draw(out);
            }
            In::Exited(code) => {
                tracing::info!(?code, "the shell exited");
                self.shell_exit = Some((code, now.ms + millis(self.timing.linger)));
                self.summary_dirty = true;
            }
            In::Due => self.due(out),
        }
    }

    fn output(&mut self, bytes: &[u8], out: &mut Vec<Out>) {
        self.term.write(bytes);
        type_in(self.term.take_replies(), out);
        for event in self.term.take_events() {
            match event {
                Event::Prompt { prompt, mark, x } => {
                    let cwd = self.cwd();
                    let now = self.now.unix_ms;
                    self.commands.on(&mut self.term, prompt, mark, x, now, cwd);
                }
                Event::RenderHold(held) => {
                    self.held_since = held.then_some(self.now.ms);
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

    fn open_view(&mut self, id: ConnId, open: TerminalOpen, out: &mut Vec<Out>) {
        let size = size_of(open.size).unwrap_or(self.size);
        let dark = open.appearance != wire::TerminalAppearance::Light as i32;
        tracing::info!(id = id.0, device = %open.device, ?size, "a view opened");
        // Only a person's opening, focusing or typing moves the size: a
        // view back from a broken connection goes in under the others.
        let at = if open.again { 0 } else { self.views.len() };
        let top = at == self.views.len();
        self.views.insert(
            at,
            View {
                id,
                device: open.device,
                size,
                dark,
                styles: Styles::default(),
                rows: Vec::new(),
                full: true,
                sent: 0,
                stale: true,
                unacked: None,
                number: 0,
                next_at: self.now.ms,
            },
        );
        if top {
            self.used_at_ms = self.now.unix_ms;
            self.stack_changed(out);
        } else {
            for view in &mut self.views {
                view.stale = true;
            }
            self.summary_dirty = true;
        }
    }

    fn view_gone(&mut self, id: ConnId, out: &mut Vec<Out>) {
        let Some(index) = self.views.iter().position(|v| v.id == id) else {
            return;
        };
        tracing::info!(id = id.0, "a view left");
        let was_top = index + 1 == self.views.len();
        self.views.remove(index);
        out.push(Out::Close(id));
        if was_top {
            self.stack_changed(out);
        } else {
            for view in &mut self.views {
                view.stale = true;
            }
            self.summary_dirty = true;
        }
    }

    /// Moves a view to the top: the terminal takes its size and appearance.
    fn raise(&mut self, id: ConnId, out: &mut Vec<Out>) {
        let Some(index) = self.views.iter().position(|v| v.id == id) else {
            return;
        };
        self.used_at_ms = self.now.unix_ms;
        self.summary_dirty = true;
        if index + 1 != self.views.len() {
            let view = self.views.remove(index);
            self.views.push(view);
            self.stack_changed(out);
        }
    }

    fn stack_changed(&mut self, out: &mut Vec<Out>) {
        for view in &mut self.views {
            view.stale = true;
        }
        self.summary_dirty = true;
        let Some(top) = self.views.last() else {
            return;
        };
        let (size, dark) = (top.size, top.dark);
        self.want_size(size);
        self.set_dark(dark, out);
    }

    fn want_size(&mut self, size: (u16, u16)) {
        if size == self.size {
            self.pending_size = None;
        } else {
            self.pending_size = Some((size, self.now.ms + millis(self.timing.resize)));
        }
    }

    fn set_dark(&mut self, dark: bool, out: &mut Vec<Out>) {
        if self.dark == Some(dark) {
            return;
        }
        self.dark = Some(dark);
        if let Err(error) = self.term.set_colors(&theme::colors(dark)) {
            tracing::warn!(%error, "setting the terminal's colours");
        }
        match self.term.set_dark(dark) {
            Ok(report) => type_in(report, out),
            Err(error) => tracing::warn!(%error, "reporting the colour scheme"),
        }
    }

    fn apply_size(&mut self, (cols, rows): (u16, u16), out: &mut Vec<Out>) {
        self.pending_size = None;
        if (cols, rows) == self.size {
            return;
        }
        let top = self.term.scrollback_rows() as u32;
        let top = match cfg!(windows) && !self.term.alt_screen() {
            true => self.term.mark_history_row(top).ok(),
            false => None,
        };
        // Not before bash has marked a command: one that never does (before
        // 4.4) may be running one, whose output would be cleared.
        let waits = self.commands.outputs && !self.commands.running;
        let typed = match waits && self.shell.ends_with("bash") {
            true => self.typed_line(),
            false => None,
        };
        if let Err(error) = self.term.resize(cols, rows) {
            tracing::warn!(%error, "resizing the emulator");
            return;
        }
        if let Some(top) = top {
            self.keep_history_above(top);
        }
        if let Some((start, down)) = typed {
            self.make_room_for_typed_line(start, down);
        }
        out.push(Out::Resize { cols, rows });
        self.size = (cols, rows);
        self.generation += 1;
        self.version += 1;
        self.reanchor();
        for view in &mut self.views {
            view.full = true;
        }
        self.summary_dirty = true;
    }

    /// Where the line being typed starts, which is where the last line of its
    /// prompt does, and how many rows further down the cursor is.
    fn typed_line(&mut self) -> Option<(ghostty_vt::MarkId, u32)> {
        let (mut start, _) = self.commands.input_start(&self.term)?;
        while start > 0 && self.term.history_row(start - 1)?.wrap {
            start -= 1;
        }
        let cursor = self.term.screen().ok()?.cursor?;
        let cursor = self.term.scrollback_rows() as u32 + u32::from(cursor.y);
        let down = cursor.checked_sub(start)?;
        Some((self.term.mark_history_row(start).ok()?, down))
    }

    /// Clears the line being typed and puts the cursor as many rows below its
    /// start as before the resize.
    ///
    /// Bash goes up that many rows and draws the line again from there. Where
    /// a wider screen has joined the line's rows, it would go up into the
    /// output above, and clear that. The emulator does this itself for shells
    /// whose mark says that they draw all of their prompt again. Of bash's,
    /// which draws only the last line, it clears no more than the cursor's row.
    fn make_room_for_typed_line(&mut self, start: ghostty_vt::MarkId, down: u32) {
        let row = self.term.mark_row(start);
        self.term.unmark(start);
        let Some(row) = row else { return };
        let y = row.saturating_sub(self.term.scrollback_rows() as u32) + 1;
        let down = "\n".repeat(down as usize);
        self.term
            .write(format!("\x1b[{y};1H\x1b[J{down}").as_bytes());
    }

    /// Scrolls back up the history that came down as the screen grew. Windows'
    /// console keeps none, and draws its screen again from the top, over it.
    fn keep_history_above(&mut self, top: ghostty_vt::MarkId) {
        let down = self.term.mark_row(top).unwrap_or(0);
        let down = down.saturating_sub(self.term.scrollback_rows() as u32);
        self.term.unmark(top);
        if down > 0 {
            let up = "\n".repeat(down as usize);
            let lines = format!("\x1b7\x1b[m\x1b[999;1H{up}\x1b8\x1b[{down}A");
            self.term.write(lines.as_bytes());
        }
    }

    fn view_message(&mut self, id: ConnId, message: AttachTerminalRequest, out: &mut Vec<Out>) {
        use attach_terminal_request::Of;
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
                    type_in(self.term.encode_focus(false).unwrap_or_default(), out);
                }
            }
            Of::Input(input) => {
                self.raise(id, out);
                // The program reads the keys at the size of the view they
                // were typed in, so a pending size is taken first.
                if let Some((size, _)) = self.pending_size {
                    self.apply_size(size, out);
                }
                self.input_to_shell(input, out);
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
                let dark = appearance != wire::TerminalAppearance::Light as i32;
                let top = self.views.last().is_some_and(|v| v.id == id);
                if let Some(view) = self.view(id) {
                    view.dark = dark;
                }
                if top {
                    self.set_dark(dark, out);
                }
            }
            Of::Raise(_) => self.raise(id, out),
            Of::Fetch(fetch) => self.fetch(id, fetch, out),
            Of::Output(row) => self.output_rows(id, row, out),
            // Said again after the view was let go of, it closes nothing.
            Of::Close(_) => {
                if self.view(id).is_some() {
                    self.want_close(Closer::View(id), out);
                }
            }
        }
    }

    fn view(&mut self, id: ConnId) -> Option<&mut View> {
        self.views.iter_mut().find(|v| v.id == id)
    }

    fn input_to_shell(&mut self, input: TerminalInput, out: &mut Vec<Out>) {
        use terminal_input::Of;
        let bytes = match input.of {
            Some(Of::Key(key)) => self.encode_key(&key),
            Some(Of::Text(text)) => text.into_bytes(),
            Some(Of::Paste(text)) => self.term.encode_paste(&text).unwrap_or_default(),
            Some(Of::Mouse(mouse)) => self.encode_mouse(&mouse),
            Some(Of::Focus(gained)) => self.term.encode_focus(gained).unwrap_or_default(),
            None => Vec::new(),
        };
        type_in(bytes, out);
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

    fn fetch(&mut self, id: ConnId, fetch: TerminalFetchRows, out: &mut Vec<Out>) {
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
        let message = attach_terminal_response::Of::Rows(TerminalRows {
            generation,
            rows,
            styles: sent,
        });
        out.push(Out::ToView(
            id,
            AttachTerminalResponse { of: Some(message) },
        ));
    }

    fn output_rows(&mut self, id: ConnId, row: u64, out: &mut Vec<Out>) {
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
        if self.view(id).is_none() {
            return;
        }
        let message = attach_terminal_response::Of::Output(TerminalOutputRows {
            generation,
            row,
            rows,
        });
        out.push(Out::ToView(
            id,
            AttachTerminalResponse { of: Some(message) },
        ));
    }

    fn last_row(&self) -> u32 {
        self.term.scrollback_rows() as u32 + u32::from(self.size.1) - 1
    }

    // ---- control -----------------------------------------------------------

    fn control_request(
        &mut self,
        from: ConnId,
        request: TerminalControlRequest,
        out: &mut Vec<Out>,
    ) {
        use terminal_control_request::Of;
        let mut answer = TerminalControlAnswer {
            id: request.id,
            ..Default::default()
        };
        match request.of {
            Some(Of::End(_)) => {
                self.end(out);
                answer.ended = true;
            }
            // Answered by `close`, which may first have to ask.
            Some(Of::Close(_)) => {
                return self.want_close(Closer::Daemon(from, request.id), out);
            }
            None => {
                answer.error = "unsupported terminal control request".to_owned();
            }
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
        self.tell(from, terminal_control_event::Of::Answer(answer), out);
    }

    fn tell(&self, daemon: ConnId, event: terminal_control_event::Of, out: &mut Vec<Out>) {
        out.push(Out::ToDaemon(
            daemon,
            TerminalControlEvent { of: Some(event) },
        ));
    }

    /// Hangs up on the shell; it is killed if it has not exited when the
    /// time runs out. Its exit ends the terminal.
    fn end(&mut self, out: &mut Vec<Out>) {
        if self.kill_at.is_none() {
            out.push(Out::HangUp);
            self.kill_at = Some(self.now.ms + millis(self.timing.kill));
        }
    }

    /// Closes at once where the marks say whether a command runs, else once
    /// the system has said.
    fn want_close(&mut self, closer: Closer, out: &mut Vec<Out>) {
        if self.commands.outputs {
            self.close(closer, out);
        } else {
            self.closing.push(closer);
            self.ask_foreground(out);
        }
    }

    /// Ends the shell if it waits at its prompt with nobody else looking.
    /// Both are looked at here, in the step that hangs up: asked any earlier,
    /// a view could open or a command start in between, and its shell end
    /// under it.
    fn close(&mut self, closer: Closer, out: &mut Vec<Out>) {
        let closing_view = match closer {
            Closer::View(id) => Some(id),
            Closer::Daemon(..) => None,
        };
        let over = self.kill_at.is_some() || self.shell_exit.is_some();
        let unwatched = self.views.iter().all(|v| Some(v.id) == closing_view);
        let ends = unwatched && self.at_prompt();
        if ends && !over {
            tracing::info!("closed at the prompt with no other view: ending");
        }
        match closer {
            // The view stays to hear the exit.
            Closer::View(_) if ends => self.end(out),
            Closer::View(id) => {
                if let Some(index) = self.views.iter().position(|v| v.id == id) {
                    self.views.remove(index);
                    out.push(Out::Close(id));
                    self.stack_changed(out);
                }
            }
            Closer::Daemon(daemon, request) => {
                let closed = if over {
                    TerminalClosed::Gone
                } else if ends {
                    self.end(out);
                    TerminalClosed::Ended
                } else {
                    TerminalClosed::Kept
                };
                let answer = TerminalControlAnswer {
                    id: request,
                    closed: closed as i32,
                    ..Default::default()
                };
                self.tell(daemon, terminal_control_event::Of::Answer(answer), out);
            }
        }
    }

    fn capture(
        &mut self,
        request: &CaptureTerminalRequest,
    ) -> Result<(String, TerminalCapture), String> {
        use capture_terminal_request::What;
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
        // before 4.4) never says a command runs: what the terminal last said
        // counts then too. One that has run nothing yet looks the same, and
        // Windows cannot say, so there its prompt is believed.
        if self.commands.outputs {
            !self.commands.running
        } else {
            self.foreground
                .unwrap_or(self.commands.integrated && !self.commands.running)
        }
    }

    /// Asks who has the pseudo-terminal, unless an answer is on its way.
    fn ask_foreground(&mut self, out: &mut Vec<Out>) {
        if !self.asked {
            self.asked = true;
            out.push(Out::AskForeground);
        }
    }

    /// The shell's folder: what it last reported (OSC 7), else where it
    /// started.
    fn cwd(&self) -> String {
        self.term
            .pwd()
            .and_then(|url| path_of_file_url(&url))
            .unwrap_or_else(|| self.root.clone())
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
            last.and_then(|c| c.started).unwrap_or(0)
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
            used_at_ms: self.used_at_ms as i64,
            running_since_ms: running_since_ms as i64,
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

    /// When [`In::Due`] next has something to do with nothing else arriving,
    /// as [`Now::ms`] counts; a time already past is now. None while there is
    /// nothing to wait for.
    pub fn wake_at(&self) -> Option<u64> {
        [
            self.pending_size.map(|(_, at)| at),
            self.over_at(),
            self.kill_at.filter(|_| self.shell_exit.is_none()),
            // Drawing waits for the answer, which draws.
            self.draw_at().filter(|_| !self.asked),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// When the shell's exit ends the terminal: once its output has all
    /// arrived, or has had the time to.
    fn over_at(&self) -> Option<u64> {
        let (_, at) = self.shell_exit?;
        Some(if self.output_ended { 0 } else { at })
    }

    /// When a view next gets a frame, the daemon a summary, or a shell
    /// without marks is looked at again.
    fn draw_at(&self) -> Option<u64> {
        let summary = (self.daemon.is_some() && self.summary_dirty).then_some(self.summary_next);
        let watched = self.daemon.is_some() || !self.views.is_empty();
        let poll = (watched && !self.commands.outputs).then_some(self.poll_next);
        self.views
            .iter()
            .filter_map(|view| self.frame_at(view))
            .chain(summary)
            .chain(poll)
            .min()
    }

    /// When `view` may have its next frame, if it lacks anything: once it has
    /// acked the last, and not while a program holds frames back, which one
    /// that died part way through would do for good.
    fn frame_at(&self, view: &View) -> Option<u64> {
        let held = self
            .held_since
            .map_or(0, |since| since + millis(self.timing.hold));
        (view.unacked.is_none() && view.behind(self.version)).then_some(view.next_at.max(held))
    }

    fn due(&mut self, out: &mut Vec<Out>) {
        let now = self.now.ms;
        if let Some((size, at)) = self.pending_size
            && now >= at
        {
            self.apply_size(size, out);
        }
        if let Some(at) = self.kill_at
            && now >= at
            && self.shell_exit.is_none()
        {
            tracing::warn!("the shell outlived its hang-up: killing it");
            out.push(Out::Kill);
            self.kill_at = Some(now + millis(self.timing.kill));
        }
        if let Some((code, _)) = self.shell_exit
            && self.over_at().is_some_and(|at| now >= at)
        {
            return self.finish(code, out);
        }
        if self.draw_at().is_none_or(|at| now < at) {
            return;
        }
        // What is drawn says whether a command runs.
        if self.commands.outputs {
            self.draw(out);
        } else {
            self.ask_foreground(out);
        }
    }

    /// Sends every view and the daemon what is due.
    fn draw(&mut self, out: &mut Vec<Out>) {
        let now = self.now.ms;
        if !self.commands.outputs && now >= self.poll_next {
            self.poll_next = now + millis(self.timing.poll);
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
        let due: Vec<usize> = (0..self.views.len())
            .filter(|&i| self.frame_at(&self.views[i]).is_some_and(|at| now >= at))
            .collect();
        let daemon = self
            .daemon
            .filter(|_| self.summary_dirty && now >= self.summary_next);
        if due.is_empty() && daemon.is_none() {
            return;
        }
        self.snapshot();
        let summary = self.summary();
        for i in due {
            self.send_frame(i, &summary, out);
        }
        if let Some(daemon) = daemon {
            self.summary_dirty = false;
            if self.summary_sent.as_ref() != Some(&summary) {
                self.summary_sent = Some(summary.clone());
                self.summary_next = now + millis(self.timing.summary);
                self.tell(daemon, terminal_control_event::Of::Summary(summary), out);
            }
        }
    }

    fn send_frame(&mut self, index: usize, summary: &TerminalSummary, out: &mut Vec<Out>) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let top = self.views.last().map(|v| (v.id, v.device.clone()));
        let count = self.views.len() as u32;
        let size = self.size;
        let generation = self.generation;
        let next_at = self.now.ms + millis(self.timing.frame);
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
        view.next_at = next_at;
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
        out.push(Out::ToView(
            view.id,
            AttachTerminalResponse {
                of: Some(attach_terminal_response::Of::Frame(frame)),
            },
        ));
    }

    /// The shell has exited: a last frame and the exit to every view, the
    /// exit to the daemon, and every connection closed.
    fn finish(&mut self, code: ExitCode, out: &mut Vec<Out>) {
        self.version += 1;
        self.snapshot();
        let summary = self.summary();
        for i in 0..self.views.len() {
            self.send_frame(i, &summary, out);
        }
        let exited = TerminalExited { exit_code: code };
        for view in self.views.drain(..) {
            let message = AttachTerminalResponse {
                of: Some(attach_terminal_response::Of::Exited(exited)),
            };
            out.push(Out::ToView(view.id, message));
            out.push(Out::Close(view.id));
        }
        if let Some(daemon) = self.daemon.take() {
            self.tell(daemon, terminal_control_event::Of::Summary(summary), out);
            self.tell(daemon, terminal_control_event::Of::Exited(exited), out);
            out.push(Out::Close(daemon));
        }
        out.push(Out::Ended(code));
    }
}

/// Types `bytes` into the shell, if there are any.
fn type_in(bytes: Vec<u8>, out: &mut Vec<Out>) {
    if !bytes.is_empty() {
        out.push(Out::WritePty(bytes));
    }
}

/// The path a `file://host/path` URL names, decoded; on Windows a drive
/// path (`/C:/Users`) as Windows writes it.
fn path_of_file_url(url: &str) -> Option<String> {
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
fn duration(ms: u64) -> String {
    let s = ms / 1000;
    match s {
        0 => format!("{ms}ms"),
        1..60 => format!("{s}s"),
        60..3600 => format!("{}m{:02}s", s / 60, s % 60),
        _ => format!("{}h{:02}m", s / 3600, (s % 3600) / 60),
    }
}

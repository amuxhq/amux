//! Shells in an agent's folder, on the agent's device: opened beside the
//! chat or over it, followed from any of the person's devices, and handed
//! to the agent as output.
//!
//! Three things are kept apart. A shell is the device's, named by its id,
//! and outlives the app, the connection and the daemon. A view is this
//! app's place for one shell (a tab, or a page), named by a number of its
//! own; what is on screen is said by `Tool::Terminal` with that number. A
//! view off screen lets go of its connection and ends nothing; it keeps
//! the screen it was left with, to show at once when it comes back.
//!
//! What the person types goes to the view it names, so it cannot reach a
//! shell they left. Typed while the connection is on its way, it is held
//! for a moment and then dropped and said to be: a command must never run
//! minutes later, out of sight, when the device wakes.

mod keys;
mod links;
mod rules;
mod screen;
mod view;

use std::collections::BTreeMap;

use keys::KeyRow;
use screen::Screen;
pub use ui_format::{TerminalInk, TerminalSpan, TerminalUnderlineStyle, stopped};
pub use view::{
    CursorRoom, EndAsk, NameAsk, PasteAsk, TerminalItem, TerminalRunState, TerminalScreenView,
    TerminalSized, TerminalState, TerminalTab, TerminalsView,
};
use wire::{
    AttachTerminalRequest, CaptureTerminalRequest, CloseTerminalRequest, CreateTerminalRequest,
    EndTerminalRequest, RenameTerminalRequest, TerminalInput, TerminalOutputRows, TerminalSize,
};

use crate::kit::calls::Carried;
use crate::kit::{Broken, Edit, Field, Keyed, Ms, Outcome, RowsMoved, Shared, Talking};

pub(crate) fn terminal_id_text(bytes: &[u8]) -> String {
    wire::format_uuid(bytes).unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned())
}

pub(crate) fn terminal_id_bytes(text: &str) -> Vec<u8> {
    wire::parse_uuid(text).unwrap_or_else(|| text.as_bytes().to_vec())
}

/// The lines of the screen on view, top to bottom.
pub type TerminalLines = Shared<Vec<Shared<TerminalLine>>>;

/// How they moved.
pub type TerminalLinesMoved = RowsMoved<TerminalLine>;

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum TerminalsAct {
    /// "Terminal": the shell used last that has not ended, or a new one when
    /// there is none.
    Open,
    New,
    /// A shell of the folder's, from the list or a notification.
    Show {
        terminal: String,
    },
    /// The view's size in cells, as drawn: a shell is made, and attached,
    /// at the size of the place it is drawn in.
    Sized {
        view: u64,
        cols: u32,
        rows: u32,
    },
    Appearance {
        view: u64,
        dark: bool,
    },
    Key {
        view: u64,
        press: TerminalKeyPress,
    },
    /// A key on the phones' key row.
    RowKey {
        view: u64,
        key: TerminalRowKey,
    },
    /// ⌃ on the key row tapped, or double-tapped.
    Control {
        view: u64,
        double: bool,
    },
    Paste {
        view: u64,
        text: String,
    },
    /// Sends the lines asked about, each run as it comes.
    PasteAnyway {
        view: u64,
    },
    KeepPaste {
        view: u64,
    },
    /// A tap at a cell of the screen: in the command being typed it moves
    /// the cursor there.
    Tap {
        view: u64,
        line: u32,
        column: u32,
    },
    /// A long press at a point: the word there is selected.
    Hold {
        view: u64,
        at: TerminalPoint,
    },
    /// The wheel, or a drag, at a cell: to a program that takes the mouse,
    /// or as arrow keys to a full-screen program that does not.
    Wheel {
        view: u64,
        up: bool,
        line: u32,
        column: u32,
    },
    Focus {
        view: u64,
        focused: bool,
    },
    /// "Use this window": the shell takes this view's size again.
    Raise {
        view: u64,
    },
    /// History rows read back to, `count` of them from `first`.
    Read {
        view: u64,
        first: u64,
        count: u64,
    },
    Copy {
        view: u64,
        of: TerminalCopyOf,
    },
    /// Output into the chat's message box, where it waits to be sent.
    Send {
        view: u64,
        of: TerminalCaptureOf,
    },
    OpenLink {
        view: u64,
        link: TerminalLink,
    },
    End {
        view: u64,
    },
    /// Ends it although a command runs.
    EndAnyway {
        view: u64,
    },
    KeepRunning {
        view: u64,
    },
    /// Asks for a new name, to be written in the app's own field.
    AskName {
        view: u64,
    },
    Name(Edit),
    /// Puts that away, with nothing changed.
    KeepName,
    /// An empty name gives it back the one the device makes up.
    Rename {
        view: u64,
        name: String,
    },
    TryAgain {
        view: u64,
    },
    /// The view's × or Back: its shell ends if it waits at its prompt and
    /// nobody else has it open.
    Close {
        view: u64,
    },
    /// Puts away what was said of something that did not happen.
    Dismiss,
}

/// What it tells the rest of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum TerminalsNews {
    /// A view the person asked for: it comes up.
    Shown(u64),
    /// A view went: closed, or its shell ended.
    Gone(u64),
    /// Output for the chat's message box.
    Captured(Box<wire::Attachment>),
    /// A path the shell printed, to read where files are read.
    OpenFile { path: String, line: Option<u32> },
    /// An address the shell printed, to open as one in the chat does.
    Link(String),
}

/// A line of the screen, or of the history read back.
#[derive(Clone, Debug, Default, PartialEq, Eq, uniffi::Record)]
pub struct TerminalLine {
    /// Its row of the whole history: the history's rows, then the screen's.
    pub row: u64,
    pub spans: Vec<TerminalSpan>,
    /// It goes on in the next line.
    pub wrapped: bool,
    pub mark: Option<TerminalMarkView>,
    pub links: Vec<TerminalLink>,
}

impl Keyed for TerminalLine {
    type Id = u64;
    fn id(&self) -> u64 {
        self.row
    }
}

/// A command the shell ran, marked beside the line it was typed on.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TerminalMarkView {
    pub command: String,
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
}

/// An address or a path in the text, on one line: one cut by the edge is a
/// link on each line it covers.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TerminalLink {
    pub column: u32,
    pub cells: u32,
    pub target: String,
    pub kind: TerminalLinkKind,
    /// The line a path names.
    pub line: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalLinkKind {
    Url,
    Path,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalCursorShape {
    Block,
    Bar,
    Underline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TerminalCursorView {
    pub column: u32,
    pub line: u32,
    pub shape: TerminalCursorShape,
    pub blinking: bool,
}

/// The keys of the phones' key row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalRowKey {
    Tab,
    Right,
    Up,
    Down,
    Left,
    ControlC,
    Escape,
    Control,
    Quit,
    Space,
    /// Raises or puts away the keyboard, which the app does itself.
    Keyboard,
}

/// How the key row's ⌃ stands: for the next key, or until tapped again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalControlKey {
    Off,
    Armed,
    Locked,
}

/// A key typed on the app's keyboard, or text it typed.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalKeyPress {
    Text {
        text: String,
    },
    Named {
        key: TerminalNamedKey,
        shift: bool,
        control: bool,
        alt: bool,
        command: bool,
    },
    /// A character typed with a modifier that makes it a command.
    Chord {
        character: String,
        shift: bool,
        control: bool,
        alt: bool,
        command: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalNamedKey {
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Delete,
    Insert,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
}

/// A cell of the whole history.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TerminalPoint {
    pub row: u64,
    pub column: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TerminalSelection {
    pub start: TerminalPoint,
    pub end: TerminalPoint,
}

/// A long press and what it found: the point it answers lets a press that
/// found nothing be told from an answer to an earlier one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TerminalHeld {
    pub at: TerminalPoint,
    /// The word there, to select; none on a blank.
    pub word: Option<TerminalSelection>,
}

/// What goes into the chat.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalCaptureOf {
    /// The command marked on this row, with its output and how it ended.
    Command {
        row: u64,
    },
    Rows {
        first: u64,
        last: u64,
    },
    Screen,
}

/// What goes on the clipboard.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalCopyOf {
    Selection {
        selection: TerminalSelection,
    },
    /// The output of the command marked on this row.
    Output {
        row: u64,
    },
}

/// Why something asked of a terminal did not happen.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalProblem {
    /// The device could not be reached in time.
    Unreachable,
    /// The device does not run terminals.
    NotOffered,
    /// The device no longer has the shell.
    Ended,
    /// The text was not all there in time.
    Unreadable,
    /// What the device or the connection said.
    Said(String),
}

/// What it was that did not happen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TerminalsDid {
    Send,
    Copy,
    End,
    Rename,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TerminalsProblem {
    pub did: TerminalsDid,
    pub why: TerminalProblem,
}

/// The terminals of one chat.
#[derive(Debug, Default)]
pub struct Terminals {
    views: BTreeMap<u64, View>,
    last: u64,
    /// What was asked of the device and outlives the view it was asked
    /// from.
    doing: Vec<Doing>,
    /// Views closed through their own connection, held until the device
    /// has heard it.
    leaving: Vec<Talking<AttachTerminalRequest>>,
    problem: Option<TerminalsProblem>,
    /// The new name being written, and whose it is.
    naming: Option<(u64, Field)>,
}

impl Terminals {
    /// What holds after every step: a view on screen whose shell can be
    /// reached is being reached. The step that shows a view is the step
    /// that connects it, so there is no moment between the two for a key
    /// to fall into.
    pub fn check(&self) -> Result<(), Broken> {
        for (id, view) in &self.views {
            let reachable = view.shown
                && view.size.is_some()
                && view.folder.is_some()
                && view.failed.is_none()
                && !view.gone
                && view.exited.is_none();
            if reachable && matches!(view.link, Link::Idle) {
                return Err(Broken(format!(
                    "terminal view {id} is on screen and nothing connects it to its shell"
                )));
            }
        }
        Ok(())
    }
}

/// One view of a shell.
#[derive(Debug, Default)]
struct View {
    terminal: Option<String>,
    /// The canonical folder on the chat's host once the fleet has reported it,
    /// kept so closing/ending a view after the agent leaves the fleet still
    /// names the right folder (and never falls back to `""` / `$HOME`).
    folder: Option<String>,
    size: Option<TerminalSize>,
    dark: bool,
    screen: Screen,
    link: Link,
    /// On screen at the last settle.
    shown: bool,
    /// What was typed before the device answered, in order.
    queue: Vec<TerminalInput>,
    /// Until when what is typed is held for a device that has not
    /// answered: as long as the screen it was left with shows undimmed.
    holding: Option<Ms>,
    /// What was typed last was dropped.
    unsent: bool,
    keys: KeyRow,
    /// Its shell reached a prompt, ran a command or was typed at, so it
    /// started as it should: when it ends, its view goes with it.
    started: bool,
    exited: Option<Option<i32>>,
    /// The device no longer has the shell.
    gone: bool,
    /// Why its shell could not be made.
    failed: Option<TerminalProblem>,
    pasting: Option<String>,
    /// What the last long press found.
    held: Option<TerminalHeld>,
    /// End was chosen while a command ran, and waits for them to be sure.
    ending: bool,
    copying: Option<Copying>,
    /// Why the last copy did not happen, to be said.
    copy_failed: Option<TerminalProblem>,
    /// The device did not answer in time, or the connection broke: the
    /// screen it was left with shows dimmed.
    lost: bool,
    /// The next wait before a broken connection is made again.
    wait: Ms,
    /// Its connection broke, and the next one is made by itself rather
    /// than by the person.
    again: bool,
    /// The device's list has had its shell.
    listed: bool,
    reading: Option<(u64, u64)>,
    /// History pages asked for, at the generation they were asked at.
    fetching: Vec<(u64, u64)>,
    outputs: Vec<TerminalOutputRows>,
}

/// How a view reaches its shell.
#[derive(Debug, Default)]
enum Link {
    #[default]
    Idle,
    Making(Patient<CreateTerminalRequest>),
    Attached {
        stream: Talking<AttachTerminalRequest>,
        /// The device answered on it.
        open: bool,
    },
    /// The connection broke, and is made again at `at`.
    Waiting {
        at: Ms,
    },
}

/// A copy waiting for the rows it needs.
#[derive(Debug)]
struct Copying {
    of: TerminalCopyOf,
    generation: u64,
    until: Ms,
    /// The rows it covers, once known.
    rows: Option<(TerminalPoint, TerminalPoint)>,
    asked: bool,
}

#[derive(Debug)]
enum Doing {
    Close(Patient<CloseTerminalRequest>),
    End(Patient<EndTerminalRequest>),
    Rename(Patient<RenameTerminalRequest>),
    Send(Patient<CaptureTerminalRequest>),
}

/// A change asked again while its device cannot be reached, for as long as
/// a phone back from another app takes to connect again. One that never
/// left did nothing, so asking again does it once.
#[derive(Debug)]
struct Patient<R: Carried> {
    request: R,
    call: Option<Outcome<R::Answer>>,
    /// When it is asked again, while it waits for the device.
    again: Option<Ms>,
    until: Ms,
}

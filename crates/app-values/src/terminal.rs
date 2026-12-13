//! What an app draws a terminal from, and what it sends back: a terminal
//! runs on the host of its workspace, which emulates it, and every app
//! draws the same screen from these values in its own colours.

use serde::Serialize;
pub use ui_view::{TerminalInk, TerminalSpan, TerminalUnderlineStyle};

/// The terminals of an agent's workspace, as a list shows them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalListView {
    /// Whether the agent's host offers terminals at all; false lists none
    /// and offers no way to make one.
    pub offered: bool,
    /// Oldest first.
    pub terminals: Vec<TerminalItem>,
}

/// One terminal in a list or on a tab.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalItem {
    pub id: String,
    /// What it runs, else its folder, else its shell; or the name it was
    /// given.
    pub name: String,
    pub state: TerminalRunState,
    /// The command running, or the one run last.
    pub command: String,
    /// The last command's exit status, once it ended.
    pub exit_code: Option<i32>,
    pub last_line: String,
    pub cwd: String,
    /// How many devices view it now.
    pub views: u32,
    /// When a running command started, in Unix milliseconds; 0 otherwise.
    pub running_since_ms: u64,
    pub used_at_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum TerminalRunState {
    /// Waiting at its prompt.
    Prompt,
    /// A command runs.
    Running,
    /// Its shell exited; the last screen stays until the view closes.
    Exited,
}

/// Where a command starts, on the line its prompt starts on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalMarkView {
    pub command: String,
    /// None while it runs.
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
    /// The history row it is on, which a capture names.
    pub row: u64,
}

/// One line of the screen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalLine {
    pub spans: Vec<TerminalSpan>,
    /// It goes on into the next line (a soft wrap).
    pub wrapped: bool,
    pub mark: Option<TerminalMarkView>,
    /// A link or path on it.
    pub links: Vec<TerminalLink>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalLink {
    pub column: u32,
    pub cells: u32,
    /// The address, or the path: absolute when the terminal's folder
    /// made a relative one so.
    pub target: String,
    pub kind: TerminalLinkKind,
    /// The line a path names (`src/main.rs:12`).
    pub line: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum TerminalLinkKind {
    /// A web address; a `localhost` one opens the workspace's preview.
    Url,
    /// A file path, relative to the terminal's folder or absolute.
    Path,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum TerminalCursorShape {
    Block,
    Bar,
    Underline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalCursorView {
    pub column: u32,
    pub line: u32,
    pub shape: TerminalCursorShape,
    pub blinking: bool,
}

/// What a view of a terminal shows, beside its lines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalHeader {
    pub id: String,
    pub item: TerminalItem,
    pub cols: u32,
    pub rows: u32,
    pub cursor: Option<TerminalCursorView>,
    pub title: String,
    /// A full-screen program has the screen: the phone's key row shows its
    /// keys.
    pub alt_screen: bool,
    /// The program takes the mouse: scrolling sends the wheel to it.
    pub mouse: bool,
    /// A password is being read.
    pub password: bool,
    /// The program takes a paste whole; without it a multi-line paste
    /// asks first.
    pub bracketed_paste: bool,
    /// The terminal has this view's size.
    pub sized_here: bool,
    /// Whose size it has when not this view's: "iPhone".
    pub sized_for: String,
    pub views: u32,
    /// Rows of history above the screen.
    pub scrollback: u64,
    /// The view is connected; the last screen stays, dimmed, while it
    /// reconnects.
    pub connected: bool,
    /// The shell exited, with this status.
    pub exited: bool,
    pub exit_code: Option<i32>,
    /// The shell exited after it had started, with ⌃D or `exit`: the view
    /// closes with it. One that failed as it started keeps its last
    /// screen, which says why.
    pub finished: bool,
    /// What the key row shows.
    pub keys: Vec<TerminalRowKey>,
    /// How ⌃ on the key row stands.
    pub control: TerminalControlKey,
}

/// What moved in an open terminal since the app last read it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalDelta {
    pub header: TerminalHeader,
    /// Every line is in `lines`: the app drops what it held.
    pub full: bool,
    /// The lines that changed, by their index on the screen.
    pub lines: Vec<TerminalLineAt>,
    /// History above the screen moved, or rows asked for arrived: the app
    /// reads the history it shows again.
    pub history_moved: bool,
}

/// A line of the history, by its row: the screen's first line is row
/// `scrollback`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalHistoryLine {
    pub row: u64,
    pub line: TerminalLine,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalLineAt {
    pub index: u32,
    pub line: TerminalLine,
}

/// A key on the phone's key row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum TerminalRowKey {
    Tab,
    /// → accepts the shell's grey suggestion.
    Right,
    Up,
    Down,
    Left,
    ControlC,
    Escape,
    Control,
    /// `q`, for a pager.
    Quit,
    Space,
    Keyboard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum TerminalControlKey {
    Off,
    /// For the next key.
    Armed,
    /// Until tapped again.
    Locked,
}

/// A key the app sends: a named key, or text typed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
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
    /// A character with modifiers held: ⌃C, ⌥B.
    Chord {
        character: String,
        shift: bool,
        control: bool,
        alt: bool,
        command: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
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

/// A point on the terminal's whole history: its row (history first, then
/// the screen) and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalPoint {
    pub row: u64,
    pub column: u32,
}

/// A stretch of the history, first and last cell inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalSelection {
    pub start: TerminalPoint,
    pub end: TerminalPoint,
}

/// What a capture is of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum TerminalCaptureOf {
    /// The command whose prompt starts on this history row.
    Command { row: u64 },
    /// Rows of the history, first and last inclusive.
    Rows { first: u64, last: u64 },
    /// The screen as it is.
    Screen,
}

/// What a copy is of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum TerminalCopyOf {
    Selection {
        selection: TerminalSelection,
    },
    /// What the command whose prompt starts on this history row wrote.
    Output {
        row: u64,
    },
}

/// How far ← and → move the cursor in the command being typed, in
/// characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, uniffi::Record)]
pub struct TerminalCursorRoom {
    pub before: u32,
    pub after: u32,
}

/// What a terminal act came to.
#[derive(Clone, Debug, PartialEq, Serialize, uniffi::Enum)]
pub enum TerminalOutcome {
    Done,
    /// The terminal an open found or made, though another was asked for or
    /// its view left since.
    Opened {
        id: String,
    },
    /// A capture: the attachment, ready for the composer.
    Captured {
        attachment: crate::DraftAttachment,
    },
    /// The text asked for with a copy.
    Copied {
        text: String,
    },
    Failed {
        reason: String,
    },
}

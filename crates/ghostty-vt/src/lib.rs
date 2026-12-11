//! A safe wrapper over libghostty-vt, Ghostty's terminal emulator as a C
//! library: it parses what a program writes to its pseudo-terminal and keeps
//! the screen, the scrollback and the modes that decide how input is encoded.
//!
//! A [`Terminal`] is single-threaded (libghostty-vt's handles are not
//! thread-safe) and owns everything it hands out. Output the emulator must
//! answer on the program's behalf (a cursor position report, a device
//! attributes reply) collects in [`Terminal::take_replies`]; what the shell
//! announces (a prompt starting, a command ending, a new title) collects in
//! [`Terminal::take_events`]. Both fill only while [`Terminal::write`] runs.

mod sys;

use std::ffi::c_void;
use std::{fmt, ptr};

use sys::*;

/// A libghostty-vt call that failed, with the call's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    call: &'static str,
    code: i32,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self.code {
            -1 => "out of memory",
            -2 => "invalid value",
            -3 => "out of space",
            -4 => "no value",
            -5 => "I/O error",
            -6 => "limit exceeded",
            -7 => "rejected",
            -8 => "unsupported",
            _ => "unknown error",
        };
        write!(f, "{} failed: {what} ({})", self.call, self.code)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

fn check(call: &'static str, result: GhosttyResult) -> Result<()> {
    if result == GhosttyResult::GHOSTTY_SUCCESS {
        Ok(())
    } else {
        Err(Error {
            call,
            code: result.0,
        })
    }
}

/// Something the shell or the program announced while [`Terminal::write`] ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A step of a command, from the shell's OSC 133 marks, with where the
    /// cursor was when the shell marked it: `mark` tracks that row through
    /// scrolling and reflow ([`Terminal::mark_row`]) and is the caller's to
    /// [`Terminal::unmark`]; `x` is the column.
    Prompt {
        prompt: Prompt,
        mark: MarkId,
        x: u16,
    },
    /// Synchronized output (mode 2026) began (`true`) or ended: hold frames
    /// until it ends.
    RenderHold(bool),
}

/// One OSC 133 mark: where a command is in its life.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Prompt {
    /// The shell started drawing its prompt.
    PromptStart,
    /// The prompt is drawn; what follows is the command being typed.
    InputStart,
    /// The command was submitted and its output begins. `command` is the
    /// command line when the shell reports it.
    OutputStart { command: Option<String> },
    /// The command finished, with its exit status when the shell reports it.
    CommandEnd { exit_code: Option<i32> },
}

/// A colour by its red, green and blue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// The colours a terminal reports to programs that ask ([`Terminal::set_colors`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Colors {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    pub palette: [Rgb; 256],
}

/// A colour as a cell or the terminal's defaults name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Color {
    /// The terminal's default foreground or background.
    #[default]
    Default,
    /// An index into the 256-colour palette: 0–15 are the ANSI colours.
    Palette(u8),
    Rgb(u8, u8, u8),
}

impl Color {
    fn from_raw(color: GhosttyStyleColor) -> Self {
        // SAFETY: the tag says which union member is live.
        unsafe {
            match GhosttyStyleColorTag(color.tag as _) {
                GhosttyStyleColorTag::GHOSTTY_STYLE_COLOR_PALETTE => {
                    Color::Palette(color.value.palette)
                }
                GhosttyStyleColorTag::GHOSTTY_STYLE_COLOR_RGB => {
                    let c = color.value.rgb;
                    Color::Rgb(c.r, c.g, c.b)
                }
                _ => Color::Default,
            }
        }
    }
}

/// How a cell's underline is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Underline {
    #[default]
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// How a cell looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Style {
    pub fg: Color,
    pub bg: Color,
    pub underline_color: Color,
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub blink: bool,
    pub inverse: bool,
    pub invisible: bool,
    pub strikethrough: bool,
    pub underline: Underline,
}

impl Style {
    fn from_raw(style: &GhosttyStyle) -> Self {
        let f = style.flags;
        let bit = |n: u16| f & (1 << n) != 0;
        Style {
            fg: Color::from_raw(style.fg_color),
            bg: Color::from_raw(style.bg_color),
            underline_color: Color::from_raw(style.underline_color),
            bold: bit(0),
            italic: bit(1),
            faint: bit(2),
            blink: bit(3),
            inverse: bit(4),
            invisible: bit(5),
            strikethrough: bit(6),
            underline: match (f >> GHOSTTY_STYLE_UNDERLINE_SHIFT) & 0b111 {
                1 => Underline::Single,
                2 => Underline::Double,
                3 => Underline::Curly,
                4 => Underline::Dotted,
                5 => Underline::Dashed,
                _ => Underline::None,
            },
        }
    }

    pub fn is_default(&self) -> bool {
        *self == Style::default()
    }
}

/// How wide a cell's character is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Width {
    #[default]
    Narrow,
    /// The first of a double-width character's two cells.
    Wide,
    /// The second cell of a wide character, which holds nothing itself.
    SpacerTail,
    /// The last cell of a soft-wrapped row whose wide character didn't fit
    /// and went to the next row.
    SpacerHead,
}

impl Width {
    fn from_raw(wide: GhosttyCellWide) -> Self {
        match wide {
            GhosttyCellWide::GHOSTTY_CELL_WIDE_WIDE => Width::Wide,
            GhosttyCellWide::GHOSTTY_CELL_WIDE_SPACER_TAIL => Width::SpacerTail,
            GhosttyCellWide::GHOSTTY_CELL_WIDE_SPACER_HEAD => Width::SpacerHead,
            _ => Width::Narrow,
        }
    }
}

/// One cell of a row: its text is `row.text[start..end]`, a whole grapheme
/// cluster, empty for a blank cell or a spacer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cell {
    pub start: u32,
    pub end: u32,
    pub width: Width,
    pub style: Style,
}

/// One row of the screen or the scrollback.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Row {
    /// The row's text: each cell's grapheme cluster, in order.
    pub text: String,
    pub cells: Vec<Cell>,
    /// The row soft-wraps onto the next: the two are one logical line.
    pub wrap: bool,
}

impl Row {
    pub fn cell_text(&self, cell: &Cell) -> &str {
        &self.text[cell.start as usize..cell.end as usize]
    }

    /// The row's text with trailing blanks dropped, for tests and logs.
    pub fn trimmed(&self) -> String {
        let mut s = String::new();
        for cell in &self.cells {
            match cell.width {
                Width::SpacerTail | Width::SpacerHead => {}
                _ if cell.start == cell.end => s.push(' '),
                _ => s.push_str(self.cell_text(cell)),
            }
        }
        s.truncate(s.trim_end().len());
        s
    }

    fn push(&mut self, text: &[u8], width: Width, style: Style) {
        let start = self.text.len() as u32;
        self.text.push_str(&String::from_utf8_lossy(text));
        self.cells.push(Cell {
            start,
            end: self.text.len() as u32,
            width,
            style,
        });
    }
}

/// How the cursor is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CursorShape {
    Bar,
    Block,
    Underline,
    BlockHollow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cursor {
    pub x: u16,
    pub y: u16,
    pub shape: CursorShape,
    pub blinking: bool,
    /// The program is reading a password: don't echo what's typed elsewhere.
    pub password_input: bool,
}

/// The visible screen, as [`Terminal::screen`] reads it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Screen {
    pub cols: u16,
    pub rows: Vec<Row>,
    /// `None` when the cursor is hidden.
    pub cursor: Option<Cursor>,
}

/// What the program asked mouse input to report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseTracking {
    None,
    X10,
    Normal,
    Button,
    Any,
}

/// A key, by its physical position (the W3C `KeyboardEvent.code` names).
/// [`Key::Other`] carries any of libghostty-vt's key codes not named here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Enter,
    Tab,
    Backspace,
    Escape,
    Space,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// F1–F12.
    F(u8),
    /// A letter key, `a`–`z`.
    Letter(char),
    /// A digit key, `0`–`9`.
    Digit(char),
    Other(u32),
}

impl Key {
    fn raw(self) -> GhosttyKey {
        match self {
            Key::Enter => GhosttyKey::GHOSTTY_KEY_ENTER,
            Key::Tab => GhosttyKey::GHOSTTY_KEY_TAB,
            Key::Backspace => GhosttyKey::GHOSTTY_KEY_BACKSPACE,
            Key::Escape => GhosttyKey::GHOSTTY_KEY_ESCAPE,
            Key::Space => GhosttyKey::GHOSTTY_KEY_SPACE,
            Key::Up => GhosttyKey::GHOSTTY_KEY_ARROW_UP,
            Key::Down => GhosttyKey::GHOSTTY_KEY_ARROW_DOWN,
            Key::Left => GhosttyKey::GHOSTTY_KEY_ARROW_LEFT,
            Key::Right => GhosttyKey::GHOSTTY_KEY_ARROW_RIGHT,
            Key::Home => GhosttyKey::GHOSTTY_KEY_HOME,
            Key::End => GhosttyKey::GHOSTTY_KEY_END,
            Key::PageUp => GhosttyKey::GHOSTTY_KEY_PAGE_UP,
            Key::PageDown => GhosttyKey::GHOSTTY_KEY_PAGE_DOWN,
            Key::Insert => GhosttyKey::GHOSTTY_KEY_INSERT,
            Key::Delete => GhosttyKey::GHOSTTY_KEY_DELETE,
            Key::F(n @ 1..=12) => key_after(GhosttyKey::GHOSTTY_KEY_F1, u32::from(n) - 1),
            Key::F(_) => GhosttyKey::GHOSTTY_KEY_UNIDENTIFIED,
            Key::Letter(c) if c.is_ascii_alphabetic() => key_after(
                GhosttyKey::GHOSTTY_KEY_A,
                c.to_ascii_lowercase() as u32 - 'a' as u32,
            ),
            Key::Digit(c) if c.is_ascii_digit() => {
                key_after(GhosttyKey::GHOSTTY_KEY_DIGIT_0, c as u32 - '0' as u32)
            }
            Key::Letter(_) | Key::Digit(_) => GhosttyKey::GHOSTTY_KEY_UNIDENTIFIED,
            Key::Other(code) => GhosttyKey(code as _),
        }
    }
}

// The key `n` places after `first` in libghostty-vt's key list, where the
// letters, digits and function keys each run in order. Its enums are
// unsigned under some C ABIs and signed under MSVC's.
fn key_after(first: GhosttyKey, n: u32) -> GhosttyKey {
    GhosttyKey((i64::from(first.0) + i64::from(n)) as _)
}

/// Modifier keys held with a key or a mouse event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub super_: bool,
}

impl Mods {
    pub const NONE: Mods = Mods {
        shift: false,
        ctrl: false,
        alt: false,
        super_: false,
    };
    pub const CTRL: Mods = Mods {
        ctrl: true,
        ..Mods::NONE
    };
    pub const SHIFT: Mods = Mods {
        shift: true,
        ..Mods::NONE
    };
    pub const ALT: Mods = Mods {
        alt: true,
        ..Mods::NONE
    };

    fn raw(self) -> GhosttyMods {
        let mut m = 0;
        if self.shift {
            m |= GHOSTTY_MODS_SHIFT;
        }
        if self.ctrl {
            m |= GHOSTTY_MODS_CTRL;
        }
        if self.alt {
            m |= GHOSTTY_MODS_ALT;
        }
        if self.super_ {
            m |= GHOSTTY_MODS_SUPER;
        }
        m as GhosttyMods
    }
}

/// A key press to encode for the program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPress<'a> {
    pub key: Key,
    pub mods: Mods,
    /// The text the key produces, after the keyboard layout and shift: what
    /// a plain key sends when no mode asks for more.
    pub text: &'a str,
}

/// A mouse event to encode for the program, at a cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MouseEvent {
    pub action: MouseAction,
    pub button: Option<MouseButton>,
    pub mods: Mods,
    pub col: u16,
    pub row: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseAction {
    Press,
    Release,
    Motion,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

/// A row of the screen's whole history, scrollback first: row 0 is the
/// oldest line kept. Stays valid as output arrives, until the scrollback
/// limit drops the line it marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MarkId(usize);

// What the callbacks fill while `ghostty_terminal_vt_write` runs. It lives in
// a box of its own, outside the `Terminal`, so a callback writing to it never
// aliases a borrow of the terminal itself.
#[derive(Default)]
struct Inbox {
    replies: Vec<u8>,
    events: Vec<Event>,
    /// What a program asking for the colour scheme is told: `Some(true)`
    /// for dark.
    dark: Option<bool>,
    /// Prompt events raised since the write last stopped, to pin to the
    /// cursor's position.
    prompts: Vec<Prompt>,
}

/// The most memory a terminal's history may take, whatever its line limit.
pub const SCROLLBACK_MAX_BYTES: usize = 64 * 1024 * 1024;

/// The pixel size of one cell a program is told when it asks: viewers draw at
/// sizes of their own, so it is only a shape.
const CELL_PX: (u32, u32) = (8, 16);

/// One terminal emulator. See the crate documentation.
pub struct Terminal {
    raw: GhosttyTerminal,
    render: GhosttyRenderState,
    rows: GhosttyRenderStateRowIterator,
    cells: GhosttyRenderStateRowCells,
    key_encoder: GhosttyKeyEncoder,
    key_event: GhosttyKeyEvent,
    mouse_encoder: GhosttyMouseEncoder,
    mouse_event: GhosttyMouseEvent,
    inbox: *mut Inbox,
    marks: Vec<Option<GhosttyTrackedGridRef>>,
}

// SAFETY: every handle here belongs to this terminal alone, and
// libghostty-vt keeps no thread-local state, so the terminal may move to
// another thread. It is not `Sync`: libghostty-vt's calls on one terminal
// must not overlap, which `&mut self` on every call that writes ensures and
// one owner at a time keeps true for those that read.
unsafe impl Send for Terminal {}

impl Terminal {
    /// A blank terminal of `cols` × `rows` cells that keeps at most about
    /// `scrollback_lines` lines of history (libghostty-vt prunes whole pages,
    /// so a little more stays).
    pub fn new(cols: u16, rows: u16, scrollback_lines: usize) -> Result<Self> {
        let mut t = Terminal {
            raw: ptr::null_mut(),
            render: ptr::null_mut(),
            rows: ptr::null_mut(),
            cells: ptr::null_mut(),
            key_encoder: ptr::null_mut(),
            key_event: ptr::null_mut(),
            mouse_encoder: ptr::null_mut(),
            mouse_event: ptr::null_mut(),
            inbox: Box::into_raw(Box::default()),
            marks: Vec::new(),
        };
        // SAFETY: each constructor writes its handle on success; `Drop` frees
        // whichever were made if a later one fails.
        unsafe {
            check(
                "terminal_new",
                ghostty_terminal_new(ptr::null(), &mut t.raw, cols, rows),
            )?;
            check(
                "render_state_new",
                ghostty_render_state_new(ptr::null(), &mut t.render),
            )?;
            check(
                "row_iterator_new",
                ghostty_render_state_row_iterator_new(ptr::null(), &mut t.rows),
            )?;
            check(
                "row_cells_new",
                ghostty_render_state_row_cells_new(ptr::null(), &mut t.cells),
            )?;
            check(
                "key_encoder_new",
                ghostty_key_encoder_new(ptr::null(), &mut t.key_encoder),
            )?;
            check(
                "key_event_new",
                ghostty_key_event_new(ptr::null(), &mut t.key_event),
            )?;
            check(
                "mouse_encoder_new",
                ghostty_mouse_encoder_new(ptr::null(), &mut t.mouse_encoder),
            )?;
            check(
                "mouse_event_new",
                ghostty_mouse_event_new(ptr::null(), &mut t.mouse_event),
            )?;
            t.set(
                GhosttyTerminalOption::GHOSTTY_TERMINAL_OPT_USERDATA,
                t.inbox as *const c_void,
            )?;
            let write_pty: GhosttyTerminalWritePtyFn = Some(on_write_pty);
            let prompt: GhosttyTerminalSemanticPromptFn = Some(on_prompt);
            let hold: GhosttyTerminalRenderHoldFn = Some(on_render_hold);
            let scheme: GhosttyTerminalColorSchemeFn = Some(on_color_scheme);
            t.set_fn(
                GhosttyTerminalOption::GHOSTTY_TERMINAL_OPT_WRITE_PTY,
                write_pty,
            )?;
            t.set_fn(
                GhosttyTerminalOption::GHOSTTY_TERMINAL_OPT_SEMANTIC_PROMPT,
                prompt,
            )?;
            t.set_fn(
                GhosttyTerminalOption::GHOSTTY_TERMINAL_OPT_RENDER_HOLD,
                hold,
            )?;
            t.set_fn(
                GhosttyTerminalOption::GHOSTTY_TERMINAL_OPT_COLOR_SCHEME,
                scheme,
            )?;
            t.set(
                GhosttyTerminalOption::GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_LINES,
                (&scrollback_lines as *const usize).cast(),
            )?;
            // The byte limit defaults to 10,000 bytes, a few hundred lines:
            // the line limit is the one meant, and this one only guards
            // memory against very wide, very styled history.
            t.set(
                GhosttyTerminalOption::GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_BYTES,
                (&SCROLLBACK_MAX_BYTES as *const usize).cast(),
            )?;
        }
        t.resize(cols, rows)?;
        Ok(t)
    }

    unsafe fn set(&mut self, option: GhosttyTerminalOption, value: *const c_void) -> Result<()> {
        // SAFETY: the caller passes the value type `option` documents.
        check("terminal_set", unsafe {
            ghostty_terminal_set(self.raw, option, value)
        })
    }

    unsafe fn set_fn<F: Copy>(
        &mut self,
        option: GhosttyTerminalOption,
        f: Option<F>,
    ) -> Result<()> {
        // A callback option takes the function pointer itself as its value.
        let f = f.expect("callbacks are set");
        // SAFETY: `F` is a function pointer, the size of a pointer.
        let value: *const c_void = unsafe { std::mem::transmute_copy(&f) };
        // SAFETY: the caller passes the callback type `option` documents.
        unsafe { self.set(option, value) }
    }

    /// Feeds the program's output to the emulator.
    ///
    /// It stops after each OSC string so a command mark among them is
    /// pinned to the cursor's position at that moment, not where the rest
    /// of the bytes leave it.
    pub fn write(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            // SAFETY: the handle is live; callbacks only touch the inbox;
            // the stop is a sized struct initialised with its size.
            let (consumed, reached) = unsafe {
                let mut stop: GhosttyTerminalWriteStop = std::mem::zeroed();
                stop.size = std::mem::size_of::<GhosttyTerminalWriteStop>();
                let r = ghostty_terminal_vt_write_until(
                    self.raw,
                    bytes.as_ptr(),
                    bytes.len(),
                    GhosttyTerminalBoundary::GHOSTTY_TERMINAL_BOUNDARY_OSC_END.0,
                    &mut stop,
                );
                if r == GhosttyResult::GHOSTTY_NO_VALUE {
                    // No boundary: it took everything.
                    (bytes.len(), 0)
                } else if r != GhosttyResult::GHOSTTY_SUCCESS {
                    // Refused before reading (a bad argument): write it whole.
                    ghostty_terminal_vt_write(self.raw, bytes.as_ptr(), bytes.len());
                    (bytes.len(), 0)
                } else {
                    // A boundary's byte is always consumed.
                    (stop.consumed.clamp(1, bytes.len()), stop.reached)
                }
            };
            if reached != 0 {
                self.pin_prompts();
            }
            bytes = &bytes[consumed..];
        }
        self.pin_prompts();
    }

    // Marks the cursor's row for every prompt event the last write raised
    // and has not yet been pinned.
    fn pin_prompts(&mut self) {
        // SAFETY: no callback runs outside `write`; the inbox is read and
        // written here between calls into libghostty-vt.
        let pending = std::mem::take(unsafe { &mut (*self.inbox).prompts });
        if pending.is_empty() {
            return;
        }
        // SAFETY: CURSOR_X outputs u16.
        let x = unsafe { self.get::<u16>(GhosttyTerminalData::GHOSTTY_TERMINAL_DATA_CURSOR_X) }
            .unwrap_or(0);
        for prompt in pending {
            let Ok(mark) = self.mark_cursor_row() else {
                continue;
            };
            // SAFETY: as above.
            unsafe { (*self.inbox).events.push(Event::Prompt { prompt, mark, x }) };
        }
    }

    /// Bytes the emulator answered on the program's behalf since the last
    /// call, to write to the program's input.
    pub fn take_replies(&mut self) -> Vec<u8> {
        // SAFETY: no callback runs outside `write`.
        std::mem::take(unsafe { &mut (*self.inbox).replies })
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        // SAFETY: as `take_replies`.
        std::mem::take(unsafe { &mut (*self.inbox).events })
    }

    /// The colours a program asking for them is told (OSC 10, 11, 12 and
    /// 4): the default foreground and background, the cursor's, and the
    /// 256-colour palette. Cells keep naming palette indices either way.
    pub fn set_colors(&mut self, colors: &Colors) -> Result<()> {
        let rgb = |c: Rgb| GhosttyColorRgb {
            r: c.0,
            g: c.1,
            b: c.2,
        };
        let fg = rgb(colors.foreground);
        let bg = rgb(colors.background);
        let cursor = rgb(colors.cursor);
        let palette: Vec<GhosttyColorRgb> = colors.palette.iter().map(|&c| rgb(c)).collect();
        // SAFETY: each option takes a pointer to the type given, read
        // during the call.
        unsafe {
            self.set(
                GhosttyTerminalOption::GHOSTTY_TERMINAL_OPT_COLOR_FOREGROUND,
                (&fg as *const GhosttyColorRgb).cast(),
            )?;
            self.set(
                GhosttyTerminalOption::GHOSTTY_TERMINAL_OPT_COLOR_BACKGROUND,
                (&bg as *const GhosttyColorRgb).cast(),
            )?;
            self.set(
                GhosttyTerminalOption::GHOSTTY_TERMINAL_OPT_COLOR_CURSOR,
                (&cursor as *const GhosttyColorRgb).cast(),
            )?;
            self.set(
                GhosttyTerminalOption::GHOSTTY_TERMINAL_OPT_COLOR_PALETTE,
                palette.as_ptr().cast(),
            )?;
        }
        Ok(())
    }

    /// Sets what a program asking for the colour scheme is told, and
    /// answers the bytes to send it now when it asked to hear of changes
    /// (mode 2031) and the scheme changed.
    pub fn set_dark(&mut self, dark: bool) -> Result<Vec<u8>> {
        // SAFETY: no callback runs outside `write`.
        let before = unsafe { &mut (*self.inbox).dark }.replace(dark);
        if before == Some(dark) || !self.mode(2031, false) {
            return Ok(Vec::new());
        }
        let scheme = if dark {
            GhosttyColorScheme::GHOSTTY_COLOR_SCHEME_DARK
        } else {
            GhosttyColorScheme::GHOSTTY_COLOR_SCHEME_LIGHT
        };
        // SAFETY: a pure encoding call.
        unsafe {
            encode_into(|buf, len, written| {
                ghostty_color_scheme_report_encode(scheme, buf, len, written)
            })
        }
    }

    /// Resizes to `cols` × `rows`, reflowing soft-wrapped lines.
    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        let (w, h) = CELL_PX;
        // SAFETY: the handle is live.
        check("terminal_resize", unsafe {
            ghostty_terminal_resize(self.raw, cols, rows, w, h)
        })
    }

    unsafe fn get<T: Default>(&self, data: GhosttyTerminalData) -> Option<T> {
        let mut out = T::default();
        // SAFETY: the caller names a `data` whose output type is `T`.
        let r = unsafe { ghostty_terminal_get(self.raw, data, (&mut out as *mut T).cast()) };
        (r == GhosttyResult::GHOSTTY_SUCCESS).then_some(out)
    }

    fn get_string(&self, data: GhosttyTerminalData) -> Option<String> {
        let mut s = GhosttyString {
            ptr: ptr::null(),
            len: 0,
        };
        // SAFETY: `data` is TITLE or PWD, whose output is a GhosttyString
        // borrowed from the terminal, copied before the next call.
        unsafe {
            let r = ghostty_terminal_get(self.raw, data, (&mut s as *mut GhosttyString).cast());
            if r != GhosttyResult::GHOSTTY_SUCCESS || s.ptr.is_null() || s.len == 0 {
                return None;
            }
            Some(String::from_utf8_lossy(std::slice::from_raw_parts(s.ptr, s.len)).into_owned())
        }
    }

    pub fn size(&self) -> (u16, u16) {
        // SAFETY: COLS and ROWS output u16.
        unsafe {
            (
                self.get::<u16>(GhosttyTerminalData::GHOSTTY_TERMINAL_DATA_COLS)
                    .unwrap_or(0),
                self.get::<u16>(GhosttyTerminalData::GHOSTTY_TERMINAL_DATA_ROWS)
                    .unwrap_or(0),
            )
        }
    }

    /// The window title the program last set (OSC 0 or 2).
    pub fn title(&self) -> Option<String> {
        self.get_string(GhosttyTerminalData::GHOSTTY_TERMINAL_DATA_TITLE)
    }

    /// The working directory the shell last reported (OSC 7), as a URL.
    pub fn pwd(&self) -> Option<String> {
        self.get_string(GhosttyTerminalData::GHOSTTY_TERMINAL_DATA_PWD)
    }

    /// The program switched to the alternate screen (a full-screen program
    /// such as an editor or a pager).
    pub fn alt_screen(&self) -> bool {
        // SAFETY: ACTIVE_SCREEN outputs GhosttyTerminalScreen.
        let screen =
            unsafe { self.get::<u32>(GhosttyTerminalData::GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN) };
        screen == Some(GhosttyTerminalScreen::GHOSTTY_TERMINAL_SCREEN_ALTERNATE.0)
    }

    /// Whether a DEC private mode (`ansi == false`) or ANSI mode is set.
    pub fn mode(&self, number: u16, ansi: bool) -> bool {
        let mut config = GhosttyTerminalModeConfig {
            mode: (number & 0x7FFF) | (u16::from(ansi) << 15),
            value: false,
        };
        // SAFETY: MODE reads and writes a GhosttyTerminalModeConfig.
        let r = unsafe {
            ghostty_terminal_get(
                self.raw,
                GhosttyTerminalData::GHOSTTY_TERMINAL_DATA_MODE,
                (&mut config as *mut GhosttyTerminalModeConfig).cast(),
            )
        };
        r == GhosttyResult::GHOSTTY_SUCCESS && config.value
    }

    /// The program wants pastes wrapped in bracketed-paste markers (2004).
    pub fn bracketed_paste(&self) -> bool {
        self.mode(2004, false)
    }

    /// Which mouse events the program asked for.
    pub fn mouse_tracking(&self) -> MouseTracking {
        if self.mode(1003, false) {
            MouseTracking::Any
        } else if self.mode(1002, false) {
            MouseTracking::Button
        } else if self.mode(1000, false) {
            MouseTracking::Normal
        } else if self.mode(9, false) {
            MouseTracking::X10
        } else {
            MouseTracking::None
        }
    }

    /// Lines of history above the screen.
    pub fn scrollback_rows(&self) -> usize {
        // SAFETY: SCROLLBACK_ROWS outputs size_t.
        unsafe { self.get::<usize>(GhosttyTerminalData::GHOSTTY_TERMINAL_DATA_SCROLLBACK_ROWS) }
            .unwrap_or(0)
    }

    /// The visible screen: every row, its cells and the cursor.
    pub fn screen(&mut self) -> Result<Screen> {
        let mut screen = Screen::default();
        // SAFETY: the handles are live and owned by `self`; borrowed render
        // state is copied out before the next update.
        unsafe {
            check(
                "render_state_update",
                ghostty_render_state_update(self.render, self.raw),
            )?;
            let mut cols: u16 = 0;
            check(
                "render_state_get(cols)",
                ghostty_render_state_get(
                    self.render,
                    GhosttyRenderStateData::GHOSTTY_RENDER_STATE_DATA_COLS,
                    (&mut cols as *mut u16).cast(),
                ),
            )?;
            screen.cols = cols;
            let mut cursor: GhosttyRenderStateCursor = std::mem::zeroed();
            cursor.size = std::mem::size_of::<GhosttyRenderStateCursor>();
            check(
                "render_state_get(cursor)",
                ghostty_render_state_get(
                    self.render,
                    GhosttyRenderStateData::GHOSTTY_RENDER_STATE_DATA_CURSOR,
                    (&mut cursor as *mut GhosttyRenderStateCursor).cast(),
                ),
            )?;
            if cursor.visible && cursor.viewport_has_value {
                screen.cursor = Some(Cursor {
                    x: cursor.viewport_x,
                    y: cursor.viewport_y,
                    shape: match cursor.visual_style {
                        GhosttyCursorStyle::GHOSTTY_CURSOR_STYLE_BAR => CursorShape::Bar,
                        GhosttyCursorStyle::GHOSTTY_CURSOR_STYLE_UNDERLINE => {
                            CursorShape::Underline
                        }
                        GhosttyCursorStyle::GHOSTTY_CURSOR_STYLE_BLOCK_HOLLOW => {
                            CursorShape::BlockHollow
                        }
                        _ => CursorShape::Block,
                    },
                    blinking: cursor.blinking,
                    password_input: cursor.password_input,
                });
            }
            let mut rows = self.rows;
            check(
                "render_state_get(rows)",
                ghostty_render_state_get(
                    self.render,
                    GhosttyRenderStateData::GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR,
                    (&mut rows as *mut GhosttyRenderStateRowIterator).cast(),
                ),
            )?;
            let mut utf8 = Vec::<u8>::with_capacity(16);
            while ghostty_render_state_row_iterator_next(self.rows) {
                let mut raw_row: GhosttyRow = 0;
                check(
                    "row_get(raw)",
                    ghostty_render_state_row_get(
                        self.rows,
                        GhosttyRenderStateRowData::GHOSTTY_RENDER_STATE_ROW_DATA_RAW,
                        (&mut raw_row as *mut GhosttyRow).cast(),
                    ),
                )?;
                let mut row = Row {
                    wrap: row_wraps(raw_row),
                    ..Row::default()
                };
                row.cells.reserve(cols as usize);
                let mut cells = self.cells;
                check(
                    "row_get(cells)",
                    ghostty_render_state_row_get(
                        self.rows,
                        GhosttyRenderStateRowData::GHOSTTY_RENDER_STATE_ROW_DATA_CELLS,
                        (&mut cells as *mut GhosttyRenderStateRowCells).cast(),
                    ),
                )?;
                while ghostty_render_state_row_cells_next(self.cells) {
                    let mut raw_cell: GhosttyCell = 0;
                    ghostty_render_state_row_cells_get(
                        self.cells,
                        GhosttyRenderStateRowCellsData::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_RAW,
                        (&mut raw_cell as *mut GhosttyCell).cast(),
                    );
                    let mut style: GhosttyStyle = std::mem::zeroed();
                    ghostty_style_default(&mut style);
                    ghostty_render_state_row_cells_get(
                        self.cells,
                        GhosttyRenderStateRowCellsData::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_STYLE,
                        (&mut style as *mut GhosttyStyle).cast(),
                    );
                    read_utf8(&mut utf8, |buf| {
                        ghostty_render_state_row_cells_get(
                            self.cells,
                            GhosttyRenderStateRowCellsData::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8,
                            (buf as *mut GhosttyBuffer).cast(),
                        )
                    });
                    row.push(&utf8, cell_width(raw_cell), Style::from_raw(&style));
                }
                screen.rows.push(row);
            }
        }
        Ok(screen)
    }

    /// Row `y` of the whole history, scrollback first (the screen's rows
    /// follow the scrollback's), or `None` past the end.
    pub fn history_row(&self, y: u32) -> Option<Row> {
        let (cols, _) = self.size();
        let mut row = Row::default();
        let mut utf8 = Vec::<u8>::with_capacity(16);
        for x in 0..cols {
            // SAFETY: the grid ref is used before any write changes the grid.
            unsafe {
                let mut r: GhosttyGridRef = std::mem::zeroed();
                let point = GhosttyPoint {
                    tag: GhosttyPointTag::GHOSTTY_POINT_TAG_SCREEN,
                    value: GhosttyPointValue {
                        coordinate: GhosttyPointCoordinate { x, y },
                    },
                };
                if ghostty_terminal_grid_ref(self.raw, point, &mut r)
                    != GhosttyResult::GHOSTTY_SUCCESS
                {
                    return None;
                }
                if x == 0 {
                    let mut raw_row: GhosttyRow = 0;
                    ghostty_grid_ref_row(&r, &mut raw_row);
                    row.wrap = row_wraps(raw_row);
                }
                let mut raw_cell: GhosttyCell = 0;
                ghostty_grid_ref_cell(&r, &mut raw_cell);
                let mut style: GhosttyStyle = std::mem::zeroed();
                ghostty_style_default(&mut style);
                ghostty_grid_ref_style(&r, &mut style);
                let mut cps = [0u32; 16];
                let mut n = 0usize;
                let res = ghostty_grid_ref_graphemes(&r, cps.as_mut_ptr(), cps.len(), &mut n);
                utf8.clear();
                if res == GhosttyResult::GHOSTTY_SUCCESS {
                    let mut s = String::new();
                    for &cp in &cps[..n.min(cps.len())] {
                        s.extend(char::from_u32(cp));
                    }
                    utf8.extend_from_slice(s.as_bytes());
                }
                row.push(&utf8, cell_width(raw_cell), Style::from_raw(&style));
            }
        }
        Some(row)
    }

    /// Plain text of the history's rows `first..=last` (as in
    /// [`Terminal::history_row`]), soft-wrapped lines joined.
    pub fn text_between(&self, first: u32, last: u32) -> Result<String> {
        let (cols, _) = self.size();
        // SAFETY: the grid refs are used before any write changes the grid.
        unsafe {
            let start = self.grid_ref(0, first)?;
            let end = self.grid_ref(cols.saturating_sub(1), last)?;
            let selection = GhosttySelection {
                start,
                end,
                rectangle: false,
            };
            self.format(&selection)
        }
    }

    unsafe fn grid_ref(&self, x: u16, y: u32) -> Result<GhosttyGridRef> {
        // SAFETY: the caller uses the ref before the grid changes.
        unsafe {
            let mut r: GhosttyGridRef = std::mem::zeroed();
            let point = GhosttyPoint {
                tag: GhosttyPointTag::GHOSTTY_POINT_TAG_SCREEN,
                value: GhosttyPointValue {
                    coordinate: GhosttyPointCoordinate { x, y },
                },
            };
            check(
                "terminal_grid_ref",
                ghostty_terminal_grid_ref(self.raw, point, &mut r),
            )?;
            Ok(r)
        }
    }

    fn format(&self, selection: &GhosttySelection) -> Result<String> {
        // SAFETY: the formatter borrows the terminal only within this call,
        // and the allocated text is copied and freed before returning.
        unsafe {
            let mut f: GhosttyFormatter = ptr::null_mut();
            check(
                "formatter_terminal_new",
                ghostty_formatter_terminal_new(ptr::null(), &mut f, self.raw),
            )?;
            let unwrap = true;
            let trim = true;
            let mut result = ghostty_formatter_set(
                f,
                GhosttyFormatterOption::GHOSTTY_FORMATTER_OPT_UNWRAP,
                (&unwrap as *const bool).cast(),
            );
            if result == GhosttyResult::GHOSTTY_SUCCESS {
                result = ghostty_formatter_set(
                    f,
                    GhosttyFormatterOption::GHOSTTY_FORMATTER_OPT_TRIM,
                    (&trim as *const bool).cast(),
                );
            }
            if result == GhosttyResult::GHOSTTY_SUCCESS {
                result = ghostty_formatter_set(
                    f,
                    GhosttyFormatterOption::GHOSTTY_FORMATTER_OPT_SELECTION,
                    (selection as *const GhosttySelection).cast(),
                );
            }
            let mut out: *mut u8 = ptr::null_mut();
            let mut len = 0usize;
            if result == GhosttyResult::GHOSTTY_SUCCESS {
                result = ghostty_formatter_format_alloc(f, ptr::null(), &mut out, &mut len);
            }
            ghostty_formatter_free(f);
            check("formatter_format", result)?;
            if out.is_null() || len == 0 {
                return Ok(String::new());
            }
            let text = String::from_utf8_lossy(std::slice::from_raw_parts(out, len)).into_owned();
            ghostty_free(ptr::null(), out, len);
            Ok(text)
        }
    }

    /// Marks the history row the cursor is on now, so its position can be
    /// found again as output scrolls it ([`Terminal::mark_row`]).
    pub fn mark_cursor_row(&mut self) -> Result<MarkId> {
        // SAFETY: the tracked ref is freed in `unmark` or `Drop`, before the
        // terminal.
        unsafe {
            let y = self
                .get::<u16>(GhosttyTerminalData::GHOSTTY_TERMINAL_DATA_CURSOR_Y)
                .unwrap_or(0);
            let point = GhosttyPoint {
                tag: GhosttyPointTag::GHOSTTY_POINT_TAG_ACTIVE,
                value: GhosttyPointValue {
                    coordinate: GhosttyPointCoordinate {
                        x: 0,
                        y: u32::from(y),
                    },
                },
            };
            let mut tracked: GhosttyTrackedGridRef = ptr::null_mut();
            check(
                "terminal_grid_ref_track",
                ghostty_terminal_grid_ref_track(self.raw, point, &mut tracked),
            )?;
            Ok(self.keep(tracked))
        }
    }

    /// Marks history row `y` (as in [`Terminal::history_row`]), so its
    /// position can be found again as output scrolls it.
    pub fn mark_history_row(&mut self, y: u32) -> Result<MarkId> {
        // SAFETY: the tracked ref is freed in `unmark` or `Drop`, before the
        // terminal.
        unsafe {
            let point = GhosttyPoint {
                tag: GhosttyPointTag::GHOSTTY_POINT_TAG_SCREEN,
                value: GhosttyPointValue {
                    coordinate: GhosttyPointCoordinate { x: 0, y },
                },
            };
            let mut tracked: GhosttyTrackedGridRef = ptr::null_mut();
            check(
                "terminal_grid_ref_track",
                ghostty_terminal_grid_ref_track(self.raw, point, &mut tracked),
            )?;
            Ok(self.keep(tracked))
        }
    }

    /// The history row a mark is on now, or `None` once the scrollback limit
    /// dropped it.
    pub fn mark_row(&self, mark: MarkId) -> Option<u32> {
        let tracked = (*self.marks.get(mark.0)?)?;
        // SAFETY: the tracked ref is live until `unmark`.
        unsafe {
            if !ghostty_tracked_grid_ref_has_value(tracked) {
                return None;
            }
            let mut p = GhosttyPointCoordinate { x: 0, y: 0 };
            let r = ghostty_tracked_grid_ref_point(
                tracked,
                GhosttyPointTag::GHOSTTY_POINT_TAG_SCREEN,
                &mut p,
            );
            (r == GhosttyResult::GHOSTTY_SUCCESS).then_some(p.y)
        }
    }

    // A mark's slot: a freed one again, so a long life of marks made and
    // dropped keeps the list as long as the most held at once.
    fn keep(&mut self, tracked: GhosttyTrackedGridRef) -> MarkId {
        if let Some(free) = self.marks.iter().position(Option::is_none) {
            self.marks[free] = Some(tracked);
            return MarkId(free);
        }
        self.marks.push(Some(tracked));
        MarkId(self.marks.len() - 1)
    }

    pub fn unmark(&mut self, mark: MarkId) {
        if let Some(slot) = self.marks.get_mut(mark.0)
            && let Some(tracked) = slot.take()
        {
            // SAFETY: taken from its slot, so freed once.
            unsafe { ghostty_tracked_grid_ref_free(tracked) }
        }
    }

    /// The bytes a key press sends to the program, in the encoding its
    /// modes ask for (cursor-key mode, the kitty keyboard protocol and so
    /// on). Empty for a key that sends nothing.
    pub fn encode_key(&mut self, press: &KeyPress<'_>) -> Result<Vec<u8>> {
        // SAFETY: the event's text points into `press`, used only within
        // this call.
        unsafe {
            check(
                "key_encoder_set_from_terminal",
                ghostty_key_encoder_set_from_terminal(self.key_encoder, self.raw),
            )?;
            let ev = self.key_event;
            check(
                "key_event_set_action",
                ghostty_key_event_set_action(ev, GhosttyKeyAction::GHOSTTY_KEY_ACTION_PRESS),
            )?;
            check(
                "key_event_set_key",
                ghostty_key_event_set_key(ev, press.key.raw()),
            )?;
            check(
                "key_event_set_mods",
                ghostty_key_event_set_mods(ev, press.mods.raw()),
            )?;
            check(
                "key_event_set_utf8",
                ghostty_key_event_set_utf8(
                    ev,
                    GhosttyString {
                        ptr: press.text.as_ptr(),
                        len: press.text.len(),
                    },
                ),
            )?;
            let unshifted = match press.key {
                Key::Letter(c) => c.to_ascii_lowercase() as u32,
                Key::Digit(c) => c as u32,
                Key::Space => ' ' as u32,
                _ => press.text.chars().next().map_or(0, |c| c as u32),
            };
            check(
                "key_event_set_unshifted_codepoint",
                ghostty_key_event_set_unshifted_codepoint(ev, unshifted),
            )?;
            let out = encode_into(|buf, len, written| {
                ghostty_key_encoder_encode(self.key_encoder, ev, buf, len, written)
            });
            // Don't keep a pointer into `press` past this call.
            ghostty_key_event_set_utf8(
                ev,
                GhosttyString {
                    ptr: ptr::null(),
                    len: 0,
                },
            );
            out
        }
    }

    /// The bytes a mouse event sends to the program, or nothing when its
    /// mouse mode doesn't report this event.
    pub fn encode_mouse(&mut self, event: &MouseEvent) -> Result<Vec<u8>> {
        let (w, h) = CELL_PX;
        let (cols, rows) = self.size();
        // SAFETY: the encoder and event are owned by `self`.
        unsafe {
            check(
                "mouse_encoder_set_from_terminal",
                ghostty_mouse_encoder_set_from_terminal(self.mouse_encoder, self.raw),
            )?;
            let size = GhosttyMouseEncoderSize {
                size: std::mem::size_of::<GhosttyMouseEncoderSize>(),
                screen_width: u32::from(cols) * w,
                screen_height: u32::from(rows) * h,
                cell_width: w,
                cell_height: h,
                padding_top: 0,
                padding_bottom: 0,
                padding_right: 0,
                padding_left: 0,
            };
            check(
                "mouse_encoder_set(size)",
                ghostty_mouse_encoder_set(
                    self.mouse_encoder,
                    GhosttyMouseEncoderOption::GHOSTTY_MOUSE_ENCODER_OPT_SIZE,
                    (&size as *const GhosttyMouseEncoderSize).cast(),
                ),
            )?;
            let ev = self.mouse_event;
            let action = match event.action {
                MouseAction::Press => GhosttyMouseAction::GHOSTTY_MOUSE_ACTION_PRESS,
                MouseAction::Release => GhosttyMouseAction::GHOSTTY_MOUSE_ACTION_RELEASE,
                MouseAction::Motion => GhosttyMouseAction::GHOSTTY_MOUSE_ACTION_MOTION,
            };
            check(
                "mouse_event_set_action",
                ghostty_mouse_event_set_action(ev, action),
            )?;
            match event.button {
                Some(button) => {
                    let raw = match button {
                        MouseButton::Left => GhosttyMouseButton::GHOSTTY_MOUSE_BUTTON_LEFT,
                        MouseButton::Middle => GhosttyMouseButton::GHOSTTY_MOUSE_BUTTON_MIDDLE,
                        MouseButton::Right => GhosttyMouseButton::GHOSTTY_MOUSE_BUTTON_RIGHT,
                        MouseButton::WheelUp => GhosttyMouseButton::GHOSTTY_MOUSE_BUTTON_FOUR,
                        MouseButton::WheelDown => GhosttyMouseButton::GHOSTTY_MOUSE_BUTTON_FIVE,
                    };
                    check(
                        "mouse_event_set_button",
                        ghostty_mouse_event_set_button(ev, raw),
                    )?;
                }
                None => check(
                    "mouse_event_clear_button",
                    ghostty_mouse_event_clear_button(ev),
                )?,
            }
            check(
                "mouse_event_set_mods",
                ghostty_mouse_event_set_mods(ev, event.mods.raw()),
            )?;
            let position = GhosttyMousePosition {
                x: (f32::from(event.col) + 0.5) * w as f32,
                y: (f32::from(event.row) + 0.5) * h as f32,
            };
            check(
                "mouse_event_set_position",
                ghostty_mouse_event_set_position(ev, position),
            )?;
            encode_into(|buf, len, written| {
                ghostty_mouse_encoder_encode(self.mouse_encoder, ev, buf, len, written)
            })
        }
    }

    /// The bytes a paste of `text` sends: bracketed when the program asked
    /// for it, with control characters that could end the bracket removed.
    pub fn encode_paste(&self, text: &str) -> Result<Vec<u8>> {
        let mut data = text.as_bytes().to_vec();
        let bracketed = self.bracketed_paste();
        // SAFETY: `data` is ours to modify in place, as the call may.
        unsafe {
            encode_into(|buf, len, written| {
                ghostty_paste_encode(
                    data.as_mut_ptr().cast(),
                    data.len(),
                    bracketed,
                    buf,
                    len,
                    written,
                )
            })
        }
    }

    /// The focus report to send when this terminal gains or loses focus,
    /// when the program asked for focus reports (mode 1004).
    pub fn encode_focus(&self, gained: bool) -> Result<Vec<u8>> {
        if !self.mode(1004, false) {
            return Ok(Vec::new());
        }
        let event = if gained {
            GhosttyFocusEvent::GHOSTTY_FOCUS_GAINED
        } else {
            GhosttyFocusEvent::GHOSTTY_FOCUS_LOST
        };
        // SAFETY: a pure encoding call.
        unsafe { encode_into(|buf, len, written| ghostty_focus_encode(event, buf, len, written)) }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // SAFETY: each handle is freed once, tracked refs before the terminal.
        unsafe {
            for tracked in self.marks.drain(..).flatten() {
                ghostty_tracked_grid_ref_free(tracked);
            }
            if !self.mouse_event.is_null() {
                ghostty_mouse_event_free(self.mouse_event);
            }
            if !self.mouse_encoder.is_null() {
                ghostty_mouse_encoder_free(self.mouse_encoder);
            }
            if !self.key_event.is_null() {
                ghostty_key_event_free(self.key_event);
            }
            if !self.key_encoder.is_null() {
                ghostty_key_encoder_free(self.key_encoder);
            }
            if !self.cells.is_null() {
                ghostty_render_state_row_cells_free(self.cells);
            }
            if !self.rows.is_null() {
                ghostty_render_state_row_iterator_free(self.rows);
            }
            if !self.render.is_null() {
                ghostty_render_state_free(self.render);
            }
            if !self.raw.is_null() {
                ghostty_terminal_free(self.raw);
            }
            drop(Box::from_raw(self.inbox));
        }
    }
}

/// Runs an encoder that writes into a caller's buffer, growing the buffer
/// when the encoder says it's out of space.
unsafe fn encode_into(
    mut encode: impl FnMut(*mut u8, usize, *mut usize) -> GhosttyResult,
) -> Result<Vec<u8>> {
    let mut buf = vec![0u8; 64];
    loop {
        let mut written = 0usize;
        let r = encode(buf.as_mut_ptr(), buf.len(), &mut written);
        if r == GhosttyResult::GHOSTTY_OUT_OF_SPACE {
            buf.resize(written.max(buf.len() * 2), 0);
            continue;
        }
        check("encode", r)?;
        buf.truncate(written);
        return Ok(buf);
    }
}

/// Reads a cell's UTF-8 text into `out` through a GhosttyBuffer getter.
unsafe fn read_utf8(out: &mut Vec<u8>, mut get: impl FnMut(&mut GhosttyBuffer) -> GhosttyResult) {
    out.clear();
    let mut buf = GhosttyBuffer {
        ptr: out.as_mut_ptr(),
        cap: out.capacity(),
        len: 0,
    };
    let mut r = get(&mut buf);
    if r == GhosttyResult::GHOSTTY_OUT_OF_SPACE {
        out.reserve(buf.len);
        buf = GhosttyBuffer {
            ptr: out.as_mut_ptr(),
            cap: out.capacity(),
            len: 0,
        };
        r = get(&mut buf);
    }
    if r == GhosttyResult::GHOSTTY_SUCCESS {
        // SAFETY: the getter wrote `len` bytes, within `cap`.
        unsafe { out.set_len(buf.len.min(out.capacity())) }
    }
}

/// Whether the row soft-wraps onto the next.
unsafe fn row_wraps(raw: GhosttyRow) -> bool {
    let mut wrap = false;
    // SAFETY: WRAP outputs bool.
    unsafe {
        ghostty_row_get(
            raw,
            GhosttyRowData::GHOSTTY_ROW_DATA_WRAP,
            (&mut wrap as *mut bool).cast(),
        );
    }
    wrap
}

unsafe fn cell_width(raw: GhosttyCell) -> Width {
    let mut wide = GhosttyCellWide::GHOSTTY_CELL_WIDE_NARROW;
    // SAFETY: WIDE outputs GhosttyCellWide.
    unsafe {
        ghostty_cell_get(
            raw,
            GhosttyCellData::GHOSTTY_CELL_DATA_WIDE,
            (&mut wide as *mut GhosttyCellWide).cast(),
        );
    }
    Width::from_raw(wide)
}

// The callbacks run inside `ghostty_terminal_vt_write`, on the writing thread,
// with the inbox as their userdata.
unsafe extern "C" fn on_write_pty(
    _: GhosttyTerminal,
    ud: *mut c_void,
    data: *const u8,
    len: usize,
) {
    // SAFETY: `ud` is the terminal's inbox; `data` is `len` readable bytes.
    unsafe {
        (*ud.cast::<Inbox>())
            .replies
            .extend_from_slice(std::slice::from_raw_parts(data, len));
    }
}

unsafe extern "C" fn on_render_hold(_: GhosttyTerminal, ud: *mut c_void, held: bool) {
    // SAFETY: as `on_write_pty`.
    unsafe { (*ud.cast::<Inbox>()).events.push(Event::RenderHold(held)) }
}

unsafe extern "C" fn on_color_scheme(
    _: GhosttyTerminal,
    ud: *mut c_void,
    out: *mut GhosttyColorScheme,
) -> bool {
    // SAFETY: as `on_write_pty`; `out` is writable for this call.
    unsafe {
        match (*ud.cast::<Inbox>()).dark {
            Some(dark) => {
                *out = if dark {
                    GhosttyColorScheme::GHOSTTY_COLOR_SCHEME_DARK
                } else {
                    GhosttyColorScheme::GHOSTTY_COLOR_SCHEME_LIGHT
                };
                true
            }
            None => false,
        }
    }
}

unsafe extern "C" fn on_prompt(
    _: GhosttyTerminal,
    ud: *mut c_void,
    event: *const GhosttyTerminalSemanticPrompt,
) {
    // SAFETY: as `on_write_pty`; `event` is valid for this call.
    unsafe {
        let e = &*event;
        let prompt = match e.kind {
            GhosttySemanticPromptKind::GHOSTTY_SEMANTIC_PROMPT_PROMPT_START => Prompt::PromptStart,
            GhosttySemanticPromptKind::GHOSTTY_SEMANTIC_PROMPT_INPUT_START => Prompt::InputStart,
            GhosttySemanticPromptKind::GHOSTTY_SEMANTIC_PROMPT_OUTPUT_START => {
                Prompt::OutputStart {
                    command: (!e.command.ptr.is_null() && e.command.len > 0).then(|| {
                        String::from_utf8_lossy(std::slice::from_raw_parts(
                            e.command.ptr,
                            e.command.len,
                        ))
                        .into_owned()
                    }),
                }
            }
            GhosttySemanticPromptKind::GHOSTTY_SEMANTIC_PROMPT_COMMAND_END => Prompt::CommandEnd {
                exit_code: e.has_exit_code.then_some(e.exit_code),
            },
            _ => return,
        };
        (*ud.cast::<Inbox>()).prompts.push(prompt);
    }
}

#[cfg(test)]
mod tests;

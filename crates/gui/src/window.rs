//! What a window and the toolkit say to each other.
//!
//! A window holds a [`Content`] and calls it; the toolkit holds a [`Window`]
//! and asks things of it. Neither knows which system it is on.
//!
//! Every place that crosses is in the window's pixels from the top left of
//! its content, whatever the system counts in: only the toolkit knows points.
//! Time is counted from any fixed moment and only ever passed in.
//!
//! A system calls a window at awkward moments: asking where a word is while
//! the window is being told to take the keyboard, say. So a [`Content`] is
//! called through `&self` at any time, from inside [`Window::ask`] too. What
//! it is told then waits its turn; what it is asked is answered at once, from
//! the last finished layout for places, and from the field as it stands for
//! words.
//!
//! A window's round is: tell the content what happened; look at
//! [`Content::wants`]; when `wants().frame` is due, at the next refresh, take
//! [`Content::frame`] and draw it. It draws nothing otherwise.

use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

pub use accesskit;

pub use crate::access::{for_fingers, page_name};
use crate::el::Pad;
use crate::geom::{Point, Rect, Round, Size};
use crate::paint::Frame;

/// Time since a moment the window picked.
pub type Time = Duration;

/// What a process does about its own life, on any system. Every call is on
/// the thread that has the windows, and each of them is looked at again after.
pub trait Life {
    /// As people know the app. On Windows one app of a name runs for each
    /// person at a time.
    fn name(&self) -> &str;
    /// Ready for windows.
    fn started(&self);
    /// It was started again while it ran, or clicked in the Dock with no
    /// window in sight.
    fn reopened(&self);
    /// The person closed the window of this name. It is kept, to show again.
    fn closed(&self, window: &str);
    /// The last thing before the process ends.
    fn quitting(&self);
    /// The app asked to be woken, once or many times.
    fn woken(&self);
}

/// How a window is first put up.
#[derive(Clone, Copy, Debug)]
pub struct Opening {
    /// Tells the app's windows apart, and is what the window's place and size
    /// are remembered under.
    pub name: &'static str,
    /// The content's size in points, the first time.
    pub size: Size,
    /// How tall in points the content draws its own title row, with the
    /// system's buttons in it. Without one the window has the system's title
    /// bar.
    pub title_row: Option<f32>,
}

/// How the window stands on its system. Told whole, first of all and whenever
/// any of it changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Around {
    pub width: u32,
    pub height: u32,
    /// Pixels to a point: 2 on most Macs, 1, 1.25, 1.5 and so on in Windows.
    pub scale: f32,
    /// The room the system's own window buttons take at the left and at the
    /// right of the title row; nothing in full screen, or where they stand in
    /// a bar of their own.
    pub buttons: [f32; 2],
    pub dark: bool,
    pub more_contrast: bool,
    pub reduced_motion: bool,
    pub scroll_bars: ScrollBars,
    pub bounce: Bounce,
    /// It has the keyboard, and is drawn as the window in front.
    pub active: bool,
    /// Shortcuts are made with Command rather than Control.
    pub command: bool,
    pub phone: Phone,
}

impl Around {
    /// How far in from each side what has to be seen and reached stands, in
    /// points: past the system's bars and cutouts, and over the keyboard.
    pub fn clear(&self) -> Pad {
        let Phone {
            edges: [top, right, bottom, left],
            keyboard,
            ..
        } = self.phone;
        [top, right, bottom.max(keyboard), left].map(|px| px / self.scale)
    }

    /// [`Phone::kept`] in points.
    pub fn kept(&self) -> f32 {
        self.phone.kept / self.scale
    }
}

/// What only a page on a phone has around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phone {
    /// How far in from the top, right, bottom and left the system's bars, the
    /// screen's cutouts and its rounded corners reach over the page.
    pub edges: [f32; 4],
    /// How much of the top one the page takes back as it goes under it: a
    /// large title's. What scrolls does not come to rest with half of it gone.
    pub title: f32,
    /// Room over the page's beginning that is out of sight until it is pulled
    /// in, for what the system shows there: its search field.
    pub above: f32,
    /// Room to leave over what scrolls and can be read again by a pull, now:
    /// the system shows there that this goes on.
    pub kept: f32,
    /// How far that is pulled past its beginning before it gives way: UIKit
    /// lets go of a list as far as its spinner is tall.
    pub free: f32,
    /// How far up from the bottom the keyboard covers it, now: it is told
    /// anew for every frame while the keyboard moves.
    pub keyboard: f32,
    /// How large the person reads: 1 is the system's usual size.
    pub text: f32,
    pub fingers: Fingers,
}

impl Phone {
    /// Nothing around it, and no phone.
    pub const NONE: Self = Self {
        edges: [0.0; 4],
        title: 0.0,
        above: 0.0,
        kept: 0.0,
        free: 0.0,
        keyboard: 0.0,
        text: 1.0,
        fingers: Fingers::Apple,
    };
}

/// Whose ways a touch screen has: how far a finger strays before it scrolls,
/// how what it lets go coasts and gives way at an end, and how large what it
/// is to hit has to be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fingers {
    #[default]
    Apple,
    Android,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollBars {
    /// Over what scrolls, while it scrolls.
    #[default]
    Overlay,
    /// Always there, with room of their own.
    Always,
}

/// How what scrolls gives way past its ends, under fingers and to a coast.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bounce {
    /// Far and softly, as on a Mac.
    #[default]
    Long,
    /// A tenth of its height at most, and quickly back: what Edge and
    /// Settings do in Windows.
    Short,
}

/// Something that happened to the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// The pointer, or a finger, moved to here.
    Moved(Point),
    /// It left the window with no button held. While one is held the window
    /// keeps telling where it is, outside its edges too.
    Left,
    Down(Press),
    Up(Press),
    Scroll(Scroll),
    /// The one finger that is the page's.
    Touch(Touch),
    /// A key went down, or repeats. One an input method or the system's menu
    /// took is not told, nor is what a key typed: that goes to the field
    /// ([`Typing::replace`]).
    Key(KeyPress),
    /// Which of these are held, whenever that changes.
    Modifiers(Modifiers),
    /// Files dragged over the window from outside it.
    Drag(Drag),
    /// The answer to [`Ask::Paste`], or a paste the system began itself.
    Pasted(Clip),
    /// An item was chosen, by its number.
    Chosen(u32),
    /// The answer to [`Ask::CanPaste`].
    CanPaste(bool),
    /// The menu asked for with [`Ask::Menu`] went away, with a choice or not,
    /// or the system put away the one in [`Wants::over_words`] by itself.
    MenuClosed,
    /// A page took the keyboard, by a press in it.
    PageHasKeys(u64),
    /// Tab went past a page's last control, or Shift Tab past its first.
    LeftPage {
        page: u64,
        back: bool,
    },
    /// A view of the system's own wants to be so tall at the width it has.
    PageTall {
        page: u64,
        height: f32,
    },
    /// It let the keyboard go, as a phone's field does when its keyboard is
    /// dragged away.
    PageLostKeys(u64),
    /// Back to the top, as a tap on an iPhone's status bar asks: of the
    /// largest list there is.
    ToTop,
    /// Something a screen reader was told to do.
    Access(accesskit::ActionRequest),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    pub at: Point,
    pub button: Button,
    /// 2 for the second press of a double click, as the system counts them.
    pub clicks: u32,
    pub modifiers: Modifiers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Button {
    #[default]
    Main,
    /// The one that asks for a menu.
    Second,
    Middle,
    Back,
    Forward,
}

/// A finger on a touch screen. It is no pointer: it is over nothing before it
/// comes down, and what it means is only known by what it does next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    pub at: Point,
    /// When the screen felt it, which is some time before the window is told.
    /// How fast a finger went is told by this.
    pub when: Time,
    pub how: Touching,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touching {
    Down,
    Moved,
    Up,
    /// The system has taken it for something of its own: going back, a menu,
    /// a second finger. What it was about to do here is not done.
    Taken,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroll {
    pub at: Point,
    /// How far what is shown moves, in pixels: below zero down is towards the
    /// end. A wheel's notch is turned into pixels by the window, which knows
    /// how many lines the person set.
    pub by: Point,
    pub how: Scrolling,
}

/// What scrolls. Past an edge the toolkit follows fingers with resistance and
/// springs back by itself once they lift; the first momentum past an edge is
/// the push of its bounce, and the rest is let go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scrolling {
    /// A wheel's notches.
    Wheel,
    /// Fingers on the pad. Resting there, with `by` zero, stops a coast.
    Fingers,
    /// They left it; `by` is zero.
    Lifted,
    /// Coasting after them.
    Momentum,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    /// The Mac's Command, the Windows key.
    pub command: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyPress {
    pub key: Key,
    pub modifiers: Modifiers,
    pub repeat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// What the key types in the person's layout with nothing held.
    Char(char),
    Enter,
    Tab,
    Space,
    Escape,
    Backspace,
    Delete,
    Insert,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
    /// The one beside the right Control on many keyboards: opens the menu the
    /// pointer's second button would.
    Menu,
}

/// Files, a picture or words dragged here from elsewhere.
#[derive(Clone, Debug, PartialEq)]
pub enum Drag {
    Over {
        at: Point,
        /// There is a folder among the files.
        folders: bool,
        /// There are only words, which are for a field and nothing else.
        words: bool,
    },
    Left,
    Dropped {
        at: Point,
        clip: Clip,
    },
}

/// What is on the clipboard. What is pasted may have only the first of these
/// that is there.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub text: Option<String>,
    pub files: Vec<PathBuf>,
    /// A picture, as a PNG file.
    pub picture: Option<Vec<u8>>,
    /// What a field copied, for itself alone: its words with the chips among
    /// them. Kept beside the words that others paste.
    pub own: Option<Vec<u8>>,
}

/// Something the window is to do once.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Copy(Clip),
    /// Answered with [`Input::Pasted`].
    Paste,
    /// Whether there are words on the clipboard, which the system tells with
    /// no question to the person. Answered with [`Input::CanPaste`]. Only what
    /// is under a finger asks.
    CanPaste,
    /// Opens a menu with its corner here. It is of this, where something was
    /// pressed for it, or of the place alone.
    Menu {
        items: Vec<MenuItem>,
        at: Point,
        of: Option<Rect>,
    },
    /// The press being held moves the window.
    DragWindow,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuItem {
    Line,
    /// What the items after it are, up to the next line or title.
    Title(String),
    Item {
        /// Given back in [`Input::Chosen`].
        number: u32,
        name: String,
        /// Why it cannot be chosen now. Such an item is drawn dimmed.
        off: Option<String>,
        ticked: bool,
        shortcut: Option<Shortcut>,
        /// A line under the name.
        more: Option<String>,
        /// It deletes something, or is to be chosen with care.
        warns: bool,
        /// It is one of the system's own commands, which go to whatever has
        /// the keyboard, a page or a panel of the system's too. Told as
        /// chosen only while that is the content.
        edit: Option<Edit>,
    },
    Under {
        name: String,
        items: Vec<MenuItem>,
    },
}

/// A menu and what it is about.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuOf {
    pub items: Vec<MenuItem>,
    pub of: Round,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
    /// Brings what is selected, or the caret, back into sight.
    Reveal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub key: Key,
    pub modifiers: Modifiers,
}

impl Shortcut {
    /// As the Mac writes it, or else as Windows does.
    pub fn said(&self, mac: bool) -> String {
        let held = self.modifiers;
        let signs = match mac {
            true => [
                (held.control, "⌃"),
                (held.alt, "⌥"),
                (held.shift, "⇧"),
                (held.command, "⌘"),
            ],
            false => [
                (held.control, "Ctrl+"),
                (held.alt, "Alt+"),
                (held.shift, "Shift+"),
                (held.command, "Win+"),
            ],
        };
        let signs = signs.into_iter().filter(|(is, _)| *is);
        let signs: String = signs.map(|(_, sign)| sign).collect();
        signs
            + &match self.key {
                Key::Char(it) => it.to_uppercase().to_string(),
                Key::F(number) => format!("F{number}"),
                Key::Up if mac => "↑".into(),
                Key::Down if mac => "↓".into(),
                Key::Left if mac => "←".into(),
                Key::Right if mac => "→".into(),
                Key::Enter if mac => "↩".into(),
                Key::Escape => "Esc".into(),
                Key::Delete => "Del".into(),
                Key::Insert => "Ins".into(),
                Key::PageUp => "PgUp".into(),
                Key::PageDown => "PgDn".into(),
                key => format!("{key:?}"),
            }
    }
}

/// The key with nothing held.
impl From<Key> for Shortcut {
    fn from(key: Key) -> Self {
        Self {
            key,
            modifiers: Modifiers::default(),
        }
    }
}

/// What the content wants of its window for as long as it says so. A window
/// compares it with what it last did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wants {
    /// When the next frame is wanted, if one is; a moment already past means
    /// the next refresh.
    pub frame: Option<Time>,
    pub cursor: Cursor,
    pub keyboard: Keyboard,
    /// The menu bar, where the system has one, but for the items every app of
    /// the system has (about, hide, quit, minimise): the window adds those,
    /// in the menus named like the app, "Window" and "Help". Its items are numbered
    /// together with those of a menu that is open. The toolkit takes their
    /// shortcuts from [`Input::Key`] itself where the system has none.
    pub menus: Rc<Vec<MenuItem>>,
    /// The menu beside words a finger has selected, or where it tapped to
    /// paste, for as long as it is to be there: not while they are being
    /// selected, or scrolled.
    pub over_words: Option<MenuOf>,
    /// Where a finger that moves an end of what is selected has it, and the
    /// caret there: the finger covers the words it goes by.
    pub under_finger: Option<(Point, Rect)>,
    /// Where a finger that comes down is there to drag something of the
    /// content's, even at an edge of the screen the system has gestures of its
    /// own from: the ends of selected words, and what is drawn on.
    pub grips: Vec<Rect>,
    /// Moves each time a finger is to feel a tick, as when it takes a word by
    /// resting on it.
    pub ticks: u32,
    /// Moves each time there is something to say to a screen reader, and what
    /// that was last.
    pub announced: (u32, Rc<str>),
    /// There is more above what shows at its top, for a bar of the system's
    /// that looks otherwise over what goes under it.
    pub scrolled: bool,
    pub title: String,
    /// The least size the content works at.
    pub least: Size,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Arrow,
    Hand,
    Text,
    /// Between two columns.
    Columns,
}

/// Who takes what is typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keyboard {
    /// The window, as keys. No input method is wanted.
    #[default]
    Keys,
    /// The field in [`Content::typing`].
    Field(FieldNow),
    /// A web page, or another view of the system's, has its focus, and its keys are its own. The
    /// window still takes those that are a shortcut in [`Wants::menus`], and
    /// tells them as [`Input::Key`].
    Page(u64),
}

/// Which field has the keyboard and how it stands. An input method that did
/// not make a change itself is told when `words` or `place` moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FieldNow {
    pub field: u64,
    /// Moves with its words.
    pub words: u64,
    /// Moves with its selection, and with where it is on screen.
    pub place: u64,
}

/// What is at a place in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Under {
    /// The toolkit's own: presses go to it.
    Content,
    /// Empty room in the title row, which moves the window.
    Title,
    /// A web page or another view of the system's, with nothing drawn over it
    /// here.
    Page(u64),
}

/// The inside of a window.
pub trait Content {
    fn around(&self, around: Around, now: Time);
    fn input(&self, input: Input, now: Time);
    /// The screen at this moment. The same one as last time when nothing
    /// moved, which need not be drawn again.
    fn frame(&self, now: Time) -> Rc<Frame>;
    fn wants(&self) -> Wants;
    fn under(&self, at: Point) -> Under;
    /// The menu of what a finger is held on here. The system asks as the
    /// finger comes down, since it times the hold itself and lifts what the
    /// menu is of from the page; it then takes the touch. An item chosen is
    /// told as [`Input::Chosen`].
    fn menu(&self, _at: Point) -> Option<MenuOf> {
        None
    }
    /// Whether something here can be moved sideways by a finger, to show more
    /// of what is on its left and on its right: a swipe that way is not the
    /// system's to go back with. One from the very edge of the screen is.
    fn sideways(&self, _at: Point) -> [bool; 2] {
        [false; 2]
    }
    /// Where what goes up and down here begins, from the top, and how much of
    /// it has gone past that: a system fades what is under its bar, and only
    /// once something is. None where nothing here does.
    fn gone_under(&self, _at: Point) -> Option<[f32; 2]> {
        None
    }
    /// Whether what goes up and down here moves by all of it as the room under
    /// it shrinks, or grows by up to `by` pixels.
    fn moves_with_its_room(&self, _at: Point, _by: f32) -> bool {
        false
    }
    /// How tall all of it would be at the width it has, with room for what it
    /// scrolls: a sheet is no taller than what is in it.
    fn tall(&self) -> f32 {
        0.0
    }
    /// Whether something here would take what is dragged over it now.
    fn takes_drag(&self) -> bool;
    /// The field with the keyboard, while [`Wants::keyboard`] says there is
    /// one.
    fn typing(&self) -> Option<Rc<dyn Typing>>;
    /// Everything on screen for a screen reader, whole. Asked for only while
    /// one listens.
    fn access(&self) -> accesskit::TreeUpdate;
}

/// A text field as an input method sees it. Places in its words count UTF-16
/// units, as both systems do.
pub trait Typing {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn words(&self, range: Range<usize>) -> String;
    fn selection(&self) -> Selection;
    /// What is being composed, underlined and not yet the person's.
    fn composing(&self) -> Option<Range<usize>>;
    /// Around these words, or the caret where the range is empty: on their
    /// first line, where they run over several.
    fn place(&self, range: Range<usize>) -> Rect;
    fn nearest(&self, at: Point) -> usize;
    /// Puts these words in place of a range; with none given, of what is
    /// being composed, or else of the selection. Ends the composing.
    fn replace(&self, range: Option<Range<usize>>, with: &str);
    /// The same, with the words still being composed, and what is selected
    /// within them.
    fn compose(&self, range: Option<Range<usize>>, with: &str, selected: Range<usize>);
    /// Marks words already there as being composed again.
    fn recompose(&self, range: Range<usize>);
    /// What is being composed stays as it is.
    fn finish(&self);
    /// It is no text but takes what is typed as it comes, as a terminal does:
    /// between words being composed a key that types nothing is its own
    /// before the input method's, and a letter held down repeats rather than
    /// offering its accents.
    fn raw(&self) -> bool {
        false
    }
    fn select(&self, selection: Selection);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Where it began.
    pub from: usize,
    /// Where the caret is.
    pub to: usize,
}

/// The system's side.
pub trait Window {
    fn ask(&self, ask: Ask);
}

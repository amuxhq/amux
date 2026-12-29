//! How a screen is written: functions from a value to a description of what
//! is on screen.
//!
//! ```ignore
//! fn title_row(menu: &MenuView) -> El {
//!     row([
//!         icon_button(Icon::PanelLeft, "Hide sidebar", &menu.sidebar),
//!         label(&menu.title),
//!     ])
//! }
//! ```
//!
//! A description has no memory and no callbacks. Pressing something returns
//! the action it was given. What must outlast a description (the pointer
//! being over something, a scroll's place, a field) the toolkit keeps by the
//! element's [`Id`].

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::Location;
use std::rc::Rc;
use std::sync::Arc;

use accesskit::Role;

use crate::brush::{Brush, Drawing};
use crate::color::Shade;
use crate::geom::{Point, Rect, Size};
use crate::layout::{Laid, Placing, Shop};
use crate::list::{Listed, Rolled, RowId};
use crate::paint::Pixels;
use crate::pick::Reads;
use crate::sideways::{Aside, Sideways};
use crate::swipe::Swipe;
use crate::text::{Cut, HOLE, Lines, Paragraph, Shaped, Span};
use crate::window::{Ask, Clip, Cursor, Edit, Input, KeyPress, Modifiers, Shortcut, Time, Typing};

/// What tells one element from the others for as long as it is on screen: its
/// own key if it was given one, or else its place among its siblings, within
/// its parent's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id(pub u64);

impl Id {
    pub const ROOT: Self = Self(1);

    pub fn within(self, key: impl Hash) -> Self {
        let mut hash = DefaultHasher::new();
        (self.0, key).hash(&mut hash);
        Self(hash.finish())
    }
}

/// Something a person can do, that they cannot now and why, or nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum Offer<A> {
    /// Not on screen at all.
    Hidden,
    Off(String),
    Ready(A),
}

impl<A> Offer<A> {
    pub fn ready(&self) -> Option<&A> {
        match self {
            Self::Ready(action) => Some(action),
            Self::Hidden | Self::Off(_) => None,
        }
    }
}

/// An item of a menu the system draws.
#[derive(Clone, Debug, PartialEq)]
pub enum Item<A> {
    Line,
    /// What the items after it are, up to the next line or title.
    Title(String),
    Do(Choice<A>),
    /// One of the system's own commands for words, done by whatever has the
    /// keyboard or is selected.
    Edit {
        name: String,
        edit: Edit,
        on: bool,
        shortcut: Option<Shortcut>,
    },
    /// Does something with the words selected, wherever they are; nothing
    /// while none are.
    Words {
        name: String,
        offer: Offer<OfWords<A>>,
        shortcut: Option<Shortcut>,
    },
    Under(String, Vec<Item<A>>),
}

/// Something to choose in a menu.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice<A> {
    pub name: String,
    pub offer: Offer<A>,
    pub ticked: bool,
    pub shortcut: Option<Shortcut>,
    /// A line under the name, which a phone's menus have.
    pub more: Option<String>,
    /// It deletes something, or is to be chosen with care: a phone's menu has
    /// it in red.
    pub warns: bool,
}

impl<A> Item<A> {
    pub fn new(name: impl Into<String>, offer: Offer<A>) -> Self {
        Self::Do(Choice {
            name: name.into(),
            offer,
            ticked: false,
            shortcut: None,
            more: None,
            warns: false,
        })
    }

    pub fn ticked(self, ticked: bool) -> Self {
        self.with(|it| it.ticked = ticked)
    }

    pub fn keys(self, shortcut: Option<Shortcut>) -> Self {
        self.with(|it| it.shortcut = shortcut)
    }

    pub fn more(self, more: Option<String>) -> Self {
        self.with(|it| it.more = more)
    }

    pub fn warns(self, warns: bool) -> Self {
        self.with(|it| it.warns = warns)
    }

    fn with(mut self, set: impl FnOnce(&mut Choice<A>)) -> Self {
        if let Self::Do(it) = &mut self {
            set(it);
        }
        self
    }
}

/// What is done with some words.
pub struct OfWords<A>(Rc<dyn Fn(String) -> A>);

impl<A> OfWords<A> {
    pub fn new(does: impl Fn(String) -> A + 'static) -> Self {
        Self(Rc::new(does))
    }

    pub fn of(&self, words: String) -> A {
        (self.0)(words)
    }
}

impl<A> Clone for OfWords<A> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<A> fmt::Debug for OfWords<A> {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str("OfWords")
    }
}

impl<A> PartialEq for OfWords<A> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What came of an input.
pub struct Came<A> {
    pub actions: Vec<A>,
    pub asks: Vec<Ask>,
    /// A menu to open, with its corner here.
    pub menu: Option<(Vec<Item<A>>, Point)>,
}

impl<A> Default for Came<A> {
    fn default() -> Self {
        Self {
            actions: Vec::new(),
            asks: Vec::new(),
            menu: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Len {
    /// As large as what is in it.
    #[default]
    Fit,
    /// A share of the room left.
    Grow,
    Exactly(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Middle,
    End,
    /// From one side to the other.
    Stretch,
}

/// Room inside the edges: top, right, bottom, left.
pub type Pad = [f32; 4];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub color: Shade,
    /// The blur's standard deviation.
    pub soft: f32,
    pub down: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Style {
    pub width: Len,
    pub height: Len,
    pub least: Size,
    pub most: Size,
    pub pad: Pad,
    pub gap: f32,
    /// Where its kids stand across it, and where it stands across its parent.
    pub cross: Option<Align>,
    pub side: Option<Align>,
    pub level: Option<Align>,
    /// It keeps its natural width where there is too little room.
    pub stiff: bool,
    pub fill: Option<[Shade; 2]>,
    pub hover: Option<Shade>,
    pub held: Option<Shade>,
    /// What its words or icon turn to while the control around them is
    /// hovered.
    pub hover_ink: Option<Shade>,
    pub border: Option<(f32, Shade)>,
    pub focus_border: Option<Shade>,
    pub radii: [f32; 4],
    pub shadow: Option<Shadow>,
    pub fade: f32,
    pub beside_glance: f32,
    pub clips: bool,
    pub hover_group: bool,
    pub on_hover: bool,
    pub off_hover: bool,
    pub over_more: bool,
    pub on_drag: bool,
    pub moves_window: bool,
    pub unfelt: bool,
    /// What scrolls sideways in it does from anywhere on it.
    pub slides_whole: bool,
    pub leads_to_field: bool,
    pub leads_across: bool,
    pub fades: Option<Shade>,
    /// How long its width, height and fade take to come to a new value.
    pub eases: Option<Time>,
    /// They take that long only as this becomes another.
    pub cause: Option<u64>,
    /// How long it takes to come on screen, and to leave it.
    pub comes: Option<Time>,
    pub breathes: Option<Time>,
    /// The shade it is lit up in, and what for.
    pub flashes: Option<(Shade, u64)>,
    /// For how long after a press it is there, or is not.
    pub pressed: Option<(Time, bool)>,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            width: Len::Fit,
            height: Len::Fit,
            least: Size::default(),
            most: Size {
                width: f32::INFINITY,
                height: f32::INFINITY,
            },
            pad: [0.0; 4],
            gap: 0.0,
            cross: None,
            side: None,
            level: None,
            stiff: false,
            fill: None,
            hover: None,
            held: None,
            hover_ink: None,
            border: None,
            focus_border: None,
            radii: [0.0; 4],
            shadow: None,
            fade: 1.0,
            beside_glance: 1.0,
            clips: false,
            hover_group: false,
            on_hover: false,
            off_hover: false,
            over_more: false,
            on_drag: false,
            moves_window: false,
            unfelt: false,
            slides_whole: false,
            leads_to_field: false,
            leads_across: false,
            fades: None,
            eases: None,
            cause: None,
            comes: None,
            breathes: None,
            flashes: None,
            pressed: None,
        }
    }
}

/// Where something that floats stands beside what it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beside {
    /// Below it where there is room, or else above; the other way round.
    pub below: bool,
    pub align: Align,
}

/// Where what [opens](El::opens) stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    /// Beside what opened it.
    Beside(Beside),
    /// To its right, or its left where there is no room: their tops level,
    /// their middles or their bottoms.
    After(Align),
    /// In the middle of the window, which is dimmed behind it.
    Middle,
}

impl From<Beside> for Opens {
    fn from(beside: Beside) -> Self {
        Self::Beside(beside)
    }
}

/// Something over the rest of the screen.
pub(crate) struct Floating<A, What> {
    pub stands: Opens,
    pub until: Until<A>,
    pub what: What,
}

/// How long something stays open.
#[derive(Clone)]
pub(crate) enum Until<A> {
    /// Until the app takes it away, which a press outside it asks for.
    /// With nothing to ask, only the app takes it away.
    Dismissed(Option<A>),
    /// While the pointer is over what it belongs to, once it has rested there
    /// for so long, or over it.
    Left(Time),
}

/// A part of a screen, described.
#[must_use]
pub struct El<A> {
    pub(crate) kind: Kind<A>,
    pub(crate) style: Style,
    pub(crate) says: Says<A>,
    pub(crate) key: Option<u64>,
    /// The key is its id, whatever it is in.
    pub(crate) anywhere: bool,
    pub(crate) float: Option<Box<Floating<A, El<A>>>>,
}

/// What an element is to the person, apart from how it looks.
pub(crate) struct Says<A> {
    pub press: Option<Offer<A>>,
    pub press_aside: Option<A>,
    /// Instead, soon after a press.
    pub press_again: Option<A>,
    /// A finger that rests on it does it again and again.
    pub repeats: bool,
    /// Pressing it moves the keyboard: to the page of this number, or away.
    pub hands_keys: Option<Option<u64>>,
    /// Opens when pressed.
    pub menu: Vec<Item<A>>,
    /// Opens with the pointer's second button.
    pub second: Vec<Item<A>>,
    /// For a screen reader alone, beside what the menus have.
    pub by_reader: Vec<Item<A>>,
    pub name: Option<String>,
    pub help: Option<String>,
    pub role: Option<Role>,
    /// It can be on or off, and is this.
    pub on: Option<bool>,
    pub takes_keys: Option<Id>,
    pub first: bool,
    pub has_keys: Option<A>,
    pub appears: Option<A>,
    pub pointed: Option<A>,
    pub left: Option<A>,
    /// Presses it from anywhere in the topmost layer.
    pub key: Option<Shortcut>,
    pub drops: Option<Drops<A>>,
    pub drops_only_folders: bool,
    pub drags: Option<Rc<dyn Fn(Point) -> A>>,
    pub keys: Option<Keys<A>>,
    pub types: Option<Types<A>>,
    pub every_key: Option<A>,
    /// What is in it is selected as one text, with what a menu over the
    /// selection offers.
    pub selects: Option<Option<Picks<A>>>,
    /// Not part of what is selected around it.
    pub aside: bool,
    pub for_pointer: bool,
    /// A screen reader is not told of it or of what is in it.
    pub unsaid: bool,
    /// Words to say to a screen reader whenever it is something else, and
    /// what.
    pub announces: Option<(Id, Rc<str>)>,
    /// Tab does not stop at it.
    pub passed_by: bool,
    /// Tab stops at it while it has more than shows.
    pub read_by_key: bool,
    /// The row that stays where it is as this is pressed.
    pub holds: Option<RowId>,
    /// What copying puts between the words above it and its own.
    pub joined: Option<&'static str>,
    pub links: Vec<Rc<Link<A>>>,
    /// The line of source that made it.
    pub from: &'static Location<'static>,
}

impl<A> Says<A> {
    fn nothing(from: &'static Location<'static>) -> Self {
        Self {
            press: None,
            press_aside: None,
            press_again: None,
            repeats: false,
            hands_keys: None,
            menu: Vec::new(),
            second: Vec::new(),
            by_reader: Vec::new(),
            name: None,
            help: None,
            role: None,
            on: None,
            key: None,
            drops: None,
            drops_only_folders: false,
            drags: None,
            keys: None,
            types: None,
            every_key: None,
            takes_keys: None,
            first: false,
            has_keys: None,
            appears: None,
            pointed: None,
            left: None,
            selects: None,
            aside: false,
            for_pointer: false,
            unsaid: false,
            announces: None,
            passed_by: false,
            read_by_key: false,
            holds: None,
            joined: None,
            links: Vec::new(),
            from,
        }
    }
}

/// The menu for selected words.
pub(crate) type Picks<A> = Rc<dyn Fn(&str) -> Vec<Item<A>>>;

/// Words that do something when pressed.
pub struct Link<A> {
    pub press: Offer<A>,
    /// Where it leads.
    pub help: String,
    /// Opens with the pointer's second button.
    pub menu: Vec<Item<A>>,
}

type Drops<A> = Rc<dyn Fn(Clip) -> A>;
type Keys<A> = Rc<dyn Fn(&KeyPress) -> Option<A>>;
type Types<A> = Rc<dyn Fn(String) -> Option<A>>;

/// How something placed by hand places it, and says how wide it is.
#[derive(Clone)]
pub(crate) struct Hand {
    pub place: Rc<dyn Fn(&mut Placing<'_>) -> f32>,
    pub widths: Option<Widths>,
}

type Widths = Rc<dyn Fn(&mut Placing<'_>) -> (f32, f32)>;

pub(crate) enum Kind<A> {
    Nothing,
    Row(Vec<El<A>>),
    Column(Vec<El<A>>),
    Layers(Vec<El<A>>),
    Hand(Vec<El<A>>, Hand),
    Words(Paragraph, Vec<El<A>>),
    Mark(Drawing, Shade),
    Picture(Arc<Pixels>),
    Page(u64),
    Scroll(Box<El<A>>),
    /// What is in it, and whether it opens on its end.
    Sideways(Box<El<A>>, bool),
    /// A row, what is before it, so many, and what is after it.
    Swiped(Vec<El<A>>, usize),
    List(Rc<dyn Listed<A>>),
    Slot(Box<dyn AnyFilling<A>>, Vec<El<A>>),
}

impl<A> El<A> {
    #[track_caller]
    fn new(kind: Kind<A>) -> Self {
        Self::from(kind, Location::caller())
    }

    pub(crate) fn from(kind: Kind<A>, from: &'static Location<'static>) -> Self {
        Self {
            kind,
            style: Style::default(),
            says: Says::nothing(from),
            key: None,
            anywhere: false,
            float: None,
        }
    }

    pub fn is_nothing(&self) -> bool {
        matches!(self.kind, Kind::Nothing)
    }

    /// Its own name among its siblings, for one that comes, goes or moves
    /// among them and has something kept for it.
    pub fn id(mut self, key: impl Hash) -> Self {
        self.key = Some(Id::ROOT.within(key).0);
        self
    }

    /// The same thing wherever on the screen it is moved to.
    pub fn id_anywhere(mut self, id: Id) -> Self {
        (self.key, self.anywhere) = (Some(id.0), true);
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.style.width = Len::Exactly(width);
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.style.height = Len::Exactly(height);
        self
    }

    pub fn size(self, width: f32, height: f32) -> Self {
        self.width(width).height(height)
    }

    /// Takes a share of the width its parent has left.
    pub fn grow(mut self) -> Self {
        self.style.width = Len::Grow;
        self
    }

    /// Takes a share of the height its parent has left.
    pub fn grow_down(mut self) -> Self {
        self.style.height = Len::Grow;
        self
    }

    pub fn least(mut self, width: f32, height: f32) -> Self {
        self.style.least = Size { width, height };
        self
    }

    pub fn most_width(mut self, width: f32) -> Self {
        self.style.most.width = width;
        self
    }

    pub fn most_height(mut self, height: f32) -> Self {
        self.style.most.height = height;
        self
    }

    pub fn pad(self, by: f32) -> Self {
        self.pads([by; 4])
    }

    pub fn pad_xy(self, x: f32, y: f32) -> Self {
        self.pads([y, x, y, x])
    }

    pub fn pads(mut self, pad: Pad) -> Self {
        self.style.pad = pad;
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.style.gap = gap;
        self
    }

    /// Where its kids stand across it. A row has them in the middle and
    /// everything else from side to side, unless told.
    pub fn cross(mut self, align: Align) -> Self {
        self.style.cross = Some(align);
        self
    }

    /// Where it stands from left to right in a column or among layers.
    pub fn side(mut self, align: Align) -> Self {
        self.style.side = Some(align);
        self
    }

    /// Where it stands from top to bottom in a row or among layers.
    pub fn level(mut self, align: Align) -> Self {
        self.style.level = Some(align);
        self
    }

    /// Keeps its width where its row is too narrow; what is not stiff gives
    /// way first.
    pub fn stiff(mut self) -> Self {
        self.style.stiff = true;
        self
    }

    pub fn fill(mut self, shade: Shade) -> Self {
        self.style.fill = Some([shade; 2]);
        self
    }

    /// From one shade at the top to another at the bottom.
    pub fn fade_down(mut self, top: Shade, bottom: Shade) -> Self {
        self.style.fill = Some([top, bottom]);
        self
    }

    /// Its fill while the pointer is over it.
    pub fn hover(mut self, shade: Shade) -> Self {
        self.style.hover = Some(shade);
        self
    }

    /// Its fill while it is held down.
    pub fn held(mut self, shade: Shade) -> Self {
        self.style.held = Some(shade);
        self
    }

    pub fn hover_ink(mut self, shade: Shade) -> Self {
        self.style.hover_ink = Some(shade);
        self
    }

    pub fn border(mut self, width: f32, shade: Shade) -> Self {
        self.style.border = Some((width, shade));
        self
    }

    /// What its border turns to while something in it has the keyboard.
    pub fn focus_border(mut self, shade: Shade) -> Self {
        self.style.focus_border = Some(shade);
        self
    }

    pub fn round(self, radius: f32) -> Self {
        self.rounds([radius; 4])
    }

    /// Top left, top right, bottom right, bottom left.
    pub fn rounds(mut self, radii: [f32; 4]) -> Self {
        self.style.radii = radii;
        self
    }

    pub fn shadow(mut self, shadow: Shadow) -> Self {
        self.style.shadow = Some(shadow);
        self
    }

    /// How strongly it and all in it are drawn. Each thing is faded for
    /// itself, so where two overlap the lower shows through.
    pub fn fade(mut self, by: f32) -> Self {
        self.style.fade = by;
        self
    }

    /// It and all in it larger or smaller, words and the room around them
    /// alike. A list, a page or a slot within it is not.
    pub fn scaled(mut self, by: f32) -> Self {
        if by == 1.0 {
            return self;
        }
        let style = &mut self.style;
        for length in [&mut style.width, &mut style.height] {
            if let Len::Exactly(length) = length {
                *length *= by;
            }
        }
        for size in [&mut style.least, &mut style.most] {
            *size = Size {
                width: size.width * by,
                height: size.height * by,
            };
        }
        style.pad = style.pad.map(|pad| pad * by);
        style.gap *= by;
        style.radii = style.radii.map(|radius| radius * by);
        if let Some((width, _)) = &mut style.border {
            *width *= by;
        }
        let all = |kids: Vec<Self>| kids.into_iter().map(|kid| kid.scaled(by)).collect();
        self.kind = match self.kind {
            Kind::Row(kids) => Kind::Row(all(kids)),
            Kind::Column(kids) => Kind::Column(all(kids)),
            Kind::Layers(kids) => Kind::Layers(all(kids)),
            Kind::Hand(kids, Hand { place, widths }) => {
                let hand = Hand {
                    place: Rc::new(move |room| room.scaled(by, |room| place(room)) * by),
                    widths: widths.map(|widths| -> Widths {
                        Rc::new(move |room| {
                            let (least, natural) = room.scaled(by, |room| widths(room));
                            (least * by, natural * by)
                        })
                    }),
                };
                Kind::Hand(all(kids), hand)
            }
            Kind::Words(mut words, kids) => {
                words.leading *= by;
                for span in &mut words.spans {
                    span.set.size *= by;
                }
                Kind::Words(words, all(kids))
            }
            Kind::Scroll(kid) => Kind::Scroll(Box::new(kid.scaled(by))),
            Kind::Sideways(kid, end) => Kind::Sideways(Box::new(kid.scaled(by)), end),
            Kind::Swiped(kids, before) => Kind::Swiped(all(kids), before),
            kind => kind,
        };
        self
    }

    /// Nothing in it shows outside it.
    pub fn clip(mut self) -> Self {
        self.style.clips = true;
        self
    }

    /// What in it is drawn [`Self::on_hover`] shows while the pointer is
    /// anywhere over this.
    pub fn hover_group(mut self) -> Self {
        self.style.hover_group = true;
        self
    }

    /// Shows only while the [`Self::hover_group`] around it is hovered, or
    /// something in the group has the keyboard by Tab. Its room is kept.
    pub fn on_hover(mut self) -> Self {
        self.style.on_hover = true;
        self
    }

    /// Shows only while [`Self::on_hover`] in the same place does not.
    pub fn off_hover(mut self) -> Self {
        self.style.off_hover = true;
        self
    }

    /// Is there only while the list before it among its siblings has rows out
    /// of sight below.
    pub fn over_more(mut self) -> Self {
        self.style.over_more = true;
        self
    }

    /// A press on it, where nothing else takes it, moves the window.
    pub fn moves_window(mut self) -> Self {
        self.style.moves_window = true;
        self
    }

    /// It is only drawn: the pointer is over what lies under it.
    pub fn unfelt(mut self) -> Self {
        self.style.unfelt = true;
        self
    }

    /// Shows only while files are held over the [`Self::drops`] around it,
    /// where they would come to it. It takes nothing itself.
    pub fn on_drag(mut self) -> Self {
        self.style.on_drag = true;
        self
    }

    /// Its width, height and fade come to a new value over this long, rather
    /// than at once. So does a height that is only as large as what is in it,
    /// but for a new width, which is followed at once.
    pub fn eases(mut self, over: Time) -> Self {
        self.style.eases = Some(over);
        self
    }

    /// The same, but only as `cause` becomes another: a new value it has while
    /// the cause is the same is taken at once. So an edge keeps up with the
    /// pointer that drags it and with the window's, and moves there slowly
    /// when a press sends it.
    pub fn slides(mut self, over: Time, cause: impl Hash) -> Self {
        self.style.eases = Some(over);
        self.style.cause = Some(Id::ROOT.within(cause).0);
        self
    }

    /// Fades in when it comes to a screen already there, and out when it is no
    /// longer described: the toolkit keeps it that long. In a row its width
    /// opens and closes with it, and in a column its height; the first in
    /// either slides past the near edge, any other past the far one. On its
    /// way out nothing in it can be pressed, tabbed to or read out.
    ///
    /// It is for one in a row, in a column, among layers, or
    /// [opened](Self::opens), and tells what comes back from what is new by
    /// its [`Self::id`].
    pub fn comes_and_goes(mut self, over: Time) -> Self {
        self.style.comes = Some(over);
        self
    }

    /// Fades down and up again, taking this long for both. It moves nothing,
    /// so it goes on for who asked for less motion: still, it would say that
    /// nothing is happening.
    pub fn breathes(mut self, over: Time) -> Self {
        self.style.breathes = Some(over);
        self
    }

    /// It is lit up in this shade for a moment, once for each cause: from
    /// when the first thing with that cause comes into sight, so what comes
    /// later is not lit again.
    pub fn flashes(mut self, shade: Shade, cause: impl Hash) -> Self {
        self.style.flashes = Some((shade, Id::ROOT.within(cause).0));
        self
    }

    /// Shows only for this long after the control around it was pressed, to
    /// say that it did what it does. Its room is kept.
    pub fn after_press(mut self, long: Time) -> Self {
        self.style.pressed = Some((long, true));
        self
    }

    /// The other way round: what [`Self::after_press`] stands in for.
    pub fn until_press(mut self, long: Time) -> Self {
        self.style.pressed = Some((long, false));
        self
    }

    /// What is done when it comes into sight: fetches what it is to show.
    /// Done again if it comes back after it was let go of.
    pub fn appears(mut self, action: A) -> Self {
        self.says.appears = Some(action);
        self
    }

    /// What is done as the pointer comes onto it.
    pub fn pointed(mut self, action: A) -> Self {
        self.says.pointed = Some(action);
        self
    }

    /// What is done as the pointer leaves it.
    pub fn left(mut self, action: A) -> Self {
        self.says.left = Some(action);
        self
    }

    /// What pressing it does. With nothing to do it is not on screen at all;
    /// while it cannot be done, its help says why.
    pub fn press(mut self, offer: Offer<A>) -> Self {
        match offer {
            Offer::Hidden => self.kind = Kind::Nothing,
            offer => self.says.press = Some(offer),
        }
        self
    }

    /// What pressing it does with the key for shortcuts held, Command or
    /// Control: a link opened beside what is read, say.
    pub fn press_aside(mut self, action: A) -> Self {
        self.says.press_aside = Some(action);
        self
    }

    /// The key that presses it wherever the keyboard is, unless what has it
    /// takes that key. While something is open over the screen, only the
    /// keys of what is in that do anything.
    pub fn key(mut self, key: impl Into<Shortcut>) -> Self {
        self.says.key = Some(key.into());
        self
    }

    /// What files or a picture let go over it do, where nothing nearer takes
    /// them.
    pub fn drops(mut self, does: impl Fn(Clip) -> A + 'static) -> Self {
        self.says.drops = Some(Rc::new(does));
        self
    }

    /// The same for an area that only has a use for folders: it shows itself
    /// while there is one among what is held over it. It is given all that is
    /// let go.
    pub fn drops_folders(mut self, does: impl Fn(Clip) -> A + 'static) -> Self {
        self.says.drops_only_folders = true;
        self.drops(does)
    }

    /// Dragging it from side to side does this at every step, with where its
    /// top left corner would come to if it followed the pointer.
    pub fn drags(mut self, does: impl Fn(Point) -> A + 'static) -> Self {
        self.says.drags = Some(Rc::new(does));
        self
    }

    /// It takes the keyboard, by Tab or by a press where nothing in it takes
    /// that, and says what a key does while this or something in it has it.
    /// What a field in it makes of a key comes first, and Return or Space on
    /// a button in it presses that.
    pub fn keys(mut self, keys: impl Fn(&KeyPress) -> Option<A> + 'static) -> Self {
        self.says.keys = Some(Rc::new(keys));
        self
    }

    /// What is typed while this itself has the keyboard, though it is no
    /// field. An input method's words come once they are finished. With none
    /// for them they are lost.
    pub fn types(mut self, types: impl Fn(String) -> Option<A> + 'static) -> Self {
        self.says.types = Some(Rc::new(types));
        self
    }

    /// What is done at every key pressed, wherever the keyboard is: it waits
    /// until the person has stopped typing, and till then a key that comes to
    /// it or to a button in it does nothing else. What is typed into a field
    /// in it is written there.
    pub fn every_key(mut self, action: A) -> Self {
        self.says.every_key = Some(action);
        self
    }

    /// Of a [`scroll`]: an end with more past it fades into this, which is
    /// what is behind it.
    pub fn fades(mut self, into: Shade) -> Self {
        self.style.fades = Some(into);
        self
    }

    /// What scrolls sideways in it does so from anywhere on it: a card's head
    /// and the room around its words read as part of what is moved.
    pub fn slides_whole(mut self) -> Self {
        self.style.slides_whole = true;
        self
    }

    /// Its columns lead on from one to the next: what the pointer crosses in
    /// one on its way to the next is not [pointed at](Self::pointed).
    pub fn leads_across(mut self) -> Self {
        self.style.leads_across = true;
        self
    }

    /// A press on it, where nothing in it takes that, gives the keyboard to
    /// the first field in it.
    pub fn leads_to_field(mut self) -> Self {
        self.style.leads_to_field = true;
        self
    }

    /// What the second press of two in a row does; the first does what one
    /// press does, at once.
    pub fn press_again(mut self, action: A) -> Self {
        self.says.press_again = Some(action);
        self
    }

    /// Pressed, it brings the keyboard to the view of the app's own with this
    /// number ([`hosted`]), or puts it away.
    pub fn hands_keys(mut self, to: Option<u64>) -> Self {
        self.says.hands_keys = Some(to);
        self
    }

    /// What a press does is done again and again while a finger stays.
    pub fn repeats(mut self) -> Self {
        self.says.repeats = true;
        self
    }

    /// Opens a menu when pressed.
    pub fn menu(mut self, items: Vec<Item<A>>) -> Self {
        self.says.menu = items;
        self
    }

    /// What a hand does to it some other way than by a press or a menu, for a
    /// screen reader to offer by name.
    pub fn by_reader(mut self, items: Vec<Item<A>>) -> Self {
        self.says.by_reader = items;
        self
    }

    /// Opens a menu with the pointer's second button.
    pub fn second_menu(mut self, items: Vec<Item<A>>) -> Self {
        self.says.second = items;
        self
    }

    /// What it is called, where that is not the words in it.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.says.name = Some(name.into());
        self
    }

    /// Drawn only: what it says is said by something else, so a screen reader
    /// is told of neither it nor what is in it.
    pub fn unsaid(mut self) -> Self {
        self.says.unsaid = true;
        self
    }

    /// A screen reader says `words` each time `what` is something else than
    /// it was, on an element that was there before: not as a page opens.
    pub fn announces(mut self, what: impl Hash, words: impl Into<String>) -> Self {
        let what = Id::ROOT.within(what);
        self.says.announces = Some((what, words.into().into()));
        self
    }

    /// Shown after the pointer rests on it.
    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.says.help = Some(help.into());
        self
    }

    /// Takes the keyboard, once for as long as the cause is the same: a
    /// screen that is only drawn again does not take it back from where the
    /// person went.
    pub fn takes_keys(mut self, cause: Option<impl Hash>) -> Self {
        self.says.takes_keys = cause.map(|cause| Id::ROOT.within(cause));
        self
    }

    /// Has the keyboard as what it is in [opens](El::opens), where that has no
    /// text field: Return does this until the person goes elsewhere.
    pub fn first(mut self) -> Self {
        self.says.first = true;
        self
    }

    /// Said as the keyboard comes to this, or to something in it that has
    /// nothing of its own to say.
    pub fn has_keys(mut self, says: A) -> Self {
        self.says.has_keys = Some(says);
        self
    }

    /// Whether it is on, for something pressed to turn it on or off, or the
    /// one chosen, for a tab or an option of a list.
    pub fn on(mut self, on: bool) -> Self {
        self.says.on = Some(on);
        self
    }

    /// Pressing it opens and closes what is under it, and that is open or not.
    pub fn folds(self, open: bool) -> Self {
        self.on(open).role(Role::DisclosureTriangle)
    }

    pub fn role(mut self, role: Role) -> Self {
        self.says.role = Some(role);
        self
    }

    /// Pressing it keeps this row of the list it is in where it is, until the
    /// reader moves the list: what it asks for may come a good while later.
    /// Without this it is the row pressed that stays, through what changes at
    /// once.
    pub fn holds(mut self, row: RowId) -> Self {
        self.says.holds = Some(row);
        self
    }

    /// All the words in it can be selected, across the elements they are in,
    /// and copied as one text.
    pub fn selects(mut self) -> Self {
        self.says.selects = Some(None);
        self
    }

    /// The same, and a menu over the selected words offers these before
    /// Copy. Beside a finger's selection, where there is room for few, Copy is
    /// first, and what comes after a line here is after all the others.
    pub fn selects_with(mut self, menu: impl Fn(&str) -> Vec<Item<A>> + 'static) -> Self {
        self.says.selects = Some(Some(Rc::new(menu)));
        self
    }

    /// Its words are not selected with those around it: they are only drawn
    /// there.
    pub fn aside(mut self) -> Self {
        self.says.aside = true;
        self
    }

    /// Only the pointer presses it: Tab passes it by and a screen reader is
    /// not told of it, because it stands on every one of many rows and the
    /// keyboard does the same in another way.
    pub fn for_pointer(mut self) -> Self {
        self.says.for_pointer = true;
        self
    }

    /// Tab passes it by, as it does every radio button but the one chosen:
    /// the arrows go to it from there. A screen reader is still told of it.
    pub fn passed_by(mut self, passed: bool) -> Self {
        self.says.passed_by = passed;
        self
    }

    /// Of what scrolls: Tab stops at it while there is more of it than
    /// shows, so that the keys that scroll reach the rest. For what has
    /// nothing in it to press and has to be read all the same.
    pub fn read_by_key(mut self) -> Self {
        self.says.read_by_key = true;
        self
    }

    /// What copying puts between the words before it and its own. Without
    /// this it is a tab in a row, and a new line anywhere else.
    pub fn joined(mut self, by: &'static str) -> Self {
        self.says.joined = Some(by);
        self
    }

    /// What its words lead to, by the number a [`Span::link`] has.
    pub fn links(mut self, links: impl IntoIterator<Item = Link<A>>) -> Self {
        self.says.links = links.into_iter().map(Rc::new).collect();
        self
    }

    /// A card for a glance: it stands beside this once the pointer has rested
    /// here for `rests`, and stays while that is here or over the card, or on
    /// its way there across others that have one. What is in it can be
    /// pressed. It takes no keyboard and leaves the rest of the screen as it
    /// is. A press here puts it away until the pointer comes again, or shows
    /// it at once where this does nothing when pressed.
    ///
    /// It has to have a [fill](Self::fill), or the pointer is not over it but
    /// over what lies behind.
    pub fn glances(mut self, stands: impl Into<Opens>, rests: Time, card: El<A>) -> Self {
        self.float = Some(Box::new(Floating {
            stands: stands.into(),
            until: Until::Left(rests),
            what: card,
        }));
        self
    }

    /// How strongly it is drawn while the card of another that
    /// [glances](Self::glances) is open, so that the one the card is of
    /// stands out: the bars of a chart.
    pub fn beside_glance(mut self, by: f32) -> Self {
        self.style.beside_glance = by;
        self
    }

    /// Something over the screen that has to be done with first: a popover,
    /// a sheet. Until it is gone nothing below it is pressed, tabbed to or
    /// read out. Escape, or a press outside it, does `dismissed`, and nothing
    /// where that is `None`. It takes the keyboard, for its first text field
    /// where it has one, else for what [has it at first](El::first), and gives
    /// it back when it goes. With [`nothing`] in it nothing is open.
    pub fn opens(mut self, stands: Opens, dismissed: impl Into<Option<A>>, what: El<A>) -> Self {
        self.float = Some(Box::new(Floating {
            stands,
            until: Until::Dismissed(dismissed.into()),
            what,
        }));
        self
    }

    /// The most lines its words take.
    pub fn lines(mut self, most: usize) -> Self {
        if let Kind::Words(said, _) = &mut self.kind {
            said.lines = Some(most);
        }
        self
    }

    /// Words on one line, cut at their start where they do not fit.
    pub fn cut_start(mut self) -> Self {
        if let Kind::Words(said, _) = &mut self.kind {
            (said.lines, said.cut) = (Some(1), Cut::Start);
        }
        self
    }

    /// The same, cut in their middle: an address, whose ends both tell.
    pub fn cut_middle(mut self) -> Self {
        if let Kind::Words(said, _) = &mut self.kind {
            (said.lines, said.cut) = (Some(1), Cut::Middle);
        }
        self
    }

    /// Where lines of words shorter than the room for them stand.
    pub fn lines_stand(mut self, align: Align) -> Self {
        if let Kind::Words(said, _) = &mut self.kind {
            said.align = align;
        }
        self
    }

    /// More room between lines of words.
    pub fn leading(mut self, leading: f32) -> Self {
        if let Kind::Words(said, _) = &mut self.kind {
            said.leading = leading;
        }
        self
    }
}

/// Nothing: no room, and no gap beside it.
#[track_caller]
pub fn nothing<A>() -> El<A> {
    El::new(Kind::Nothing)
}

#[track_caller]
pub fn maybe<A, T>(value: Option<T>, then: impl FnOnce(T) -> El<A>) -> El<A> {
    match value {
        Some(value) => then(value),
        None => nothing(),
    }
}

#[track_caller]
pub fn row<A>(kids: impl IntoIterator<Item = El<A>>) -> El<A> {
    El::new(Kind::Row(kids.into_iter().collect()))
}

#[track_caller]
pub fn column<A>(kids: impl IntoIterator<Item = El<A>>) -> El<A> {
    El::new(Kind::Column(kids.into_iter().collect()))
}

/// One over another, the last on top.
#[track_caller]
pub fn layers<A>(kids: impl IntoIterator<Item = El<A>>) -> El<A> {
    El::new(Kind::Layers(kids.into_iter().collect()))
}

/// Placed by hand: `place` puts each kid somewhere in the room there is, and
/// says how tall all of it is. It must depend on nothing that can change
/// while the screen around it is the same.
#[track_caller]
pub fn by_hand<A>(
    kids: impl IntoIterator<Item = El<A>>,
    place: impl Fn(&mut Placing<'_>) -> f32 + 'static,
) -> El<A> {
    let hand = Hand {
        place: Rc::new(place),
        widths: None,
    };
    El::new(Kind::Hand(kids.into_iter().collect(), hand))
}

/// The same, where what is around it needs to know how wide it is: `widths`
/// says the least it works in, and what it would like.
#[track_caller]
pub fn by_hand_wide<A>(
    kids: impl IntoIterator<Item = El<A>>,
    widths: impl Fn(&mut Placing<'_>) -> (f32, f32) + 'static,
    place: impl Fn(&mut Placing<'_>) -> f32 + 'static,
) -> El<A> {
    let hand = Hand {
        place: Rc::new(place),
        widths: Some(Rc::new(widths)),
    };
    El::new(Kind::Hand(kids.into_iter().collect(), hand))
}

/// Room that takes what is left of its row or column.
#[track_caller]
pub fn space<A>() -> El<A> {
    El::new(Kind::Layers(Vec::new())).grow()
}

#[track_caller]
pub fn words<A>(span: Span) -> El<A> {
    rich([span])
}

/// Words of several kinds that wrap as one.
#[track_caller]
pub fn rich<A>(spans: impl IntoIterator<Item = Span>) -> El<A> {
    rich_with(spans, [])
}

/// The same, with elements among the words: each stands in the next
/// [`Span::hole`], which takes its size.
#[track_caller]
pub fn rich_with<A>(
    spans: impl IntoIterator<Item = Span>,
    kids: impl IntoIterator<Item = El<A>>,
) -> El<A> {
    let said = Paragraph::of(spans.into_iter().collect());
    El::new(Kind::Words(said, kids.into_iter().collect()))
}

/// An icon in a square this wide.
#[track_caller]
pub fn mark<A>(drawing: Drawing, side: f32, ink: Shade) -> El<A> {
    El::new(Kind::Mark(drawing, ink)).size(side, side)
}

/// A picture, at the size its element is given.
#[track_caller]
pub fn picture<A>(pixels: Arc<Pixels>) -> El<A> {
    El::new(Kind::Picture(pixels))
}

/// The place of a web page, by its number.
#[track_caller]
pub fn page<A>(page: u64) -> El<A> {
    El::new(Kind::Page(page)).grow().grow_down()
}

/// The place of another view the system draws, by a number no page has: the
/// field one types in on a phone. It is as tall as that view last said it is
/// ([`Input::PageTall`]), within the most it is given.
#[track_caller]
pub fn hosted<A>(view: u64) -> El<A> {
    El::new(Kind::Page(view)).grow()
}

/// Scrolls up and down what is taller than it. Where it is scrolled to is
/// kept by its key, so what is another thing to the person needs another key:
/// one chat would otherwise open where the last one was left.
#[track_caller]
pub fn scroll<A>(key: impl Hash, what: El<A>) -> El<A> {
    let el = El::new(Kind::Scroll(Box::new(what)));
    el.id(key).grow_down().clip()
}

/// Scrolls sideways what cannot be as narrow as its room. It is as tall as
/// what is in it, and what goes more down than sideways scrolls what is
/// around it. Where it is scrolled to is kept by its key.
#[track_caller]
pub fn sideways<A>(key: impl Hash, what: El<A>) -> El<A> {
    let el = El::new(Kind::Sideways(Box::new(what), false));
    el.id(key).clip()
}

/// The same, opened on its end: the last of it is what it is about, and the
/// rest leads there.
#[track_caller]
pub fn sideways_from_end<A>(key: impl Hash, what: El<A>) -> El<A> {
    let el = El::new(Kind::Sideways(Box::new(what), true));
    el.id(key).clip()
}

/// A row a finger pulls aside. As it goes to the right it shows what can be
/// done with it that stands `before` it, and as it goes to the left what
/// stands `after` it, each of them something pressed. The first of each side
/// is at the edge, and a swipe all the way does it; Android's rows have only
/// that one, under them. One row stands open at a time, until something else
/// is touched.
#[track_caller]
pub fn swiped<A>(row: El<A>, before: Vec<El<A>>, after: Vec<El<A>>) -> El<A> {
    let count = before.len();
    let all = [row].into_iter().chain(before).chain(after);
    El::new(Kind::Swiped(all.collect(), count))
}

/// Something with a life of its own, made once and kept by its key: a text
/// field, a terminal. What it holds goes with the key, so the draft of
/// another chat needs another one.
#[track_caller]
pub fn slot<A: 'static, F: Filling<A>>(key: impl Hash, filling: F) -> El<A> {
    slot_with(key, filling, Vec::new())
}

/// The same, with elements in it that what is kept puts in their places.
#[track_caller]
pub fn slot_with<A: 'static, F: Filling<A>>(key: impl Hash, filling: F, kids: Vec<El<A>>) -> El<A> {
    El::new(Kind::Slot(Box::new(filling), kids)).id(key)
}

pub(crate) struct Part<A, T> {
    pub value: T,
    pub view: fn(&T) -> El<A>,
}

pub(crate) trait AnyPart<A> {
    fn is(&self, value: &dyn Any) -> bool;
    fn view(&self) -> El<A>;
    fn value(self: Box<Self>) -> Box<dyn Any>;
}

impl<A, T: PartialEq + 'static> AnyPart<A> for Part<A, T> {
    fn is(&self, value: &dyn Any) -> bool {
        value.downcast_ref::<T>() == Some(&self.value)
    }

    fn view(&self) -> El<A> {
        (self.view)(&self.value)
    }

    fn value(self: Box<Self>) -> Box<dyn Any> {
        Box::new(self.value)
    }
}

/// What a [`slot`] is described with each time.
pub trait Filling<A>: 'static {
    type Kept: Kept<A> + 'static;
    fn make(&self) -> Self::Kept;
    /// Brings what is kept level with this description.
    fn update(&self, kept: &mut Self::Kept);
}

/// How things stand around a [`slot`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stands {
    pub now: Time,
    /// Pixels to a point.
    pub scale: f32,
    /// It has the keyboard, in its window.
    pub focused: bool,
    /// Its window is the one in front.
    pub active: bool,
    /// Behind what is selected in it.
    pub wash: Shade,
    /// Shortcuts are made with Command rather than Control.
    pub command: bool,
    /// Where the pointer is, while it is over this and nothing in it.
    pub over: Option<Point>,
    pub held: Modifiers,
    /// The person asked for less motion: what only moves to be lively stays
    /// as it is.
    pub still: bool,
}

/// Something a screen reader is told of, under its number.
pub type Told = (accesskit::NodeId, accesskit::Node);

/// What a [`slot`] keeps. It is asked in points.
pub trait Kept<A> {
    /// The least width it works in, and the width it would like.
    fn widths(&mut self, shop: &mut Shop) -> (f32, f32);
    /// How large the elements in it would like to be, told before it is
    /// measured.
    fn kids(&mut self, _sizes: &[Size]) {}
    fn height(&mut self, shop: &mut Shop, width: f32) -> f32;
    /// Where each of them goes, from its own top left.
    fn places(&mut self, _shop: &mut Shop, _whole: Size) -> Vec<Rect> {
        Vec::new()
    }
    /// One of them has the keyboard now, and all of it should be in sight.
    fn show(&mut self, _kid: usize) {}
    /// The layout is finished and it is here, or time has passed. Says
    /// whether it now looks another way.
    fn settle(&mut self, _shop: &mut Shop, _at: Rect, _stands: &Stands) -> bool {
        false
    }
    fn paint(&mut self, shop: &mut Shop, at: Rect, brush: &mut Brush);
    /// Something happened over it, or while it has the keyboard.
    fn input(&mut self, input: &Input, at: Rect, now: Time) -> Came<A>;
    /// One of the system's own commands for words was given while it has the
    /// keyboard.
    fn edit(&mut self, _edit: Edit) -> Came<A> {
        Came::default()
    }
    /// What changed in it by itself, or by an input method, since it was last
    /// asked.
    fn drain(&mut self) -> Vec<A> {
        Vec::new()
    }
    /// The keyboard goes elsewhere, or it leaves the screen. It is drained
    /// after.
    fn leave(&mut self) {}
    /// The keyboard was brought to it, by Tab or by the app: a press says
    /// itself where in it the person went.
    fn brought(&mut self) {}
    /// Whether a press or Tab gives it the keyboard.
    fn takes_keys(&self) -> bool {
        false
    }
    /// Whether a press in it, and what the pointer does until it is let go,
    /// is for it rather than for what it is in.
    fn takes_presses(&self) -> bool {
        self.takes_keys()
    }
    /// Whether a finger that rests on it takes what is there, as a double
    /// press does, and more as it goes on. It is asked for its menu as the
    /// finger lifts.
    fn takes_holds(&self) -> bool {
        false
    }
    /// Where what a finger selected in it begins and stops, as carets: a
    /// finger may take either and move it.
    fn ends(&self) -> Option<[Rect; 2]> {
        None
    }
    /// A finger takes one of them, the first or the last, which goes where it
    /// is told the finger moved until that is let go.
    fn take_end(&mut self, _last: bool) {}
    /// It is done with what a finger selected in it.
    fn unpick(&mut self) {}
    /// Where a finger asked for a menu with nothing selected, as a tap at the
    /// cursor asks to paste. It is told [`Input::MenuClosed`] where the system
    /// puts that away.
    fn offers_at(&self) -> Option<Rect> {
        None
    }
    /// What can be done with what a finger selected in it, or where it asked.
    fn does_with_picked(&self) -> Vec<Item<A>> {
        Vec::new()
    }
    /// Whether a finger that moves on it draws on it as a pointer held down
    /// does, rather than scrolling what it is in.
    fn takes_drags(&self) -> bool {
        false
    }
    /// Whether a key is its own while it has the keyboard, rather than for
    /// what is around it.
    fn takes_key(&self, press: &KeyPress) -> bool {
        press.key != crate::window::Key::Tab
    }
    /// Whether a key is its own even where the menus have it as a shortcut.
    fn keeps_key(&self, _press: &KeyPress) -> bool {
        false
    }
    /// Whether it scrolls this way, rather than what it is in.
    fn takes_scroll(&self, _by: Point) -> bool {
        true
    }
    /// What of it scrolls sideways as [`sideways`] does, under a finger too.
    fn goes_aside(&self) -> Option<Aside> {
        None
    }
    /// Whether something dragged from elsewhere can be let go in it.
    fn takes_drops(&self) -> bool {
        false
    }
    /// Its words, where they can be selected with those around it.
    fn reads(&mut self) -> Option<&mut dyn Reads> {
        None
    }
    /// It as an input method sees it, for a text field.
    fn typing(&self) -> Option<Rc<dyn Typing>> {
        None
    }
    /// For a text field: a number that moves with its words, and one that
    /// moves with its selection and its place.
    fn now(&self) -> (u64, u64) {
        (0, 0)
    }
    /// Whether [`Self::drain`] would find something the keyboard did not put
    /// there, as what came of being given another size.
    fn has_news(&self) -> bool {
        false
    }
    /// The pointer over it, where that is not the usual one.
    fn cursor(&self) -> Option<Cursor> {
        None
    }
    /// When it next wants to be settled and painted though nothing happened:
    /// for as long as it says now, on every frame. It is not asked while it is
    /// out of sight or its window cannot be seen.
    fn wakes(&self, _now: Time) -> Option<Time> {
        None
    }
    /// What it is to a screen reader.
    fn role(&self) -> Role {
        Role::Group
    }
    /// For a text field: puts its caret in what is told of it to a screen
    /// reader, and gives its lines.
    fn lines_told(&self, _id: Id, _field: &mut accesskit::Node) -> Vec<Told> {
        Vec::new()
    }
    /// What it holds, in words.
    fn said(&self) -> String;
}

pub(crate) type Filled<A> = Rc<RefCell<dyn Kept<A>>>;

pub(crate) trait AnyFilling<A> {
    fn make(&self) -> (Filled<A>, Rc<dyn Any>);
    /// Whether what is kept is of this kind, and now level with it.
    fn update(&self, kept: &Rc<dyn Any>) -> bool;
}

impl<A: 'static, F: Filling<A>> AnyFilling<A> for F {
    fn make(&self) -> (Filled<A>, Rc<dyn Any>) {
        let kept = Rc::new(RefCell::new(Filling::make(self)));
        (kept.clone(), kept)
    }

    fn update(&self, kept: &Rc<dyn Any>) -> bool {
        let kept = kept.downcast_ref::<RefCell<F::Kept>>();
        kept.is_some_and(|kept| {
            Filling::update(self, &mut kept.borrow_mut());
            true
        })
    }
}

/// An element on screen: a description with its id and what was worked out
/// for it. A row of a list that is the same keeps its nodes from one screen to the
/// next.
pub(crate) struct Node<A> {
    pub id: Id,
    pub is: Is<A>,
    pub kids: Vec<Rc<Node<A>>>,
    pub style: Style,
    pub says: Says<A>,
    pub float: Option<Floating<A, Rc<Node<A>>>>,
    /// Its width, height and fade on their way to what the style says, and
    /// how far it has come on screen.
    pub eased: Cell<[Option<f32>; 4]>,
    /// It is no longer described, and only shown on its way out.
    pub leaving: Cell<bool>,
    pub laid: Laid,
}

pub(crate) enum Is<A> {
    Row,
    Column,
    Layers,
    Hand(Hand),
    Words(Rc<RefCell<Words>>),
    Mark(Drawing, Shade),
    Picture(Arc<Pixels>),
    Page(u64),
    /// Rows, or one element that scrolls, which is then its only kid.
    List(Rolled<A>),
    /// One element that may be wider than its room.
    Sideways(Rc<RefCell<Sideways>>),
    /// First the row, then what is before it and after it.
    Swiped(Rc<RefCell<Swipe>>),
    /// A list's scroll bar.
    Bar(Rolled<A>),
    Slot(Filled<A>),
}

#[allow(clippy::large_enum_variant, reason = "every one becomes the larger")]
pub(crate) enum Words {
    Said(Paragraph),
    Shaped {
        shaped: Shaped,
        /// As it was last broken, and at what width.
        lines: Option<(f32, Rc<Lines>)>,
    },
}

impl<A> Node<A> {
    /// One that nothing described.
    pub fn plain(id: Id, is: Is<A>, from: &'static Location<'static>) -> Self {
        Self {
            id,
            is,
            kids: Vec::new(),
            style: Style::default(),
            says: Says::nothing(from),
            float: None,
            eased: Cell::default(),
            leaving: Cell::default(),
            laid: Laid::default(),
        }
    }

    /// How far it has come on screen, from 0 to 1.
    pub fn here(&self) -> f32 {
        self.eased.get()[3].unwrap_or(1.0)
    }

    /// Nothing of it is left.
    pub fn is_gone(&self) -> bool {
        self.leaving.get() && self.here() <= 0.0
    }

    /// The card it has for a glance.
    pub fn card(&self) -> Option<&Floating<A, Rc<Node<A>>>> {
        let float = self.float.as_ref()?;
        matches!(float.until, Until::Left(_)).then_some(float)
    }

    /// Can be pressed, now or at another time.
    pub fn is_control(&self) -> bool {
        let says = &self.says;
        says.press.is_some() || !says.menu.is_empty() || says.hands_keys.is_some()
    }

    pub fn is_ready(&self) -> bool {
        match &self.says.press {
            Some(offer) => offer.ready().is_some(),
            None => self.is_control(),
        }
    }

    pub fn why_not(&self) -> Option<&str> {
        match &self.says.press {
            Some(Offer::Off(why)) => Some(why),
            _ => None,
        }
    }

    /// The words in it.
    pub fn said(&self) -> String {
        match &self.is {
            Is::Words(words) => {
                let said = words.borrow().paragraph().said();
                let mut among = self.kids.iter().map(|kid| kid.name());
                let mut whole = String::with_capacity(said.len());
                for part in said.split_inclusive(HOLE) {
                    match part.strip_suffix(HOLE) {
                        Some(before) => {
                            whole.push_str(before);
                            whole.push_str(&among.next().unwrap_or_default());
                        }
                        None => whole.push_str(part),
                    }
                }
                whole
            }
            Is::Slot(kept) => kept.borrow().said(),
            _ => {
                let said = self.kids.iter().map(|kid| kid.name());
                let said: Vec<_> = said.filter(|said| !said.is_empty()).collect();
                said.join(" ")
            }
        }
    }

    pub fn name(&self) -> String {
        self.says.name.clone().unwrap_or_else(|| self.said())
    }
}

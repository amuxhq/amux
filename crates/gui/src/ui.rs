//! A window's screen as it stands: the description it was last given, where
//! everything in it is, and what is kept by id between one description and
//! the next.
//!
//! Handling input only returns actions. Nothing here steps an app; see
//! [`crate::turns`].

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

use crate::brush::{Brush, Stretch};
use crate::color::Shade;
use crate::el::{
    Align, AnyFilling, AnyPart, Beside, Came, El, Filled, Floating, Id, Is, Item, Kind, Len, Link,
    Node, OfWords, Offer, Opens, Picks, Stands, Until, Words,
};
use crate::geom::{Point, Rect, Round, Size, point, rect, size};
use crate::layout::{Laid, Shop};
use crate::list::{BAR, Dragged, One, Rolled};
use crate::paint::Frame;
use crate::pick::{Ends, Picked, Pressed, follow};
use crate::sideways::Sideways;
use crate::swipe::Swipe;
use crate::text::Paragraph;
use crate::touch::{Finger, Lit, SlotCoast, aside_of};
use crate::typed::Typed;
use crate::window::{
    Around, Ask, Bounce, Button, Cursor, Drag, Edit, FieldNow, Input, Key, KeyPress, Keyboard,
    MenuItem, MenuOf, Modifiers, Phone, Scroll, ScrollBars, Shortcut, Time, Typing, Under,
};

/// How a control the toolkit draws by itself looks.
pub struct Theme<A> {
    pub ground: Shade,
    /// Around what has the keyboard by Tab.
    pub ring: Shade,
    pub scroll_bar: Shade,
    /// Behind selected words, and the same in a window that is not in front
    /// or a field without the keyboard.
    pub wash: Shade,
    pub idle_wash: Shade,
    /// Over the window behind what stands in the middle of it.
    pub dim: Shade,
    pub help: fn(&str) -> El<A>,
}

/// How long the pointer rests on something before its help shows: as long as
/// in the system's own apps.
pub(crate) const RESTS: Duration = match cfg!(target_os = "macos") {
    true => Duration::from_millis(1500),
    false => Duration::from_millis(500),
};
/// The same where another has only just gone: the person is looking round.
const LOOKS_ON: Duration = Duration::from_millis(500);
/// How long a press does nothing on what a list has moved under a pointer that
/// stayed where it last pressed: it was meant for what was there before.
const SETTLES: Duration = Duration::from_millis(500);
/// How far a hand moves a pointer it means to keep still.
const STILL: f32 = 4.0;
/// How long a card for a glance stays once the pointer is neither over it nor
/// over what it belongs to: there is a gap between the two.
const LEAVES: Duration = Duration::from_millis(180);
const FLASH: Duration = Duration::from_millis(960);
/// How often something that was lit up is drawn as it goes out.
const FLASHES: Duration = Duration::from_millis(16);
/// How often a drag held past an edge scrolls on.
const PULLS: Duration = Duration::from_millis(8);
/// How soon after a press another makes two in a row.
const TWICE: Duration = Duration::from_millis(350);

/// How wide the ring around what has the keyboard is.
const RING: f32 = 2.0;

/// Everything on screen in the order it is painted, each thing after what it
/// is in. Drawing, presses, the order of Tab and screen readers all read
/// this.
pub struct Geometry<A> {
    pub(crate) places: Vec<Place<A>>,
    by_id: FxHashMap<Id, usize>,
    /// What is open over the screen, from the lowest up. Its places come
    /// after all of what is below it.
    layers: Vec<Layer<A>>,
    /// Which of the places can be pressed, tabbed to and read out: those of
    /// the topmost layer, without what is on its way out.
    live: Vec<bool>,
}

/// The card shown while the pointer rests on what it belongs to.
#[derive(Default)]
pub(crate) struct Glance {
    /// Whose card is open.
    pub(crate) open: Option<Id>,
    /// Whose it is to be, and when.
    to: Option<Id>,
    due: Option<Time>,
    /// Where the pointer was before, and when it last went towards the card.
    from: Option<Point>,
    headed: Option<Time>,
    /// A press put it away, and the pointer has not moved since: what the press
    /// did may have brought something else that has a card under it.
    put_away: bool,
}

/// What the pointer came onto while it was on its way elsewhere.
#[derive(Default)]
struct Crossed {
    /// Pointed at once the pointer has not gone on towards the next column
    /// for a while.
    what: Option<(Id, Time)>,
    /// Where the pointer was before.
    from: Option<Point>,
}

struct Layer<A> {
    /// Its first place.
    from: usize,
    dismissed: Option<A>,
    /// The window is dimmed behind it.
    dims: bool,
}

/// How strong something is, in what time it breathes if it does, and how the
/// list around it is stretched.
type Faded = (f32, Option<Time>, Option<Stretch>);

/// Around what has the keyboard.
struct Ring {
    /// The number of its place.
    of: usize,
    at: Rect,
    radii: [f32; 4],
    clip: Rect,
}

pub(crate) struct Place<A> {
    pub node: Rc<Node<A>>,
    /// In points.
    pub at: Rect,
    pub clip: Round,
    /// What it is in, by its number.
    pub parent: Option<usize>,
}

pub struct Ui<A> {
    theme: Theme<A>,
    pub(crate) shop: Shop,
    pub(crate) around: Around,
    pub(crate) now: Time,
    root: Option<Rc<Node<A>>>,
    pub(crate) geometry: Rc<Geometry<A>>,
    /// The geometry is of an older screen, size or moment.
    pub(crate) stale: bool,
    frame: Rc<Frame>,
    /// The frame does not show how things stand.
    pub(crate) dirty: bool,
    /// When it was last painted.
    painted: Time,

    // Kept by id.
    pub(crate) parts: FxHashMap<Id, KeptPart<A>>,
    words: FxHashMap<Id, Rc<RefCell<Words>>>,
    pub(crate) slots: FxHashMap<Id, (Filled<A>, Rc<dyn Any>)>,
    pub(crate) lists: FxHashMap<Id, Rolled<A>>,
    pub(crate) sideways: FxHashMap<Id, Rc<RefCell<Sideways>>>,
    pub(crate) swipes: FxHashMap<Id, Rc<RefCell<Swipe>>>,
    motions: FxHashMap<(Id, usize), Motion>,
    /// Something may be elsewhere than when it was last eased.
    easing: bool,
    /// Something was lit up in what was drawn last, so there is more to draw.
    flashing: bool,
    /// What last made a thing that slides move.
    causes: FxHashMap<Id, u64>,
    /// Heights that ease and are as large as what is in them, each with the
    /// width it had.
    fits: FxHashMap<Id, (f32, Motion)>,

    pub(crate) pointer: Option<Point>,
    pub(crate) picked: Option<Picked>,
    /// The link the main button went down on, and what it was then.
    pressed: Option<(Pressed, Rc<Link<A>>)>,
    /// What the pointer is over, from the innermost out.
    pub(crate) over: Vec<Id>,
    /// The link it is over.
    over_link: Option<Id>,
    pub(crate) finger: Option<Finger<A>>,
    pub(crate) coast: Option<SlotCoast>,
    pub(crate) ticks: u32,
    /// What there was last to say to a screen reader, and how often there
    /// has been something.
    pub(crate) announced: (u32, Rc<str>),
    /// What each thing that announces was about as it was last laid out.
    heard: FxHashMap<Id, Id>,
    /// The menu beside words a finger selected, and which words those were.
    beside: Option<WordsMenu<A>>,
    /// What a finger is on, or was a moment ago.
    /// The row a finger pulled aside, or pulls.
    pub(crate) aside: Option<Id>,
    /// The finger only puts that back.
    pub(crate) puts_back: bool,
    pub(crate) lit_up: Option<Lit>,
    /// When and where a finger last tapped, if it has done nothing since.
    pub(crate) tapped: Option<(Time, Point)>,
    /// What the main button went down on.
    pub(crate) held: Option<Id>,
    /// How far from the pointer the corner of what is dragged is.
    grip: Point,
    /// What that was as the button went down. Letting go does what the person
    /// saw as they pressed, even where the screen has changed under them.
    said: Option<Rc<Node<A>>>,
    /// What the pointer is over that has help, and when that is due. It is not
    /// before the pointer moves there: neither where the screen changed under
    /// it, nor after a key, a press or a scroll.
    resting: Option<(Id, Option<Time>)>,
    /// Where the last press was, until the pointer leaves there or something
    /// scrolls.
    clicked: Option<Point>,
    /// When a list last moved something to be pressed under the pointer still
    /// there.
    slid: Option<Time>,
    /// When help last went.
    helped: Option<Time>,
    /// Its help, beside this place.
    help: Option<(Id, Rect, Rc<Node<A>>)>,
    pub(crate) glance: Glance,
    crossed: Crossed,
    pub(crate) focus: Option<Id>,
    /// The cause something last took the keyboard for, and the list it was in
    /// a row of: that may be out of sight, and is not asking anew as it comes
    /// back.
    asked: Option<(Id, Option<Id>)>,
    /// It took the keyboard since this was last read, or had it already.
    pub(crate) given: bool,
    /// Since when things have been lit up, by what for.
    lit: FxHashMap<u64, Time>,
    /// What was pressed last, and when.
    pressed_at: Option<(Id, Time)>,
    /// What has said that it appeared.
    appeared: FxHashSet<Id>,
    /// The focus came by Tab, and is shown.
    ringed: bool,
    /// The layers that are open, each with what had the keyboard before and
    /// whether that was shown.
    returns: Vec<(Id, Option<Id>, bool)>,
    /// What files held over the window would come to.
    drops_on: Option<Id>,
    /// What was last told of files held over it.
    files_over: Option<Id>,
    /// What opened the menu that is open.
    pub(crate) opener: Option<Id>,
    /// What asked for the clipboard, until that comes.
    pastes: Option<Id>,
    modifiers: Modifiers,
    /// What the items of the menus are, by their number.
    menu_bar: (Rc<Vec<MenuItem>>, Vec<Item<A>>),
    opened: Vec<ItemDoes<A>>,
    /// The menu last opened.
    menu: Vec<MenuItem>,
    barred: Vec<ItemDoes<A>>,
    /// What fields that left the screen, or lost the keyboard, had not said.
    pub(crate) parting: Vec<A>,
    /// The person last went somewhere by Tab, not with the pointer.
    by_tab: bool,
    /// What is typed into what is no field, by [`El::types`].
    typed: Rc<Typed>,
    /// What is done as the pointer leaves what it is over.
    leaves: Vec<(Id, A)>,
    /// How the field with the keyboard stood when the screen was last laid
    /// out.
    laid_for: (u64, u64),
    /// The view of the system's with the keyboard, and its height and room
    /// when it was last brought into sight.
    shown: Option<(Id, f32, Around)>,
    /// What of a tall row is put in place, from its top to its bottom.
    pub(crate) sight: Option<[f32; 2]>,
    /// How many screens it has been shown.
    pub(crate) shows: u64,
    /// How many times a row was described.
    pub(crate) ran: usize,
}

pub(crate) struct KeptPart<A> {
    pub value: Box<dyn Any>,
    node: Option<Rc<Node<A>>>,
}

#[derive(Clone, Copy, Debug)]
struct Motion {
    from: f32,
    to: f32,
    since: Time,
    over: Time,
}

impl Motion {
    fn still(at: f32, now: Time) -> Self {
        Self {
            from: at,
            to: at,
            since: now,
            over: Time::ZERO,
        }
    }

    /// On from where it is now to somewhere else.
    fn turned(&self, to: f32, now: Time, over: Time) -> Self {
        Self {
            from: self.at(now),
            to,
            since: now,
            over,
        }
    }

    /// Where it goes moved: there at once, or there on time if it is on its
    /// way.
    fn led(&self, to: f32, now: Time) -> Self {
        match now < self.ends() {
            true => Self { to, ..*self },
            false => Self::still(to, now),
        }
    }

    fn at(&self, now: Time) -> f32 {
        if now >= self.ends() {
            return self.to;
        }
        let gone = now.saturating_sub(self.since).as_secs_f32() / self.over.as_secs_f32();
        let left = 1.0 - gone;
        self.from + (self.to - self.from) * (1.0 - left * left * left)
    }

    fn ends(&self) -> Time {
        self.since + self.over
    }
}

/// What an item of a menu does.
#[derive(Clone)]
enum ItemDoes<A> {
    Nothing,
    Act(A),
    Edit(Edit),
    Words(OfWords<A>),
}

/// The numbers of an open menu's items start here, over those of the bar, and
/// those of the menu beside selected words here.
const OPENED: u32 = 1 << 16;
const BESIDE: u32 = 1 << 17;

struct WordsMenu<A> {
    of: Marked,
    /// What says what is in it. Another says it of words that have changed.
    says: Option<Picks<A>>,
    items: Vec<MenuItem>,
    does: Vec<ItemDoes<A>>,
}

/// Tells one selection from another.
#[derive(PartialEq)]
enum Marked {
    Words([(Id, usize); 2]),
    Kept(Id, [Rect; 2]),
}

impl<A: Clone + 'static> Ui<A> {
    pub fn new(theme: Theme<A>) -> Self {
        Self {
            theme,
            shop: Shop {
                scale: 1.0,
                ..Shop::default()
            },
            around: Around {
                width: 0,
                height: 0,
                scale: 1.0,
                buttons: [0.0; 2],
                dark: false,
                more_contrast: false,
                reduced_motion: false,
                scroll_bars: ScrollBars::Overlay,
                bounce: Bounce::Long,
                active: true,
                command: false,
                phone: Phone::NONE,
            },
            now: Time::ZERO,
            root: None,
            geometry: Rc::new(Geometry::new(Vec::new(), Vec::new())),
            stale: true,
            frame: Rc::default(),
            dirty: true,
            painted: Time::ZERO,
            parts: FxHashMap::default(),
            words: FxHashMap::default(),
            slots: FxHashMap::default(),
            lists: FxHashMap::default(),
            sideways: FxHashMap::default(),
            swipes: FxHashMap::default(),
            aside: None,
            puts_back: false,
            motions: FxHashMap::default(),
            easing: true,
            flashing: false,
            causes: FxHashMap::default(),
            fits: FxHashMap::default(),
            pointer: None,
            picked: None,
            pressed: None,
            over: Vec::new(),
            over_link: None,
            finger: None,
            coast: None,
            ticks: 0,
            announced: (0, "".into()),
            heard: FxHashMap::default(),
            beside: None,
            menu: Vec::new(),
            lit_up: None,
            tapped: None,
            held: None,
            grip: Point::default(),
            said: None,
            resting: None,
            clicked: None,
            slid: None,
            helped: None,
            help: None,
            glance: Glance::default(),
            crossed: Crossed::default(),
            focus: None,
            asked: None,
            given: false,
            lit: FxHashMap::default(),
            pressed_at: None,
            appeared: FxHashSet::default(),
            ringed: false,
            returns: Vec::new(),
            drops_on: None,
            files_over: None,
            opener: None,
            pastes: None,
            modifiers: Modifiers::default(),
            menu_bar: (Rc::default(), Vec::new()),
            opened: Vec::new(),
            barred: Vec::new(),
            parting: Vec::new(),
            by_tab: false,
            typed: Rc::default(),
            leaves: Vec::new(),
            laid_for: (0, 0),
            shown: None,
            sight: None,
            shows: 0,
            ran: 0,
        }
    }

    pub fn around(&mut self, around: Around) {
        if self.around != around {
            // A window that had no size yet showed nobody anything: what is
            // on its first real screen is simply there, and slides nowhere.
            if self.around.width == 0 {
                self.geometry = Rc::new(Geometry::new(Vec::new(), Vec::new()));
                self.motions.clear();
                self.causes.clear();
            }
            self.around = around;
            self.shop.scale = around.scale;
            self.shop.bar = match around.scroll_bars {
                ScrollBars::Overlay => 0.0,
                ScrollBars::Always => BAR,
            };
            self.shop.round += 1;
            (self.stale, self.dirty) = (true, true);
        }
    }

    /// The fonts, to say where the system's are found.
    pub fn fonts(&mut self) -> &mut crate::text::Fonts {
        self.shop.round += 1;
        (self.stale, self.dirty) = (true, true);
        &mut self.shop.fonts
    }

    pub fn how_it_stands(&self) -> Around {
        self.around
    }

    // The description.

    /// The screen as it now reads.
    pub fn show(&mut self, screen: El<A>, now: Time) {
        self.now = self.now.max(now);
        self.shows += 1;
        self.root = self.resolve(screen, Id::ROOT, 0);
        (self.stale, self.dirty) = (true, true);
    }

    fn resolve(&mut self, el: El<A>, parent: Id, at: usize) -> Option<Rc<Node<A>>> {
        let id = match el.key {
            Some(key) if el.anywhere => Id(key),
            Some(key) => parent.within(("key", key)),
            None => parent.within(at),
        };
        self.resolve_as(el, id)
    }

    fn resolve_as(&mut self, el: El<A>, id: Id) -> Option<Rc<Node<A>>> {
        let El {
            kind,
            style,
            says,
            float,
            ..
        } = el;
        let (is, kids) = match kind {
            Kind::Nothing => return None,
            Kind::Row(kids) => (Is::Row, kids),
            Kind::Column(kids) => (Is::Column, kids),
            Kind::Layers(kids) => (Is::Layers, kids),
            Kind::Hand(kids, place) => (Is::Hand(place), kids),
            Kind::Words(said, kids) => (Is::Words(self.words(said, id)), kids),
            Kind::Mark(drawing, ink) => (Is::Mark(drawing, ink), Vec::new()),
            Kind::Picture(pixels) => (Is::Picture(pixels), Vec::new()),
            Kind::Page(page) => (Is::Page(page), Vec::new()),
            Kind::Scroll(what) => (Is::List(self.rolled(Rc::new(One), id)), vec![*what]),
            Kind::Sideways(what, end) => {
                let opens = || Rc::new(RefCell::new(Sideways::opens(end)));
                let aside = self.sideways.entry(id).or_insert_with(opens).clone();
                (Is::Sideways(aside), vec![*what])
            }
            Kind::Swiped(kids, before) => {
                let swipe = self.swipes.entry(id).or_default().clone();
                swipe.borrow_mut().before = before;
                (Is::Swiped(swipe), kids)
            }
            Kind::List(list) => (Is::List(self.rolled(list, id)), Vec::new()),
            Kind::Slot(filling, kids) => (Is::Slot(self.slot(&*filling, id)), kids),
        };
        if cfg!(debug_assertions) {
            let keyed = kids.iter().filter_map(|kid| Some((kid.key?, kid)));
            let mut seen = FxHashMap::default();
            for (key, kid) in keyed {
                if let Some(other) = seen.insert(key, kid.says.from) {
                    let from = kid.says.from;
                    panic!(
                        "two siblings have one key, and would share what is kept: {other} and {from}"
                    );
                }
            }
        }
        let kids = kids.into_iter().enumerate();
        let kids = kids.filter_map(|(at, kid)| self.resolve(kid, id, at));
        let mut kids: Vec<Rc<Node<A>>> = kids.collect();
        if let Is::List(roll) = &is {
            roll.borrow_mut().only(kids.first());
        }
        let float = float.and_then(|float| {
            let what = self.resolve_as(float.what, id.within("float"))?;
            Some(Floating {
                stands: float.stands,
                until: float.until,
                what,
            })
        });
        let was = self.geometry.clone();
        let was = was.find(id).map(|place| &place.node);
        if let Is::Row | Is::Column | Is::Layers = is
            && let Some(was) = was
        {
            keep_leaving(&was.kids, &mut kids);
        }
        let float = float.or_else(|| {
            let was = was?.float.as_ref()?;
            leaves(&was.what).then(|| Floating {
                stands: was.stands,
                until: was.until.clone(),
                what: was.what.clone(),
            })
        });
        let node = Node {
            id,
            is,
            kids,
            style,
            says,
            float,
            eased: Default::default(),
            leaving: Default::default(),
            laid: Laid::default(),
        };
        Some(Rc::new(node))
    }

    /// A row, described again only for another value than it had.
    pub(crate) fn part(&mut self, part: Box<dyn AnyPart<A>>, id: Id) -> Option<Rc<Node<A>>> {
        if let Some(kept) = self.parts.get(&id)
            && part.is(&*kept.value)
        {
            return kept.node.clone();
        }
        self.ran += 1;
        let node = self.resolve_as(part.view(), id);
        let kept = KeptPart {
            value: part.value(),
            node: node.clone(),
        };
        self.parts.insert(id, kept);
        node
    }

    /// The same words as before are not shaped again: it is most of what
    /// describing a screen again would cost.
    fn words(&mut self, said: Paragraph, id: Id) -> Rc<RefCell<Words>> {
        if let Some(kept) = self.words.get(&id)
            && *kept.borrow().paragraph() == said
        {
            return kept.clone();
        }
        let new = Rc::new(RefCell::new(Words::Said(said)));
        self.words.insert(id, new.clone());
        new
    }

    fn slot(&mut self, filling: &dyn AnyFilling<A>, id: Id) -> Filled<A> {
        if let Some((kept, any)) = self.slots.get(&id)
            && filling.update(any)
        {
            return kept.clone();
        }
        let made = filling.make();
        let kept = made.0.clone();
        self.slots.insert(id, made);
        kept
    }

    pub fn menus(&mut self, menus: Vec<Item<A>>)
    where
        A: PartialEq,
    {
        if self.menu_bar.1 != menus {
            self.barred.clear();
            let told = numbered(&menus, 0, &mut self.barred);
            self.menu_bar = (Rc::new(told), menus);
        }
    }

    // Where everything is.

    fn points(&self) -> Size {
        size(
            self.around.width as f32 / self.around.scale,
            self.around.height as f32 / self.around.scale,
        )
    }

    /// How tall the screen would be with all the room it could take.
    pub fn tall(&mut self) -> f32 {
        let width = self.points().width;
        let root = self.root.clone();
        root.map_or(0.0, |root| root.height(&mut self.shop, width))
    }

    /// The finished places of everything, level with the screen and the time.
    pub fn level(&mut self, now: Time) -> Rc<Geometry<A>> {
        self.now = self.now.max(now);
        self.rest_finger();
        self.run_coast();
        let swipes = self.swipes_run();
        if self.lists_are_due() || self.asides_run() || swipes {
            (self.stale, self.dirty) = (true, true);
        }
        if self.stale || self.easing {
            self.ease();
        }
        self.pull();
        if !self.stale {
            self.settle();
            return self.geometry.clone();
        }
        // A row described for it has yet to be eased.
        (self.stale, self.easing) = (false, true);
        let mut geometry = self.place_all();
        if self.fit(&geometry) {
            geometry = self.place_all();
        }
        let was = std::mem::replace(&mut self.geometry, Rc::new(geometry));
        self.announce();
        self.refocus(&was);
        self.let_go();
        self.settle();
        self.keep_in_sight();
        self.point();
        self.pick_on();
        self.come_into_sight();
        self.geometry.clone()
    }

    fn announce(&mut self) {
        let geometry = self.geometry.clone();
        let mut heard = FxHashMap::default();
        for place in geometry.live_places() {
            let Some((what, words)) = &place.node.says.announces else {
                continue;
            };
            let was = self.heard.get(&place.node.id);
            if was.is_some_and(|was| was != what) && !words.is_empty() {
                self.announced = (self.announced.0 + 1, words.clone());
            }
            heard.insert(place.node.id, *what);
        }
        self.heard = heard;
    }

    /// A view of the system's that has the keyboard shows whole as it gets
    /// it, as the keyboard comes up over what it is in, and as it grows. After
    /// that the person may scroll it away.
    fn keep_in_sight(&mut self) {
        let geometry = self.geometry.clone();
        let place = self.focus.and_then(|id| geometry.find(id));
        let place = place.filter(|place| matches!(place.node.is, Is::Page(_)));
        let shown = place.map(|place| (place.node.id, place.at.height, self.around));
        if self.shown != shown {
            self.shown = shown;
            if let Some((id, ..)) = shown {
                self.reveal(id);
            }
        }
    }

    fn come_into_sight(&mut self) {
        let geometry = self.geometry.clone();
        for place in geometry.live_places() {
            let (id, says) = (place.node.id, &place.node.says);
            if let Some((_, cause)) = place.node.style.flashes
                && place.shows()
            {
                self.lit.entry(cause).or_insert(self.now);
            }
            if let Some(action) = &says.appears
                && place.shows()
                && self.appeared.insert(id)
            {
                self.parting.push(action.clone());
            }
        }
    }

    fn place_all(&mut self) -> Geometry<A> {
        let mut places = Vec::new();
        let mut layers = Vec::new();
        let window = Rect::of(Point::default(), self.points());
        if let Some(root) = self.root.clone() {
            self.walk(&root, window, window.into(), None, &mut places);
        }
        // What is open over the screen, over all of that, and what is open
        // over it over it in turn.
        let mut at = 0;
        while at < places.len() {
            let node = places[at].node.clone();
            if let Some(float) = &node.float
                && let Until::Dismissed(dismissed) = &float.until
                && !float.what.is_gone()
                && !leaving_within(&places, at)
            {
                let from = places.len();
                layers.push(Layer {
                    from,
                    dismissed: dismissed.clone(),
                    dims: float.stands == Opens::Middle,
                });
                let by = places[at].at;
                self.float(&float.what, float.stands, by, None, &mut places);
            }
            at += 1;
        }
        let mut open = layers.iter().rev();
        let open = open.find(|layer| !places[layer.from].node.leaving.get());
        let live = open.map_or(0, |layer| layer.from);
        let glance = self.glance.open.and_then(|id| {
            let mut live = places[live..].iter();
            live.find(|place| place.node.id == id && place.shows())
        });
        if let Some((by, node)) = glance.map(|place| (place.at, place.node.clone()))
            && let Some(card) = node.card()
        {
            self.float(&card.what, card.stands, by, None, &mut places);
        }
        if let Some((id, by, help)) = self.help.clone() {
            let beside = Beside {
                below: true,
                align: Align::Middle,
            };
            let found = places.iter().position(|place| place.node.id == id);
            if found.is_some() {
                self.float(&help, Opens::Beside(beside), by, found, &mut places);
            }
        }
        Geometry::new(places, layers)
    }

    /// Starts the heights that follow what is in them on their way to where
    /// that now is. Says whether any stands elsewhere than it was laid out.
    fn fit(&mut self, geometry: &Geometry<A>) -> bool {
        let mut moved = false;
        for place in &geometry.places {
            let (node, width) = (&place.node, place.at.width);
            let Some(over) = node.style.eases.filter(|_| node.style.height == Len::Fit) else {
                continue;
            };
            let to = node.fitted(&mut self.shop, width);
            let kept = self.fits.get(&node.id).copied();
            let motion = match kept {
                Some((_, motion)) if motion.to == to => motion,
                Some((was, motion)) if was == width && !self.around.reduced_motion => {
                    motion.turned(to, self.now, over)
                }
                _ => Motion::still(to, self.now),
            };
            self.fits.insert(node.id, (width, motion));
            let at = (self.now < motion.ends()).then(|| motion.at(self.now));
            let mut eased = node.eased.get();
            moved |= eased[1] != at;
            eased[1] = at;
            node.eased.set(eased);
        }
        if moved {
            self.shop.round += 1;
        }
        moved
    }

    /// Behind what is selected: in a field, where that has the keyboard.
    fn wash(&self, focused: bool) -> Shade {
        match focused && self.around.active {
            true => self.theme.wash,
            false => self.theme.idle_wash,
        }
    }

    /// Tells what is kept where it is now, and what time it is.
    fn settle(&mut self) {
        let geometry = self.geometry.clone();
        let over = self.slot_over();
        if cfg!(debug_assertions) {
            two_slots(&geometry.places);
        }
        for place in &geometry.places {
            let kept = match &place.node.is {
                Is::Slot(kept) => kept,
                Is::Sideways(aside) => {
                    self.dirty |= aside.borrow_mut().pass(self.now);
                    continue;
                }
                _ => continue,
            };
            let focused = self.focus == Some(place.node.id);
            let stands = Stands {
                now: self.now,
                scale: self.around.scale,
                focused,
                wash: self.wash(focused),
                active: self.around.active,
                command: self.around.command,
                over: self.pointer.filter(|_| over == Some(place.node.id)),
                held: self.modifiers,
                still: self.around.reduced_motion,
            };
            let at = place.inside();
            self.dirty |= kept.borrow_mut().settle(&mut self.shop, at, &stands);
        }
        self.laid_for = self.field_now();
    }

    /// Whose the keyboard is on another screen than it was given on.
    fn refocus(&mut self, was: &Geometry<A>) {
        let geometry = self.geometry.clone();
        let layers = geometry.layers.iter().map(|layer| layer.from);
        let layers = layers.filter(|&from| !geometry.places[from].node.leaving.get());
        let layers: Vec<Id> = layers.map(|from| geometry.places[from].node.id).collect();
        // Closed: whoever had the keyboard has it back.
        while let Some((_, focus, ringed)) =
            self.returns.pop_if(|(layer, ..)| !layers.contains(layer))
        {
            self.focus(focus, ringed);
        }
        for layer in layers {
            if self.returns.iter().any(|(open, ..)| *open == layer) {
                continue;
            }
            self.returns.push((layer, self.focus, self.ringed));
            let field = geometry.live_places().find(|place| match &place.node.is {
                Is::Slot(kept) => kept.borrow().typing().is_some(),
                _ => false,
            });
            let first = geometry.live_places().find(|place| place.node.says.first);
            let stop = geometry.stops().first().copied().filter(|_| self.ringed);
            let place = field.or(first).map(|place| place.node.id);
            self.bring(place.or(stop), self.ringed);
        }
        if let Some((cause, list)) = self.asked
            && !list.is_some_and(|list| geometry.find(list).is_some())
            && !(geometry.places.iter()).any(|it| it.node.says.takes_keys == Some(cause))
        {
            self.asked = None;
        }
        let mut asks = geometry.live_places().filter_map(|place| {
            let cause = place.node.says.takes_keys?;
            Some((cause, place.node.id))
        });
        if let Some((cause, id)) = asks
            .next_back()
            .filter(|(cause, _)| self.asked.is_none_or(|(asked, _)| asked != *cause))
        {
            (self.asked, self.given) = (Some((cause, self.rows_around(id))), true);
            // A field shows its caret. Whoever goes about by Tab would not
            // see that anything else has the keyboard now.
            let writes = match &geometry.places[geometry.by_id[&id]].node.is {
                Is::Slot(kept) => kept.borrow().typing().is_some(),
                _ => false,
            };
            self.bring(Some(id), self.by_tab && !writes);
            self.reveal(id);
        }
        let Some(focus) = self.focus.filter(|id| !geometry.is_live(*id)) else {
            return;
        };
        // Somebody going about by Tab goes on from where they were. Anybody
        // else would find Return pressing what they never went to.
        let at = was.stops().iter().position(|id| *id == focus);
        let stops = geometry.stops();
        let next = at.and_then(|at| stops.get(at).or(stops.last()));
        self.focus(next.copied().filter(|_| self.ringed), self.ringed);
    }

    fn field_now(&self) -> (u64, u64) {
        let place = self.focus.and_then(|id| self.geometry.find(id));
        match place.map(|place| &place.node.is) {
            Some(Is::Slot(kept)) => kept.borrow().now(),
            _ if self.typed_at().is_some() => self.typed.now(),
            _ => (0, 0),
        }
    }

    /// What fields have to say that nothing on this side made them say: an
    /// input method typed, or one left the screen with half a word in it.
    pub fn drain(&mut self) -> Vec<A> {
        let mut said = std::mem::take(&mut self.parting);
        said.extend(self.lists_say());
        let before = said.len();
        for (kept, _) in self.slots.values() {
            said.extend(kept.borrow_mut().drain());
        }
        said.extend(self.was_typed());
        if said.len() > before {
            said.extend(self.at_every_key());
        }
        if self.field_now() != self.laid_for {
            // An input method types without a key being heard of.
            self.rested();
            self.shop.round += 1;
            (self.stale, self.dirty) = (true, true);
        }
        said
    }

    /// What has the keyboard and takes what is typed, being no field.
    fn typed_at(&self) -> Option<&Place<A>> {
        let place = self.geometry.find(self.focus?)?;
        place.node.says.types.as_ref().map(|_| place)
    }

    fn was_typed(&self) -> Option<A> {
        let words = self.typed.take();
        let types = self.typed_at()?.node.says.types.as_ref()?;
        Some(words)
            .filter(|words| !words.is_empty())
            .and_then(|words| types(words))
    }

    fn at_every_key(&self) -> Vec<A> {
        let places = self.geometry.live_places();
        let says = places.filter_map(|place| place.node.says.every_key.clone());
        says.collect()
    }

    /// Whether [`Self::drain`] would find anything, or the screen has to be
    /// laid out again for what was typed.
    pub fn typed_into(&self) -> bool {
        let mut slots = self.slots.values();
        self.field_now() != self.laid_for
            || self.lists_have_news()
            || !self.parting.is_empty()
            || self.typed.waits()
            || slots.any(|(kept, _)| kept.borrow().has_news())
    }

    /// Has every list say where it is, as one that goes does, and is done with
    /// what a finger selected.
    pub(crate) fn leave(&mut self) {
        self.unpick();
        self.unpick_kept(None);
        for roll in self.lists.values() {
            self.parting.extend(roll.borrow_mut().leave());
        }
    }

    fn part_with(&mut self, id: Id) {
        if let Some((kept, _)) = self.slots.get(&id) {
            let mut kept = kept.borrow_mut();
            kept.leave();
            self.parting.extend(kept.drain());
        }
        Typing::finish(&*self.typed);
        self.parting.extend(self.was_typed());
    }

    /// Gives the keyboard to something, or takes it from whatever has it.
    fn focus(&mut self, on: Option<Id>, ringed: bool) {
        if self.focus != on
            && let Some(was) = self.focus
        {
            self.part_with(was);
        }
        (self.focus, self.ringed) = (on, ringed);
        self.dirty = true;
    }

    /// Hands the keyboard on, its ring with it.
    pub(crate) fn hand_to(&mut self, id: Id) {
        self.focus(Some(id), self.ringed);
    }

    /// The same, not by a press on it. What has the keyboard already is left
    /// as the person has it, however it is asked for again.
    fn bring(&mut self, on: Option<Id>, ringed: bool) {
        let came = on.filter(|_| on != self.focus);
        self.focus(on, ringed);
        if let Some((kept, _)) = came.and_then(|id| self.slots.get(&id)) {
            kept.borrow_mut().brought();
        }
    }

    /// What the innermost [`El::has_keys`] around the keyboard says, or
    /// `Some(None)` where nothing around it says.
    pub(crate) fn keys_say(&self) -> Option<Option<A>> {
        let geometry = &self.geometry;
        let at = *geometry.by_id.get(&self.focus?)?;
        let says = |at: usize| geometry.places[at].node.says.has_keys.clone();
        Some(geometry.within(at).find_map(says))
    }

    /// Ends what an input method is composing, so that what is done next is
    /// done with the last word in.
    pub(crate) fn finish_composing(&mut self) {
        if let Some(typing) = self.typing() {
            typing.finish();
        }
    }

    pub(crate) fn walk(
        &mut self,
        node: &Rc<Node<A>>,
        at: Rect,
        clip: Round,
        parent: Option<usize>,
        places: &mut Vec<Place<A>>,
    ) {
        let me = places.len();
        places.push(Place {
            node: node.clone(),
            at,
            clip,
            parent,
        });
        let clip = match node.style.clips {
            true => {
                // Up to the inside of its border: a line across that went on
                // under it would show through as a darker spot.
                let scale = self.around.scale;
                let border = node
                    .style
                    .border
                    .map_or(0.0, |(wide, _)| (wide * scale).round().max(1.0) / scale);
                clip.both(Round {
                    rect: at.inset(border),
                    radii: node.style.radii.map(|radius| (radius - border).max(0.0)),
                })
            }
            false => clip,
        };
        let kids = node.places(&mut self.shop, at.size());
        let mut from = at.at();
        match &node.is {
            Is::Swiped(swipe) => {
                let widths: Vec<f32> = kids.iter().skip(1).map(|it| it.width).collect();
                let mut swipe = swipe.borrow_mut();
                let (before, after) = widths.split_at(swipe.before);
                let sides = [before, after].map(|side| side.iter().sum());
                let first = [1, 1 + swipe.before].map(|first| {
                    let first = node.kids.get(first);
                    first.is_some_and(|it| it.is_ready())
                });
                swipe.fit(at.width, sides, first);
                let (row, beside) = swipe.places(at, &widths);
                drop(swipe);
                for (which, place, open) in beside {
                    let clip = clip.both(open);
                    self.walk(&node.kids[1 + which], place, clip, Some(me), places);
                }
                return self.walk(&node.kids[0], row, clip, Some(me), places);
            }
            Is::List(roll) => self.rows(roll, (at, clip), me, places),
            Is::Sideways(aside) => {
                let [_, right, ..] = node.style.pad;
                let ends = kids.iter().map(Rect::right).fold(0.0, f32::max);
                let mut aside = aside.borrow_mut();
                aside.fit(ends + right - at.width, at.width);
                from.x -= aside.gone();
            }
            _ => {}
        }
        for (which, (kid, place)) in node.kids.iter().zip(kids.iter()).enumerate() {
            // What was left out by hand would still show what does not fit
            // in it, and be stopped at by Tab.
            let left_out = matches!(node.is, Is::Hand(_)) && place.size() == Size::default();
            if kid.is_gone() || left_out {
                continue;
            }
            let more_below = |it: &Place<A>| match &it.node.is {
                Is::List(roll) if it.parent == Some(me) => Some(roll.borrow().has_more_below()),
                _ => None,
            };
            if kid.style.over_more && places[me..].iter().rev().find_map(more_below) != Some(true) {
                continue;
            }
            if let Some([top, bottom]) = self.sight
                && (from.y + place.bottom() < top || from.y + place.y > bottom)
            {
                continue;
            }
            let clip = match kid.here() < 1.0 {
                true => clip.both(node.shows(which, *place).moved(from).into()),
                false => clip,
            };
            self.walk(kid, place.moved(from), clip, Some(me), places);
        }
    }

    /// Puts something beside a place, or in the middle of the window, over
    /// everything before it and within the window.
    fn float(
        &mut self,
        what: &Rc<Node<A>>,
        stands: Opens,
        by: Rect,
        within: Option<usize>,
        places: &mut Vec<Place<A>>,
    ) {
        const APART: f32 = 6.0;
        let window = Rect::of(Point::default(), self.points());
        let width = what.widths(&mut self.shop).1.min(window.width);
        let height = what.height(&mut self.shop, width).min(window.height);
        let beside = match stands {
            Opens::Beside(beside) => beside,
            Opens::Middle => {
                let at = rect(
                    (window.width - width) / 2.0,
                    (window.height - height) / 2.0,
                    width,
                    height,
                );
                self.walk(what, at, window.into(), within, places);
                return;
            }
            Opens::After(align) => {
                let (right, left) = (by.right() + APART, by.x - APART - width);
                let x = match right + width <= window.right() || left < 0.0 {
                    true => right,
                    false => left,
                };
                let y = match align {
                    Align::Start | Align::Stretch => by.y,
                    Align::Middle => by.centre().y - height / 2.0,
                    Align::End => by.bottom() - height,
                };
                let at = rect(
                    x.min(window.right() - width).max(0.0),
                    y.min(window.bottom() - height).max(0.0),
                    width,
                    height,
                );
                self.walk(what, at, window.into(), within, places);
                return;
            }
        };
        let x = match beside.align {
            Align::Start | Align::Stretch => by.x,
            Align::Middle => by.centre().x - width / 2.0,
            Align::End => by.right() - width,
        };
        let (under, over) = (by.bottom() + APART, by.y - APART - height);
        let below = match beside.below {
            true => under + height <= window.bottom() || over < 0.0,
            false => over < 0.0,
        };
        // Off the window's own edge, where it has the room.
        let free = window.width - width;
        let at = rect(
            x.min(free - APART).max(APART.min(free)),
            if below { under } else { over }
                .min(window.bottom() - height)
                .max(0.0),
            width,
            height,
        );
        self.walk(what, at, window.into(), within, places);
    }

    /// Adds what is in rows that are near the reader but not in place, and
    /// what is kept for those further off.
    fn near(&self, here: &mut FxHashSet<Id>) {
        let mut left: Vec<_> = self.lists.iter().collect();
        loop {
            let (now, later): (Vec<_>, Vec<_>) =
                left.into_iter().partition(|(id, _)| here.contains(id));
            if now.is_empty() {
                return;
            }
            now.iter().for_each(|(_, roll)| roll.borrow().ids(here));
            left = later;
        }
    }

    /// Lets go of what was kept for things no longer on screen.
    fn let_go(&mut self) {
        let mut here: FxHashSet<Id> = self.geometry.places.iter().map(|it| it.node.id).collect();
        self.near(&mut here);
        self.parts.retain(|id, _| here.contains(id));
        let gone = self.slots.keys().filter(|id| !here.contains(id));
        for id in gone.copied().collect::<Vec<_>>() {
            self.part_with(id);
        }
        self.words.retain(|id, _| here.contains(id));
        self.slots.retain(|id, _| here.contains(id));
        self.appeared.retain(|id| here.contains(id));
        let parting = &mut self.parting;
        self.lists.retain(|id, roll| {
            let stays = here.contains(id);
            if !stays {
                parting.extend(roll.borrow_mut().leave());
            }
            stays
        });
        self.sideways.retain(|id, _| here.contains(id));
        self.swipes.retain(|id, _| here.contains(id));
        self.motions.retain(|(id, _), _| here.contains(id));
        self.causes.retain(|id, _| here.contains(id));
        self.fits.retain(|id, _| here.contains(id));
        self.held = self.held.filter(|id| here.contains(id));
        let ends = self.picked_ends();
        if ends.is_some_and(|ends| ends.iter().any(|end| !here.contains(end))) {
            self.picked = None;
        }
        if self
            .help
            .as_ref()
            .is_some_and(|(id, ..)| !here.contains(id))
        {
            self.help = None;
        }
    }

    /// Brings what eases to where it is now.
    fn ease(&mut self) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let mut moved = [false; 2];
        self.ease_in(&root, None, &mut moved);
        if moved[0] {
            self.shop.round += 1;
            self.stale = true;
        }
        self.dirty |= moved[0] || moved[1];
        self.easing = self.moving();
    }

    fn ease_in(&mut self, node: &Rc<Node<A>>, within: Option<Id>, moved: &mut [bool; 2]) {
        let (eases, comes) = (node.style.eases, node.style.comes);
        if eases.is_some() || comes.is_some() {
            let exact = |len| match len {
                Len::Exactly(length) => Some(length),
                Len::Fit | Len::Grow => None,
            };
            let leaving = node.leaving.get();
            let here = if leaving { 0.0 } else { 1.0 };
            // It comes to a screen that is already there; what comes with
            // all that is around it is there at once.
            let arrives = || leaving || within.is_some_and(|id| self.geometry.find(id).is_some());
            let first = if comes.is_some() && arrives() {
                0.0
            } else {
                1.0
            };
            let whole = |over: Option<Time>, to: Option<f32>| Some((over?, to?, to?));
            let to = [
                whole(eases, exact(node.style.width)),
                whole(eases, exact(node.style.height)),
                whole(eases, Some(node.style.fade)),
                comes.map(|over| (over, here, first)),
            ];
            let cause = node.style.cause;
            let was = cause.and_then(|cause| self.causes.insert(node.id, cause));
            let same = cause.is_some() && was == cause;
            let mut eased = [None; 4];
            for (which, to) in to.into_iter().enumerate() {
                let Some((over, to, first)) = to else {
                    continue;
                };
                let over = match self.around.reduced_motion {
                    true => Time::ZERO,
                    false => over,
                };
                let key = (node.id, which);
                let kept = self.motions.get(&key).copied();
                let kept = kept.unwrap_or(Motion::still(first, self.now));
                let motion = match kept.to == to {
                    true => kept,
                    // Whether it comes or goes is a cause of its own.
                    false if same && which < 3 => kept.led(to, self.now),
                    false => kept.turned(to, self.now, over),
                };
                self.motions.insert(key, motion);
                eased[which] = Some(motion.at(self.now));
            }
            if eased[1].is_none()
                && let Some((_, motion)) = self.fits.get(&node.id)
                && self.now < motion.ends()
            {
                eased[1] = Some(motion.at(self.now));
            }
            let was = node.eased.replace(eased);
            moved[0] |= (was[0], was[1], was[3]) != (eased[0], eased[1], eased[3]);
            moved[1] |= was[2] != eased[2];
        }
        let float = node.float.iter().map(|it| &it.what);
        for kid in node.kids.iter().chain(float) {
            self.ease_in(kid, Some(node.id), moved);
        }
        if let Is::List(roll) = &node.is
            && node.kids.is_empty()
        {
            let rows = roll.borrow().nodes();
            // One scrolled into sight has not just come.
            rows.for_each(|row| self.ease_in(&row, None, moved));
        }
    }

    // Input.

    pub fn input(&mut self, input: Input, now: Time) -> Came<A> {
        self.level(now);
        let mut came = Came::default();
        match input {
            Input::Moved(at) => {
                let was = self.pointer.replace(self.in_points(at));
                self.glance.put_away &= was == self.pointer;
                self.point();
                if was != self.pointer {
                    self.moved();
                }
                if let Some(held) = self.held {
                    self.drag_list(held, self.in_points(at), Dragged::Moved);
                    let to = self.in_points(at) - self.grip;
                    let held = self.geometry.find(held);
                    let drags = held.and_then(|it| it.node.says.drags.as_ref());
                    came.actions.extend(drags.map(|does| does(to)));
                }
                self.pick_on();
                if let Some(slot) = self.held.or(self.slot_over()) {
                    self.tell(slot, Input::Moved(at), &mut came);
                }
            }
            Input::Left => {
                self.pointer = None;
                self.point();
            }
            Input::Down(press) => {
                self.by_tab = false;
                self.pointer = Some(self.in_points(press.at));
                self.point();
                self.rested();
                let slid = self.slid.is_some_and(|at| self.now < at + SETTLES);
                if press.button == Button::Main && slid && self.is_still() {
                    return came;
                }
                self.clicked = self.pointer;
                self.slid = None;
                self.press_glance();
                self.finish_composing();
                // Beside what is open over the screen.
                if self.over.is_empty() && self.dismiss(&mut came) {
                    return came;
                }
                if press.button == Button::Second {
                    self.second(&press, &mut came);
                }
                if press.button == Button::Main {
                    let over = self.over.clone();
                    let at = self.in_points(press.at);
                    let link = self.link_at(at).map(|(link, _)| link);
                    self.pressed = link.and_then(|link| Some((link, self.link(link)?)));
                    // Where a list's words are selected, a press on them is
                    // not for the list.
                    let place = self.geometry.over(at).first().copied();
                    let read = place.and_then(|place| self.geometry.scope(place));
                    let mut takes = over.iter().copied();
                    let takes = takes.find(|id| self.takes_presses(*id) && read != Some(*id));
                    self.held = takes;
                    let held = takes.and_then(|id| self.geometry.find(id));
                    self.said = held.map(|place| place.node.clone());
                    self.give_keys(self.keys_go_to(takes, &over));
                    if let Some(held) = self.held {
                        let place = self.geometry.find(held);
                        self.grip = place.map_or(at, |it| at - it.at.at());
                        let down = Dragged::Down(press.modifiers);
                        self.drag_list(held, self.in_points(press.at), down);
                    }
                    let words = takes.is_none_or(|id| self.is_read(id));
                    let picks = words && self.pick(&press, place);
                    if !words {
                        self.unpick();
                    }
                    if takes.is_none() && !picks && self.under(press.at) == Under::Title {
                        came.asks.push(Ask::DragWindow);
                    }
                }
                let own = press.button != Button::Main || self.held == self.slot_over();
                if let Some(slot) = self.slot_over().filter(|_| own) {
                    if press.button == Button::Second && self.takes_keys(slot) {
                        self.focus(Some(slot), false);
                    }
                    self.tell(slot, Input::Down(press), &mut came);
                }
                self.dirty = true;
            }
            Input::Up(press) => {
                self.pointer = Some(self.in_points(press.at));
                self.point();
                if press.button == Button::Main {
                    self.pick_done();
                    let at = self.in_points(press.at);
                    let on = self.link_at(at).map(|(link, _)| link);
                    let link = self.pressed.take().filter(|(link, _)| on == Some(*link));
                    if let Some((_, link)) = link.filter(|_| self.picked_words().is_none()) {
                        follow(&link, &mut came);
                    }
                }
                if press.button == Button::Main
                    && let (Some(held), Some(said)) = (self.held.take(), self.said.take())
                {
                    self.tell(held, Input::Up(press), &mut came);
                    self.drag_list(held, self.in_points(press.at), Dragged::Up);
                    if self.over.contains(&held) {
                        self.act_as(&said, self.is_aside(press.modifiers), &mut came);
                    }
                }
                self.dirty = true;
            }
            Input::Touch(touch) => self.touch(touch, &mut came),
            Input::Scroll(scroll) => {
                self.clicked = None;
                self.pointer = Some(self.in_points(scroll.at));
                self.point();
                self.rested();
                let geometry = self.geometry.clone();
                if let Some(place) = geometry.scrolled(self.in_points(scroll.at), scroll.by) {
                    self.scroll_what(place.node.id, scroll, &mut came);
                }
            }
            Input::Key(mut press) => {
                self.rested();
                // The Mac's other Escape, where no menu has it.
                let held = Modifiers {
                    command: true,
                    ..Modifiers::default()
                };
                let period = (press.key, press.modifiers) == (Key::Char('.'), held);
                let free = matches!(self.shortcut(&press), None | Some(ItemDoes::Nothing));
                if self.around.command && period && free {
                    (press.key, press.modifiers) = (Key::Escape, Modifiers::default());
                }
                self.key(press, &mut came);
            }
            Input::Modifiers(modifiers) => {
                self.modifiers = modifiers;
                if let Some(focus) = self.focus {
                    self.tell(focus, Input::Modifiers(modifiers), &mut came);
                }
            }
            Input::Drag(files) => {
                match &files {
                    Drag::Over { at, .. } | Drag::Dropped { at, .. } => {
                        self.pointer = Some(self.in_points(*at));
                    }
                    Drag::Left => self.pointer = None,
                }
                self.point();
                self.drops_on = None;
                self.dirty = true;
                let over = self.slot_over();
                let was = std::mem::replace(&mut self.files_over, over);
                if let Some(was) = was.filter(|was| Some(*was) != over) {
                    self.tell(was, Input::Drag(Drag::Left), &mut came);
                }
                if let Some(slot) = over {
                    if matches!(files, Drag::Dropped { .. }) && self.takes_keys(slot) {
                        self.focus(Some(slot), false);
                    }
                    self.tell(slot, Input::Drag(files), &mut came);
                } else {
                    let geometry = self.geometry.clone();
                    let mut over = self.over.iter().filter_map(|id| geometry.find(*id));
                    let on = over.find_map(|it| Some((&it.node, it.node.says.drops.as_ref()?)));
                    match (files, on) {
                        (Drag::Over { folders, words, .. }, Some((on, _))) => {
                            let of_use = !words && (folders || !on.says.drops_only_folders);
                            self.drops_on = of_use.then_some(on.id);
                        }
                        (Drag::Dropped { clip, .. }, Some((_, does)))
                            if !clip.files.is_empty() || clip.picture.is_some() =>
                        {
                            came.actions.push(does(clip));
                        }
                        _ => {}
                    }
                }
            }
            Input::Pasted(clip) => {
                if let Some(of) = self.pastes.take().or(self.focus) {
                    self.tell(of, Input::Pasted(clip), &mut came);
                }
            }
            Input::Chosen(number) if number >= BESIDE => {
                let beside = self.beside.as_ref();
                let does = beside.and_then(|menu| menu.does.get((number - BESIDE) as usize));
                // The keyboard may be elsewhere than where they were selected.
                let of = beside.and_then(|menu| match menu.of {
                    Marked::Kept(id, _) => Some(id),
                    Marked::Words(_) => None,
                });
                let of = of.or(self.focus);
                if let Some(does) = does.cloned() {
                    // They are done with, unless it was to select more.
                    let more = matches!(does, ItemDoes::Edit(Edit::SelectAll));
                    self.does(does, of, &mut came);
                    if !more {
                        self.unpick();
                        self.unpick_kept(None);
                    }
                }
            }
            Input::Chosen(number) => {
                let does = match number.checked_sub(OPENED) {
                    Some(at) => self.opened.get(at as usize),
                    None => self.barred.get(number as usize),
                };
                // A menu is of what it opened over, though the keyboard be
                // elsewhere, and the bar's is of what has that.
                let opener = self.opener.filter(|_| number >= OPENED);
                if let Some(opener) = opener {
                    self.hold_still(opener);
                }
                if let Some(does) = does.cloned() {
                    let of = opener.filter(|id| self.is_slot(*id)).or(self.focus);
                    self.does(does, of, &mut came);
                }
            }
            Input::CanPaste(can) => {
                if let Some(of) = self.pastes.take() {
                    self.tell(of, Input::CanPaste(can), &mut came);
                }
            }
            Input::MenuClosed => {
                self.held = None;
                if let Some((at, _)) = self.kept_offer() {
                    let of = self.geometry.places[at].node.id;
                    self.tell(of, Input::MenuClosed, &mut came);
                }
            }
            Input::PageHasKeys(page) => self.page_has_keys(page),
            Input::LeftPage { back, .. } => self.tab(back),
            Input::PageTall { page, height } => {
                let height = height / self.around.scale;
                if self.shop.pages.insert(page, height) != Some(height) {
                    self.shop.round += 1;
                    (self.stale, self.dirty) = (true, true);
                }
            }
            Input::PageLostKeys(page) => {
                if self.keyboard() == Keyboard::Page(page) {
                    self.focus(None, false);
                }
            }
            Input::ToTop => self.go_to_top(),
            Input::Access(request) => {
                let target = Id(request.target_node.0);
                let link = self.link_called(target);
                match request.action {
                    accesskit::Action::Click => match link {
                        Some(link) => {
                            let link = self.link(link);
                            link.iter().for_each(|link| follow(link, &mut came));
                        }
                        None if self.opens_second(target, &mut came) => {}
                        None => self.act(target, false, &mut came),
                    },
                    accesskit::Action::Focus => {
                        self.reveal(target);
                        let target = Some(target).filter(|id| self.takes_keys(*id));
                        self.focus(target, true);
                    }
                    accesskit::Action::ScrollIntoView => self.reveal(target),
                    accesskit::Action::ScrollUp | accesskit::Action::ScrollLeft => {
                        self.turn_page(target, true);
                    }
                    accesskit::Action::ScrollDown | accesskit::Action::ScrollRight => {
                        self.turn_page(target, false);
                    }
                    _ => match self.offers(&request) {
                        Some(does) => came.actions.push(does),
                        None => self.tell(target, Input::Access(request), &mut came),
                    },
                }
                self.dirty = true;
            }
        }
        came
    }

    /// What a screen reader chose of a menu it was told of. What is kept has
    /// actions of its own.
    fn offers(&self, asked: &accesskit::ActionRequest) -> Option<A> {
        let Some(accesskit::ActionData::CustomAction(number)) = asked.data else {
            return None;
        };
        let at = self.geometry.at(Id(asked.target_node.0))?;
        let offered = self.geometry.offered(self.geometry.offers_from(at)?);
        let (_, does) = offered.into_iter().nth(usize::try_from(number).ok()?)?;
        Some(does)
    }

    /// A press beside what is open over the screen. Whether something is.
    pub(crate) fn dismiss(&self, came: &mut Came<A>) -> bool {
        let layer = self.geometry.top();
        came.actions
            .extend(layer.and_then(|layer| layer.dismissed.clone()));
        layer.is_some()
    }

    /// Where a press sends the keyboard, if anywhere else: `takes` is what it
    /// is for, and `over` all it is on. A button leaves the keyboard with the
    /// field it is pressed beside.
    pub(crate) fn keys_go_to(&self, takes: Option<Id>, over: &[Id]) -> Option<Id> {
        let mut around = over.iter().copied();
        let to = match takes {
            Some(id) if self.is_control(id) && !self.is_step(id) => None,
            Some(id) if self.takes_keys(id) => Some(id),
            Some(_) => around.find_map(|id| self.field_of(id)),
            None => around.find_map(|id| match self.takes_keys(id) {
                true => Some(id),
                false => self.field_of(id),
            }),
        };
        to.filter(|id| self.takes_keys(*id))
    }

    pub(crate) fn give_keys(&mut self, to: Option<Id>) {
        self.focus(to.or(self.focus), false);
    }

    /// Moves something that scrolls.
    pub(crate) fn scroll_what(&mut self, id: Id, scroll: Scroll, came: &mut Came<A>) {
        let geometry = self.geometry.clone();
        let Some(place) = geometry.find(id) else {
            return;
        };
        match &place.node.is {
            Is::Sideways(aside) => {
                aside.borrow_mut().go(-scroll.by.x / self.around.scale);
                (self.stale, self.dirty) = (true, true);
            }
            Is::List(_) => self.scroll_list(id, scroll.by.y, scroll.how),
            _ => self.tell(id, Input::Scroll(scroll), came),
        }
    }

    pub(crate) fn in_points(&self, at: Point) -> Point {
        at * (1.0 / self.around.scale)
    }

    /// Hands an input to what is kept under an id, in points.
    pub(crate) fn tell(&mut self, id: Id, input: Input, came: &mut Came<A>) {
        let geometry = self.geometry.clone();
        let Some(place) = geometry.find(id) else {
            return;
        };
        let Is::Slot(kept) = &place.node.is else {
            return;
        };
        let to = |at: Point| at * (1.0 / self.around.scale);
        let input = match input {
            Input::Moved(at) => Input::Moved(to(at)),
            Input::Down(press) => Input::Down(crate::window::Press {
                at: to(press.at),
                ..press
            }),
            Input::Up(press) => Input::Up(crate::window::Press {
                at: to(press.at),
                ..press
            }),
            Input::Scroll(scroll) => Input::Scroll(crate::window::Scroll {
                at: to(scroll.at),
                by: to(scroll.by),
                ..scroll
            }),
            Input::Drag(Drag::Over { at, folders, words }) => Input::Drag(Drag::Over {
                at: to(at),
                folders,
                words,
            }),
            Input::Drag(Drag::Dropped { at, clip }) => {
                Input::Drag(Drag::Dropped { at: to(at), clip })
            }
            other => other,
        };
        let more = kept.borrow_mut().input(&input, place.inside(), self.now);
        if more.menu.is_some() {
            self.opener = Some(id);
        }
        if more.asks.contains(&Ask::CanPaste) {
            self.pastes = Some(id);
        }
        self.add(more, came);
        // It may stand another way now, and be of another size.
        self.shop.round += 1;
        (self.stale, self.dirty) = (true, true);
    }

    fn add(&mut self, more: Came<A>, came: &mut Came<A>) {
        came.actions.extend(more.actions);
        came.asks.extend(more.asks);
        if let Some((items, at)) = more.menu {
            self.open(&items, at * self.around.scale, None, came);
        }
    }

    /// One of the system's own commands for words, for what has them.
    fn edit(&mut self, edit: Edit, of: Option<Id>, came: &mut Came<A>) {
        match edit {
            Edit::Copy => {
                if let Some(copy) = self.copy_picked() {
                    came.asks.push(copy);
                    return;
                }
            }
            Edit::SelectAll if self.picked.is_some() => {
                self.pick_all();
                return;
            }
            Edit::Reveal => {
                let picked = self.picked_ends().map(|[_, to]| to);
                if let Some(at) = picked.or(self.focus) {
                    self.reveal(at);
                    self.dirty = true;
                }
                if picked.is_some() {
                    return;
                }
            }
            _ => {}
        }
        let geometry = self.geometry.clone();
        let place = of.and_then(|id| geometry.find(id));
        if let Some(Is::Slot(kept)) = place.map(|place| &place.node.is) {
            let more = kept.borrow_mut().edit(edit);
            if edit == Edit::SelectAll {
                self.unpick();
            }
            if more.asks.contains(&Ask::Paste) {
                self.pastes = of;
            }
            self.add(more, came);
            self.shop.round += 1;
            (self.stale, self.dirty) = (true, true);
        }
    }

    fn does(&mut self, does: ItemDoes<A>, of: Option<Id>, came: &mut Came<A>) {
        self.finish_composing();
        came.actions.extend(self.drain());
        match does {
            ItemDoes::Nothing => {}
            ItemDoes::Act(action) => came.actions.push(action),
            ItemDoes::Edit(edit) => self.edit(edit, of, came),
            ItemDoes::Words(does) => {
                // The words are what copying them would give.
                let mut copied = Came::default();
                self.edit(Edit::Copy, of, &mut copied);
                let words = copied.asks.into_iter().find_map(|ask| match ask {
                    Ask::Copy(clip) => clip.text,
                    _ => None,
                });
                came.actions.extend(words.map(|words| does.of(words)));
            }
        }
    }

    /// The innermost thing kept that the pointer is over, unless a control
    /// in it is nearer.
    fn slot_over(&self) -> Option<Id> {
        let found = self.over.iter().copied();
        let mut found = found.filter(|id| self.is_slot(*id) || self.is_control(*id));
        found.next().filter(|id| self.is_slot(*id))
    }

    fn is_control(&self, id: Id) -> bool {
        self.geometry
            .find(id)
            .is_some_and(|it| it.node.is_control())
    }

    fn takes_presses(&self, id: Id) -> bool {
        let found = self.geometry.find(id);
        found.is_some_and(|place| match &place.node.is {
            Is::Slot(kept) => kept.borrow().takes_presses(),
            Is::Page(_) | Is::Bar(_) => true,
            Is::List(roll) => roll.borrow().takes_presses(),
            _ => place.node.is_control() || place.node.says.drags.is_some(),
        })
    }

    fn takes_keys(&self, id: Id) -> bool {
        self.geometry
            .find(id)
            .is_some_and(|place| place.node.takes_keys())
    }

    fn page_has_keys(&mut self, page: u64) {
        let found = self.geometry.places.iter();
        let mut found = found
            .filter(|place| matches!(place.node.is, Is::Page(it) if it == page))
            .map(|place| place.node.id);
        let page = found.next_back();
        self.focus(page, false);
    }

    /// The field a press beside it is for.
    fn field_of(&self, id: Id) -> Option<Id> {
        let geometry = &self.geometry;
        let around = geometry.places.iter().position(|it| it.node.id == id)?;
        if !geometry.places[around].node.style.leads_to_field {
            return None;
        }
        let mut inside = (around + 1..geometry.places.len())
            .filter(|at| geometry.within(*at).any(|it| it == around))
            .map(|at| &geometry.places[at].node);
        let writes = |node: &&Rc<Node<A>>| matches!(node.is, Is::Slot(_) | Is::Page(_));
        let field = inside.find(|node| writes(node) && node.takes_keys());
        field.map(|node| node.id)
    }

    /// Whether something pressed is a row the arrows go on from.
    fn is_step(&self, id: Id) -> bool {
        let list = self.list_around(id);
        list.is_some_and(|(list, roll)| list != id && roll.borrow().steps())
    }

    /// Whether what is held is the system's key for shortcuts, alone.
    fn is_aside(&self, held: Modifiers) -> bool {
        let command = self.around.command;
        held == Modifiers {
            command,
            control: !command,
            ..Modifiers::default()
        }
    }

    /// What pressing this does, or what it does aside.
    fn act(&mut self, id: Id, aside: bool, came: &mut Came<A>) {
        let node = self.geometry.find(id).map(|place| place.node.clone());
        if let Some(node) = node {
            self.act_as(&node, aside, came);
        }
    }

    /// What pressing an element did as it was described here.
    pub(crate) fn act_as(&mut self, node: &Node<A>, aside: bool, came: &mut Came<A>) {
        let geometry = self.geometry.clone();
        let Some(place) = geometry.find(node.id) else {
            return;
        };
        self.hold_still(node.id);
        self.opener = Some(node.id);
        let says = &node.says;
        let again = says.press_again.as_ref();
        let again = again.filter(|_| {
            let soon = |(id, at): (Id, Time)| id == node.id && self.now < at + TWICE;
            self.pressed_at.is_some_and(soon)
        });
        if node.is_ready() {
            self.pressed_at = Some((node.id, self.now));
        }
        match says.hands_keys {
            Some(Some(page)) => self.page_has_keys(page),
            Some(None) => self.focus(None, false),
            None => {}
        }
        if let Some(action) = again {
            // A third press is a first one.
            self.pressed_at = None;
            came.actions.push(action.clone());
        } else if let Some(action) = says.press_aside.as_ref().filter(|_| aside) {
            came.actions.push(action.clone());
        } else if let Some(action) = says.press.as_ref().and_then(Offer::ready) {
            came.actions.push(action.clone());
        } else if !says.menu.is_empty() {
            let corner = point(place.at.x, place.at.bottom() + 2.0);
            self.open(&says.menu, corner * self.around.scale, Some(place.at), came);
        }
    }

    /// Opens a menu at a place in pixels; what it is of is in points.
    fn open(&mut self, items: &[Item<A>], at: Point, of: Option<Rect>, came: &mut Came<A>) {
        self.opened.clear();
        let items = numbered(items, OPENED, &mut self.opened);
        self.menu.clone_from(&items);
        let of = of.map(|of| of * self.around.scale);
        came.asks.push(Ask::Menu { items, at, of });
    }

    /// A menu the system opens by itself, and what it is of, in points.
    pub(crate) fn menu_of(&mut self, items: &[Item<A>], of: Round) -> MenuOf {
        self.opened.clear();
        let scale = self.around.scale;
        let items = numbered(items, OPENED, &mut self.opened);
        self.menu.clone_from(&items);
        MenuOf {
            items,
            of: Round {
                rect: of.rect * scale,
                radii: of.radii.map(|radius| radius * scale),
            },
        }
    }

    /// The menu beside what a finger has selected.
    pub(crate) fn over_words(&mut self, now: Time) -> Option<MenuOf> {
        self.level(now);
        let (of, marks) = match self.picked_shows() {
            Some(of) => (of, Marked::Words(self.picked_marks()?)),
            None => self.kept_shows()?,
        };
        if self.finger_moves() {
            return None;
        }
        let says = self.picked_says();
        let same = |menu: &WordsMenu<A>| {
            let one = match (&menu.says, &says) {
                (Some(was), Some(says)) => Rc::ptr_eq(was, says),
                (was, says) => was.is_none() && says.is_none(),
            };
            menu.of == marks && one
        };
        if !self.beside.as_ref().is_some_and(same) {
            let mut does = Vec::new();
            let items = match &marks {
                Marked::Words(_) => self.picked_items()?,
                Marked::Kept(id, _) => match &self.geometry.find(*id)?.node.is {
                    Is::Slot(kept) => kept.borrow().does_with_picked(),
                    _ => return None,
                },
            };
            let items = numbered(&items, BESIDE, &mut does);
            self.beside = Some(WordsMenu {
                of: marks,
                says,
                items,
                does,
            });
        }
        Some(MenuOf {
            items: self.beside.as_ref()?.items.clone(),
            of: (of * self.around.scale).into(),
        })
    }

    /// Where what a finger selected in something kept is, or where it asked
    /// for a menu, once that is let go.
    fn kept_shows(&mut self) -> Option<(Rect, Marked)> {
        if self.picked.is_some() || self.is_fingered() {
            return None;
        }
        let (at, [first, last]) = self.kept_ends().or_else(|| self.kept_offer())?;
        let place = &self.geometry.places[at];
        // Of more than a line there is some at either side.
        let whole = match first.y == last.y {
            true => first.around(last),
            false => rect(place.at.x, first.y, place.at.width, last.bottom() - first.y),
        };
        let shows = whole.both(place.at).both(place.clip.rect);
        (!shows.is_empty()).then_some((shows, Marked::Kept(place.node.id, [first, last])))
    }

    /// The number of an item in the menu last opened, or beside selected
    /// words, by its name.
    pub(crate) fn item_named(&self, name: &str) -> Option<u32> {
        fn find(items: &[MenuItem], wanted: &str) -> Option<u32> {
            items.iter().find_map(|item| match item {
                MenuItem::Item {
                    number,
                    name,
                    off: None,
                    ..
                } if name == wanted => Some(*number),
                MenuItem::Under { items, .. } => find(items, wanted),
                _ => None,
            })
        }
        let kept = self.kept_ends().or_else(|| self.kept_offer());
        let selected = self.picked.is_some() || kept.is_some();
        let beside = self.beside.as_ref().filter(|_| selected);
        let beside = beside.and_then(|menu| find(&menu.items, name));
        beside.or_else(|| find(&self.menu, name))
    }

    fn second(&mut self, press: &crate::window::Press, came: &mut Came<A>) {
        let at = press.at;
        if let Some((link, _)) = self.link_at(self.in_points(at))
            && let Some(link) = self.link(link).filter(|link| !link.menu.is_empty())
        {
            self.open(&link.menu, at, None, came);
            return;
        }
        let place = self.geometry.over(self.in_points(at)).first().copied();
        let items = self.pick_menu(press, place);
        if !items.is_empty() {
            self.open(&items, at, None, came);
            return;
        }
        let geometry = self.geometry.clone();
        let mut over = self.over.iter().filter_map(|id| geometry.find(*id));
        if let Some(place) = over.find(|place| !place.node.says.second.is_empty()) {
            self.opener = Some(place.node.id);
            self.open(&place.node.says.second, at, None, came);
        }
    }

    /// Opens an element's second menu under it, for one who asked without the
    /// pointer.
    fn open_second(&mut self, place: &Place<A>, came: &mut Came<A>) {
        let corner = point(place.at.x, place.at.bottom());
        let corner = corner * self.around.scale;
        self.open(&place.node.says.second, corner, Some(place.at), came);
    }

    /// Opens the second menu a screen reader knows by this id, if it is one's.
    fn opens_second(&mut self, id: Id, came: &mut Came<A>) -> bool {
        let geometry = self.geometry.clone();
        let mut with = geometry.places.iter();
        let place = with.find(|place| {
            !place.node.says.second.is_empty() && crate::access::menu_of(place.node.id) == id
        });
        if let Some(place) = place {
            self.opener = Some(place.node.id);
            self.open_second(place, came);
        }
        place.is_some()
    }

    fn key(&mut self, press: KeyPress, came: &mut Came<A>) {
        came.actions.extend(self.at_every_key());
        let geometry = self.geometry.clone();
        let place = self.focus.and_then(|id| geometry.find(id));
        let keeps = place.is_some_and(|place| match &place.node.is {
            Is::Slot(kept) => kept.borrow().keeps_key(&press),
            _ => false,
        });
        if let Some(does) = self.shortcut(&press).filter(|_| !keeps) {
            self.does(does, self.focus, came);
            return;
        }
        // The way out of what keeps Tab for itself.
        let held = press.modifiers;
        if press.key == Key::Tab && held.control && !(held.alt || held.command) {
            self.tab(held.shift);
            return;
        }
        let mac = self.around.command;
        let does = crate::keys::does(&press, mac);
        let copies = does == Some(crate::keys::Does::Edit(Edit::Copy));
        if let Some(Is::Slot(kept)) = place.map(|place| &place.node.is)
            && !(copies && self.picked_words().is_some())
            && kept.borrow().takes_key(&press)
        {
            let focus = self.focus.expect("found by it");
            self.tell(focus, Input::Key(press), came);
            // One selection at a time: the last one made.
            let chose = self.typing().map(|field| field.selection());
            if chose.is_some_and(|it| it.from != it.to) {
                self.unpick();
            }
            return;
        }
        let plain = !(held.control || held.alt || held.command);
        let focus = self.focus.and_then(|id| geometry.at(id));
        let mut around = focus.into_iter().flat_map(|at| geometry.within(at));
        if plain && around.any(|at| geometry.places[at].node.says.every_key.is_some()) {
            return;
        }
        let aside = press.key == Key::Enter && self.is_aside(held);
        let button = self.focus.filter(|focus| self.is_control(*focus));
        let button =
            button.filter(|_| aside || plain && matches!(press.key, Key::Enter | Key::Space));
        let nearest = if button.is_some() { 1 } else { usize::MAX };
        let within = self.focus.and_then(|id| geometry.at(id));
        let within = within.into_iter().flat_map(|at| geometry.within(at));
        let mut within = within.take(nearest);
        let own = within.find_map(|at| geometry.places[at].node.says.keys.as_ref()?(&press));
        if let Some(action) = own {
            came.actions.push(action);
            return;
        }
        // With no field to have them, the commands are for what is selected.
        if let Some(crate::keys::Does::Edit(edit)) = does {
            self.edit(edit, self.focus, came);
            return;
        }
        if press.key == Key::Tab && plain {
            self.tab(held.shift);
            return;
        }
        if press.key == Key::Menu {
            let has = |at: usize| !geometry.places[at].node.says.second.is_empty();
            let focus = self.focus.and_then(|id| geometry.at(id));
            let around = focus.and_then(|focus| geometry.within(focus).find(|&at| has(at)));
            // A list has the keyboard whole, and it is about the row chosen.
            let chosen = |at: &usize| {
                has(*at)
                    && geometry.places[*at].node.says.on == Some(true)
                    && geometry.within(*at).any(|it| Some(it) == focus)
            };
            let place = around.or_else(|| (0..geometry.places.len()).find(chosen));
            if let Some(place) = place.map(|at| &geometry.places[at]) {
                self.open_second(place, came);
            }
            return;
        }
        let keys = Shortcut {
            key: press.key,
            modifiers: held,
        };
        let mut keyed = geometry.live_places().filter(|it| it.node.is_ready());
        let keyed = keyed.find(|it| it.node.says.key == Some(keys));
        // Held down, a key presses a button once.
        if let Some(button) = button.or(keyed.map(|place| place.node.id)) {
            if !press.repeat {
                self.act(button, aside, came);
            }
        } else if held == Modifiers::default()
            && matches!(press.key, Key::Up | Key::Down | Key::Left)
            && self.stepped().is_some()
        {
            if let Some(next) = self.step_to(press.key) {
                self.focus(Some(next), true);
                self.reveal(next);
                self.dirty = true;
            }
        } else if keys == Key::Escape.into()
            && let Some(layer) = geometry.top()
        {
            if !press.repeat {
                came.actions.extend(layer.dismissed.clone());
            }
        } else if keys == Key::Escape.into() && self.stepped().is_some() {
            self.focus(None, false);
        } else if let Some(action) = self.key_to_list(&press) {
            came.actions.extend(action);
        }
    }

    /// A link by the id a screen reader knows it by.
    fn link_called(&self, id: Id) -> Option<Pressed> {
        self.geometry.places.iter().find_map(|place| {
            let links = 0..place.node.says.links.len();
            let mut called = links.map(|link| (place.node.id, link));
            called.find(|(leaf, link)| leaf.within(("link", link)) == id)
        })
    }

    /// Something kept whose words are selected with those around it.
    fn is_read(&self, id: Id) -> bool {
        self.geometry
            .find(id)
            .is_some_and(|place| match &place.node.is {
                Is::Slot(kept) => kept.borrow_mut().reads().is_some(),
                _ => false,
            })
    }

    pub(crate) fn is_slot(&self, id: Id) -> bool {
        let found = self.geometry.find(id);
        found.is_some_and(|place| matches!(place.node.is, Is::Slot(_)))
    }

    /// The action of the menu bar's item with this shortcut.
    fn shortcut(&self, press: &KeyPress) -> Option<ItemDoes<A>> {
        fn find(items: &[MenuItem], press: &KeyPress) -> Option<u32> {
            items.iter().find_map(|item| match item {
                MenuItem::Item {
                    number,
                    shortcut: Some(keys),
                    ..
                } if (keys.key, keys.modifiers) == (press.key, press.modifiers) => Some(*number),
                MenuItem::Under { items, .. } => find(items, press),
                _ => None,
            })
        }
        let number = find(&self.menu_bar.0, press)?;
        self.barred.get(number as usize).cloned()
    }

    /// The keyboard goes to the next control that is ready, or the one
    /// before.
    fn tab(&mut self, back: bool) {
        self.by_tab = true;
        let geometry = self.geometry.clone();
        let stops = geometry.stops();
        let at = stops.iter().position(|id| Some(*id) == self.focus);
        // Something that takes keys as a whole may have the keyboard and be
        // no stop itself, as a card does: on to what is first in it.
        let whole = self.focus.filter(|_| at.is_none());
        let whole = whole.and_then(|id| geometry.by_id.get(&id));
        let past = whole.map_or(0, |from| {
            let before = stops.iter().filter(|id| geometry.by_id[*id] < *from);
            before.count()
        });
        let next = match (at, back) {
            _ if stops.is_empty() => None,
            (None, false) if whole.is_some() => (past < stops.len()).then_some(past),
            (None, true) if whole.is_some() => past.checked_sub(1),
            // From nowhere, to the first or last there is to see.
            (None, false) => stops.iter().position(|id| geometry.shows(*id)),
            (None, true) => stops.iter().rposition(|id| geometry.shows(*id)),
            (Some(at), false) => (at + 1 < stops.len()).then_some(at + 1),
            (Some(at), true) => at.checked_sub(1),
        };
        let next = next.map(|at| stops[at]);
        let round = match back {
            false => stops.first(),
            true => stops.last(),
        };
        let next = self.tab_on(next, back).or(next).or(round.copied());
        self.bring(next, true);
        if let Some(focus) = self.focus {
            self.reveal(focus);
        }
        self.dirty = true;
    }

    /// Scrolls a list or what goes sideways by about what shows of it.
    fn turn_page(&mut self, id: Id, back: bool) {
        let still = self.still();
        if let Some(roll) = self.lists.get(&id) {
            let key = if back { Key::PageUp } else { Key::PageDown };
            let press = KeyPress {
                key,
                modifiers: Modifiers::default(),
                repeat: false,
            };
            roll.borrow_mut().scroll_key(&press, still, self.now);
        } else if let Some(aside) = self.sideways.get(&id) {
            aside.borrow_mut().turn_page(back);
        }
        (self.stale, self.dirty) = (true, true);
    }

    /// Scrolls what an element is in until all of it shows.
    fn reveal(&mut self, id: Id) {
        let geometry = self.geometry.clone();
        let Some(place) = geometry.find(id) else {
            return;
        };
        let mut up = place.parent;
        let mut inside = place;
        while let Some(at) = up {
            let around = &geometry.places[at];
            match &around.node.is {
                Is::List(roll) => self.reveal_in(roll, inside.at, inside.node.id, place.at),
                Is::Sideways(aside) => {
                    let (it, room) = (place.at, around.at);
                    let past = (it.right() - room.right()).max(0.0);
                    // Its start, where not all of it fits.
                    aside.borrow_mut().go(past.min(it.x - room.x));
                    (self.stale, self.dirty) = (true, true);
                }
                _ => {}
            }
            if let Is::Slot(kept) = &around.node.is {
                let mut kids = around.node.kids.iter();
                if let Some(kid) = kids.position(|kid| kid.id == inside.node.id) {
                    kept.borrow_mut().show(kid);
                    self.shop.round += 1;
                    self.stale = true;
                }
            }
            inside = around;
            up = around.parent;
        }
    }

    /// Whether the pointer is where it last pressed.
    fn is_still(&self) -> bool {
        let both = self.clicked.zip(self.pointer);
        both.is_some_and(|(at, now)| (at.x - now.x).hypot(at.y - now.y) < STILL)
    }

    /// A finger is on the screen: there is no pointer for anything to be
    /// under.
    pub(crate) fn no_pointer(&mut self) {
        if self.pointer.take().is_some() {
            self.point();
        }
    }

    /// Works out what the pointer is over.
    fn point(&mut self) {
        if !self.is_still() {
            self.clicked = None;
        }
        let geometry = self.geometry.clone();
        let over = match self.pointer {
            Some(at) => geometry.over(at),
            None => Vec::new(),
        };
        let over: Vec<Id> = over.iter().map(|&at| geometry.places[at].node.id).collect();
        if self.over != over {
            let was = std::mem::replace(&mut self.over, over);
            let on = self.over.iter().copied().find(|id| self.is_control(*id));
            let on = on.filter(|id| !was.contains(id) && self.list_around(*id).is_some());
            if on.is_some() && self.is_still() {
                self.slid = Some(self.now);
            }
            let says = |id: &Id| geometry.find(*id).map(|place| &place.node.says);
            // What it was over may be gone, and is left all the same.
            let over = self.over.iter();
            let leaves = over.filter_map(|id| Some((*id, says(id)?.left.clone()?)));
            let leaves: Vec<_> = leaves.collect();
            for (id, left) in std::mem::replace(&mut self.leaves, leaves) {
                if !self.over.contains(&id) {
                    self.parting.push(left);
                }
            }
            for id in self.over.iter().filter(|id| !was.contains(id)) {
                let pointed = says(id).and_then(|says| says.pointed.clone());
                if pointed.is_some() && self.goes_on_across(&geometry, *id) {
                    self.crossed.what = Some((*id, self.now + LEAVES));
                } else {
                    self.parting.extend(pointed);
                }
            }
            self.dirty = true;
        }
        if let Some((id, _)) = self.crossed.what {
            if !self.over.contains(&id) {
                self.crossed.what = None;
            } else if self.goes_on_across(&geometry, id) {
                self.crossed.what = Some((id, self.now + LEAVES));
            }
        }
        self.crossed.from = self.pointer;
        let link = self.pointer.and_then(|at| self.link_at(at));
        let link = link.map(|((leaf, link), _)| leaf.within(("link", link)));
        if self.over_link != link {
            self.over_link = link;
            self.dirty = true;
        }
        let helped = link.or(self.over.iter().copied().find(|id| {
            let place = geometry.find(*id);
            place.is_some_and(|it| it.node.says.help.is_some() || it.node.why_not().is_some())
        }));
        if self.resting.map(|(id, _)| id) != helped {
            self.resting = helped.map(|id| (id, None));
            self.drop_help();
        }
        self.glance();
    }

    /// Whether the pointer is on its way from this to the column after its own,
    /// where [the columns lead on](El::leads_across).
    fn goes_on_across(&self, geometry: &Geometry<A>, id: Id) -> bool {
        let (Some(from), Some(to)) = (self.crossed.from, self.pointer) else {
            return false;
        };
        let Some(at) = geometry.at(id) else {
            return false;
        };
        let mut up = geometry.within(at).zip(geometry.within(at).skip(1));
        let across = up.find(|(_, around)| geometry.places[*around].node.style.leads_across);
        let Some((column, around)) = across else {
            return false;
        };
        let kids = &geometry.places[around].node.kids;
        let mut after = kids
            .iter()
            .skip_while(|kid| kid.id != geometry.places[column].node.id);
        let next = after.nth(1).and_then(|kid| geometry.find(kid.id));
        next.is_some_and(|next| next.at.is_ahead(from, to))
    }

    fn point_at_crossed(&mut self) {
        let Some((id, _)) = self.crossed.what.filter(|(_, due)| *due <= self.now) else {
            return;
        };
        self.crossed.what = None;
        let geometry = self.geometry.clone();
        let place = geometry.find(id);
        self.parting
            .extend(place.and_then(|place| place.node.says.pointed.clone()));
        self.dirty = true;
    }

    /// Sees which card the pointer asks for, and from when.
    fn glance(&mut self) {
        let geometry = self.geometry.clone();
        let node = |id: Id| geometry.find(id).map(|place| &place.node);
        let is = &mut self.glance;
        let card = is.open.and_then(node).and_then(|node| node.card());
        let card = card.and_then(|card| geometry.find(card.what.id));
        let from = std::mem::replace(&mut is.from, self.pointer);
        let on_its_way = card.zip(from.zip(self.pointer));
        let on_its_way = on_its_way.is_some_and(|(card, (from, to))| card.at.is_ahead(from, to));
        if on_its_way {
            is.headed = Some(self.now);
        }
        // A button held down is for something else.
        if self.held.is_some() {
            return;
        }
        let over = &self.over;
        let to = match card.is_some_and(|card| over.last() == Some(&card.node.id)) {
            true => is.open,
            false => over
                .iter()
                .copied()
                .find(|id| node(*id).is_some_and(|node| node.card().is_some())),
        };
        if std::mem::replace(&mut is.to, to) == to && !on_its_way {
            return;
        }
        if is.put_away {
            is.due = None;
            return;
        }
        let headed = is.headed.is_some_and(|since| self.now < since + LEAVES);
        let rests = |id| match node(id)?.float.as_ref()?.until {
            Until::Left(rests) => Some(rests),
            Until::Dismissed(_) => None,
        };
        let rests = to.and_then(rests).unwrap_or(LEAVES);
        let waits = match is.open {
            None => rests,
            Some(_) if headed => LEAVES,
            Some(_) => rests.min(LEAVES),
        };
        is.due = (to != is.open).then_some(self.now + waits);
    }

    /// A press on what has a card does what that does, which the card would
    /// be in the way of; where it does nothing else, it shows the card. One in
    /// the card itself is neither.
    fn press_glance(&mut self) {
        let geometry = self.geometry.clone();
        let mut over = self.over.iter().filter_map(|id| geometry.find(*id));
        let Some(place) = over.find(|place| place.node.card().is_some()) else {
            return;
        };
        let open = (!place.node.is_control()).then_some(place.node.id);
        if self.glance.open != open {
            (self.stale, self.dirty) = (true, true);
        }
        (self.glance.open, self.glance.due) = (open, None);
        self.glance.put_away = open.is_none();
    }

    fn show_glance(&mut self) {
        if self.glance.due.is_some_and(|due| due <= self.now) {
            (self.glance.open, self.glance.due) = (self.glance.to, None);
            (self.stale, self.dirty) = (true, true);
        }
    }

    /// A key, a press or a scroll: no help until the pointer moves.
    fn rested(&mut self) {
        if let Some((_, due)) = &mut self.resting {
            *due = None;
        }
        self.drop_help();
    }

    fn drop_help(&mut self) {
        if self.help.take().is_some() {
            self.helped = Some(self.now);
            (self.stale, self.dirty) = (true, true);
        }
    }

    /// The pointer moved: help is due once it has rested on what it is over.
    fn moved(&mut self) {
        let looks_on = self.helped.is_some_and(|gone| self.now < gone + LOOKS_ON);
        let rests = if looks_on { LOOKS_ON } else { RESTS };
        if let Some((_, due @ None)) = &mut self.resting
            && self.help.is_none()
        {
            *due = Some(self.now + rests);
        }
    }

    fn show_help(&mut self) {
        let Some((id, due)) = &mut self.resting else {
            return;
        };
        if due.take_if(|due| *due <= self.now).is_none() {
            return;
        }
        let id = *id;
        let geometry = self.geometry.clone();
        let at = self.pointer.and_then(|at| self.link_at(at));
        let link = at.and_then(|(link, at)| Some((link.0, at, self.link(link)?)));
        let (id, at, said) = match (&link, geometry.find(id)) {
            (Some((leaf, at, link)), _) => (*leaf, *at, Some(&*link.help)),
            (None, Some(place)) => {
                let why = place.node.why_not();
                (id, place.at, why.or(place.node.says.help.as_deref()))
            }
            (None, None) => return,
        };
        if let Some(said) = said.filter(|said| !said.is_empty()) {
            let el = (self.theme.help)(said);
            let help = self.resolve_as(el, id.within("help"));
            self.help = help.map(|help| (id, at, help));
            (self.stale, self.dirty) = (true, true);
        }
    }

    // What the window reads.

    pub fn under(&self, at: Point) -> Under {
        self.geometry.under(self.in_points(at))
    }

    pub fn takes_drag(&self) -> bool {
        let slot = self.files_over.and_then(|id| self.geometry.find(id));
        self.drops_on.is_some()
            || slot.is_some_and(|place| match &place.node.is {
                Is::Slot(kept) => kept.borrow().takes_drops(),
                _ => false,
            })
    }

    pub fn cursor(&self) -> Cursor {
        if self.over_link.is_some() {
            return Cursor::Hand;
        }
        let held = self.held.or(self.over.first().copied());
        let held = held.and_then(|id| self.geometry.find(id));
        if held.is_some_and(|it| it.node.says.drags.is_some()) {
            return Cursor::Columns;
        }
        let over = self.over.iter().filter_map(|id| self.geometry.find(*id));
        for place in over {
            if place.node.says.aside {
                return Cursor::Arrow;
            }
            if place.node.says.selects.is_some() || self.is_read(place.node.id) {
                return Cursor::Text;
            }
            match &place.node.is {
                _ if place.node.says.role == Some(accesskit::Role::Link) => return Cursor::Hand,
                _ if place.node.is_control() => return Cursor::Arrow,
                Is::Slot(kept) if let Some(cursor) = kept.borrow().cursor() => return cursor,
                Is::Slot(kept) if kept.borrow().typing().is_some() => return Cursor::Text,
                _ => {}
            }
        }
        Cursor::Arrow
    }

    pub fn keyboard(&self) -> Keyboard {
        let place = self.focus.and_then(|id| self.geometry.find(id));
        match place.map(|place| &place.node.is) {
            Some(Is::Page(page)) => Keyboard::Page(*page),
            Some(Is::Slot(kept)) if kept.borrow().typing().is_some() => {
                let (words, place) = kept.borrow().now();
                Keyboard::Field(FieldNow {
                    field: self.focus.map_or(0, |id| id.0),
                    words,
                    place,
                })
            }
            _ if self.typed_at().is_some() => {
                let (words, place) = self.typed.now();
                Keyboard::Field(FieldNow {
                    field: self.focus.map_or(0, |id| id.0),
                    words,
                    place,
                })
            }
            _ => Keyboard::Keys,
        }
    }

    pub fn typing(&self) -> Option<Rc<dyn Typing>> {
        let place = self.geometry.find(self.focus?)?;
        match &place.node.is {
            Is::Slot(kept) => kept.borrow().typing(),
            _ => {
                let at = self.typed_at()?.at * self.around.scale;
                self.typed.stands(rect(at.x, at.y, 1.0, 1.0));
                Some(self.typed.clone())
            }
        }
    }

    pub fn menu_items(&self) -> Rc<Vec<MenuItem>> {
        self.menu_bar.0.clone()
    }

    /// Something is on its way to a new place or size.
    pub fn moving(&self) -> bool {
        let fits = self.fits.values().map(|(_, motion)| motion);
        let mut all = self.motions.values().chain(fits);
        all.any(|it| self.now < it.ends())
    }

    /// When the screen will next look another way by itself.
    pub fn next(&self) -> Option<Time> {
        if self.dirty || self.stale {
            return Some(Time::ZERO);
        }
        let moving = self.moving().then_some(Time::ZERO);
        let help = self.resting.and_then(|(_, due)| due);
        let shown = self.geometry.places.iter();
        let shown = shown.filter(|place| place.shows());
        let own = shown.filter_map(|place| match &place.node.is {
            _ if let Some((long, _)) = place.node.style.pressed => {
                let (_, since) = self.pressed_at?;
                Some(since + long).filter(|ends| self.painted < *ends)
            }
            Is::Slot(kept) => kept.borrow().wakes(self.now),
            Is::Sideways(aside) => aside.borrow().wakes(),
            Is::Swiped(swipe) => swipe.borrow().wakes(),
            Is::List(roll) => {
                let always = self.around.scroll_bars == ScrollBars::Always;
                roll.borrow().wakes(always)
            }
            _ => None,
        });
        let lit = self.flashing.then(|| self.painted + FLASHES);
        let pulls = self.is_pulling().then(|| self.now + PULLS);
        let touched = self.lit_up.and_then(|lit| lit.wakes(self.painted));
        let coasts = self.coast.as_ref().map(|_| Time::ZERO);
        let rests = self.finger.as_ref().and_then(Finger::rests);
        let own = own.chain(touched).chain(coasts).chain(rests);
        let all = own.chain(moving).chain(help).chain(pulls).chain(lit);
        let crossed = self.crossed.what.map(|(_, due)| due);
        all.chain(self.glance.due).chain(crossed).min()
    }

    // Painting.

    /// The screen at this moment; the same frame while nothing moves.
    pub fn frame(&mut self, now: Time) -> Rc<Frame> {
        self.level(now);
        self.show_help();
        self.show_glance();
        self.point_at_crossed();
        let geometry = self.level(now);
        if let Some(finger) = &mut self.finger {
            finger.is_shown(now);
        }
        if self.dirty || self.next().is_some_and(|at| at <= self.now) {
            self.dirty = false;
            self.painted = self.now;
            let frame = self.paint(&geometry);
            if *self.frame != frame {
                self.frame = Rc::new(frame);
            }
        }
        self.frame.clone()
    }

    fn paint(&mut self, geometry: &Geometry<A>) -> Frame {
        self.flashing = false;
        let mut ends = self.pick_ends();
        let Around {
            width,
            height,
            scale,
            dark,
            ..
        } = self.around;
        let whole = rect(0.0, 0.0, width as f32, height as f32);
        let mut brush = Brush::new(scale, dark, whole.into());
        // For each place: how faded it is and whether it breathes, and the
        // control and the hover group it belongs to.
        let mut lives: Vec<(Faded, Option<usize>, Option<usize>)> =
            Vec::with_capacity(geometry.places.len());
        // What has the keyboard, and all it is in.
        let focused = self.focus.and_then(|id| geometry.by_id.get(&id));
        let focused: Vec<usize> = focused.map_or(Vec::new(), |&at| geometry.within(at).collect());
        let border_of = |at: usize| {
            let style = &geometry.places[at].node.style;
            let focus = style.focus_border.filter(|_| focused.contains(&at));
            let (wide, usual) = style.border.or(focus.map(|shade| (1.0, shade)))?;
            Some((wide, focus.unwrap_or(usual)))
        };
        // What clips, whose border is drawn once everything in it is, since
        // that reaches to the very edge. So is the bar of what goes sideways.
        let mut borders: Vec<(usize, Round, Faded)> = Vec::new();
        let mut picks = self.pick_washes().into_iter().peekable();
        let edge = |(at, clip, faded): (usize, Round, Faded), brush: &mut Brush| {
            let place = &geometry.places[at];
            brush.clip = clip;
            (brush.fade, brush.breathes, brush.stretch) = faded;
            if let Is::Sideways(aside) = &place.node.is {
                let aside = aside.borrow();
                aside.paint(brush, place.at, self.theme.scroll_bar);
            }
            let style = &place.node.style;
            if let Some(border) = border_of(at) {
                brush.shape(place.at, style.radii, [Shade::CLEAR; 2], Some(border));
            }
        };
        // Over all else on its layer, once that is drawn.
        let mut ring = self.ring_of(geometry);
        let draw_ring = |ring: Ring, faded: Faded, brush: &mut Brush| {
            brush.clip = brush.box_at(ring.clip, [0.0; 4]);
            (brush.fade, brush.breathes, brush.stretch) = faded;
            let border = Some((RING, self.theme.ring));
            brush.shape(ring.at, ring.radii, [Shade::CLEAR; 2], border);
        };
        let wash = self.wash(true);
        let touched = self.lit_up.filter(|lit| lit.shows(self.now));
        let is_touched = |id: Id| touched.is_some_and(|lit| lit.what == id);
        let glanced = self.glance.open.filter(|id| geometry.find(*id).is_some());
        for (me, place) in geometry.places.iter().enumerate() {
            if let Some(ends) = ends.take_if(|ends| ends.before == me) {
                self.paint_handles(&ends, &mut brush);
            }
            let picked = picks.next_if(|(at, _)| *at == me).map(|(_, boxes)| boxes);
            while let Some(last) = borders.pop_if(|(at, ..)| place.parent.is_none_or(|it| it < *at))
            {
                edge(last, &mut brush);
            }
            if geometry.layers.iter().any(|it| it.from == me)
                && let Some(ring) = ring.take_if(|it| it.of < me)
            {
                let fade = lives[ring.of].0;
                draw_ring(ring, fade, &mut brush);
            }
            let node = &place.node;
            let style = &node.style;
            let life = place.parent.map(|at| lives[at]);
            let life = life.unwrap_or(((1.0, None, None), None, None));
            let ((fade, breathes, stretch), control, group) = life;
            let control = if node.is_control() { Some(me) } else { control };
            let group = if style.hover_group { Some(me) } else { group };
            let lit = |at: Option<usize>| {
                at.is_some_and(|at| {
                    is_touched(geometry.places[at].node.id)
                        || self.over.contains(&geometry.places[at].node.id)
                        || (self.ringed && focused.contains(&at))
                })
            };
            debug_assert!(
                group.is_some() || !(style.on_hover || style.off_hover),
                "nothing around it is a hover group: {}",
                node.says.from
            );
            let fade = fade * node.eased.get()[2].unwrap_or(style.fade) * node.here();
            let breathes = style.breathes.or(breathes);
            let pressed = |long: Time| {
                let (id, since) = self.pressed_at?;
                let within = geometry
                    .within(control?)
                    .any(|at| geometry.places[at].node.id == id);
                (within && self.now < since + long).then_some(())
            };
            let hidden = (style.on_hover && !lit(group))
                || (style.off_hover && lit(group))
                || style
                    .pressed
                    .is_some_and(|(long, after)| pressed(long).is_some() != after)
                || (style.on_drag && !self.would_drop_on(geometry, me));
            let fade = if hidden { 0.0 } else { fade };
            let fade = match glanced {
                Some(id) if id != node.id => fade * style.beside_glance,
                _ => fade,
            };
            let within = match &node.is {
                Is::List(roll) => {
                    let by = roll.borrow().stretched(self.now);
                    let of =
                        || Stretch::new(by, place.at * scale, place.clip.both(place.at.into()));
                    (by != 0.0).then(of).or(stretch)
                }
                _ => stretch,
            };
            lives.push(((fade, breathes, within), control, group));
            if geometry.layers.iter().any(|it| it.from == me && it.dims) {
                (brush.clip, brush.fade, brush.breathes) = (whole.into(), fade, breathes);
                brush.stretch = None;
                let window = Rect::of(Point::default(), size(width as f32, height as f32));
                brush.fill(window * (1.0 / scale), [0.0; 4], self.theme.dim);
            }
            brush.stretch = stretch;
            let clip = brush.clip_at(place.clip);
            let reach = style.shadow.map_or(0.0, |it| 3.0 * it.soft + it.down.abs());
            if fade <= 0.0 || place.at.inset(-reach).both(place.clip.rect).is_empty() {
                continue;
            }
            (brush.clip, brush.fade, brush.breathes) = (clip, fade, breathes);
            if let Some(shadow) = style.shadow {
                brush.shadow(place.at, style.radii, shadow);
            }
            let touched = is_touched(node.id);
            let hovered = touched || self.over.contains(&node.id);
            let held = touched || self.held == Some(node.id);
            let ready = node.is_ready() || !node.is_control();
            let over = match (hovered && ready, held && ready) {
                (true, true) => style.held.or(style.hover),
                (true, false) => style.hover,
                _ => None,
            };
            let fill = over.map(|shade| [shade; 2]).or(style.fill);
            let border = border_of(me).filter(|_| !style.clips);
            if fill.is_some() || border.is_some() {
                brush.shape(place.at, style.radii, fill.unwrap_or_default(), border);
            }
            if style.clips && (style.border.is_some() || matches!(node.is, Is::Sideways(_))) {
                borders.push((me, clip, (fade, breathes, stretch)));
            }
            if let Some((shade, cause)) = style.flashes
                && let Some(since) = self.lit.get(&cause)
            {
                let left = flash_left(self.now.saturating_sub(*since));
                if left > 0.0 {
                    self.flashing = true;
                    brush.fill(place.at, style.radii, shade.faded(left));
                }
            }
            let ink = style.hover_ink.filter(|_| lit(control));
            for it in picked.into_iter().flatten() {
                let it = if self.is_slot(node.id) {
                    it.both(place.at)
                } else {
                    it
                };
                brush.fill(it, [0.0; 4], wash);
            }
            match &node.is {
                Is::Words(said) => {
                    let [top, right, _, left] = style.pad;
                    let width = place.at.width - left - right;
                    let lines = said.borrow_mut().lines(&mut self.shop.fonts, width);
                    let at = place.at.at() + point(left, top);
                    brush.words(at, &lines, ink);
                }
                Is::Mark(drawing, shade) => {
                    brush.mark(
                        &mut self.shop.marks,
                        place.at,
                        *drawing,
                        ink.unwrap_or(*shade),
                    );
                }
                Is::Picture(pixels) => brush.picture(place.at, style.radii, pixels, None),
                Is::Page(page) => brush.page(*page, place.at),
                Is::Slot(kept) => {
                    kept.borrow_mut()
                        .paint(&mut self.shop, place.inside(), &mut brush)
                }
                Is::Bar(roll) => {
                    let always = self.around.scroll_bars == ScrollBars::Always;
                    let over = hovered || held;
                    let bar = roll.borrow().bar(self.now, always, over);
                    if let Some(([y, long], strong)) = bar {
                        let bar = match roll.borrow().finger_bar(y, long) {
                            Some([y, long]) => {
                                let wide = 3.0;
                                rect(place.at.right() - 6.0, place.at.y + y, wide, long)
                            }
                            None => {
                                let wide = if over { 8.0 } else { 6.0 };
                                let x = place.at.right() - wide - 3.0;
                                rect(x, place.at.y + y + 2.0, wide, long - 4.0)
                            }
                        };
                        brush.fade *= strong;
                        brush.fill(bar, [bar.width / 2.0; 4], self.theme.scroll_bar);
                    }
                }
                Is::Row
                | Is::Column
                | Is::Layers
                | Is::Hand(_)
                | Is::List(_)
                | Is::Sideways(_)
                | Is::Swiped(_) => {}
            }
        }
        while let Some(last) = borders.pop() {
            edge(last, &mut brush);
        }
        if let Some(ends) = ends {
            self.paint_handles(&ends, &mut brush);
        }
        if let Some(ring) = ring {
            let fade = lives[ring.of].0;
            draw_ring(ring, fade, &mut brush);
        }
        let (layers, breaths) = brush.done();
        Frame {
            width,
            height,
            ground: self.theme.ground.now(dark),
            layers,
            breaths,
        }
    }

    fn paint_handles(&self, ends: &Ends, brush: &mut Brush) {
        brush.stretch = None;
        brush.clip = brush.box_at(ends.shows, [0.0; 4]);
        (brush.fade, brush.breathes) = (1.0, None);
        for (last, caret) in [false, true].into_iter().zip(ends.carets) {
            for (at, radii) in self.around.phone.fingers.handle(caret, last) {
                brush.fill(at, radii, self.theme.ring);
            }
        }
    }

    /// The ring around what Tab went to. A field in a frame that shows who
    /// has the keyboard has it around that frame, and one without a frame has
    /// its caret and no ring.
    fn ring_of(&self, geometry: &Geometry<A>) -> Option<Ring> {
        let focus = self.focus.filter(|_| self.ringed)?;
        let &on = geometry.by_id.get(&focus)?;
        let writes = match &geometry.places[on].node.is {
            Is::Slot(kept) => kept.borrow().typing().is_some(),
            _ => false,
        };
        let framed = |at: &usize| geometry.places[*at].node.style.focus_border.is_some();
        let at = match writes {
            true => geometry.within(on).find(framed)?,
            false => on,
        };
        let place = &geometry.places[at];
        // What is all in sight has its ring whole, though the ring reaches
        // over the edge of what clips it, where a border of a point may hide
        // its own edge. Where part is scrolled out of sight so is that part
        // of the ring.
        let (it, clip) = (place.at, place.clip.rect);
        let past = |inside: f32| match inside > -1.5 {
            true => RING - inside.min(0.0),
            false => 0.0,
        };
        let (left, top) = (past(it.x - clip.x), past(it.y - clip.y));
        let right = past(clip.right() - it.right());
        let bottom = past(clip.bottom() - it.bottom());
        let clip = rect(
            clip.x - left,
            clip.y - top,
            clip.width + left + right,
            clip.height + top + bottom,
        );
        // At the window's own edge there is no room outside it.
        let window = size(self.around.width as f32, self.around.height as f32);
        let window = Rect::of(Point::default(), window) * (1.0 / self.around.scale);
        Some(Ring {
            of: at,
            at: it.inset(-RING).both(window),
            radii: place.node.style.radii.map(|radius| radius + RING),
            clip,
        })
    }

    /// Files held over the window would come to the nearest thing around this
    /// that takes them.
    fn would_drop_on(&self, geometry: &Geometry<A>, at: usize) -> bool {
        let mut around = geometry.within(at).map(|at| &geometry.places[at].node);
        let takes = around.find(|node| node.says.drops.is_some());
        takes.is_some_and(|node| Some(node.id) == self.drops_on)
    }

    pub(crate) fn state_of(&self, id: Id) -> (bool, bool) {
        (self.over.contains(&id), self.focus == Some(id))
    }

    pub(crate) fn focused(&self) -> Option<Id> {
        self.focus
    }
}

/// How much of a flash is left this long after it began: all of it for a
/// quarter of the time, and then less and less.
fn flash_left(gone: Time) -> f32 {
    let gone = gone.as_secs_f32() / FLASH.as_secs_f32();
    let left = 1.0 - ((gone - 0.27) / 0.73).clamp(0.0, 1.0);
    left * left
}

/// It is still to be shown for a while when it is not described any more.
fn leaves<A>(node: &Node<A>) -> bool {
    let stays = node.style.comes.is_some() && !node.is_gone();
    if stays {
        node.leaving.set(true);
    }
    stays
}

/// Puts those of the kids there were that are on their way out where they
/// stood among those there are.
fn keep_leaving<A>(were: &[Rc<Node<A>>], kids: &mut Vec<Rc<Node<A>>>) {
    let mut after = 0;
    for was in were {
        match kids.iter().position(|kid| kid.id == was.id) {
            Some(at) => after = at + 1,
            None if leaves(was) => {
                kids.insert(after, was.clone());
                after += 1;
            }
            None => {}
        }
    }
}

/// A place or something it is in is on its way out.
fn leaving_within<A>(places: &[Place<A>], at: usize) -> bool {
    let mut around = std::iter::successors(Some(at), |&at| places[at].parent);
    around.any(|at| places[at].node.leaving.get())
}

/// Two of one key would be one: a second field takes up the words, the caret
/// and the undo of the first.
fn two_slots<A>(places: &[Place<A>]) {
    let mut seen = FxHashMap::default();
    for (at, place) in places.iter().enumerate() {
        let from = place.node.says.from;
        if matches!(place.node.is, Is::Slot(_))
            && !leaving_within(places, at)
            && let Some(other) = seen.insert(place.node.id, from)
        {
            panic!("two fields have one key, and would share what is kept: {other} and {from}");
        }
    }
}

/// A menu as the window is told of it, and what each of its numbers does.
fn numbered<A: Clone>(items: &[Item<A>], from: u32, does: &mut Vec<ItemDoes<A>>) -> Vec<MenuItem> {
    let items = items.iter().filter_map(|item| {
        Some(match item {
            Item::Line => MenuItem::Line,
            Item::Title(said) => MenuItem::Title(said.clone()),
            Item::Do(it) => {
                let offer = &it.offer;
                let off = match offer {
                    Offer::Hidden => return None,
                    Offer::Off(why) => Some(why.clone()),
                    Offer::Ready(_) => None,
                };
                does.push(
                    offer
                        .ready()
                        .cloned()
                        .map_or(ItemDoes::Nothing, ItemDoes::Act),
                );
                MenuItem::Item {
                    number: from + does.len() as u32 - 1,
                    name: it.name.clone(),
                    off,
                    ticked: it.ticked,
                    shortcut: it.shortcut,
                    more: it.more.clone(),
                    warns: it.warns,
                    edit: None,
                }
            }
            Item::Edit {
                name,
                edit,
                on,
                shortcut,
            } => {
                does.push(if *on {
                    ItemDoes::Edit(*edit)
                } else {
                    ItemDoes::Nothing
                });
                MenuItem::Item {
                    number: from + does.len() as u32 - 1,
                    name: name.clone(),
                    off: (!on).then(String::new),
                    ticked: false,
                    shortcut: *shortcut,
                    more: None,
                    warns: false,
                    edit: Some(*edit),
                }
            }
            Item::Words {
                name,
                offer,
                shortcut,
            } => {
                let off = match offer {
                    Offer::Hidden => return None,
                    Offer::Off(why) => Some(why.clone()),
                    Offer::Ready(_) => None,
                };
                let of_words = offer.ready().cloned();
                does.push(of_words.map_or(ItemDoes::Nothing, ItemDoes::Words));
                MenuItem::Item {
                    number: from + does.len() as u32 - 1,
                    name: name.clone(),
                    off,
                    ticked: false,
                    shortcut: *shortcut,
                    more: None,
                    warns: false,
                    edit: None,
                }
            }
            Item::Under(name, items) => MenuItem::Under {
                name: name.clone(),
                items: numbered(items, from, does),
            },
        })
    });
    items.collect()
}

impl<A> Place<A> {
    fn shows(&self) -> bool {
        !self.clip.rect.both(self.at).is_empty()
    }

    /// Without the room inside its edges.
    pub(crate) fn inside(&self) -> Rect {
        let [top, right, bottom, left] = self.node.style.pad;
        rect(
            self.at.x + left,
            self.at.y + top,
            (self.at.width - left - right).max(0.0),
            (self.at.height - top - bottom).max(0.0),
        )
    }
}

impl<A> Node<A> {
    pub fn takes_keys(&self) -> bool {
        match &self.is {
            Is::Slot(kept) => kept.borrow().takes_keys(),
            Is::Page(_) => true,
            Is::List(roll) => {
                let roll = roll.borrow();
                roll.takes_keys() || (self.says.read_by_key && roll.has_more())
            }
            _ if self.says.passed_by => false,
            _ => (self.is_ready() && !self.says.for_pointer) || self.says.keys.is_some(),
        }
    }
}

impl<A> Geometry<A> {
    fn new(places: Vec<Place<A>>, layers: Vec<Layer<A>>) -> Self {
        let open = layers.iter().rev();
        let mut open = open.filter(|layer| !places[layer.from].node.leaving.get());
        let from = open.next().map_or(0, |layer| layer.from);
        let mut live: Vec<bool> = Vec::with_capacity(places.len());
        let mut by_id = FxHashMap::with_capacity_and_hasher(places.len(), FxBuildHasher);
        for (at, place) in places.iter().enumerate() {
            let node = &place.node;
            let own = at >= from && !node.leaving.get() && !node.style.on_drag;
            live.push(own && place.parent.is_none_or(|up| live[up]));
            // A field can be in what comes and in what goes.
            if live[at] || !by_id.contains_key(&node.id) {
                by_id.insert(node.id, at);
            }
        }
        Self {
            places,
            by_id,
            layers,
            live,
        }
    }

    pub(crate) fn live_places(&self) -> impl DoubleEndedIterator<Item = &Place<A>> {
        let places = self.places.iter().zip(&self.live);
        places.filter(|(_, live)| **live).map(|(place, _)| place)
    }

    pub(crate) fn is_live(&self, id: Id) -> bool {
        self.by_id.get(&id).is_some_and(|&at| self.live[at])
    }

    pub(crate) fn lives(&self, at: usize) -> bool {
        self.live[at]
    }

    /// What is open over everything else.
    fn top(&self) -> Option<&Layer<A>> {
        let mut layers = self.layers.iter().rev();
        layers.find(|layer| self.live[layer.from])
    }

    pub(crate) fn at(&self, id: Id) -> Option<usize> {
        self.by_id.get(&id).copied()
    }

    pub(crate) fn find(&self, id: Id) -> Option<&Place<A>> {
        self.at(id).map(|at| &self.places[at])
    }

    fn shows(&self, id: Id) -> bool {
        let place = self.find(id);
        place.is_some_and(Place::shows)
    }

    /// What Tab goes to, in order.
    fn stops(&self) -> Vec<Id> {
        let stops = self.live_places();
        let stops = stops.filter(|place| !place.clip.rect.is_empty() && place.node.takes_keys());
        stops.map(|place| place.node.id).collect()
    }

    /// A place and all it is in, from the innermost out.
    pub(crate) fn within(&self, at: usize) -> impl Iterator<Item = usize> {
        std::iter::successors(Some(at), |&at| self.places[at].parent)
    }

    /// The topmost thing here that is not empty room, and all it is in.
    pub(crate) fn over(&self, at: Point) -> Vec<usize> {
        let solid = |place: &Place<A>| {
            let node = &place.node;
            node.is_control()
                || (node.style.fill.is_some() && !node.style.unfelt)
                || node.style.moves_window
                || node.style.hover_group
                || !node.says.second.is_empty()
                || node.says.selects.is_some()
                || node.says.aside
                || node.says.pointed.is_some()
                || node.card().is_some()
                || node.style.leads_to_field
                || node.says.drops.is_some()
                || node.says.drags.is_some()
                || node.says.keys.is_some()
                || !matches!(
                    node.is,
                    Is::Row | Is::Column | Is::Layers | Is::Hand(_) | Is::Swiped(_)
                )
        };
        let mut top = (0..self.places.len()).rev().find(|&at_place| {
            let place = &self.places[at_place];
            let layer = || self.layers.iter().any(|layer| layer.from == at_place);
            let here = place.at.holds(at) && place.clip.holds(at);
            here && self.live[at_place] && (solid(place) || layer())
        });
        let mut over = Vec::new();
        while let Some(place) = top {
            over.push(place);
            top = self.places[place].parent;
        }
        over
    }

    pub(crate) fn under(&self, at: Point) -> Under {
        for place in self.over(at) {
            let node = &self.places[place].node;
            match node.is {
                Is::Page(page) => return Under::Page(page),
                _ if node.is_control()
                    || node.says.drags.is_some()
                    || matches!(node.is, Is::Slot(_)) =>
                {
                    return Under::Content;
                }
                _ if node.style.moves_window => return Under::Title,
                _ => {}
            }
        }
        Under::Content
    }
}

impl<A: 'static> Geometry<A> {
    /// What the wheel scrolls here. A list that all shows leaves it to what
    /// it lies over, as far as nothing filled is between them.
    pub(crate) fn scrolled(&self, at: Point, by: Point) -> Option<&Place<A>> {
        let mut covers = Vec::new();
        let mut still = None;
        for (index, place) in self.places.iter().enumerate().rev() {
            if !self.live[index] || !place.at.holds(at) || !place.clip.holds(at) {
                continue;
            }
            let takes = match &place.node.is {
                Is::Slot(kept) => kept.borrow().takes_scroll(by),
                Is::Sideways(aside) => aside.borrow().takes(by),
                Is::Swiped(swipe) => swipe.borrow().takes(by),
                Is::List(_) => true,
                _ => false,
            };
            let covered = || {
                let mut covers = covers.iter();
                covers.any(|&cover| !self.within(cover).any(|up| up == index))
            };
            let what = match takes {
                true => Some(index),
                false => self.slides_in(index, by),
            };
            if let Some(what) = what
                && !covered()
            {
                match &self.places[what].node.is {
                    Is::List(roll) if !roll.borrow().moves() => {
                        still.get_or_insert(what);
                    }
                    _ => return Some(&self.places[what]),
                }
            }
            if place.node.style.fill.is_some() && !place.node.style.unfelt {
                covers.push(index);
            }
        }
        still.map(|index| &self.places[index])
    }

    /// What in a card that slides whole goes sideways by this.
    fn slides_in(&self, card: usize, by: Point) -> Option<usize> {
        if !self.places[card].node.style.slides_whole || by.x.abs() <= by.y.abs() {
            return None;
        }
        (card + 1..self.places.len()).find(|&it| {
            let goes = || aside_of(&self.places[it].node).is_some_and(|it| it.borrow().takes(by));
            self.live[it] && self.within(it).any(|up| up == card) && goes()
        })
    }
}

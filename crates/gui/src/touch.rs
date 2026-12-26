//! What a finger means.
//!
//! A pointer says what it is over and what it holds down. A finger says
//! neither: as it comes down it may be about to press, to scroll, to pull
//! something along or to hold on for a menu, and which of these it is shows
//! only as it moves or stays. So nothing is done as it comes down, and what is
//! under it lights up only once it has stayed a moment.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use accesskit::Role;

use crate::coast::{Coast, Track, carries};
use crate::el::{Came, Id, Is, Link, Node, Offer};
use crate::geom::{Point, Rect, Round, point, rect};
use crate::list::Dragged;
use crate::pick::follow;
use crate::sideways::Sideways;
use crate::swipe::Swipe;
use crate::ui::{Geometry, Ui};
use crate::window::{
    Button, Fingers, Input, MenuOf, Modifiers, Press, Scroll, Scrolling, Time, Touch, Touching,
};

/// How a system takes fingers, in points and in time.
pub(crate) struct Ways {
    /// How far one strays before it scrolls or pulls.
    strays: f32,
    /// How long what is in something that scrolls waits to light up.
    lights: Duration,
    /// How far beside a control a finger that went off it still counts.
    leaves: f32,
    /// The least side of what a finger is to hit.
    pub(crate) least: f32,
    /// How long one rests on words to select one.
    rests: Duration,
    /// How long one rests on a row that can be picked to pick it.
    takes: Duration,
    /// How soon after a tap the next in the same place is its second.
    twice: Duration,
    /// Whether an end taken by its handle has a whole word at once as it goes
    /// outward, and letters as it comes back.
    pub(crate) by_words: bool,
}

impl Fingers {
    pub(crate) fn ways(self) -> Ways {
        match self {
            // UIKit names no numbers. These are UIScrollView's as measured by
            // those who rebuilt it: its pan begins after 10 points and
            // `delaysContentTouches` holds a touch back for 150 ms. A
            // UIControl lets a finger go 70 points off it. 44 points is from
            // the Human Interface Guidelines.
            Self::Apple => Ways {
                strays: 10.0,
                lights: Duration::from_millis(150),
                leaves: 70.0,
                least: 44.0,
                // UILongPressGestureRecognizer.minimumPressDuration.
                rests: Duration::from_millis(500),
                // Sooner than for words: there is nothing else to wait for.
                takes: Duration::from_millis(300),
                // What a double tap was measured to allow; UIKit does not say.
                twice: Duration::from_millis(350),
                by_words: false,
            },
            // ViewConfiguration's TOUCH_SLOP and TAP_TIMEOUT; a view keeps a
            // press within the slop of its edge. 48 dp is from the
            // accessibility guidelines.
            Self::Android => Ways {
                strays: 8.0,
                lights: Duration::from_millis(100),
                leaves: 8.0,
                least: 48.0,
                // DEFAULT_LONG_PRESS_TIMEOUT.
                rests: Duration::from_millis(400),
                takes: Duration::from_millis(400),
                // DEFAULT_DOUBLE_TAP_TIMEOUT.
                twice: Duration::from_millis(300),
                by_words: true,
            },
        }
    }

    /// What is drawn at an end of selected words for a finger to take, as
    /// boxes with their corners: a pin with its head away from the words, or a
    /// drop that hangs from its tip.
    pub(crate) fn handle(self, caret: Rect, last: bool) -> Vec<(Rect, [f32; 4])> {
        let x = caret.x;
        match self {
            Self::Apple => {
                const HEAD: f32 = 11.0;
                let y = match last {
                    true => caret.bottom() - 1.0,
                    false => caret.y - HEAD + 1.0,
                };
                let head = rect(x - HEAD / 2.0, y, HEAD, HEAD);
                let pin = rect(x - 1.0, caret.y, 2.0, caret.height);
                vec![(pin, [0.0; 4]), (head, [HEAD / 2.0; 4])]
            }
            Self::Android => {
                const ROUND: f32 = 10.5;
                let left = if last { x } else { x - 2.0 * ROUND };
                let drop = rect(left, caret.bottom(), 2.0 * ROUND, 2.0 * ROUND);
                let tip = usize::from(!last);
                let mut radii = [ROUND; 4];
                radii[tip] = 0.0;
                vec![(drop, radii)]
            }
        }
    }
}

/// How near an end of a list a finger that selects makes it run: a finger
/// cannot go past the edge of a screen, as a pointer goes past a window's.
pub(crate) const EDGE: f32 = 40.0;

/// How much of each side of a screen is the system's to swipe from, whatever is
/// there. UIKit does not say how much of it that is; it is about this.
const SIDE: f32 = 20.0;

/// After resting on words this long a finger that goes sideways selects them.
/// Whoever starts to drag a moment before the word is taken means the words: a
/// swipe goes at once.
const HESITATES: Duration = Duration::from_millis(250);

/// How long something a quick tap pressed is lit: it would otherwise never
/// have been. Android's PRESSED_STATE_DURATION is 64 ms, which is no more
/// than a flicker where the screen is drawn 60 times a second.
const BLINKS: Duration = Duration::from_millis(100);

pub(crate) struct Finger<A> {
    from: Point,
    at: Point,
    track: Track,
    /// How long after the finger was there the last frame showed it there: a
    /// frame is for when it will be seen, and a touch is told late. What it
    /// lets go goes on as much behind, or the first frame of a coast would
    /// make up for all of that at once.
    trails: Duration,
    /// A frame has shown it where it last was.
    shown: bool,
    /// How fast what it caught went as it came down, along the way that goes.
    caught: f32,
    /// When it has rested long enough to take what is there.
    rests: Option<Time>,
    does: Does<A>,
}

impl<A> Finger<A> {
    pub fn picks_at(&self) -> Option<Point> {
        match self.does {
            Does::Picks(grip) => Some(self.at - grip),
            _ => None,
        }
    }

    pub fn is_shown(&mut self, now: Time) {
        if !std::mem::replace(&mut self.shown, true) {
            self.trails = self.track.still(now);
        }
    }

    pub fn rests(&self) -> Option<Time> {
        let waits = matches!(self.does, Does::Waits(_) | Does::Repeats(_));
        self.rests.filter(|_| waits)
    }
}

/// Something kept that goes on scrolling after a finger let it go. What it is
/// told is what the system would tell of a coast after a pad.
pub(crate) struct SlotCoast {
    what: Id,
    at: Point,
    down: bool,
    coast: Coast,
}

/// Between one time something held down is done and the next, once it goes on:
/// about as a keyboard's keys repeat.
const AGAIN: Duration = Duration::from_millis(80);

/// How long a finger stays on something before that goes on.
const GOES_ON: Duration = Duration::from_millis(400);

/// A finger that rests so long on what it caught has stopped it for good.
/// Flutter gives it 20 ms without a move; a finger tells nothing while it
/// rests, so what is seen here is the time to its next move.
const FORGETS: Duration = Duration::from_millis(50);

enum Does<A> {
    /// It may yet be anything.
    Waits(On<A>),
    /// It moves this along one way.
    Scrolls { what: Id, down: bool },
    /// It pulls a row aside.
    Swipes(Id),
    /// It pulls along something that [`drags`](crate::el::El::drags).
    Pulls(Rc<Node<A>>, Point),
    /// It selects words, up to where it is but for this.
    Picks(Point),
    /// It has an end of what is selected in something kept, and is this far
    /// from it.
    HasEnd(Rc<Node<A>>, Point),
    /// It goes on as a pointer does that is held down: over the rows of a
    /// list, or in something kept.
    Holds(Rc<Node<A>>),
    /// It draws on something kept, as a pointer held down does.
    Draws(Rc<Node<A>>),
    /// It does what it pressed again and again.
    Repeats(Rc<Node<A>>),
}

/// What a finger came down on.
enum On<A> {
    Link(Rc<Link<A>>),
    /// As it was then: letting go does what the person saw.
    This(Rc<Node<A>>),
    Nothing,
}

/// What a finger lights up.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lit {
    pub what: Id,
    from: Time,
    until: Option<Time>,
}

impl Lit {
    pub fn shows(&self, now: Time) -> bool {
        now >= self.from && self.until.is_none_or(|until| now < until)
    }

    /// When it next changes.
    pub fn wakes(&self, now: Time) -> Option<Time> {
        [Some(self.from), self.until]
            .into_iter()
            .flatten()
            .find(|at| *at > now)
    }
}

impl<A: 'static> Geometry<A> {
    fn takes_finger(&self, at: usize) -> bool {
        let node = &self.places[at].node;
        node.is_control()
            || node.says.drags.is_some()
            || match &node.is {
                Is::Slot(kept) => kept.borrow().takes_presses(),
                Is::List(roll) => roll.borrow().takes_presses(),
                _ => false,
            }
    }

    /// What a finger here is for. A control smaller than a fingertip is hit
    /// from beside it too, before what it lies in but not before another it
    /// is beside.
    fn hit(&self, at: Point, least: f32) -> Option<usize> {
        let over = self.over(at);
        let on = over.into_iter().find(|it| self.takes_finger(*it));
        let near = (0..self.places.len()).filter(|&it| {
            let place = &self.places[it];
            place.node.is_control()
                && self.lives(it)
                && place.clip.holds(at)
                && !place.at.both(place.clip.rect).is_empty()
                && grown(place.at, least).holds(at)
                && on.is_none_or(|on| on != it && self.within(it).any(|up| up == on))
                && !self.covered(it, at)
        });
        let near = near.min_by(|a, b| {
            let far = |it: &usize| self.places[*it].at.distance(at);
            // Of two that lie in one another, the inner.
            far(a).total_cmp(&far(b)).then(b.cmp(a))
        });
        near.or(on)
    }

    /// Whether something filled lies over a place here.
    fn covered(&self, it: usize, at: Point) -> bool {
        (it + 1..self.places.len()).any(|over| {
            let place = &self.places[over];
            place.node.style.fill.is_some()
                && !place.node.style.unfelt
                && place.at.holds(at)
                && place.clip.holds(at)
                && !self.within(over).any(|up| up == it)
        })
    }
}

fn takes_drags<A: 'static>(node: &Node<A>) -> bool {
    matches!(&node.is, Is::Slot(kept) if kept.borrow().takes_drags())
}

/// Whether a finger that rests on this takes something there.
fn takes_holds<A: 'static>(node: &Node<A>) -> bool {
    match &node.is {
        Is::Slot(kept) => kept.borrow().takes_holds(),
        Is::List(roll) => roll.borrow().picks(),
        _ => false,
    }
}

/// What of an element goes sideways.
pub(crate) fn aside_of<A>(node: &Node<A>) -> Option<Rc<RefCell<Sideways>>> {
    match &node.is {
        Is::Sideways(aside) => Some(aside.clone()),
        Is::Slot(kept) => kept.borrow().goes_aside().map(|aside| aside.0),
        _ => None,
    }
}

impl<A: Clone + 'static> Ui<A> {
    /// What a finger does not have as much room for as the system asks,
    /// because a control beside it takes some of it: one message for each. A
    /// link among words is as large as the words, and what floats over a list
    /// takes from it only where the list happens to be.
    pub fn crowded(&mut self) -> Vec<String> {
        let least = self.ways().least;
        let geometry = self.level(Duration::ZERO);
        let list_of = |at: usize| {
            geometry
                .within(at)
                .find(|&up| matches!(geometry.places[up].node.is, Is::List(_)))
        };
        let around = |it: usize, up: usize| geometry.within(it).any(|one| one == up);
        // Short of it by a point either way.
        let far = least / 2.0 - 1.0;
        let ways = [(far, 0.0), (-far, 0.0), (0.0, far), (0.0, -far)];
        let mut crowded = Vec::new();
        for (at, place) in geometry.places.iter().enumerate() {
            let node = &place.node;
            let whole = place.at.both(place.clip.rect) == place.at;
            if !node.is_ready() || node.says.role == Some(Role::Link) || !whole {
                continue;
            }
            if !geometry.lives(at) {
                continue;
            }
            let taken = ways.iter().find_map(|&(x, y)| {
                let hit = geometry.hit(place.at.centre() + point(x, y), least)?;
                let other = &geometry.places[hit].node;
                let beside = hit != at
                    && other.is_control()
                    && other.says.role != Some(Role::Link)
                    && list_of(hit) == list_of(at)
                    && !around(at, hit)
                    && !around(hit, at);
                beside.then(|| other.name())
            });
            if let Some(other) = taken {
                crowded.push(format!(
                    "no room for a finger: {:?} of {:.0}x{:.0} loses some to {other:?}: {}",
                    node.name(),
                    place.at.width,
                    place.at.height,
                    node.says.from
                ));
            }
        }
        crowded
    }
}

/// At least so large, about the same middle.
fn grown(at: Rect, least: f32) -> Rect {
    let (width, height) = (at.width.max(least), at.height.max(least));
    let middle = at.centre();
    rect(
        middle.x - width / 2.0,
        middle.y - height / 2.0,
        width,
        height,
    )
}

/// What of a move goes this way.
fn along(by: Point, down: bool) -> Point {
    match down {
        true => point(0.0, by.y),
        false => point(by.x, 0.0),
    }
}

impl<A: Clone + 'static> Ui<A> {
    pub(crate) fn ways(&self) -> Ways {
        self.around.phone.fingers.ways()
    }

    /// There is a finger, about where it came down.
    pub(crate) fn finger_rests(&self) -> bool {
        self.finger.as_ref().is_some_and(|finger| {
            let gone = finger.at - finger.from;
            gone.x.hypot(gone.y) < self.ways().strays
        })
    }

    pub(crate) fn touch(&mut self, touch: Touch, came: &mut Came<A>) {
        let at = self.in_points(touch.at);
        match touch.how {
            Touching::Down => self.finger_down(at, touch.when),
            Touching::Moved => self.finger_moved(at, touch.when, came),
            Touching::Up => {
                self.finger_moved(at, touch.when, came);
                self.finger_up(touch.when, came);
            }
            Touching::Taken => self.finger_gone(came),
        }
        self.dirty = true;
    }

    fn finger_down(&mut self, at: Point, when: Time) {
        self.no_pointer();
        let tapped = self.tapped.take();
        let mut track = Track::default();
        track.push(when, at);
        if let Some((what, down, caught)) = self.catch(at) {
            let does = Does::Scrolls { what, down };
            self.finger = Some(Finger {
                from: at,
                at,
                track,
                trails: Duration::ZERO,
                shown: false,
                caught,
                rests: None,
                does,
            });
            return;
        }
        if let Some(does) = self.take_handle(at) {
            self.finger = Some(Finger {
                from: at,
                at,
                track,
                trails: Duration::ZERO,
                shown: false,
                caught: 0.0,
                rests: None,
                does,
            });
            return;
        }
        let ways = self.ways();
        let geometry = self.geometry.clone();
        self.puts_back = self.touches_beside(at);
        let hit = geometry.hit(at, ways.least);
        let on = match (hit, self.link_near(at, ways.least)) {
            _ if self.puts_back => On::Nothing,
            (Some(hit), None) => On::This(geometry.places[hit].node.clone()),
            (_, Some(link)) => On::Link(link),
            (None, None) => On::Nothing,
        };
        // What the last tap lit has nothing to say of this one.
        self.lit_up = None;
        if let On::This(node) = &on {
            self.held = Some(node.id);
            let waits = geometry.scrolled(at, point(0.0, 1.0)).is_some();
            let waits = if waits { ways.lights } else { Duration::ZERO };
            self.lit_up = Some(Lit {
                what: node.id,
                from: self.now + waits,
                until: None,
            });
        }
        let pressed = match &on {
            On::Link(_) => true,
            On::This(node) => node.is_control(),
            On::Nothing => false,
        };
        let rests = match &on {
            On::This(node) if node.says.repeats => Some(GOES_ON),
            _ if pressed => None,
            _ if self.has_words(at) => Some(ways.rests),
            On::This(node) => takes_holds(node).then_some(ways.takes),
            _ => None,
        };
        let is_second = tapped.is_some_and(|(then, there)| {
            let far = at - there;
            when.saturating_sub(then) <= ways.twice && far.x.hypot(far.y) <= ways.least
        });
        let does = match is_second && !pressed && self.pick_word(at) {
            true => Does::Picks(Point::default()),
            false => Does::Waits(on),
        };
        self.finger = Some(Finger {
            from: at,
            at,
            track,
            trails: Duration::ZERO,
            shown: false,
            caught: 0.0,
            rests: rests.map(|rests| when + rests),
            does,
        });
    }

    /// A finger that has stayed takes the word under it, or the row.
    pub(crate) fn rest_finger(&mut self) {
        let Some(finger) = &self.finger else { return };
        let Some(due) = finger.rests().filter(|due| self.now >= *due) else {
            return;
        };
        if let Does::Waits(On::This(node)) | Does::Repeats(node) = &finger.does
            && node.says.repeats
        {
            return self.goes_on(node.clone(), due);
        }
        let at = finger.at;
        let on = match &finger.does {
            Does::Waits(On::This(node)) if takes_holds(node) => Some(node.clone()),
            _ => None,
        };
        let does = match on {
            _ if self.pick_word(at) => Some(Does::Picks(Point::default())),
            Some(node) => self.hold(&node, at).then_some(Does::Holds(node)),
            None => None,
        };
        let Some(finger) = &mut self.finger else {
            return;
        };
        finger.rests = None;
        if let Some(does) = does {
            finger.does = does;
            self.ticks += 1;
            self.let_be();
        }
    }

    /// A finger that stays on something does it once more, unless it is off it
    /// for now.
    fn goes_on(&mut self, node: Rc<Node<A>>, due: Time) {
        if self.lit_up.is_some_and(|lit| lit.until.is_none()) {
            let mut came = Came::default();
            self.act_as(&node, false, &mut came);
            self.parting.extend(came.actions);
        }
        if let Some(finger) = &mut self.finger {
            finger.does = Does::Repeats(node);
            finger.rests = Some((due + AGAIN).max(self.now));
        }
        self.dirty = true;
    }

    /// A finger takes what it rests on. Says whether there was anything.
    fn hold(&mut self, node: &Node<A>, at: Point) -> bool {
        if matches!(node.is, Is::List(_)) {
            return self.hold_row(node.id, at);
        }
        // As a pointer takes a word.
        let press = self.finger_press(at, Button::Main, 2);
        let mut came = Came::default();
        self.tell(node.id, Input::Down(press), &mut came);
        self.parting.extend(came.actions);
        true
    }

    fn finger_press(&self, at: Point, button: Button, clicks: u32) -> Press {
        Press {
            at: at * self.around.scale,
            button,
            clicks,
            modifiers: Modifiers::default(),
        }
    }

    /// The end of what is selected whose handle a finger here is on, and
    /// whether that is the last.
    fn handle_at(&mut self, at: Point) -> Option<(Rect, bool)> {
        let ends = self.pick_ends()?;
        let phone = self.around.phone.fingers;
        let least = self.ways().least;
        let far = |(which, caret): &(usize, Rect)| {
            let drawn = phone.handle(*caret, *which == 1).into_iter();
            let whole = drawn.map(|it| it.0).reduce(Rect::around)?;
            let shows = !caret.inset(-1.0).both(ends.shows).is_empty();
            let near = shows && grown(whole, least).holds(at);
            near.then(|| whole.distance(at))
        };
        let carets = ends.carets.into_iter().enumerate();
        let near = carets.filter_map(|it| Some((far(&it)?, it)));
        let (_, (which, caret)) = near.min_by(|a, b| a.0.total_cmp(&b.0))?;
        Some((caret, which == 1))
    }

    /// Takes an end of what is selected, where the finger is on its handle.
    fn take_handle(&mut self, at: Point) -> Option<Does<A>> {
        let (caret, last) = self.handle_at(at)?;
        let grip = at - caret.centre();
        if let Some((kept, _)) = self.kept_ends().filter(|_| self.picked.is_none()) {
            let node = self.geometry.places[kept].node.clone();
            if let Is::Slot(kept) = &node.is {
                kept.borrow_mut().take_end(last);
            }
            self.dirty = true;
            return Some(Does::HasEnd(node, grip));
        }
        self.pick_up(last);
        Some(Does::Picks(grip))
    }

    pub(crate) fn is_fingered(&self) -> bool {
        self.finger.is_some()
    }

    /// Whether something is under way that moves what is on screen.
    pub(crate) fn finger_moves(&self) -> bool {
        let scrolls = |it: &Finger<A>| matches!(it.does, Does::Scrolls { .. });
        self.finger.as_ref().is_some_and(scrolls) || self.is_scrolling()
    }

    /// Stops what goes by itself under a finger. It is the finger's from then
    /// on, with no way to stray first. Says how fast it went.
    fn catch(&mut self, at: Point) -> Option<(Id, bool, f32)> {
        let geometry = self.geometry.clone();
        let now = self.now;
        geometry.over(at).into_iter().find_map(|it| {
            let node = &geometry.places[it].node;
            let (goes, down) = match &node.is {
                Is::List(roll) => (roll.borrow().is_caught(now), true),
                _ if let Some(aside) = aside_of(node) => (aside.borrow().is_coasting(), false),
                Is::Slot(_) => {
                    let coast = self.coast.as_ref().filter(|it| it.what == node.id);
                    (coast.is_some(), coast.is_some_and(|it| it.down))
                }
                _ => (false, false),
            };
            goes.then(|| (node.id, down, self.take_hold(node.id)))
        })
    }

    /// A finger holds something that scrolls. Says how fast it went.
    fn take_hold(&mut self, id: Id) -> f32 {
        let fingers = self.around.phone.fingers;
        let coast = self.coast.take().filter(|it| it.what == id);
        let geometry = self.geometry.clone();
        (self.stale, self.dirty) = (true, true);
        let Some(node) = geometry.find(id).map(|place| &place.node) else {
            return 0.0;
        };
        if let Some(aside) = aside_of(node) {
            return aside.borrow_mut().take(fingers);
        }
        match &node.is {
            Is::List(roll) => roll.borrow_mut().take(fingers, self.now),
            _ => coast.map_or(0.0, |it| it.coast.speed(self.now)),
        }
    }

    /// A link a finger here is for, unless a control is nearer.
    fn link_near(&mut self, at: Point, least: f32) -> Option<Rc<Link<A>>> {
        let geometry = self.geometry.clone();
        let over = geometry.over(at);
        let words = over.first().map(|it| &geometry.places[*it])?;
        let boxes = words.links().into_iter().flat_map(|(link, boxes)| {
            let near = boxes.into_iter().filter(|it| grown(*it, least).holds(at));
            near.map(move |it| (link, it.distance(at)))
        });
        let (link, _) = boxes.min_by(|a, b| a.1.total_cmp(&b.1))?;
        words.node.says.links.get(link).cloned()
    }

    fn finger_moved(&mut self, at: Point, when: Time, came: &mut Came<A>) {
        let Some(mut finger) = self.finger.take() else {
            return;
        };
        let by = at - finger.at;
        if by == Point::default() {
            self.finger = Some(finger);
            return;
        }
        if finger.track.still(when) > FORGETS {
            finger.caught = 0.0;
        }
        finger.at = at;
        finger.track.push(when, at);
        finger.shown = false;
        if let Does::Waits(on) = &finger.does {
            let gone = at - finger.from;
            if gone.x.hypot(gone.y) >= self.ways().strays {
                let does = self.strays(on, finger.from, gone);
                let is_free = matches!(does, None | Some(Does::Scrolls { down: true, .. }));
                if is_free
                    && gone.x.abs() > gone.y.abs()
                    && self.hesitated(&finger, when)
                    && self.pick_word(finger.from)
                {
                    self.let_be();
                    self.put_back();
                    finger.does = Does::Picks(Point::default());
                    self.finger = Some(finger);
                    return self.pick_on();
                }
                match does {
                    Some(does) => {
                        self.let_be();
                        match &does {
                            Does::Swipes(row) => self.take_row(*row),
                            _ => self.put_back(),
                        }
                        match &does {
                            Does::Scrolls { what, .. } => {
                                self.take_hold(*what);
                            }
                            Does::Draws(node) => {
                                let press = self.finger_press(finger.from, Button::Main, 1);
                                self.tell(node.id, Input::Down(press), came);
                                self.tell(node.id, Input::Moved(at * self.around.scale), came);
                            }
                            _ => {}
                        }
                        finger.does = does;
                    }
                    None => self.stays_on(at),
                }
                // What it strayed to begin is not made up for: what it moves
                // would jump.
                self.finger = Some(finger);
                return;
            }
        }
        match &finger.does {
            Does::Scrolls { what, down } => {
                self.finger_scrolls(*what, at, along(by, *down), came);
            }
            Does::Swipes(row) => {
                if let Some(swipe) = self.swipes.get(row)
                    && swipe.borrow_mut().drag(by.x)
                {
                    self.ticks += 1;
                }
                self.stale = true;
            }
            Does::Pulls(node, grip) => {
                let does = node.says.drags.as_ref();
                came.actions.extend(does.map(|does| does(at - *grip)));
            }
            Does::Picks(_) => {
                // It is selected to where the finger is.
                self.finger = Some(finger);
                return self.pick_on();
            }
            Does::Holds(node) if matches!(node.is, Is::List(_)) => {
                if self.drag_list(node.id, at, Dragged::Moved) {
                    self.ticks += 1;
                }
            }
            Does::Holds(node) | Does::Draws(node) => {
                let to = at * self.around.scale;
                self.tell(node.id, Input::Moved(to), came);
            }
            Does::HasEnd(node, grip) => {
                let to = (at - *grip) * self.around.scale;
                self.tell(node.id, Input::Moved(to), came);
            }
            Does::Repeats(_) => self.stays_on(at),
            Does::Waits(_) => {}
        }
        self.finger = Some(finger);
    }

    /// Whether a finger was on words for so long that it is not swiping.
    fn hesitated(&self, finger: &Finger<A>, now: Time) -> bool {
        let rests = self.ways().rests;
        let landed = finger.rests.map(|due| due.saturating_sub(rests));
        landed.is_some_and(|landed| now.saturating_sub(landed) >= HESITATES)
            && self.has_words(finger.from)
    }

    /// What a finger that has gone so far from where it came down is for; none
    /// where nothing here moves with it.
    fn strays(&self, on: &On<A>, from: Point, gone: Point) -> Option<Does<A>> {
        if let On::This(node) = on
            && node.says.drags.is_some()
            && let Some(place) = self.geometry.find(node.id)
        {
            return Some(Does::Pulls(node.clone(), from - place.at.at()));
        }
        if let On::This(node) = on
            && takes_drags(node)
        {
            return Some(Does::Draws(node.clone()));
        }
        let place = self.geometry.scrolled(from, gone)?;
        if matches!(place.node.is, Is::Swiped(_)) {
            return Some(Does::Swipes(place.node.id));
        }
        Some(Does::Scrolls {
            what: place.node.id,
            down: match place.node.is {
                Is::List(_) => true,
                Is::Sideways(_) => false,
                _ => gone.y.abs() >= gone.x.abs(),
            },
        })
    }

    /// A finger that only presses may go a little way off what it is on, and
    /// come back.
    fn stays_on(&mut self, at: Point) {
        let leaves = self.ways().leaves;
        let now = self.now;
        let Some(lit) = &mut self.lit_up else { return };
        let place = self.geometry.find(lit.what);
        let on = place.is_some_and(|place| place.at.inset(-leaves).holds(at));
        lit.until = match (on, lit.until) {
            (true, _) => None,
            (false, was) => was.or(Some(now)),
        };
    }

    fn finger_up(&mut self, when: Time, came: &mut Came<A>) {
        let Some(finger) = self.finger.take() else {
            return;
        };
        let lit = self.lit_up.take();
        self.held = None;
        match finger.does {
            Does::Waits(_) if self.puts_back => self.put_back(),
            Does::Waits(on) => {
                let left = lit.is_some_and(|lit| lit.until.is_some());
                if !left {
                    self.lit_up = lit.map(|lit| Lit {
                        from: lit.from.min(self.now),
                        until: Some(self.now.max(lit.from.min(self.now) + BLINKS)),
                        ..lit
                    });
                    self.tap(&on, finger.at, came);
                    self.put_back();
                    self.tapped = Some((when, finger.at));
                }
            }
            Does::Scrolls { what, down } => {
                let ways = self.around.phone.fingers;
                let speed = finger.track.speed(when, ways);
                let speed = if down { speed.y } else { speed.x };
                let speed = speed + carries(ways, finger.caught, speed);
                // One that rested was caught up with.
                let trails = if speed == 0.0 {
                    Duration::ZERO
                } else {
                    finger.trails
                };
                self.lets_go(what, finger.at, down, speed, when + trails, came);
            }
            Does::Swipes(row) => {
                let speed = finger.track.speed(when, self.around.phone.fingers).x;
                let swipe = self.swipes.get(&row);
                let side = swipe.and_then(|swipe| swipe.borrow_mut().let_go(speed));
                came.actions.extend(self.first_beside(row, side));
                self.stale = true;
            }
            Does::Pulls(..) | Does::Repeats(_) => {}
            Does::Draws(node) | Does::HasEnd(node, _) => {
                let press = self.finger_press(finger.at, Button::Main, 1);
                self.tell(node.id, Input::Up(press), came);
            }
            Does::Picks(_) => self.pick_done(),
            Does::Holds(node) => {
                self.lets_be_held(&node, finger.at, came);
                let picked = match &node.is {
                    Is::List(_) => true,
                    Is::Slot(kept) => kept.borrow().ends().is_some(),
                    _ => false,
                };
                // What can be done with words it took shows beside them.
                if !picked {
                    let press = self.finger_press(finger.at, Button::Second, 1);
                    self.tell(node.id, Input::Down(press), came);
                }
            }
        }
    }

    fn lets_be_held(&mut self, node: &Node<A>, at: Point, came: &mut Came<A>) {
        if matches!(node.is, Is::List(_)) {
            self.drag_list(node.id, at, Dragged::Up);
        } else {
            let press = self.finger_press(at, Button::Main, 2);
            self.tell(node.id, Input::Up(press), came);
        }
    }

    fn finger_gone(&mut self, came: &mut Came<A>) {
        self.let_be();
        self.pick_done();
        let Some(finger) = self.finger.take() else {
            return;
        };
        match finger.does {
            Does::Scrolls { what, down } => {
                self.lets_go(what, finger.at, down, 0.0, self.now, came);
            }
            Does::Holds(node) | Does::HasEnd(node, _) => {
                self.lets_be_held(&node, finger.at, came);
            }
            // It ends where it began, which draws nothing.
            Does::Draws(node) => {
                let press = self.finger_press(finger.from, Button::Main, 1);
                self.tell(node.id, Input::Moved(press.at), came);
                self.tell(node.id, Input::Up(press), came);
            }
            Does::Swipes(_) => self.put_back(),
            _ => {}
        }
    }

    /// Whether a row stands aside and the finger is not on what shows beside
    /// it: then it is there to put that back.
    fn touches_beside(&self, at: Point) -> bool {
        let Some(row) = self.aside else { return false };
        let is_aside = |swipe: &Rc<RefCell<Swipe>>| swipe.borrow().is_aside();
        if !self.swipes.get(&row).is_some_and(is_aside) {
            return false;
        }
        let geometry = &self.geometry;
        let row = geometry.find(row).map(|place| &place.node);
        let beside = row.map_or(&[][..], |row| &row.kids[1..]);
        let over = geometry.over(at);
        let on = |kid: &Rc<Node<A>>| {
            let mut over = over.iter();
            over.any(|it| geometry.places[*it].node.id == kid.id)
        };
        !beside.iter().any(on)
    }

    fn take_row(&mut self, row: Id) {
        if self.aside != Some(row) {
            self.put_back();
        }
        self.aside = Some(row);
        if let Some(swipe) = self.swipes.get(&row) {
            swipe.borrow_mut().take();
        }
    }

    /// The row that stands aside goes back to its place.
    fn put_back(&mut self) {
        let row = self.aside.take();
        if let Some(swipe) = row.and_then(|row| self.swipes.get(&row)) {
            swipe.borrow_mut().puts_back();
            (self.stale, self.dirty) = (true, true);
        }
    }

    /// What the first beside a row on this side does.
    fn first_beside(&self, row: Id, side: Option<usize>) -> Option<A> {
        let row = &self.geometry.find(row)?.node;
        let Is::Swiped(swipe) = &row.is else {
            return None;
        };
        let first = 1 + side? * swipe.borrow().before;
        let press = row.kids.get(first)?.says.press.as_ref();
        press.and_then(Offer::ready).cloned()
    }

    /// Rows go on to where they stay. Says whether one does.
    pub(crate) fn swipes_run(&mut self) -> bool {
        let (now, still) = (self.now, self.still());
        let mut runs = false;
        // Every one of them goes on, not only up to the first that does.
        for swipe in self.swipes.values() {
            runs |= swipe.borrow_mut().runs(now, still);
        }
        runs
    }

    /// What a finger was on is not pressed after all.
    fn let_be(&mut self) {
        (self.held, self.lit_up) = (None, None);
    }

    /// Moves something with a finger.
    fn finger_scrolls(&mut self, id: Id, at: Point, by: Point, came: &mut Came<A>) {
        let geometry = self.geometry.clone();
        let place = geometry.find(id);
        if let Some(aside) = place.and_then(|place| aside_of(&place.node)) {
            aside.borrow_mut().drag(by.x);
            (self.stale, self.dirty) = (true, true);
        } else {
            // What it took may have given way to another in the same place, as
            // when a pull has a file read again.
            if let Some(Is::List(roll)) = place.map(|place| &place.node.is)
                && !roll.borrow().is_held()
            {
                self.take_hold(id);
            }
            self.tell_scroll(id, at, by, Scrolling::Fingers, came);
        }
    }

    fn tell_scroll(&mut self, id: Id, at: Point, by: Point, how: Scrolling, came: &mut Came<A>) {
        let (at, by) = (at * self.around.scale, by * self.around.scale);
        self.scroll_what(id, Scroll { at, by, how }, came);
    }

    /// The finger lets something go that scrolls, this fast.
    fn lets_go(
        &mut self,
        what: Id,
        at: Point,
        down: bool,
        speed: f32,
        when: Time,
        came: &mut Came<A>,
    ) {
        let geometry = self.geometry.clone();
        let node = geometry.find(what).map(|place| &place.node);
        if let Some(aside) = node.and_then(|node| aside_of(node)) {
            aside.borrow_mut().let_go(speed, when);
            (self.stale, self.dirty) = (true, true);
            return;
        }
        match node.map(|node| &node.is) {
            Some(Is::List(roll)) => roll.borrow_mut().let_go_at(speed, when, self.now),
            _ => {
                self.tell_scroll(what, at, Point::default(), Scrolling::Lifted, came);
                let coast = Coast::new(when, speed, self.around.phone.fingers, 1.0);
                self.coast = coast.map(|coast| SlotCoast {
                    what,
                    at,
                    down,
                    coast,
                });
            }
        }
        (self.stale, self.dirty) = (true, true);
    }

    pub(crate) fn run_coast(&mut self) {
        let Some(mut on) = self.coast.take() else {
            return;
        };
        let by = on.coast.goes_on(self.now);
        let by = along(point(by, by), on.down);
        let place = self.geometry.find(on.what);
        let goes = place.is_some_and(|place| match &place.node.is {
            Is::Slot(kept) => kept.borrow().takes_scroll(by),
            _ => false,
        });
        if goes {
            let mut came = Came::default();
            self.tell_scroll(on.what, on.at, by, Scrolling::Momentum, &mut came);
            self.parting.extend(came.actions);
            self.coast = Some(on).filter(|on| !on.coast.is_over(self.now));
        }
    }

    /// Does what a press there does with a pointer.
    fn tap(&mut self, on: &On<A>, at: Point, came: &mut Came<A>) {
        self.finish_composing();
        let geometry = self.geometry.clone();
        let over = geometry.over(at);
        if over.is_empty() && self.dismiss(came) {
            return;
        }
        self.unpick();
        let over: Vec<Id> = over.iter().map(|&at| geometry.places[at].node.id).collect();
        self.tap_glance(&over);
        let node = match on {
            On::Link(link) => {
                follow(link, came);
                return;
            }
            On::This(node) => Some(node),
            On::Nothing => None,
        };
        self.unpick_kept(node.map(|node| node.id));
        let keys = self.keys_go_to(node.map(|node| node.id), &over);
        self.give_keys(keys);
        let Some(node) = node else { return };
        let press = self.finger_press(at, Button::Main, 1);
        self.tell(node.id, Input::Down(press), came);
        self.tell(node.id, Input::Up(press), came);
        if matches!(node.is, Is::List(_)) {
            self.drag_list(node.id, at, Dragged::Down(press.modifiers));
            self.drag_list(node.id, at, Dragged::Up);
        }
        self.act_as(node, false, came);
    }

    /// A tap shows the card of what does nothing else, as no finger rests over
    /// it. A second puts it away, and so does one anywhere but in the card.
    fn tap_glance(&mut self, over: &[Id]) {
        let geometry = self.geometry.clone();
        let find = |id: Id| geometry.find(id).map(|place| &place.node);
        let was = self.glance.open;
        let card = was.and_then(find).and_then(|node| node.card());
        if card.is_some_and(|card| over.contains(&card.what.id)) {
            return;
        }
        let shows = |node: &&Rc<Node<A>>| node.card().is_some() && !node.is_control();
        let to = over.iter().copied().filter_map(find).find(shows);
        let open = to.map(|node| node.id).filter(|id| was != Some(*id));
        if open != was {
            self.glance.open = open;
            (self.stale, self.dirty) = (true, true);
        }
    }

    /// The menu of what is held here. Words to be selected are held for
    /// themselves, but for those of something among them that has a menu.
    pub(crate) fn menu_held(&mut self, at: Point) -> Option<MenuOf> {
        let geometry = self.geometry.clone();
        if let Some((pressed, of)) = self.link_at(at)
            && let Some(link) = self.link(pressed).filter(|link| !link.menu.is_empty())
        {
            return Some(self.menu_of(&link.menu, of.into()));
        }
        let over = geometry.over(at);
        let scope = over.first().and_then(|it| geometry.scope(*it));
        let over = over.into_iter().map(|it| &geometry.places[it]);
        let mut over = over.take_while(|place| Some(place.node.id) != scope);
        let place = over.find(|place| !place.node.says.second.is_empty())?;
        self.opener = Some(place.node.id);
        let of = Round {
            rect: place.at,
            radii: place.node.style.radii,
        };
        Some(self.menu_of(&place.node.says.second, place.clip.both(of)))
    }

    /// In pixels. A finger that only took a word moves nothing yet.
    pub(crate) fn under_finger(&mut self) -> Option<(Point, Rect)> {
        let finger = self.finger.as_ref().filter(|it| it.at != it.from)?;
        let (Does::Picks(grip) | Does::HasEnd(_, grip)) = finger.does else {
            return None;
        };
        let at = finger.at - grip;
        let carets = self.pick_ends()?.carets.into_iter();
        let near = |caret: &Rect| caret.distance(at);
        let caret = carets.min_by(|a, b| near(a).total_cmp(&near(b)))?;
        let scale = self.around.scale;
        Some((at * scale, caret * scale))
    }

    /// What a finger comes down on to drag it, in pixels: the ends of selected
    /// words, and what it draws on.
    pub(crate) fn grips(&mut self) -> Vec<Rect> {
        let phone = self.around.phone.fingers;
        let ends = self.pick_ends();
        let handles = ends.iter().flat_map(|ends| {
            let carets = ends.carets.iter().zip([false, true]);
            let whole = carets.filter_map(|(caret, last)| {
                let drawn = phone.handle(*caret, last).into_iter();
                drawn.map(|it| it.0).reduce(Rect::around)
            });
            whole.filter(|it| !it.both(ends.shows).is_empty())
        });
        let geometry = &self.geometry;
        let drawn_on = (0..geometry.places.len()).filter(|&it| {
            let place = &geometry.places[it];
            takes_drags(&place.node) && geometry.lives(it)
        });
        let drawn_on = drawn_on.map(|it| {
            let place = &geometry.places[it];
            place.at.both(place.clip.rect)
        });
        let all = handles.chain(drawn_on).filter(|it| !it.is_empty());
        all.map(|it| it * self.around.scale).collect()
    }

    /// Whether what is here goes to its left and to its right under a finger.
    /// One that has taken something is that thing's both ways until it lifts.
    /// So is what scrolls sideways, even at its ends: one swipe more than
    /// there was to see should not take the page away. The page is left from
    /// the screen's edge then, or from beside it. And so are the lines of what
    /// is selected: a finger there that is on no handle just missed one.
    ///
    /// A system may ask before it has said that a finger came down, so what
    /// one would take here counts as taken.
    pub(crate) fn goes_sideways(&mut self, at: Point) -> [bool; 2] {
        let has_handle = self.finger.is_none() && self.handle_at(at).is_some();
        let least = self.ways().least;
        let picked = self.pick_ends().is_some_and(|ends| {
            let [first, last] = ends.carets;
            (first.y - least..last.bottom() + least).contains(&at.y) && ends.shows.holds(at)
        });
        let hesitates = |finger: &Finger<A>| {
            matches!(finger.does, Does::Waits(_)) && self.hesitated(finger, self.now)
        };
        let hesitates = self.finger.as_ref().is_some_and(hesitates);
        let does = self.finger.as_ref().map(|finger| &finger.does);
        let taken = does.is_some_and(|does| match does {
            // It may stray, and which way it goes then is still open.
            Does::Waits(_) | Does::Scrolls { .. } => false,
            Does::Swipes(_)
            | Does::Pulls(..)
            | Does::Picks(_)
            | Does::HasEnd(..)
            | Does::Holds(_)
            | Does::Draws(_)
            | Does::Repeats(_) => true,
        });
        let geometry = &self.geometry;
        let hit = geometry.hit(at, least);
        let hit = hit.map(|it| &geometry.places[it].node);
        let drags = |node: &Rc<Node<A>>| node.says.drags.is_some() || takes_drags(node);
        if taken || has_handle || hit.is_some_and(drags) {
            return [true; 2];
        }
        let width = self.around.width as f32 / self.around.scale;
        let inner = [at.x > SIDE, at.x < width - SIDE];
        if picked || hesitates || matches!(does, Some(Does::Scrolls { down: false, .. })) {
            return inner;
        }
        // Something within a row that goes sideways has the finger first.
        let of_row = [point(1.0, 0.0), point(-1.0, 0.0)].map(|by| {
            let place = geometry.scrolled(at, by);
            matches!(place.map(|place| &place.node.is), Some(Is::Swiped(_)))
        });
        let goes = if of_row != [false; 2] {
            of_row
        } else if let Some(place) = geometry.scrolled(at, point(1.0, 0.0))
            && let Some(aside) = aside_of(&place.node)
        {
            // As wide as the screen there is nothing beside it to swipe on, so
            // it gives way where it ends: a file's lines.
            match place.at.width < width {
                true => [true; 2],
                false => aside.borrow().room().map(|room| room > 0.5),
            }
        } else {
            [false; 2]
        };
        [goes[0] && inner[0], goes[1] && inner[1]]
    }

    /// In pixels, as a list counts. Below zero is what was pulled past its
    /// beginning.
    pub(crate) fn gone_under(&self, at: Point) -> Option<[f32; 2]> {
        let place = self.geometry.scrolled(at, point(0.0, 1.0))?;
        let Is::List(roll) = &place.node.is else {
            return None;
        };
        Some([place.at.y * self.around.scale, roll.borrow().gone() as f32])
    }

    pub(crate) fn moves_with_its_room(&self, at: Point, by: f32) -> bool {
        let place = self.geometry.scrolled(at, point(0.0, 1.0));
        match place.map(|place| &place.node.is) {
            Some(Is::List(roll)) => roll.borrow().moves_with_its_room(self.now, by),
            _ => false,
        }
    }
}

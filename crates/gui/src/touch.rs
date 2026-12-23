//! What a finger means.
//!
//! A pointer says what it is over and what it holds down. A finger says
//! neither: as it comes down it may be about to press, to scroll, to pull
//! something along or to hold on for a menu, and which of these it is shows
//! only as it moves or stays. So nothing is done as it comes down, and what is
//! under it lights up only once it has stayed a moment.

use std::rc::Rc;
use std::time::Duration;

use crate::el::{Came, Id, Is, Link, Node};
use crate::geom::{Point, Rect, Round, point, rect};
use crate::list::Dragged;
use crate::pick::follow;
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
    least: f32,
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
            },
            // ViewConfiguration's TOUCH_SLOP and TAP_TIMEOUT; a view keeps a
            // press within the slop of its edge. 48 dp is from the
            // accessibility guidelines.
            Self::Android => Ways {
                strays: 8.0,
                lights: Duration::from_millis(100),
                leaves: 8.0,
                least: 48.0,
            },
        }
    }
}

/// How long something a quick tap pressed is lit: it would otherwise never
/// have been. Android's PRESSED_STATE_DURATION is 64 ms, which is no more
/// than a flicker where the screen is drawn 60 times a second.
const BLINKS: Duration = Duration::from_millis(100);

pub(crate) struct Finger<A> {
    from: Point,
    at: Point,
    does: Does<A>,
}

enum Does<A> {
    /// It may yet be anything.
    Waits(On<A>),
    /// It moves this along one way.
    Scrolls { what: Id, down: bool },
    /// It pulls along something that [`drags`](crate::el::El::drags).
    Pulls(Rc<Node<A>>, Point),
    /// What it was for is over.
    Nothing,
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

impl<A: Clone + 'static> Ui<A> {
    fn ways(&self) -> Ways {
        self.around.phone.fingers.ways()
    }

    pub(crate) fn touch(&mut self, touch: Touch, came: &mut Came<A>) {
        let at = self.in_points(touch.at);
        match touch.how {
            Touching::Down => self.finger_down(at),
            Touching::Moved => self.finger_moved(at, came),
            Touching::Up => {
                self.finger_moved(at, came);
                self.finger_up(came);
            }
            Touching::Taken => self.finger_gone(came),
        }
        self.dirty = true;
    }

    fn finger_down(&mut self, at: Point) {
        self.no_pointer();
        let ways = self.ways();
        let geometry = self.geometry.clone();
        let hit = geometry.hit(at, ways.least);
        let on = match (hit, self.link_near(at, ways.least)) {
            (Some(hit), None) => On::This(geometry.places[hit].node.clone()),
            (_, Some(link)) => On::Link(link),
            (None, None) => On::Nothing,
        };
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
        self.finger = Some(Finger {
            from: at,
            at,
            does: Does::Waits(on),
        });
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

    fn finger_moved(&mut self, at: Point, came: &mut Came<A>) {
        let Some(mut finger) = self.finger.take() else {
            return;
        };
        let by = at - finger.at;
        finger.at = at;
        if let Does::Waits(on) = &finger.does {
            let gone = at - finger.from;
            if gone.x.hypot(gone.y) >= self.ways().strays {
                match self.strays(on, finger.from, gone) {
                    Some(does) => {
                        self.let_be();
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
                let by = match down {
                    true => point(0.0, by.y),
                    false => point(by.x, 0.0),
                };
                self.finger_scrolls(*what, at, by, Scrolling::Fingers, came);
            }
            Does::Pulls(node, grip) => {
                let does = node.says.drags.as_ref();
                came.actions.extend(does.map(|does| does(at - *grip)));
            }
            Does::Waits(_) | Does::Nothing => {}
        }
        self.finger = Some(finger);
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
        let place = self.geometry.scrolled(from, gone)?;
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

    fn finger_up(&mut self, came: &mut Came<A>) {
        let Some(finger) = self.finger.take() else {
            return;
        };
        let lit = self.lit_up.take();
        self.held = None;
        match finger.does {
            Does::Waits(on) => {
                let left = lit.is_some_and(|lit| lit.until.is_some());
                if !left {
                    self.lit_up = lit.map(|lit| Lit {
                        from: lit.from.min(self.now),
                        until: Some(self.now.max(lit.from.min(self.now) + BLINKS)),
                        ..lit
                    });
                    self.tap(&on, finger.at, came);
                }
            }
            Does::Scrolls { what, .. } => {
                self.finger_scrolls(what, finger.at, <_>::default(), Scrolling::Lifted, came);
            }
            Does::Pulls(..) | Does::Nothing => {}
        }
    }

    fn finger_gone(&mut self, came: &mut Came<A>) {
        self.let_be();
        if let Some(finger) = self.finger.take()
            && let Does::Scrolls { what, .. } = finger.does
        {
            self.finger_scrolls(what, finger.at, <_>::default(), Scrolling::Lifted, came);
        }
    }

    /// What a finger was on is not pressed after all.
    fn let_be(&mut self) {
        (self.held, self.lit_up) = (None, None);
    }

    fn finger_scrolls(&mut self, id: Id, at: Point, by: Point, how: Scrolling, came: &mut Came<A>) {
        let scale = self.around.scale;
        let scroll = Scroll {
            at: at * scale,
            by: by * scale,
            how,
        };
        self.scroll_what(id, scroll, came);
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
        let node = match on {
            On::Link(link) => {
                follow(link, came);
                return;
            }
            On::This(node) => Some(node),
            On::Nothing => None,
        };
        let keys = self.keys_go_to(node.map(|node| node.id), &over);
        self.give_keys(keys);
        let Some(node) = node else { return };
        let press = Press {
            at: at * self.around.scale,
            button: Button::Main,
            clicks: 1,
            modifiers: Modifiers::default(),
        };
        self.tell(node.id, Input::Down(press), came);
        self.tell(node.id, Input::Up(press), came);
        if matches!(node.is, Is::List(_)) {
            self.drag_list(node.id, at, Dragged::Down(press.modifiers));
            self.drag_list(node.id, at, Dragged::Up);
        }
        self.act_as(node, false, came);
    }

    /// The menu of what is held here, where its words are not what is held:
    /// those are selected.
    pub(crate) fn menu_held(&mut self, at: Point) -> Option<MenuOf> {
        let geometry = self.geometry.clone();
        if let Some((pressed, of)) = self.link_at(at)
            && let Some(link) = self.link(pressed).filter(|link| !link.menu.is_empty())
        {
            return Some(self.menu_of(&link.menu, of.into()));
        }
        let over = geometry.over(at);
        if over.first().is_some_and(|it| geometry.scope(*it).is_some()) {
            return None;
        }
        let mut over = over.into_iter().map(|it| &geometry.places[it]);
        let place = over.find(|place| !place.node.says.second.is_empty())?;
        self.opener = Some(place.node.id);
        let of = Round {
            rect: place.at,
            radii: place.node.style.radii,
        };
        Some(self.menu_of(&place.node.says.second, place.clip.both(of)))
    }

    /// Whether what is here goes to its left and to its right under a finger.
    pub(crate) fn goes_sideways(&self, at: Point) -> [bool; 2] {
        let geometry = &self.geometry;
        let hit = geometry.hit(at, self.ways().least);
        if hit.is_some_and(|it| geometry.places[it].node.says.drags.is_some()) {
            return [true; 2];
        }
        let place = geometry.scrolled(at, point(1.0, 0.0));
        let room = place.and_then(|place| match &place.node.is {
            Is::Sideways(aside) => Some(aside.borrow().room()),
            Is::Slot(kept) => Some(kept.borrow_mut().reads()?.room_aside()),
            _ => None,
        });
        room.unwrap_or_default().map(|room| room > 0.5)
    }
}

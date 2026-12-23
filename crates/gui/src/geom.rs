//! Places and sizes. Screens are written in points; what crosses to a window
//! is in its pixels ([`crate::window`]).

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// A rectangle with rounded corners: top left, top right, bottom right,
/// bottom left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Round {
    pub rect: Rect,
    pub radii: [f32; 4],
}

pub const fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

pub const fn size(width: f32, height: f32) -> Size {
    Size { width, height }
}

pub const fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

impl std::ops::Add for Point {
    type Output = Self;
    fn add(self, by: Self) -> Self {
        point(self.x + by.x, self.y + by.y)
    }
}

impl std::ops::Sub for Point {
    type Output = Self;
    fn sub(self, by: Self) -> Self {
        point(self.x - by.x, self.y - by.y)
    }
}

impl std::ops::Mul<f32> for Point {
    type Output = Self;
    fn mul(self, by: f32) -> Self {
        point(self.x * by, self.y * by)
    }
}

impl std::ops::Mul<f32> for Rect {
    type Output = Self;
    fn mul(self, by: f32) -> Self {
        rect(self.x * by, self.y * by, self.width * by, self.height * by)
    }
}

impl Rect {
    pub const fn of(at: Point, size: Size) -> Self {
        rect(at.x, at.y, size.width, size.height)
    }

    pub const fn at(&self) -> Point {
        point(self.x, self.y)
    }

    pub const fn size(&self) -> Size {
        size(self.width, self.height)
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn centre(&self) -> Point {
        point(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    pub fn holds(&self, at: Point) -> bool {
        at.x >= self.x && at.y >= self.y && at.x < self.right() && at.y < self.bottom()
    }

    /// The least that has both in it.
    pub fn around(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let (right, bottom) = (
            self.right().max(other.right()),
            self.bottom().max(other.bottom()),
        );
        rect(x, y, right - x, bottom - y)
    }

    /// How far a place is from it: nothing for one in it.
    pub fn distance(&self, at: Point) -> f32 {
        let past = |here: f32, from: f32, to: f32| (from - here).max(here - to).max(0.0);
        past(at.x, self.x, self.right()).hypot(past(at.y, self.y, self.bottom()))
    }

    /// Whether something that went from one place to another gets here by
    /// going straight on.
    pub fn is_ahead(&self, from: Point, to: Point) -> bool {
        let gone = to - from;
        let mut on = 1.0_f32..f32::INFINITY;
        for (from, gone, start, end) in [
            (from.x, gone.x, self.x, self.right()),
            (from.y, gone.y, self.y, self.bottom()),
        ] {
            if gone == 0.0 {
                if from < start || from > end {
                    return false;
                }
                continue;
            }
            let (one, other) = ((start - from) / gone, (end - from) / gone);
            on = on.start.max(one.min(other))..on.end.min(one.max(other));
        }
        gone != Point::default() && on.start <= on.end
    }

    pub fn moved(self, by: Point) -> Self {
        rect(self.x + by.x, self.y + by.y, self.width, self.height)
    }

    /// Smaller by this much on every side.
    pub fn inset(self, by: f32) -> Self {
        rect(
            self.x + by,
            self.y + by,
            (self.width - 2.0 * by).max(0.0),
            (self.height - 2.0 * by).max(0.0),
        )
    }

    /// What both cover; empty where they do not meet.
    pub fn both(self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        rect(
            x,
            y,
            (self.right().min(other.right()) - x).max(0.0),
            (self.bottom().min(other.bottom()) - y).max(0.0),
        )
    }

    /// The whole pixels it touches.
    pub fn outwards(self) -> Self {
        let (x, y) = (self.x.floor(), self.y.floor());
        rect(x, y, self.right().ceil() - x, self.bottom().ceil() - y)
    }

    /// Its edges on whole pixels. Two that touch still touch: each edge goes
    /// to its own nearest pixel, whatever the size becomes.
    pub fn snapped(self) -> Self {
        let (x, y) = (self.x.round(), self.y.round());
        rect(x, y, self.right().round() - x, self.bottom().round() - y)
    }
}

impl From<Rect> for Round {
    fn from(rect: Rect) -> Self {
        Self {
            rect,
            radii: [0.0; 4],
        }
    }
}

impl Round {
    pub fn holds(&self, at: Point) -> bool {
        self.rect.holds(at) && self.distance(at) <= 0.0
    }

    /// How far outside its edge a place is; inside, how deep, below zero.
    /// Every painter draws a shape's edge, border and clip from this.
    pub fn distance(&self, at: Point) -> f32 {
        let middle = self.rect.centre();
        let from = at - middle;
        let radius = match (from.x < 0.0, from.y < 0.0) {
            (true, true) => self.radii[0],
            (false, true) => self.radii[1],
            (false, false) => self.radii[2],
            (true, false) => self.radii[3],
        };
        let radius = radius
            .min(self.rect.width / 2.0)
            .min(self.rect.height / 2.0);
        let x = from.x.abs() - self.rect.width / 2.0 + radius;
        let y = from.y.abs() - self.rect.height / 2.0 + radius;
        x.max(y).min(0.0) + x.max(0.0).hypot(y.max(0.0)) - radius
    }

    /// The part of this within `other`. A corner of either that is still a
    /// corner of both keeps its roundness; where the straight edge of one
    /// cuts the round corner of the other the corner comes out square, which
    /// no screen does by more than a pixel or two.
    pub fn both(self, other: Self) -> Self {
        let rect = self.rect.both(other.rect);
        let corner = |it: &Self, at: usize| {
            let (right, bottom) = (at == 1 || at == 2, at >= 2);
            let x = match right {
                true => rect.right() == it.rect.right(),
                false => rect.x == it.rect.x,
            };
            let y = match bottom {
                true => rect.bottom() == it.rect.bottom(),
                false => rect.y == it.rect.y,
            };
            if x && y { it.radii[at] } else { 0.0 }
        };
        let radii = std::array::from_fn(|at| corner(&self, at).max(corner(&other, at)));
        Self { rect, radii }
    }
}

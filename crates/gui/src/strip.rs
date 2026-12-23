//! Elements side by side that give way where there is little room, the widest
//! first, and past that scroll sideways: a row of tabs.

use std::hash::Hash;

use crate::brush::Brush;
use crate::el::{Came, El, Filling, Kept, Stands, slot_with};
use crate::geom::{Point, Rect, Size, rect};
use crate::layout::Shop;
use crate::window::{Input, Time};

pub struct Strip {
    /// The narrowest any of them goes.
    least: f32,
    gap: f32,
    front: Option<usize>,
}

/// `front` is brought into sight when it becomes another, and stays in sight as
/// widths change until it is scrolled away.
#[track_caller]
pub fn strip<A: 'static>(
    key: impl Hash,
    least: f32,
    gap: f32,
    front: Option<usize>,
    kids: Vec<El<A>>,
) -> El<A> {
    slot_with(key, Strip { least, gap, front }, kids).clip()
}

pub struct Kids {
    least: f32,
    gap: f32,
    front: Option<usize>,
    sizes: Vec<Size>,
    /// The one to bring into sight, once it is known where they go.
    shows: Option<usize>,
    /// How far they are scrolled, and could be.
    gone: f32,
    over: f32,
    /// Whether the one in front was in sight when last placed, and nobody has
    /// scrolled since.
    seen: bool,
}

impl<A> Filling<A> for Strip {
    type Kept = Kids;

    fn make(&self) -> Kids {
        Kids {
            least: self.least,
            gap: self.gap,
            front: self.front,
            sizes: Vec::new(),
            shows: self.front,
            gone: 0.0,
            over: 0.0,
            seen: false,
        }
    }

    fn update(&self, kept: &mut Kids) {
        (kept.least, kept.gap) = (self.least, self.gap);
        if kept.front != self.front {
            (kept.front, kept.shows) = (self.front, self.front);
        }
    }
}

impl Kids {
    fn gaps(&self) -> f32 {
        self.gap * self.sizes.len().saturating_sub(1) as f32
    }

    /// The widest any of them goes for all to fit, if they can.
    fn widest(&self, room: f32) -> f32 {
        let mut widths: Vec<f32> = self.sizes.iter().map(|size| size.width).collect();
        widths.sort_by(f32::total_cmp);
        let mut left = room - self.gaps();
        for (at, width) in widths.iter().enumerate() {
            let share = left / (widths.len() - at) as f32;
            if *width > share {
                return share.max(self.least);
            }
            left -= width;
        }
        f32::INFINITY
    }
}

impl<A> Kept<A> for Kids {
    fn widths(&mut self, _: &mut Shop) -> (f32, f32) {
        let widths = || self.sizes.iter().map(|size| size.width);
        // The one in front keeps the room it is read in, and what stands
        // beside the strip gives way before that.
        let front = self.front.and_then(|at| widths().nth(at));
        let least = front.map_or(0.0, |width| width.min(self.least));
        (least, widths().sum::<f32>() + self.gaps())
    }

    fn kids(&mut self, sizes: &[Size]) {
        self.sizes = sizes.to_vec();
    }

    fn height(&mut self, _: &mut Shop, _: f32) -> f32 {
        self.sizes
            .iter()
            .map(|size| size.height)
            .fold(0.0, f32::max)
    }

    fn places(&mut self, _: &mut Shop, whole: Size) -> Vec<Rect> {
        let widest = self.widest(whole.width);
        let mut x = 0.0;
        let mut places: Vec<Rect> = Vec::with_capacity(self.sizes.len());
        for size in &self.sizes {
            let width = size.width.min(widest);
            let y = (whole.height - size.height) / 2.0;
            places.push(rect(x, y, width, size.height));
            x += width + self.gap;
        }
        self.over = (x - self.gap - whole.width).max(0.0);
        if self.seen {
            self.shows = self.shows.or(self.front);
        }
        if let Some(at) = self.shows.take().and_then(|at| places.get(at)) {
            self.gone = self.gone.min(at.x).max(at.right() - whole.width);
        }
        self.gone = self.gone.clamp(0.0, self.over);
        for at in &mut places {
            at.x -= self.gone;
        }
        let front = self.front.and_then(|at| places.get(at));
        self.seen = front.is_some_and(|at| at.x > -0.5 && at.right() < whole.width + 0.5);
        places
    }

    fn settle(&mut self, _: &mut Shop, _: Rect, _: &Stands) -> bool {
        false
    }

    fn paint(&mut self, _: &mut Shop, _: Rect, _: &mut Brush) {}

    fn input(&mut self, input: &Input, _: Rect, _: Time) -> Came<A> {
        if let Input::Scroll(scroll) = input {
            // A wheel goes only up and down.
            let by = match scroll.by.x.abs() > scroll.by.y.abs() {
                true => scroll.by.x,
                false => scroll.by.y,
            };
            self.gone = (self.gone - by).clamp(0.0, self.over);
            self.seen = false;
        }
        Came::default()
    }

    fn takes_scroll(&self, _: Point) -> bool {
        self.over > 0.0
    }

    fn show(&mut self, kid: usize) {
        self.shows = Some(kid);
    }

    fn said(&self) -> String {
        String::new()
    }
}

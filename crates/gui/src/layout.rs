//! Where everything goes. Widths are settled from the top down, then heights
//! from the bottom up: how wide an element may be never depends on how tall
//! something is, so each is measured once.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::brush::Marks;
use crate::el::{Align, Is, Len, Node, Words};
use crate::geom::{Rect, Size, point, rect, size};
use crate::list::{tall, whole};
use crate::text::{Fonts, Lines, Paragraph, Shaped};

/// As narrow as something that scrolls sideways gets beside others.
const LEAST_ASIDE: f32 = 64.0;
/// How tall a view of the system's is until it says: about a line.
const UNTOLD: f32 = 22.0;

/// What measuring and painting share.
#[derive(Default)]
pub struct Shop {
    pub fonts: Fonts,
    pub(crate) marks: Marks,
    /// The room a scroll bar takes beside what it scrolls.
    pub(crate) bar: f32,
    /// How many of the display's pixels a point is.
    pub(crate) scale: f32,
    /// How tall the system's own views said they are.
    pub(crate) pages: HashMap<u64, f32>,
    /// Moves when what was measured no longer holds though no element is
    /// another: while something eases, or as the scroll bars change.
    pub(crate) round: u32,
}

/// What an element was measured as, and in which round.
#[derive(Default)]
pub(crate) struct Laid {
    round: Cell<u32>,
    widths: Cell<Option<(f32, f32)>>,
    /// The last two, since a row measures and then places.
    heights: Cell<[Option<(f32, f32)>; 2]>,
    kids: RefCell<Option<(Size, Rc<[Rect]>)>>,
}

impl Laid {
    fn fresh(&self, shop: &Shop) {
        if self.round.replace(shop.round) != shop.round {
            self.widths.set(None);
            self.heights.set([None; 2]);
            self.kids.replace(None);
        }
    }
}

/// What is asked of a kid placed by hand.
enum Of {
    Least,
    Natural,
    HeightAt(f32),
}

/// The room an element placed by hand has, and its kids in it.
pub struct Placing<'a> {
    pub width: f32,
    /// None while it is only asked how tall it would be.
    pub height: Option<f32>,
    count: usize,
    measure: &'a mut dyn FnMut(usize, Of) -> f32,
    put: Vec<Rect>,
}

impl Placing<'_> {
    pub fn count(&self) -> usize {
        self.count
    }

    /// The least width a kid works in: that of its longest word.
    pub fn least(&mut self, kid: usize) -> f32 {
        (self.measure)(kid, Of::Least)
    }

    /// The width a kid would like.
    pub fn natural(&mut self, kid: usize) -> f32 {
        (self.measure)(kid, Of::Natural)
    }

    /// How tall a kid is at a width.
    pub fn height_at(&mut self, kid: usize, width: f32) -> f32 {
        (self.measure)(kid, Of::HeightAt(width))
    }

    /// One not put anywhere is not on screen.
    pub fn put(&mut self, kid: usize, at: Rect) {
        self.put[kid] = at;
    }

    /// The same room to one whose lengths are all to be so much larger.
    pub(crate) fn scaled<R>(&mut self, by: f32, ask: impl FnOnce(&mut Placing<'_>) -> R) -> R {
        let mut measure = |kid: usize, of: Of| match of {
            Of::HeightAt(width) => (self.measure)(kid, Of::HeightAt(width * by)) / by,
            of => (self.measure)(kid, of) / by,
        };
        let mut placing = Placing {
            width: self.width / by,
            height: self.height.map(|height| height / by),
            count: self.count,
            measure: &mut measure,
            put: vec![Rect::default(); self.count],
        };
        let said = ask(&mut placing);
        self.put = placing.put.into_iter().map(|at| at * by).collect();
        said
    }
}

impl<A> Node<A> {
    fn exact_width(&self) -> Option<f32> {
        let set = match self.style.width {
            Len::Exactly(width) => Some(width),
            Len::Fit | Len::Grow => None,
        };
        self.eased.get()[0].or(set)
    }

    fn exact_height(&self) -> Option<f32> {
        let set = match self.style.height {
            Len::Exactly(height) => Some(height),
            Len::Fit | Len::Grow => None,
        };
        self.eased.get()[1].or(set)
    }

    fn pad_x(&self) -> f32 {
        self.style.pad[1] + self.style.pad[3]
    }

    fn pad_y(&self) -> f32 {
        self.style.pad[0] + self.style.pad[2]
    }

    fn gaps(&self) -> f32 {
        let kids: f32 = self.kids.iter().map(|kid| kid.here()).sum();
        self.style.gap * (kids - 1.0).max(0.0)
    }

    /// How much of its length along its parent it takes there: less while it
    /// comes or goes, unless its length is a share of what is left. Then only
    /// its least length is less, and it has no share once it is gone.
    fn part_of(&self, grows: bool) -> f32 {
        if grows { 1.0 } else { self.here() }
    }

    fn grows_across(&self) -> bool {
        self.style.width == Len::Grow && self.exact_width().is_none() && !self.is_gone()
    }

    fn grows_along(&self) -> bool {
        self.style.height == Len::Grow && self.exact_height().is_none() && !self.is_gone()
    }

    /// What shows of a kid that is coming or going, which was put here whole.
    pub fn shows(&self, kid: usize, at: Rect) -> Rect {
        let (first, kid) = (kid == 0, &self.kids[kid]);
        let mut shown = at;
        match self.is {
            Is::Row => {
                shown.width *= kid.part_of(kid.grows_across());
                shown.x += if first { at.width - shown.width } else { 0.0 };
            }
            Is::Column => {
                shown.height *= kid.part_of(kid.grows_along());
                shown.y += if first { at.height - shown.height } else { 0.0 };
            }
            _ => {}
        }
        shown
    }

    /// The least width it works in, and the width it would like.
    pub fn widths(&self, shop: &mut Shop) -> (f32, f32) {
        self.laid.fresh(shop);
        if let Some(widths) = self.laid.widths.get() {
            return widths;
        }
        let kids = |shop: &mut Shop, join: fn(f32, f32) -> f32| {
            self.kids.iter().fold((0.0, 0.0), |(least, natural), kid| {
                let (its_least, its_natural) = kid.widths(shop);
                let here = kid.here();
                (
                    join(least, its_least * here),
                    join(natural, its_natural * here),
                )
            })
        };
        let (least, natural) = match (self.exact_width(), &self.is) {
            (Some(width), _) => (width, width),
            (None, is) => {
                let (least, natural) = match is {
                    Is::Row => {
                        let (least, natural) = kids(shop, |a, b| a + b);
                        (least + self.gaps(), natural + self.gaps())
                    }
                    Is::Column | Is::Layers => kids(shop, f32::max),
                    // What only scrolls is as large as what is in it; a list
                    // of rows, as its place.
                    Is::List(_) => {
                        let (least, natural) = kids(shop, f32::max);
                        (least + shop.bar, natural + shop.bar)
                    }
                    Is::Swiped(_) => self.kids.first().map_or((0.0, 0.0), |row| row.widths(shop)),
                    Is::Sideways(_) => {
                        let (least, natural) = kids(shop, f32::max);
                        (least.min(LEAST_ASIDE), natural)
                    }
                    Is::Words(words) => {
                        self.fit(words, shop, f32::INFINITY);
                        words.borrow_mut().widths(&mut shop.fonts)
                    }
                    Is::Picture(pixels) => (0.0, pixels.width as f32),
                    Is::Slot(kept) => {
                        let sizes = self.kid_sizes(shop, f32::INFINITY);
                        kept.borrow_mut().kids(&sizes);
                        kept.borrow_mut().widths(shop)
                    }
                    Is::Hand(hand) => match &hand.widths {
                        Some(widths) => self.placing(shop, f32::INFINITY, None, |it| widths(it)).0,
                        None => (0.0, 0.0),
                    },
                    Is::Mark(..) | Is::Page(_) | Is::Bar(_) => (0.0, 0.0),
                };
                (least + self.pad_x(), natural + self.pad_x())
            }
        };
        let within = |width: f32| width.min(self.style.most.width).max(self.style.least.width);
        let natural = within(natural);
        let least = if self.style.stiff {
            natural
        } else {
            within(least).min(natural)
        };
        self.laid.widths.set(Some((least, natural)));
        (least, natural)
    }

    /// How wide it is in a column, or among layers, this wide.
    pub fn width_in(&self, shop: &mut Shop, room: f32, align: Align) -> f32 {
        if let Some(width) = self.exact_width() {
            return width;
        }
        let width = match (self.style.width, align) {
            (Len::Grow, _) | (_, Align::Stretch) => room,
            _ => self.widths(shop).1.min(room),
        };
        width.min(self.style.most.width).max(self.style.least.width)
    }

    /// How a row this wide shares its width among its kids. What is not
    /// stiff gives way in proportion to what it can; what grows shares what
    /// is left. Each is told whole, though it comes or goes.
    fn shares(&self, shop: &mut Shop, room: f32) -> Vec<f32> {
        let mut widths = self.shares_now(shop, room);
        for (width, kid) in widths.iter_mut().zip(&self.kids) {
            let part = kid.part_of(kid.grows_across());
            *width = if part > 0.0 { *width / part } else { 0.0 };
        }
        widths
    }

    fn shares_now(&self, shop: &mut Shop, room: f32) -> Vec<f32> {
        let room = room - self.gaps();
        let grows = |kid: &Node<A>| kid.grows_across();
        let measured = self.kids.iter().map(|kid| {
            let part = kid.part_of(kid.grows_across());
            let (least, natural) = kid.widths(shop);
            (least * kid.here(), natural * part)
        });
        let measured: Vec<_> = measured.collect();
        let mut widths: Vec<f32> = self
            .kids
            .iter()
            .zip(&measured)
            .map(|(kid, (least, natural))| match grows(kid) {
                true => *least,
                false => *natural,
            })
            .collect();
        let over = widths.iter().sum::<f32>() - room;
        if over > 0.0 {
            let gives = |at: usize| (widths[at] - measured[at].0).max(0.0);
            let slack: Vec<f32> = (0..widths.len()).map(gives).collect();
            let all: f32 = slack.iter().sum();
            if all > 0.0 {
                let part = (over / all).min(1.0);
                for (width, slack) in widths.iter_mut().zip(slack) {
                    *width -= slack * part;
                }
            }
            return widths;
        }
        // One that has its most leaves the rest to the others.
        let mut left = -over;
        let mut growing: Vec<usize> = (0..widths.len())
            .filter(|&at| grows(&self.kids[at]))
            .collect();
        while left > 0.0 && !growing.is_empty() {
            let share = left / growing.len() as f32;
            let full = |&at: &usize| widths[at] + share > self.kids[at].style.most.width;
            let stuck: Vec<usize> = growing.iter().copied().filter(full).collect();
            if stuck.is_empty() {
                growing.iter().for_each(|&at| widths[at] += share);
                break;
            }
            for at in stuck {
                let most = self.kids[at].style.most.width;
                left -= most - widths[at];
                widths[at] = most;
                growing.retain(|&other| other != at);
            }
        }
        widths
    }

    /// Gives what stands among words the room it asks.
    fn fit(&self, words: &RefCell<Words>, shop: &mut Shop, room: f32) {
        if !self.kids.is_empty() {
            let sizes = self.kid_sizes(shop, room);
            words.borrow_mut().fit(&sizes);
        }
    }

    /// How large each kid would like to be where it has this much room.
    fn kid_sizes(&self, shop: &mut Shop, room: f32) -> Vec<Size> {
        let kids = self.kids.iter().map(|kid| {
            let width = kid.widths(shop).1.min(room);
            size(width, kid.height(shop, width))
        });
        kids.collect()
    }

    /// Where it stands across its parent.
    fn across(&self, parent: &Node<A>, down: bool, usual: Align) -> Align {
        let own = if down {
            self.style.level
        } else {
            self.style.side
        };
        own.or(parent.style.cross).unwrap_or(usual)
    }

    /// How tall it is at a width.
    pub fn height(&self, shop: &mut Shop, width: f32) -> f32 {
        match self.exact_height() {
            Some(height) => height,
            None => self.fitted(shop, width),
        }
    }

    /// How tall what is in it makes it.
    pub fn fitted(&self, shop: &mut Shop, width: f32) -> f32 {
        self.laid.fresh(shop);
        let kept = self.laid.heights.get();
        if let Some((_, height)) = kept.iter().flatten().find(|(at, _)| *at == width) {
            return *height;
        }
        let room = (width - self.pad_x()).max(0.0);
        let inside = match &self.is {
            Is::Row => {
                let widths = self.shares(shop, room);
                let kids = self.kids.iter().zip(widths);
                kids.map(|(kid, width)| kid.height(shop, width) * kid.here())
                    .fold(0.0, f32::max)
            }
            Is::Column => {
                let kids = self.kids.iter().map(|kid| {
                    let width = kid.width_in(shop, room, kid.across(self, false, Align::Stretch));
                    kid.height(shop, width) * kid.here()
                });
                kids.sum::<f32>() + self.gaps()
            }
            Is::Layers => {
                let kids = self.kids.iter().map(|kid| {
                    let width = kid.width_in(shop, room, kid.across(self, false, Align::Stretch));
                    kid.height(shop, width) * kid.here()
                });
                kids.fold(0.0, f32::max)
            }
            Is::List(_) => {
                let room = room - shop.bar;
                let kids = self.kids.iter().map(|kid| kid.height(shop, room));
                // In the whole pixels it is scrolled by: a part of one less
                // would leave something to scroll to.
                let [top, _, bottom, _] = self.style.pad;
                let tall = tall(kids.sum::<f32>() * shop.scale)
                    + whole(top * shop.scale)
                    + whole(bottom * shop.scale);
                tall as f32 / shop.scale - self.pad_y()
            }
            Is::Swiped(_) => {
                let row = self.kids.first();
                row.map_or(0.0, |row| row.height(shop, room))
            }
            Is::Sideways(_) => {
                let kids = self.kids.iter();
                let tall = kids.map(|kid| {
                    let width = kid.widths(shop).0.max(room);
                    kid.height(shop, width)
                });
                tall.sum()
            }
            Is::Hand(_) => self.by_hand(shop, room, None).0,
            Is::Words(words) => {
                self.fit(words, shop, room);
                let lines = words.borrow_mut().lines(&mut shop.fonts, room);
                lines.size.height
            }
            // As its own shape is.
            Is::Picture(pixels) => {
                room.min(pixels.width as f32) * pixels.height as f32
                    / (pixels.width as f32).max(1.0)
            }
            Is::Slot(kept) => {
                let sizes = self.kid_sizes(shop, room);
                kept.borrow_mut().kids(&sizes);
                kept.borrow_mut().height(shop, room)
            }
            // Until it is told, tall enough to be put on screen, where the
            // system's view finds out how wide it is.
            Is::Page(page) => shop.pages.get(page).copied().unwrap_or(UNTOLD),
            Is::Mark(..) | Is::Bar(_) => 0.0,
        };
        let height = (inside + self.pad_y())
            .min(self.style.most.height)
            .max(self.style.least.height);
        self.laid.heights.set([Some((width, height)), kept[0]]);
        height
    }

    fn by_hand(&self, shop: &mut Shop, width: f32, height: Option<f32>) -> (f32, Vec<Rect>) {
        let Is::Hand(hand) = &self.is else {
            return (0.0, Vec::new());
        };
        self.placing(shop, width, height, |placing| (hand.place)(placing))
    }

    fn placing<R>(
        &self,
        shop: &mut Shop,
        width: f32,
        height: Option<f32>,
        ask: impl FnOnce(&mut Placing<'_>) -> R,
    ) -> (R, Vec<Rect>) {
        let mut measure = |kid: usize, of: Of| match of {
            Of::Least => self.kids[kid].widths(shop).0,
            Of::Natural => self.kids[kid].widths(shop).1,
            Of::HeightAt(width) => self.kids[kid].height(shop, width),
        };
        let mut placing = Placing {
            width,
            height,
            count: self.kids.len(),
            measure: &mut measure,
            put: vec![Rect::default(); self.kids.len()],
        };
        let said = ask(&mut placing);
        (said, placing.put)
    }

    /// Where its kids are in it, once its own size is settled.
    pub fn places(&self, shop: &mut Shop, whole: Size) -> Rc<[Rect]> {
        self.laid.fresh(shop);
        if let Some((at, kids)) = &*self.laid.kids.borrow()
            && *at == whole
        {
            return kids.clone();
        }
        let [top, _, _, left] = self.style.pad;
        let room = size(
            (whole.width - self.pad_x()).max(0.0),
            (whole.height - self.pad_y()).max(0.0),
        );
        // Where something this long starts, and how long it is.
        let stand = |align, length: f32, room: f32| match align {
            Align::Start => (0.0, length),
            Align::Middle => ((room - length) / 2.0, length),
            Align::End => (room - length, length),
            Align::Stretch => (0.0, room),
        };
        let down = |kid: &Node<A>, shop: &mut Shop, width: f32, usual: Align| {
            let align = kid.across(self, true, usual);
            let tall = match align {
                _ if kid.grows_along() => room.height,
                // Also while its own height, which follows what is in it, eases.
                Align::Stretch if kid.style.height == Len::Fit => room.height,
                _ => kid.height(shop, width),
            };
            let align = if align == Align::Stretch {
                Align::Start
            } else {
                align
            };
            stand(align, tall, room.height)
        };
        let kids: Vec<Rect> = match &self.is {
            Is::Row => {
                let widths = self.shares(shop, room.width);
                let mut x = 0.0;
                let kids = self.kids.iter().zip(widths).enumerate();
                kids.map(|(which, (kid, width))| {
                    let (y, tall) = down(kid, shop, width, Align::Middle);
                    let at = rect(x, y, width, tall);
                    let shown = self.shows(which, at);
                    x += shown.width + self.style.gap * kid.here();
                    at.moved(point(at.x - shown.x, 0.0))
                })
                .collect()
            }
            Is::Column => {
                let measured: Vec<_> = self
                    .kids
                    .iter()
                    .map(|kid| {
                        let align = kid.across(self, false, Align::Stretch);
                        let width = kid.width_in(shop, room.width, align);
                        let align = if align == Align::Stretch {
                            Align::Start
                        } else {
                            align
                        };
                        let (x, width) = stand(align, width, room.width);
                        let grows = kid.grows_along();
                        let tall = match grows {
                            true => kid.style.least.height * kid.here(),
                            false => kid.height(shop, width),
                        };
                        (x, width, tall, grows)
                    })
                    .collect();
                let used = self.kids.iter().zip(&measured);
                let used = used.map(|(kid, (_, _, tall, grows))| tall * kid.part_of(*grows));
                let used: f32 = used.sum();
                let growing = measured.iter().filter(|it| it.3).count().max(1) as f32;
                let share = ((room.height - self.gaps() - used) / growing).max(0.0);
                let mut y = 0.0;
                let kids = measured.into_iter().enumerate();
                kids.map(|(which, (x, width, tall, grows))| {
                    let tall = if grows { tall + share } else { tall };
                    let at = rect(x, y, width, tall);
                    let shown = self.shows(which, at);
                    y += shown.height + self.style.gap * self.kids[which].here();
                    at.moved(point(0.0, at.y - shown.y))
                })
                .collect()
            }
            Is::Layers => {
                let kids = self.kids.iter();
                kids.map(|kid| {
                    let align = kid.across(self, false, Align::Stretch);
                    let width = kid.width_in(shop, room.width, align);
                    let align = if align == Align::Stretch {
                        Align::Start
                    } else {
                        align
                    };
                    let (x, width) = stand(align, width, room.width);
                    let (y, tall) = down(kid, shop, width, Align::Stretch);
                    rect(x, y, width, tall)
                })
                .collect()
            }
            // The row has it all; what is beside it says how wide it would be.
            Is::Swiped(_) => {
                let kids = self.kids.iter().enumerate();
                kids.map(|(at, kid)| match at {
                    0 => rect(0.0, 0.0, room.width, room.height),
                    _ => rect(0.0, 0.0, kid.widths(shop).1, room.height),
                })
                .collect()
            }
            Is::Sideways(_) => {
                let kids = self.kids.iter();
                kids.map(|kid| rect(0.0, 0.0, kid.widths(shop).0.max(room.width), room.height))
                    .collect()
            }
            Is::Hand(_) => self.by_hand(shop, room.width, Some(room.height)).1,
            Is::Words(words) if !self.kids.is_empty() => {
                self.fit(words, shop, room.width);
                let lines = words.borrow_mut().lines(&mut shop.fonts, room.width);
                lines.holes.clone()
            }
            Is::Slot(kept) => {
                let sizes = self.kid_sizes(shop, room.width);
                kept.borrow_mut().kids(&sizes);
                kept.borrow_mut().height(shop, room.width);
                kept.borrow_mut().places(shop, room)
            }
            _ => Vec::new(),
        };
        let kids = kids
            .into_iter()
            .map(|at| rect(at.x + left, at.y + top, at.width, at.height));
        let kids: Rc<[Rect]> = kids.collect();
        self.laid.kids.replace(Some((whole, kids.clone())));
        kids
    }
}

impl Words {
    pub fn paragraph(&self) -> &Paragraph {
        match self {
            Self::Said(said) => said,
            Self::Shaped { shaped, .. } => shaped.said(),
        }
    }

    /// As it was last shaped, if it has been.
    pub fn set(&self) -> Option<&Shaped> {
        match self {
            Self::Said(_) => None,
            Self::Shaped { shaped, .. } => Some(shaped),
        }
    }

    /// As it was last broken, if it has been.
    pub fn broken(&self) -> Option<Rc<Lines>> {
        match self {
            Self::Said(_) => None,
            Self::Shaped { lines, .. } => Some(lines.as_ref()?.1.clone()),
        }
    }

    fn fit(&mut self, sizes: &[Size]) {
        let holes = self.paragraph().spans.iter().filter_map(|span| span.hole);
        if !holes.eq(sizes.iter().copied()) {
            let mut said = self.paragraph().clone();
            let holes = said.spans.iter_mut().filter_map(|span| span.hole.as_mut());
            holes.zip(sizes).for_each(|(hole, size)| *hole = *size);
            *self = Self::Said(said);
        }
    }

    fn shaped(&mut self, fonts: &mut Fonts) {
        if let Self::Said(said) = self {
            *self = Self::Shaped {
                shaped: fonts.shape(said.clone()),
                lines: None,
            };
        }
    }

    fn widths(&mut self, fonts: &mut Fonts) -> (f32, f32) {
        self.shaped(fonts);
        let Self::Shaped { shaped, .. } = self else {
            return (0.0, 0.0);
        };
        let natural = shaped.natural.ceil();
        // Words on one line can be cut down to their ellipsis.
        let least = match shaped.said().lines {
            Some(1) => shaped
                .said()
                .spans
                .first()
                .map_or(0.0, |span| (span.set.size * 0.7).ceil()),
            _ => shaped.least.ceil(),
        };
        (least.min(natural), natural)
    }

    pub fn lines(&mut self, fonts: &mut Fonts, width: f32) -> Rc<Lines> {
        self.shaped(fonts);
        let Self::Shaped { shaped, lines } = self else {
            unreachable!("shaped above")
        };
        match lines {
            Some((at, lines)) if *at == width => lines.clone(),
            _ => {
                let broken = Rc::new(fonts.lines(shaped, width));
                *lines = Some((width, broken.clone()));
                broken
            }
        }
    }
}

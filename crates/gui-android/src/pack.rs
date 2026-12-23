//! A frame as numbers, for `Painter` in Kotlin to replay. The two files say
//! the same.
//!
//! Places are the bits of floats, colours ARGB, and numbers of 64 bits take
//! two, the high half first. It begins with
//!
//! - the ground's colour;
//! - how many views of the app's there are, and for each its number, its place
//!   and what of it shows;
//! - how many things breathe, and for each its place, its time in
//!   milliseconds, and where its steps begin and end;
//! - where the frame's own steps begin and end.
//!
//! A step is what it does, and then as many numbers as that has.

use gui::geom::{Rect, Round};
use gui::paint::{Frame, Layer, Paint, Rgba, What};

/// What the steps after it are cut to: a box.
const CLIP: i32 = 0;
/// A box and its colour.
const FILL: i32 = 1;
/// A box, its colour at the top and the one at the bottom.
const FADE: i32 = 2;
/// The edge of a box: the box, its colour, and how wide it is inside it.
const EDGE: i32 = 3;
/// A box blurred: the box, its colour, and the deviation.
const SHADOW: i32 = 4;
/// Glyphs: their font, size, colour, how many, where their places begin among
/// all places, and then each.
const TEXT: i32 = 5;
/// A picture: its number, its box, its tint.
const PICTURE: i32 = 6;
/// The app's view of this place in the index.
const VIEW: i32 = 7;
/// What breathes, of this place in the index.
const BREATH: i32 = 8;

#[derive(Default)]
pub struct Packed {
    pub steps: Vec<i32>,
    /// Two for each glyph: across and down.
    pub places: Vec<f32>,
}

pub fn pack(frame: &Frame) -> Packed {
    let mut packed = Packed::default();
    packed.color(frame.ground);
    let views = || {
        frame.layers.iter().filter_map(|layer| match layer {
            Layer::Page(place) => Some(place),
            Layer::Paint(_) => None,
        })
    };
    packed.steps.push(views().count() as i32);
    for place in views() {
        packed.number(place.page);
        packed.rect(place.at);
        packed.rect(place.clip.rect);
    }
    packed.steps.push(frame.breaths.len() as i32);
    let mut ends = Vec::new();
    for breath in &frame.breaths {
        packed.rect(breath.at);
        packed.steps.push(breath.over.as_millis() as i32);
        ends.push(packed.room_for_ends());
    }
    let own = packed.room_for_ends();
    for (breath, ends) in frame.breaths.iter().zip(ends) {
        packed.between(ends, |packed| {
            packed.paints(std::slice::from_ref(&breath.paint));
        });
    }
    packed.between(own, |packed| {
        let mut views = 0;
        for (at, layer) in frame.layers.iter().enumerate() {
            match layer {
                Layer::Paint(paints) => packed.paints(paints),
                Layer::Page(_) => {
                    packed.steps.extend([VIEW, views]);
                    views += 1;
                }
            }
            for (index, breath) in frame.breaths.iter().enumerate() {
                if breath.layer == at {
                    packed.steps.extend([BREATH, index as i32]);
                }
            }
        }
    });
    packed
}

impl Packed {
    fn room_for_ends(&mut self) -> usize {
        self.steps.extend([0; 2]);
        self.steps.len() - 2
    }

    fn between(&mut self, ends: usize, steps: impl FnOnce(&mut Self)) {
        self.steps[ends] = self.steps.len() as i32;
        steps(self);
        self.steps[ends + 1] = self.steps.len() as i32;
    }

    fn paints(&mut self, paints: &[Paint]) {
        let mut clip = None;
        for paint in paints {
            if clip != Some(paint.clip) {
                clip = Some(paint.clip);
                self.steps.push(CLIP);
                self.round(paint.clip);
            }
            self.what(&paint.what);
        }
    }

    fn what(&mut self, what: &What) {
        match what {
            What::Shape(shape) if shape.soft > 0.0 => {
                self.steps.push(SHADOW);
                self.round(shape.at);
                self.color(shape.fill[0]);
                self.float(shape.soft);
            }
            What::Shape(shape) => {
                let [top, bottom] = shape.fill;
                if top != bottom {
                    self.steps.push(FADE);
                    self.round(shape.at);
                    self.color(top);
                    self.color(bottom);
                } else if top.0[3] > 0 {
                    self.steps.push(FILL);
                    self.round(shape.at);
                    self.color(top);
                }
                if shape.border > 0.0 && shape.border_color.0[3] > 0 {
                    self.steps.push(EDGE);
                    self.round(shape.at);
                    self.color(shape.border_color);
                    self.float(shape.border);
                }
            }
            What::Text(text) => {
                self.steps.push(TEXT);
                self.number(text.font.id);
                self.float(text.size);
                self.color(text.color);
                self.steps.push(text.glyphs.len() as i32);
                self.steps.push(self.places.len() as i32);
                self.steps.extend(text.glyphs.iter().map(|it| it.id as i32));
                let at = text.at;
                let places = text.glyphs.iter();
                let places = places.flat_map(|it| [at.x + it.x, at.y + it.y]);
                self.places.extend(places);
            }
            What::Picture(picture) => {
                self.steps.push(PICTURE);
                self.number(picture.pixels.id);
                self.round(picture.at);
                self.color(picture.tint);
            }
        }
    }

    fn number(&mut self, number: u64) {
        self.steps.extend([(number >> 32) as i32, number as i32]);
    }

    fn float(&mut self, it: f32) {
        self.steps.push(it.to_bits() as i32);
    }

    fn color(&mut self, Rgba([red, green, blue, alpha]): Rgba) {
        self.steps
            .push(i32::from_be_bytes([alpha, red, green, blue]));
    }

    /// Left, top, right, bottom.
    fn rect(&mut self, it: Rect) {
        for side in [it.x, it.y, it.right(), it.bottom()] {
            self.float(side);
        }
    }

    /// And how round each corner is, from the top left one clockwise.
    fn round(&mut self, it: Round) {
        self.rect(it.rect);
        for radius in it.radii {
            self.float(radius);
        }
    }
}

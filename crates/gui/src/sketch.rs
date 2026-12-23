//! Drawings of free shape that change as they are shown: paths filled and
//! stroked in points, one over another. [`Brush::sketch`] paints one.
//!
//! The toolkit draws the whole of it into one picture, as it does an icon, so
//! that a painter needs nothing for paths. That is meant for a drawing the
//! size of a card, not for a window.

use std::ops::Range;
use std::sync::Arc;

use swash::zeno::{Cap, Fill, Join, Mask, Stroke, Style, Transform};

use crate::brush::Brush;
use crate::color::Shade;
use crate::geom::{Point, Rect, rect};
use crate::paint::{Data, Pixels, Rgba};

/// Paths are SVG path data, from the drawing's own top left.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sketch(Vec<Step>);

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Fill(String, Shade),
    Stroke(String, Shade, Line),
    Within(String, Sketch),
}

/// How a path is stroked. Its ends and corners are round.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Line {
    pub wide: f32,
    /// So much of it drawn, and so much left out, by turns.
    pub dash: Option<[f32; 2]>,
    /// How far into the dashes it starts: as this grows they run back along
    /// the path.
    pub phase: f32,
}

impl Line {
    pub const fn wide(wide: f32) -> Self {
        Self {
            wide,
            dash: None,
            phase: 0.0,
        }
    }
}

impl Sketch {
    pub fn fill(&mut self, path: impl Into<String>, shade: Shade) {
        self.0.push(Step::Fill(path.into(), shade));
    }

    pub fn stroke(&mut self, path: impl Into<String>, shade: Shade, line: Line) {
        self.0.push(Step::Stroke(path.into(), shade, line));
    }

    /// What is drawn here shows only inside this path.
    pub fn within(&mut self, path: impl Into<String>, draw: impl FnOnce(&mut Self)) {
        let mut inside = Self::default();
        draw(&mut inside);
        self.0.push(Step::Within(path.into(), inside));
    }
}

/// The path of a box with round corners.
pub fn rounded(at: Rect, radius: f32) -> String {
    let (across, down) = (at.width - 2.0 * radius, at.height - 2.0 * radius);
    let turn = |x: f32, y: f32| format!("a{radius} {radius} 0 0 1 {x} {y}");
    let r = radius;
    format!(
        "M{} {}h{across}{}v{down}{}h{}{}v{}{}z",
        at.x + r,
        at.y,
        turn(r, r),
        turn(-r, r),
        -across,
        turn(-r, -r),
        -down,
        turn(r, -r),
    )
}

/// The path of a circle.
pub fn dot(middle: Point, radius: f32) -> String {
    let across = 2.0 * radius;
    format!(
        "M{} {}a{radius} {radius} 0 1 1 {across} 0a{radius} {radius} 0 1 1 {} 0z",
        middle.x - radius,
        middle.y,
        -across,
    )
}

/// What a sketch was last drawn as, kept by whoever shows it: the same one is
/// not drawn again.
#[derive(Default)]
pub struct Drawn(Option<(Sketch, Made, Option<Picture>)>);

/// The part of the room that was drawn on, and what is there.
type Picture = (Extent, Arc<Pixels>);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Made {
    room: Extent,
    scale: f32,
    dark: bool,
}

impl Brush {
    /// A sketch with its top left corner at this box's, showing only within
    /// it.
    pub fn sketch(&mut self, at: Rect, sketch: Sketch, drawn: &mut Drawn) {
        let whole = self.box_at(at, [0.0; 4]).rect;
        let made = Made {
            room: Extent {
                right: whole.width as i32,
                bottom: whole.height as i32,
                ..Extent::default()
            },
            scale: self.scale,
            dark: self.dark,
        };
        let kept = drawn.0.take();
        let kept = kept.filter(|(was, how, _)| (was, how) == (&sketch, &made));
        let (sketch, made, picture) = kept.unwrap_or_else(|| {
            let picture = made.draw(&sketch);
            (sketch, made, picture)
        });
        if let Some((part, pixels)) = &picture {
            let part = rect(
                whole.x + part.left as f32,
                whole.y + part.top as f32,
                part.width() as f32,
                part.height() as f32,
            );
            self.picture(part * (1.0 / self.scale), [0.0; 4], pixels, None);
        }
        drawn.0 = Some((sketch, made, picture));
    }
}

/// A part of the drawing's room, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Extent {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Extent {
    fn width(self) -> usize {
        (self.right - self.left).max(0) as usize
    }

    fn height(self) -> usize {
        (self.bottom - self.top).max(0) as usize
    }

    fn both(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }

    fn around(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// Where the row `y` of `part`, which is inside this, is in rows of this
    /// one's width.
    fn row(self, y: i32, part: Self) -> Range<usize> {
        let start = (y - self.top) as usize * self.width() + (part.left - self.left) as usize;
        start..start + part.width()
    }
}

/// How much of each pixel a path covers.
struct Cover {
    at: Extent,
    by: Vec<u8>,
}

impl Made {
    /// The picture is no larger than what is drawn, which may be little of
    /// the room there is: one that moves is made and handed to the graphics
    /// card again for every frame.
    fn draw(&self, sketch: &Sketch) -> Option<Picture> {
        let mut covers = Vec::new();
        self.covers(sketch, None, &mut covers);
        let each = covers.iter().map(|(cover, _)| cover.at);
        let at = each.reduce(Extent::around)?;
        let mut pixels = vec![0; at.width() * at.height() * 4];
        for (cover, Rgba([red, green, blue, alpha])) in covers {
            for (y, by) in (cover.at.top..).zip(cover.by.chunks_exact(cover.at.width())) {
                let row = at.row(y, cover.at);
                let row = &mut pixels[row.start * 4..row.end * 4];
                for (pixel, by) in row.as_chunks_mut::<4>().0.iter_mut().zip(by) {
                    if *by == 0 {
                        continue;
                    }
                    let by = part(*by, alpha);
                    for (was, ink) in pixel.iter_mut().zip([red, green, blue, 255]) {
                        // Multiplied by its alpha.
                        *was = part(ink, by) + part(*was, 255 - by);
                    }
                }
            }
        }
        let (width, height) = (at.width() as u32, at.height() as u32);
        Some((at, Pixels::new(width, height, Data::Colour(pixels))))
    }

    fn covers(&self, sketch: &Sketch, within: Option<&Cover>, to: &mut Vec<(Cover, Rgba)>) {
        for step in &sketch.0 {
            let (cover, shade) = match step {
                Step::Fill(path, shade) => (self.cover(path, Fill::NonZero.into(), within), shade),
                Step::Stroke(path, shade, line) => {
                    let mut stroke = Stroke::new(line.wide);
                    stroke.cap(Cap::Round).join(Join::Round);
                    if let Some(dash) = &line.dash {
                        stroke.dash(dash, line.phase);
                    }
                    (self.cover(path, stroke.into(), within), shade)
                }
                Step::Within(path, sketch) => {
                    if let Some(inside) = self.cover(path, Fill::NonZero.into(), within) {
                        self.covers(sketch, Some(&inside), to);
                    }
                    continue;
                }
            };
            to.extend(cover.map(|cover| (cover, shade.now(self.dark))));
        }
    }

    /// None where nothing of it shows.
    fn cover(&self, path: &str, style: Style<'_>, within: Option<&Cover>) -> Option<Cover> {
        let (mask, drawn) = Mask::new(path)
            .style(style)
            .transform(Some(Transform::scale(self.scale, self.scale)))
            .render();
        let drawn = Extent {
            left: drawn.left,
            top: drawn.top,
            right: drawn.left + drawn.width as i32,
            bottom: drawn.top + drawn.height as i32,
        };
        let at = drawn.both(within.map_or(self.room, |within| within.at));
        if at.width() == 0 || at.height() == 0 {
            return None;
        }
        let mut by = Vec::with_capacity(at.width() * at.height());
        for y in at.top..at.bottom {
            let row = &mask[drawn.row(y, at)];
            match within {
                Some(within) => {
                    let within = &within.by[within.at.row(y, at)];
                    by.extend(
                        row.iter()
                            .zip(within)
                            .map(|(by, within)| part(*by, *within)),
                    );
                }
                None => by.extend_from_slice(row),
            }
        }
        Some(Cover { at, by })
    }
}

fn part(whole: u8, by: u8) -> u8 {
    ((u32::from(whole) * u32::from(by) + 127) / 255) as u8
}

//! Drawings of free shape that change as they are shown: paths filled and
//! stroked in points, one over another. [`Brush::sketch`] paints one.
//!
//! The toolkit draws the whole of it into one picture, as it does an icon, so
//! that a painter needs nothing for paths. That is meant for a drawing the
//! size of a card, not for a window.

use std::sync::Arc;

use swash::zeno::{Cap, Fill, Join, Mask, Placement, Stroke, Style, Transform};

use crate::brush::Brush;
use crate::color::Shade;
use crate::geom::{Point, Rect};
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
pub struct Drawn(Option<(Sketch, Made, Arc<Pixels>)>);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Made {
    width: u32,
    height: u32,
    scale: f32,
    dark: bool,
}

impl Brush {
    /// A sketch with its top left corner at this box's, showing only within
    /// it.
    pub fn sketch(&mut self, at: Rect, sketch: Sketch, drawn: &mut Drawn) {
        let whole = self.box_at(at, [0.0; 4]).rect;
        let made = Made {
            width: whole.width as u32,
            height: whole.height as u32,
            scale: self.scale,
            dark: self.dark,
        };
        let kept = drawn.0.take();
        let kept = kept.filter(|(was, how, _)| (was, how) == (&sketch, &made));
        let (sketch, made, pixels) = kept.unwrap_or_else(|| {
            let mut canvas = Canvas {
                made,
                pixels: vec![0; (made.width * made.height * 4) as usize],
            };
            canvas.draw(&sketch, None);
            let pixels = Pixels::new(made.width, made.height, Data::Colour(canvas.pixels));
            (sketch, made, pixels)
        });
        if made.width > 0 && made.height > 0 {
            self.picture(at, [0.0; 4], &pixels, None);
        }
        drawn.0 = Some((sketch, made, pixels));
    }
}

struct Canvas {
    made: Made,
    /// Multiplied by their alpha.
    pixels: Vec<u8>,
}

impl Canvas {
    fn draw(&mut self, sketch: &Sketch, within: Option<&[u8]>) {
        for step in &sketch.0 {
            match step {
                Step::Fill(path, shade) => {
                    self.put(path, Fill::NonZero.into(), *shade, within);
                }
                Step::Stroke(path, shade, line) => {
                    let mut stroke = Stroke::new(line.wide);
                    stroke.cap(Cap::Round).join(Join::Round);
                    if let Some(dash) = &line.dash {
                        stroke.dash(dash, line.phase);
                    }
                    self.put(path, stroke.into(), *shade, within);
                }
                Step::Within(path, sketch) => {
                    let mut inside = vec![0; self.pixels.len() / 4];
                    self.cover(path, Fill::NonZero.into(), |at, by| {
                        let within = within.map_or(255, |within| within[at]);
                        inside[at] = part(by, within);
                    });
                    self.draw(sketch, Some(&inside));
                }
            }
        }
    }

    fn put(&mut self, path: &str, style: Style<'_>, shade: Shade, within: Option<&[u8]>) {
        let Rgba([red, green, blue, alpha]) = shade.now(self.made.dark);
        let mut pixels = std::mem::take(&mut self.pixels);
        self.cover(path, style, |at, by| {
            let within = within.map_or(255, |within| within[at]);
            let by = part(part(by, within), alpha);
            let pixel = &mut pixels[at * 4..at * 4 + 4];
            for (was, ink) in pixel.iter_mut().zip([red, green, blue, 255]) {
                *was = part(ink, by) + part(*was, 255 - by);
            }
        });
        self.pixels = pixels;
    }

    /// Says of each pixel a path covers how much of it that is.
    fn cover(&self, path: &str, style: Style<'_>, mut each: impl FnMut(usize, u8)) {
        let Made {
            width,
            height,
            scale,
            ..
        } = self.made;
        let (mask, at) = Mask::new(path)
            .style(style)
            .transform(Some(Transform::scale(scale, scale)))
            .render();
        let Placement { left, top, .. } = at;
        let rows = mask.chunks_exact(at.width.max(1) as usize);
        for (y, row) in (top..).zip(rows) {
            if !(0..height as i32).contains(&y) {
                continue;
            }
            for (x, by) in (left..).zip(row) {
                if *by > 0 && (0..width as i32).contains(&x) {
                    each((y as u32 * width + x as u32) as usize, *by);
                }
            }
        }
    }
}

fn part(whole: u8, by: u8) -> u8 {
    ((u32::from(whole) * u32::from(by) + 127) / 255) as u8
}

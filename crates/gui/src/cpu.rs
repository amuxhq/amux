//! The painter without a window: a frame as a picture, drawn on the
//! processor. It is for looking at and for tests, so it is short before it is
//! fast.

use std::collections::HashMap;

use swash::FontRef;
use swash::scale::image::Content;
use swash::scale::{Render, ScaleContext, Source, StrikeWith};
use swash::zeno::{Angle, Format, Transform, Vector};

use crate::geom::{Point, Rect, Round, point, rect};
use crate::paint::{Data, Frame, Layer, Paint, Picture, Rgba, Shape, Text, What};

/// Rows of red, green, blue and alpha, from the top.
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Draws frames, keeping the glyphs it has drawn.
#[derive(Default)]
pub struct Cpu {
    scaling: ScaleContext,
    /// By font, glyph, size and quarter of a pixel across.
    glyphs: HashMap<(u64, u32, u32, u8), Option<Stamp>>,
}

struct Stamp {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    colour: bool,
    data: Vec<u8>,
}

impl Cpu {
    pub fn draw(&mut self, frame: &Frame) -> Canvas {
        let [r, g, b, _] = frame.ground.0;
        let mut canvas = Canvas {
            width: frame.width,
            height: frame.height,
            pixels: [r, g, b, 255].repeat((frame.width * frame.height) as usize),
        };
        for (at, layer) in frame.layers.iter().enumerate() {
            match layer {
                Layer::Paint(paints) => {
                    for paint in paints {
                        self.paint(&mut canvas, paint);
                    }
                    // A picture is of one moment.
                    for breath in frame.breaths.iter().filter(|it| it.layer == at) {
                        self.paint(&mut canvas, &breath.in_place());
                    }
                }
                // Where a page would be, so it is seen that one is there.
                Layer::Page(page) => canvas.each(page.at, &page.clip, |_, _| Rgba::hex(0x9AA5B1)),
            }
        }
        canvas
    }

    fn paint(&mut self, canvas: &mut Canvas, paint: &Paint) {
        match &paint.what {
            What::Shape(shape) => canvas.shape(shape, &paint.clip),
            What::Text(text) => self.text(canvas, text, &paint.clip),
            What::Picture(picture) => canvas.picture(picture, &paint.clip),
        }
    }

    fn text(&mut self, canvas: &mut Canvas, text: &Text, clip: &Round) {
        for glyph in text.glyphs.iter() {
            let (x, y) = (text.at.x + glyph.x, text.at.y + glyph.y);
            let across = ((x - x.floor()) * 4.0) as u8;
            let key = (text.font.id, glyph.id, text.size.to_bits(), across);
            let scaling = &mut self.scaling;
            let stamp = self.glyphs.entry(key).or_insert_with(|| {
                let font =
                    FontRef::from_index((*text.font.file).as_ref(), text.font.face as usize)?;
                let axes = text.font.axes.iter();
                let axes = axes.map(|(tag, value)| (swash::tag_from_bytes(tag), *value));
                let mut scaler = scaling
                    .builder(font)
                    .size(text.size)
                    .hint(false)
                    // It starts from the last font's otherwise.
                    .normalized_coords([0i16; 0])
                    .variations(axes)
                    .build();
                let sources = [
                    Source::ColorOutline(0),
                    Source::ColorBitmap(StrikeWith::BestFit),
                    Source::Outline,
                ];
                let lean = Angle::from_degrees(text.font.lean);
                let image = Render::new(&sources)
                    .format(Format::Alpha)
                    .offset(Vector::new(f32::from(across) / 4.0, 0.0))
                    .transform((text.font.lean != 0.0).then(|| Transform::skew(lean, Angle::ZERO)))
                    .render(&mut scaler, glyph.id as u16)?;
                Some(Stamp {
                    left: image.placement.left,
                    top: image.placement.top,
                    width: image.placement.width,
                    height: image.placement.height,
                    colour: image.content == Content::Color,
                    data: image.data,
                })
            });
            let Some(stamp) = stamp else { continue };
            let at = rect(
                x.floor() + stamp.left as f32,
                y.round() - stamp.top as f32,
                stamp.width as f32,
                stamp.height as f32,
            );
            canvas.each(at, clip, |across, down| {
                let from = ((down as u32 - at.y as i32 as u32) * stamp.width
                    + (across as u32 - at.x as i32 as u32)) as usize;
                match stamp.colour {
                    true => {
                        let from = &stamp.data[from * 4..from * 4 + 4];
                        Rgba([from[0], from[1], from[2], from[3]])
                    }
                    false => text.color.faded(f32::from(stamp.data[from]) / 255.0),
                }
            });
        }
    }
}

impl Canvas {
    /// Colours each pixel of a box that shows, by its place.
    fn each(&mut self, at: Rect, clip: &Round, color: impl Fn(i32, i32) -> Rgba) {
        let whole = rect(0.0, 0.0, self.width as f32, self.height as f32);
        let shows = at.both(clip.rect).both(whole);
        if shows.is_empty() {
            return;
        }
        let square = clip.radii == [0.0; 4];
        for y in shows.y.floor() as i32..shows.bottom().ceil() as i32 {
            for x in shows.x.floor() as i32..shows.right().ceil() as i32 {
                let mut color = color(x, y);
                if !square {
                    color = color.faded(cover(clip, middle(x, y)));
                }
                self.over(x, y, color);
            }
        }
    }

    fn over(&mut self, x: i32, y: i32, color: Rgba) {
        let [r, g, b, a] = color.0;
        if a == 0 || x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let at = ((y as u32 * self.width + x as u32) * 4) as usize;
        let a = u32::from(a);
        for (was, new) in self.pixels[at..at + 3].iter_mut().zip([r, g, b]) {
            *was = ((u32::from(*was) * (255 - a) + u32::from(new) * a + 127) / 255) as u8;
        }
    }

    fn shape(&mut self, shape: &Shape, clip: &Round) {
        let at = shape.at;
        if shape.soft > 0.0 {
            let reach = at.rect.inset(-3.0 * shape.soft);
            return self.each(reach, clip, |x, y| {
                shape.fill[0].faded(shadow(&at, shape.soft, middle(x, y)))
            });
        }
        let [top, bottom] = shape.fill;
        self.each(at.rect, clip, |x, y| {
            let here = middle(x, y);
            let fill = match top == bottom {
                true => top,
                false => {
                    let down = ((here.y - at.rect.y) / at.rect.height).clamp(0.0, 1.0);
                    mix(top, bottom, down)
                }
            };
            let deep = -at.distance(here);
            let covered = (deep + 0.5).clamp(0.0, 1.0);
            let inside = (deep - shape.border + 0.5).clamp(0.0, 1.0);
            if shape.border == 0.0 || inside == 1.0 {
                return fill.faded(covered);
            }
            stacked(fill, shape.border_color.faded(1.0 - inside)).faded(covered)
        });
    }

    fn picture(&mut self, picture: &Picture, clip: &Round) {
        let (at, pixels) = (picture.at.rect, &picture.pixels);
        let clip = clip.both(picture.at);
        let across = pixels.width as f32 / at.width;
        let down = pixels.height as f32 / at.height;
        self.each(at, &clip, |x, y| {
            let from = |at: f32, by: f32, most: u32| ((at * by) as u32).min(most - 1);
            let x = from(x as f32 + 0.5 - at.x, across, pixels.width);
            let y = from(y as f32 + 0.5 - at.y, down, pixels.height);
            let at = (y * pixels.width + x) as usize;
            match &pixels.data {
                Data::Mask(mask) => picture.tint.faded(f32::from(mask[at]) / 255.0),
                Data::Colour(data) => {
                    let [r, g, b, a] = [0, 1, 2, 3].map(|part| u32::from(data[at * 4 + part]));
                    let whole = |part: u32| (part * 255 / a.max(1)).min(255) as u8;
                    let color = Rgba([whole(r), whole(g), whole(b), a as u8]);
                    color.faded(f32::from(picture.tint.0[3]) / 255.0)
                }
            }
        });
    }
}

fn middle(x: i32, y: i32) -> Point {
    point(x as f32 + 0.5, y as f32 + 0.5)
}

/// How much of a pixel is in a rounded box.
fn cover(at: &Round, pixel: Point) -> f32 {
    (0.5 - at.distance(pixel)).clamp(0.0, 1.0)
}

/// A box blurred by a Gaussian of deviation `soft`, at a pixel. Exact along
/// straight edges; near a round corner the edge is taken to be straight,
/// which no eye tells from the truth at the sizes shadows have.
fn shadow(at: &Round, soft: f32, pixel: Point) -> f32 {
    let along = |from: f32, to: f32, here: f32| {
        let edge = |by: f32| 0.5 * (1.0 + erf(by / (soft * std::f32::consts::SQRT_2)));
        edge(to - here) - edge(from - here)
    };
    let r = at.rect;
    let straight = along(r.x, r.right(), pixel.x) * along(r.y, r.bottom(), pixel.y);
    let round = 0.5 * (1.0 - erf(at.distance(pixel) / (soft * std::f32::consts::SQRT_2)));
    straight.min(round)
}

fn erf(x: f32) -> f32 {
    let t = 1.0 / (1.0 + 0.47047 * x.abs());
    let y = 1.0 - (0.3480242 * t - 0.0958798 * t * t + 0.7478556 * t * t * t) * (-x * x).exp();
    y.copysign(x)
}

fn mix(one: Rgba, other: Rgba, by: f32) -> Rgba {
    let part = |at: usize| {
        let (from, to) = (f32::from(one.0[at]), f32::from(other.0[at]));
        (from + (to - from) * by).round() as u8
    };
    Rgba([part(0), part(1), part(2), part(3)])
}

/// One colour over another.
fn stacked(under: Rgba, over: Rgba) -> Rgba {
    let (a, b) = (f32::from(over.0[3]) / 255.0, f32::from(under.0[3]) / 255.0);
    let all = a + b * (1.0 - a);
    if all <= 0.0 {
        return Rgba::CLEAR;
    }
    let part = |at: usize| {
        let (over, under) = (f32::from(over.0[at]), f32::from(under.0[at]));
        ((over * a + under * b * (1.0 - a)) / all).round() as u8
    };
    Rgba([part(0), part(1), part(2), (all * 255.0).round() as u8])
}

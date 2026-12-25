//! Puts things in points on the list of what to paint, in pixels.

use std::collections::HashMap;
use std::sync::Arc;

use swash::zeno::{self, Cap, Join, Mask, Stroke, Transform};

use crate::color::Shade;
use crate::el::Shadow;
use crate::geom::{Point, Rect, Round, point, rect};
use crate::paint::{
    Breath, Data, Glyph, Layer, PagePlace, Paint, Picture, Pixels, Rgba, Shape, Text, What,
};
use crate::text::Lines;
use crate::window::Time;

/// A small picture of one colour, as steps over a square. The paths are SVG
/// path data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawing {
    pub steps: &'static [Step],
    /// The side of the square the paths are drawn in.
    pub side: f32,
    /// How wide a stroke is in it.
    pub stroke: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Stroke(&'static str),
    Fill(&'static str),
    /// Filled where an odd number of its lines are around.
    FillOdd(&'static str),
    /// Filled and stroked: a solid shape the size of its outline.
    Solid(&'static str),
    /// Rubs out along the path, this wide.
    Erase(&'static str, f32),
    EraseFill(&'static str),
}

/// The drawings as they were last drawn, by their size.
#[derive(Default)]
pub struct Marks(HashMap<(*const Step, u32), Arc<Pixels>>);

impl Marks {
    pub(crate) fn draw(&mut self, drawing: Drawing, side: u32) -> Arc<Pixels> {
        let made = self.0.entry((drawing.steps.as_ptr(), side));
        made.or_insert_with(|| Pixels::new(side, side, Data::Mask(drawn(drawing, side))))
            .clone()
    }
}

fn drawn(drawing: Drawing, side: u32) -> Vec<u8> {
    let scale = side as f32 / drawing.side;
    let mut out = vec![0; (side * side) as usize];
    let stroke = |width: f32| {
        let mut stroke = Stroke::new(width);
        stroke.cap(Cap::Round).join(Join::Round);
        zeno::Style::from(stroke)
    };
    let odd = zeno::Style::from(zeno::Fill::EvenOdd);
    let all = zeno::Style::from(zeno::Fill::NonZero);
    let mut step = |path: &str, style: zeno::Style<'_>, rubs: bool| {
        let mut mask = vec![0; out.len()];
        Mask::new(path)
            .style(style)
            .transform(Some(Transform::scale(scale, scale)))
            .size(side, side)
            .render_into(&mut mask, None);
        for (out, mask) in out.iter_mut().zip(mask) {
            let (was, by) = (u32::from(*out), u32::from(mask));
            *out = match rubs {
                true => (was * (255 - by) / 255) as u8,
                false => (was + by * (255 - was) / 255) as u8,
            };
        }
    };
    for one in drawing.steps {
        match *one {
            Step::Stroke(path) => step(path, stroke(drawing.stroke), false),
            Step::Fill(path) => step(path, all, false),
            Step::FillOdd(path) => step(path, odd, false),
            Step::Solid(path) => {
                step(path, all, false);
                step(path, stroke(drawing.stroke), false);
            }
            Step::Erase(path, width) => step(path, stroke(width), true),
            Step::EraseFill(path) => step(path, all, true),
        }
    }
    out
}

/// A list drawn longer than it is, as Android's give way past an end: the end
/// that was pulled at stays, and all else moves away from it by its distance.
/// The system does this to a finished picture, letters and all; here the
/// letters keep their shape.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stretch {
    by: f32,
    /// The end that stays, in pixels.
    from: f32,
    /// What of the list shows, in points.
    shows: Round,
}

impl Stretch {
    /// `by` as [`crate::coast::Pull::stretch`] says it, of a list at a place in
    /// pixels.
    pub fn new(by: f32, at: Rect, shows: Round) -> Self {
        let from = if by > 0.0 { at.y } else { at.bottom() };
        let by = by.abs();
        Self { by, from, shows }
    }

    fn to(&self, y: f32) -> f32 {
        y + (y - self.from) * self.by
    }

    fn within(&self, scale: f32) -> Round {
        Round {
            rect: (self.shows.rect * scale).snapped(),
            radii: self.shows.radii.map(|radius| radius * scale),
        }
    }
}

pub struct Brush {
    pub(crate) scale: f32,
    pub(crate) dark: bool,
    /// What is painted shows only in this, in pixels.
    pub(crate) clip: Round,
    pub(crate) fade: f32,
    /// What is painted breathes, in this time ([`Breath`]).
    pub(crate) breathes: Option<Time>,
    pub(crate) stretch: Option<Stretch>,
    pub(crate) layers: Vec<Layer>,
    /// What does, and how much was on its layer before it.
    breaths: Vec<(Breath, usize)>,
}

impl Brush {
    pub(crate) fn new(scale: f32, dark: bool, clip: Round) -> Self {
        Self {
            scale,
            dark,
            clip,
            fade: 1.0,
            breathes: None,
            stretch: None,
            breaths: Vec::new(),
            layers: vec![Layer::Paint(Vec::new())],
        }
    }

    fn put(&mut self, what: What) {
        let paint = Paint {
            clip: self.clip,
            what,
        };
        if !matches!(self.layers.last(), Some(Layer::Paint(_))) {
            self.layers.push(Layer::Paint(Vec::new()));
        }
        let layer = self.layers.len() - 1;
        let Some(Layer::Paint(paints)) = self.layers.last_mut() else {
            return;
        };
        match self.breathes {
            Some(over) => {
                let breath = Breath::new(layer, over, paint);
                self.breaths.push((breath, paints.len()));
            }
            None => paints.push(paint),
        }
    }

    /// What was painted. What breathes is over its layer, so where something
    /// is over it in turn, as while a sheet is open, it holds still in its
    /// own place.
    pub(crate) fn done(mut self) -> (Vec<Layer>, Vec<Breath>) {
        let mut breaths = Vec::new();
        // From the last, so that none moves the place of another.
        while let Some((breath, below)) = self.breaths.pop() {
            let Layer::Paint(paints) = &mut self.layers[breath.layer] else {
                continue;
            };
            if paints[below..].iter().any(|over| over.covers(breath.at)) {
                paints.insert(below, breath.in_place());
            } else if !breath.at.is_empty() {
                breaths.push(breath);
            }
        }
        breaths.reverse();
        (self.layers, breaths)
    }

    fn color(&self, shade: Shade) -> Rgba {
        shade.now(self.dark).faded(self.fade)
    }

    /// In pixels, its edges on whole ones.
    pub(crate) fn box_at(&self, at: Rect, radii: [f32; 4]) -> Round {
        let mut rect = at * self.scale;
        if let Some(stretch) = &self.stretch {
            let (top, bottom) = (stretch.to(rect.y), stretch.to(rect.bottom()));
            (rect.y, rect.height) = (top, bottom - top);
        }
        Round {
            rect: rect.snapped(),
            radii: radii.map(|radius| radius * self.scale),
        }
    }

    pub(crate) fn clip_at(&self, clip: Round) -> Round {
        let at = self.box_at(clip.rect, clip.radii);
        match &self.stretch {
            Some(stretch) => at.both(stretch.within(self.scale)),
            None => at,
        }
    }

    /// Paints only within this too, until what this returns is put back as
    /// the clip.
    pub(crate) fn within(&mut self, at: Rect) -> Round {
        let clip = self.clip.both(self.box_at(at, [0.0; 4]));
        std::mem::replace(&mut self.clip, clip)
    }

    /// What shows of what is painted now, in points.
    pub fn shows(&self) -> Rect {
        self.clip.rect * (1.0 / self.scale)
    }

    pub fn fill(&mut self, at: Rect, radii: [f32; 4], fill: Shade) {
        self.shape(at, radii, [fill; 2], None);
    }

    pub fn shape(
        &mut self,
        at: Rect,
        radii: [f32; 4],
        fill: [Shade; 2],
        border: Option<(f32, Shade)>,
    ) {
        let fill = fill.map(|shade| self.color(shade));
        let (width, shade) = border.unwrap_or_default();
        let border_color = self.color(shade);
        let shows = |color: Rgba| color.0[3] > 0;
        if fill.iter().any(|color| shows(*color)) || (width > 0.0 && shows(border_color)) {
            self.put(What::Shape(Shape {
                at: self.box_at(at, radii),
                fill,
                border: match width > 0.0 {
                    true => (width * self.scale).round().max(1.0),
                    false => 0.0,
                },
                border_color,
                soft: 0.0,
            }));
        }
    }

    pub fn shadow(&mut self, at: Rect, radii: [f32; 4], shadow: Shadow) {
        let color = self.color(shadow.color);
        self.put(What::Shape(Shape {
            at: self.box_at(at.moved(point(0.0, shadow.down)), radii),
            fill: [color; 2],
            border: 0.0,
            border_color: Rgba::CLEAR,
            soft: shadow.soft * self.scale,
        }));
    }

    /// Lines of words with their top left corner here, all in one ink where
    /// one is given.
    pub fn words(&mut self, at: Point, lines: &Lines, ink: Option<Shade>) {
        let shows = self.shows();
        for run in &lines.runs {
            // A paragraph may be taller than many screens.
            let (base, reach) = (at.y + run.at.y, run.size * 2.0);
            if base + reach < shows.y || base - reach > shows.bottom() {
                continue;
            }
            let start = (at + run.at) * self.scale;
            let down = self.stretch.map_or(start.y, |stretch| stretch.to(start.y));
            let start = point(start.x.round(), down.round());
            let color = self.color(ink.unwrap_or(run.color));
            let scale = self.scale;
            let glyphs = run.glyphs.iter().map(|glyph| Glyph {
                id: glyph.id,
                x: glyph.x * scale,
                y: glyph.y * scale,
            });
            let line = (run.size / 16.0).max(1.0);
            let across = |down: f32, wide: f32, tall: f32| {
                rect(at.x + run.at.x, at.y + run.at.y + down, wide, tall)
            };
            if let Some(behind) = run.behind {
                let at = across(-run.size, run.width, run.size * 1.3);
                self.fill(at, [run.size * 0.25; 4], behind);
            }
            if let Some(under) = run.under {
                let whole = across(2.0, run.lined, line);
                match run.dots {
                    false => self.fill(whole, [0.0; 4], under),
                    true => {
                        let apart = 2.0 * line;
                        let mut dot = Rect {
                            width: line,
                            ..whole
                        };
                        while dot.right() <= whole.right() + 0.5 {
                            self.fill(dot, [line / 2.0; 4], under);
                            dot.x += apart;
                        }
                    }
                }
            }
            if let Some(through) = run.through {
                self.fill(across(-run.size * 0.3, run.lined, line), [0.0; 4], through);
            }
            self.put(What::Text(Text {
                font: run.font.clone(),
                size: run.size * self.scale,
                color,
                at: start,
                glyphs: glyphs.collect(),
            }));
        }
    }

    /// A mask in a colour, or a picture as it is.
    pub fn picture(&mut self, at: Rect, radii: [f32; 4], pixels: &Arc<Pixels>, ink: Option<Shade>) {
        let tint = match ink {
            Some(shade) => self.color(shade),
            None => Rgba::WHITE.faded(self.fade),
        };
        let mut shown = self.box_at(at, radii);
        if self.stretch.is_some() {
            // It moves with what is around it and stays as sharp as it was.
            let whole = (at * self.scale).snapped();
            shown.rect.y = shown.rect.centre().y.round() - (whole.height / 2.0).round();
            shown.rect.height = whole.height;
        }
        self.put(What::Picture(Picture {
            at: shown,
            pixels: pixels.clone(),
            tint,
        }));
    }

    pub(crate) fn mark(&mut self, marks: &mut Marks, at: Rect, drawing: Drawing, ink: Shade) {
        let side = (at.width.min(at.height) * self.scale).round().max(1.0);
        let pixels = marks.draw(drawing, side as u32);
        let side = side / self.scale;
        let middle = at.centre();
        let at = rect(middle.x - side / 2.0, middle.y - side / 2.0, side, side);
        self.picture(at, [0.0; 4], &pixels, Some(ink));
    }

    pub(crate) fn page(&mut self, page: u64, at: Rect) {
        let at = self.box_at(at, [0.0; 4]).rect;
        self.layers.push(Layer::Page(PagePlace {
            page,
            at,
            clip: self.clip.both(at.into()),
        }));
    }
}

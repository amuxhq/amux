//! The screen as it froze for a report, with parts of it marked, and a drag
//! across it marking another.

use std::sync::Arc;

use app_core::Act;
use app_core::reports::{Area, FrameSize, OpenReport, ReportsAct};
use gui::brush::Brush;
use gui::color::Shade;
use gui::el::{Came, El, Filling, Kept, Stands, by_hand, layers, picture, slot, words};
use gui::geom::{Point, Rect, Size, rect, size};
use gui::layout::Shop;
use gui::paint::Pixels;
use gui::text::{Type, span};
use gui::window::accesskit::Role;
use gui::window::{Button, Input, Time};

use crate::middle;

/// A press that moves less than this marks nothing.
const LEAST_DRAG: f32 = 4.0;
pub const BADGE: f32 = 16.0;

pub fn extent(of: &FrameSize) -> Size {
    let (width, height) = match of {
        FrameSize::Cells { width, height } => (*width as f32, *height as f32),
        FrameSize::Points { width, height, .. } => (*width as f32, *height as f32),
    };
    size(width.max(1.0), height.max(1.0))
}

/// How an app draws the marks.
#[derive(Clone, Copy, Debug)]
pub struct Marks {
    pub accent: Shade,
    /// A mark's number, on the accent.
    pub number: Type,
    pub on_accent: Shade,
    /// Around the picture, and how round its corners are.
    pub line: Shade,
    pub round: f32,
}

/// The screen as it was, with each part marked under its number; dragging
/// across it marks another. `scale` is points here to one of its own.
#[track_caller]
pub fn marked<A: From<Act> + 'static>(
    open: &OpenReport,
    pixels: &Arc<Pixels>,
    scale: f32,
    look: &Marks,
) -> El<A> {
    let frame = extent(&open.size);
    let (width, height) = (frame.width * scale, frame.height * scale);
    let places: Vec<Rect> = open.marks.iter().map(|it| place(it.area, scale)).collect();
    let rounds = open.marks.iter().map(|it| {
        let round = layers([]).border(2.0, look.accent);
        if it.hidden {
            round.fill(Shade::hex(0, 0))
        } else {
            round
        }
    });
    let badges = (1..=open.marks.len()).map(|number| badge(number, look));
    let count = places.len();
    let marks = by_hand(rounds.chain(badges).collect::<Vec<_>>(), move |room| {
        for (at, place) in places.iter().enumerate() {
            room.put(at, *place);
            // At its corner, and in sight where that is the picture's.
            let [x, y] = [place.x, place.y].map(|at| (at - BADGE / 2.0).max(1.0));
            room.put(count + at, rect(x, y, BADGE, BADGE));
        }
        height
    });
    layers([
        picture(pixels.clone()).size(width, height),
        marks,
        slot(
            "marks",
            Marking {
                scale,
                frame,
                accent: look.accent,
            },
        ),
    ])
    .size(width, height)
    .round(look.round)
    .border(1.0, look.line)
    .clip()
    .role(Role::Image)
    .name("The screen as it was")
}

fn place(area: Area, scale: f32) -> Rect {
    let [x, y, width, height] =
        [area.x, area.y, area.width, area.height].map(|it| it as f32 * scale);
    rect(x, y, width, height)
}

/// The number a mark goes by.
pub fn badge<A>(number: usize, look: &Marks) -> El<A> {
    let number = span(number.to_string(), look.number, look.on_accent);
    middle(words(number))
        .size(BADGE, BADGE)
        .round(BADGE / 2.0)
        .fill(look.accent)
        .stiff()
}

/// Draws round a part of the picture under it as the pointer is dragged.
struct Marking {
    scale: f32,
    frame: Size,
    accent: Shade,
}

pub struct Dragged {
    scale: f32,
    frame: Size,
    accent: Shade,
    /// Where it began and where it is, from the picture's corner.
    drag: Option<[Point; 2]>,
    /// It moved since it was drawn.
    moved: bool,
}

impl<A: From<Act> + 'static> Filling<A> for Marking {
    type Kept = Dragged;

    fn make(&self) -> Dragged {
        Dragged {
            scale: self.scale,
            frame: self.frame,
            accent: self.accent,
            drag: None,
            moved: false,
        }
    }

    fn update(&self, kept: &mut Dragged) {
        (kept.scale, kept.frame, kept.accent) = (self.scale, self.frame, self.accent);
    }
}

impl Dragged {
    /// What was drawn round, once it is more than a press.
    fn round(&self) -> Option<Rect> {
        let [from, to] = self.drag?;
        let (wide, tall) = ((to.x - from.x).abs(), (to.y - from.y).abs());
        let far = wide.hypot(tall) >= LEAST_DRAG;
        far.then(|| rect(from.x.min(to.x), from.y.min(to.y), wide, tall))
    }

    fn at(&self, at: Point, whole: Rect) -> Point {
        let at = at - whole.at();
        Point {
            x: at.x.clamp(0.0, whole.width),
            y: at.y.clamp(0.0, whole.height),
        }
    }
}

impl<A: From<Act> + 'static> Kept<A> for Dragged {
    fn widths(&mut self, _: &mut Shop) -> (f32, f32) {
        (0.0, self.frame.width * self.scale)
    }

    fn height(&mut self, _: &mut Shop, _: f32) -> f32 {
        self.frame.height * self.scale
    }

    fn settle(&mut self, _: &mut Shop, _: Rect, _: &Stands) -> bool {
        std::mem::take(&mut self.moved)
    }

    fn paint(&mut self, _: &mut Shop, at: Rect, brush: &mut Brush) {
        if let Some(round) = self.round() {
            let fill = [self.accent.alpha(31, 31); 2];
            brush.shape(
                round.moved(at.at()),
                [0.0; 4],
                fill,
                Some((2.0, self.accent)),
            );
        }
    }

    fn input(&mut self, input: &Input, at: Rect, _: Time) -> Came<A> {
        let mut came = Came::default();
        match input {
            Input::Down(press) if press.button == Button::Main => {
                self.drag = Some([self.at(press.at, at); 2]);
            }
            Input::Moved(to) => {
                let to = self.at(*to, at);
                if let Some(drag) = &mut self.drag {
                    drag[1] = to;
                    self.moved = true;
                }
            }
            Input::Up(press) if press.button == Button::Main => {
                if let Some(round) = self.round() {
                    let own = |it: f32| f64::from(it / self.scale);
                    let area = Area {
                        x: own(round.x),
                        y: own(round.y),
                        width: own(round.width),
                        height: own(round.height),
                    };
                    came.actions
                        .push(Act::Reports(ReportsAct::Mark(area)).into());
                }
                (self.drag, self.moved) = (None, true);
            }
            _ => {}
        }
        came
    }

    fn takes_presses(&self) -> bool {
        true
    }

    fn takes_drags(&self) -> bool {
        true
    }

    fn takes_scroll(&self, _: Point) -> bool {
        false
    }

    /// The picture under it says what it is.
    fn said(&self) -> String {
        String::new()
    }
}

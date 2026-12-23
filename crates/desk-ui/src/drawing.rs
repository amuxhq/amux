//! Setup's one line drawing: this computer with an agent at work on its
//! screen; the phone arrives, links, moves away behind the relay, and folders
//! fan in. Each scene moves the parts, and the view over them, rather than
//! cutting; only live motion moves on its own, and blue is kept for what
//! passes between the two.

use app_core::setup::{SetupPairingWay, SetupScreen, SetupStepView};
use gui::brush::Brush;
use gui::color::Shade;
use gui::el::{Came, El, Filling, Kept, Stands, slot};
use gui::geom::{Point, Rect, point, rect};
use gui::layout::Shop;
use gui::sketch::{Drawn, Line, Sketch, dot, rounded};
use gui::window::{Input, Time};

use crate::Do;
use crate::theme::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scene {
    /// The computer alone, the phone's place drawn faint.
    Welcome,
    /// The phone beside it, the link between them moving.
    Pair,
    /// The link broken: the phone could not reach the computer.
    PairHelp,
    /// The link solid and checked: the agent's questions reach the phone and
    /// are answered there.
    Paired,
    /// The phone away, the link and the questions going through the relay.
    SignIn,
    /// The phone pairing through the relay, the link moving.
    PairAccount,
    /// Folders fanning in, the phone still linked.
    Repositories,
    /// The relay, with no phone paired yet.
    SignInAlone,
    /// Folders fanning in, with no phone paired.
    RepositoriesAlone,
}

impl Scene {
    pub fn of(step: &SetupStepView) -> Self {
        match &step.screen {
            SetupScreen::Welcome(_) => Self::Welcome,
            SetupScreen::PairPhone(_) if step.paired.is_some() => Self::Paired,
            SetupScreen::PairPhone(it) if it.ask.is_some() => Self::Pair,
            SetupScreen::PairPhone(it)
                if matches!(it.way, SetupPairingWay::ThroughAccount { .. }) =>
            {
                Self::PairAccount
            }
            SetupScreen::PairPhone(it) if it.way_round => Self::PairHelp,
            SetupScreen::PairPhone(_) => Self::Pair,
            SetupScreen::KeepReachable(_) if step.phone => Self::Paired,
            SetupScreen::KeepReachable(_) => Self::Welcome,
            SetupScreen::SignIn(_) if step.phone => Self::SignIn,
            SetupScreen::SignIn(_) => Self::SignInAlone,
            SetupScreen::Repositories(_) if step.phone => Self::Repositories,
            SetupScreen::Repositories(_) => Self::RepositoriesAlone,
        }
    }
}

pub fn drawing(scene: Scene) -> El<Do> {
    slot("setup drawing", Showing { scene, held: false }).grow_down()
}

/// A small one that does not move, for a list with nothing in it yet.
pub fn still_drawing(scene: Scene) -> El<Do> {
    slot("still drawing", Showing { scene, held: true }).width(220.0)
}

#[derive(Clone, Copy)]
struct Showing {
    scene: Scene,
    held: bool,
}

/// A border of dashes, around whatever it is laid over.
pub fn dashes(shade: Shade, radius: f32, wide: f32, dash: [f32; 2]) -> El<Do> {
    let dashes = Dashes {
        shade,
        radius,
        wide,
        dash,
    };
    slot("dashes", dashes).grow_down()
}

#[derive(Clone, Copy)]
struct Dashes {
    shade: Shade,
    radius: f32,
    wide: f32,
    dash: [f32; 2],
}

pub struct Dashed {
    of: Dashes,
    drawn: Drawn,
}

impl Filling<Do> for Dashes {
    type Kept = Dashed;

    fn make(&self) -> Dashed {
        Dashed {
            of: *self,
            drawn: Drawn::default(),
        }
    }

    fn update(&self, kept: &mut Dashed) {
        kept.of = *self;
    }
}

impl Kept<Do> for Dashed {
    fn widths(&mut self, _: &mut Shop) -> (f32, f32) {
        (0.0, 0.0)
    }

    fn height(&mut self, _: &mut Shop, _: f32) -> f32 {
        0.0
    }

    fn paint(&mut self, _: &mut Shop, at: Rect, brush: &mut Brush) {
        let wide = self.of.wide;
        let inside = rect(wide / 2.0, wide / 2.0, at.width - wide, at.height - wide);
        let line = Line {
            dash: Some(self.of.dash),
            ..Line::wide(wide)
        };
        let mut sketch = Sketch::default();
        sketch.stroke(rounded(inside, self.of.radius), self.of.shade, line);
        brush.sketch(at, sketch, &mut self.drawn);
    }

    fn input(&mut self, _: &Input, _: Rect, _: Time) -> Came<Do> {
        Came::default()
    }

    fn said(&self) -> String {
        String::new()
    }
}

/// Where each part is and how much of it shows, 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct State {
    /// The stretch of the drawing in view: its middle and its width.
    middle: f32,
    width: f32,
    /// The phone's top left.
    x: f32,
    y: f32,
    ghost: f32,
    link: f32,
    flowing: f32,
    broken: f32,
    paired: f32,
    relay: f32,
    relay_flowing: f32,
    folders: f32,
    /// The agent's questions go to the phone.
    asking: f32,
}

impl State {
    fn of(scene: Scene) -> Self {
        let beside = Self {
            middle: 188.0,
            width: 392.0,
            x: 298.0,
            y: 50.0,
            ..Self::default()
        };
        let away = Self {
            middle: 226.0,
            width: 468.0,
            x: 374.0,
            y: 56.0,
            ..Self::default()
        };
        let linked = Self {
            link: 1.0,
            paired: 1.0,
            asking: 1.0,
            ..beside
        };
        match scene {
            Scene::Welcome => Self {
                ghost: 1.0,
                ..beside
            },
            Scene::Pair => Self {
                link: 1.0,
                flowing: 1.0,
                ..beside
            },
            Scene::PairHelp => Self {
                broken: 1.0,
                ..beside
            },
            Scene::Paired => linked,
            Scene::SignIn => Self {
                relay: 1.0,
                asking: 1.0,
                ..away
            },
            Scene::PairAccount => Self {
                relay: 1.0,
                relay_flowing: 1.0,
                ..away
            },
            Scene::Repositories => Self {
                middle: 130.0,
                width: 510.0,
                folders: 1.0,
                ..linked
            },
            Scene::SignInAlone => Self {
                relay: 1.0,
                ghost: 1.0,
                ..away
            },
            Scene::RepositoriesAlone => Self {
                middle: 130.0,
                width: 510.0,
                folders: 1.0,
                ghost: 1.0,
                ..beside
            },
        }
    }

    fn towards(self, to: Self, by: f32) -> Self {
        let m = |a: f32, b: f32| a + (b - a) * by;
        Self {
            middle: m(self.middle, to.middle),
            width: m(self.width, to.width),
            x: m(self.x, to.x),
            y: m(self.y, to.y),
            ghost: m(self.ghost, to.ghost),
            link: m(self.link, to.link),
            flowing: m(self.flowing, to.flowing),
            broken: m(self.broken, to.broken),
            paired: m(self.paired, to.paired),
            relay: m(self.relay, to.relay),
            relay_flowing: m(self.relay_flowing, to.relay_flowing),
            folders: m(self.folders, to.folders),
            asking: m(self.asking, to.asking),
        }
    }
}

/// How long a change of scene takes.
const CHANGE: f32 = 0.7;

#[derive(Default)]
pub struct Picture {
    held: bool,
    scene: Option<Scene>,
    state: State,
    /// What the scene is changing from, and since when.
    from: Option<(State, Option<Time>)>,
    /// When it was first shown.
    born: Option<Time>,
    sketch: Sketch,
    drawn: Drawn,
    still: bool,
}

impl Filling<Do> for Showing {
    type Kept = Picture;

    fn make(&self) -> Picture {
        Picture {
            held: self.held,
            scene: Some(self.scene),
            state: State::of(self.scene),
            ..Picture::default()
        }
    }

    fn update(&self, kept: &mut Picture) {
        if kept.scene != Some(self.scene) {
            kept.scene = Some(self.scene);
            kept.from = Some((kept.state, None));
        }
    }
}

impl Kept<Do> for Picture {
    fn widths(&mut self, _: &mut Shop) -> (f32, f32) {
        (0.0, 0.0)
    }

    fn height(&mut self, _: &mut Shop, width: f32) -> f32 {
        width / 2.0
    }

    fn settle(&mut self, _: &mut Shop, at: Rect, stands: &Stands) -> bool {
        self.still = stands.still || self.held;
        let born = *self.born.get_or_insert(stands.now);
        let to = State::of(self.scene.unwrap_or(Scene::Welcome));
        self.state = to;
        if let Some((from, since)) = &mut self.from {
            let since = *since.get_or_insert(stands.now);
            let gone = stands.now.saturating_sub(since).as_secs_f32() / CHANGE;
            if self.still || gone >= 1.0 {
                self.from = None;
            } else {
                self.state = from.towards(to, settling(gone));
            }
        }
        // It begins with the feed full, which is also where it is held.
        let time = match self.still {
            true => held(),
            false => held() + stands.now.saturating_sub(born).as_secs_f32(),
        };
        let sketch = picture(self.state, time, at);
        let changed = sketch != self.sketch;
        self.sketch = sketch;
        changed
    }

    fn wakes(&self, now: Time) -> Option<Time> {
        (!self.still).then_some(now)
    }

    fn paint(&mut self, _: &mut Shop, at: Rect, brush: &mut Brush) {
        brush.sketch(at, self.sketch.clone(), &mut self.drawn);
    }

    fn input(&mut self, _: &Input, _: Rect, _: Time) -> Came<Do> {
        Came::default()
    }

    fn said(&self) -> String {
        String::new()
    }
}

/// A change's ease, quick to start and long to settle: the cubic curve
/// through (0.2, 0.8) and (0.2, 1).
fn settling(progress: f32) -> f32 {
    let along = |t: f32, a: f32, b: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..20 {
        let t = (low + high) / 2.0;
        match along(t, 0.2, 0.2) < progress {
            true => low = t,
            false => high = t,
        }
    }
    along((low + high) / 2.0, 0.8, 1.0)
}

/// Quick to start and slow to settle, as the app's own motion is.
fn ease(progress: f32) -> f32 {
    let left = 1.0 - progress.clamp(0.0, 1.0);
    1.0 - left * left * left
}

/// Slow at both ends: something making its way along a path.
fn glide(progress: f32) -> f32 {
    let p = progress.clamp(0.0, 1.0);
    match p < 0.5 {
        true => 2.0 * p * p,
        false => 1.0 - (-2.0 * p + 2.0).powi(2) / 2.0,
    }
}

// What the computer's screen shows: an agent at work, the way a chat draws
// one. A prompt, steps landing one by one under a dot that is always on the
// newest, a short reply, a pause, and the next prompt as the feed scrolls on.
// Now and then a step waits on the person: where a phone is linked the
// question goes there and its answer comes back. All of it is read from the
// time alone, so the loop keeps nothing and any moment of it can be drawn.

#[derive(Clone, Copy)]
enum Glyph {
    Read,
    Search,
    Edit,
    Run,
}

#[derive(Clone, Copy)]
enum Entry {
    Prompt(f32),
    Step(Glyph, f32),
    /// A step that waits on the person.
    Asks(f32),
    Reply(f32),
}

impl Entry {
    /// How far the feed moves on for it; a prompt keeps its distance from the
    /// reply above it.
    fn height(self) -> f32 {
        match self {
            Self::Prompt(_) => 26.0,
            Self::Step(..) | Self::Asks(_) => 12.0,
            Self::Reply(_) => 7.0,
        }
    }
}

// The legs of a question's round trip, in seconds from its step.
const LEAVES: f32 = 0.45;
const ARRIVES: f32 = 1.2;
const TAPPED: f32 = 2.0;
const ANSWERED: f32 = 2.5;
const RETURNS: f32 = 3.25;

/// Each entry and how long it is the newest.
const SCRIPT: [(Entry, f32); 24] = {
    use Entry::{Asks, Prompt, Reply, Step};
    use Glyph::{Edit, Read, Run, Search};
    [
        (Prompt(70.0), 0.7),
        (Step(Read, 74.0), 0.8),
        (Step(Search, 98.0), 0.7),
        (Asks(58.0), 0.7 + RETURNS),
        (Step(Edit, 88.0), 0.95),
        (Reply(140.0), 0.26),
        (Reply(118.0), 0.26),
        (Reply(64.0), 1.96),
        (Prompt(54.0), 0.7),
        (Step(Search, 66.0), 0.75),
        (Step(Read, 102.0), 0.9),
        (Step(Edit, 80.0), 0.7),
        (Asks(94.0), 0.8 + RETURNS),
        (Step(Edit, 52.0), 0.85),
        (Reply(132.0), 0.26),
        (Reply(96.0), 1.96),
        (Prompt(86.0), 0.7),
        (Step(Read, 90.0), 0.7),
        (Step(Read, 62.0), 0.85),
        (Step(Edit, 100.0), 0.75),
        (Step(Run, 72.0), 0.95),
        (Reply(146.0), 0.26),
        (Reply(124.0), 0.26),
        (Reply(48.0), 1.96),
    ]
};

/// Each entry with when it lands, how far down the run that is, and how long
/// it is the newest.
fn run() -> impl Iterator<Item = (Entry, f32, f32, f32)> {
    SCRIPT
        .into_iter()
        .scan((0.0, 0.0), |(at, y), (entry, lasts)| {
            let placed = (entry, *at, *y, lasts);
            (*at, *y) = (*at + lasts, *y + entry.height());
            Some(placed)
        })
}

fn period() -> f32 {
    SCRIPT.into_iter().map(|(_, lasts)| lasts).sum()
}

/// Mid-way down the second prompt's steps.
fn held() -> f32 {
    run().nth(11).map_or(0.0, |(_, at, ..)| at + 0.6)
}

/// The seconds into the question under way, if one is.
fn question(time: f32) -> Option<f32> {
    let now = time.rem_euclid(period());
    run()
        .filter(|(entry, ..)| matches!(entry, Entry::Asks(_)))
        .map(|(_, at, ..)| now - at)
        .find(|since| (0.0..RETURNS).contains(since))
}

/// Where the question is on its way to the phone, or its answer on the way
/// back: 0 at the computer, 1 at the phone.
fn on_its_way(time: f32) -> Option<f32> {
    let since = question(time)?;
    if (LEAVES..ARRIVES).contains(&since) {
        Some(glide((since - LEAVES) / (ARRIVES - LEAVES)))
    } else if (ANSWERED..RETURNS).contains(&since) {
        Some(1.0 - glide((since - ANSWERED) / (RETURNS - ANSWERED)))
    } else {
        None
    }
}

#[derive(Clone, Copy)]
struct Curve([(f32, f32); 4]);

/// From the computer to the phone beside it.
const DIRECT: Curve = Curve([
    (234.0, 110.0),
    (256.0, 110.0),
    (274.0, 112.0),
    (296.0, 112.0),
]);
/// From the computer up to the relay, and from there to the phone.
const TO_RELAY: Curve = Curve([(234.0, 86.0), (256.0, 50.0), (268.0, 32.0), (290.0, 32.0)]);
const FROM_RELAY: Curve = Curve([(322.0, 32.0), (350.0, 32.0), (370.0, 48.0), (386.0, 70.0)]);

fn mix(a: (f32, f32), b: (f32, f32), t: f32) -> (f32, f32) {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

impl Curve {
    /// What comes before `t` of it and what comes after.
    fn split(self, t: f32) -> (Self, Self) {
        let [a, b, c, d] = self.0;
        let (ab, bc, cd) = (mix(a, b, t), mix(b, c, t), mix(c, d, t));
        let (abc, bcd) = (mix(ab, bc, t), mix(bc, cd, t));
        let middle = mix(abc, bcd, t);
        (Self([a, ab, abc, middle]), Self([middle, bcd, cd, d]))
    }
}

/// Draws in the drawing's own coordinates onto a sketch of the box it is
/// shown in.
struct Pen {
    sketch: Sketch,
    scale: f32,
    origin: Point,
    /// A turn about a place in the drawing, for what is drawn now: its
    /// cosine, its sine and the place.
    turned: (f32, f32, f32, f32),
}

const UNTURNED: (f32, f32, f32, f32) = (1.0, 0.0, 0.0, 0.0);

impl Pen {
    fn at(&self, (x, y): (f32, f32)) -> Point {
        let (cos, sin, left, top) = self.turned;
        let (x, y) = (left + x * cos - y * sin, top + x * sin + y * cos);
        self.origin + point(x, y) * self.scale
    }

    /// A path through `steps`: a letter as in SVG, and the places it takes.
    fn path(&self, steps: &[(char, &[(f32, f32)])]) -> String {
        let mut path = String::new();
        for (letter, places) in steps {
            path.push(*letter);
            for place in *places {
                let at = self.at(*place);
                path.push_str(&format!("{:.2} {:.2} ", at.x, at.y));
            }
        }
        path
    }

    fn curve(&self, curve: Curve) -> String {
        let [a, b, c, d] = curve.0;
        self.path(&[('M', &[a]), ('C', &[b, c, d])])
    }

    fn line(&self, from: (f32, f32), to: (f32, f32)) -> String {
        self.path(&[('M', &[from]), ('L', &[to])])
    }

    fn rounded(&self, x: f32, y: f32, width: f32, height: f32, radius: f32) -> String {
        let at = self.at((x, y));
        let (width, height) = (width * self.scale, height * self.scale);
        rounded(rect(at.x, at.y, width, height), radius * self.scale)
    }

    fn bar(&self, x: f32, y: f32, width: f32, height: f32) -> String {
        let width = width.max(0.0);
        self.rounded(x, y, width, height, (height / 2.0).min(width / 2.0))
    }

    fn dot(&self, middle: (f32, f32), radius: f32) -> String {
        dot(self.at(middle), radius * self.scale)
    }

    fn fill(&mut self, path: String, shade: Shade, alpha: f32) {
        if alpha > 0.0 {
            self.sketch.fill(path, shade.faded(alpha.min(1.0)));
        }
    }

    fn stroke(&mut self, path: String, shade: Shade, alpha: f32, line: Line) {
        if alpha > 0.0 {
            let line = Line {
                wide: line.wide * self.scale,
                dash: line.dash.map(|dash| dash.map(|it| it * self.scale)),
                phase: line.phase * self.scale,
            };
            self.sketch.stroke(path, shade.faded(alpha.min(1.0)), line);
        }
    }
}

const LINE_WIDE: Line = Line::wide(1.6);

fn dashed(drawn: f32, left: f32) -> Line {
    Line {
        dash: Some([drawn, left]),
        ..LINE_WIDE
    }
}

/// The dash a link moving along has, its phase running with time.
fn flow(time: f32) -> Line {
    Line {
        phase: -18.0 * (time.rem_euclid(1.1) / 1.1),
        ..dashed(2.0, 7.0)
    }
}

/// The whole of it in a box of this size: as large as fits twice as wide as
/// it is tall, in the middle.
fn picture(state: State, time: f32, at: Rect) -> Sketch {
    let wide = at.width.min(at.height * 2.0);
    let scale = wide / state.width;
    let middle = point(at.width / 2.0, at.height / 2.0);
    let mut pen = Pen {
        sketch: Sketch::default(),
        scale,
        origin: middle + point(-state.middle, -89.0) * scale,
        turned: UNTURNED,
    };
    if wide > 0.0 {
        folders(&mut pen, state, time);
        link(&mut pen, state, time);
        relay(&mut pen, state, time);
        computer(&mut pen, state, time);
        phone(&mut pen, state, time);
    }
    pen.sketch
}

fn folders(pen: &mut Pen, state: State, time: f32) {
    let alpha = state.folders;
    if alpha <= 0.0 {
        return;
    }
    let slid = (1.0 - state.folders) * 40.0;
    for (x, y, turn) in [
        (-104.0, 42.0, -8.0_f32),
        (-62.0, 80.0, 4.0),
        (-104.0, 118.0, -3.0),
    ] {
        let (sin, cos) = turn.to_radians().sin_cos();
        pen.turned = (cos, sin, x + slid, y);
        let shape = pen.path(&[
            ('M', &[(0.0, 4.0)]),
            ('Q', &[(0.0, 0.0), (4.0, 0.0)]),
            ('L', &[(15.0, 0.0), (19.0, 5.0), (38.0, 5.0)]),
            ('Q', &[(42.0, 5.0), (42.0, 9.0)]),
            ('L', &[(42.0, 27.0)]),
            ('Q', &[(42.0, 31.0), (38.0, 31.0)]),
            ('L', &[(4.0, 31.0)]),
            ('Q', &[(0.0, 31.0), (0.0, 27.0)]),
            ('Z', &[]),
        ]);
        pen.fill(shape.clone(), CONTENT, alpha);
        pen.stroke(shape, SECONDARY, alpha, LINE_WIDE);
        let label = pen.line((8.0, 18.0), (22.0, 18.0));
        pen.stroke(label, SECONDARY, alpha * 0.6, LINE_WIDE);
    }
    pen.turned = (1.0, 0.0, slid, 0.0);
    for curve in [
        Curve([(-56.0, 54.0), (-20.0, 54.0), (-4.0, 78.0), (24.0, 82.0)]),
        Curve([(-13.0, 96.0), (0.0, 95.0), (10.0, 93.0), (24.0, 93.0)]),
        Curve([(-56.0, 132.0), (-20.0, 132.0), (-4.0, 108.0), (24.0, 104.0)]),
    ] {
        let path = pen.curve(curve);
        pen.stroke(path, SECONDARY, alpha * 0.7, flow(time));
    }
    pen.turned = UNTURNED;
}

/// The question or its answer, `along` the curves, 0 to 1.
fn traveller(pen: &mut Pen, alpha: f32, time: f32, curves: &[Curve]) {
    let Some(along) = on_its_way(time) else {
        return;
    };
    let legs = along * curves.len() as f32;
    let leg = (legs as usize).min(curves.len() - 1);
    let within = (legs - leg as f32).clamp(0.001, 1.0);
    let [.., at] = curves[leg].split(within).0.0;
    let path = pen.dot(at, 4.0);
    pen.fill(path, ACCENT, alpha);
}

fn link(pen: &mut Pen, state: State, time: f32) {
    if state.link > 0.0 {
        let path = pen.curve(DIRECT);
        if state.flowing > 0.5 {
            pen.stroke(path, ACCENT, state.link, flow(time));
        } else {
            pen.stroke(path, SECONDARY, state.link, LINE_WIDE);
            traveller(pen, state.link * state.asking, time, &[DIRECT]);
        }
    }
    if state.broken > 0.0 {
        for half in [DIRECT.split(0.3).0, DIRECT.split(0.7).1] {
            let path = pen.curve(half);
            pen.stroke(path, SECONDARY, state.broken, dashed(2.0, 6.0));
        }
        for (from, to) in [
            ((260.0, 105.0), (270.0, 117.0)),
            ((270.0, 105.0), (260.0, 117.0)),
        ] {
            let path = pen.line(from, to);
            pen.stroke(path, SECONDARY, state.broken * 0.7, LINE_WIDE);
        }
    }
    if state.paired > 0.0 {
        let disc = pen.dot((265.0, 111.0), 9.0);
        pen.fill(disc, TEXT, state.paired);
        // The check is drawn on as the pairing arrives.
        let (from, turn, to) = ((260.9, 111.3), (263.7, 114.1), (269.2, 108.2));
        let length = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0).hypot(b.1 - a.1);
        let (first, second) = (length(from, turn), length(turn, to));
        let gone = state.paired.clamp(0.0, 1.0) * (first + second);
        let check = if gone <= first {
            pen.line(from, mix(from, turn, gone / first))
        } else {
            let end = mix(turn, to, (gone - first) / second);
            pen.path(&[('M', &[from]), ('L', &[turn, end])])
        };
        pen.stroke(check, CONTENT, state.paired, Line::wide(1.9));
    }
}

/// The relay, up and between.
fn relay(pen: &mut Pen, state: State, time: f32) {
    let alpha = state.relay;
    if alpha <= 0.0 {
        return;
    }
    for curve in [TO_RELAY, FROM_RELAY] {
        let path = pen.curve(curve);
        if state.relay_flowing > 0.5 {
            pen.stroke(path, ACCENT, alpha, flow(time));
        } else {
            pen.stroke(path, SECONDARY, alpha, dashed(2.0, 6.0));
        }
    }
    // Behind the padlock as it passes: the relay carries it sealed.
    traveller(pen, alpha * state.asking, time, &[TO_RELAY, FROM_RELAY]);
    let node = pen.dot((306.0, 32.0), 15.0);
    pen.fill(node.clone(), CONTENT, alpha);
    pen.stroke(node, SECONDARY, alpha, LINE_WIDE);
    let shackle = pen.path(&[
        ('M', &[(301.7, 31.0)]),
        ('L', &[(301.7, 27.6)]),
        ('C', &[(301.7, 25.23), (303.63, 23.3), (306.0, 23.3)]),
        ('C', &[(308.37, 23.3), (310.3, 25.23), (310.3, 27.6)]),
        ('L', &[(310.3, 31.0)]),
    ]);
    pen.stroke(shackle, SECONDARY, alpha, LINE_WIDE);
    let body = pen.rounded(299.0, 31.0, 14.0, 10.0, 2.4);
    pen.stroke(body, SECONDARY, alpha, LINE_WIDE);
    let hole = pen.dot((306.0, 36.0), 1.4);
    pen.fill(hole, SECONDARY, alpha);
}

fn computer(pen: &mut Pen, state: State, time: f32) {
    let lid = pen.rounded(30.0, 26.0, 202.0, 130.0, 12.0);
    pen.fill(lid.clone(), CONTENT, 1.0);
    pen.stroke(lid, SECONDARY, 1.0, LINE_WIDE);
    let screen = pen.rounded(40.0, 36.0, 182.0, 110.0, 5.0);
    pen.stroke(screen, SECONDARY, 0.3, LINE_WIDE);

    let inside = pen.rounded(42.0, 38.0, 178.0, 106.0, 4.0);
    let whole = std::mem::take(&mut pen.sketch);
    feed(pen, state, time);
    let fed = std::mem::replace(&mut pen.sketch, whole);
    pen.sketch.within(inside, |sketch| *sketch = fed);

    let base = pen.path(&[
        ('M', &[(14.0, 162.0)]),
        ('L', &[(248.0, 162.0)]),
        ('Q', &[(248.0, 169.0), (241.0, 169.0)]),
        ('L', &[(21.0, 169.0)]),
        ('Q', &[(14.0, 169.0), (14.0, 162.0)]),
        ('Z', &[]),
    ]);
    pen.fill(base.clone(), CONTENT, 1.0);
    pen.stroke(base, SECONDARY, 1.0, LINE_WIDE);
    let hinge = pen.line((118.0, 162.0), (144.0, 162.0));
    pen.stroke(hinge, SECONDARY, 0.6, LINE_WIDE);
}

/// The run's entries as they stand at `time`, the last run's above them.
fn feed(pen: &mut Pen, state: State, time: f32) {
    let period = period();
    let now = time.rem_euclid(period);
    // How far the feed has come, each entry easing its own height in.
    let come: f32 = run()
        .map(|(entry, at, ..)| entry.height() * ease((now - at) / 0.45))
        .sum();
    let height: f32 = SCRIPT.into_iter().map(|(entry, _)| entry.height()).sum();
    for (ago, above) in [(period, -height), (0.0, 0.0)] {
        for (entry, at, y, lasts) in run() {
            let since = now + ago - at;
            let y = y + above - come;
            if since < 0.0 || y < -130.0 {
                continue;
            }
            let top = y + 139.0;
            let alpha = ((top - 38.0) / 9.0).clamp(0.0, 1.0);
            if alpha > 0.0 {
                entry_drawn(pen, entry, since, lasts, top, alpha, state.asking, time);
            }
        }
    }
}

/// One thing the agent's feed holds, `since` it landed.
#[allow(clippy::too_many_arguments)]
fn entry_drawn(
    pen: &mut Pen,
    entry: Entry,
    since: f32,
    lasts: f32,
    y: f32,
    alpha: f32,
    asking: f32,
    time: f32,
) {
    let grown = ease(since / 0.5);
    let (glyph, width, asks) = match entry {
        Entry::Prompt(width) => {
            let path = pen.rounded(212.0 - width, y + 8.0, width, 11.0, 5.5);
            pen.fill(path, SECONDARY, alpha * 0.22 * ease(since / 0.35));
            return;
        }
        Entry::Reply(width) => {
            let path = pen.bar(50.0, y, width * grown, 3.4);
            pen.fill(path, SECONDARY, alpha * 0.75);
            return;
        }
        Entry::Step(glyph, width) => (glyph, width, false),
        Entry::Asks(width) => (Glyph::Run, width, true),
    };
    let middle = (55.0, y + 4.0);
    let path = pen.bar(63.0, y + 2.4, width * grown, 3.2);
    pen.fill(path, SECONDARY, alpha * 0.5);
    let mark = alpha * ease((since - lasts) / 0.35);
    if mark > 0.0 {
        glyph_drawn(pen, glyph, middle, mark);
    }
    if since >= lasts {
        return;
    }
    let pulse = 0.675 + 0.325 * (time / 1.2 * std::f32::consts::TAU).cos();
    let waiting = if asks && since < RETURNS { asking } else { 0.0 };
    let working = pen.dot(middle, 2.6);
    pen.fill(working, SECONDARY, alpha * (1.0 - waiting) * pulse);
    let asked = pen.dot(middle, 2.6 + 0.8 * ease(since / 0.3));
    pen.fill(asked, ACCENT, alpha * waiting);
}

fn glyph_drawn(pen: &mut Pen, glyph: Glyph, (x, y): (f32, f32), alpha: f32) {
    let to = |dx: f32, dy: f32| (x + dx, y + dy);
    let path = match glyph {
        Glyph::Read => pen.path(&[
            ('M', &[to(-3.0, -3.5)]),
            (
                'L',
                &[to(1.0, -3.5), to(3.0, -1.5), to(3.0, 3.5), to(-3.0, 3.5)],
            ),
            ('Z', &[]),
        ]),
        Glyph::Search => pen.dot(to(-0.6, -0.6), 2.6) + &pen.line(to(1.4, 1.4), to(3.4, 3.4)),
        Glyph::Edit => pen.path(&[
            ('M', &[to(-3.0, 3.0)]),
            (
                'L',
                &[to(-2.4, 0.8), to(1.2, -2.8), to(2.8, -1.2), to(-0.8, 2.4)],
            ),
            ('Z', &[]),
        ]),
        Glyph::Run => pen.path(&[
            ('M', &[to(-3.0, -2.5)]),
            ('L', &[to(-0.5, 0.0), to(-3.0, 2.5)]),
            ('M', &[to(0.5, 3.0)]),
            ('L', &[to(3.5, 3.0)]),
        ]),
    };
    pen.stroke(path, SECONDARY, alpha, Line::wide(1.1));
}

fn phone(pen: &mut Pen, state: State, time: f32) {
    let (left, top) = (state.x, state.y);
    let at = |x: f32, y: f32| (left + x, top + y);
    let body = pen.rounded(left, top, 64.0, 118.0, 14.0);
    let solid = 1.0 - state.ghost;
    if solid > 0.0 {
        pen.fill(body.clone(), CONTENT, solid);
        pen.stroke(body.clone(), SECONDARY, solid, LINE_WIDE);
        let notch = pen.bar(left + 22.0, top + 6.0, 20.0, 4.5);
        pen.fill(notch, SECONDARY, solid * 0.7);
        for (y, width, opacity) in [(22.0, 46.0, 0.16), (35.0, 46.0, 0.16), (48.0, 30.0, 0.1)] {
            let row = pen.rounded(left + 9.0, top + y, width, 9.0, 3.0);
            pen.fill(row, SECONDARY, solid * opacity);
        }
        asked_on_phone(pen, state, time, solid, at);
    }
    pen.stroke(body, QUATERNARY, state.ghost, dashed(3.0, 5.0));
}

/// The agent's question on the phone, and the tap that answers it.
fn asked_on_phone(
    pen: &mut Pen,
    state: State,
    time: f32,
    alpha: f32,
    at: impl Fn(f32, f32) -> (f32, f32),
) {
    let Some(since) = question(time).filter(|since| *since >= ARRIVES) else {
        return;
    };
    let up = ease((since - ARRIVES) / 0.35) - ease((since - ANSWERED) / 0.25);
    let alpha = alpha * up.min(state.asking);
    if alpha <= 0.0 {
        return;
    }
    let sunk = 6.0 * (1.0 - up);
    let at = |x: f32, y: f32| at(x, y + sunk);
    let bar = |pen: &Pen, x: f32, y: f32, width: f32, height: f32| {
        let (x, y) = at(x, y);
        pen.bar(x, y, width, height)
    };
    let (x, y) = at(7.0, 62.0);
    let sheet = pen.rounded(x, y, 50.0, 47.0, 8.0);
    pen.fill(sheet.clone(), CONTENT, alpha);
    pen.stroke(sheet, SECONDARY, alpha * 0.35, Line::wide(1.0));
    let badge = pen.dot(at(16.0, 72.0), 4.4);
    pen.fill(badge, ACCENT, alpha);
    let stem = bar(pen, 15.35, 69.4, 1.3, 3.4);
    pen.fill(stem, CONTENT, alpha);
    let point = pen.dot(at(16.0, 74.3), 0.8);
    pen.fill(point, CONTENT, alpha);
    let said = bar(pen, 24.0, 70.2, 26.0, 3.6);
    pen.fill(said, SECONDARY, alpha * 0.6);
    let yes = bar(pen, 12.0, 83.0, 40.0, 9.0);
    pen.fill(yes, TEXT, alpha);
    let no = bar(pen, 12.0, 95.0, 40.0, 8.0);
    pen.fill(no, SECONDARY, alpha * 0.18);
    let tap = (since - TAPPED) / 0.4;
    if (0.0..1.0).contains(&tap) {
        let ring = pen.dot(at(32.0, 87.5), 4.0 + 8.0 * ease(tap));
        pen.stroke(ring, ACCENT, alpha * (1.0 - tap), Line::wide(1.4));
    }
}

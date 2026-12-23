//! A made-up screen for the window to hold: a title row, a button, a field,
//! something that scrolls, a dot that breathes, and a web page with a card
//! over part of it. It is laid out by hand and keeps what it was told.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gui::color::Shade;
use gui::geom::{Point, Rect, Round, point, rect, size};
use gui::paint::{Frame, Layer, PagePlace, Paint, Rgba, Shape, Text, What};
use gui::text::{Cut, Fonts, Lines, Paragraph, Type, span};
use gui::window::accesskit::{self, Action, Node, NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use gui::window::{
    Around, Content, Cursor, Edit, FieldNow, Input, Key, Keyboard, MenuItem, Modifiers, Selection,
    Shortcut, Time, Typing, Under, Wants,
};

pub const TITLE_ROW: f32 = 48.0;
/// In points.
pub const BUTTON: Rect = rect(24.0, 72.0, 120.0, 32.0);
pub const FIELD: Rect = rect(24.0, 120.0, 360.0, 36.0);
pub const PAGE: Rect = rect(24.0, 180.0, 360.0, 240.0);
pub const CARD: Rect = rect(204.0, 300.0, 240.0, 80.0);
const DOT: Rect = rect(160.0, 82.0, 12.0, 12.0);

pub const PANEL: Shade = Shade::hex(0xFCFCFC, 0x101010);
pub const GROUND: Shade = Shade::hex(0xF0F0F1, 0x2A2A2C);
pub const ACCENT: Shade = Shade::hex(0x2563EB, 0x3E7BEE);
const INK: Shade = Shade::hex(0x18181B, 0xF5F5F5);
const LINE: Shade = Shade::hex(0x000000, 0xFFFFFF).alpha(20, 26);

pub const COPY: u32 = 7;
pub const PRESS: u32 = 8;

pub struct Sample {
    fonts: RefCell<Fonts>,
    /// Words as they were last set, at a width.
    set: RefCell<HashMap<(String, u32), Lines>>,
    around: Cell<Option<Around>>,
    frame: RefCell<Option<Rc<Frame>>>,
    wants: RefCell<Wants>,
    pub told: RefCell<Vec<Input>>,
    pub drawn: Cell<u32>,
    pub presses: Cell<u32>,
    pub breathing: Cell<bool>,
    pub page: Cell<Option<u64>>,
    pub scrolled: Cell<f32>,
    pub field: Rc<Field>,
}

impl Sample {
    pub fn new() -> Rc<Self> {
        let item = |number, name: &str, key: char, edit| MenuItem::Item {
            number,
            name: name.into(),
            off: None,
            ticked: false,
            shortcut: Some(Shortcut {
                key: Key::Char(key),
                modifiers: Modifiers {
                    command: true,
                    ..Modifiers::default()
                },
            }),
            edit,
        };
        let menus = vec![
            MenuItem::Under {
                name: "Edit".into(),
                items: vec![item(COPY, "Copy", 'c', Some(Edit::Copy))],
            },
            // Named like the app, so its items join the app's own menu.
            MenuItem::Under {
                name: "Sample".into(),
                items: vec![item(PRESS, "Press", 'p', None)],
            },
        ];
        Rc::new(Self {
            fonts: RefCell::new(Fonts::new()),
            set: RefCell::default(),
            around: Cell::new(None),
            frame: RefCell::default(),
            wants: RefCell::new(Wants {
                title: "Sample".into(),
                menus: Rc::new(menus),
                least: size(400.0, 300.0),
                ..Wants::default()
            }),
            told: RefCell::default(),
            drawn: Cell::new(0),
            presses: Cell::new(0),
            breathing: Cell::new(false),
            page: Cell::new(None),
            scrolled: Cell::new(0.0),
            field: Rc::new(Field::default()),
        })
    }

    /// Something changed, whoever changed it.
    pub fn moved(&self) {
        self.frame.replace(None);
    }

    pub fn last(&self) -> Option<Rc<Frame>> {
        self.frame.borrow().clone()
    }

    pub fn around_now(&self) -> Around {
        self.around
            .get()
            .expect("a window tells how it stands first")
    }

    fn scale(&self) -> f32 {
        self.around.get().map_or(2.0, |it| it.scale)
    }

    fn give_keys(&self, to: Keyboard) {
        self.wants.borrow_mut().keyboard = to;
    }

    fn draw(&self, now: Time) -> Frame {
        let around = self.around_now();
        let (scale, dark) = (around.scale, around.dark);
        let (width, height) = (around.width as f32, around.height as f32);
        let whole = Round::from(rect(0.0, 0.0, width, height));
        let mut under = Vec::new();
        let paint = |to: &mut Vec<Paint>, clip: Round, what| to.push(Paint { clip, what });
        let shape = |at: Rect, radius: f32, fill: Shade, border: f32, soft: f32| {
            What::Shape(Shape {
                at: Round {
                    rect: at * scale,
                    radii: [radius * scale; 4],
                },
                fill: [fill.now(dark); 2],
                border: border * scale,
                border_color: LINE.now(dark),
                soft: soft * scale,
            })
        };
        let panel = rect(
            6.0,
            TITLE_ROW,
            width / scale - 12.0,
            height / scale - TITLE_ROW - 6.0,
        );
        paint(&mut under, whole, shape(panel, 10.0, PANEL, 1.0, 0.0));
        paint(&mut under, whole, shape(BUTTON, 6.0, ACCENT, 0.0, 0.0));
        paint(&mut under, whole, shape(FIELD, 8.0, GROUND, 1.0, 0.0));
        if self.breathing.get() {
            let breath = (now.as_secs_f32() * 3.0).sin() * 0.5 + 0.5;
            paint(
                &mut under,
                whole,
                shape(DOT, 6.0, ACCENT.faded(breath), 0.0, 0.0),
            );
        }
        let words =
            |to: &mut Vec<Paint>, clip: Rect, at: Point, said: &str, set: Type, ink: Shade| {
                let room = clip.right() - at.x;
                let mut kept = self.set.borrow_mut();
                let lines = kept
                    .entry((said.to_owned(), room as u32))
                    .or_insert_with(|| {
                        let mut fonts = self.fonts.borrow_mut();
                        let mut shaped = fonts.shape(Paragraph {
                            spans: vec![span(said.to_owned(), set, ink)],
                            lines: None,
                            cut: Cut::End,
                            leading: 0.0,
                        });
                        fonts.lines(&mut shaped, room)
                    });
                for run in &lines.runs {
                    let start = (at + run.at) * scale;
                    let glyphs: Vec<_> = run
                        .glyphs
                        .iter()
                        .map(|glyph| gui::paint::Glyph {
                            id: glyph.id,
                            x: glyph.x * scale,
                            y: glyph.y * scale,
                        })
                        .collect();
                    to.push(Paint {
                        clip: (clip * scale).into(),
                        what: What::Text(Text {
                            font: run.font.clone(),
                            size: run.size * scale,
                            color: run.color.now(dark),
                            at: point(start.x, start.y.round()),
                            glyphs: Arc::from(glyphs),
                        }),
                    });
                }
            };
        let left = around.buttons[0] / scale;
        let title = rect(0.0, 0.0, width / scale, TITLE_ROW);
        let set = Type::words(13.0);
        words(
            &mut under,
            title,
            point(left + 8.0, 16.0),
            "A window drawn by Rust",
            set.weight(500),
            INK,
        );
        let white = Shade::hex(0xFFFFFF, 0xFFFFFF);
        let pressed = format!("Pressed {}", self.presses.get());
        words(
            &mut under,
            BUTTON,
            point(BUTTON.x + 12.0, BUTTON.y + 8.0),
            &pressed,
            set,
            white,
        );
        let typed = self.field.all();
        words(
            &mut under,
            FIELD,
            point(FIELD.x + 10.0, FIELD.y + 10.0),
            &typed,
            set,
            INK,
        );
        let list = rect(
            400.0,
            TITLE_ROW + 1.0,
            (width / scale - 412.0).max(0.0),
            height / scale - TITLE_ROW - 8.0,
        );
        let lines: String = (0..60)
            .map(|at| format!("Line {at} fi != -> (quoted)\n"))
            .collect();
        words(
            &mut under,
            list,
            point(list.x, list.y + 16.0 + self.scrolled.get() / scale),
            &lines,
            Type::words(13.0),
            INK,
        );

        let mut layers = vec![Layer::Paint(under)];
        if let Some(page) = self.page.get() {
            let mut over = Vec::new();
            paint(
                &mut over,
                whole,
                shape(CARD, 10.0, Shade::hex(0, 0).alpha(60, 160), 0.0, 8.0),
            );
            paint(&mut over, whole, shape(CARD, 10.0, PANEL, 1.0, 0.0));
            words(
                &mut over,
                CARD,
                point(CARD.x + 12.0, CARD.y + 12.0),
                "Over the page",
                set,
                INK,
            );
            layers.push(Layer::Page(PagePlace {
                page,
                at: PAGE * scale,
                clip: Round {
                    rect: PAGE * scale,
                    radii: [8.0 * scale; 4],
                },
            }));
            layers.push(Layer::Paint(over));
        }
        Frame {
            width: around.width,
            height: around.height,
            ground: GROUND.now(dark),
            layers,
        }
    }
}

impl Content for Sample {
    fn around(&self, around: Around, _: Time) {
        self.around.set(Some(around));
        self.moved();
    }

    fn input(&self, input: Input, _: Time) {
        self.told.borrow_mut().push(input.clone());
        let at = |at: Point| at * (1.0 / self.scale());
        match input {
            Input::Moved(to) => {
                let cursor = match at(to) {
                    to if BUTTON.holds(to) => Cursor::Hand,
                    to if FIELD.holds(to) => Cursor::Text,
                    _ => Cursor::Arrow,
                };
                self.wants.borrow_mut().cursor = cursor;
            }
            Input::Down(press) if BUTTON.holds(at(press.at)) => {
                self.presses.set(self.presses.get() + 1);
                self.moved();
            }
            Input::Down(press) if FIELD.holds(at(press.at)) => {
                self.give_keys(Keyboard::Field(self.field.now.get()));
            }
            Input::Down(_) => self.give_keys(Keyboard::Keys),
            Input::Chosen(PRESS) => {
                self.presses.set(self.presses.get() + 1);
                self.moved();
            }
            Input::Access(request) if request.action == Action::Click => {
                self.presses.set(self.presses.get() + 1);
                self.moved();
            }
            Input::Scroll(scroll) => {
                self.scrolled
                    .set((self.scrolled.get() + scroll.by.y).min(0.0));
                self.moved();
            }
            Input::Key(press) if press.key == Key::Backspace => {
                let end = self.field.len();
                self.field.replace(Some(end.saturating_sub(1)..end), "");
            }
            Input::PageHasKeys(page) => self.give_keys(Keyboard::Page(page)),
            Input::LeftPage { .. } => self.give_keys(Keyboard::Keys),
            _ => {}
        }
    }

    fn frame(&self, now: Time) -> Rc<Frame> {
        if self.breathing.get() || self.field.changed.replace(false) {
            self.moved();
        }
        if let Some(frame) = &*self.frame.borrow() {
            return frame.clone();
        }
        self.drawn.set(self.drawn.get() + 1);
        let frame = Rc::new(self.draw(now));
        self.frame.replace(Some(frame.clone()));
        frame
    }

    fn wants(&self) -> Wants {
        let mut wants = self.wants.borrow().clone();
        let now = self.breathing.get() || self.field.changed.get() || self.frame.borrow().is_none();
        wants.frame = now.then_some(Duration::ZERO);
        wants.least = size(400.0 * self.scale(), 300.0 * self.scale());
        if let Keyboard::Field(_) = wants.keyboard {
            wants.keyboard = Keyboard::Field(self.field.now.get());
        }
        wants
    }

    fn under(&self, at: Point) -> Under {
        let at = at * (1.0 / self.scale());
        match self.page.get() {
            Some(page) if PAGE.holds(at) && !CARD.holds(at) => Under::Page(page),
            _ if at.y < TITLE_ROW => Under::Title,
            _ => Under::Content,
        }
    }

    fn typing(&self) -> Option<Rc<dyn Typing>> {
        let field: Rc<dyn Typing> = self.field.clone();
        matches!(self.wants.borrow().keyboard, Keyboard::Field(_)).then_some(field)
    }

    fn access(&self) -> TreeUpdate {
        let scale = self.scale();
        let bounds = |at: Rect| {
            let at = at * scale;
            let [x, y, right, bottom] = [at.x, at.y, at.right(), at.bottom()].map(f64::from);
            accesskit::Rect::new(x, y, right, bottom)
        };
        let mut root = Node::new(Role::Window);
        root.set_children([NodeId(1), NodeId(2)]);
        let mut button = Node::new(Role::Button);
        button.set_label(format!("Pressed {}", self.presses.get()));
        button.set_bounds(bounds(BUTTON));
        button.add_action(Action::Click);
        button.add_action(Action::Focus);
        let mut words = Node::new(Role::Label);
        words.set_value("Over the page");
        words.set_bounds(bounds(CARD));
        TreeUpdate {
            nodes: vec![(NodeId(0), root), (NodeId(1), button), (NodeId(2), words)],
            tree: Some(TreeInfo::new(NodeId(0))),
            tree_id: TreeId::ROOT,
            focus: NodeId(1),
        }
    }
}

/// The least a field can be: words, a caret and what is being composed.
#[derive(Default)]
pub struct Field {
    words: RefCell<Vec<u16>>,
    selection: Cell<Selection>,
    composing: RefCell<Option<Range<usize>>>,
    now: Cell<FieldNow>,
    changed: Cell<bool>,
}

impl Field {
    pub fn all(&self) -> String {
        String::from_utf16_lossy(&self.words.borrow())
    }

    fn put(&self, range: Option<Range<usize>>, with: &str) -> Range<usize> {
        let selection = self.selection.get();
        let selected = selection.from.min(selection.to)..selection.from.max(selection.to);
        let range = range
            .or(self.composing.borrow().clone())
            .unwrap_or(selected);
        let with: Vec<u16> = with.encode_utf16().collect();
        let put = range.start..range.start + with.len();
        self.words.borrow_mut().splice(range, with);
        self.stands(put.end, put.end);
        let mut now = self.now.get();
        now.words += 1;
        self.now.set(now);
        put
    }

    fn stands(&self, from: usize, to: usize) {
        self.selection.set(Selection { from, to });
        let mut now = self.now.get();
        now.place += 1;
        self.now.set(now);
        self.changed.set(true);
    }
}

impl Typing for Field {
    fn len(&self) -> usize {
        self.words.borrow().len()
    }
    fn words(&self, range: Range<usize>) -> String {
        String::from_utf16_lossy(&self.words.borrow()[range])
    }
    fn selection(&self) -> Selection {
        self.selection.get()
    }
    fn composing(&self) -> Option<Range<usize>> {
        self.composing.borrow().clone()
    }
    fn place(&self, range: Range<usize>) -> Rect {
        // Letters of one width, at two pixels to a point.
        let width = 16.0 * range.len() as f32;
        rect(
            2.0 * FIELD.x + 16.0 * range.start as f32,
            2.0 * FIELD.y,
            width,
            2.0 * FIELD.height,
        )
    }
    fn nearest(&self, at: Point) -> usize {
        (((at.x - 2.0 * FIELD.x) / 16.0).round().max(0.0) as usize).min(self.len())
    }
    fn replace(&self, range: Option<Range<usize>>, with: &str) {
        self.put(range, with);
        self.composing.replace(None);
    }
    fn compose(&self, range: Option<Range<usize>>, with: &str, selected: Range<usize>) {
        let put = self.put(range, with);
        self.stands(put.start + selected.start, put.start + selected.end);
        // Taken back to nothing, which ends it.
        self.composing.replace((!put.is_empty()).then_some(put));
    }
    fn recompose(&self, range: Range<usize>) {
        self.composing.replace(Some(range));
    }
    fn finish(&self) {
        self.composing.replace(None);
        self.changed.set(true);
    }
    fn select(&self, selection: Selection) {
        self.stands(selection.from, selection.to);
    }
}

pub fn near(one: Option<[u8; 4]>, other: Rgba) -> bool {
    one.is_some_and(|it| it.iter().zip(other.0).all(|(a, b)| a.abs_diff(b) <= 3))
}

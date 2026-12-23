//! A window with nothing in it but a field to write in, and the menu that
//! goes with one.

use std::rc::Rc;

use gui::color::Shade;
use gui::edit::{Edit as Typed, Given, Text, Writing as Held};
use gui::el::{El, Item, column, words};
use gui::field::{Look, field};
use gui::geom::Rect;
use gui::text::{Type, span};
use gui::turns::{App, Turns};
use gui::ui::Theme;
use gui::window::{Content, Edit, Key, Modifiers, Selection, Shortcut, Time, Window};
use gui_mac::Installed;

const INK: Shade = Shade::hex(0x18181B, 0xF5F5F5);
const WASH: Shade = Shade::hex(0x2563EB, 0x3E7BEE);
const SET: Type = Type::words(15.0);
/// How far in the field stands, in points.
pub const IN: f32 = 24.0;

#[derive(Default)]
pub struct Writing {
    pub text: Text,
}

impl Writing {
    pub fn new() -> Rc<Turns<Self>> {
        let theme = Theme {
            ground: Shade::hex(0xFCFCFC, 0x101010),
            ring: WASH,
            wash: WASH.faded(0.3),
            idle_wash: INK.faded(0.15),
            scroll_bar: INK.faded(0.4),
            dim: INK.faded(0.2),
            help: |said| words(span(said.to_owned(), SET, INK)),
        };
        let turns = Turns::new(Self::default(), theme);
        turns.look(|_, ui| ui.fonts().from_system(Installed));
        Rc::new(turns)
    }
}

impl App for Writing {
    type Action = Typed;
    type Effect = ();

    fn step(&mut self, typed: Typed, _: Time) -> Vec<()> {
        let mut held = Held::new(Given {
            rev: 0,
            text: self.text.clone(),
        });
        held.select_units(Selection {
            from: typed.range.start,
            to: typed.range.end,
        });
        held.put(typed.with);
        self.text = held.text().clone();
        Vec::new()
    }

    fn screen(&self, _: &gui::window::Around, _: Time) -> El<Typed> {
        let given = Given {
            rev: 0,
            text: self.text.clone(),
        };
        let look = Look {
            set: SET,
            leading: 4.0,
            ink: INK,
            placeholder: INK.faded(0.4),
            caret: WASH,
            wash: WASH.faded(0.3),
            idle_wash: INK.faded(0.15),
        };
        let field = field("field", given, look, |typed| typed)
            .placeholder("Write here")
            .lines(3, 12);
        column([field.el([]).name("Words")]).pad(IN)
    }

    fn menus(&self) -> Vec<Item<Typed>> {
        let item = |name: &str, edit, key, shift| Item::Edit {
            name: name.into(),
            edit,
            on: true,
            shortcut: Some(Shortcut {
                key: Key::Char(key),
                modifiers: Modifiers {
                    command: true,
                    shift,
                    ..Modifiers::default()
                },
            }),
        };
        let items = vec![
            item("Undo", Edit::Undo, 'z', false),
            item("Redo", Edit::Redo, 'z', true),
            Item::Line,
            item("Cut", Edit::Cut, 'x', false),
            item("Copy", Edit::Copy, 'c', false),
            item("Paste", Edit::Paste, 'v', false),
            item("Select All", Edit::SelectAll, 'a', false),
        ];
        vec![Item::Under("Edit".into(), items)]
    }

    fn title(&self) -> String {
        "Writing".into()
    }

    fn carry_out(&mut self, _: (), _: &dyn Window) {}
}

/// What the field shows, composed words with the rest.
pub fn written(turns: &Turns<Writing>) -> String {
    let field = turns.typing().expect("a field with the keyboard");
    field.words(0..field.len())
}

/// Around some of its words, in pixels.
pub fn place(turns: &Turns<Writing>, words: std::ops::Range<usize>) -> Rect {
    let field = turns.typing().expect("a field with the keyboard");
    field.place(words)
}

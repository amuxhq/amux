//! The window's own buttons, at the right of the title row.
//!
//! Drawn by us in the look Windows gives the ones of its own apps, since the
//! system draws them only in a bar of its own height. What they do is the
//! system's: it is told which one the pointer is over, and so offers its
//! layouts over the middle one.

use std::sync::Arc;

use gui::geom::{Point, Rect, point, rect};
use gui::paint::{Font, Glyph, Paint, Rgba, Shape, Text, What, new_id};
use windows::Win32::Graphics::Gdi::{
    COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOWTEXT, SYS_COLOR_INDEX,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::look::{Look, system_color};

/// In points.
const WIDE: f32 = 46.0;
const GLYPH: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Minimize,
    Maximize,
    Close,
}

pub const ALL: [Button; 3] = [Button::Minimize, Button::Maximize, Button::Close];

/// How they stand.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Buttons {
    pub over: Option<Button>,
    pub held: Option<Button>,
}

/// The faces Windows 11 and 10 have their symbols in, with their glyphs for
/// the four symbols.
pub struct Symbols {
    font: Arc<Font>,
    minimize: u32,
    maximize: u32,
    restore: u32,
    close: u32,
}

impl Symbols {
    pub fn new() -> Option<Self> {
        let folder = std::env::var("SystemRoot").ok()? + r"\Fonts\";
        let names = ["SegoeIcons.ttf", "segmdl2.ttf"];
        let file = names
            .iter()
            .find_map(|name| std::fs::read(folder.clone() + name).ok())?;
        let glyph = |of: char| crate::glyphs::glyph_of(&file, of);
        let [minimize, maximize, restore, close] =
            ['\u{E921}', '\u{E922}', '\u{E923}', '\u{E8BB}'].map(glyph);
        Some(Self {
            minimize: minimize?,
            maximize: maximize?,
            restore: restore?,
            close: close?,
            font: Arc::new(Font {
                id: new_id(),
                file: Arc::new(file),
                face: 0,
                axes: Vec::new(),
                lean: 0.0,
            }),
        })
    }
}

/// The room they take, in pixels.
pub fn width(scale: f32) -> f32 {
    3.0 * (WIDE * scale).round()
}

pub fn place(button: Button, wide: f32, tall: f32, scale: f32) -> Rect {
    let each = (WIDE * scale).round();
    let from_right = match button {
        Button::Minimize => 3.0,
        Button::Maximize => 2.0,
        Button::Close => 1.0,
    };
    rect(wide - from_right * each, 0.0, each, tall)
}

/// Which one a place in the window is in.
pub fn at(at: Point, wide: f32, tall: f32, scale: f32) -> Option<Button> {
    ALL.into_iter()
        .find(|button| place(*button, wide, tall, scale).holds(at))
}

impl Button {
    /// What the system calls it when it asks what the pointer is over.
    pub fn hit(self) -> u32 {
        match self {
            Self::Minimize => HTMINBUTTON,
            Self::Maximize => HTMAXBUTTON,
            Self::Close => HTCLOSE,
        }
    }

    /// Its number among the parts of a title bar.
    pub fn in_title_bar(self) -> usize {
        match self {
            Self::Minimize => 2,
            Self::Maximize => 3,
            Self::Close => 5,
        }
    }

    pub fn of_hit(hit: u32) -> Option<Self> {
        ALL.into_iter().find(|button| button.hit() == hit)
    }

    /// What pressing it asks of the system.
    pub fn command(self, maximized: bool) -> u32 {
        match self {
            Self::Minimize => SC_MINIMIZE,
            Self::Maximize if maximized => SC_RESTORE,
            Self::Maximize => SC_MAXIMIZE,
            Self::Close => SC_CLOSE,
        }
    }
}

fn solid(which: SYS_COLOR_INDEX) -> Rgba {
    let [r, g, b] = system_color(which);
    Rgba([r, g, b, 255])
}

/// The colour behind a button, and of its symbol.
fn colors(button: Button, stand: Buttons, look: Look, active: bool) -> (Rgba, Rgba) {
    let over = stand.over == Some(button) && stand.held.is_none_or(|held| held == button);
    let held = over && stand.held == Some(button);
    if look.contrast {
        return match over {
            true => (solid(COLOR_HIGHLIGHT), solid(COLOR_HIGHLIGHTTEXT)),
            false => (Rgba::CLEAR, solid(COLOR_WINDOWTEXT)),
        };
    }
    let ink = if look.dark { 255 } else { 0 };
    let ink = |alpha: u8| Rgba([ink, ink, ink, alpha]);
    let rest = match (active, look.dark) {
        (true, true) => ink(255),
        (true, false) => ink(0xE4),
        (false, true) => ink(0x5D),
        (false, false) => ink(0x5C),
    };
    match (button, over, held) {
        (_, false, _) => (Rgba::CLEAR, rest),
        (Button::Close, _, false) => (Rgba::hex(0xC42B1C), Rgba::WHITE),
        (Button::Close, _, true) => (Rgba::hex(0xC42B1C).faded(0.9), Rgba::WHITE.faded(0.7)),
        (_, _, false) => (
            ink(if look.dark { 0x0F } else { 0x09 }),
            ink(if look.dark { 255 } else { 0xE4 }),
        ),
        (_, _, true) => (
            ink(if look.dark { 0x0A } else { 0x06 }),
            ink(if look.dark { 0xC5 } else { 0x9E }),
        ),
    }
}

/// How the window around them stands.
pub struct Around {
    pub wide: f32,
    pub tall: f32,
    pub scale: f32,
    pub look: Look,
    pub active: bool,
    pub maximized: bool,
    /// Where it is not, the maximize button is dimmed.
    pub sizable: bool,
}

pub fn paints(symbols: &Symbols, stand: Buttons, around: &Around) -> Vec<Paint> {
    let mut paints = Vec::new();
    for button in ALL {
        let at = place(button, around.wide, around.tall, around.scale);
        let (behind, mut ink) = colors(button, stand, around.look, around.active);
        if button == Button::Maximize && !around.sizable {
            ink = ink.faded(0.36);
        }
        if behind != Rgba::CLEAR {
            paints.push(Paint {
                clip: at.into(),
                what: What::Shape(Shape {
                    at: at.into(),
                    fill: [behind; 2],
                    border: 0.0,
                    border_color: Rgba::CLEAR,
                    soft: 0.0,
                }),
            });
        }
        let id = match button {
            Button::Minimize => symbols.minimize,
            Button::Maximize if around.maximized => symbols.restore,
            Button::Maximize => symbols.maximize,
            Button::Close => symbols.close,
        };
        let size = (GLYPH * around.scale).round();
        let middle = at.centre();
        // Each symbol fills a square that stands on the baseline.
        let start = point(
            (middle.x - size / 2.0).round(),
            (middle.y + size / 2.0).round(),
        );
        paints.push(Paint {
            clip: at.into(),
            what: What::Text(Text {
                font: symbols.font.clone(),
                size,
                color: ink,
                at: start,
                glyphs: Arc::new([Glyph { id, x: 0.0, y: 0.0 }]),
            }),
        });
    }
    paints
}

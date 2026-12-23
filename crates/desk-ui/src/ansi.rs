//! What a terminal printed, in the colours the app has for a terminal's own.

use gui::color::Shade;
use gui::el::{El, rich, words};
use gui::text::{Span, Type, span};
use ui_format::{TerminalInk, TerminalSpan, TerminalUnderlineStyle};

use crate::does::Do;

pub const GROUND: Shade = Shade::hex(0xFFFFFF, 0x000000);
pub const INK: Shade = Shade::hex(0x2E2D31, 0xDEDEE2);
pub const FAILED: Shade = Shade::hex(0xCB3544, 0xE05561);

/// The sixteen a program names, then the same eight brighter: those code is
/// drawn in, each moved only as far as it needs to be read on the ground.
const NAMED: [Shade; 16] = [
    Shade::hex(0x1D1C1F, 0x3F4451),
    Shade::hex(0xCB3544, 0xE05561),
    Shade::hex(0x2E7D2E, 0x98C379),
    Shade::hex(0x956200, 0xE5C07B),
    Shade::hex(0x2F62E0, 0x61AFEF),
    Shade::hex(0xA626A4, 0xC678DD),
    Shade::hex(0x0079AD, 0x56B6C2),
    QUIET,
    Shade::hex(0x8A8A93, 0x6B7280),
    Shade::hex(0xA92435, 0xFF616E),
    Shade::hex(0x1F6420, 0xA5E075),
    Shade::hex(0x764E00, 0xFFD68A),
    Shade::hex(0x1F4BBD, 0x4DC4FF),
    Shade::hex(0x841C84, 0xDE73FF),
    Shade::hex(0x005E88, 0x4CD1E0),
    Shade::hex(0x1D1C1F, 0xF5F5F7),
];
pub const QUIET: Shade = Shade::hex(0x5E5E66, 0xABB2BF);

fn palette(index: u8) -> Shade {
    const STEPS: [u32; 6] = [0, 95, 135, 175, 215, 255];
    let one = |r: u32, g: u32, b: u32| {
        let hex = r << 16 | g << 8 | b;
        Shade::hex(hex, hex)
    };
    match index {
        0..16 => NAMED[usize::from(index)],
        16..232 => {
            let cube = usize::from(index - 16);
            one(STEPS[cube / 36], STEPS[cube / 6 % 6], STEPS[cube % 6])
        }
        232.. => {
            let grey = 8 + u32::from(index - 232) * 10;
            one(grey, grey, grey)
        }
    }
}

fn shade(ink: TerminalInk, own: Shade) -> Shade {
    match ink {
        TerminalInk::Default => own,
        TerminalInk::Palette { index } => palette(index),
        TerminalInk::Rgb { r, g, b } => {
            let hex = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
            Shade::hex(hex, hex)
        }
    }
}

/// Its ground, where that is not the terminal's own, and its words'.
pub fn inks(of: &TerminalSpan) -> (Option<Shade>, Shade) {
    // Bold words are in the bright form of their colour.
    let bright = of.bold && !of.inverse;
    let ink = match of.fg {
        TerminalInk::Palette { index } if bright && index < 8 => palette(index + 8),
        TerminalInk::Default if bright => palette(15),
        ink => shade(ink, INK),
    };
    let ground = (of.bg != TerminalInk::Default).then(|| shade(of.bg, GROUND));
    let (ground, ink) = match of.inverse {
        true => (Some(ink), ground.unwrap_or(GROUND)),
        false => (ground, ink),
    };
    let faint = |ink: Shade| ink.towards(ground.unwrap_or(GROUND), 0.45);
    (ground, if of.faint { faint(ink) } else { ink })
}

/// One line of it, as cut as its room makes it.
pub fn line(line: &[TerminalSpan], set: Type) -> El<Do> {
    let mut at = 0;
    let mut spans: Vec<Span> = Vec::new();
    for one in line {
        if one.column > at {
            let blank = " ".repeat((one.column - at) as usize);
            spans.push(span(blank, set, INK));
        }
        at = one.column + one.cells;
        let (ground, ink) = inks(one);
        let set = if one.bold { set.weight(700) } else { set };
        let set = if one.italic { set.italic() } else { set };
        let mut said = span(one.text.clone(), set, ink);
        if let Some(ground) = ground {
            said = said.behind(ground);
        }
        if one.strikethrough {
            said = said.through(ink);
        }
        if one.underline != TerminalUnderlineStyle::None {
            said = said.under(shade(one.underline_color, ink));
        }
        if one.invisible {
            said.color = Shade::CLEAR;
        }
        spans.push(said);
    }
    match spans.is_empty() {
        true => words(span(" ", set, INK)),
        false => rich(spans).lines(1),
    }
}

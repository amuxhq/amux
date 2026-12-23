//! What a terminal printed, in the colours the app has for a terminal's own.
//!
//! Programs name colours chosen for some other ground, so every ink is held
//! to a least contrast against the ground it is drawn on: light yellow and
//! white can be read whatever asked for them.

use gui::color::Shade;
use gui::el::{El, rich, words};
use gui::paint::Rgba;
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

/// How strongly a colour shows, by the web's rules for contrast.
fn luminance(color: Rgba) -> f32 {
    let [red, green, blue, _] = color.0.map(|part| {
        let part = f32::from(part) / 255.0;
        match part <= 0.04045 {
            true => part / 12.92,
            false => ((part + 0.055) / 1.055).powf(2.4),
        }
    });
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

fn contrast(one: Rgba, other: Rgba) -> f32 {
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// Moved towards black or white, whichever is further from the ground, only
/// as far as it needs to be read there.
fn lifted_on(ink: Rgba, ground: Rgba) -> Rgba {
    const FLOOR: f32 = 3.0;
    if contrast(ink, ground) >= FLOOR {
        return ink;
    }
    let ends = [Rgba::hex(0xFFFFFF), Rgba::hex(0x000000)];
    let [white, black] = ends.map(|end| contrast(end, ground));
    let away = if white > black { ends[0] } else { ends[1] };
    let mut steps = (1..=32).map(|step| ink.towards(away, step as f32 / 32.0));
    let found = steps.find(|ink| contrast(*ink, ground) >= FLOOR);
    found.unwrap_or(away)
}

pub fn lifted(ink: Shade, ground: Shade) -> Shade {
    Shade {
        light: lifted_on(ink.light, ground.light),
        dark: lifted_on(ink.dark, ground.dark),
    }
}

/// What its blocks and its separators are filled with: the colour as it was
/// asked for, to match the cells beside them.
pub fn paint(of: &TerminalSpan, own: Shade) -> Shade {
    let (ink, ground) = (shade(of.fg, INK), shade(of.bg, own));
    let (ink, ground) = if of.inverse {
        (ground, ink)
    } else {
        (ink, ground)
    };
    if of.faint {
        ink.towards(ground, 0.45)
    } else {
        ink
    }
}

/// The colour of the line under it, where it has one of its own.
pub fn underline(of: &TerminalSpan, ink: Shade, own: Shade) -> Shade {
    match of.underline_color {
        TerminalInk::Default => ink,
        asked => lifted(shade(asked, INK), own),
    }
}

/// Its ground, where that is not the terminal's `own`, and its words'.
pub fn inks(of: &TerminalSpan, own: Shade) -> (Option<Shade>, Shade) {
    // Bold words are in the bright form of their colour.
    let bright = of.bold && !of.inverse;
    let ink = match of.fg {
        TerminalInk::Palette { index } if bright && index < 8 => palette(index + 8),
        TerminalInk::Default if bright => palette(15),
        ink => shade(ink, INK),
    };
    let ground = (of.bg != TerminalInk::Default).then(|| shade(of.bg, own));
    let (ground, ink) = match of.inverse {
        true => (Some(ink), ground.unwrap_or(own)),
        false => (ground, ink),
    };
    let on = ground.unwrap_or(own);
    let ink = if of.faint { ink.towards(on, 0.45) } else { ink };
    (ground, lifted(ink, on))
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
        let (ground, ink) = inks(one, GROUND);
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
            said = said.under(underline(one, ink, GROUND));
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

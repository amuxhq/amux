//! The colours a program asking for them is told (OSC 4, 10, 11 and 12):
//! the top view's appearance, in the design's terminal palette. Cells carry
//! palette indices, which each client draws in its own copy of the same
//! palette, so this matters only to programs that pick colours by the
//! background they are told about.

use ghostty_vt::{Colors, Rgb};

fn rgb(hex: u32) -> Rgb {
    Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The 16 ANSI colours, then the background and foreground: One Dark Pro's,
/// and in light One Light's darkened until they read on white, the bright
/// ones a step further from the background.
const DARK: [u32; 18] = [
    0x3F4451, 0xE05561, 0x98C379, 0xE5C07B, 0x61AFEF, 0xC678DD, 0x56B6C2, 0xABB2BF, //
    0x6B7280, 0xFF616E, 0xA5E075, 0xFFD68A, 0x4DC4FF, 0xDE73FF, 0x4CD1E0, 0xF5F5F7, //
    0x000000, 0xDEDEE2,
];

const LIGHT: [u32; 18] = [
    0x1D1C1F, 0xCB3544, 0x2E7D2E, 0x956200, 0x2F62E0, 0xA626A4, 0x0079AD, 0x5E5E66, //
    0x8A8A93, 0xA92435, 0x1F6420, 0x764E00, 0x1F4BBD, 0x841C84, 0x005E88, 0x1D1C1F, //
    0xFFFFFF, 0x2E2D31,
];

pub fn colors(dark: bool) -> Colors {
    let table = if dark { &DARK } else { &LIGHT };
    let mut palette = [Rgb::default(); 256];
    for (i, hex) in table[..16].iter().enumerate() {
        palette[i] = rgb(*hex);
    }
    // 16–231: the 6×6×6 cube; 232–255: the grey ramp, as xterm has them.
    let level = |n: usize| if n == 0 { 0 } else { (55 + n * 40) as u8 };
    for i in 0..216 {
        palette[16 + i] = Rgb(level(i / 36), level((i / 6) % 6), level(i % 6));
    }
    for i in 0..24 {
        let v = (8 + i * 10) as u8;
        palette[232 + i] = Rgb(v, v, v);
    }
    let foreground = rgb(table[17]);
    Colors {
        foreground,
        background: rgb(table[16]),
        cursor: foreground,
        palette,
    }
}

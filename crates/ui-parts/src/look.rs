use gui::color::Shade;
use gui::text::Type;

use crate::lines::Numbers;

pub const REGULAR: u16 = 400;
pub const MEDIUM: u16 = 500;
pub const SEMIBOLD: u16 = 600;
pub const BOLD: u16 = 700;

/// How the parts look where they are drawn. Each app has its own, at the size
/// its reader has asked for. What the apps have in common is not here: the
/// colours of code and of a terminal, and the measures of prose, which follow
/// from the size it is read at (`docs/PROSE.md`).
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    // Words, from the loudest to the quietest.
    pub text: Shade,
    /// What an agent writes.
    pub prose: Shade,
    pub secondary: Shade,
    pub tertiary: Shade,
    /// The words of a link to a page; where there is none they keep their own
    /// and have a line under them.
    pub link: Option<Shade>,
    /// What the person picked, or wrote.
    pub accent: Shade,
    pub added: Shade,
    pub removed: Shade,
    /// How strongly lines are washed with those.
    pub washes: Washes,

    // Grounds, and lines.
    /// Behind a tile.
    pub well: Shade,
    /// Where a picture will be.
    pub waiting: Shade,
    /// Behind code and output.
    pub inset: Shade,
    pub line: Shade,
    /// Under a table's header.
    pub rule: Shade,
    /// How wide those are.
    pub hair: f32,

    // Type.
    /// What the agent says, and what is written to it.
    pub reading: Type,
    /// Between two lines of it, over what its letters take.
    pub leading: f32,
    pub code: Type,
    pub small_code: Type,
    pub small: Type,
    pub caption: Type,

    // Corners.
    pub round: f32,
    pub small_round: f32,

    pub numbers: Numbers,
    pub fence: Fence,
    pub chip: Chip,
    /// Behind a long paste in a message.
    pub pasted: Shade,
    pub pictures: Pictures,
}

/// How much of its side's colour is behind a changed line, and behind the
/// part of it that changed: on a light ground, and on a dark one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Washes {
    pub added: [u8; 2],
    pub removed: [u8; 2],
    pub added_part: [u8; 2],
    pub removed_part: [u8; 2],
}

impl Washes {
    pub const LIGHT: Self = Self {
        added: [20, 28],
        removed: [18, 31],
        added_part: [51, 71],
        removed_part: [46, 77],
    };
}

/// How large pictures stand, at most: how wide and how tall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pictures {
    /// One by itself in a message of the person's, and each of several.
    pub sent: [f32; 2],
    pub beside: [f32; 2],
    /// One in a line of words: from how wide to how wide, and how tall.
    pub in_line: [f32; 3],
    /// One the agent made or attached.
    pub made: [f32; 2],
}

/// A block of code by itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fence {
    /// The name of its language, and the line that is in.
    pub names: Type,
    pub head: f32,
    pub leading: f32,
    /// Over and under the code; over it where it has its language above it.
    pub around: f32,
    pub under_head: f32,
    /// A line parts the name of its language from the code.
    pub ruled: bool,
    /// How far in its language starts, and what copies it ends.
    pub starts: f32,
    pub edge: f32,
    /// How far in a line too long to show is cut off.
    pub cut: f32,
    /// The mark that copies it, and how large what is pressed around it is.
    pub copy: f32,
    pub copies: [f32; 2],
    /// Whether it says in a word that it was copied.
    pub says: bool,
}

/// A file among words.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chip {
    pub fill: Shade,
    pub edge: Option<Shade>,
    pub set: Type,
    pub detail: Type,
    pub height: f32,
    pub icon: f32,
    pub widest: f32,
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// One that has a size for everything.
    pub fn look() -> Look {
        let ink = Shade::hex(0x000000, 0xFFFFFF);
        let quiet = ink.alpha(128, 128);
        Look {
            text: ink,
            prose: ink,
            secondary: quiet,
            tertiary: quiet,
            link: None,
            accent: ink,
            added: ink,
            removed: ink,
            washes: Washes::LIGHT,
            well: quiet,
            waiting: quiet,
            inset: quiet,
            line: quiet,
            rule: quiet,
            hair: 1.0,
            reading: Type::words(15.0),
            leading: 5.0,
            code: Type::code(13.0),
            small_code: Type::code(12.0),
            small: Type::words(12.0),
            caption: Type::words(11.0),
            round: 8.0,
            small_round: 5.0,
            numbers: Numbers {
                smaller: 0.86,
                leading: 0.26,
                before: 8.0,
                after: 14.0,
                end: 16.0,
                digits: 4,
                least: [2.6, 16.0],
            },
            fence: Fence {
                names: Type::words(12.0),
                head: 26.0,
                leading: 5.0,
                around: 10.0,
                under_head: 2.0,
                ruled: false,
                starts: 14.0,
                edge: 12.0,
                cut: 12.0,
                copy: 12.0,
                copies: [28.0, 22.0],
                says: true,
            },
            chip: Chip {
                fill: quiet,
                edge: None,
                set: Type::words(13.0),
                detail: Type::words(12.0),
                height: 19.0,
                icon: 12.0,
                widest: 280.0,
            },
            pasted: quiet,
            pictures: Pictures {
                sent: [280.0, 200.0],
                beside: [132.0, 96.0],
                in_line: [44.0, 150.0, 76.0],
                made: [420.0, 320.0],
            },
        }
    }
}

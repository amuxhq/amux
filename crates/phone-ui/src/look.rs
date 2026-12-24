//! How the phone app looks. Sizes are in points, which Android calls dp. A
//! colour is what it is in light, then in dark. The iPhone and Android have
//! the same colours, type and spacing, and each its own controls.

use gui::color::Shade;
use gui::el::{El, Shadow, nothing};
use gui::text::Type;
use gui::ui::Theme;
use ui_parts::lines::Numbers;
use ui_parts::look::{Chip, Fence, Pictures, SEMIBOLD, Washes};

pub const GROUND: Shade = Shade::hex(0xFFFFFF, 0x000000);
/// A card over the page.
pub const RAISED: Shade = Shade::hex(0xFDFDFD, 0x1C1C1E);
/// Behind a message, code and a round button.
pub const SUNKEN: Shade = Shade::hex(0xF2F2F4, 0x161618);
/// What a control under a finger turns to.
pub const HELD: Shade = Shade::hex(0xE4E4E8, 0x38383B);
/// What a message turns to for a moment, as the reader is taken to it.
pub const LIT: Shade = Shade::hex(0xD2D2D6, 0x3A3A3D);
/// The one picked of what stands side by side.
pub const THUMB: Shade = Shade::hex(0xFFFFFF, 0x636366);
/// What parts Android's from what is under it, which in the dark its own
/// shade does.
pub const THUMB_EDGE: Shade = LINE.alpha(255, 0);
pub const THUMB_SHADOW: Shadow = Shadow {
    color: Shade::hex(0x000000, 0x000000).alpha(46, 0),
    soft: 1.5,
    down: 1.0,
};
pub const LINE: Shade = Shade::hex(0xDCDCE0, 0x38383A);

pub const INK: Shade = Shade::hex(0x1D1C1F, 0xF5F5F7);
pub const MUTED: Shade = Shade::hex(0x5E5E66, 0x98989F);
pub const FAINT: Shade = Shade::hex(0x8A8A93, 0x6E6E73);
pub const ACCENT: Shade = Shade::hex(0x0071C2, 0x3B90DF);
pub const ON_ACCENT: Shade = Shade::hex(0xFFFFFF, 0xFFFFFF);
/// Behind what a swipe does that is neither the usual thing nor a loss:
/// UIKit's own grey.
pub const SWIPED: Shade = Shade::hex(0x8E8E93, 0x8E8E93);
pub const ADDED: Shade = Shade::hex(0x087F51, 0x3DBE7E);
pub const REMOVED: Shade = Shade::hex(0xCB3544, 0xE05561);
/// A limit nearly used up, in words and as the fill of its meter.
pub const NEARLY_OUT: Shade = Shade::hex(0x9A6700, 0xE3B341);
pub const NEARLY_OUT_FILL: Shade = Shade::hex(0xDCA21C, 0xDCA21C);

/// Between a page's edge and what is on it.
pub const MARGIN: f32 = 16.0;
/// Between a page's edge and what floats over it.
pub const FLOATS_IN: f32 = 12.0;
pub const CONTROL: f32 = 12.0;
/// Rows that stand together on a card.
pub const CARD: f32 = 16.0;
pub const BUBBLE: f32 = 15.0;
/// What floats over the page.
pub const PANEL: f32 = 26.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Iphone,
    Android,
}

/// The type and sizes of one phone, as large as its person reads.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub system: System,
    /// How large the person reads: 1 is the system's usual size.
    pub text: f32,
    /// How wide a hairline is.
    pub hair: f32,
    /// What a chat says and what is written to it.
    pub body: Type,
    /// A step, a row, a sentence under a title.
    pub detail: Type,
    pub caption: Type,
    /// What a page, or a sheet, is headed with where the system's bar does
    /// not say it.
    pub title: Type,
    /// What a row is called, of more than one line.
    pub name: Type,
    pub mono: Type,
    pub small_mono: Type,
    /// How large code is set in a review, a file and a terminal: as two
    /// fingers last left it, and until they do as large as the person reads.
    pub code_size: f32,
    /// For what the desktop app draws alike.
    pub parts: ui_parts::Look,
}

impl Look {
    pub fn iphone(text: f32) -> Self {
        Self::of(System::Iphone, text)
    }

    pub fn android(text: f32) -> Self {
        Self::of(System::Android, text)
    }

    fn of(system: System, text: f32) -> Self {
        let words = |size: f32| Type::words(size * text);
        let code = |size: f32| Type::code(size * text);
        let hair = match system {
            // A pixel of any iPhone sold with three to a point.
            System::Iphone => 0.34,
            System::Android => 1.0,
        };
        let (body, detail, caption) = (words(16.0), words(15.0), words(13.0));
        let (mono, small_mono) = (code(14.0), code(12.5));
        let code_size = match system {
            // Larger, too few letters fit across to read by.
            System::Iphone => (13.0 * text).min(20.0),
            System::Android => 13.0 * text,
        };
        let title = Type::words(headed(26.0, text)).weight(SEMIBOLD);
        let parts = ui_parts::Look {
            text: INK,
            prose: INK,
            secondary: MUTED,
            tertiary: FAINT,
            link: Some(ACCENT),
            accent: ACCENT,
            added: ADDED,
            removed: REMOVED,
            washes: washes(system),
            well: SUNKEN,
            waiting: SUNKEN,
            inset: SUNKEN,
            line: LINE,
            rule: FAINT.alpha(140, 140),
            hair,
            reading: body,
            leading: match system {
                System::Iphone => (0.3 * body.size).round(),
                // Lines 22 sp apart, of which the letters take 21.
                System::Android => text,
            },
            code: mono,
            small_code: small_mono,
            small: caption,
            caption,
            round: CONTROL,
            small_round: 6.0,
            numbers: numbers(system),
            fence: Fence {
                names: caption.weight(SEMIBOLD),
                head: 35.0 * text,
                leading: 4.0,
                around: 10.0,
                under_head: match system {
                    System::Iphone => 0.0,
                    System::Android => 10.0,
                },
                ruled: system == System::Android,
                starts: 12.0,
                edge: 6.0,
                cut: 0.0,
                copy: 16.0 * text,
                copies: [28.0 * text, 28.0 * text],
                says: false,
            },
            chip: Chip {
                fill: RAISED,
                edge: Some(LINE),
                set: words(13.0),
                detail: words(12.0),
                height: 21.0 * text,
                icon: 12.0 * text,
                widest: 240.0,
            },
            pasted: RAISED,
            pictures: match system {
                System::Iphone => Pictures {
                    sent: [260.0, 200.0],
                    beside: [120.0, 90.0],
                    in_line: [44.0, 150.0, 76.0],
                    made: [340.0, 300.0],
                },
                // Three of them stand in one line of a message.
                System::Android => Pictures {
                    sent: [240.0, 200.0],
                    beside: [120.0, 88.0],
                    in_line: [40.0, 140.0, 60.0],
                    made: [340.0, 300.0],
                },
            },
        };
        Self {
            system,
            text,
            hair,
            body,
            detail,
            caption,
            title,
            name: words(17.0).weight(SEMIBOLD),
            mono,
            small_mono,
            code_size,
            parts,
        }
    }

    /// As long as something has to be that holds words, or stands beside
    /// them.
    pub fn grown(&self, by: f32) -> f32 {
        (by * self.text).round()
    }

    /// The person reads so large that what stands side by side stands one
    /// thing under another.
    pub fn stacks(&self) -> bool {
        self.text >= 1.6
    }

    /// Close under what floats over the page, as Android's own of 3 dp looks.
    /// The iPhone's has its line alone.
    pub fn floating(&self) -> Option<Shadow> {
        (self.system == System::Android).then_some(Shadow {
            color: Shade::hex(0x000000, 0x000000).alpha(64, 0),
            soft: 2.4,
            down: 3.0,
        })
    }
}

/// The Android app has always had them stronger than the iPhone's.
fn washes(system: System) -> Washes {
    match system {
        System::Iphone => Washes::LIGHT,
        System::Android => Washes {
            added: [31, 31],
            removed: [31, 31],
            added_part: [66, 66],
            removed_part: [61, 61],
        },
    }
}

/// Headings grow less than what is read under them, as both systems have it:
/// grown as much, they leave no room for what they head.
fn headed(size: f32, text: f32) -> f32 {
    size * (text - (text - 1.0).max(0.0) * 0.4)
}

fn numbers(system: System) -> Numbers {
    match system {
        System::Iphone => Numbers {
            smaller: 0.86,
            leading: 0.3,
            before: 4.0,
            after: 11.0,
            end: 12.0,
            digits: 4,
            least: [2.5, 11.0],
        },
        System::Android => Numbers {
            smaller: 0.82,
            leading: 0.25,
            before: 8.0,
            after: 12.0,
            end: 12.0,
            digits: 2,
            least: [0.0, 0.0],
        },
    }
}

pub fn theme<A>() -> Theme<A> {
    Theme {
        ground: GROUND,
        ring: ACCENT,
        dim: Shade::hex(0x000000, 0x000000).alpha(64, 115),
        scroll_bar: INK.alpha(64, 72),
        wash: ACCENT.alpha(64, 96),
        idle_wash: ACCENT.alpha(64, 96),
        // Nothing rests over a control on a phone.
        help: |_| no_help(),
    }
}

fn no_help<A>() -> El<A> {
    nothing()
}

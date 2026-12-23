//! How the desktop app looks: its colours, type, spacing and corners.
//!
//! Sizes are in points. A colour is what it is in light, then in dark.

use std::time::Duration;

use gui::color::Shade;
use gui::el::{El, Shadow, column, words};
use gui::text::{Type, span};
use gui::ui::Theme;

const INK: Shade = Shade::hex(0x000000, 0xFFFFFF);

// Grounds, from the back of the window to the front.
pub const FRAME: Shade = Shade::hex(0xF0F0F1, 0x0E0E0E);
pub const SIDEBAR: Shade = Shade::hex(0xF8F8F9, 0x060606);
pub const CONTENT: Shade = Shade::hex(0xFCFCFC, 0x000000);
pub const CARD: Shade = Shade::hex(0xFFFFFF, 0x131313);
pub const RAISED: Shade = Shade::hex(0xFFFFFF, 0x0E0E0E);
/// Behind what stands in the words: a message, a tag, a tile.
pub const WELL: Shade = Shade::hex(0xEBEBED, 0x1E1E1E);
/// What a message turns to for a moment, as the reader is taken to it.
pub const LIT: Shade = Shade::hex(0xC1C1C2, 0x404040);
/// Behind output and code.
pub const INSET: Shade = Shade::hex(0xF5F5F6, 0x0A0A0A);

// Lines.
/// Around the windows inside the frame.
pub const EDGE: Shade = INK.alpha(20, 18);
pub const LINE: Shade = INK.alpha(20, 20);
pub const RULE: Shade = INK.alpha(41, 51);
/// A message's mark beside the chat, and that of the one being read.
pub const MARK: Shade = Shade::hex(0x18181B, 0xFFFFFF).alpha(43, 43);
pub const MARK_READ: Shade = Shade::hex(0x18181B, 0xFFFFFF).alpha(153, 158);
/// Around a field with the keyboard.
pub const FOCUSED: Shade = TEXT.alpha(41, 41);

// What a control under the pointer turns to.
pub const HOVER: Shade = INK.alpha(11, 15);
pub const PRESSED: Shade = INK.alpha(20, 26);
pub const CHIP: Shade = INK.alpha(18, 28);
/// Behind the words of a button beside a louder one.
pub const QUIET: Shade = TEXT.alpha(17, 17);
pub const QUIET_HOVER: Shade = TEXT.alpha(26, 26);
/// A filled button that cannot be used now.
pub const UNREADY: Shade = INK.alpha(28, 28);
pub const SELECTION: Shade = Shade::hex(0xFFFFFF, 0xFFFFFF).alpha(255, 31);
pub const SELECTION_RING: Shade = INK.alpha(20, 20);

// Words, from the loudest to the quietest.
pub const TEXT: Shade = Shade::hex(0x18181B, 0xF5F5F5);
/// What an agent writes: a step back from the person's own words.
pub const PROSE: Shade = TEXT.alpha(230, 230);
pub const SECONDARY: Shade = Shade::hex(0x71717B, 0xA1A1A1);
pub const TERTIARY: Shade = Shade::hex(0xA1A1AA, 0x737373);
pub const QUATERNARY: Shade = Shade::hex(0xC4C4CA, 0x4A4A4A);

/// What to press first, and the words on it.
pub const PRIMARY: Shade = TEXT;
pub const ON_PRIMARY: Shade = CONTENT;
/// On a colour that is as strong in light as in dark.
pub const ON_COLOR: Shade = Shade::hex(0xFFFFFF, 0xFFFFFF);

pub const ACCENT: Shade = Shade::hex(0x2563EB, 0x3E7BEE);
/// The agent waits for the person.
pub const YOU: Shade = Shade::hex(0x2563EB, 0x6EA8FE);
pub const FAILURE: Shade = Shade::hex(0xDC2626, 0xF26B6B);
pub const CAUTION: Shade = Shade::hex(0xC2410C, 0xF08A4B);
/// What is left of a limit is little: in words, and as a filled bar.
pub const NEARLY_OUT: Shade = Shade::hex(0x9A6700, 0xF5B83D);
pub const NEARLY_OUT_FILL: Shade = Shade::hex(0xE0A20B, 0xF5B83D);
/// Behind selected words, and the same where the keyboard is elsewhere.
pub const WASH: Shade = ACCENT.alpha(64, 96);
pub const IDLE_WASH: Shade = INK.alpha(28, 40);
pub const ADDED: Shade = Shade::hex(0x087F51, 0x3DBE7E);
pub const REMOVED: Shade = Shade::hex(0xCB3544, 0xE05561);

/// Code's colours.
pub mod code {
    use gui::color::Shade;

    pub const KEYWORD: Shade = Shade::hex(0xA626A4, 0xC678DD);
    pub const STRING: Shade = Shade::hex(0x1F7220, 0x98C379);
    pub const NUMBER: Shade = Shade::hex(0xAE3F00, 0xD8905A);
    pub const TYPE: Shade = Shade::hex(0x885A01, 0xE5C07B);
    pub const FUNCTION: Shade = Shade::hex(0x2859D7, 0x61AFEF);
    pub const COMMENT: Shade = Shade::hex(0x62626A, 0x898E98);
    pub const PROPERTY: Shade = Shade::hex(0xBB233E, 0xE06C75);
    pub const OPERATOR: Shade = Shade::hex(0x006A87, 0x56B6C2);
    pub const PUNCTUATION: Shade = Shade::hex(0x5E5E66, 0xABB2BF);
}

// Type.
pub const REGULAR: u16 = 400;
pub const MEDIUM: u16 = 500;
pub const SEMIBOLD: u16 = 600;
pub const BOLD: u16 = 700;

pub const CAPTION: Type = Type::words(11.0);
pub const SMALL: Type = Type::words(12.0);
pub const BODY: Type = Type::words(13.0);
/// A row of a list, a step, a title.
pub const ROW: Type = Type::words(14.0);
/// What the agent says, and what is written to it.
pub const READING: Type = Type::words(15.0);
pub const HEADING: Type = Type::words(22.0);
pub const DISPLAY: Type = Type::words(26.0);
/// The number two devices show as they pair.
pub const NUMBER: Type = Type::code(38.0);
pub const CODE: Type = Type::code(13.0);
pub const SMALL_CODE: Type = Type::code(12.0);

// Corners.
pub const TAG: f32 = 5.0;
pub const CONTROL: f32 = 8.0;
pub const RAIL: f32 = 10.0;
/// A card, and a window inside the frame.
pub const CARD_CORNER: f32 = 12.0;
pub const PANEL: f32 = 16.0;

// The parts of the window.
pub const TITLE_ROW: f32 = 48.0;
pub const RAIL_WIDTH: f32 = 52.0;
/// The row at the head of a column, with its search or its tools.
pub const BAR: f32 = 44.0;
/// The narrowest a chat and the tools beside it go.
pub const CHAT_LEAST: f32 = 380.0;
/// What is asked over the window, with room beside it in the narrowest.
pub const SHEET: f32 = 400.0;
pub const TOOLS_LEAST: f32 = 340.0;
/// Between the windows inside the frame, and around them.
pub const GAP: f32 = 6.0;
pub const BUTTON: f32 = 28.0;
/// The widest a chat is read at, and the room beside it.
pub const READING_WIDTH: f32 = 736.0;
pub const GUTTER: f32 = 32.0;

/// Over the window behind a sheet.
pub const DIM: Shade = Shade::hex(0x000000, 0x000000).alpha(51, 115);

/// Behind white on a picture, whatever is in it.
pub const SHADE: Shade = Shade::hex(0x000000, 0x000000).alpha(140, 140);

/// Under a card that lies on the page. In dark there is nothing to cast on.
pub const LYING: Shadow = Shadow {
    color: Shade::hex(0x000000, 0x000000).alpha(15, 0),
    soft: 10.0,
    down: 3.0,
};
/// Under the knob of a switch.
pub const KNOB: Shadow = Shadow {
    color: Shade::hex(0x000000, 0x000000).alpha(51, 51),
    soft: 0.5,
    down: 0.5,
};
/// Under what floats over the page.
pub const FLOATING: Shadow = Shadow {
    color: Shade::hex(0x000000, 0x000000).alpha(26, 102),
    soft: 14.0,
    down: 6.0,
};

pub fn theme<A>() -> Theme<A> {
    Theme {
        ground: FRAME,
        ring: ACCENT,
        dim: DIM,
        scroll_bar: INK.alpha(64, 72),
        wash: WASH,
        idle_wash: IDLE_WASH,
        help,
    }
}

fn help<A>(said: &str) -> El<A> {
    column([words(span(said.to_owned(), CAPTION, TEXT))])
        .pad_xy(8.0, 5.0)
        .most_width(320.0)
        .fill(CARD)
        .border(1.0, LINE)
        .round(CONTROL)
        .shadow(FLOATING)
}

/// How long a dot at work takes to fade and come back: about a calm breath.
pub const BREATH: Duration = Duration::from_millis(1700);

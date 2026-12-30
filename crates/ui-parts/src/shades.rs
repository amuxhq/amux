//! The colours the desktop app and the phones have in common: one app, whatever
//! it is held in. Each is what it is in light, then in dark. What only one of
//! them has, or needs stronger to be read outdoors, stands in its own look.

use gui::color::Shade;

/// Whatever stands over the page: what is written, asked and told, a sheet, a
/// menu.
pub const RAISED: Shade = Shade::hex(0xFFFFFF, 0x0E0E0E);
/// Behind what stands in the words: a message, a tag, a tile.
pub const WELL: Shade = Shade::hex(0xEBEBED, 0x1E1E1E);
/// Behind output and code, and what is set into something raised.
pub const INSET: Shade = Shade::hex(0xF5F5F6, 0x0A0A0A);
/// What a message turns to for a moment, as the reader is taken to it.
pub const LIT: Shade = Shade::hex(0xC1C1C2, 0x404040);
/// The one picked of what stands side by side, on what is quiet.
pub const THUMB: Shade = Shade::hex(0xFFFFFF, 0x3A3A3A);

pub const TEXT: Shade = Shade::hex(0x18181B, 0xF5F5F5);
pub const ACCENT: Shade = Shade::hex(0x2563EB, 0x3E7BEE);
/// The agent waits for the person.
pub const YOU: Shade = Shade::hex(0x2563EB, 0x6EA8FE);
/// Something is as it should be.
pub const GOOD: Shade = Shade::hex(0x15803D, 0x4ADE80);
/// Something went wrong, or cannot be taken back.
pub const FAILURE: Shade = Shade::hex(0xDC2626, 0xF26B6B);
/// Something is to be seen to before it goes on.
pub const CAUTION: Shade = Shade::hex(0xC2410C, 0xF08A4B);
/// What is left of a limit is little: in words, and as a filled bar.
pub const NEARLY_OUT: Shade = Shade::hex(0x9A6700, 0xF5B83D);
pub const NEARLY_OUT_FILL: Shade = Shade::hex(0xE0A20B, 0xF5B83D);
pub const ADDED: Shade = Shade::hex(0x087F51, 0x3DBE7E);
pub const REMOVED: Shade = Shade::hex(0xCB3544, 0xE05561);

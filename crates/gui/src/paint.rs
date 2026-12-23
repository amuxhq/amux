//! What a window draws, as plain data.
//!
//! Every place is in the window's pixels from its top left. Colours are sRGB
//! and are blended as they stand, without going to linear light, as both
//! systems blend their own windows. A painter draws the list in order and
//! needs three programs: a rounded box, glyphs, and a picture.
//!
//! Nothing here names a place in graphics memory. A font and a picture have a
//! number that is never used for another, so a painter keeps what it made of
//! one by that number and lets go of what a frame no longer names; after a
//! lost device it draws the same frame again from nothing.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::geom::{Point, Rect, Round};

/// One finished picture of a window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// What the whole window is filled with first.
    pub ground: Rgba,
    /// From the bottom up. A frame with no web page in it has one layer; what
    /// is drawn over a page is in the layer after it, which a window puts on
    /// a surface of its own.
    pub layers: Vec<Layer>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Layer {
    Paint(Vec<Paint>),
    /// A web page's place among the layers.
    Page(PagePlace),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PagePlace {
    /// Which page, as whoever made it numbered it.
    pub page: u64,
    pub at: Rect,
    /// What of it shows.
    pub clip: Round,
}

/// One thing drawn, within its clip.
#[derive(Clone, Debug, PartialEq)]
pub struct Paint {
    pub clip: Round,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Shape(Shape),
    Text(Text),
    Picture(Picture),
}

/// A box: filled, edged, or both. With `soft` above zero it is its own
/// shadow, blurred by a Gaussian of that standard deviation in pixels, with
/// no border.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub at: Round,
    /// Its colour at the top edge and at the bottom one, mixed evenly between.
    pub fill: [Rgba; 2],
    /// Drawn inside its edge.
    pub border: f32,
    pub border_color: Rgba,
    pub soft: f32,
}

/// Glyphs of one font, size and colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    pub font: Arc<Font>,
    /// Pixels to the em.
    pub size: f32,
    pub color: Rgba,
    /// Where the first line's baseline starts, on a whole pixel down.
    pub at: Point,
    /// Each glyph's own start, from `at`. The places are final: a painter
    /// neither shapes nor kerns.
    pub glyphs: Arc<[Glyph]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub id: u32,
    pub x: f32,
    pub y: f32,
}

/// A face as it is to be drawn: a font file and where it stands on the
/// file's axes.
pub struct Font {
    /// Never another font's.
    pub id: u64,
    pub file: Arc<dyn AsRef<[u8]> + Send + Sync>,
    /// Which face, in a file that holds several.
    pub face: u32,
    /// For a variable font: each axis by its tag, `b"wght"`, and its value as
    /// the font's designer counts it.
    pub axes: Vec<([u8; 4], f32)>,
    /// Degrees to lean it by, where the family has no italic of its own.
    pub lean: f32,
}

/// Pixels to draw into a box: an icon, a picture, anything of free shape,
/// drawn by the toolkit at the size it is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub at: Round,
    pub pixels: Arc<Pixels>,
    /// What each pixel is multiplied by: a mask's colour, or white, faded or
    /// not, for a picture as it is.
    pub tint: Rgba,
}

pub struct Pixels {
    /// Never another's.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub data: Data,
}

/// Rows from the top, with no padding between them.
pub enum Data {
    /// A byte a pixel: how much of the tint shows.
    Mask(Vec<u8>),
    /// Red, green, blue and alpha, the first three already multiplied by it.
    Colour(Vec<u8>),
}

/// Red, green, blue and alpha, not multiplied by it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    pub const CLEAR: Self = Self([0; 4]);
    pub const WHITE: Self = Self([255; 4]);

    /// `0xRRGGBB`.
    pub const fn hex(hex: u32) -> Self {
        Self([(hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 255])
    }

    /// As strong as `by` of what it was.
    pub fn faded(self, by: f32) -> Self {
        let [r, g, b, a] = self.0;
        Self([r, g, b, (f32::from(a) * by).round() as u8])
    }

    /// Some of the way to another, from 0 to 1.
    pub fn towards(self, other: Self, by: f32) -> Self {
        let mix = |from: u8, to: u8| f32::from(from) + (f32::from(to) - f32::from(from)) * by;
        let mut mixed = self;
        for (mine, its) in mixed.0.iter_mut().zip(other.0) {
            *mine = mix(*mine, its).round() as u8;
        }
        mixed
    }
}

/// A number for a font or for pixels, never given twice.
pub fn new_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Pixels {
    pub fn new(width: u32, height: u32, data: Data) -> Arc<Self> {
        Arc::new(Self {
            id: new_id(),
            width,
            height,
            data,
        })
    }
}

impl PartialEq for Font {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl PartialEq for Pixels {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl std::fmt::Debug for Font {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Font({} {:?})", self.id, self.axes)
    }
}

impl std::fmt::Debug for Pixels {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Pixels({} {}x{})", self.id, self.width, self.height)
    }
}

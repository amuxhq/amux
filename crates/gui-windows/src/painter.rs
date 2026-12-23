//! Draws a frame's paints with Direct3D 11.

use std::collections::{HashMap, HashSet};

use gui::geom::{Rect, Round, rect};
use gui::paint::{Data, Paint, Picture, Pixels, Rgba, Shape, Text, What};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Direct3D11::{ID3D11ShaderResourceView, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM};
use windows::core::Result;

use crate::glyphs::Glyphs;
use crate::gpu::{BATCH, Box, Gpu, Target};

/// The kinds of `paint.hlsl`.
const SHAPE: u32 = 0;
const SHADOW: u32 = 1;
const GLYPH: u32 = 2;
const COLOUR_GLYPH: u32 = 3;
const MASK: u32 = 4;
const PICTURE: u32 = 5;

pub struct Painter {
    pub gpu: Gpu,
    glyphs: Glyphs,
    pictures: HashMap<u64, ID3D11ShaderResourceView>,
    /// The fonts and pictures each window's last frame named.
    named: HashMap<usize, HashSet<u64>>,
    /// Waiting to be drawn together, and the picture they draw from.
    boxes: Vec<Box>,
    from: Option<u64>,
}

impl Painter {
    pub fn new(gpu: Gpu) -> Result<Self> {
        Ok(Self {
            glyphs: Glyphs::new(&gpu)?,
            pictures: HashMap::new(),
            named: HashMap::new(),
            boxes: Vec::with_capacity(BATCH),
            from: None,
            gpu,
        })
    }

    /// Lets go of what no window's frame names any more, now that this
    /// window's names these paints. A closed window names none.
    pub fn names<'a>(&mut self, window: usize, paints: impl Iterator<Item = &'a Paint>) {
        let named: HashSet<u64> = paints
            .filter_map(|paint| match &paint.what {
                What::Text(text) => Some(text.font.id),
                What::Picture(picture) => Some(picture.pixels.id),
                What::Shape(_) => None,
            })
            .collect();
        if named.is_empty() {
            self.named.remove(&window);
        } else if self.named.insert(window, named.clone()) == Some(named) {
            return;
        }
        let named = &self.named;
        let used = |id: u64| named.values().any(|named| named.contains(&id));
        self.pictures.retain(|id, _| used(*id));
        self.glyphs.keep(used);
    }

    /// Draws `part` of a picture into a texture, over `ground`. The
    /// picture's corner is at `at` of the texture.
    pub fn draw<'a>(
        &mut self,
        texture: &ID3D11Texture2D,
        at: POINT,
        part: RECT,
        ground: Rgba,
        paints: impl Iterator<Item = &'a Paint>,
    ) -> Result<()> {
        let within = RECT {
            left: at.x + part.left,
            top: at.y + part.top,
            right: at.x + part.right,
            bottom: at.y + part.bottom,
        };
        let target = Target {
            offset: [at.x as f32, at.y as f32],
            gamma: self.glyphs.gamma,
            contrast: self.glyphs.contrast,
            ..Target::default()
        };
        let [r, g, b, a] = ground.0.map(|part| f32::from(part) / 255.0);
        self.boxes.clear();
        self.gpu
            .aim(texture, within, target, [r * a, g * a, b * a, a])?;
        let [x, y] = [part.left as f32, part.top as f32];
        let whole = rect(x, y, part.right as f32 - x, part.bottom as f32 - y);
        for paint in paints {
            match &paint.what {
                What::Shape(shape) => self.shape(shape, &paint.clip, whole)?,
                What::Text(text) => self.text(text, &paint.clip, whole)?,
                What::Picture(picture) => self.picture(picture, &paint.clip, whole)?,
            }
        }
        self.flush()
    }

    fn put(&mut self, over: Rect, whole: Rect, it: Box) -> Result<()> {
        let [x, y, width, height] = it.clip;
        let shows = over.both(rect(x, y, width, height)).both(whole);
        if shows.is_empty() {
            return Ok(());
        }
        if self.boxes.len() == BATCH {
            self.flush()?;
        }
        self.boxes.push(Box {
            reach: [
                shows.x.floor(),
                shows.y.floor(),
                shows.right().ceil(),
                shows.bottom().ceil(),
            ],
            ..it
        });
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        if self.boxes.is_empty() {
            return Ok(());
        }
        let picture = self.from.and_then(|id| self.pictures.get(&id));
        self.gpu.draw(&self.boxes, &self.glyphs.view, picture)?;
        self.boxes.clear();
        Ok(())
    }

    fn shape(&mut self, shape: &Shape, clip: &Round, whole: Rect) -> Result<()> {
        let [top, bottom] = shape.fill.map(|color| color.0);
        let soft = shape.soft > 0.0;
        let it = Box {
            top,
            bottom,
            edge: shape.border_color.0,
            border: shape.border,
            soft: shape.soft,
            kind: if soft { SHADOW } else { SHAPE },
            ..boxed(&shape.at, clip)
        };
        self.put(shape.at.rect.inset(-3.0 * shape.soft), whole, it)
    }

    fn text(&mut self, text: &Text, clip: &Round, whole: Rect) -> Result<()> {
        let shows = clip.rect.both(whole);
        for glyph in text.glyphs.iter() {
            let (x, y) = (text.at.x + glyph.x, text.at.y + glyph.y);
            // A line of a long file runs far past the edge. Nothing drawn
            // reaches further than this from its start.
            let far = text.size * 4.0;
            if x + far < shows.x || x - far > shows.right() {
                continue;
            }
            let quarter = ((x - x.floor()) * 4.0) as u8;
            let mut stamp = self.glyphs.stamp(&text.font, glyph.id, text.size, quarter);
            if let Err(None) = stamp {
                self.flush()?;
                self.glyphs.clear();
                stamp = self.glyphs.stamp(&text.font, glyph.id, text.size, quarter);
            }
            let stamp = match stamp {
                Ok(Some(stamp)) => stamp,
                // Nothing to draw, or larger than all the room there is.
                Ok(None) | Err(None) => continue,
                Err(Some(error)) => return Err(error),
            };
            let at = rect(
                x.floor() + stamp.at[0] as f32,
                y.round() + stamp.at[1] as f32,
                stamp.size[0] as f32,
                stamp.size[1] as f32,
            );
            let it = Box {
                top: text.color.0,
                from: stamp.from.map(|from| from as f32),
                kind: if stamp.colour { COLOUR_GLYPH } else { GLYPH },
                ..boxed(&at.into(), clip)
            };
            self.put(at, whole, it)?;
        }
        Ok(())
    }

    fn picture(&mut self, picture: &Picture, clip: &Round, whole: Rect) -> Result<()> {
        let id = picture.pixels.id;
        if self.from != Some(id) {
            self.flush()?;
            self.from = Some(id);
        }
        if !self.pictures.contains_key(&id) {
            let view = self.kept(&picture.pixels)?;
            self.pictures.insert(id, view);
        }
        let it = Box {
            top: picture.tint.0,
            kind: match picture.pixels.data {
                Data::Mask(_) => MASK,
                Data::Colour(_) => PICTURE,
            },
            ..boxed(&picture.at, clip)
        };
        self.put(picture.at.rect, whole, it)
    }

    fn kept(&self, pixels: &Pixels) -> Result<ID3D11ShaderResourceView> {
        let (format, data) = match &pixels.data {
            Data::Mask(data) => (DXGI_FORMAT_R8_UNORM, data),
            Data::Colour(data) => (DXGI_FORMAT_R8G8B8A8_UNORM, data),
        };
        let size = [pixels.width, pixels.height];
        Ok(self.gpu.texture(size, format, Some(data))?.1)
    }
}

fn boxed(at: &Round, clip: &Round) -> Box {
    let parts = |it: &Round| [it.rect.x, it.rect.y, it.rect.width, it.rect.height];
    Box {
        reach: [0.0; 4],
        at: parts(at),
        radii: at.radii,
        clip: parts(clip),
        clip_radii: clip.radii,
        top: [0; 4],
        bottom: [0; 4],
        edge: [0; 4],
        from: [0.0; 2],
        border: 0.0,
        soft: 0.0,
        kind: SHAPE,
    }
}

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

#[cfg(test)]
mod tests {
    use gui::cpu::Cpu;
    use gui::paint::{Frame, Layer};
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
    use windows::Win32::Graphics::Direct3D11::*;

    use super::*;

    /// What is drawn, as rows of red, green, blue and alpha. On the
    /// processor, so that it comes out the same on every machine.
    fn drawn(frame: &Frame) -> Result<Vec<u8>> {
        let mut painter = Painter::new(Gpu::on(D3D_DRIVER_TYPE_WARP)?)?;
        let [Layer::Paint(paints)] = &frame.layers[..] else {
            panic!("one layer");
        };
        let size = [frame.width, frame.height];
        let (texture, _) = painter
            .gpu
            .texture(size, DXGI_FORMAT_R8G8B8A8_UNORM, None)?;
        let whole = RECT {
            right: size[0] as i32,
            bottom: size[1] as i32,
            ..RECT::default()
        };
        painter.draw(
            &texture,
            POINT::default(),
            whole,
            frame.ground,
            paints.iter(),
        )?;
        // SAFETY: a texture of ours, copied to one the processor may read,
        // whose rows are as long as it says.
        unsafe {
            let mut about = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut about);
            about.Usage = D3D11_USAGE_STAGING;
            about.BindFlags = 0;
            about.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            let mut read = None;
            painter
                .gpu
                .device
                .CreateTexture2D(&about, None, Some(&mut read))?;
            let read = read.expect("a texture was made");
            let context = &painter.gpu.context;
            context.CopyResource(&read, &texture);
            let mut at = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&read, 0, D3D11_MAP_READ, 0, Some(&mut at))?;
            let rows = (0..size[1] as usize).flat_map(|row| {
                let start = at.pData.cast::<u8>().add(row * at.RowPitch as usize);
                std::slice::from_raw_parts(start, size[0] as usize * 4).to_vec()
            });
            Ok(rows.collect())
        }
    }

    /// Both painters draw a frame alike, so a picture made without a window
    /// speaks for what the window shows. Letters are the system's own here
    /// and so left out.
    #[test]
    fn it_draws_what_the_painter_without_a_window_draws() {
        let round = |x, y, radius: f32| Round {
            rect: rect(x, y, 56.0, 40.0),
            radii: [radius, radius / 2.0, 0.0, radius],
        };
        let whole = Round::from(rect(0.0, 0.0, 256.0, 128.0));
        let shape = |at, fill, border, soft| {
            What::Shape(Shape {
                at,
                fill,
                border,
                border_color: Rgba([255, 255, 255, 90]),
                soft,
            })
        };
        let (red, blue) = (Rgba::hex(0xC83232), Rgba([40, 80, 220, 160]));
        let mask = Pixels::new(16, 16, Data::Mask((0..=255).collect()));
        let colour = |side: u32| {
            let pixels = (0..side * side).flat_map(|at| [(at % 200) as u8, 60, 20, 200]);
            Pixels::new(side, side, Data::Colour(pixels.collect()))
        };
        let picture = |x, y, side: f32, radius, pixels, tint| {
            What::Picture(Picture {
                at: Round {
                    rect: rect(x, y, side, side),
                    radii: [radius; 4],
                },
                pixels,
                tint,
            })
        };
        let faded = Rgba([255, 255, 255, 128]);
        let whats = [
            (whole, shape(round(8.0, 8.0, 12.0), [red; 2], 0.0, 0.0)),
            (whole, shape(round(72.0, 8.0, 12.0), [red, blue], 2.0, 0.0)),
            (
                whole,
                shape(round(136.0, 8.5, 30.0), [Rgba::CLEAR; 2], 1.0, 0.0),
            ),
            // Square: the other painter takes a round corner's edge to be
            // straight, which is a few levels off.
            (whole, shape(round(8.0, 72.0, 0.0), [blue; 2], 0.0, 5.0)),
            // Cut by a round clip that ends inside it.
            (
                round(92.0, 60.0, 16.0),
                shape(round(80.0, 56.0, 0.0), [red; 2], 0.0, 0.0),
            ),
            (whole, picture(160.0, 60.0, 16.0, 0.0, mask, red)),
            (whole, picture(184.0, 60.0, 16.0, 0.0, colour(16), faded)),
            (
                whole,
                picture(208.0, 60.0, 32.0, 10.0, colour(32), Rgba::WHITE),
            ),
        ];
        let paints = whats.map(|(clip, what)| Paint { clip, what });
        let frame = Frame {
            width: 256,
            height: 128,
            ground: Rgba::hex(0x202024),
            layers: vec![Layer::Paint(paints.into())],
            breaths: Vec::new(),
        };
        let ours = drawn(&frame).expect("the system's own renderer draws");
        let plain = Cpu::default().draw(&frame).pixels;
        let mut far: Vec<_> = ours
            .iter()
            .zip(&plain)
            .enumerate()
            .filter(|(_, (one, other))| one.abs_diff(**other) > 4)
            .map(|(at, (one, other))| (at / 4 % 256, at / 1024, *one, *other))
            .collect();
        far.dedup_by_key(|it| (it.0, it.1));
        assert!(
            far.is_empty(),
            "{} pixels differ: {:?}",
            far.len(),
            &far[..far.len().min(20)]
        );
    }
}

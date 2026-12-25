//! The painter: a [`gui::paint`] list drawn into a layer with Metal, in
//! order, from one buffer of quads.

use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{Arc, Weak};

use gui::geom::{Point, Rect, rect};
use gui::paint::{Data, Paint, Picture, Pixels, Rgba, Shape, Text, What};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::*;
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
use rustc_hash::FxHashMap;

use crate::glyphs::{Fonts, Ink, Letter, STEPS};

type Device = Retained<ProtocolObject<dyn MTLDevice>>;
type Texture = Retained<ProtocolObject<dyn MTLTexture>>;

/// A picture up to this many pixels across is kept with the letters, so a
/// screen full of icons is still drawn in one go.
const SMALL: u32 = 128;

/// What every window draws with. Letters and pictures are kept once for all.
pub struct Gpu {
    pub device: Device,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pipeline: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    fonts: RefCell<Fonts>,
    masks: RefCell<Atlas>,
    colours: RefCell<Atlas>,
    pictures: RefCell<FxHashMap<u64, (Weak<Pixels>, Texture)>>,
}

/// Small pictures side by side in one texture. A full one is left to the
/// frames still being drawn from it, and a new one begun.
struct Atlas {
    format: MTLPixelFormat,
    texture: Texture,
    kept: FxHashMap<Key, Option<Tile>>,
    /// The row being filled: where the next goes, and how tall the row is.
    next: (usize, usize),
    tall: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Letter {
        font: u64,
        size: u32,
        glyph: u32,
        step: u8,
        ink: Ink,
    },
    Picture(u64),
}

#[derive(Clone, Copy)]
struct Tile {
    from: [f32; 4],
    left: i32,
    top: i32,
    colour: bool,
}

/// `Paint` in paint.metal.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PaintData {
    clip: [f32; 4],
    clip_radii: [f32; 4],
    at: [f32; 4],
    radii: [f32; 4],
    top: [f32; 4],
    bottom: [f32; 4],
    edge: [f32; 4],
    border: f32,
    soft: f32,
    unused: [f32; 2],
}

/// `Quad` in paint.metal.
#[repr(C)]
#[derive(Clone, Copy)]
struct Quad {
    at: [f32; 4],
    from: [f32; 4],
    paint: u32,
    kind: Kind,
    unused: [u32; 2],
}

#[repr(u32)]
#[derive(Clone, Copy)]
enum Kind {
    Shape,
    Shadow,
    Mask,
    Colour,
    OwnMask,
    OwnColour,
    Emoji,
}

/// Everything a layer draws, ready for the card.
#[derive(Default)]
struct Drawing {
    paints: Vec<PaintData>,
    quads: Vec<Quad>,
    /// Where the pictures too big to share a texture come in: the first quad
    /// drawn with each.
    own: Vec<(usize, Texture)>,
}

/// An atlas filled up part way through a frame.
struct Full;

impl Gpu {
    pub(crate) fn new() -> Self {
        let device = MTLCreateSystemDefaultDevice().expect("every Mac macOS runs on has Metal");
        let source = NSString::from_str(include_str!("paint.metal"));
        let library = device
            .newLibraryWithSource_options_error(&source, None)
            .unwrap_or_else(|error| panic!("the shader does not compile: {error}"));
        let function = |name| library.newFunctionWithName(&NSString::from_str(name));
        let how = MTLRenderPipelineDescriptor::new();
        how.setVertexFunction(function("corner").as_deref());
        how.setFragmentFunction(function("colour_of").as_deref());
        let target = unsafe { how.colorAttachments().objectAtIndexedSubscript(0) };
        target.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        target.setBlendingEnabled(true);
        target.setSourceRGBBlendFactor(MTLBlendFactor::One);
        target.setSourceAlphaBlendFactor(MTLBlendFactor::One);
        target.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
        target.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
        let pipeline = device
            .newRenderPipelineStateWithDescriptor_error(&how)
            .unwrap_or_else(|error| panic!("the shader does not link: {error}"));
        Self {
            queue: device
                .newCommandQueue()
                .expect("a Metal device has a queue"),
            pipeline,
            fonts: RefCell::default(),
            masks: RefCell::new(Atlas::new(&device, MTLPixelFormat::R8Unorm, 1024)),
            colours: RefCell::new(Atlas::new(&device, MTLPixelFormat::RGBA8Unorm, 512)),
            pictures: RefCell::default(),
            device,
        }
    }

    /// One for the whole process, made with the first window.
    pub fn shared() -> Rc<Self> {
        thread_local!(static SHARED: RefCell<Option<Rc<Gpu>>> = const { RefCell::new(None) });
        SHARED.with_borrow_mut(|it| it.get_or_insert_with(|| Rc::new(Self::new())).clone())
    }

    /// Draws `paints` over `ground` into the layer's next picture, which has
    /// the part of the frame from `from` on, as large as the picture is. It
    /// shows with the Core Animation transaction under way, so what it draws
    /// and where the window's views stand change in the same step. False when
    /// the layer had none to give, as while the display sleeps.
    pub fn draw(&self, layer: &CAMetalLayer, from: Point, ground: Rgba, paints: &[Paint]) -> bool {
        // A picture lent and not given back is kept from the layer, which then
        // makes another.
        autoreleasepool(|_| {
            let Some(drawable) = layer.nextDrawable() else {
                return false;
            };
            let commands = self.encode(&drawable.texture(), from, ground, paints);
            commands.commit();
            commands.waitUntilScheduled();
            drawable.present();
            true
        })
    }

    fn encode(
        &self,
        target: &ProtocolObject<dyn MTLTexture>,
        from: Point,
        ground: Rgba,
        paints: &[Paint],
    ) -> Retained<ProtocolObject<dyn MTLCommandBuffer>> {
        let drawing = self.prepare(paints);
        let commands = self.queue.commandBuffer().expect("a queue gives commands");
        let pass = MTLRenderPassDescriptor::new();
        let into = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
        into.setTexture(Some(target));
        into.setLoadAction(MTLLoadAction::Clear);
        into.setStoreAction(MTLStoreAction::Store);
        let [red, green, blue, alpha] = premultiplied(ground).map(f64::from);
        into.setClearColor(MTLClearColor {
            red,
            green,
            blue,
            alpha,
        });
        let encoder = commands
            .renderCommandEncoderWithDescriptor(&pass)
            .expect("a pass with a target encodes");
        if !drawing.quads.is_empty() {
            let (width, height) = (target.width() as f32, target.height() as f32);
            let shows = [from.x, from.y, width, height];
            let quads = self.buffer(&drawing.quads);
            let paints = self.buffer(&drawing.paints);
            encoder.setRenderPipelineState(&self.pipeline);
            unsafe {
                encoder.setVertexBuffer_offset_atIndex(Some(&quads), 0, 0);
                encoder.setVertexBytes_length_atIndex(NonNull::from(&shows).cast(), 16, 2);
                encoder.setFragmentBuffer_offset_atIndex(Some(&paints), 0, 0);
                encoder.setFragmentTexture_atIndex(Some(&self.masks.borrow().texture), 0);
                encoder.setFragmentTexture_atIndex(Some(&self.colours.borrow().texture), 1);
            }
            let draw = |from: usize, to: usize| {
                if from < to {
                    unsafe {
                        encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                            MTLPrimitiveType::TriangleStrip,
                            0,
                            4,
                            to - from,
                            from,
                        );
                    }
                }
            };
            let mut from = 0;
            for (at, texture) in &drawing.own {
                draw(from, *at);
                unsafe { encoder.setFragmentTexture_atIndex(Some(texture), 2) };
                from = *at;
            }
            draw(from, drawing.quads.len());
        }
        encoder.endEncoding();
        commands
    }

    fn buffer<T: Copy>(&self, of: &[T]) -> Retained<ProtocolObject<dyn MTLBuffer>> {
        let bytes = NonNull::from(of).cast();
        unsafe {
            self.device.newBufferWithBytes_length_options(
                bytes,
                size_of_val(of),
                MTLResourceOptions::StorageModeShared,
            )
        }
        .expect("room for a frame")
    }

    fn prepare(&self, paints: &[Paint]) -> Drawing {
        self.pictures
            .borrow_mut()
            .retain(|_, (pixels, _)| pixels.strong_count() > 0);
        loop {
            if let Ok(drawing) = self.lay_out(paints) {
                return drawing;
            }
        }
    }

    /// Fails where an atlas had to be begun anew, since what was laid out
    /// before points into the old one.
    fn lay_out(&self, paints: &[Paint]) -> Result<Drawing, Full> {
        let mut out = Drawing::default();
        for paint in paints {
            let clip = paint.clip;
            let mut data = PaintData {
                clip: four(clip.rect),
                clip_radii: clip.radii,
                ..PaintData::default()
            };
            let index = out.paints.len() as u32;
            match &paint.what {
                What::Shape(shape) => out.shape(shape, &mut data, index),
                What::Text(text) => {
                    data.top = straight(text.color);
                    self.text(text, clip.rect, index, &mut out)?;
                }
                What::Picture(picture) => {
                    data.top = straight(picture.tint);
                    data.at = four(picture.at.rect);
                    data.radii = picture.at.radii;
                    self.picture(picture, index, &mut out)?;
                }
            }
            out.paints.push(data);
        }
        Ok(out)
    }

    fn text(&self, text: &Text, clip: Rect, paint: u32, out: &mut Drawing) -> Result<(), Full> {
        let ink = Ink::of(text.color);
        for glyph in text.glyphs.iter() {
            let (x, y) = (text.at.x + glyph.x, (text.at.y + glyph.y).round());
            // Twice its size either way holds any glyph but a ligature many
            // letters long, which none of the fonts here has.
            let reach = 2.0 * text.size;
            if y + reach < clip.y || y - reach > clip.bottom() {
                continue;
            }
            if x + reach < clip.x || x - reach > clip.right() {
                continue;
            }
            let quarters = (x * STEPS).round();
            let whole = (quarters / STEPS).floor();
            let step = (quarters - whole * STEPS) as u8;
            let Some(tile) = self.letter(text, glyph.id, step, ink)? else {
                continue;
            };
            out.quads.push(Quad {
                at: [
                    whole + tile.left as f32,
                    y + tile.top as f32,
                    tile.from[2],
                    tile.from[3],
                ],
                from: tile.from,
                paint,
                kind: if tile.colour { Kind::Emoji } else { Kind::Mask },
                unused: [0; 2],
            });
        }
        Ok(())
    }

    fn letter(&self, text: &Text, glyph: u32, step: u8, ink: Ink) -> Result<Option<Tile>, Full> {
        let (font, size) = (&text.font, text.size);
        let key = Key::Letter {
            font: font.id,
            size: size.to_bits(),
            glyph,
            step,
            ink,
        };
        if let Some(tile) = self.masks.borrow().kept.get(&key) {
            return Ok(*tile);
        }
        if let Some(tile) = self.colours.borrow().kept.get(&key) {
            return Ok(*tile);
        }
        let Some(letter) = self.fonts.borrow_mut().draw(font, size, glyph, step, ink) else {
            self.masks.borrow_mut().kept.insert(key, None);
            return Ok(None);
        };
        let atlas = if letter.colour {
            &self.colours
        } else {
            &self.masks
        };
        atlas
            .borrow_mut()
            .keep(&self.device, key, &letter)
            .map(Some)
    }

    fn picture(&self, picture: &Picture, paint: u32, out: &mut Drawing) -> Result<(), Full> {
        let pixels = &picture.pixels;
        let at = picture.at.rect;
        let whole = at.x.fract() == 0.0 && at.y.fract() == 0.0;
        let as_it_is = at.width == pixels.width as f32 && at.height == pixels.height as f32;
        let plain = picture.at.radii == [0.0; 4] && whole && as_it_is;
        if plain && pixels.width.max(pixels.height) <= SMALL {
            let key = Key::Picture(pixels.id);
            let (atlas, kind, colour, bytes) = match &pixels.data {
                Data::Mask(bytes) => (&self.masks, Kind::Mask, false, bytes),
                Data::Colour(bytes) => (&self.colours, Kind::Colour, true, bytes),
            };
            let kept = atlas.borrow().kept.get(&key).copied().flatten();
            let tile = match kept {
                Some(tile) => tile,
                None => {
                    let letter = Letter {
                        pixels: bytes.clone(),
                        width: pixels.width as usize,
                        height: pixels.height as usize,
                        left: 0,
                        top: 0,
                        colour,
                    };
                    atlas.borrow_mut().keep(&self.device, key, &letter)?
                }
            };
            out.quads.push(Quad {
                at: four(at),
                from: tile.from,
                paint,
                kind,
                unused: [0; 2],
            });
            return Ok(());
        }
        out.own.push((out.quads.len(), self.own(pixels)));
        out.quads.push(Quad {
            at: four(at),
            from: [0.0, 0.0, 1.0, 1.0],
            paint,
            kind: match pixels.data {
                Data::Mask(_) => Kind::OwnMask,
                Data::Colour(_) => Kind::OwnColour,
            },
            unused: [0; 2],
        });
        Ok(())
    }

    /// A picture's own texture.
    fn own(&self, pixels: &Arc<Pixels>) -> Texture {
        let mut kept = self.pictures.borrow_mut();
        let make = || {
            let (format, each, bytes) = match &pixels.data {
                Data::Mask(bytes) => (MTLPixelFormat::R8Unorm, 1, bytes),
                Data::Colour(bytes) => (MTLPixelFormat::RGBA8Unorm, 4, bytes),
            };
            let (width, height) = (pixels.width as usize, pixels.height as usize);
            let made = texture(&self.device, format, width, height);
            fill(&made, (0, 0), width, height, each, bytes);
            (Arc::downgrade(pixels), made)
        };
        kept.entry(pixels.id).or_insert_with(make).1.clone()
    }
}

impl Drawing {
    fn shape(&mut self, shape: &Shape, data: &mut PaintData, paint: u32) {
        data.at = four(shape.at.rect);
        data.radii = shape.at.radii;
        data.top = straight(shape.fill[0]);
        data.bottom = straight(shape.fill[1]);
        data.edge = straight(shape.border_color);
        data.border = shape.border;
        data.soft = shape.soft;
        // Where its softened edge ends: half a pixel out, or three deviations.
        let (kind, reach) = match shape.soft > 0.0 {
            true => (Kind::Shadow, (3.0 * shape.soft).ceil()),
            false => (Kind::Shape, 1.0),
        };
        let at = shape.at.rect;
        self.quads.push(Quad {
            at: four(rect(
                at.x - reach,
                at.y - reach,
                at.width + 2.0 * reach,
                at.height + 2.0 * reach,
            )),
            from: [0.0; 4],
            paint,
            kind,
            unused: [0; 2],
        });
    }
}

impl Atlas {
    fn new(device: &ProtocolObject<dyn MTLDevice>, format: MTLPixelFormat, side: usize) -> Self {
        Self {
            format,
            texture: texture(device, format, side, side),
            kept: FxHashMap::default(),
            next: (0, 0),
            tall: 0,
        }
    }

    fn keep(
        &mut self,
        device: &ProtocolObject<dyn MTLDevice>,
        key: Key,
        what: &Letter,
    ) -> Result<Tile, Full> {
        let side = self.texture.width();
        if self.next.0 + what.width > side {
            self.next = (0, self.next.1 + self.tall);
            self.tall = 0;
        }
        if self.next.1 + what.height > side || what.width > side {
            // Twice as big each time up to a size any screen's letters fit
            // in; a frame that needs more than that shows a letter too big.
            let side = (side * 2).min(8192).max(what.width.next_power_of_two());
            *self = Self::new(device, self.format, side);
            return Err(Full);
        }
        let at = self.next;
        fill(
            &self.texture,
            at,
            what.width,
            what.height,
            if what.colour { 4 } else { 1 },
            &what.pixels,
        );
        self.next.0 += what.width;
        self.tall = self.tall.max(what.height);
        let tile = Tile {
            from: [
                at.0 as f32,
                at.1 as f32,
                what.width as f32,
                what.height as f32,
            ],
            left: what.left,
            top: what.top,
            colour: what.colour,
        };
        self.kept.insert(key, Some(tile));
        Ok(tile)
    }
}

fn texture(
    device: &ProtocolObject<dyn MTLDevice>,
    format: MTLPixelFormat,
    width: usize,
    height: usize,
) -> Texture {
    let how = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            format,
            width.max(1),
            height.max(1),
            false,
        )
    };
    device
        .newTextureWithDescriptor(&how)
        .expect("room for a texture")
}

fn fill(
    texture: &Texture,
    at: (usize, usize),
    width: usize,
    height: usize,
    each: usize,
    bytes: &[u8],
) {
    assert!(bytes.len() >= width * height * each);
    if width == 0 || height == 0 {
        return;
    }
    let region = MTLRegion {
        origin: MTLOrigin {
            x: at.0,
            y: at.1,
            z: 0,
        },
        size: MTLSize {
            width,
            height,
            depth: 1,
        },
    };
    unsafe {
        texture.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
            region,
            0,
            NonNull::from(bytes).cast(),
            width * each,
        );
    }
}

fn four(rect: Rect) -> [f32; 4] {
    [rect.x, rect.y, rect.width, rect.height]
}

fn straight(color: Rgba) -> [f32; 4] {
    color.0.map(|part| f32::from(part) / 255.0)
}

fn premultiplied(color: Rgba) -> [f32; 4] {
    let [r, g, b, a] = straight(color);
    [r * a, g * a, b * a, a]
}

#[cfg(test)]
mod tests {
    use gui::cpu::Cpu;
    use gui::geom::Round;
    use gui::paint::{Frame, Layer};

    use super::*;

    /// Reads back what is drawn into a texture.
    fn drawn(gpu: &Gpu, frame: &Frame) -> Vec<u8> {
        let (width, height) = (frame.width as usize, frame.height as usize);
        let how = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                MTLPixelFormat::BGRA8Unorm,
                width,
                height,
                false,
            )
        };
        how.setUsage(MTLTextureUsage::RenderTarget);
        let target = gpu.device.newTextureWithDescriptor(&how).expect("room");
        let [Layer::Paint(paints)] = &frame.layers[..] else {
            panic!("one layer");
        };
        let commands = gpu.encode(&target, Point::default(), frame.ground, paints);
        commands.commit();
        commands.waitUntilCompleted();
        let mut pixels = vec![0; width * height * 4];
        unsafe {
            target.getBytes_bytesPerRow_fromRegion_mipmapLevel(
                NonNull::from(&mut pixels[..]).cast(),
                width * 4,
                MTLRegion {
                    origin: MTLOrigin { x: 0, y: 0, z: 0 },
                    size: MTLSize {
                        width,
                        height,
                        depth: 1,
                    },
                },
                0,
            );
        }
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        pixels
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
        let (metal, plain) = (
            drawn(&Gpu::new(), &frame),
            Cpu::default().draw(&frame).pixels,
        );
        let mut far: Vec<_> = metal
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

//! Glyphs as DirectWrite draws them, kept in one texture.
//!
//! They are drawn white, once for each quarter of a pixel they can start at,
//! and coloured as they are put on screen. Emoji keep their own colours.

use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::sync::Arc;

use gui::paint::Font;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, DWRITE_E_NOCOLOR};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D11::{ID3D11ShaderResourceView, ID3D11Texture2D};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::core::{IUnknown, IUnknown_Vtbl, Interface, Result, implement, interface};
use windows_numerics::{Matrix3x2, Vector2};

use crate::gpu::Gpu;

/// Room for a few thousand glyphs. A screen shows some hundreds; when it is
/// full everything is let go and what is on screen drawn again.
const SIDE: u32 = 2048;

/// By font, glyph, size and quarter of a pixel across.
type Which = (u64, u32, u32, u8);

/// A glyph in the texture.
#[derive(Clone, Copy)]
pub struct Stamp {
    /// Its corner from the whole pixel its start is in.
    pub at: [i32; 2],
    pub size: [u32; 2],
    pub from: [u32; 2],
    pub colour: bool,
}

pub struct Glyphs {
    pub view: ID3D11ShaderResourceView,
    /// How this display wants grey glyphs thickened: `gamma` and `contrast`
    /// in `paint.hlsl`.
    pub gamma: [f32; 4],
    pub contrast: f32,
    /// None for a glyph with nothing to draw, a space.
    stamps: HashMap<Which, Option<Stamp>>,
    faces: HashMap<u64, IDWriteFontFace3>,
    room: Room,
    write: IDWriteFactory6,
    loader: IDWriteInMemoryFontFileLoader,
    draw: ID2D1DeviceContext7,
    white: ID2D1SolidColorBrush,
}

/// Rows of glyphs, each as tall as its tallest.
#[derive(Default)]
struct Room {
    x: u32,
    y: u32,
    tall: u32,
}

impl Room {
    /// None when it is full.
    fn take(&mut self, size: [u32; 2]) -> Option<[u32; 2]> {
        if self.x + size[0] > SIDE {
            (self.x, self.y, self.tall) = (0, self.y + self.tall, 0);
        }
        if self.y + size[1] > SIDE || size[0] > SIDE {
            return None;
        }
        let at = [self.x, self.y];
        self.x += size[0];
        self.tall = self.tall.max(size[1]);
        Some(at)
    }
}

/// Keeps a font's file while DirectWrite reads it, so it need not be copied.
#[interface("6f7f0c86-5f63-4a4e-9d3a-0a2a5a5d5a11")]
unsafe trait IHoldsFile: IUnknown {}

#[implement(IHoldsFile)]
struct HoldsFile(#[allow(dead_code)] Arc<dyn AsRef<[u8]> + Send + Sync>);

impl IHoldsFile_Impl for HoldsFile_Impl {}

/// The four numbers a grey glyph's coverage is put right with for gamma 1.0,
/// 1.1 and so on to 2.2, as Direct2D has them.
const GAMMAS: [[f32; 4]; 13] = [
    [0.0000, 0.0000, 0.0000, 0.0000],
    [0.0166, -0.0807, 0.2227, -0.0751],
    [0.0350, -0.1760, 0.4325, -0.1370],
    [0.0543, -0.2821, 0.6302, -0.1876],
    [0.0739, -0.3963, 0.8167, -0.2287],
    [0.0933, -0.5161, 0.9926, -0.2616],
    [0.1121, -0.6395, 1.1588, -0.2877],
    [0.1300, -0.7649, 1.3159, -0.3080],
    [0.1469, -0.8911, 1.4644, -0.3234],
    [0.1627, -1.0170, 1.6051, -0.3347],
    [0.1773, -1.1420, 1.7385, -0.3426],
    [0.1908, -1.2652, 1.8650, -0.3476],
    [0.2031, -1.3864, 1.9851, -0.3501],
];

impl Glyphs {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        // SAFETY: factory and device calls with everything they borrow alive.
        unsafe {
            let write: IDWriteFactory6 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let loader = write.CreateInMemoryFontFileLoader()?;
            write.RegisterFontFileLoader(&loader)?;
            let factory: ID2D1Factory8 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let device = factory.CreateDevice(&gpu.dxgi())?;
            let draw: ID2D1DeviceContext7 =
                device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let (texture, view) = gpu.texture([SIDE, SIDE], DXGI_FORMAT_B8G8R8A8_UNORM, None)?;
            aim(&draw, &texture)?;
            // Coverage as it is: the shader thickens it, which goes by the
            // colour, and one glyph is drawn in many.
            let plain = write.CreateCustomRenderingParams(
                1.0,
                0.0,
                0.0,
                0.0,
                DWRITE_PIXEL_GEOMETRY_FLAT,
                DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC,
                DWRITE_GRID_FIT_MODE_DEFAULT,
            )?;
            draw.SetTextRenderingParams(&plain);
            draw.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let white = D2D1_COLOR_F {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            };
            let white = draw.CreateSolidColorBrush(&white, None)?;
            let wanted: IDWriteRenderingParams1 = write.CreateRenderingParams()?.cast()?;
            let gamma = (wanted.GetGamma().clamp(1.0, 2.2) * 10.0).round() as usize - 10;
            // From sums over 0 to 255 to ones over 0 to 1.
            let [a, b] = [65536.0 / (255.0 * 255.0), 256.0 / 255.0];
            let [x, y, z, w] = GAMMAS[gamma];
            Ok(Self {
                view,
                gamma: [x * a, y * b, z * a, w * b],
                contrast: wanted.GetGrayscaleEnhancedContrast(),
                stamps: HashMap::new(),
                faces: HashMap::new(),
                room: Room::default(),
                write,
                loader,
                draw,
                white,
            })
        }
    }

    /// Lets go of every glyph.
    pub fn clear(&mut self) {
        self.stamps.clear();
        self.room = Room::default();
    }

    /// Lets go of the fonts no window draws with.
    pub fn keep(&mut self, used: impl Fn(u64) -> bool) {
        self.faces.retain(|font, _| used(*font));
    }

    /// A glyph, drawn if it was not yet. `Err(None)` when there is no room
    /// left for it.
    pub fn stamp(
        &mut self,
        font: &Font,
        glyph: u32,
        size: f32,
        quarter: u8,
    ) -> std::result::Result<Option<Stamp>, Option<windows::core::Error>> {
        let which = (font.id, glyph, size.to_bits(), quarter);
        if let Some(stamp) = self.stamps.get(&which) {
            return Ok(*stamp);
        }
        let face = match self.faces.get(&font.id) {
            Some(face) => face.clone(),
            None => {
                let face = self.face(font)?;
                self.faces.insert(font.id, face.clone());
                face
            }
        };
        let stamp = self.drawn(&face, font.lean, glyph, size, quarter)?;
        self.stamps.insert(which, stamp);
        Ok(stamp)
    }

    fn face(&self, font: &Font) -> Result<IDWriteFontFace3> {
        let file = (*font.file).as_ref();
        let holds: IHoldsFile = HoldsFile(font.file.clone()).into();
        let holds: IUnknown = holds.into();
        let axes: Vec<_> = font
            .axes
            .iter()
            .map(|(tag, value)| DWRITE_FONT_AXIS_VALUE {
                axisTag: DWRITE_FONT_AXIS_TAG(u32::from_le_bytes(*tag)),
                value: *value,
            })
            .collect();
        // SAFETY: `holds` keeps the file's bytes for as long as DirectWrite
        // keeps `holds`.
        unsafe {
            let file = self.loader.CreateInMemoryFontFileReference(
                &self.write,
                file.as_ptr().cast(),
                file.len() as u32,
                &holds,
            )?;
            let reference = self.write.CreateFontFaceReference(
                &file,
                font.face,
                DWRITE_FONT_SIMULATIONS_NONE,
                &axes,
            )?;
            reference.CreateFontFace()?.cast()
        }
    }

    fn drawn(
        &mut self,
        face: &IDWriteFontFace3,
        lean: f32,
        glyph: u32,
        size: f32,
        quarter: u8,
    ) -> std::result::Result<Option<Stamp>, Option<windows::core::Error>> {
        let id = glyph as u16;
        let mut run = DWRITE_GLYPH_RUN {
            // SAFETY: a borrowed copy of the face, never let go of; the run
            // does not outlive it.
            fontFace: ManuallyDrop::new(Some(unsafe { std::mem::transmute_copy(face) })),
            fontEmSize: size,
            glyphCount: 1,
            glyphIndices: &id,
            ..Default::default()
        };
        run.isSideways = false.into();
        let start = f32::from(quarter) / 4.0;
        // Leans to the right as it goes up, about the baseline.
        let leant = |at: Vector2| Matrix3x2 {
            M11: 1.0,
            M12: 0.0,
            M21: -lean.to_radians().tan(),
            M22: 1.0,
            M31: at.X,
            M32: at.Y,
        };
        let way = DWRITE_MEASURING_MODE_NATURAL;
        // SAFETY: drawing calls on our own context, with a run that is whole.
        unsafe {
            let draw = &self.draw;
            draw.SetTransform(&leant(Vector2 { X: start, Y: 0.0 }));
            let reach = draw.GetGlyphRunWorldBounds(Vector2::default(), &run, way)?;
            if reach.right <= reach.left || reach.bottom <= reach.top {
                return Ok(None);
            }
            // A pixel more than the outline on each side: smoothing spreads.
            let [left, top] = [reach.left, reach.top].map(|low| low.floor() as i32 - 1);
            let [right, bottom] = [reach.right, reach.bottom].map(|high| high.ceil() as i32 + 1);
            let size = [(right - left) as u32, (bottom - top) as u32];
            let from = self.room.take(size).ok_or(None)?;
            let formats = DWRITE_GLYPH_IMAGE_FORMATS_COLR
                | DWRITE_GLYPH_IMAGE_FORMATS_SVG
                | DWRITE_GLYPH_IMAGE_FORMATS_PNG
                | DWRITE_GLYPH_IMAGE_FORMATS_PREMULTIPLIED_B8G8R8A8;
            let colour = face.IsColorFont().as_bool()
                && !self
                    .write
                    .TranslateColorGlyphRun(Vector2::default(), &run, None, formats, way, None, 0)
                    .is_err_and(|error| error.code() == DWRITE_E_NOCOLOR);
            let within = D2D_RECT_F {
                left: from[0] as f32,
                top: from[1] as f32,
                right: (from[0] + size[0]) as f32,
                bottom: (from[1] + size[1]) as f32,
            };
            draw.BeginDraw();
            draw.SetTransform(&Matrix3x2::identity());
            draw.PushAxisAlignedClip(&within, D2D1_ANTIALIAS_MODE_ALIASED);
            draw.Clear(None);
            draw.SetTransform(&leant(Vector2 {
                X: from[0] as f32 - left as f32 + start,
                Y: from[1] as f32 - top as f32,
            }));
            if colour {
                draw.DrawGlyphRunWithColorSupport(
                    Vector2::default(),
                    &run,
                    None,
                    &self.white,
                    None,
                    0,
                    way,
                    D2D1_COLOR_BITMAP_GLYPH_SNAP_OPTION_DEFAULT,
                );
            } else {
                draw.DrawGlyphRun(Vector2::default(), &run, None, &self.white, way);
            }
            draw.SetTransform(&Matrix3x2::identity());
            draw.PopAxisAlignedClip();
            draw.EndDraw(None, None)?;
            Ok(Some(Stamp {
                at: [left, top],
                size,
                from,
                colour,
            }))
        }
    }
}

/// Points a drawing context at a texture.
fn aim(draw: &ID2D1DeviceContext7, texture: &ID3D11Texture2D) -> Result<()> {
    let surface: IDXGISurface = texture.cast()?;
    let about = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
        ..Default::default()
    };
    // SAFETY: the texture was made to be drawn into, on the same device.
    unsafe {
        let bitmap = draw.CreateBitmapFromDxgiSurface(&surface, Some(&about))?;
        draw.SetTarget(&bitmap);
    }
    Ok(())
}

/// Whether an error means the device is gone and all on it with it.
pub fn is_loss(error: &windows::core::Error) -> bool {
    use windows::Win32::Graphics::Dxgi::*;
    [
        D2DERR_RECREATE_TARGET,
        DXGI_ERROR_DEVICE_REMOVED,
        DXGI_ERROR_DEVICE_RESET,
        DXGI_ERROR_DEVICE_HUNG,
        DXGI_ERROR_DRIVER_INTERNAL_ERROR,
    ]
    .contains(&error.code())
}

/// The glyph a font file has for a character.
pub fn glyph_of(file: &[u8], of: char) -> Option<u32> {
    // SAFETY: with no owner named, DirectWrite copies the file.
    unsafe {
        let write: IDWriteFactory6 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED).ok()?;
        let loader = write.CreateInMemoryFontFileLoader().ok()?;
        write.RegisterFontFileLoader(&loader).ok()?;
        let (data, size) = (file.as_ptr().cast(), file.len() as u32);
        let file = loader
            .CreateInMemoryFontFileReference(&write, data, size, None)
            .ok()?;
        let reference = write
            .CreateFontFaceReference(&file, 0, DWRITE_FONT_SIMULATIONS_NONE, &[])
            .ok()?;
        let face = reference.CreateFontFace().ok()?;
        let mut glyph = 0;
        face.GetGlyphIndices(&u32::from(of), 1, &mut glyph).ok()?;
        let _ = write.UnregisterFontFileLoader(&loader);
        (glyph != 0).then_some(u32::from(glyph))
    }
}

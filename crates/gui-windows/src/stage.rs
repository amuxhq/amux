//! Puts frames on screen with DirectComposition.
//!
//! Each layer of paints is a surface of its own and each web page a visual
//! between them. All of a frame, where its pages stand included, reaches the
//! screen in one commit, so a page never trails what is drawn around it. Swap
//! chains would each arrive when they are ready.

use std::cell::RefCell;
use std::rc::Rc;

use gui::geom::{Rect, rect};
use gui::paint::{Breath, FAINTEST, Frame, Layer, PagePlace, Paint, Rgba, What};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE, DXGI_ALPHA_MODE_IGNORE, DXGI_ALPHA_MODE_PREMULTIPLIED,
    DXGI_FORMAT_B8G8R8A8_UNORM,
};
use windows::core::{Interface as _, Result};
use windows_numerics::Matrix3x2;

use crate::app;
use crate::glyphs::is_loss;
use crate::gpu::Gpu;
use crate::painter::Painter;

/// What every window draws with.
pub struct Stage {
    /// Keeps the visuals, and outlives a lost graphics device: only what is
    /// drawn on surfaces goes with that.
    device: IDCompositionDesktopDevice,
    drawing: RefCell<Option<Drawing>>,
}

struct Drawing {
    painter: Painter,
    surfaces: IDCompositionSurfaceFactory,
    /// Tells surfaces of this device from those of one that was lost.
    number: u64,
}

/// What of a window's frame is on screen.
pub struct Scene {
    stage: Rc<Stage>,
    window: usize,
    _target: IDCompositionTarget,
    root: IDCompositionVisual2,
    /// The window's ground, far past its edges. While a window grows, the
    /// system shows its new edge before we have drawn there; this is what is
    /// seen meanwhile.
    ground: Sheet,
    ground_color: Option<Rgba>,
    sheets: Vec<Sheet>,
    /// The visuals in the root, from the bottom, by page or sheet.
    order: Vec<Option<u64>>,
    drawn: Option<Drawn>,
}

struct Drawn {
    frame: Rc<Frame>,
    buttons: Vec<Paint>,
    device: u64,
}

struct Sheet {
    visual: IDCompositionVisual2,
    surface: Option<IDCompositionVirtualSurface>,
    /// What breathes on it, each with what is on its sheet.
    breaths: Vec<(Sheet, Option<Breath>)>,
}

/// A web page's visual, and what clips it.
#[derive(Clone)]
pub struct PageVisual {
    /// Clipped, in the window's own places.
    pub holder: IDCompositionVisual2,
    clip: IDCompositionRectangleClip,
    /// The page draws in this one.
    pub inner: IDCompositionVisual2,
}

/// The side of the ground's surface, and how much it is stretched.
const GROUND: u32 = 16;
const STRETCH: f32 = 2048.0;

impl Stage {
    pub fn new() -> Result<Self> {
        // SAFETY: makes a device that draws nothing by itself.
        let device = unsafe { DCompositionCreateDevice2(None) }?;
        Ok(Self {
            device,
            drawing: RefCell::new(None),
        })
    }

    pub fn page(&self) -> Result<PageVisual> {
        // SAFETY: visuals of our own device.
        unsafe {
            let page = PageVisual {
                holder: self.device.CreateVisual()?,
                clip: self.device.CreateRectangleClip()?,
                inner: self.device.CreateVisual()?,
            };
            page.holder.SetClip(&page.clip)?;
            page.holder.AddVisual(&page.inner, false, None)?;
            Ok(page)
        }
    }

    /// Lets go of a graphics device that was lost, and all drawn on it: no
    /// frame of any window [stands](Scene::stands) then.
    pub fn let_go_if_lost(&self) {
        let mut drawing = self.drawing.borrow_mut();
        if drawing.as_ref().is_some_and(|it| it.painter.gpu.lost()) {
            *drawing = None;
        }
    }

    pub fn commit(&self) {
        // SAFETY: nothing is borrowed. It fails only once the desktop's own
        // compositor is gone, and with it everything on screen.
        let _ = unsafe { self.device.Commit() };
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        if let Some(drawing) = &mut *self.stage.drawing.borrow_mut() {
            drawing.painter.names(self.window, std::iter::empty());
        }
    }
}

impl Scene {
    pub fn new(stage: Rc<Stage>, window: HWND) -> Result<Self> {
        let device = &stage.device;
        // SAFETY: the window is ours and lives as long as its scene.
        unsafe {
            let target = device.CreateTargetForHwnd(window, false)?;
            let root = device.CreateVisual()?;
            target.SetRoot(&root)?;
            let ground = Sheet::new(device)?;
            ground.visual.SetTransform2(&Matrix3x2 {
                M11: STRETCH,
                M12: 0.0,
                M21: 0.0,
                M22: STRETCH,
                // Its soft edges out of sight.
                M31: -STRETCH,
                M32: -STRETCH,
            })?;
            Ok(Self {
                window: window.0 as usize,
                _target: target,
                root,
                ground,
                ground_color: None,
                sheets: Vec::new(),
                order: Vec::new(),
                drawn: None,
                stage: stage.clone(),
            })
        }
    }

    /// Whether the frame it was given last is on screen: one that could not
    /// be drawn is not, nor is any once the graphics device it was drawn on
    /// was lost, whichever window found that out.
    pub fn stands(&self) -> bool {
        let drawing = self.stage.drawing.borrow();
        let drawn = self.drawn.as_ref().map(|drawn| drawn.device);
        drawn.is_some() && drawn == drawing.as_ref().map(|drawing| drawing.number)
    }

    /// Puts a frame on screen, with the window's own buttons on top of its
    /// last layer. False when it could not be drawn: what was there before
    /// stays, and trying again later may do.
    pub fn show(
        &mut self,
        frame: &Rc<Frame>,
        buttons: Vec<Paint>,
        page: impl Fn(u64) -> Option<PageVisual>,
    ) -> bool {
        // The first try finds a lost device, the second has a new one.
        for _ in 0..2 {
            match self.try_show(frame, &buttons, &page) {
                Ok(()) => return true,
                Err(error) => {
                    let mut drawing = self.stage.drawing.borrow_mut();
                    let lost = drawing.as_ref().is_none_or(|it| it.painter.gpu.lost());
                    if !lost && !is_loss(&error) {
                        // Nothing a new device would mend.
                        return false;
                    }
                    *drawing = None;
                }
            }
        }
        false
    }

    fn try_show(
        &mut self,
        frame: &Rc<Frame>,
        buttons: &[Paint],
        page: &impl Fn(u64) -> Option<PageVisual>,
    ) -> Result<()> {
        let stage = self.stage.clone();
        let mut drawing = stage.drawing.borrow_mut();
        let drawing = match &mut *drawing {
            Some(drawing) => drawing,
            none => none.insert(Drawing::new(&stage.device)?),
        };
        let drawn = self.drawn.take();
        let drawn = drawn.filter(|drawn| drawn.device == drawing.number);
        if drawn.is_none() {
            self.ground_color = None;
            for sheet in self.sheets.iter_mut().chain([&mut self.ground]) {
                sheet.surface = None;
                for (sheet, drawn) in &mut sheet.breaths {
                    (sheet.surface, *drawn) = (None, None);
                }
            }
        }
        if self.ground_color != Some(frame.ground) {
            let size = [GROUND; 2];
            self.ground
                .paint(drawing, size, None, frame.ground, std::iter::empty())?;
            self.ground_color = Some(frame.ground);
        }

        let paints = |frame: &Frame| -> usize {
            let layers = frame.layers.iter();
            layers.filter(|it| matches!(it, Layer::Paint(_))).count()
        };
        let last = paints(frame).saturating_sub(1);
        let same = drawn.as_ref().filter(|drawn| {
            (drawn.frame.width, drawn.frame.height, drawn.frame.ground)
                == (frame.width, frame.height, frame.ground)
        });
        let (mut visuals, mut order, mut at) = (Vec::new(), Vec::new(), 0);
        for (number, layer) in frame.layers.iter().enumerate() {
            match layer {
                Layer::Paint(paints) => {
                    if self.sheets.len() == at {
                        self.sheets.push(Sheet::new(&stage.device)?);
                    }
                    let on_top: &[Paint] = if at == last { buttons } else { &[] };
                    let stands = same.is_some_and(|drawn| {
                        let mut were = drawn.frame.layers.iter().filter_map(|it| match it {
                            Layer::Paint(paints) => Some(paints),
                            Layer::Page(_) => None,
                        });
                        let topped = at + 1 == were.clone().count();
                        let were_on_top: &[Paint] = if topped { &drawn.buttons } else { &[] };
                        were.nth(at) == Some(paints) && were_on_top == on_top
                    });
                    if !stands {
                        let size = [frame.width, frame.height];
                        let all = paints.iter().chain(on_top);
                        // Over a page, only where something is drawn.
                        let (part, ground) = match at {
                            0 => (None, frame.ground),
                            _ => (Some(reach(all.clone(), size)), Rgba::CLEAR),
                        };
                        self.sheets[at].paint(drawing, size, part, ground, all)?;
                    }
                    let breaths = frame.breaths.iter().filter(|it| it.layer == number);
                    self.sheets[at].breathe(&stage.device, drawing, breaths)?;
                    visuals.push(self.sheets[at].visual.clone());
                    order.push(None);
                    at += 1;
                }
                Layer::Page(place) => {
                    // One not made yet, or closed, is ground.
                    let Some(page) = page(place.page) else {
                        continue;
                    };
                    page.stand(place)?;
                    visuals.push(page.holder);
                    order.push(Some(place.page));
                }
            }
        }
        if self.order != order || self.sheets.len() != at {
            self.sheets.truncate(at);
            // SAFETY: visuals of our own device.
            unsafe {
                self.root.RemoveAllVisuals()?;
                self.root.AddVisual(&self.ground.visual, false, None)?;
                let mut below = self.ground.visual.clone();
                for visual in visuals {
                    self.root.AddVisual(&visual, true, &below)?;
                    below = visual;
                }
            }
            self.order = order;
        }
        stage.commit();
        let named = frame.layers.iter().filter_map(|layer| match layer {
            Layer::Paint(paints) => Some(paints),
            Layer::Page(_) => None,
        });
        let breaths = frame.breaths.iter().map(|breath| &breath.paint);
        drawing
            .painter
            .names(self.window, named.flatten().chain(buttons).chain(breaths));
        self.drawn = Some(Drawn {
            frame: frame.clone(),
            buttons: buttons.to_vec(),
            device: drawing.number,
        });
        Ok(())
    }
}

impl PageVisual {
    fn stand(&self, place: &PagePlace) -> Result<()> {
        let (at, clip) = (place.at, place.clip);
        // SAFETY: visuals of our own device.
        unsafe {
            self.inner.SetOffsetX2(at.x)?;
            self.inner.SetOffsetY2(at.y)?;
            self.clip.SetLeft2(clip.rect.x)?;
            self.clip.SetTop2(clip.rect.y)?;
            self.clip.SetRight2(clip.rect.right())?;
            self.clip.SetBottom2(clip.rect.bottom())?;
            let [a, b, c, d] = clip.radii;
            self.clip.SetTopLeftRadiusX2(a)?;
            self.clip.SetTopLeftRadiusY2(a)?;
            self.clip.SetTopRightRadiusX2(b)?;
            self.clip.SetTopRightRadiusY2(b)?;
            self.clip.SetBottomRightRadiusX2(c)?;
            self.clip.SetBottomRightRadiusY2(c)?;
            self.clip.SetBottomLeftRadiusX2(d)?;
            self.clip.SetBottomLeftRadiusY2(d)?;
        }
        Ok(())
    }
}

/// The whole pixels these paints touch.
fn reach<'a>(paints: impl Iterator<Item = &'a Paint>, size: [u32; 2]) -> Rect {
    let whole = rect(0.0, 0.0, size[0] as f32, size[1] as f32);
    let mut all: Option<Rect> = None;
    for paint in paints {
        let at = match &paint.what {
            What::Shape(shape) => shape.at.rect.inset(-3.0 * shape.soft).both(paint.clip.rect),
            What::Picture(picture) => picture.at.rect.both(paint.clip.rect),
            // Its glyphs could be measured; its clip is near enough.
            What::Text(_) => paint.clip.rect,
        };
        let at = at.both(whole);
        if at.is_empty() {
            continue;
        }
        all = Some(all.map_or(at, |all| {
            let (x, y) = (all.x.min(at.x), all.y.min(at.y));
            let (right, bottom) = (all.right().max(at.right()), all.bottom().max(at.bottom()));
            rect(x, y, right - x, bottom - y)
        }));
    }
    all.unwrap_or_default()
}

/// Has a visual breathe in so many seconds.
fn fade(
    device: &IDCompositionDesktopDevice,
    visual: &IDCompositionVisual2,
    over: f64,
) -> Result<()> {
    // SAFETY: an animation and a visual of our own device.
    unsafe {
        let clock = device.GetFrameStatistics()?;
        let (now, second) = (clock.currentTime, clock.timeFrequency);
        let breath = device.CreateAnimation()?;
        // As if all had begun when the clock did, so they are level.
        breath.SetAbsoluteBeginTime(now - now % (over * second as f64) as i64)?;
        let swing = (1.0 - FAINTEST) / 2.0;
        breath.AddSinusoidal(0.0, FAINTEST + swing, swing, (1.0 / over) as f32, 90.0)?;
        breath.AddRepeat(over, over)?;
        visual.cast::<IDCompositionVisual3>()?.SetOpacity(&breath)
    }
}

impl Drawing {
    fn new(device: &IDCompositionDesktopDevice) -> Result<Self> {
        let gpu = Gpu::new()?;
        app::watch(&gpu)?;
        // SAFETY: the surfaces are drawn into with this same device.
        let surfaces = unsafe { device.CreateSurfaceFactory(&gpu.device) }?;
        Ok(Self {
            painter: Painter::new(gpu)?,
            surfaces,
            number: gui::paint::new_id(),
        })
    }
}

impl Sheet {
    fn new(device: &IDCompositionDesktopDevice) -> Result<Self> {
        // SAFETY: a visual of our own device.
        let visual = unsafe { device.CreateVisual() }?;
        Ok(Self {
            visual,
            surface: None,
            breaths: Vec::new(),
        })
    }

    /// Puts what breathes on it in place, each on a sheet of its own that the
    /// system fades. One that only moved is not drawn again.
    fn breathe<'a>(
        &mut self,
        device: &IDCompositionDesktopDevice,
        drawing: &mut Drawing,
        breaths: impl Iterator<Item = &'a Breath>,
    ) -> Result<()> {
        let mut many = 0;
        for breath in breaths {
            if self.breaths.len() == many {
                let sheet = Self::new(device)?;
                // SAFETY: visuals of our own device.
                unsafe { self.visual.AddVisual(&sheet.visual, true, None) }?;
                self.breaths.push((sheet, None));
            }
            let (sheet, drawn) = &mut self.breaths[many];
            many += 1;
            let at = breath.at;
            // SAFETY: as above.
            unsafe {
                sheet.visual.SetOffsetX2(at.x)?;
                sheet.visual.SetOffsetY2(at.y)?;
            }
            if drawn.as_ref().is_none_or(|was| was.over != breath.over) {
                fade(device, &sheet.visual, breath.over.as_secs_f64())?;
            }
            if drawn.as_ref().is_none_or(|was| was.paint != breath.paint) {
                *drawn = None;
                let whole = rect(0.0, 0.0, at.width, at.height);
                let size = [at.width as u32, at.height as u32];
                let paint = std::iter::once(&breath.paint);
                sheet.paint(drawing, size, Some(whole), Rgba::CLEAR, paint)?;
            }
            *drawn = Some(breath.clone());
        }
        for (gone, _) in self.breaths.drain(many..) {
            // SAFETY: as above.
            unsafe { self.visual.RemoveVisual(&gone.visual) }?;
        }
        Ok(())
    }

    /// Draws all of it again; with a part named, there is nothing outside
    /// that part.
    fn paint<'a>(
        &mut self,
        drawing: &mut Drawing,
        size: [u32; 2],
        part: Option<Rect>,
        ground: Rgba,
        paints: impl Iterator<Item = &'a Paint>,
    ) -> Result<()> {
        let [width, height] = size;
        // SAFETY: the update stays within the surface, and what is drawn
        // within the update.
        unsafe {
            let surface = match &self.surface {
                Some(surface) => {
                    surface.Resize(width, height)?;
                    surface.clone()
                }
                None => {
                    let alpha: DXGI_ALPHA_MODE = match part {
                        Some(_) => DXGI_ALPHA_MODE_PREMULTIPLIED,
                        None => DXGI_ALPHA_MODE_IGNORE,
                    };
                    let surface = drawing.surfaces.CreateVirtualSurface(
                        width,
                        height,
                        DXGI_FORMAT_B8G8R8A8_UNORM,
                        alpha,
                    )?;
                    self.visual.SetContent(&surface)?;
                    self.surface.insert(surface).clone()
                }
            };
            let part = part.unwrap_or(rect(0.0, 0.0, width as f32, height as f32));
            let update = RECT {
                left: part.x.floor() as i32,
                top: part.y.floor() as i32,
                right: part.right().ceil() as i32,
                bottom: part.bottom().ceil() as i32,
            };
            surface.Trim(Some(&[update]))?;
            if update.right <= update.left || update.bottom <= update.top {
                return Ok(());
            }
            let mut at = POINT::default();
            let texture: ID3D11Texture2D = surface.BeginDraw(Some(&update), &mut at)?;
            let done = drawing.painter.draw(
                &texture,
                POINT {
                    x: at.x - update.left,
                    y: at.y - update.top,
                },
                update,
                ground,
                paints,
            );
            surface.EndDraw()?;
            done
        }
    }
}

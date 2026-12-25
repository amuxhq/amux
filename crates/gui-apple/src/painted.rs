//! One layer of a frame, drawn into a Metal layer.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gui::geom::{Point, Rect, point};
use gui::paint::{FAINTEST, Frame, Layer, Paint, Rgba};
use objc2::rc::Retained;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_foundation::{NSArray, NSNumber, ns_string};
use objc2_metal::MTLPixelFormat;
use objc2_quartz_core::{
    CACurrentMediaTime, CAFrameRateRange, CAKeyframeAnimation, CALayer, CAMediaTiming as _,
    CAMetalLayer, kCAGravityTopLeft,
};

use crate::metal::Gpu;

/// What a Metal layer is to show.
#[derive(Clone, Copy)]
pub struct Shows<'a> {
    pub frame: &'a Rc<Frame>,
    /// Which of the frame's layers.
    pub at: usize,
    /// What of the frame it stands over, in whole pixels.
    pub part: Rect,
}

/// What a Metal layer shows, to draw it again only when that is another.
#[derive(Default)]
pub struct Painted {
    /// The frame it last drew a layer of, which, and the part of it.
    last: RefCell<Option<(Rc<Frame>, usize, Rect)>>,
    /// What breathes on it, each with what was drawn into it.
    breaths: RefCell<Vec<(Retained<CAMetalLayer>, Option<Paint>)>>,
}

impl Painted {
    /// Has a layer ready to be drawn into.
    pub fn prepare(layer: &CAMetalLayer, gpu: &Gpu) {
        ready(layer, gpu);
        // At its own size from the top left, should the view it is in ever be
        // a step ahead of it, rather than stretched.
        layer.setContentsGravity(unsafe { kCAGravityTopLeft });
    }

    /// What it drew may be lost, so it is drawn again next time.
    pub fn forget(&self) {
        self.last.replace(None);
        for (_, drawn) in &mut *self.breaths.borrow_mut() {
            *drawn = None;
        }
    }

    /// Draws the frame's layer of this number and what breathes on it, if
    /// they differ from what is shown. `within` has it show with the Core
    /// Animation transaction under way. False when it could not be drawn for
    /// now.
    pub fn show(
        &self,
        layer: &CAMetalLayer,
        shows: Shows<'_>,
        gpu: &Gpu,
        scale: f64,
        within: bool,
    ) -> bool {
        layer.setPresentsWithTransaction(within);
        let drawn = self.draw(layer, shows, gpu, scale);
        self.breathe(layer, shows, gpu, scale, within) && drawn
    }

    fn draw(&self, layer: &CAMetalLayer, shows: Shows<'_>, gpu: &Gpu, scale: f64) -> bool {
        let Shows { frame, at, part } = shows;
        let ground = if at == 0 { frame.ground } else { Rgba::CLEAR };
        let same = self.last.borrow().as_ref().is_some_and(|(last, was, had)| {
            *had == part
                && (if *was == 0 { last.ground } else { Rgba::CLEAR }) == ground
                && last.layers.get(*was) == frame.layers.get(at)
        });
        if !same {
            let Some(Layer::Paint(paints)) = frame.layers.get(at) else {
                return true;
            };
            layer.setContentsScale(scale);
            layer.setOpaque(ground.0[3] == 255);
            layer.setDrawableSize(CGSize::new(part.width.into(), part.height.into()));
            if !gpu.draw(layer, point(part.x, part.y), ground, paints) {
                self.last.replace(None);
                return false;
            }
        }
        self.last.replace(Some((frame.clone(), at, part)));
        true
    }

    /// Puts what breathes on it in place, each in a layer of its own that Core
    /// Animation fades. One that only moved is not drawn again.
    fn breathe(
        &self,
        on: &CAMetalLayer,
        shows: Shows<'_>,
        gpu: &Gpu,
        scale: f64,
        within: bool,
    ) -> bool {
        let Shows { frame, at, part } = shows;
        let mut breaths = self.breaths.borrow_mut();
        let (mut many, mut whole) = (0, true);
        for breath in frame.breaths.iter().filter(|it| it.layer == at) {
            if breaths.len() == many {
                let layer = CAMetalLayer::new();
                ready(&layer, gpu);
                layer.setOpaque(false);
                on.addSublayer(&layer);
                breaths.push((layer, None));
            }
            let (layer, drawn) = &mut breaths[many];
            many += 1;
            let Rect {
                x, width, height, ..
            } = breath.at;
            // On a Mac a layer counts from the bottom.
            let y = match cfg!(target_os = "macos") {
                true => part.bottom() - breath.at.bottom(),
                false => breath.at.y - part.y,
            };
            let [x, y, wide, high] = [x - part.x, y, width, height].map(|it| f64::from(it) / scale);
            layer.setFrame(CGRect::new(CGPoint::new(x, y), CGSize::new(wide, high)));
            layer.setContentsScale(scale);
            fade(layer, breath.over);
            if drawn.as_ref() != Some(&breath.paint) {
                layer.setPresentsWithTransaction(within);
                layer.setDrawableSize(CGSize::new(width.into(), height.into()));
                let drew = gpu.draw(
                    layer,
                    Point::default(),
                    Rgba::CLEAR,
                    std::slice::from_ref(&breath.paint),
                );
                *drawn = drew.then(|| breath.paint.clone());
                whole &= drew;
            }
        }
        for (gone, _) in breaths.drain(many..) {
            gone.removeFromSuperlayer();
        }
        whole
    }
}

fn ready(layer: &CAMetalLayer, gpu: &Gpu) {
    layer.setDevice(Some(&gpu.device));
    layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
    let space = unsafe { CGColorSpace::with_name(Some(kCGColorSpaceSRGB)) };
    layer.setColorspace(space.as_deref());
}

/// Has a layer breathe in this time, unless it does.
fn fade(layer: &CALayer, over: Duration) {
    const STEPS: u8 = 16;
    let (key, over) = (ns_string!("breath"), over.as_secs_f64());
    // SAFETY: only its length is read.
    let was = unsafe { layer.animationForKey(key) };
    if was.is_some_and(|it| it.duration() == over) {
        return;
    }
    let strong = |step: u8| {
        let wave = (f32::from(step) / f32::from(STEPS) * std::f32::consts::TAU).cos();
        NSNumber::new_f32(FAINTEST + (1.0 - FAINTEST) * (0.5 + 0.5 * wave))
    };
    let steps: Vec<_> = (0..=STEPS).map(strong).collect();
    let breath = CAKeyframeAnimation::animationWithKeyPath(Some(ns_string!("opacity")));
    unsafe { breath.setValues(Some(NSArray::from_retained_slice(&steps).cast_unchecked())) };
    breath.setDuration(over);
    breath.setRepeatCount(f32::INFINITY);
    // As if all had begun when the Mac did, so they are level.
    let now = CACurrentMediaTime();
    breath.setBeginTime(now - now % over);
    // More often than this nobody sees on something so small and slow.
    breath.setPreferredFrameRateRange(CAFrameRateRange {
        minimum: 10.0,
        maximum: 30.0,
        preferred: 15.0,
    });
    layer.addAnimation_forKey(&breath, Some(key));
}

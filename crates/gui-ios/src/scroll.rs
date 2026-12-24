//! The system's scroll view around a page, for what UIKit does only for one:
//! the fade under a bar, the tap on the status bar, and the keyboard dragged
//! away by a finger. The page scrolls by itself and always fills what this
//! shows; this only stands as far down as the page does.

use std::cell::Cell;

use gui::window::Input;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSObjectProtocol;
use objc2_ui_kit::*;

use crate::view::View;

pub struct Inner {
    page: Retained<View>,
    /// How far the page has scrolled, in points.
    gone: Cell<f64>,
    /// How tall all of the page would be, in points, where that is asked for.
    tall: Cell<Option<f64>>,
}

define_class!(
    #[unsafe(super(UIScrollView))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxPageScroll"]
    #[ivars = Inner]
    pub struct Scroll;

    impl Scroll {
        #[unsafe(method(layoutSubviews))]
        fn layout_subviews(&self) {
            let _: () = unsafe { msg_send![super(self), layoutSubviews] };
            let size = self.bounds().size;
            // There is always more below, for the keyboard's sake: only what
            // can scroll drags it away.
            let content = CGSize::new(size.width, size.height * 3.0);
            if self.contentSize() != content {
                self.setContentSize(content);
                self.setContentOffset(CGPoint::ZERO);
            }
            let page = CGRect::new(self.contentOffset(), size);
            if self.ivars().page.frame() != page {
                self.ivars().page.setFrame(page);
            }
        }

        // Only the page moves it: fingers, and a field that takes the
        // keyboard, would too.
        #[unsafe(method(setContentOffset:))]
        fn set_content_offset(&self, _: CGPoint) {
            let at = self.ivars().gone.get().min(self.bounds().size.height);
            let at = CGPoint::new(0.0, at);
            if self.contentOffset() != at {
                let _: () = unsafe { msg_send![super(self), setContentOffset: at] };
            }
        }

        #[unsafe(method(intrinsicContentSize))]
        fn intrinsic_size(&self) -> CGSize {
            let none = unsafe { UIViewNoIntrinsicMetric };
            CGSize::new(none, self.ivars().tall.get().unwrap_or(none))
        }

        #[unsafe(method(setContentOffset:animated:))]
        fn set_content_offset_animated(&self, at: CGPoint, _: bool) {
            self.setContentOffset(at);
        }
    }

    unsafe impl NSObjectProtocol for Scroll {}

    unsafe impl UIScrollViewDelegate for Scroll {
        #[unsafe(method(scrollViewShouldScrollToTop:))]
        fn status_bar_tapped(&self, _: &UIScrollView) -> bool {
            self.ivars().page.tell(Input::ToTop);
            false
        }
    }
);

impl Scroll {
    /// Stands as far down as the page does, up to a screenful, which is as
    /// far as a bar over it looks.
    pub(crate) fn goes_to(&self, gone: f64) {
        if self.ivars().gone.replace(gone) != gone {
            self.fades_when_down();
            self.setContentOffset(CGPoint::ZERO);
            self.layoutIfNeeded();
        }
    }

    /// The page leaves the room under a bar itself, which the system takes for
    /// something under the bar: it would fade the top of a page at rest.
    fn fades_when_down(&self) {
        self.topEdgeEffect().setHidden(!self.is_down());
    }

    /// Whether the page is anywhere but at its beginning.
    pub(crate) fn is_down(&self) -> bool {
        self.ivars().gone.get() > 0.0
    }

    /// From now on its own size is as tall as all of the page above what covers
    /// its foot, for a sheet to be no taller.
    pub fn hugs(&self) {
        self.ivars().tall.set(Some(0.0));
    }

    /// Takes in how tall the page is now.
    pub(crate) fn fits(&self, page: &View) {
        let Some(was) = self.ivars().tall.get() else {
            return;
        };
        // The system adds what its foot or the keyboard takes under a sheet,
        // and says what that is a moment before or after the page is laid out
        // by it.
        let foot = page.foot();
        let tall = f64::from(page.content().tall()) / page.scale() - foot;
        if was != tall {
            self.ivars().tall.set(Some(tall));
            self.invalidateIntrinsicContentSize();
            if let Some(around) = unsafe { self.superview() } {
                around.setNeedsLayout();
            }
        }
    }

    pub fn around(page: &Retained<View>) -> Retained<Self> {
        let made = Self::alloc(page.mtm()).set_ivars(Inner {
            page: page.clone(),
            gone: Cell::default(),
            tall: Cell::default(),
        });
        let made: Retained<Self> = unsafe { msg_send![super(made), initWithFrame: CGRect::ZERO] };
        made.setContentInsetAdjustmentBehavior(UIScrollViewContentInsetAdjustmentBehavior::Never);
        made.setShowsVerticalScrollIndicator(false);
        made.setShowsHorizontalScrollIndicator(false);
        made.setKeyboardDismissMode(UIScrollViewKeyboardDismissMode::Interactive);
        // Held weakly, by itself.
        unsafe { made.setDelegate(Some(ProtocolObject::from_ref(&*made))) };
        made.fades_when_down();
        made.addSubview(page);
        // The keyboard follows this one's finger. It has to feel the fingers
        // on the page without taking them from it.
        let pan = made.panGestureRecognizer();
        pan.setCancelsTouchesInView(false);
        page.addGestureRecognizer(&pan);
        made
    }
}

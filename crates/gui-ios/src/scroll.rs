//! The system's scroll view around a page, for what UIKit does only for one:
//! the large title that folds away and the search field that is pulled in, the
//! fade under a bar, the tap on the status bar, and the keyboard dragged away
//! by a finger. The page scrolls by itself and always fills what this shows;
//! this only stands where the page does.
//!
//! UIKit has a bar reach down to where the content begins on the screen, which
//! is the offset below zero, and no further than the bar can. So that is what
//! the offset always says, past the beginning too.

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
    /// The offset that says where the page is.
    stands: Cell<f64>,
    /// Another, while the bar is asked what it would be there.
    tries: Cell<Option<f64>>,
    /// It is being stopped.
    stops: Cell<bool>,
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
                self.goes();
            }
            self.fills();
        }

        // The room under a bar and over the screen's foot is this one's now,
        // and no more the page's own, which leaves it free.
        #[unsafe(method(safeAreaInsetsDidChange))]
        fn safe_area_changed(&self) {
            let _: () = unsafe { msg_send![super(self), safeAreaInsetsDidChange] };
            self.ivars().page.setNeedsLayout();
        }

        #[unsafe(method(adjustedContentInsetDidChange))]
        fn adjusted_inset_changed(&self) {
            let _: () = unsafe { msg_send![super(self), adjustedContentInsetDidChange] };
            self.ivars().page.setNeedsLayout();
        }

        // Only the page moves it: fingers, a field that takes the keyboard,
        // and a bar that changes would too.
        #[unsafe(method(setContentOffset:))]
        fn set_content_offset(&self, _: CGPoint) {
            self.rests();
            let ivars = self.ivars();
            let at = ivars.tries.get().unwrap_or(ivars.stands.get());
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

        #[unsafe(method(scrollViewWillBeginDecelerating:))]
        fn coasts(&self, _: &UIScrollView) {
            self.rests();
        }
    }
);

impl Scroll {
    /// Stands where the page does: `gone` past where it begins, which is `top`
    /// down the screen. Up to a screenful, which is as far as a bar looks. What
    /// scrolls begins `under` that by as much as stands still over it.
    pub(crate) fn goes_to(&self, gone: f64, top: f64, under: f64) {
        if let Some(refresh) = self.refresh() {
            // It places itself, at the very top.
            let mut shows = refresh.bounds();
            if shows.origin.y != -under {
                shows.origin.y = -under;
                refresh.setBounds(shows);
            }
        }
        let stands = gone.min(self.bounds().size.height) - top;
        // The page leaves the room under a bar itself, which the system takes
        // for something under the bar: it would fade a page at rest.
        self.topEdgeEffect().setHidden(gone <= 0.0);
        if self.ivars().stands.replace(stands) != stands {
            self.goes();
        }
    }

    /// Let go, it would go on by itself to where it thinks it should rest. It
    /// never gets there, as only the page moves it, and would try at every
    /// frame for a minute.
    fn rests(&self) {
        if self.isDecelerating() && !self.ivars().stops.replace(true) {
            self.stopScrollingAndZooming();
            self.ivars().stops.set(false);
        }
    }

    // The page itself tells where it is as it is laid out, and what is around
    // it is not laid out once more for that: it is put in its place here.
    fn goes(&self) {
        self.setContentOffset(CGPoint::ZERO);
        self.fills();
        self.layoutIfNeeded();
    }

    /// Has the page be all that shows.
    fn fills(&self) {
        let shows = CGRect::new(self.contentOffset(), self.bounds().size);
        if self.ivars().page.frame() != shows {
            self.ivars().page.setFrame(shows);
        }
    }

    /// Stands somewhere else, for the bar to be measured as it is there, until
    /// it is told none. The page takes no notice.
    pub fn tries(&self, offset: Option<f64>) {
        self.ivars().tries.set(offset);
        self.goes();
    }

    fn refresh(&self) -> Option<Retained<UIView>> {
        unsafe { msg_send![self, refreshControl] }
    }

    /// How tall the system's spinner is, where the page can be pulled for it.
    pub(crate) fn refresh_tall(&self) -> f64 {
        self.refresh().map_or(0.0, |it| it.bounds().size.height)
    }

    /// How much room the system keeps over the page for what it shows while the
    /// page is read again.
    pub(crate) fn kept_free(&self) -> f64 {
        self.adjustedContentInset().top - self.safeAreaInsets().top
    }

    pub(crate) fn is_trying(&self) -> bool {
        self.ivars().tries.get().is_some()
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
            stands: Cell::default(),
            tries: Cell::default(),
            stops: Cell::default(),
            tall: Cell::default(),
        });
        let made: Retained<Self> = unsafe { msg_send![super(made), initWithFrame: CGRect::ZERO] };
        made.setContentInsetAdjustmentBehavior(UIScrollViewContentInsetAdjustmentBehavior::Always);
        made.setShowsVerticalScrollIndicator(false);
        made.setShowsHorizontalScrollIndicator(false);
        made.setKeyboardDismissMode(UIScrollViewKeyboardDismissMode::Interactive);
        // Held weakly, by itself.
        unsafe { made.setDelegate(Some(ProtocolObject::from_ref(&*made))) };
        made.addSubview(page);
        // The keyboard follows this one's finger. It has to feel the fingers
        // on the page without taking them from it.
        let pan = made.panGestureRecognizer();
        pan.setCancelsTouchesInView(false);
        // It would hold a finger that goes sideways back for 150 ms, which is
        // all of a quick flick. The page waits by itself before it lights up
        // what a finger may only scroll past.
        made.setDelaysContentTouches(false);
        page.addGestureRecognizer(&pan);
        made
    }
}

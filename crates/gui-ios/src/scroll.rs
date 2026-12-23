//! The system's scroll view around a page, for what UIKit does only for one:
//! the fade under a bar, the tap on the status bar, and the keyboard dragged
//! away by a finger. The page scrolls by itself and always fills what this
//! shows.

use gui::window::Input;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, Message as _, define_class, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSObjectProtocol;
use objc2_ui_kit::*;

use crate::view::View;

define_class!(
    #[unsafe(super(UIScrollView))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxPageScroll"]
    #[ivars = Retained<View>]
    pub struct Scroll;

    impl Scroll {
        #[unsafe(method(layoutSubviews))]
        fn layout_subviews(&self) {
            let _: () = unsafe { msg_send![super(self), layoutSubviews] };
            let size = self.bounds().size;
            // Always amid what could be scrolled: a bar fades only what goes
            // on under it.
            let content = CGSize::new(size.width, size.height * 3.0);
            if self.contentSize() != content {
                self.setContentSize(content);
                self.setContentOffset(CGPoint::ZERO);
            }
            let page = CGRect::new(self.contentOffset(), size);
            if self.ivars().frame() != page {
                self.ivars().setFrame(page);
            }
        }

        // Fingers and a field that takes the keyboard would each move it.
        #[unsafe(method(setContentOffset:))]
        fn set_content_offset(&self, _: CGPoint) {
            let amid = CGPoint::new(0.0, self.bounds().size.height);
            if self.contentOffset() != amid {
                let _: () = unsafe { msg_send![super(self), setContentOffset: amid] };
            }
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
            self.ivars().tell(Input::ToTop);
            false
        }
    }
);

impl Scroll {
    pub fn around(page: &Retained<View>) -> Retained<Self> {
        let made = Self::alloc(page.mtm()).set_ivars(page.clone());
        let made: Retained<Self> = unsafe { msg_send![super(made), initWithFrame: CGRect::ZERO] };
        made.setContentInsetAdjustmentBehavior(UIScrollViewContentInsetAdjustmentBehavior::Never);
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
        page.addGestureRecognizer(&pan);
        page.dragged_by(pan.retain());
        made
    }
}

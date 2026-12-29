//! The view: what UIKit tells it, and what its content wants of UIKit.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use block2::RcBlock;
use gui::geom::{Point, point, rect};
use gui::paint::Frame;
use gui::window::accesskit::ActionRequest;
use gui::window::{
    Around, Ask, Bounce, Clip, Content, Fingers, Input, Keyboard as HasKeys, Phone, ScrollBars,
    Time, Touch, Touching, Under, Wants, Window,
};
use gui_apple::Gpu;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, Message as _, define_class, msg_send, sel,
};
use objc2_core_foundation::{CGPoint, CGRect};
#[cfg(feature = "debug-tools")]
use objc2_foundation::NSNumber;
use objc2_foundation::{
    NSArray, NSNotification, NSNotificationCenter, NSObjectProtocol, NSRunLoop,
    NSRunLoopCommonModes, NSSet, NSString, NSTimer,
};
use objc2_quartz_core::{CACurrentMediaTime, CADisplayLink, CAFrameRateRange};
use objc2_ui_kit::*;

use crate::access::Access;
use crate::keyboard::{Covers, Keyboard, left_to_go};
use crate::menu::{self, Menus};
use crate::scroll::Scroll;
use crate::stack::{Stack, points};

/// The time now, on the clock every content is told the time by. A touch is
/// told by the same one.
pub fn now() -> Time {
    Time::from_secs_f64(CACurrentMediaTime())
}

/// How often a screen reader is told of a page that is moving: all of what is
/// on it is told each time.
const TOLD_EVERY: Time = Time::from_millis(250);

pub struct Inner {
    content: Rc<dyn Content>,
    gpu: Rc<Gpu>,
    around: Cell<Option<Around>>,
    /// What the content wanted when last looked at, and was given.
    done: RefCell<Wants>,
    shown: RefCell<Option<Rc<Frame>>>,
    /// The view changed since it was drawn, whatever the content says.
    stale: Cell<bool>,
    /// It began to draw since the display last asked. A layout that comes
    /// before the display asks again leaves the drawing to that: of two
    /// pictures handed over at once Core Animation may show the first and drop
    /// the second, and one drawn in the middle of another would leave its
    /// surfaces over the page.
    drew: Cell<bool>,
    /// A screen reader has yet to be told of what was drawn, and when it last
    /// was.
    untold: Cell<bool>,
    told_at: Cell<Time>,
    /// A screen reader's action is under way. AccessKit holds what it knows of
    /// the page until it is over, and a keyboard that leaves with it can lay
    /// the page out within it.
    acting: Cell<bool>,
    stack: Stack,
    keyboard: OnceCell<Keyboard>,
    covers: Cell<Covers>,
    /// While it is in a window.
    link: RefCell<Option<Retained<CADisplayLink>>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    /// Where the finger that is the page's came down.
    finger: Cell<Option<CGPoint>>,
    access: Access,
    menus: Menus,
    /// The hosted view that is to have the keyboard and could not take it yet,
    /// not being in the window.
    owed_keys: Cell<Option<u64>>,
    bar: Cell<Option<Bar>>,
    /// A view nobody sees, at the bar's foot: UIKit moves it there in whatever
    /// animation it changes the bar in, and the page's top goes along.
    foot: OnceCell<Retained<UIView>>,
    /// Another, as far down as the room kept over a page read again is tall.
    kept: OnceCell<Retained<UIView>>,
    /// One of them is on its way.
    folds: Cell<bool>,
    /// The moment it was last laid out for.
    laid: Cell<Time>,
    /// Core Animation takes it all the way the keyboard goes up.
    carried: Cell<bool>,
}

/// The bar over a page that does not always have one height, in points.
#[derive(Clone, Copy, PartialEq)]
pub struct Bar {
    /// Where its foot is while the page is at its beginning.
    pub foot: f64,
    /// How much of that folds away as the page goes under it.
    pub title: f64,
    /// How much further down it comes when it is pulled.
    pub above: f64,
}

define_class!(
    #[unsafe(super(UIView))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxPageView"]
    #[ivars = Inner]
    pub struct View;

    /// Standing in a window.
    impl View {
        #[unsafe(method(layoutSubviews))]
        fn layout_subviews(&self) {
            let _: () = unsafe { msg_send![super(self), layoutSubviews] };
            // Within the same step as whatever moved it, so its edge and what
            // is in it move as one.
            self.stand(now());
            if self.ivars().stale.get() && !self.ivars().drew.get() {
                self.draw(now());
            }
            self.follow();
        }

        #[unsafe(method(didMoveToWindow))]
        fn did_move_to_window(&self) {
            let _: () = unsafe { msg_send![super(self), didMoveToWindow] };
            match self.window() {
                Some(_) => self.begin(),
                None => self.end(),
            }
        }

        #[unsafe(method(safeAreaInsetsDidChange))]
        fn safe_area_changed(&self) {
            let _: () = unsafe { msg_send![super(self), safeAreaInsetsDidChange] };
            self.setNeedsLayout();
        }

        #[unsafe(method(traitCollectionDidChange:))]
        fn traits_changed(&self, before: Option<&UITraitCollection>) {
            let _: () = unsafe { msg_send![super(self), traitCollectionDidChange: before] };
            self.setNeedsLayout();
        }

        #[unsafe(method(settingsChanged:))]
        fn settings_changed(&self, _: &NSNotification) {
            self.setNeedsLayout();
        }

        // What was drawn behind the person's back may never have reached the
        // screen: the system lets no app draw once it is put away.
        #[unsafe(method(broughtBack:))]
        fn brought_back(&self, _: &NSNotification) {
            self.ivars().stack.forget();
            self.ivars().stale.set(true);
            self.setNeedsLayout();
        }

        #[unsafe(method(refresh:))]
        fn refresh(&self, link: &CADisplayLink) {
            // The moment this frame will be seen.
            let now = Time::from_secs_f64(link.targetTimestamp());
            // A finger that drags the keyboard has moved it by now, and what
            // is tied to it goes there with the next layout: that is not to be
            // the one after this frame.
            let covers = self.ivars().covers.get();
            if covers.by > 0.0
                && !covers.moving
                && let Some(window) = UIView::window(self)
            {
                self.ivars().drew.set(true);
                window.layoutIfNeeded();
            }
            self.ivars().drew.set(false);
            if !self.is_carried(now) {
                self.stand(now);
            }
            if self.ivars().stale.get() || self.wanted().is_some_and(|it| it <= now) {
                self.draw(now);
            }
            self.follow();
        }

        #[unsafe(method(timeCame:))]
        fn time_came(&self, _: &NSTimer) {
            self.ivars().timer.replace(None);
            self.schedule(Some(now()));
        }
    }

    /// Fingers.
    impl View {
        #[unsafe(method_id(hitTest:withEvent:))]
        fn hit_test(&self, at: CGPoint, event: Option<&UIEvent>) -> Option<Retained<UIView>> {
            self.lands_on(at, event)
        }

        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            let down = event.and_then(|it| it.touchesForView(self));
            // Two are the app's, which hears of them where it asked to
            // (`multipleTouchEnabled`). What the first was about to do is
            // not done, and neither is the page's until both have gone.
            if down.is_some_and(|down| down.len() > 1) {
                if let Some(at) = self.ivars().finger.take() {
                    self.felt(at, now(), Touching::Taken);
                }
                return;
            }
            if let Some(touch) = touches.anyObject() {
                let at = touch.locationInView(Some(self));
                self.ivars().finger.set(Some(at));
                self.touched(&touch, Touching::Down);
            }
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn touches_moved(&self, touches: &NSSet<UITouch>, event: Option<&UIEvent>) {
            if self.ivars().finger.get().is_none() {
                return;
            }
            let Some(touch) = touches.anyObject() else {
                return;
            };
            // The screen feels a finger more often than it shows a frame, and
            // each time counts towards how fast it goes.
            match event.and_then(|it| it.coalescedTouchesForTouch(&touch)) {
                Some(each) => {
                    for touch in each {
                        self.touched(&touch, Touching::Moved);
                    }
                }
                None => self.touched(&touch, Touching::Moved),
            }
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &NSSet<UITouch>, _: Option<&UIEvent>) {
            if self.ivars().finger.take().is_some()
                && let Some(touch) = touches.anyObject()
            {
                self.touched(&touch, Touching::Up);
            }
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &NSSet<UITouch>, _: Option<&UIEvent>) {
            if self.ivars().finger.take().is_some()
                && let Some(touch) = touches.anyObject()
            {
                self.touched(&touch, Touching::Taken);
            }
        }

        // A drag that began on a hosted view. UIKit gave that view the touch,
        // so the page first hears of it here.
        #[unsafe(method(draggedOver:))]
        fn dragged_over(&self, pan: &UIPanGestureRecognizer) {
            let at = pan.locationInView(Some(self));
            let how = match pan.state() {
                UIGestureRecognizerState::Began => {
                    let by = pan.translationInView(Some(self));
                    self.felt(
                        CGPoint::new(at.x - by.x, at.y - by.y),
                        now(),
                        Touching::Down,
                    );
                    Touching::Moved
                }
                UIGestureRecognizerState::Changed => Touching::Moved,
                UIGestureRecognizerState::Ended => Touching::Up,
                _ => Touching::Taken,
            };
            self.felt(at, now(), how);
        }

        // UIKit asks the view a finger is on whether a gesture of a view
        // around it may begin: here, the swipe that goes back.
        #[unsafe(method(gestureRecognizerShouldBegin:))]
        fn gesture_should_begin(&self, gesture: &UIGestureRecognizer) -> bool {
            self.may_begin(gesture)
        }
    }

    /// What a driver finds by name.
    impl View {
        /// A finger is here: 0 as it comes down, 1 as it moves, 2 as it lifts.
        #[cfg(feature = "debug-tools")]
        #[unsafe(method(driverFeels:how:))]
        fn driver_feels(&self, at: CGPoint, how: isize) {
            let how = match how {
                0 => Touching::Down,
                1 => Touching::Moved,
                _ => Touching::Up,
            };
            self.felt(at, now(), how);
        }

        /// Whether nothing is told to a screen reader for now.
        #[cfg(feature = "debug-tools")]
        #[unsafe(method(driverMeasures:))]
        fn driver_measures(on: bool) {
            crate::meter::unheard(on);
        }

        /// What every frame since this was last asked cost: three numbers for
        /// each, as [`crate::meter::Cost`] has them.
        #[cfg(feature = "debug-tools")]
        #[unsafe(method_id(driverFrames))]
        fn driver_frames() -> Retained<NSArray<NSNumber>> {
            let costs = crate::meter::take();
            let costs = costs.iter().flat_map(|it| [it.make, it.show, it.work]);
            NSArray::from_retained_slice(&costs.map(NSNumber::new_f64).collect::<Vec<_>>())
        }
    }

    /// What VoiceOver reads.
    impl View {
        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> bool {
            false
        }

        #[unsafe(method_id(accessibilityElements))]
        fn accessibility_elements(&self) -> Option<Retained<NSArray>> {
            let ivars = self.ivars();
            self.tell_reader();
            Some(ivars.access.elements(self, &ivars.stack))
        }

        #[unsafe(method_id(accessibilityHitTest:withEvent:))]
        fn accessibility_hit_test(
            &self,
            at: CGPoint,
            _: Option<&UIEvent>,
        ) -> Option<Retained<AnyObject>> {
            self.read_at(at)
        }
    }

    unsafe impl NSObjectProtocol for View {}

    /// What a finger is held on.
    unsafe impl UIContextMenuInteractionDelegate for View {
        #[unsafe(method_id(contextMenuInteraction:configurationForMenuAtLocation:))]
        fn menu_at(
            &self,
            _: &UIContextMenuInteraction,
            at: CGPoint,
        ) -> Option<Retained<UIContextMenuConfiguration>> {
            self.ivars().menus.held(self, at)
        }

        #[unsafe(method_id(contextMenuInteraction:configuration:highlightPreviewForItemWithIdentifier:))]
        fn lifts(
            &self,
            _: &UIContextMenuInteraction,
            _: &UIContextMenuConfiguration,
            _: &AnyObject,
        ) -> Option<Retained<UITargetedPreview>> {
            self.ivars().menus.lifted(self)
        }

        #[unsafe(method_id(contextMenuInteraction:configuration:dismissalPreviewForItemWithIdentifier:))]
        fn puts_back(
            &self,
            _: &UIContextMenuInteraction,
            _: &UIContextMenuConfiguration,
            _: &AnyObject,
        ) -> Option<Retained<UITargetedPreview>> {
            self.ivars().menus.lifted(self)
        }
    }

    /// Beside selected words.
    unsafe impl UIEditMenuInteractionDelegate for View {
        #[unsafe(method_id(editMenuInteraction:menuForConfiguration:suggestedActions:))]
        fn words_menu(
            &self,
            _: &UIEditMenuInteraction,
            _: &UIEditMenuConfiguration,
            _: &NSArray<UIMenuElement>,
        ) -> Option<Retained<UIMenu>> {
            self.ivars().menus.words_menu(self)
        }

        #[unsafe(method(editMenuInteraction:targetRectForConfiguration:))]
        fn words_place(&self, _: &UIEditMenuInteraction, _: &UIEditMenuConfiguration) -> CGRect {
            self.ivars().menus.words_place(self)
        }

        #[unsafe(method(editMenuInteraction:willDismissMenuForConfiguration:animator:))]
        fn words_menu_goes(
            &self,
            _: &UIEditMenuInteraction,
            how: &UIEditMenuConfiguration,
            _: &ProtocolObject<dyn UIEditMenuInteractionAnimating>,
        ) {
            if self.ivars().menus.is_up(how) {
                self.tell(Input::MenuClosed);
            }
        }
    }
);

/// What the content asks of the view it is in.
struct Asks(Weak<View>);

impl Window for Asks {
    fn ask(&self, ask: Ask) {
        let Some(view) = self.0.load() else { return };
        match ask {
            Ask::Copy(clip) => {
                if let Some(text) = &clip.text {
                    let text = NSString::from_str(text);
                    unsafe { UIPasteboard::generalPasteboard().setString(Some(&text)) };
                }
            }
            Ask::Menu { items, at, of } => {
                let of = of.unwrap_or(rect(at.x, at.y, 1.0, 1.0));
                menu::open(&view, &items, points(of, view.scale()));
            }
            // The system asks the person first where another app copied it,
            // and there is none where they say no.
            Ask::Paste => view.tell(Input::Pasted(Clip {
                text: unsafe { UIPasteboard::generalPasteboard().string() }
                    .map(|it| it.to_string()),
                ..Clip::default()
            })),
            Ask::CanPaste => {
                let can = unsafe { UIPasteboard::generalPasteboard().hasStrings() };
                view.tell(Input::CanPaste(can));
            }
            // Only a window is dragged.
            Ask::DragWindow => {}
        }
    }
}

impl View {
    pub fn new(content: Rc<dyn Content>, mtm: MainThreadMarker) -> Retained<Self> {
        let made = Self::alloc(mtm).set_ivars(Inner {
            content,
            gpu: Gpu::shared(),
            around: Cell::new(None),
            done: RefCell::default(),
            shown: RefCell::default(),
            stale: Cell::new(true),
            drew: Cell::new(false),
            untold: Cell::new(false),
            acting: Cell::new(false),
            told_at: Cell::new(Time::ZERO),
            stack: Stack::default(),
            keyboard: OnceCell::new(),
            covers: Cell::default(),
            link: RefCell::default(),
            timer: RefCell::default(),
            finger: Cell::new(None),
            access: Access::default(),
            menus: Menus::default(),
            owed_keys: Cell::new(None),
            bar: Cell::default(),
            foot: OnceCell::new(),
            kept: OnceCell::new(),
            folds: Cell::default(),
            laid: Cell::default(),
            carried: Cell::default(),
        });
        let view: Retained<Self> = unsafe { msg_send![super(made), initWithFrame: CGRect::ZERO] };
        view.setMultipleTouchEnabled(false);
        let _ = view.ivars().keyboard.set(Keyboard::of(&view, mtm));
        view.ivars().menus.begin(&view);
        let center = NSNotificationCenter::defaultCenter();
        for (name, does) in unsafe {
            [
                (
                    UIAccessibilityReduceMotionStatusDidChangeNotification,
                    sel!(settingsChanged:),
                ),
                (
                    UIAccessibilityDarkerSystemColorsStatusDidChangeNotification,
                    sel!(settingsChanged:),
                ),
                (
                    UIApplicationWillEnterForegroundNotification,
                    sel!(broughtBack:),
                ),
            ]
        } {
            unsafe {
                center.addObserver_selector_name_object(&view, does, Some(name), None);
            }
        }
        view
    }

    /// What the content's asks go to, for as long as the view is there.
    pub fn window(this: &Retained<Self>) -> Rc<dyn Window> {
        Rc::new(Asks(Weak::from_retained(this)))
    }

    pub(crate) fn content(&self) -> &Rc<dyn Content> {
        &self.ivars().content
    }

    pub(crate) fn stack(&self) -> &Stack {
        &self.ivars().stack
    }

    pub(crate) fn tell(&self, input: Input) {
        self.content().input(input, now());
        self.follow();
    }

    /// The same for what a screen reader does.
    pub(crate) fn acts(&self, request: ActionRequest) {
        self.ivars().acting.set(true);
        self.tell(Input::Access(request));
        self.ivars().acting.set(false);
    }

    /// Has the content's news be seen, where they came from elsewhere than
    /// the view.
    pub fn look(&self) {
        self.follow();
    }

    /// Where a view of the app's own stands, that the page has a place of this
    /// number for ([`gui::el::hosted`]). The app puts it in there.
    pub fn host(&self, number: u64) -> Retained<UIView> {
        self.ivars().stale.set(true);
        self.setNeedsLayout();
        Retained::into_super(self.ivars().stack.place(number, self))
    }

    /// The page has no place of this number any more.
    pub fn unhost(&self, number: u64) {
        self.ivars().stack.unhost(number);
    }

    /// How tall, in points, a hosted view wants to be at the width it has.
    pub fn tall(&self, number: u64, height: f64) {
        let height = (height * self.scale()).ceil() as f32;
        let page = number;
        self.tell(Input::PageTall { page, height });
    }

    /// A hosted view took the keyboard, or let it go.
    pub fn has_keys(&self, number: u64, has: bool) {
        self.tell(match has {
            true => Input::PageHasKeys(number),
            false => Input::PageLostKeys(number),
        });
    }

    // Where it stands.

    fn begin(&self) {
        let link = unsafe { CADisplayLink::displayLinkWithTarget_selector(self, sel!(refresh:)) };
        // As often as the display can: a phone that could go faster is
        // otherwise held at sixty.
        link.setPreferredFrameRateRange(CAFrameRateRange {
            minimum: 80.0,
            maximum: 120.0,
            preferred: 120.0,
        });
        link.setPaused(true);
        if let Some(keyboard) = self.ivars().keyboard.get() {
            keyboard.enters();
        }
        // In every mode, or it would stop while something else scrolls.
        unsafe { link.addToRunLoop_forMode(&NSRunLoop::currentRunLoop(), NSRunLoopCommonModes) };
        if let Some(before) = self.ivars().link.replace(Some(link)) {
            before.invalidate();
        }
        self.setNeedsLayout();
    }

    /// A link and a timer hold on to the view for as long as they run.
    fn end(&self) {
        if let Some(link) = self.ivars().link.take() {
            link.invalidate();
        }
        self.stop_waiting();
        // A page under another would keep the memory of a few full screens. It
        // is drawn again as it comes back, before it is seen.
        self.ivars().stack.let_go();
        self.ivars().stale.set(true);
        self.ivars().drew.set(false);
    }

    pub(crate) fn scale(&self) -> f64 {
        match unsafe { self.traitCollection().displayScale() } {
            0.0 => 3.0,
            scale => scale,
        }
    }

    pub(crate) fn pixels(&self, at: CGPoint) -> Point {
        let scale = self.scale();
        point((at.x * scale) as f32, (at.y * scale) as f32)
    }

    /// Tells the content how the view stands, if that changed.
    fn stand(&self, now: Time) {
        let ivars = self.ivars();
        let (Some(_), Some(keyboard)) = (UIView::window(self), ivars.keyboard.get()) else {
            return;
        };
        let scroll = self.scroll();
        if scroll.as_ref().is_some_and(|it| it.is_trying()) {
            return;
        }
        let covers = keyboard.covers(self, self.holds_keys(), now);
        ivars.laid.set(now);
        ivars.covers.set(covers);
        let (scale, size) = (self.scale(), self.bounds().size);
        // UIKit leaves it at 1 on a view that draws nothing itself, and
        // AccessKit goes by it to place what VoiceOver is told of.
        self.setContentScaleFactor(scale);
        let traits = self.traitCollection();
        let kept = scroll.as_ref().map_or(0.0, |it| it.kept_free());
        let free = scroll.as_ref().map_or(0.0, |it| it.refresh_tall());
        let mut edges = scroll.map_or_else(|| self.safeAreaInsets(), |it| it.safeAreaInsets());
        // The page goes under a bar that folds by its own scrolling: were its
        // beginning to follow the bar as well, it would go twice as far.
        let bar = ivars.bar.get();
        let top = bar.map_or(edges.top, |bar| bar.foot);
        let (top, folds) = self.goes_down(&ivars.foot, top, now, false);
        edges.top = top;
        // UIKit makes that room at one stroke, and only what it scrolls itself
        // goes there slowly.
        let (kept, opens) = self.goes_down(&ivars.kept, kept, now, true);
        ivars.folds.set(folds || opens);
        let whole = |it: f64| (it * scale).round() as f32;
        // How much larger than usual the system sets the words of a page.
        let body = UIFontMetrics::metricsForTextStyle(unsafe { UIFontTextStyleBody });
        let text = body.scaledValueForValue_compatibleWithTraitCollection(100.0, Some(&traits));
        let around = Around {
            width: whole(size.width) as u32,
            height: whole(size.height) as u32,
            scale: scale as f32,
            buttons: [0.0; 2],
            dark: unsafe { traits.userInterfaceStyle() } == UIUserInterfaceStyle::Dark,
            more_contrast: UIAccessibilityDarkerSystemColorsEnabled(),
            reduced_motion: UIAccessibilityIsReduceMotionEnabled(),
            scroll_bars: ScrollBars::Overlay,
            bounce: Bounce::Long,
            active: true,
            command: true,
            phone: Phone {
                edges: [edges.top, edges.right, edges.bottom, edges.left].map(whole),
                title: bar.map_or(0.0, |bar| whole(bar.title)),
                above: bar.map_or(0.0, |bar| whole(bar.above)),
                kept: whole(kept),
                free: whole(free),
                keyboard: whole(covers.by),
                text: (text / 100.0) as f32,
                fingers: Fingers::Apple,
            },
        };
        if around.width == 0 || around.height == 0 || ivars.around.get() == Some(around) {
            return;
        }
        ivars.around.set(Some(around));
        ivars.content.around(around, now);
        ivars.stale.set(true);
    }

    /// Where a view nobody sees, which is moved down to somewhere, is at a
    /// moment, and whether it is still on its way: in the animation this is
    /// called in, or in one of its own.
    fn goes_down(
        &self,
        view: &OnceCell<Retained<UIView>>,
        to: f64,
        now: Time,
        own: bool,
    ) -> (f64, bool) {
        let goes = view.get_or_init(|| {
            let goes = UIView::new(self.mtm());
            goes.setHidden(true);
            self.addSubview(&goes);
            goes
        });
        if goes.center().y != to {
            let moves = goes.clone();
            let moves = RcBlock::new(move || moves.setCenter(CGPoint::new(0.0, to)));
            let mtm = self.mtm();
            // It comes on the screen as it is.
            match self.ivars().around.get() {
                None => UIView::performWithoutAnimation(&moves, mtm),
                Some(_) if own => {
                    let options = UIViewAnimationOptions::empty();
                    UIView::animateWithSpringDuration_bounce_initialSpringVelocity_delay_options_animations_completion(
                        0.3, 0.0, 0.0, 0.0, options, &moves, None, mtm,
                    );
                }
                Some(_) => moves.call(()),
            }
        }
        let left = left_to_go(&goes.layer(), now);
        (to + left.unwrap_or(0.0), left.is_some())
    }

    /// The bar over the page has these heights now, or only the one.
    pub fn under(&self, bar: Option<Bar>) {
        if self.ivars().bar.replace(bar) != bar {
            self.setNeedsLayout();
        }
    }

    /// How much of the page's foot is covered as it was last laid out.
    pub(crate) fn foot(&self) -> f64 {
        let around = self.ivars().around.get();
        around.map_or(0.0, |it| f64::from(it.clear()[2]))
    }

    fn scroll(&self) -> Option<Retained<Scroll>> {
        self.superview()?.downcast::<Scroll>().ok()
    }

    // Drawing.

    fn wanted(&self) -> Option<Time> {
        self.ivars().done.borrow().frame
    }

    fn draw(&self, now: Time) {
        let ivars = self.ivars();
        if ivars.around.get().is_none() {
            return;
        }
        #[cfg(feature = "debug-tools")]
        let (began, worked) = (self::now(), crate::meter::worked());
        let frame = ivars.content.frame(now);
        #[cfg(feature = "debug-tools")]
        let made = self::now();
        let same = ivars
            .shown
            .borrow()
            .as_ref()
            .is_some_and(|it| Rc::ptr_eq(it, &frame));
        if same && !ivars.stale.get() {
            return;
        }
        // Said before it draws: a field taken out of the page lets the keyboard
        // go, and UIKit lays the page out again in the middle of this.
        ivars.stale.set(false);
        ivars.drew.set(true);
        let whole = ivars.stack.show(&frame, &ivars.gpu, self.scale(), self);
        #[cfg(feature = "debug-tools")]
        crate::meter::drew(crate::meter::Cost {
            make: (made - began).as_secs_f64() * 1e3,
            show: (self::now() - made).as_secs_f64() * 1e3,
            work: crate::meter::worked() - worked,
        });
        if !whole {
            // Tried again at the next refresh, where the display had nothing to
            // draw into.
            ivars.stale.set(true);
        }
        ivars.shown.replace(Some(frame));
        ivars.untold.set(true);
        self.go_on(now);
        self.tell_scroll();
    }

    /// Has the whole page go on beside the keyboard until its next frame, where
    /// all of it moves alike. A frame may be late, as the first are while the
    /// system brings the keyboard up, and the keyboard waits for none.
    fn go_on(&self, now: Time) {
        let key = NSString::from_str("beside the keyboard");
        let layer = self.layer();
        layer.removeAnimationForKey(&key);
        let ivars = self.ivars();
        ivars.carried.set(false);
        let (Some(around), Some(keyboard)) = (ivars.around.get(), ivars.keyboard.get()) else {
            return;
        };
        if !ivars.covers.get().moving {
            return;
        }
        let Phone {
            edges,
            keyboard: covers,
            ..
        } = around.phone;
        let at = point(around.width as f32 / 2.0, edges[0] + 1.0);
        if !ivars
            .content
            .moves_with_its_room(at, (covers - edges[2]).max(0.0))
        {
            return;
        }
        let foot = f64::from(edges[2]) / self.scale();
        if let Some(goes) = keyboard.goes_on(self, foot, ivars.laid.get(), now) {
            layer.addAnimation_forKey(&goes, Some(&key));
            ivars.carried.set(keyboard.is_rising(now));
        }
    }

    /// Whether nothing has to be laid out anew for where the keyboard is now:
    /// what comes in sight as the page goes up is behind the keyboard.
    fn is_carried(&self, now: Time) -> bool {
        let keyboard = self.ivars().keyboard.get();
        self.ivars().carried.get() && keyboard.is_some_and(|it| it.is_rising(now))
    }

    /// Has the scroll view around the page stand where the page is.
    fn tell_scroll(&self) {
        let (Some(scroll), Some(around)) = (self.scroll(), self.ivars().around.get()) else {
            return;
        };
        let (scale, top) = (self.scale(), around.phone.edges[0]);
        let middle = around.width as f32 / 2.0;
        let gone_at = |y: f32| self.content().gone_under(point(middle, y));
        // Where a line stands still under the bar only what is below it can be
        // pulled, and nothing goes under the bar.
        let pulled =
            || gone_at(around.height as f32 / 2.0).map(|[from, gone]| [from, gone.min(0.0)]);
        let [from, gone] = gone_at(top + 1.0).or_else(pulled).unwrap_or_default();
        let points = |px: f32| f64::from(px) / scale;
        scroll.goes_to(
            points(gone),
            points(top + around.phone.kept),
            points((from - top).max(0.0)),
        );
        scroll.fits(self);
    }

    /// Tells a screen reader of what was drawn since it was last told.
    fn tell_reader(&self) {
        let ivars = self.ivars();
        if !ivars.acting.get() && ivars.untold.replace(false) {
            ivars.told_at.set(now());
            ivars.access.update(&ivars.content, self.scale() as f32);
        }
    }

    /// Takes in what the content wants now.
    fn follow(&self) {
        let ivars = self.ivars();
        let wants = ivars.content.wants();
        let frame = wants.frame;
        let was = ivars.done.replace(wants.clone());
        self.give_keys(was.keyboard, wants.keyboard);
        ivars.menus.over_words(self, wants.over_words.as_ref());
        ivars.menus.magnifies(self, wants.under_finger);
        if wants.announced.0 != was.announced.0 {
            let words = NSString::from_str(&wants.announced.1);
            // SAFETY: a string is what an announcement takes, and the name
            // is the system's.
            unsafe {
                UIAccessibilityPostNotification(
                    UIAccessibilityAnnouncementNotification,
                    Some(&words),
                )
            };
        }
        if wants.ticks != was.ticks {
            UISelectionFeedbackGenerator::feedbackGeneratorForView(self).selectionChanged();
        }
        let moving = ivars.covers.get().moving || ivars.folds.get();
        let next = if moving { Some(Time::ZERO) } else { frame };
        let tells = ivars.told_at.get() + TOLD_EVERY;
        if tells <= now() {
            self.tell_reader();
        }
        let tells = ivars.untold.get().then_some(tells);
        self.schedule(next.into_iter().chain(tells).min());
    }

    /// Whether one of the hosted views has the keyboard.
    fn holds_keys(&self) -> bool {
        let ivars = self.ivars();
        let HasKeys::Page(number) = ivars.done.borrow().keyboard else {
            return false;
        };
        let hosted = ivars.stack.hosted(number);
        hosted.is_some_and(|it| it.isFirstResponder())
    }

    /// A hosted view takes the keyboard, or lets it go, as the page says. The
    /// page says so too where the view itself did it, and that changes
    /// nothing.
    fn give_keys(&self, was: HasKeys, now: HasKeys) {
        let ivars = self.ivars();
        let hosted = |number| ivars.stack.hosted(number);
        if was != now {
            ivars.owed_keys.set(match now {
                HasKeys::Page(number) => Some(number),
                _ => None,
            });
        }
        // Settled before the view is asked: it says it has the keyboard while
        // it is taking it, which comes back here.
        if let Some(number) = ivars.owed_keys.take() {
            // Asked again after the next frame where it is not in the window
            // yet: the frame puts it there.
            if !hosted(number).is_some_and(|it| it.window().is_some() && it.becomeFirstResponder())
            {
                ivars.owed_keys.set(Some(number));
            }
        } else if was != now
            && let HasKeys::Page(number) = was
            && let Some(view) = hosted(number)
            && view.isFirstResponder()
        {
            view.resignFirstResponder();
        }
    }

    /// Has a frame drawn at the refresh this moment falls in, and the display
    /// let be until then.
    fn schedule(&self, at: Option<Time>) {
        let ivars = self.ivars();
        let link = ivars.link.borrow().clone();
        let Some(link) = link else { return };
        self.stop_waiting();
        let at = match ivars.stale.get() || ivars.drew.get() {
            true => Some(Time::ZERO),
            false => at,
        };
        let Some(at) = at else {
            return link.setPaused(true);
        };
        let wait = at.saturating_sub(now()).as_secs_f64();
        // Within a frame or so the display's own next refresh is the one.
        let soon = wait < 0.02;
        link.setPaused(!soon);
        if !soon {
            let timer = unsafe {
                NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                    wait - 0.01,
                    self,
                    sel!(timeCame:),
                    None,
                    false,
                )
            };
            unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
            ivars.timer.replace(Some(timer));
        }
    }

    fn stop_waiting(&self) {
        if let Some(timer) = self.ivars().timer.take() {
            timer.invalidate();
        }
    }

    // Fingers.

    fn lands_on(&self, at: CGPoint, event: Option<&UIEvent>) -> Option<Retained<UIView>> {
        if self.isHidden() || !self.isUserInteractionEnabled() || !within(self.bounds(), at) {
            return None;
        }
        if let Under::Page(number) = self.content().under(self.pixels(at))
            && let Some(clip) = self.ivars().stack.clip(number)
            && let Some(hit) =
                clip.hitTest_withEvent(clip.convertPoint_fromView(at, Some(self)), event)
        {
            return Some(hit);
        }
        Some(Retained::into_super(self.retain()))
    }

    fn may_begin(&self, gesture: &UIGestureRecognizer) -> bool {
        let Some(pan) = gesture.downcast_ref::<UIPanGestureRecognizer>() else {
            return true;
        };
        // The keyboard's own, which only follows the finger ([`Scroll`]).
        if pan
            .view()
            .is_some_and(|it| std::ptr::eq::<UIView>(&*it, &**self))
        {
            return true;
        }
        // It counts how far it went from here on, so what it knows by now is
        // how fast it goes.
        let by = pan.velocityInView(Some(self));
        // The swipe from the edge may still hold the touch back, so that the
        // page has not heard of the finger. The gesture knows where it is.
        let from = self.ivars().finger.get();
        let mut from = from.unwrap_or_else(|| pan.locationInView(Some(self)));
        // It has come some way from the edge by now.
        if goes_back_from_edge(pan) {
            from.x = 0.0;
        } else if let Some(edge) = pan.downcast_ref::<UIScreenEdgePanGestureRecognizer>()
            && edge.edges() == UIRectEdge::Right
        {
            from.x = self.bounds().size.width;
        }
        let [left, right] = self.content().sideways(self.pixels(from));
        // What scrolls down goes on scrolling when the finger strays, and
        // what scrolls sideways goes before going back.
        by.x.abs() > by.y.abs() && !(if by.x > 0.0 { left } else { right })
    }

    fn read_at(&self, at: CGPoint) -> Option<Retained<AnyObject>> {
        let ivars = self.ivars();
        if let Under::Page(number) = ivars.content.under(self.pixels(at)) {
            let clip = ivars.stack.clip(number)?;
            let at = clip.convertPoint_fromView(at, Some(self));
            let none: Option<&UIEvent> = None;
            return unsafe { msg_send![&*clip, accessibilityHitTest: at, withEvent: none] };
        }
        self.tell_reader();
        ivars.access.at(self, at)
    }

    fn touched(&self, touch: &UITouch, how: Touching) {
        let when = Time::from_secs_f64(touch.timestamp());
        self.felt(touch.locationInView(Some(self)), when, how);
    }

    fn felt(&self, at: CGPoint, when: Time, how: Touching) {
        let at = self.pixels(at);
        self.tell(Input::Touch(Touch { at, when, how }));
    }
}

/// Whether it is the system's swipe from the edge of the screen, rather than
/// its other one, from anywhere on the page.
fn goes_back_from_edge(pan: &UIPanGestureRecognizer) -> bool {
    let around = pan.view().and_then(|view| view.nextResponder());
    let around = around.and_then(|it| it.downcast::<UINavigationController>().ok());
    let swipe = around.and_then(|it| it.interactivePopGestureRecognizer());
    swipe.is_some_and(|swipe| std::ptr::eq::<UIGestureRecognizer>(&*swipe, &**pan))
}

fn within(bounds: CGRect, at: CGPoint) -> bool {
    let CGRect { origin, size } = bounds;
    (origin.x..origin.x + size.width).contains(&at.x)
        && (origin.y..origin.y + size.height).contains(&at.y)
}

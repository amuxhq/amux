//! The view a window's content lives in: what the system tells it, and what
//! the content wants of the system.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use gui::geom::{Point, Rect, Size, point};
use gui::paint::Frame;
use gui::window::{
    Around, Ask, Bounce, Button, Clip, Content, Cursor, Drag, Input, Key, Keyboard, MenuItem,
    Modifiers, Phone, Press, Scroll, ScrollBars, Scrolling, Time, Under, Wants,
};
use gui_apple::Gpu;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel,
};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_quartz_core::CADisplayLink;

use crate::access::Access;
use crate::clipboard::Dragged;
use crate::surfaces::{Edge, Stack, points};
use crate::{app, clipboard, keys, menus, page, window};

/// How far one line of a wheel goes, in points, as WebKit counts it. The
/// system has already sped a fast turn up.
const LINE: f64 = 40.0;

/// How often a window nobody sees is drawn while it moves.
const REFRESH: Time = Time::from_millis(16);

/// How long after the last frame a window keeps what it draws the next in.
const SPARES: Time = Time::from_secs(1);

pub struct Inner {
    content: Rc<dyn Content>,
    gpu: Rc<Gpu>,
    title_row: Option<f64>,
    /// Drawn as the window in front though no display shows it.
    unseen: bool,
    /// The system's clipboard; a window nobody sees leaves the person's be.
    board: Retained<NSPasteboard>,
    around: Cell<Option<Around>>,
    /// What the content wanted when last looked at, and was given.
    done: RefCell<Wants>,
    shown: RefCell<Option<Rc<Frame>>>,
    /// The window changed since it was drawn, whatever the content says.
    stale: Cell<bool>,
    stack: Stack,
    /// When it last drew, while that is less than [`SPARES`] ago or so.
    drew: Cell<Option<Time>>,
    link: OnceCell<Retained<CADisplayLink>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    /// When a window nobody sees is to be drawn next.
    due: Cell<Option<Time>>,
    /// A press with Control held is the second button until it is let go.
    second: Cell<bool>,
    modifiers: Cell<Modifiers>,
    /// There is a folder among the files dragged over the window.
    /// What is dragged over it has a folder, and is only words.
    drags: Cell<(bool, bool)>,
    /// The items of the menu open now, or being opened.
    menu: RefCell<Vec<MenuItem>>,
    /// Whether the keystroke being handled turned out to be one that does
    /// something rather than types.
    pub(crate) commanded: Cell<bool>,
    /// Whether the input method has words it has not finished with.
    pub(crate) composing: Cell<bool>,
    access: Access,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxContentView"]
    #[ivars = Inner]
    pub struct View;

    /// Standing in a window.
    impl View {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        // A press on a window behind another both brings it forward and does
        // what it was aimed at, as in the system's own sidebars.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn mouse_down_can_move_window(&self) -> bool {
            false
        }

        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, at: NSPoint) -> Option<Retained<NSView>> {
            self.lands_on(self.convertPoint_fromView(at, unsafe { self.superview() }.as_deref()))
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.stand();
        }

        // Within the same step as the window's own change of size, so its
        // edge and what is in it move as one.
        #[unsafe(method(layout))]
        fn layout(&self) {
            let _: () = unsafe { msg_send![super(self), layout] };
            if self.ivars().stale.get() {
                self.draw(app::now());
                app::look_round();
            }
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn moved_to_window(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidMoveToWindow] };
            self.stand();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn backing_changed(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidChangeBackingProperties] };
            self.stand();
        }

        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn appearance_changed(&self) {
            let _: () = unsafe { msg_send![super(self), viewDidChangeEffectiveAppearance] };
            self.stand();
        }

        #[unsafe(method(settingsChanged:))]
        fn settings_changed(&self, _: &NSNotification) {
            self.stand();
        }

        #[unsafe(method(titleBarMoved:))]
        fn title_bar_moved(&self, _: &NSNotification) {
            self.place_buttons();
        }

        #[unsafe(method(refresh:))]
        fn refresh(&self, link: &CADisplayLink) {
            self.refreshed(app::at(link.targetTimestamp()));
        }

        #[unsafe(method(timeCame:))]
        fn time_came(&self, _: &NSTimer) {
            self.ivars().timer.replace(None);
            self.schedule(Some(app::now()));
        }

        #[unsafe(method(rested:))]
        fn rested(&self, _: &NSTimer) {
            let ivars = self.ivars();
            let Some(drew) = ivars.drew.get() else { return };
            match (drew + SPARES).checked_sub(app::now()) {
                Some(left) if !left.is_zero() => self.rest_in(left),
                _ => {
                    ivars.drew.set(None);
                    ivars.stack.let_go();
                }
            }
        }
    }

    /// The pointer.
    impl View {
        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            let _: () = unsafe { msg_send![super(self), updateTrackingAreas] };
            if self.trackingAreas().is_empty() {
                let options = NSTrackingAreaOptions::MouseMoved
                    | NSTrackingAreaOptions::MouseEnteredAndExited
                    | NSTrackingAreaOptions::CursorUpdate
                    | NSTrackingAreaOptions::ActiveInActiveApp
                    | NSTrackingAreaOptions::InVisibleRect;
                let area = unsafe {
                    NSTrackingArea::initWithRect_options_owner_userInfo(
                        NSTrackingArea::alloc(),
                        NSRect::ZERO,
                        options,
                        Some(self),
                        None,
                    )
                };
                self.addTrackingArea(&area);
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _: &NSEvent) {
            if NSEvent::pressedMouseButtons() == 0 {
                self.tell(Input::Left);
            }
        }

        #[unsafe(method(cursorUpdate:))]
        fn cursor_update(&self, event: &NSEvent) {
            self.show_cursor(self.place(event));
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if self.ivars().content.under(self.place(event)) == Under::Title {
                return self.title_pressed(event);
            }
            let second = event
                .modifierFlags()
                .contains(NSEventModifierFlags::Control);
            self.ivars().second.set(second);
            self.tell(Input::Down(self.press(event)));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let press = self.press(event);
            self.ivars().second.set(false);
            self.tell(Input::Up(press));
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.tell(Input::Down(self.press(event)));
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            self.tell(Input::Up(self.press(event)));
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.tell(Input::Down(self.press(event)));
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            self.tell(Input::Up(self.press(event)));
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let smooth = event.hasPreciseScrollingDeltas();
            let (phase, coast) = (event.phase(), event.momentumPhase());
            let over = NSEventPhase::Ended | NSEventPhase::Cancelled;
            let how = if !smooth {
                Scrolling::Wheel
            } else if phase.intersects(over) {
                Scrolling::Lifted
            } else if coast.is_empty() {
                Scrolling::Fingers
            } else {
                Scrolling::Momentum
            };
            let by = match how {
                Scrolling::Lifted => Point::default(),
                _ => {
                    let each = self.scale() * if smooth { 1.0 } else { LINE };
                    point(
                        (event.scrollingDeltaX() * each) as f32,
                        (event.scrollingDeltaY() * each) as f32,
                    )
                }
            };
            let at = self.place(event);
            self.tell(Input::Scroll(Scroll { at, by, how }));
        }
    }

    /// The keyboard.
    impl View {
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if self.type_with(event) {
                return;
            }
            if let Some(press) = keys::press(event) {
                self.tell(Input::Key(press));
            }
        }

        // Command with a full stop, a Mac's other Escape, is offered round
        // as a shortcut and never arrives as a key pressed.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            let command = Modifiers {
                command: true,
                ..Modifiers::default()
            };
            match keys::press(event) {
                Some(press) if (press.key, press.modifiers) == (Key::Char('.'), command) => {
                    self.tell(Input::Key(press));
                    true
                }
                _ => unsafe { msg_send![super(self), performKeyEquivalent: event] },
            }
        }

        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, event: &NSEvent) {
            self.hold(keys::modifiers(event.modifierFlags()));
        }

        #[unsafe(method(undo:))]
        fn undo(&self, item: Option<&AnyObject>) {
            self.edit(item);
        }

        #[unsafe(method(redo:))]
        fn redo(&self, item: Option<&AnyObject>) {
            self.edit(item);
        }

        #[unsafe(method(cut:))]
        fn cut(&self, item: Option<&AnyObject>) {
            self.edit(item);
        }

        #[unsafe(method(copy:))]
        fn copy(&self, item: Option<&AnyObject>) {
            self.edit(item);
        }

        #[unsafe(method(paste:))]
        fn paste(&self, item: Option<&AnyObject>) {
            self.edit(item);
        }

        #[unsafe(method(delete:))]
        fn delete(&self, item: Option<&AnyObject>) {
            self.edit(item);
        }

        #[unsafe(method(selectAll:))]
        fn select_all(&self, item: Option<&AnyObject>) {
            self.edit(item);
        }

        #[unsafe(method(centerSelectionInVisibleArea:))]
        fn reveal(&self, item: Option<&AnyObject>) {
            self.edit(item);
        }

        #[unsafe(method(chosen:))]
        fn chosen(&self, item: &NSMenuItem) {
            self.tell(Input::Chosen(item.tag() as u32));
        }

        #[unsafe(method(openMenu:))]
        fn open_menu(&self, at: &NSValue) {
            let items = self.ivars().menu.borrow().clone();
            let menu = menus::standing_alone(&items, self, self.mtm());
            menu.popUpMenuPositioningItem_atLocation_inView(
                None,
                unsafe { at.pointValue() },
                Some(self),
            );
            self.ivars().menu.take();
            self.tell(Input::MenuClosed);
        }
    }

    /// What VoiceOver reads.
    impl View {
        #[unsafe(method_id(accessibilityChildren))]
        fn accessibility_children(&self) -> Option<Retained<NSArray>> {
            let ivars = self.ivars();
            Some(
                ivars
                    .access
                    .children(self, &ivars.content, ivars.stack.pages()),
            )
        }

        #[unsafe(method_id(accessibilityFocusedUIElement))]
        fn accessibility_focused(&self) -> Option<Retained<AnyObject>> {
            let ivars = self.ivars();
            ivars.access.focused(self, &ivars.content)
        }

        #[unsafe(method_id(accessibilityHitTest:))]
        fn accessibility_hit_test(&self, at: NSPoint) -> Option<Retained<AnyObject>> {
            self.read_at(at)
        }
    }

    unsafe impl NSObjectProtocol for View {}

    unsafe impl NSMenuItemValidation for View {
        #[unsafe(method(validateMenuItem:))]
        fn validate(&self, item: &NSMenuItem) -> bool {
            self.ready(item)
        }
    }

    unsafe impl NSDraggingDestination for View {
        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, drag: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            self.ivars()
                .drags
                .set(match clipboard::dragged(&drag.draggingPasteboard()) {
                    Some(Dragged::Files(files)) => (files.iter().any(|it| it.is_dir()), false),
                    Some(Dragged::Words(_)) => (false, true),
                    Some(Dragged::Picture) | None => (false, false),
                });
            self.dragged(drag)
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, drag: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            self.dragged(drag)
        }

        #[unsafe(method(draggingExited:))]
        fn dragging_exited(&self, _: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            self.tell(Input::Drag(Drag::Left));
        }

        #[unsafe(method(performDragOperation:))]
        fn dropped(&self, drag: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let at = self.pixels(self.convertPoint_fromView(drag.draggingLocation(), None));
            let clip = clipboard::dropped(&drag.draggingPasteboard());
            let taken = clip != Clip::default();
            self.tell(Input::Drag(Drag::Dropped { at, clip }));
            taken
        }
    }

    unsafe impl NSWindowDelegate for View {
        #[unsafe(method(windowDidResize:))]
        fn window_resized(&self, _: &NSNotification) {
            self.place_buttons();
        }

        // Once for each event: a button may be moved by itself.
        #[unsafe(method(windowDidUpdate:))]
        fn window_updated(&self, _: &NSNotification) {
            self.place_buttons();
        }

        #[unsafe(method(windowWillEnterFullScreen:))]
        fn window_filling(&self, _: &NSNotification) {
            self.ivars().stack.moving.set(true);
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn window_filled(&self, _: &NSNotification) {
            self.moved_screen();
        }

        #[unsafe(method(windowDidFailToEnterFullScreen:))]
        fn window_not_filled(&self, _: &NSWindow) {
            self.moved_screen();
        }

        #[unsafe(method(windowWillExitFullScreen:))]
        fn window_unfilling(&self, _: &NSNotification) {
            self.ivars().stack.moving.set(true);
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn window_unfilled(&self, _: &NSNotification) {
            self.moved_screen();
        }

        #[unsafe(method(windowDidFailToExitFullScreen:))]
        fn window_not_unfilled(&self, _: &NSWindow) {
            self.moved_screen();
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn window_got_keys(&self, _: &NSNotification) {
            if let Some(window) = self.window() {
                app::in_front(&window);
            }
            self.stand();
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_lost_keys(&self, _: &NSNotification) {
            self.stand();
            // A key let go elsewhere is not heard here.
            self.hold(Modifiers::default());
        }

        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn window_covered(&self, _: &NSNotification) {
            app::look_round();
        }

        #[unsafe(method(windowWillClose:))]
        fn window_closing(&self, _: &NSNotification) {
            if let Some(window) = self.window() {
                app::closed(&window);
            }
        }
    }

    unsafe impl NSTextInputClient for View {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, words: &AnyObject, over: NSRange) {
            self.put(words, over);
        }

        #[unsafe(method(doCommandBySelector:))]
        fn do_command(&self, _: Sel) {
            // Not what the system would have it do: the toolkit has its own
            // list of what keys do, the same one its tests press.
            self.ivars().commanded.set(true);
        }

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, words: &AnyObject, selected: NSRange, over: NSRange) {
            self.compose(words, selected, over);
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            self.finish();
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            self.selected()
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            self.marked()
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            self.marked().length > 0
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn substring(
            &self,
            range: NSRange,
            actual: *mut NSRange,
        ) -> Option<Retained<NSAttributedString>> {
            self.words(range, actual)
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect(&self, range: NSRange, actual: *mut NSRange) -> NSRect {
            self.words_at(range, actual)
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_index(&self, at: NSPoint) -> usize {
            self.word_under(at)
        }
    }
);

impl View {
    pub fn new(
        content: Rc<dyn Content>,
        title_row: Option<f64>,
        unseen: bool,
        size: NSSize,
        mtm: MainThreadMarker,
    ) -> Retained<Self> {
        let made = Self::alloc(mtm).set_ivars(Inner {
            content,
            gpu: Gpu::shared(),
            title_row,
            unseen,
            board: match unseen {
                true => NSPasteboard::pasteboardWithUniqueName(),
                false => NSPasteboard::generalPasteboard(),
            },
            around: Cell::new(None),
            done: RefCell::default(),
            shown: RefCell::default(),
            stale: Cell::new(true),
            stack: Stack::default(),
            link: OnceCell::new(),
            drew: Cell::new(None),
            timer: RefCell::default(),
            due: Cell::new(None),
            second: Cell::new(false),
            modifiers: Cell::default(),
            drags: Cell::default(),
            menu: RefCell::default(),
            commanded: Cell::new(false),
            composing: Cell::new(false),
            access: Access::default(),
        });
        let frame = NSRect::new(NSPoint::ZERO, size);
        let view: Retained<Self> = unsafe { msg_send![super(made), initWithFrame: frame] };
        view.setWantsLayer(true);
        let kinds = unsafe {
            [
                NSPasteboardTypeFileURL,
                NSPasteboardTypePNG,
                NSPasteboardTypeTIFF,
                NSPasteboardTypeString,
            ]
        };
        view.registerForDraggedTypes(&NSArray::from_slice(&kinds));
        let link = unsafe { view.displayLinkWithTarget_selector(&view, sel!(refresh:)) };
        link.setPaused(true);
        // In every mode, or it would stop while the person holds a menu open
        // or a window's edge.
        unsafe { link.addToRunLoop_forMode(&NSRunLoop::currentRunLoop(), NSRunLoopCommonModes) };
        let _ = view.ivars().link.set(link);
        view.watch_settings();
        view
    }

    fn watch_settings(&self) {
        let watch = |center: &NSNotificationCenter, name: &NSNotificationName| unsafe {
            center.addObserver_selector_name_object(self, sel!(settingsChanged:), Some(name), None);
        };
        unsafe {
            watch(
                &NSNotificationCenter::defaultCenter(),
                NSPreferredScrollerStyleDidChangeNotification,
            );
            watch(
                &NSWorkspace::sharedWorkspace().notificationCenter(),
                NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
            );
        }
    }

    pub(crate) fn content(&self) -> &Rc<dyn Content> {
        &self.ivars().content
    }

    pub(crate) fn wanted(&self) -> Wants {
        self.ivars().done.borrow().clone()
    }

    /// What has the keyboard, and how it stands, is as the system knows it:
    /// it made the change itself.
    pub(crate) fn keyboard_known(&self) {
        let keyboard = self.content().wants().keyboard;
        self.ivars().done.borrow_mut().keyboard = keyboard;
    }

    pub(crate) fn tell(&self, input: Input) {
        self.content().input(input, app::now());
        app::look_round();
    }

    // Where the window stands.

    pub(crate) fn scale(&self) -> f64 {
        self.window().map_or(2.0, |it| it.backingScaleFactor())
    }

    pub(crate) fn pixels(&self, at: NSPoint) -> Point {
        let scale = self.scale();
        point((at.x * scale) as f32, (at.y * scale) as f32)
    }

    fn place(&self, event: &NSEvent) -> Point {
        self.pixels(self.convertPoint_fromView(event.locationInWindow(), None))
    }

    /// Tells the content how the window stands, if that changed.
    pub(crate) fn stand(&self) {
        let ivars = self.ivars();
        let Some(window) = self.window() else { return };
        let scale = self.scale();
        let size = self.bounds().size;
        let mtm = self.mtm();
        let full = window.styleMask().contains(NSWindowStyleMask::FullScreen);
        let workspace = NSWorkspace::sharedWorkspace();
        let looks = unsafe { [NSAppearanceNameAqua, NSAppearanceNameDarkAqua] };
        let dark = self
            .effectiveAppearance()
            .bestMatchFromAppearancesWithNames(&NSArray::from_slice(&looks));
        let around = Around {
            width: (size.width * scale).round() as u32,
            height: (size.height * scale).round() as u32,
            scale: scale as f32,
            buttons: match ivars.title_row {
                Some(_) if !full => [(window::BUTTONS_ROOM * scale) as f32, 0.0],
                _ => [0.0; 2],
            },
            dark: dark.is_some_and(|it| &*it == unsafe { NSAppearanceNameDarkAqua }),
            more_contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
            reduced_motion: workspace.accessibilityDisplayShouldReduceMotion(),
            scroll_bars: match NSScroller::preferredScrollerStyle(mtm) {
                NSScrollerStyle::Legacy => ScrollBars::Always,
                _ => ScrollBars::Overlay,
            },
            bounce: Bounce::Long,
            active: ivars.unseen || window.isKeyWindow(),
            command: true,
            phone: Phone::NONE,
        };
        if around.width == 0 || around.height == 0 || ivars.around.get() == Some(around) {
            return;
        }
        ivars.around.set(Some(around));
        ivars.content.around(around, app::now());
        ivars.stale.set(true);
        self.setNeedsLayout(true);
        ivars.access.focus(around.active);
        app::look_round();
    }

    /// Done going to or from full screen, or giving it up.
    fn moved_screen(&self) {
        self.ivars().stack.moving.set(false);
        self.stand();
    }

    /// The system lays its buttons out at moments that have no word of their
    /// own, going dark among them, with no event after for a long time.
    pub(crate) fn keep_buttons(&self) {
        self.place_buttons();
        let (Some(_), Some(window)) = (self.ivars().title_row, self.window()) else {
            return;
        };
        if let Some((_, holder)) = window::title_bar(&window) {
            holder.setPostsFrameChangedNotifications(true);
            unsafe {
                NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                    self,
                    sel!(titleBarMoved:),
                    Some(NSViewFrameDidChangeNotification),
                    Some(&holder),
                );
            }
        }
    }

    pub(crate) fn place_buttons(&self) {
        let Some(window) = self.window() else { return };
        let full = window.styleMask().contains(NSWindowStyleMask::FullScreen);
        if let (Some(row), false) = (self.ivars().title_row, full) {
            window::place_buttons(&window, row);
        }
    }

    // Drawing.

    /// What a display's refresh is to the others.
    #[cfg(feature = "unseen")]
    pub(crate) fn refresh_unseen(&self) {
        let now = app::now();
        if self.ivars().due.get().is_some_and(|due| due <= now) {
            self.ivars().due.set(None);
            self.refreshed(now);
        }
    }

    #[cfg(feature = "unseen")]
    pub(crate) fn unseen_due(&self) -> Option<Time> {
        self.ivars().due.get()
    }

    fn refreshed(&self, now: Time) {
        if self.ivars().stale.get() || self.wanted().frame.is_some_and(|it| it <= now) {
            self.draw(now);
        }
        app::look_round();
    }

    fn draw(&self, now: Time) {
        let ivars = self.ivars();
        if ivars.around.get().is_none() {
            return;
        }
        let frame = ivars.content.frame(now);
        let same = ivars
            .shown
            .borrow()
            .as_ref()
            .is_some_and(|it| Rc::ptr_eq(it, &frame));
        if same && !ivars.stale.get() {
            return;
        }
        let whole = ivars.stack.show(&frame, &ivars.gpu, self.scale(), self);
        // Tried again at the next refresh where the display had nothing to
        // draw into.
        ivars.stale.set(!whole);
        if ivars.drew.replace(Some(app::now())).is_none() {
            self.rest_in(SPARES);
        }
        let before = ivars.shown.replace(Some(frame.clone()));
        // Given its colour again, the same one too, AppKit lays the whole
        // window out anew.
        if before.is_none_or(|it| it.ground != frame.ground)
            && let Some(window) = self.window()
        {
            let [red, green, blue, alpha] = frame.ground.0.map(|it| f64::from(it) / 255.0);
            let ground = NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, alpha);
            // Shows only where the window is ever a step ahead of the frame.
            window.setBackgroundColor(Some(&ground));
        }
        ivars.access.update(&ivars.content);
    }

    /// Has it looked, after this long, whether the window came to rest.
    fn rest_in(&self, time: Time) {
        unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                time.as_secs_f64(),
                self,
                sel!(rested:),
                None,
                false,
            )
        };
    }

    /// Has a frame drawn at the refresh this moment falls in, and the display
    /// let be until then.
    fn schedule(&self, at: Option<Time>) {
        let ivars = self.ivars();
        let Some(link) = ivars.link.get() else { return };
        let visible = ivars.unseen
            || self.window().is_some_and(|it| {
                it.occlusionState()
                    .contains(NSWindowOcclusionState::Visible)
            });
        let at = if ivars.stale.get() {
            Some(Time::ZERO)
        } else {
            at
        };
        let wait = match at {
            Some(at) if visible => at.saturating_sub(app::now()),
            _ => {
                ivars.due.set(None);
                self.stop_waiting();
                link.setPaused(true);
                return;
            }
        };
        // No display tells a window it does not show, which goes by the clock.
        if ivars.unseen {
            let next = app::now() + wait.max(REFRESH);
            let due = ivars.due.get().map_or(next, |due| due.min(next));
            ivars.due.set(Some(due));
            #[cfg(feature = "unseen")]
            crate::unseen::wake_by(due);
            return;
        }
        let wait = wait.as_secs_f64();
        // Within a frame or so the display's own next refresh is the one.
        let soon = wait < 0.02;
        link.setPaused(!soon);
        self.stop_waiting();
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

    // What the content wants.

    /// Does what the content wants now and did not before.
    pub(crate) fn follow(&self) {
        let ivars = self.ivars();
        let wants = ivars.content.wants();
        let before = ivars.done.replace(wants.clone());
        let Some(window) = self.window() else { return };
        if wants.title != before.title {
            window.setTitle(&NSString::from_str(&wants.title));
            self.place_buttons();
        }
        if wants.least != before.least {
            self.keep_least(&window, wants.least);
        }
        if wants.cursor != before.cursor {
            let at = self.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
            if self.mouse_inRect(at, self.bounds()) && window.isKeyWindow() {
                self.show_cursor(self.pixels(at));
            }
        }
        self.follow_keyboard(before.keyboard, wants.keyboard);
        self.schedule(wants.frame);
    }

    fn keep_least(&self, window: &NSWindow, least: Size) {
        let least = points(Rect::of(Point::default(), least), self.scale()).size;
        window.setContentMinSize(least);
        let size = self.bounds().size;
        if size.width < least.width || size.height < least.height {
            window.setContentSize(NSSize::new(
                size.width.max(least.width),
                size.height.max(least.height),
            ));
        }
    }

    fn follow_keyboard(&self, before: Keyboard, now: Keyboard) {
        let Some(window) = self.window() else { return };
        let holder = window
            .firstResponder()
            .and_then(|it| it.downcast::<NSView>().ok())
            .and_then(|it| self.ivars().stack.page_of(&it));
        match now {
            Keyboard::Page(page) if holder != Some(page) => {
                // Only once it is in the window, which is after the frame
                // that first places it.
                if let Some(web) = page::view(page)
                    && web.isDescendantOf(self)
                {
                    window.makeFirstResponder(Some(&web));
                }
            }
            Keyboard::Page(_) => {}
            Keyboard::Keys | Keyboard::Field(_) => {
                if holder.is_some() {
                    window.makeFirstResponder(Some(self));
                }
                if now != before {
                    self.field_changed(before, now);
                }
            }
        }
    }

    /// The window's keyboard went to one of its views.
    pub(crate) fn keyboard_moved(&self) {
        let holder = self.window().and_then(|it| it.firstResponder());
        let holder = holder.and_then(|it| it.downcast::<NSView>().ok());
        if let Some(edge) = holder.as_ref().and_then(|it| it.downcast_ref::<Edge>()) {
            let (page, back) = edge.left();
            return self.tell(Input::LeftPage { page, back });
        }
        if let Some(page) = holder.and_then(|it| self.ivars().stack.page_of(&it))
            && self.ivars().content.wants().keyboard != Keyboard::Page(page)
        {
            self.tell(Input::PageHasKeys(page));
        }
    }

    pub(crate) fn ask(&self, ask: Ask) {
        let board = &self.ivars().board;
        match ask {
            Ask::Copy(clip) => clipboard::write(board, &clip),
            Ask::Paste => self.tell(Input::Pasted(clipboard::read(board))),
            // Only what is under a finger asks.
            Ask::CanPaste => {}
            Ask::Menu { items, at, .. } => {
                self.ivars().menu.replace(items);
                let at = Rect {
                    x: at.x,
                    y: at.y,
                    ..Rect::default()
                };
                let at = unsafe { NSValue::valueWithPoint(points(at, self.scale()).origin) };
                // An open menu holds its caller until it goes away, and the
                // caller is the content.
                unsafe {
                    self.performSelector_withObject_afterDelay_inModes(
                        sel!(openMenu:),
                        Some(&at),
                        0.0,
                        &NSArray::from_slice(&[NSRunLoopCommonModes]),
                    );
                }
            }
            Ask::DragWindow => {
                let event = NSApplication::sharedApplication(self.mtm()).currentEvent();
                if let (Some(window), Some(event)) = (self.window(), event) {
                    window.performWindowDragWithEvent(&event);
                }
            }
        }
    }

    // The pointer.

    fn lands_on(&self, at: NSPoint) -> Option<Retained<NSView>> {
        if !self.mouse_inRect(at, self.bounds()) {
            return None;
        }
        match self.ivars().content.under(self.pixels(at)) {
            Under::Page(page) => self.ivars().stack.clip(page)?.hitTest(at),
            Under::Content | Under::Title => Some(Retained::into_super(self.retain())),
        }
    }

    fn read_at(&self, at: NSPoint) -> Option<Retained<AnyObject>> {
        let ivars = self.ivars();
        let inside = self.window()?.convertPointFromScreen(at);
        let inside = self.convertPoint_fromView(inside, None);
        if let Under::Page(page) = ivars.content.under(self.pixels(inside)) {
            let clip = ivars.stack.clip(page)?;
            return unsafe { msg_send![&*clip, accessibilityHitTest: at] };
        }
        ivars.access.at(self, &ivars.content, at)
    }

    fn moved(&self, event: &NSEvent) {
        let at = self.place(event);
        self.tell(Input::Moved(at));
        self.show_cursor(at);
    }

    /// A page shows its own, which only it knows.
    fn show_cursor(&self, at: Point) {
        if matches!(self.ivars().content.under(at), Under::Page(_)) {
            return;
        }
        let cursor = match self.ivars().done.borrow().cursor {
            Cursor::Arrow => NSCursor::arrowCursor(),
            Cursor::Hand => NSCursor::pointingHandCursor(),
            Cursor::Text => NSCursor::IBeamCursor(),
            #[expect(deprecated, reason = "what replaced it draws the same and asks more")]
            Cursor::Columns => NSCursor::resizeLeftRightCursor(),
        };
        cursor.set();
    }

    fn press(&self, event: &NSEvent) -> Press {
        let button = match event.buttonNumber() {
            0 if self.ivars().second.get() => Button::Second,
            0 => Button::Main,
            1 => Button::Second,
            3 => Button::Back,
            4 => Button::Forward,
            _ => Button::Middle,
        };
        Press {
            at: self.place(event),
            button,
            clicks: u32::try_from(event.clickCount()).unwrap_or(1),
            modifiers: keys::modifiers(event.modifierFlags()),
        }
    }

    /// The title row's empty ground moves the window, and does on a double
    /// click what the person chose for title bars.
    fn title_pressed(&self, event: &NSEvent) {
        let Some(window) = self.window() else { return };
        if event.clickCount() != 2 {
            return window.performWindowDragWithEvent(event);
        }
        let chosen = NSUserDefaults::standardUserDefaults()
            .stringForKey(ns_string!("AppleActionOnDoubleClick"))
            .map(|it| it.to_string());
        match chosen.as_deref() {
            Some("Minimize") => window.performMiniaturize(None),
            Some("None") => {}
            _ => window.performZoom(None),
        }
    }

    fn dragged(&self, drag: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
        let at = self.pixels(self.convertPoint_fromView(drag.draggingLocation(), None));
        let (folders, words) = self.ivars().drags.get();
        self.tell(Input::Drag(Drag::Over { at, folders, words }));
        match self.ivars().content.takes_drag() {
            true => NSDragOperation::Copy,
            false => NSDragOperation::None,
        }
    }

    // The keyboard.

    fn hold(&self, modifiers: Modifiers) {
        if self.ivars().modifiers.replace(modifiers) != modifiers {
            self.tell(Input::Modifiers(modifiers));
        }
    }

    /// One of the system's editing commands, from the item for it.
    fn edit(&self, item: Option<&AnyObject>) {
        if let Some(item) = item.and_then(|it| it.downcast_ref::<NSMenuItem>()) {
            self.tell(Input::Chosen(item.tag() as u32));
        }
    }

    /// Whether an item can be chosen now, as the content last said.
    pub(crate) fn ready(&self, item: &NSMenuItem) -> bool {
        let number = item.tag() as u32;
        let ivars = self.ivars();
        let menus = ivars.content.wants().menus;
        let menu = ivars.menu.borrow();
        let found = menus::find(&menu, number).or_else(|| menus::find(&menus, number));
        matches!(found, Some(MenuItem::Item { off: None, .. }))
    }
}

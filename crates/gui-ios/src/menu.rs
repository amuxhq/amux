//! The system's menus, with the page's items: over what a finger is held on,
//! beside selected words, and under a button pressed for one.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

use block2::RcBlock;
use gui::geom::{Point, Rect, Round};
use gui::window::{Edit, Input, MenuItem, MenuOf};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, Message as _, class, define_class, msg_send,
};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_foundation::{NSArray, NSObjectProtocol, NSString};
use objc2_ui_kit::*;

use crate::stack::points;
use crate::view::View;

/// The interactions of one view, and what each was last asked about.
#[derive(Default)]
pub struct Menus {
    /// What the menu that is up, or about to be, was opened on.
    held: Cell<Option<Round>>,
    words: RefCell<Option<Retained<UIEditMenuInteraction>>>,
    over: RefCell<Option<MenuOf>>,
    /// What that was last put up with.
    up: RefCell<Option<Retained<UIEditMenuConfiguration>>>,
    /// The magnifier, while it is up: a `UITextLoupeSession`.
    loupe: RefCell<Option<Retained<AnyObject>>>,
}

impl Menus {
    pub fn begin(&self, view: &View) {
        let mtm = view.mtm();
        let of = ProtocolObject::from_ref(view);
        let held = UIContextMenuInteraction::initWithDelegate(mtm.alloc(), of);
        view.addInteraction(ProtocolObject::from_ref(&*held));
        let of = ProtocolObject::from_ref(view);
        let words = UIEditMenuInteraction::initWithDelegate(mtm.alloc(), Some(of));
        view.addInteraction(ProtocolObject::from_ref(&*words));
        self.words.replace(Some(words));
    }

    /// The menu of what is here.
    pub fn held(&self, view: &View, at: CGPoint) -> Option<Retained<UIContextMenuConfiguration>> {
        let MenuOf { items, of } = view.content().menu(view.pixels(at))?;
        self.held.set(Some(of));
        let (weak, mtm) = (Weak::from_retained(&view.retain()), view.mtm());
        let make = RcBlock::new(move |_: NonNull<NSArray<UIMenuElement>>| {
            Retained::autorelease_ptr(menu(&items, &weak, mtm))
        });
        Some(unsafe {
            UIContextMenuConfiguration::configurationWithIdentifier_previewProvider_actionProvider(
                None,
                std::ptr::null_mut(),
                RcBlock::as_ptr(&make),
                mtm,
            )
        })
    }

    /// What is lifted from the page as its menu opens: a copy, since the system
    /// takes what it lifts off the screen, and that would be all of the page.
    pub fn lifted(&self, view: &View) -> Option<Retained<UITargetedPreview>> {
        let Round { rect, radii } = self.held.get()?;
        let (scale, mtm) = (view.scale(), view.mtm());
        let round = f64::from(radii.into_iter().fold(0.0, f32::max)) / scale;
        let on_page = points(rect, scale);
        let whole = UIEdgeInsets {
            top: 0.0,
            left: 0.0,
            bottom: 0.0,
            right: 0.0,
        };
        let copy = view.resizableSnapshotViewFromRect_afterScreenUpdates_withCapInsets(
            on_page, false, whole,
        )?;
        let shape = UIBezierPath::bezierPathWithRoundedRect_cornerRadius(copy.bounds(), round);
        let how = UIPreviewParameters::new(mtm);
        how.setVisiblePath(Some(&shape));
        how.setBackgroundColor(Some(&UIColor::clearColor()));
        let middle = CGPoint::new(
            on_page.origin.x + on_page.size.width / 2.0,
            on_page.origin.y + on_page.size.height / 2.0,
        );
        let there = UIPreviewTarget::initWithContainer_center(mtm.alloc(), view, middle);
        Some(UITargetedPreview::initWithView_parameters_target(
            mtm.alloc(),
            &copy,
            &how,
            &there,
        ))
    }

    /// Has the system's magnifier over the finger that moves an end of what is
    /// selected, or takes it away.
    pub fn magnifies(&self, view: &View, at: Option<(Point, Rect)>) {
        let Some((at, caret)) = at else {
            if let Some(loupe) = self.loupe.take() {
                let _: () = unsafe { msg_send![&*loupe, invalidate] };
            }
            return;
        };
        let scale = view.scale();
        let at = CGPoint::new(f64::from(at.x) / scale, f64::from(at.y) / scale);
        let mut loupe = self.loupe.borrow_mut();
        let loupe = match &mut *loupe {
            Some(loupe) => loupe,
            none => {
                let from: Option<&UIView> = None;
                // SAFETY: these are its arguments, and it is made on the main thread.
                let made: Option<Retained<AnyObject>> = unsafe {
                    msg_send![
                        class!(UITextLoupeSession),
                        beginLoupeSessionAtPoint: at,
                        fromSelectionWidgetView: from,
                        inView: &**view
                    ]
                };
                let Some(made) = made else {
                    return;
                };
                none.insert(made)
            }
        };
        let caret = points(caret, scale);
        let _: () = unsafe {
            msg_send![&**loupe, moveToPoint: at, withCaretRect: caret, trackingCaret: false]
        };
    }

    /// Has the menu beside selected words be there, elsewhere, or not.
    pub fn over_words(&self, view: &View, over: Option<&MenuOf>) {
        if self.over.borrow().as_ref() == over {
            return;
        }
        self.over.replace(over.cloned());
        let Some(words) = self.words.borrow().clone() else {
            return;
        };
        // What goes from here on goes because the page has it so.
        self.up.take();
        let Some(MenuOf { of, .. }) = over else {
            return words.dismissMenu();
        };
        let rect = points(of.rect, view.scale());
        let at = CGPoint::new(rect.origin.x + rect.size.width / 2.0, rect.origin.y);
        let how = unsafe {
            UIEditMenuConfiguration::configurationWithIdentifier_sourcePoint(None, at, view.mtm())
        };
        self.up.replace(Some(how.clone()));
        words.presentEditMenuWithConfiguration(&how);
    }

    /// Whether the menu put up with this is the one that is to be there.
    pub fn is_up(&self, how: &UIEditMenuConfiguration) -> bool {
        let up = self.up.borrow();
        up.as_deref().is_some_and(|up| std::ptr::eq(up, how))
    }

    pub fn words_menu(&self, view: &View) -> Option<Retained<UIMenu>> {
        let over = self.over.borrow();
        let weak = Weak::from_retained(&view.retain());
        Some(menu(&over.as_ref()?.items, &weak, view.mtm()))
    }

    pub fn words_place(&self, view: &View) -> CGRect {
        let over = self.over.borrow();
        let of = over.as_ref().map(|it| it.of.rect);
        of.map_or(CGRect::ZERO, |rect| points(rect, view.scale()))
    }
}

/// Opens a menu under what was pressed for it.
pub fn open(view: &View, items: &[MenuItem], of: CGRect) {
    let weak = Weak::from_retained(&view.retain());
    let opener = Opener::alloc(view.mtm()).set_ivars(weak.clone());
    let opener: Retained<Opener> = unsafe { msg_send![super(opener), initWithFrame: of] };
    opener.setMenu(Some(&menu(items, &weak, view.mtm())));
    opener.setShowsMenuAsPrimaryAction(true);
    view.addSubview(&opener);
    opener.performPrimaryAction();
}

define_class!(
    /// The system opens a menu at a press on one of its own buttons only, so
    /// one that is not seen stands where the page's is while the menu is up.
    #[unsafe(super(UIButton))]
    #[thread_kind = MainThreadOnly]
    #[name = "AmuxMenuOpener"]
    #[ivars = Weak<View>]
    struct Opener;

    impl Opener {
        #[unsafe(method(contextMenuInteraction:willEndForConfiguration:animator:))]
        fn will_end(
            &self,
            interaction: &UIContextMenuInteraction,
            configuration: &UIContextMenuConfiguration,
            animator: Option<&ProtocolObject<dyn UIContextMenuInteractionAnimating>>,
        ) {
            let _: () = unsafe {
                msg_send![
                    super(self),
                    contextMenuInteraction: interaction,
                    willEndForConfiguration: configuration,
                    animator: animator
                ]
            };
            let this = self.retain();
            let over = move || {
                this.removeFromSuperview();
                if let Some(view) = this.ivars().load() {
                    view.tell(Input::MenuClosed);
                }
            };
            // What was chosen is told first.
            match animator {
                Some(animator) => animator.addCompletion(&RcBlock::new(over)),
                None => over(),
            }
        }
    }

    unsafe impl NSObjectProtocol for Opener {}
);

fn menu(items: &[MenuItem], view: &Weak<View>, mtm: MainThreadMarker) -> Retained<UIMenu> {
    // A line or a title begins a part, which here is a menu within the menu.
    let mut parts = vec![(NSString::new(), Vec::new())];
    for it in items {
        match it {
            MenuItem::Line => parts.push((NSString::new(), Vec::new())),
            MenuItem::Title(said) => parts.push((NSString::from_str(said), Vec::new())),
            _ => {
                let part = parts.last_mut();
                part.into_iter()
                    .for_each(|part| part.1.extend(item(it, view, mtm)));
            }
        }
    }
    parts.retain(|part| !part.1.is_empty());
    if let [(title, all)] = &parts[..] {
        return UIMenu::menuWithTitle_children(title, &NSArray::from_retained_slice(all), mtm);
    }
    let parts = parts.into_iter().map(|(title, all)| {
        let part = UIMenu::menuWithTitle_image_identifier_options_children(
            &title,
            None,
            None,
            UIMenuOptions::DisplayInline,
            &NSArray::from_retained_slice(&all),
            mtm,
        );
        Retained::into_super(part)
    });
    let parts: Vec<_> = parts.collect();
    UIMenu::menuWithTitle_children(&NSString::new(), &NSArray::from_retained_slice(&parts), mtm)
}

fn item(
    item: &MenuItem,
    view: &Weak<View>,
    mtm: MainThreadMarker,
) -> Option<Retained<UIMenuElement>> {
    match item {
        MenuItem::Line | MenuItem::Title(_) => None,
        MenuItem::Under { name, items } => {
            let within = menu(items, view, mtm);
            let name = NSString::from_str(name);
            let within = UIMenu::menuWithTitle_children(&name, &within.children(), mtm);
            Some(Retained::into_super(within))
        }
        MenuItem::Item {
            number,
            name,
            off,
            ticked,
            more,
            warns,
            edit,
            ..
        } => {
            let (view, number) = (view.clone(), *number);
            let does = RcBlock::new(move |_: NonNull<UIAction>| {
                if let Some(view) = view.load() {
                    view.tell(Input::Chosen(number));
                }
            });
            // By this name the system knows that the person asked for what
            // another app copied, and lets it be read without asking them.
            let pastes = *edit == Some(Edit::Paste);
            let made = unsafe {
                UIAction::actionWithTitle_image_identifier_handler(
                    &NSString::from_str(name),
                    None,
                    pastes.then_some(UIActionPaste),
                    RcBlock::as_ptr(&does),
                    mtm,
                )
            };
            let mut how = UIMenuElementAttributes::empty();
            how.set(UIMenuElementAttributes::Disabled, off.is_some());
            how.set(UIMenuElementAttributes::Destructive, *warns);
            made.setAttributes(how);
            let under = off.as_ref().filter(|why| !why.is_empty()).or(more.as_ref());
            made.setSubtitle(under.map(|it| NSString::from_str(it)).as_deref());
            if *ticked {
                made.setState(UIMenuElementState::On);
            }
            Some(Retained::into_super(made))
        }
    }
}

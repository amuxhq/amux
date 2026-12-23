//! Fingers on a precision touchpad, through Direct Manipulation.
//!
//! Without this a pad sends wheel messages, which do not say when fingers
//! rest, lift or come back. Direct Manipulation says so, and works out how a
//! scroll coasts, as the person's other apps do it. It is given a sheet
//! without end to move about, and only how far it moved is used.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use gui::geom::{Point, point};
use gui::window::Scrolling;
use windows::Win32::Foundation::{HWND, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::DirectManipulation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Input::Pointer::GetPointerType;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Ref, Result, implement};

use crate::window::Inner;

/// The sheet's side. Its middle is where it is brought back to.
const SIDE: i32 = 1000;

pub struct Pad {
    window: HWND,
    manager: IDirectManipulationManager,
    updates: IDirectManipulationUpdateManager,
    viewport: IDirectManipulationViewport,
    stand: Rc<Stand>,
}

#[derive(Default)]
struct Stand {
    /// Something moves, so it wants to be asked at each refresh.
    moving: Cell<bool>,
    /// The fingers are off, and it coasts.
    coasting: Cell<bool>,
    /// Where the sheet was when last asked.
    last: Cell<Point>,
}

#[implement(IDirectManipulationViewportEventHandler)]
struct Hears {
    window: Weak<Inner>,
    stand: Rc<Stand>,
}

impl Pad {
    /// None where the system has none of this; a pad's wheel messages then
    /// scroll as a wheel does.
    pub fn new(window: &Rc<Inner>) -> Option<Self> {
        let stand = Rc::new(Stand::default());
        let hears: IDirectManipulationViewportEventHandler = Hears {
            window: Rc::downgrade(window),
            stand: stand.clone(),
        }
        .into();
        let hwnd = window.hwnd;
        // SAFETY: calls on a manager of our own, for our own window.
        let made: Result<Self> = unsafe {
            (|| {
                let manager: IDirectManipulationManager =
                    CoCreateInstance(&DirectManipulationManager, None, CLSCTX_INPROC_SERVER)?;
                let updates: IDirectManipulationUpdateManager = manager.GetUpdateManager()?;
                let viewport: IDirectManipulationViewport = manager.CreateViewport(None, hwnd)?;
                viewport.ActivateConfiguration(
                    DIRECTMANIPULATION_CONFIGURATION_INTERACTION
                        | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_X
                        | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_Y
                        | DIRECTMANIPULATION_CONFIGURATION_TRANSLATION_INERTIA
                        | DIRECTMANIPULATION_CONFIGURATION_RAILS_X
                        | DIRECTMANIPULATION_CONFIGURATION_RAILS_Y,
                )?;
                // We ask when we draw, rather than it telling when it likes.
                viewport.SetViewportOptions(DIRECTMANIPULATION_VIEWPORT_OPTIONS_MANUALUPDATE)?;
                viewport.AddEventHandler(Some(hwnd), &hears)?;
                viewport.SetViewportRect(&RECT {
                    left: 0,
                    top: 0,
                    right: SIDE,
                    bottom: SIDE,
                })?;
                manager.Activate(hwnd)?;
                viewport.Enable()?;
                updates.Update(None)?;
                Ok(Self {
                    window: hwnd,
                    manager,
                    updates,
                    viewport,
                    stand,
                })
            })()
        };
        made.ok()
    }

    pub fn message(&self, _: &Inner, message: u32, w: WPARAM) -> Option<LRESULT> {
        if message != DM_POINTERHITTEST {
            return None;
        }
        let pointer = u32::from(w.0 as u16);
        let mut kind = POINTER_INPUT_TYPE::default();
        // SAFETY: the pointer the message is about.
        unsafe {
            GetPointerType(pointer, &mut kind).ok()?;
            if kind == PT_TOUCHPAD && self.viewport.SetContact(pointer).is_ok() {
                self.stand.moving.set(true);
            }
        }
        Some(LRESULT(0))
    }

    pub fn moving(&self) -> bool {
        self.stand.moving.get()
    }

    /// Finds out how far things have moved by now, which is told from
    /// within.
    pub fn step(&self) {
        if self.moving() {
            // SAFETY: a call on our own manager.
            let _ = unsafe { self.updates.Update(None) };
        }
    }
}

impl Drop for Pad {
    fn drop(&mut self) {
        // SAFETY: calls on our own manager and viewport.
        unsafe {
            let _ = self.viewport.Abandon();
            let _ = self.manager.Deactivate(self.window);
        }
    }
}

impl Hears {
    fn tell(&self, by: Point, how: Scrolling) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let mut at = POINT::default();
        // SAFETY: asks where the pointer is.
        let _ = unsafe { GetCursorPos(&mut at) };
        window.scrolled(window.client(at), by, how);
    }
}

#[allow(non_snake_case)]
impl IDirectManipulationViewportEventHandler_Impl for Hears_Impl {
    fn OnViewportStatusChanged(
        &self,
        viewport: Ref<IDirectManipulationViewport>,
        now: DIRECTMANIPULATION_STATUS,
        was: DIRECTMANIPULATION_STATUS,
    ) -> Result<()> {
        if now == was {
            return Ok(());
        }
        let stand = &self.stand;
        match now {
            DIRECTMANIPULATION_RUNNING => {
                stand.moving.set(true);
                stand.coasting.set(false);
                // Fingers down again stop a coast, before they move.
                self.tell(Point::default(), Scrolling::Fingers);
            }
            DIRECTMANIPULATION_INERTIA => {
                stand.coasting.set(true);
                self.tell(Point::default(), Scrolling::Lifted);
            }
            DIRECTMANIPULATION_READY => {
                if was == DIRECTMANIPULATION_RUNNING {
                    self.tell(Point::default(), Scrolling::Lifted);
                }
                stand.moving.set(false);
                stand.coasting.set(false);
                if stand.last.take() != Point::default() {
                    // Back to the middle of the sheet for the next time.
                    let side = SIDE as f32;
                    // SAFETY: the viewport this is told about.
                    unsafe { viewport.ok()?.ZoomToRect(0.0, 0.0, side, side, false)? };
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn OnViewportUpdated(&self, _: Ref<IDirectManipulationViewport>) -> Result<()> {
        Ok(())
    }

    fn OnContentUpdated(
        &self,
        _: Ref<IDirectManipulationViewport>,
        content: Ref<IDirectManipulationContent>,
    ) -> Result<()> {
        // Two numbers for how it is scaled, two for how it is turned, and two
        // for where it is.
        let mut now = [0.0; 6];
        // SAFETY: room for the six numbers.
        unsafe { content.ok()?.GetContentTransform(&mut now)? };
        let now = point(now[4], now[5]);
        let stand = &self.stand;
        if !stand.moving.get() {
            // Being brought back is no scroll.
            return Ok(());
        }
        let by = now - stand.last.replace(now);
        if by != Point::default() {
            self.tell(
                by,
                match stand.coasting.get() {
                    true => Scrolling::Momentum,
                    false => Scrolling::Fingers,
                },
            );
        }
        Ok(())
    }
}

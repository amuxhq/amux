//! Files dragged over a window from another program.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gui::geom::Point;
use gui::window::{FilesDrag, Input, Under};
use windows::Win32::Foundation::{POINT, POINTL};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::HDROP;
use windows::core::{Ref, Result, implement};

use crate::window::Inner;
use crate::{app, clip, page};

#[implement(IDropTarget)]
pub struct Drops {
    window: Weak<Inner>,
    /// What is being dragged, for a page it comes to only later.
    data: RefCell<Option<IDataObject>>,
    /// It has files.
    files: Cell<bool>,
    /// The page it is over.
    page: Cell<Option<u64>>,
}

fn format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

impl Drops {
    pub fn register(window: &Rc<Inner>) {
        let target: IDropTarget = Self {
            window: Rc::downgrade(window),
            data: RefCell::default(),
            files: Cell::default(),
            page: Cell::default(),
        }
        .into();
        // SAFETY: our own window, which keeps the target.
        let _ = unsafe { RegisterDragDrop(window.hwnd, &target) };
    }

    /// The drag is here. Over a page it is the page's, elsewhere files are
    /// the content's and nothing else is anybody's.
    fn over(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, effect: *mut DROPEFFECT) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let here = window.client(POINT { x: at.x, y: at.y });
        let page = match window.content.under(here) {
            Under::Page(page) => Some(page),
            _ => None,
        };
        let was = self.page.replace(page);
        if was != page {
            if let Some(was) = was {
                page::drag_left(was);
            }
            if let Some(page) = page {
                self.tell(&window, FilesDrag::Left);
                if let Some(data) = &*self.data.borrow() {
                    page::drag_came(page, data, keys, here, effect);
                }
                return;
            }
        }
        if let Some(page) = page {
            return page::drag_over(page, keys, here, effect);
        }
        self.tell(&window, FilesDrag::Over(here));
        // SAFETY: the caller's room for the answer.
        unsafe {
            *effect = match self.files.get() {
                true => *effect & DROPEFFECT_COPY,
                false => DROPEFFECT_NONE,
            }
        };
    }

    fn tell(&self, window: &Inner, files: FilesDrag) {
        if self.files.get() {
            window.content.input(Input::Files(files), app::now());
            app::settle();
        }
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for Drops_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let data = data.cloned();
        // SAFETY: asks what is dragged whether it has files.
        let files = |data: &IDataObject| unsafe { data.QueryGetData(&format()) }.is_ok();
        self.files.set(data.as_ref().is_some_and(files));
        *self.data.borrow_mut() = data;
        self.over(keys, at, effect);
        Ok(())
    }

    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.over(keys, at, effect);
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        match (self.page.take(), self.window.upgrade()) {
            (Some(page), _) => page::drag_left(page),
            (None, Some(window)) => self.tell(&window, FilesDrag::Left),
            _ => {}
        }
        *self.data.borrow_mut() = None;
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        *self.data.borrow_mut() = None;
        let (data, Some(window)) = (data.ok()?, self.window.upgrade()) else {
            return Ok(());
        };
        let here: Point = window.client(POINT { x: at.x, y: at.y });
        if let Some(page) = self.page.take() {
            page::dropped(page, data, keys, here, effect);
            return Ok(());
        }
        if self.files.get() {
            // SAFETY: the data is let go of once its names are read.
            let files = unsafe {
                let mut medium = data.GetData(&format())?;
                let files = clip::files(HDROP(medium.u.hGlobal.0));
                ReleaseStgMedium(&mut medium);
                files
            };
            self.tell(&window, FilesDrag::Dropped { at: here, files });
        }
        // SAFETY: the caller's room for the answer.
        unsafe { *effect &= DROPEFFECT_COPY };
        Ok(())
    }
}

//! Files dragged over a window from another program.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use gui::geom::Point;
use gui::window::{Clip, Drag, Input, Under};
use windows::Win32::Foundation::{POINT, POINTL};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL,
};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{CLSID_DragDropHelper, HDROP, IDropTargetHelper};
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
    /// There is a folder among them.
    folders: Cell<bool>,
    /// The page it is over.
    page: Cell<Option<u64>>,
    /// Draws the picture of what is dragged, which else is gone while it is
    /// over the window.
    picture: Option<IDropTargetHelper>,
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

fn files(data: &IDataObject) -> Result<Vec<PathBuf>> {
    // SAFETY: the data is let go of once its names are read.
    unsafe {
        let mut medium = data.GetData(&format())?;
        let files = clip::files(HDROP(medium.u.hGlobal.0));
        ReleaseStgMedium(&mut medium);
        Ok(files)
    }
}

impl Drops {
    pub fn register(window: &Rc<Inner>) {
        let target: IDropTarget = Self {
            window: Rc::downgrade(window),
            data: RefCell::default(),
            files: Cell::default(),
            folders: Cell::default(),
            page: Cell::default(),
            // SAFETY: makes one of the shell's objects.
            picture: unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER) }
                .ok(),
        }
        .into();
        // SAFETY: our own window, which keeps the target.
        let _ = unsafe { RegisterDragDrop(window.hwnd, &target) };
    }

    /// The drag is here. Over a page it is the page's, elsewhere files are
    /// the content's and nothing else is anybody's.
    fn over(&self, keys: MODIFIERKEYS_FLAGS, at: &POINTL, offered: DROPEFFECT) -> DROPEFFECT {
        let Some(window) = self.window.upgrade() else {
            return DROPEFFECT_NONE;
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
                self.tell(&window, Drag::Left);
                return match &*self.data.borrow() {
                    Some(data) => page::drag_came(page, data, keys, here, offered),
                    None => DROPEFFECT_NONE,
                };
            }
        }
        if let Some(page) = page {
            return page::drag_over(page, keys, here, offered);
        }
        self.tell(
            &window,
            Drag::Over {
                at: here,
                folders: self.folders.get(),
                words: false,
            },
        );
        self.copies(offered)
    }

    /// What becomes of what is dropped where no page is.
    fn copies(&self, offered: DROPEFFECT) -> DROPEFFECT {
        match self.files.get() {
            true => offered & DROPEFFECT_COPY,
            false => DROPEFFECT_NONE,
        }
    }

    fn tell(&self, window: &Inner, files: Drag) {
        if self.files.get() {
            window.content.input(Input::Drag(files), app::now());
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
        let has_files = |data: &&IDataObject| unsafe { data.QueryGetData(&format()) }.is_ok();
        let dragged = data.as_ref().filter(has_files);
        self.files.set(dragged.is_some());
        let dragged = dragged
            .and_then(|data| files(data).ok())
            .unwrap_or_default();
        self.folders.set(dragged.iter().any(|it| it.is_dir()));
        *self.data.borrow_mut() = data.clone();
        // SAFETY: the caller's room for the answer.
        unsafe { *effect = self.over(keys, at, *effect) };
        if let (Some(picture), Some(data), Some(window)) =
            (&self.picture, &data, self.window.upgrade())
        {
            let at = POINT { x: at.x, y: at.y };
            // SAFETY: what the drag came with; the effect was just set.
            let _ = unsafe { picture.DragEnter(window.hwnd, data, &at, *effect) };
        }
        Ok(())
    }

    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        at: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        // SAFETY: the caller's room for the answer.
        unsafe { *effect = self.over(keys, at, *effect) };
        if let Some(picture) = &self.picture {
            // SAFETY: the effect was just set.
            let _ = unsafe { picture.DragOver(&POINT { x: at.x, y: at.y }, *effect) };
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if let Some(picture) = &self.picture {
            // SAFETY: a call on our own object.
            let _ = unsafe { picture.DragLeave() };
        }
        match (self.page.take(), self.window.upgrade()) {
            (Some(page), _) => page::drag_left(page),
            (None, Some(window)) => self.tell(&window, Drag::Left),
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
        // Whoever dragged it may remove what it says was moved, so until it
        // was taken nothing was.
        // SAFETY: the caller's room for the answer.
        let offered = unsafe { effect.replace(DROPEFFECT_NONE) };
        let (data, Some(window)) = (data.ok()?, self.window.upgrade()) else {
            return Ok(());
        };
        let on_screen = POINT { x: at.x, y: at.y };
        if let Some(picture) = &self.picture {
            // SAFETY: what the drag came with.
            let _ = unsafe { picture.Drop(data, &on_screen, offered) };
        }
        let here: Point = window.client(on_screen);
        if let Some(page) = self.page.take() {
            // SAFETY: as above.
            unsafe { *effect = page::dropped(page, data, keys, here, offered) };
            return Ok(());
        }
        if self.files.get() {
            let clip = Clip {
                files: files(data)?,
                ..Clip::default()
            };
            self.tell(&window, Drag::Dropped { at: here, clip });
        }
        // SAFETY: as above.
        unsafe { *effect = self.copies(offered) };
        Ok(())
    }
}

//! Input methods, the emoji panel and voice typing, through the Text
//! Services Framework.
//!
//! A text service sees a field as a store of UTF-16 text it takes a lock on,
//! edits piece by piece, and lets go. The edits are made on a copy, and when
//! the lock ends the field is told what they came to, in one or two steps. So
//! a field never sees a half-made edit, and a service that reads back what it
//! just wrote gets it whatever the field makes of it.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gui::geom::point;
use gui::window::{Content, FieldNow, Keyboard, Selection, Typing};
use windows::Win32::Foundation::{
    E_FAIL, E_INVALIDARG, E_NOTIMPL, HWND, LPARAM, POINT, RECT, S_OK, WPARAM,
};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, FORMATETC, IDataObject};
use windows::Win32::System::Ole::CONNECT_E_ADVISELIMIT;
use windows::Win32::UI::TextServices::*;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::{
    BOOL, GUID, HRESULT, IUnknown, Interface, PCWSTR, PWSTR, Ref, Result, implement,
};

/// The app thread's part in the framework.
pub struct TextServices {
    /// None where the framework cannot be had; keys then type by themselves.
    manager: Option<Manager>,
}

#[derive(Clone)]
struct Manager {
    threads: ITfThreadMgr,
    keys: ITfKeystrokeMgr,
    client: u32,
    /// Has no text, so no input method works on it.
    nothing: ITfDocumentMgr,
}

impl TextServices {
    pub fn new() -> Self {
        // SAFETY: plain calls on the thread whose text this is.
        let manager = unsafe {
            CoCreateInstance::<_, ITfThreadMgr>(&CLSID_TF_ThreadMgr, None, CLSCTX_INPROC_SERVER)
                .and_then(|threads| {
                    Ok(Manager {
                        client: threads.Activate()?,
                        keys: threads.cast()?,
                        nothing: threads.CreateDocumentMgr()?,
                        threads,
                    })
                })
        };
        Self {
            manager: manager.ok(),
        }
    }
}

/// A window's fields, as text services see them.
pub struct Texts {
    window: HWND,
    content: Rc<dyn Content>,
    open: RefCell<Option<Open>>,
    /// Which document was last given the window.
    given: Cell<bool>,
}

/// The field that has the keyboard.
struct Open {
    document: ITfDocumentMgr,
    context: ITfContext,
    store: Rc<Shared>,
    now: FieldNow,
}

fn manager() -> Option<Manager> {
    crate::app::here_do(|here| here.text.manager.clone())
}

impl Texts {
    pub fn new(window: HWND, content: Rc<dyn Content>) -> Self {
        Self {
            window,
            content,
            open: RefCell::new(None),
            given: Cell::new(false),
        }
    }

    /// Which field has the keyboard, and how it stands, whenever that
    /// changes.
    pub fn stands(&self, now: Option<FieldNow>) {
        let Some(manager) = manager() else {
            return;
        };
        let same = {
            let mut open = self.open.borrow_mut();
            match (&mut *open, now) {
                (Some(open), Some(now)) if open.now.field == now.field => {
                    open.now = now;
                    Some(open.store.clone())
                }
                (None, None) if self.given.get() => return,
                _ => None,
            }
        };
        if let Some(store) = same {
            return store.changed();
        }
        // Each field is a document of its own, so what a service remembers of
        // one is never taken for another's.
        let new = now.and_then(|now| self.opened(&manager, now).ok());
        let document = new.as_ref().map(|open| open.document.clone());
        let old = self.open.replace(new);
        let document = document.unwrap_or(manager.nothing);
        self.given.set(true);
        // SAFETY: documents of our own; the focus follows the window's.
        unsafe {
            let before = manager.threads.AssociateFocus(self.window, &document);
            drop(before);
            if let Some(old) = old {
                old.store.gone.set(true);
                let _ = old.document.Pop(TF_POPF_ALL);
            }
        }
    }

    fn opened(&self, manager: &Manager, now: FieldNow) -> Result<Open> {
        let store = Rc::new(Shared::new(self.window, self.content.clone(), now.field));
        let text = store.typing().map(|field| Copy::of(&*field));
        store.copy.replace(text.unwrap_or_default());
        let seen: ITextStoreACP = Store(store.clone()).into();
        // SAFETY: a document of our own with one context over our store.
        unsafe {
            let document = manager.threads.CreateDocumentMgr()?;
            let (mut context, mut cookie) = (None, 0);
            document.CreateContext(manager.client, 0, &seen, &mut context, &mut cookie)?;
            let context: ITfContext = context.ok_or(E_FAIL)?;
            document.Push(&context)?;
            Ok(Open {
                document,
                context,
                store,
                now,
            })
        }
    }

    /// The window has the system's keyboard focus again.
    pub fn focused(&self) {
        let Some(manager) = manager() else {
            return;
        };
        let open = self.open.borrow();
        let document = open.as_ref().map(|open| open.document.clone());
        drop(open);
        // SAFETY: a document of our own.
        let _ = unsafe {
            manager
                .threads
                .SetFocus(&document.unwrap_or(manager.nothing))
        };
    }

    /// The field may be somewhere else on screen.
    pub fn moved(&self) {
        let store = self.open.borrow().as_ref().map(|open| open.store.clone());
        if let Some(store) = store {
            store.laid_out();
        }
    }

    /// Whether a text service wants this key; if so it has it.
    pub fn takes(&self, w: WPARAM, l: LPARAM) -> bool {
        self.open.borrow().is_some()
            && manager().is_some_and(|manager| {
                // SAFETY: the key as it came.
                unsafe {
                    let yes = |answer: Result<BOOL>| answer.is_ok_and(BOOL::as_bool);
                    yes(manager.keys.TestKeyDown(w, l)) && yes(manager.keys.KeyDown(w, l))
                }
            })
    }

    pub fn takes_up(&self, w: WPARAM, l: LPARAM) {
        if self.open.borrow().is_none() {
            return;
        }
        if let Some(manager) = manager() {
            // SAFETY: the key as it came.
            unsafe {
                if manager.keys.TestKeyUp(w, l).is_ok_and(BOOL::as_bool) {
                    let _ = manager.keys.KeyUp(w, l);
                }
            }
        }
    }
}

impl Drop for Texts {
    fn drop(&mut self) {
        self.stands(None);
    }
}

/// A field's text, what is selected and what is being composed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Copy {
    pub text: Vec<u16>,
    pub selection: Selection,
    pub composing: Option<Range<usize>>,
}

/// The part in which two texts differ: where it starts, and where it ends in
/// each. A letter of two units is in it whole, or half of it would be put in
/// the field's words.
fn differs(one: &[u16], other: &[u16]) -> Option<(usize, usize, usize)> {
    if one == other {
        return None;
    }
    let same = |a: &mut dyn Iterator<Item = &u16>, b: &mut dyn Iterator<Item = &u16>| {
        a.zip(b).take_while(|(a, b)| a == b).count()
    };
    let mut start = same(&mut one.iter(), &mut other.iter());
    if start > 0 && (0xD800..0xDC00).contains(&one[start - 1]) {
        start -= 1;
    }
    let (rest, other_rest) = (&one[start..], &other[start..]);
    let mut end = same(&mut rest.iter().rev(), &mut other_rest.iter().rev());
    if end > 0 && (0xDC00..0xE000).contains(&one[one.len() - end]) {
        end -= 1;
    }
    Some((start, one.len() - end, other.len() - end))
}

impl Copy {
    pub fn of(field: &dyn Typing) -> Self {
        Self {
            text: field.words(0..field.len()).encode_utf16().collect(),
            selection: field.selection(),
            composing: field.composing(),
        }
    }

    fn words(&self, range: Range<usize>) -> String {
        String::from_utf16_lossy(&self.text[range])
    }

    /// Has the field go from how it was to how this is.
    pub fn give(&self, was: &Self, field: &dyn Typing) {
        let changed = differs(&was.text, &self.text);
        match (&self.composing, changed) {
            (None, None) if was.composing.is_some() => field.finish(),
            (None, None) => {}
            (None, Some((start, old, new))) => {
                field.replace(Some(start..old), &self.words(start..new));
            }
            (Some(now), None) => {
                if was.composing.as_ref() != Some(now) {
                    field.recompose(now.clone());
                }
            }
            (Some(now), Some((start, old, new))) => {
                // What was typed over the composing part, or beside it: a
                // service keeps a clause and goes on with the next.
                let beside = start < now.start || new > now.end;
                let mut from =
                    now.start..(now.end + was.text.len()).saturating_sub(self.text.len());
                if beside {
                    field.replace(Some(start..old), &self.words(start..new));
                    from = now.clone();
                }
                let within = |at: usize| at.clamp(now.start, now.end) - now.start;
                let Selection { from: a, to: b } = self.selection;
                field.compose(Some(from), &self.words(now.clone()), within(a)..within(b));
            }
        }
        if field.selection() != self.selection {
            field.select(self.selection);
        }
    }
}

/// What a store and its window both hold.
struct Shared {
    window: HWND,
    content: Rc<dyn Content>,
    field: u64,
    /// The field is no longer the one with the keyboard.
    gone: Cell<bool>,
    copy: RefCell<Copy>,
    /// How the field was when the lock was taken.
    before: RefCell<Copy>,
    lock: Cell<u32>,
    /// A lock asked for while there was one.
    waiting: Cell<Option<u32>>,
    composition: RefCell<Option<ITfCompositionView>>,
    sink: RefCell<Option<ITextStoreACPSink>>,
    /// The field is being told; what it says of itself meanwhile is no news.
    telling: Cell<bool>,
}

impl Shared {
    fn new(window: HWND, content: Rc<dyn Content>, field: u64) -> Self {
        Self {
            window,
            content,
            field,
            gone: Cell::default(),
            copy: RefCell::default(),
            before: RefCell::default(),
            lock: Cell::default(),
            waiting: Cell::default(),
            composition: RefCell::default(),
            sink: RefCell::default(),
            telling: Cell::default(),
        }
    }

    /// The field, while it is still the one with the keyboard.
    fn typing(&self) -> Option<Rc<dyn Typing>> {
        match self.content.wants().keyboard {
            Keyboard::Field(now) if now.field == self.field && !self.gone.get() => {
                self.content.typing()
            }
            _ => None,
        }
    }

    fn sink(&self) -> Option<ITextStoreACPSink> {
        self.sink.borrow().clone()
    }

    /// The field changed, by itself or as it was told.
    fn changed(&self) {
        if self.telling.get() || self.lock.get() != 0 {
            return;
        }
        let Some(field) = self.typing() else {
            return;
        };
        let now = Copy::of(&*field);
        let was = self.copy.replace(now.clone());
        let Some(sink) = self.sink() else {
            return;
        };
        // SAFETY: tells the framework; it may ask for a lock from within.
        unsafe {
            if was.composing.is_some() && now.composing.is_none() {
                self.stop_composing();
            }
            if let Some((start, old, new)) = differs(&was.text, &now.text) {
                let change = TS_TEXTCHANGE {
                    acpStart: start as i32,
                    acpOldEnd: old as i32,
                    acpNewEnd: new as i32,
                };
                let _ = sink.OnTextChange(TS_ST_NONE, &change);
            }
            if was.selection != now.selection {
                let _ = sink.OnSelectionChange();
            }
        }
        self.laid_out();
    }

    fn laid_out(&self) {
        if self.lock.get() == 0
            && let Some(sink) = self.sink()
        {
            // SAFETY: tells the framework.
            let _ = unsafe { sink.OnLayoutChange(TS_LC_CHANGE, VIEW) };
        }
    }

    /// The composition is over as far as the field goes; the service is told.
    fn stop_composing(&self) {
        let Some(view) = self.composition.borrow().clone() else {
            return;
        };
        let window = crate::app::all_windows()
            .into_iter()
            .find(|window| window.hwnd == self.window);
        if let Some(window) = window {
            window.texts.stop(&view);
        }
    }

    fn grant(&self, flags: u32) -> HRESULT {
        let Some(sink) = self.sink() else {
            return E_FAIL;
        };
        if let Some(field) = self.typing() {
            *self.copy.borrow_mut() = Copy::of(&*field);
        }
        *self.before.borrow_mut() = self.copy.borrow().clone();
        self.lock.set(flags);
        let flags = TEXT_STORE_LOCK_FLAGS(flags & TS_LF_READWRITE.0);
        // SAFETY: the edits happen in this call.
        let done = unsafe { sink.OnLockGranted(flags) };
        self.lock.set(0);
        self.tell();
        done.map_or_else(|error| error.code(), |()| S_OK)
    }

    /// Tells the field what an edit came to.
    fn tell(&self) {
        let composing = self.composition.borrow().as_ref().and_then(extent);
        let now = {
            let mut copy = self.copy.borrow_mut();
            let end = copy.text.len();
            copy.composing = composing.map(|at| at.start.min(end)..at.end.min(end));
            copy.clone()
        };
        let before = self.before.borrow().clone();
        if now == before {
            return;
        }
        if let Some(field) = self.typing() {
            self.telling.set(true);
            now.give(&before, &*field);
            self.telling.set(false);
            // It may have made something else of it.
            self.changed();
            // A panel of the system's types when no message is under way.
            crate::app::settle_soon();
        }
    }
}

/// Where a composition is in the text.
fn extent(view: &ITfCompositionView) -> Option<Range<usize>> {
    let (mut start, mut long) = (0, 0);
    // SAFETY: asks a live composition for its range.
    unsafe {
        let range: ITfRangeACP = view.GetRange().ok()?.cast().ok()?;
        range.GetExtent(&mut start, &mut long).ok()?;
    }
    Some(start as usize..(start + long) as usize)
}

impl Texts {
    fn stop(&self, view: &ITfCompositionView) {
        let context = self.open.borrow().as_ref().map(|open| open.context.clone());
        if let Some(context) = context
            && let Ok(owner) = context.cast::<ITfContextOwnerCompositionServices>()
        {
            // SAFETY: a composition of this very context.
            let _ = unsafe { owner.TerminateComposition(view) };
        }
    }
}

/// A field has one view.
const VIEW: u32 = 1;

#[implement(ITextStoreACP, ITfContextOwnerCompositionSink)]
struct Store(Rc<Shared>);

impl Store {
    fn locked(&self, how: TEXT_STORE_LOCK_FLAGS) -> Result<()> {
        match self.0.lock.get() & how.0 == how.0 {
            true => Ok(()),
            false => Err(TS_E_NOLOCK.into()),
        }
    }

    /// A range of the text, -1 for its end being all the rest.
    fn range(&self, start: i32, end: i32) -> Result<Range<usize>> {
        let long = self.0.copy.borrow().text.len();
        let end = if end < 0 { long } else { end as usize };
        match usize::try_from(start) {
            Ok(start) if start <= end && end <= long => Ok(start..end),
            _ => Err(TS_E_INVALIDPOS.into()),
        }
    }

    fn put(&self, range: Range<usize>, text: &[u16]) -> TS_TEXTCHANGE {
        let mut copy = self.0.copy.borrow_mut();
        let change = TS_TEXTCHANGE {
            acpStart: range.start as i32,
            acpOldEnd: range.end as i32,
            acpNewEnd: (range.start + text.len()) as i32,
        };
        // The caret goes along with the words around it.
        let end = range.start + text.len();
        let along = |at: usize| match at {
            at if at <= range.start => at,
            at if at >= range.end => at - range.len() + text.len(),
            _ => end,
        };
        let Selection { from, to } = copy.selection;
        copy.selection = Selection {
            from: along(from),
            to: along(to),
        };
        copy.text.splice(range, text.iter().copied());
        change
    }
}

/// # Safety
/// `text` holds `long` units, or none when that is 0.
unsafe fn units<'a>(text: &PCWSTR, long: u32) -> &'a [u16] {
    match long {
        0 => &[],
        // SAFETY: as promised.
        long => unsafe { std::slice::from_raw_parts(text.0, long as usize) },
    }
}

#[allow(non_snake_case)]
impl ITextStoreACP_Impl for Store_Impl {
    fn AdviseSink(&self, _: *const GUID, sink: Ref<IUnknown>, _: u32) -> Result<()> {
        let sink: ITextStoreACPSink = sink.ok()?.cast()?;
        let mut held = self.0.sink.borrow_mut();
        match &*held {
            Some(held) if *held != sink => Err(CONNECT_E_ADVISELIMIT.into()),
            _ => {
                *held = Some(sink);
                Ok(())
            }
        }
    }

    fn UnadviseSink(&self, _: Ref<IUnknown>) -> Result<()> {
        *self.0.sink.borrow_mut() = None;
        Ok(())
    }

    fn RequestLock(&self, flags: u32) -> Result<HRESULT> {
        let shared = self.0.clone();
        if shared.lock.get() != 0 {
            let now = flags & TS_LF_SYNC != 0;
            if !now {
                shared.waiting.set(Some(flags));
            }
            return Ok(if now { TS_E_SYNCHRONOUS } else { TS_S_ASYNC });
        }
        let done = shared.grant(flags);
        while let Some(flags) = shared.waiting.take() {
            // Nobody waits to hear how these went.
            let _ = shared.grant(flags);
        }
        Ok(done)
    }

    fn GetStatus(&self) -> Result<TS_STATUS> {
        Ok(TS_STATUS {
            dwDynamicFlags: 0,
            dwStaticFlags: TS_SS_NOHIDDENTEXT,
        })
    }

    fn QueryInsert(
        &self,
        start: i32,
        end: i32,
        _: u32,
        result_start: *mut i32,
        result_end: *mut i32,
    ) -> Result<()> {
        self.range(start, end)?;
        // SAFETY: the caller's room for the two answers.
        unsafe {
            *result_start = start;
            *result_end = end;
        }
        Ok(())
    }

    fn GetSelection(
        &self,
        index: u32,
        count: u32,
        to: *mut TS_SELECTION_ACP,
        fetched: *mut u32,
    ) -> Result<()> {
        self.locked(TS_LF_READ)?;
        // SAFETY: the caller's room for the answers.
        unsafe {
            *fetched = 0;
            if index != 0 && index != TS_DEFAULT_SELECTION {
                return Err(TS_E_NOSELECTION.into());
            }
            if count == 0 {
                return Ok(());
            }
            let Selection { from, to: caret } = self.0.copy.borrow().selection;
            *to = TS_SELECTION_ACP {
                acpStart: from.min(caret) as i32,
                acpEnd: from.max(caret) as i32,
                style: TS_SELECTIONSTYLE {
                    ase: if caret < from { TS_AE_START } else { TS_AE_END },
                    fInterimChar: false.into(),
                },
            };
            *fetched = 1;
        }
        Ok(())
    }

    fn SetSelection(&self, count: u32, to: *const TS_SELECTION_ACP) -> Result<()> {
        self.locked(TS_LF_READWRITE)?;
        if count != 1 || to.is_null() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: the caller's one selection.
        let to = unsafe { *to };
        let Range { start, end } = self.range(to.acpStart, to.acpEnd)?;
        let (from, to) = match to.style.ase == TS_AE_START {
            true => (end, start),
            false => (start, end),
        };
        self.0.copy.borrow_mut().selection = Selection { from, to };
        Ok(())
    }

    fn GetText(
        &self,
        start: i32,
        end: i32,
        to: PWSTR,
        room: u32,
        given: *mut u32,
        runs: *mut TS_RUNINFO,
        runs_room: u32,
        runs_given: *mut u32,
        next: *mut i32,
    ) -> Result<()> {
        self.locked(TS_LF_READ)?;
        let mut range = self.range(start, end)?;
        let copy = self.0.copy.borrow();
        // SAFETY: the caller's room, as large as they say.
        unsafe {
            if room > 0 && !to.is_null() {
                range.end = range.end.min(range.start + room as usize);
                let text = &copy.text[range.clone()];
                std::ptr::copy_nonoverlapping(text.as_ptr(), to.0, text.len());
                *given = text.len() as u32;
            } else {
                *given = 0;
            }
            if !runs_given.is_null() {
                *runs_given = 0;
                if runs_room > 0 && !runs.is_null() && !range.is_empty() {
                    *runs = TS_RUNINFO {
                        uCount: range.len() as u32,
                        r#type: TS_RT_PLAIN,
                    };
                    *runs_given = 1;
                }
            }
            if !next.is_null() {
                *next = range.end as i32;
            }
        }
        Ok(())
    }

    fn SetText(
        &self,
        _: u32,
        start: i32,
        end: i32,
        text: &PCWSTR,
        long: u32,
    ) -> Result<TS_TEXTCHANGE> {
        self.locked(TS_LF_READWRITE)?;
        let range = self.range(start, end)?;
        // SAFETY: the caller's text, as long as they say.
        let text = unsafe { units(text, long) };
        Ok(self.put(range, text))
    }

    fn InsertTextAtSelection(
        &self,
        flags: u32,
        text: &PCWSTR,
        long: u32,
        start: *mut i32,
        end: *mut i32,
        change: *mut TS_TEXTCHANGE,
    ) -> Result<()> {
        let query = flags & TS_IAS_QUERYONLY != 0;
        self.locked(if query { TS_LF_READ } else { TS_LF_READWRITE })?;
        let Selection { from, to } = self.0.copy.borrow().selection;
        let at = from.min(to)..from.max(to);
        let mut now = at.clone();
        if !query {
            // SAFETY: the caller's text, as long as they say.
            let text = unsafe { units(text, long) };
            let made = self.put(at.clone(), text);
            now.end = made.acpNewEnd as usize;
            let caret = now.end;
            self.0.copy.borrow_mut().selection = Selection {
                from: caret,
                to: caret,
            };
            if !change.is_null() {
                // SAFETY: the caller's room for the answer.
                unsafe { *change = made };
            }
        }
        // SAFETY: the caller's room for the answers, where there is any.
        unsafe {
            if !start.is_null() && !end.is_null() {
                *start = now.start as i32;
                *end = now.end as i32;
            }
        }
        Ok(())
    }

    fn GetEndACP(&self) -> Result<i32> {
        self.locked(TS_LF_READ)?;
        Ok(self.0.copy.borrow().text.len() as i32)
    }

    fn GetActiveView(&self) -> Result<u32> {
        Ok(VIEW)
    }

    fn GetACPFromPoint(&self, _: u32, at: *const POINT, _: u32) -> Result<i32> {
        let field = self.0.typing().ok_or(TS_E_NOLAYOUT)?;
        // SAFETY: the caller's place, and our own window.
        let at = unsafe {
            let mut at = *at;
            let _ = ScreenToClient(self.0.window, &mut at);
            at
        };
        Ok(field.nearest(point(at.x as f32, at.y as f32)) as i32)
    }

    fn GetTextExt(
        &self,
        _: u32,
        start: i32,
        end: i32,
        to: *mut RECT,
        clipped: *mut BOOL,
    ) -> Result<()> {
        self.locked(TS_LF_READ)?;
        let range = self.range(start, end)?;
        let field = self.0.typing().ok_or(TS_E_NOLAYOUT)?;
        // What was written in this very lock is not on screen yet. Where it
        // will start is near enough for a list of candidates, and services
        // that are told to wait for the layout do not all come back.
        let most = field.len();
        let at = field.place(range.start.min(most)..range.end.min(most));
        let mut corners = [
            POINT {
                x: at.x.floor() as i32,
                y: at.y.floor() as i32,
            },
            POINT {
                x: at.right().ceil() as i32,
                y: at.bottom().ceil() as i32,
            },
        ];
        // SAFETY: our own window, and the caller's room for the answers.
        unsafe {
            for corner in &mut corners {
                let _ = ClientToScreen(self.0.window, corner);
            }
            *to = RECT {
                left: corners[0].x,
                top: corners[0].y,
                right: corners[1].x,
                bottom: corners[1].y,
            };
            *clipped = false.into();
        }
        Ok(())
    }

    fn GetScreenExt(&self, _: u32) -> Result<RECT> {
        let mut at = RECT::default();
        let mut corner = POINT::default();
        // SAFETY: our own window.
        unsafe {
            GetClientRect(self.0.window, &mut at)?;
            let _ = ClientToScreen(self.0.window, &mut corner);
        }
        Ok(RECT {
            left: corner.x,
            top: corner.y,
            right: corner.x + at.right,
            bottom: corner.y + at.bottom,
        })
    }

    fn GetWnd(&self, _: u32) -> Result<HWND> {
        Ok(self.0.window)
    }

    // There is nothing in a field but words, and nothing to say about them.

    fn GetFormattedText(&self, _: i32, _: i32) -> Result<IDataObject> {
        Err(E_NOTIMPL.into())
    }

    fn GetEmbedded(&self, _: i32, _: *const GUID, _: *const GUID) -> Result<IUnknown> {
        Err(E_NOTIMPL.into())
    }

    fn QueryInsertEmbedded(&self, _: *const GUID, _: *const FORMATETC) -> Result<BOOL> {
        Ok(false.into())
    }

    fn InsertEmbedded(&self, _: u32, _: i32, _: i32, _: Ref<IDataObject>) -> Result<TS_TEXTCHANGE> {
        Err(E_NOTIMPL.into())
    }

    fn InsertEmbeddedAtSelection(
        &self,
        _: u32,
        _: Ref<IDataObject>,
        _: *mut i32,
        _: *mut i32,
        _: *mut TS_TEXTCHANGE,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn RequestSupportedAttrs(&self, _: u32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn RequestAttrsAtPosition(&self, _: i32, _: u32, _: *const GUID, _: u32) -> Result<()> {
        Ok(())
    }

    fn RequestAttrsTransitioningAtPosition(
        &self,
        _: i32,
        _: u32,
        _: *const GUID,
        _: u32,
    ) -> Result<()> {
        Ok(())
    }

    fn FindNextAttrTransition(
        &self,
        _: i32,
        _: i32,
        _: u32,
        _: *const GUID,
        _: u32,
        next: *mut i32,
        found: *mut BOOL,
        offset: *mut i32,
    ) -> Result<()> {
        // SAFETY: the caller's room for the answers, where there is any.
        unsafe {
            for answer in [next, offset] {
                if !answer.is_null() {
                    *answer = 0;
                }
            }
            if !found.is_null() {
                *found = false.into();
            }
        }
        Ok(())
    }

    fn RetrieveRequestedAttrs(&self, _: u32, _: *mut TS_ATTRVAL, fetched: *mut u32) -> Result<()> {
        // SAFETY: the caller's room for the answer.
        unsafe { *fetched = 0 };
        Ok(())
    }
}

#[allow(non_snake_case)]
impl ITfContextOwnerCompositionSink_Impl for Store_Impl {
    fn OnStartComposition(&self, view: Ref<ITfCompositionView>) -> Result<BOOL> {
        *self.0.composition.borrow_mut() = view.cloned();
        Ok(true.into())
    }

    fn OnUpdateComposition(&self, _: Ref<ITfCompositionView>, _: Ref<ITfRange>) -> Result<()> {
        // Where it is by then is asked when the lock ends.
        Ok(())
    }

    fn OnEndComposition(&self, _: Ref<ITfCompositionView>) -> Result<()> {
        *self.0.composition.borrow_mut() = None;
        if self.0.lock.get() == 0 {
            // Ended by us or the framework, with no edit about it.
            *self.0.before.borrow_mut() = self.0.copy.borrow().clone();
            self.0.tell();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use gui::edit::{Given, Text, Writing};
    use gui::geom::{Point, Rect};

    use super::*;

    /// A field's words without a window around them.
    struct Words(RefCell<Writing>);

    impl Typing for Words {
        fn len(&self) -> usize {
            self.0.borrow().words().encode_utf16().count()
        }
        fn words(&self, range: Range<usize>) -> String {
            let writing = self.0.borrow();
            writing.words()[writing.bytes(range.start)..writing.bytes(range.end)].to_owned()
        }
        fn selection(&self) -> Selection {
            self.0.borrow().selection()
        }
        fn composing(&self) -> Option<Range<usize>> {
            let writing = self.0.borrow();
            let range = writing.composing()?;
            Some(writing.units(range.start)..writing.units(range.end))
        }
        fn place(&self, _: Range<usize>) -> Rect {
            Rect::default()
        }
        fn nearest(&self, _: Point) -> usize {
            0
        }
        fn replace(&self, range: Option<Range<usize>>, with: &str) {
            self.0.borrow_mut().typed(range, with.to_owned());
        }
        fn compose(&self, range: Option<Range<usize>>, with: &str, selected: Range<usize>) {
            self.0.borrow_mut().compose(range, with, selected);
        }
        fn recompose(&self, range: Range<usize>) {
            self.0.borrow_mut().recompose(range);
        }
        fn finish(&self) {
            self.0.borrow_mut().finish();
        }
        fn select(&self, selection: Selection) {
            self.0.borrow_mut().select_units(selection);
        }
    }

    /// Has a field go through all of these, the caret at the end of what is
    /// composed or else of the words, and says how it stands after each.
    fn goes_through(steps: &[(&str, Option<Range<usize>>)]) {
        let field = Words(RefCell::new(Writing::new(Given {
            rev: 0,
            text: Text::plain(steps[0].0),
        })));
        for (text, composing) in &steps[1..] {
            let text: Vec<u16> = text.encode_utf16().collect();
            let caret = composing.as_ref().map_or(text.len(), |range| range.end);
            let wanted = Copy {
                text,
                selection: Selection {
                    from: caret,
                    to: caret,
                },
                composing: composing.clone(),
            };
            wanted.give(&Copy::of(&field), &field);
            assert_eq!(Copy::of(&field), wanted, "{}", field.words(0..field.len()));
        }
    }

    #[test]
    fn a_field_ends_up_as_the_input_method_left_it() {
        // Composed, made another word, and taken.
        goes_through(&[
            ("say ", None),
            ("say に", Some(4..5)),
            ("say にほん", Some(4..7)),
            ("say 日本", Some(4..6)),
            ("say 日本", None),
        ]);
        // The first clause is kept and the next goes on being composed.
        goes_through(&[
            ("", None),
            ("にほんご", Some(0..4)),
            ("日本ご", Some(2..3)),
            ("日本語", None),
        ]);
        // Words already there are composed again.
        goes_through(&[
            ("a 日本 b", None),
            ("a 日本 b", Some(2..4)),
            ("a 二本 b", None),
        ]);
        // Given up.
        goes_through(&[("ab", None), ("aにb", Some(1..2)), ("ab", None)]);
    }

    #[test]
    fn a_picture_letter_gives_way_to_one_that_begins_alike() {
        // Two units each, of which one is the same: the first of 😀 and 😁,
        // the second of 😀 and 🨀.
        goes_through(&[("a😀b", None), ("a😁b", None)]);
        goes_through(&[("a😀b", None), ("a🨀b", None)]);
    }
}

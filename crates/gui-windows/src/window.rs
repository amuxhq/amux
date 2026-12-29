//! A window: its frame, what happens to it, and when it is drawn.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use gui::geom::{Point, Size, point};
use gui::window::{
    Around, Ask, Bounce, Button, Clip, Content, Cursor, Input, Key, KeyPress, Keyboard, MenuItem,
    Modifiers, Opening, Phone, Press, Scroll, ScrollBars, Scrolling, Time, Under,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, RRF_RT_REG_BINARY, RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
};
use windows::Win32::System::SystemServices::{MK_CONTROL, MK_SHIFT};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING};

use crate::access::{ASKED, Access};
use crate::caption::{self, Buttons, Symbols};
use crate::drop::Drops;
use crate::look::{self, Look};
use crate::pad::Pad;
use crate::stage::Scene;
use crate::typing::Texts;
use crate::{app, clip, keys, menu, page};

const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0 | WS_CLIPCHILDREN.0);
/// Nothing is drawn with GDI, so the system need keep no picture for it.
const STYLE_EX: WINDOW_EX_STYLE = WS_EX_NOREDIRECTIONBITMAP;

/// A window with a toolkit's content in it. A clone is the same window.
#[derive(Clone)]
pub struct Window(pub(crate) Rc<Inner>);

pub struct Inner {
    pub hwnd: HWND,
    name: &'static str,
    title_row: Option<f32>,
    /// Nobody sees it, and it is drawn as the window in front all the same.
    pub unseen: bool,
    /// What was copied in it while nobody sees it, which is no business of
    /// the clipboard of whoever is at the device.
    clip: RefCell<Clip>,
    pub content: Rc<dyn Content>,
    scene: RefCell<Scene>,
    symbols: Option<Symbols>,
    pub access: Access,
    pub texts: Texts,
    pad: RefCell<Option<Pad>>,
    /// What is left of a page's turns of the wheel, which are whole.
    owed: Cell<Point>,
    asks: RefCell<VecDeque<Ask>>,

    look: Cell<Look>,
    around: Cell<Option<Around>>,
    /// It is the window in front.
    front: Cell<bool>,
    /// The screen is locked, or the session is another person's.
    locked: Cell<bool>,
    /// What is on screen is not what it should be, whatever the content says.
    stale: Cell<bool>,
    /// When it last could not be drawn, if the last try failed.
    failed: Cell<Option<Time>>,
    /// The frame that is on screen.
    shown: RefCell<Option<Rc<gui::paint::Frame>>>,
    buttons: Cell<Buttons>,
    drawn_buttons: Cell<Option<(Buttons, bool)>>,
    title: RefCell<String>,
    /// The least size it was last held to.
    least: Cell<Size>,
    keyboard: Cell<Keyboard>,
    modifiers: Cell<Modifiers>,
    /// Tab with Shift was the last key: the page the keyboard goes to is
    /// entered from its end.
    back: Cell<Option<bool>>,
    /// The first half of a letter whose other half is to come.
    half: Cell<Option<u16>>,

    /// The pointer is over the window, and leaving it will be told.
    inside: Cell<bool>,
    inside_frame: Cell<bool>,
    held: Cell<u32>,
    /// A web page a press began in: it keeps the pointer until the release.
    pressed_page: Cell<Option<u64>>,
    clicks: Cell<Clicks>,
    /// It was maximized when it was last left.
    maximize: Cell<bool>,
    /// Where it was before it was made compact.
    was: Cell<Option<WINDOWPLACEMENT>>,
}

#[derive(Clone, Copy, Default)]
struct Clicks {
    button: Button,
    at: POINT,
    time: i32,
    count: u32,
}

impl Window {
    /// Makes a window with this in it, drawn but not shown.
    pub fn open(opening: Opening, content: Rc<dyn Content>) -> Self {
        Self::with(opening, content, false)
    }

    pub(crate) fn with(opening: Opening, content: Rc<dyn Content>, unseen: bool) -> Self {
        let title = HSTRING::from(content.wants().title);
        // SAFETY: a window of our own class, on the app's thread.
        let hwnd = unsafe {
            let module = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
                .expect("a program has a module");
            let [x, y, w, h] = [CW_USEDEFAULT, 0, CW_USEDEFAULT, 0];
            let style = match unseen {
                true => STYLE_EX | WS_EX_NOACTIVATE,
                false => STYLE_EX,
            };
            let made = CreateWindowExW(
                style,
                app::class(),
                &title,
                STYLE,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(module.into()),
                None,
            );
            made.expect("the system has room for a window")
        };
        let stage = app::here_do(|here| here.stage.clone());
        let scene = Scene::new(stage, hwnd).expect("the desktop is composed");
        let inner = Rc::new(Inner {
            hwnd,
            name: opening.name,
            title_row: opening.title_row,
            unseen,
            clip: RefCell::default(),
            scene: RefCell::new(scene),
            symbols: opening.title_row.and_then(|_| Symbols::new()),
            access: Access::new(hwnd),
            texts: Texts::new(hwnd, content.clone()),
            pad: RefCell::default(),
            owed: Cell::default(),
            asks: RefCell::default(),
            look: Cell::new(Look::now()),
            around: Cell::default(),
            front: Cell::default(),
            locked: Cell::default(),
            stale: Cell::new(true),
            failed: Cell::default(),
            shown: RefCell::default(),
            buttons: Cell::default(),
            drawn_buttons: Cell::default(),
            title: RefCell::new(content.wants().title),
            least: Cell::default(),
            keyboard: Cell::default(),
            modifiers: Cell::default(),
            back: Cell::default(),
            half: Cell::default(),
            inside: Cell::default(),
            inside_frame: Cell::default(),
            held: Cell::default(),
            pressed_page: Cell::default(),
            clicks: Cell::default(),
            maximize: Cell::default(),
            was: Cell::default(),
            content,
        });
        app::add(inner.clone());
        // SAFETY: the window's messages find it from here on, until it is
        // destroyed, which is when the process ends.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::as_ptr(&inner) as isize);
            let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        }
        Drops::register(&inner);
        *inner.pad.borrow_mut() = Pad::new(&inner);
        inner.dress();
        inner.place_first(opening.size);
        inner.stands();
        inner.draw();
        Self(inner)
    }

    pub fn show(&self) {
        let hwnd = self.0.hwnd;
        // SAFETY: our own window.
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else if !IsWindowVisible(hwnd).as_bool() {
                self.0.draw();
                let how = match self.0.maximize.take() {
                    true => SW_SHOWMAXIMIZED,
                    false => SW_SHOW,
                };
                let _ = ShowWindow(hwnd, how);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }

    /// Holds it at `size` points of content, about the same middle, where
    /// nobody can size it; and with none, gives it back the place and size it
    /// had. The held size is not remembered for the next launch.
    pub fn compact(&self, size: Option<Size>) {
        self.0.compact(size);
    }

    pub fn hide(&self) {
        self.0.remember();
        // SAFETY: our own window.
        let _ = unsafe { ShowWindow(self.0.hwnd, SW_HIDE) };
    }

    /// Not hidden, though it may be minimized or covered.
    pub fn shown(&self) -> bool {
        // SAFETY: our own window.
        unsafe { IsWindowVisible(self.0.hwnd) }.as_bool()
    }

    pub fn name(&self) -> &'static str {
        self.0.name
    }
}

impl gui::window::Window for Window {
    fn ask(&self, ask: Ask) {
        // Waits until the content's turn is over: a menu stays open for as
        // long as the person likes, and a drag for as long as they hold.
        self.0.asks.borrow_mut().push_back(ask);
    }
}

/// Where a window of this size goes that is wanted at this place, so none of
/// it is past the edge of what its screen has for it.
fn within(room: RECT, [x, y]: [i32; 2], [wide, tall]: [i32; 2]) -> [i32; 2] {
    [
        x.min(room.right - wide).max(room.left),
        y.min(room.bottom - tall).max(room.top),
    ]
}

impl Inner {
    fn dpi(&self) -> u32 {
        // SAFETY: our own window.
        unsafe { GetDpiForWindow(self.hwnd) }
    }

    pub fn scale(&self) -> f32 {
        self.dpi() as f32 / 96.0
    }

    fn maximized(&self) -> bool {
        // SAFETY: our own window.
        unsafe { IsZoomed(self.hwnd) }.as_bool()
    }

    fn size(&self) -> [u32; 2] {
        let mut at = RECT::default();
        // SAFETY: our own window.
        let _ = unsafe { GetClientRect(self.hwnd, &mut at) };
        [at.right.max(0) as u32, at.bottom.max(0) as u32]
    }

    /// The title row's height in pixels.
    fn title_tall(&self) -> f32 {
        self.title_row
            .map_or(0.0, |tall| (tall * self.scale()).round())
    }

    pub fn client(&self, screen: POINT) -> Point {
        let mut at = screen;
        // SAFETY: our own window.
        let _ = unsafe { ScreenToClient(self.hwnd, &mut at) };
        point(at.x as f32, at.y as f32)
    }

    /// What of the frame the system draws: its shadow, border and corners
    /// always, dark or light.
    fn dress(&self) {
        let look = self.look.get();
        let dark = BOOL::from(look.dark);
        // SAFETY: values of the kinds these settings take.
        unsafe {
            let size = size_of::<BOOL>() as u32;
            let at = (&raw const dark).cast();
            let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, at, size);
            let same = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(self.hwnd, None, 0, 0, 0, 0, same | SWP_FRAMECHANGED);
        }
    }

    fn place_key() -> HSTRING {
        HSTRING::from(format!(r"Software\{}\Windows", app::name()))
    }

    /// Where it was left, or in the middle of the screen.
    fn place_first(&self, size: Size) {
        let mut place = WINDOWPLACEMENT::default();
        let mut long = size_of::<WINDOWPLACEMENT>() as u32;
        // SAFETY: the value is no longer than is said, and is plain numbers.
        unsafe {
            let read = RegGetValueW(
                HKEY_CURRENT_USER,
                &Self::place_key(),
                &HSTRING::from(self.name),
                RRF_RT_REG_BINARY,
                None,
                Some((&raw mut place).cast()),
                Some(&mut long),
            );
            if !self.unseen && read.is_ok() && long == size_of::<WINDOWPLACEMENT>() as u32 {
                let was = SHOW_WINDOW_CMD(place.showCmd as i32);
                place.showCmd = SW_HIDE.0 as u32;
                // Moves it onto a screen when the one it was on is gone.
                let _ = SetWindowPlacement(self.hwnd, &place);
                if was == SW_SHOWMAXIMIZED {
                    self.maximize.set(true);
                }
                return;
            }
            let room = self.room();
            let [wide, tall] = self.around_inside(size);
            let wide = wide.min(room.right - room.left);
            let tall = tall.min(room.bottom - room.top);
            let x = match self.unseen {
                // Past every display.
                true => -20000,
                false => room.left + (room.right - room.left - wide) / 2,
            };
            let y = room.top + (room.bottom - room.top - tall) / 2;
            let how = SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(self.hwnd, None, x, y, wide, tall, how);
        }
    }

    /// What its screen has for windows.
    fn room(&self) -> RECT {
        self.screen().rcWork
    }

    fn screen(&self) -> MONITORINFO {
        let mut about = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: asks which screen has our own window, and about it.
        unsafe {
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTOPRIMARY);
            let _ = GetMonitorInfoW(monitor, &mut about);
        }
        about
    }

    /// The least size of the window. A screen may have no room for what the
    /// content asks for, and a window larger than its screen has its buttons
    /// where nobody can press them.
    fn least(&self) -> [i32; 2] {
        let (least, room) = (self.content.wants().least, self.room());
        let scale = self.scale();
        let wide = least.width.min((room.right - room.left) as f32);
        let tall = least.height.min((room.bottom - room.top) as f32);
        self.around_inside(gui::geom::size(wide / scale, tall / scale))
    }

    /// What opens in the content may need more room than the window has. The
    /// system asks for the least size only as the person sizes it, and as it
    /// puts back a maximised or minimised window, which it lets grow past the
    /// screen's edge: so the place that one returns to grows here too.
    fn keep_least(&self) {
        if !self.sizable() {
            return;
        }
        let ([wide, tall], room) = (self.least(), self.room());
        // To the right and down, but not past the screen's edge.
        let grown = |now: RECT, room: RECT| {
            let (has_wide, has_tall) = (now.right - now.left, now.bottom - now.top);
            let (wide, tall) = (has_wide.max(wide), has_tall.max(tall));
            let [x, y] = within(room, [now.left, now.top], [wide, tall]);
            let small = has_wide < wide || has_tall < tall;
            small.then_some(RECT {
                left: x,
                top: y,
                right: x + wide,
                bottom: y + tall,
            })
        };
        // SAFETY: our own window, and plain numbers of the kinds it takes.
        unsafe {
            if IsIconic(self.hwnd).as_bool() || self.maximized() {
                let mut place = WINDOWPLACEMENT {
                    length: size_of::<WINDOWPLACEMENT>() as u32,
                    ..Default::default()
                };
                if GetWindowPlacement(self.hwnd, &mut place).is_err() {
                    return;
                }
                // Such a place is counted from where the taskbar leaves off.
                let screen = self.screen().rcMonitor;
                let room = RECT {
                    left: screen.left,
                    top: screen.top,
                    right: screen.left + room.right - room.left,
                    bottom: screen.top + room.bottom - room.top,
                };
                if let Some(at) = grown(place.rcNormalPosition, room) {
                    place.rcNormalPosition = at;
                    // As it is now, and not in front for it.
                    place.showCmd = match IsWindowVisible(self.hwnd).as_bool() {
                        true => SW_SHOWNA.0 as u32,
                        false => SW_HIDE.0 as u32,
                    };
                    let _ = SetWindowPlacement(self.hwnd, &place);
                }
                return;
            }
            let mut now = RECT::default();
            let _ = GetWindowRect(self.hwnd, &mut now);
            if let Some(at) = grown(now, room) {
                let (wide, tall) = (at.right - at.left, at.bottom - at.top);
                let how = SWP_NOZORDER | SWP_NOACTIVATE;
                let _ = SetWindowPos(self.hwnd, None, at.left, at.top, wide, tall, how);
            }
        }
    }

    /// How large the window is around content of this size. It has the
    /// system's edges at the sides and below, and above only the system's
    /// title bar, if it has one.
    fn around_inside(&self, size: Size) -> [i32; 2] {
        let scale = self.scale();
        let mut at = RECT {
            right: (size.width * scale).round() as i32,
            bottom: (size.height * scale).round() as i32,
            ..Default::default()
        };
        // SAFETY: works on a rectangle of ours.
        let _ = unsafe { AdjustWindowRectExForDpi(&mut at, STYLE, false, STYLE_EX, self.dpi()) };
        let above = self.title_row.map_or(at.top, |_| 0);
        [at.right - at.left, at.bottom - above]
    }

    fn compact(&self, size: Option<Size>) {
        const SIZING: u32 = WS_THICKFRAME.0 | WS_MAXIMIZEBOX.0;
        let held = self.was.get();
        // SAFETY: our own window, and plain numbers of the kinds it takes.
        unsafe {
            let style = GetWindowLongPtrW(self.hwnd, GWL_STYLE) as u32;
            let visible = IsWindowVisible(self.hwnd).as_bool();
            match (size, held) {
                (Some(size), None) => {
                    let mut place = WINDOWPLACEMENT {
                        length: size_of::<WINDOWPLACEMENT>() as u32,
                        ..Default::default()
                    };
                    if GetWindowPlacement(self.hwnd, &mut place).is_err() {
                        return;
                    }
                    self.was.set(Some(place));
                    if self.maximized() && visible {
                        let _ = ShowWindow(self.hwnd, SW_RESTORE);
                    }
                    let style = GetWindowLongPtrW(self.hwnd, GWL_STYLE) as u32;
                    SetWindowLongPtrW(self.hwnd, GWL_STYLE, (style & !SIZING) as isize);
                    let mut now = RECT::default();
                    let _ = GetWindowRect(self.hwnd, &mut now);
                    let [wide, tall] = self.around_inside(size);
                    let middle = [now.left + now.right - wide, now.top + now.bottom - tall];
                    let [x, y] = within(self.room(), middle.map(|it| it / 2), [wide, tall]);
                    let how = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
                    let _ = SetWindowPos(self.hwnd, None, x, y, wide, tall, how);
                }
                (None, Some(mut place)) => {
                    self.was.set(None);
                    SetWindowLongPtrW(self.hwnd, GWL_STYLE, (style | SIZING) as isize);
                    if !visible {
                        place.showCmd = SW_HIDE.0 as u32;
                    }
                    let _ = SetWindowPlacement(self.hwnd, &place);
                }
                _ => {}
            }
        }
    }

    pub fn remember(&self) {
        if self.unseen || self.was.get().is_some() {
            return;
        }
        let mut place = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        // SAFETY: plain numbers, written as the bytes they are.
        unsafe {
            if GetWindowPlacement(self.hwnd, &mut place).is_err() {
                return;
            }
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &Self::place_key(),
                &HSTRING::from(self.name),
                REG_BINARY.0,
                Some((&raw const place).cast()),
                size_of::<WINDOWPLACEMENT>() as u32,
            );
        }
    }
}

// Its rounds.

impl Inner {
    /// Tells the content how the window stands, if that is news.
    fn stands(&self) {
        let [width, height] = self.size();
        // Minimized, it has no size, and what it showed stands. Nobody is
        // looking at it, whatever the system says is in front.
        if width == 0 || height == 0 {
            if let Some(around) = self.around.get() {
                self.tell_around(Around {
                    active: false,
                    ..around
                });
            }
            return;
        }
        let (look, scale) = (self.look.get(), self.scale());
        let buttons = self.title_row.map_or(0.0, |_| caption::width(scale));
        let around = Around {
            width,
            height,
            scale,
            buttons: [0.0, buttons],
            dark: look.dark,
            more_contrast: look.contrast,
            reduced_motion: look.still,
            scroll_bars: match look.bars_stay {
                true => ScrollBars::Always,
                false => ScrollBars::Overlay,
            },
            bounce: Bounce::Short,
            active: self.unseen || (self.front.get() && !self.locked.get()),
            command: false,
            phone: Phone::NONE,
        };
        self.tell_around(around);
    }

    fn tell_around(&self, around: Around) {
        if self.around.replace(Some(around)) != Some(around) {
            self.content.around(around, app::now());
            self.stale.set(true);
        }
    }

    /// The next thing the content asked.
    pub fn next_ask(&self) -> Option<Ask> {
        self.asks.borrow_mut().pop_front()
    }

    pub fn carry_out(&self, ask: Ask) {
        match ask {
            Ask::Copy(clip) if self.unseen => *self.clip.borrow_mut() = clip,
            Ask::Copy(clip) => clip::write(self.hwnd, &clip),
            Ask::Paste => {
                let clip = match self.unseen {
                    true => self.clip.borrow().clone(),
                    false => clip::read(self.hwnd),
                };
                self.content.input(Input::Pasted(clip), app::now());
            }
            // Only what is under a finger asks.
            Ask::CanPaste => {}
            Ask::Menu { items, at, .. } => self.menu(&items, at),
            Ask::DragWindow => self.drag(),
        }
    }

    fn menu(&self, items: &[MenuItem], at: Point) {
        let mut corner = POINT {
            x: at.x.round() as i32,
            y: at.y.round() as i32,
        };
        // SAFETY: our own window.
        let _ = unsafe { ClientToScreen(self.hwnd, &mut corner) };
        self.let_go();
        let chosen = menu::choose(self.hwnd, items, corner);
        if let Some(number) = chosen {
            self.content.input(Input::Chosen(number), app::now());
        }
        self.content.input(Input::MenuClosed, app::now());
    }

    /// Hands the press being held to the system, which moves the window, and
    /// offers its places at the screen's edges.
    fn drag(&self) {
        if self.held.get() & 1 == 0 {
            return;
        }
        self.held.set(0);
        let mut at = POINT::default();
        // SAFETY: our own window. It comes back once the button is up.
        unsafe {
            let _ = ReleaseCapture();
            let _ = GetCursorPos(&mut at);
            let (w, l) = (WPARAM(HTCAPTION as usize), packed(at));
            DefWindowProcW(self.hwnd, WM_NCLBUTTONDOWN, w, l);
            let _ = GetCursorPos(&mut at);
        }
        self.told_press(Button::Main, self.client(at), false, 1);
    }

    /// Looks at what the content wants now.
    pub fn look(&self) {
        let wants = self.content.wants();
        if *self.title.borrow() != wants.title {
            // SAFETY: our own window; the text is copied.
            let _ = unsafe { SetWindowTextW(self.hwnd, &HSTRING::from(&wants.title)) };
            *self.title.borrow_mut() = wants.title;
        }
        if self.least.replace(wants.least) != wants.least {
            self.keep_least();
        }
        self.point_with(wants.cursor);
        let was = self.keyboard.replace(wants.keyboard);
        if was != wants.keyboard {
            self.keys_go(was, wants.keyboard);
            self.access.update(&*self.content);
        }
    }

    /// The keyboard goes from one part of the content to another.
    fn keys_go(&self, was: Keyboard, now: Keyboard) {
        self.texts.stands(match now {
            Keyboard::Field(field) => Some(field),
            _ => None,
        });
        match (was, now) {
            // It goes there when the window next comes to the front.
            _ if !self.front.get() => {}
            (_, Keyboard::Page(page)) => page::take_keys(page, self.back.get()),
            (Keyboard::Page(_), _) => {
                // SAFETY: our own window.
                let _ = unsafe { SetFocus(Some(self.hwnd)) };
            }
            _ => {}
        }
    }

    /// A page is here from now on. The keyboard may have been waiting to go
    /// to it.
    pub fn page_came(&self, page: u64) {
        if self.front.get() && self.keyboard.get() == Keyboard::Page(page) {
            page::take_keys(page, self.back.get());
        }
    }

    /// When it is to be drawn next, if it can be seen.
    pub fn due(&self, now: Time) -> Option<Time> {
        // Covered, it looks now and then whether it still is, if there is
        // anything to draw. Nothing tells a window that it came to light.
        // Nor does anything say when drawing that failed will do again.
        const LOOKS: Time = Time::from_millis(250);
        let frame = self.content.wants().frame;
        let moving = self.pad.borrow().as_ref().is_some_and(Pad::moving);
        let due = if moving || self.is_stale() {
            Some(now)
        } else {
            frame
        }?;
        // SAFETY: asks about our own window.
        let gone =
            unsafe { !IsWindowVisible(self.hwnd).as_bool() || IsIconic(self.hwnd).as_bool() };
        if gone || self.locked.get() {
            return None;
        }
        if !self.unseen && self.covered() {
            return Some(due.max(now + LOOKS));
        }
        Some(self.failed.get().map_or(due, |at| due.max(at + LOOKS)))
    }

    fn is_stale(&self) -> bool {
        let front = self.around.get().is_some_and(|around| around.active);
        !self.scene.borrow().stands()
            || self.stale.get()
            || self.drawn_buttons.get() != Some((self.buttons.get(), front))
    }

    /// On another desktop, or behind a window that hides all of it.
    fn covered(&self) -> bool {
        let cloaked = |window: HWND| {
            let mut cloaked = 0u32;
            // SAFETY: the value is of the kind asked for.
            let _ = unsafe {
                let at = (&raw mut cloaked).cast();
                DwmGetWindowAttribute(window, DWMWA_CLOAKED, at, 4)
            };
            cloaked != 0
        };
        if cloaked(self.hwnd) {
            return true;
        }
        let place = |window: HWND| {
            let mut at = RECT::default();
            // SAFETY: the value is of the kind asked for.
            let _ = unsafe {
                let (to, size) = ((&raw mut at).cast(), size_of::<RECT>() as u32);
                DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, to, size)
            };
            at
        };
        let own = place(self.hwnd);
        let mut above = self.hwnd;
        // SAFETY: walks up the order of windows; each is only asked about.
        unsafe {
            while let Ok(next) = GetWindow(above, GW_HWNDPREV) {
                above = next;
                let kind = GetWindowLongPtrW(next, GWL_EXSTYLE) as u32;
                let clear = kind & (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 != 0;
                if clear || !IsWindowVisible(next).as_bool() || IsIconic(next).as_bool() {
                    continue;
                }
                let at = place(next);
                let hides = at.left <= own.left
                    && at.top <= own.top
                    && at.right >= own.right
                    && at.bottom >= own.bottom;
                if hides && !cloaked(next) {
                    return true;
                }
            }
        }
        false
    }

    pub fn draw(&self) {
        if self.around.get().is_none() {
            return;
        }
        if let Some(pad) = &*self.pad.borrow() {
            pad.step();
        }
        let frame = self.content.frame(app::now());
        let same = self
            .shown
            .borrow()
            .as_ref()
            .is_some_and(|shown| Rc::ptr_eq(shown, &frame));
        if same && !self.is_stale() {
            return;
        }
        let around = self.around.get().expect("it was just there");
        let stand = self.buttons.get();
        let buttons = self.symbols.as_ref().map(|symbols| {
            let around = caption::Around {
                wide: around.width as f32,
                tall: self.title_tall(),
                scale: around.scale,
                look: self.look.get(),
                active: around.active,
                maximized: self.maximized(),
                sizable: self.sizable(),
            };
            caption::paints(symbols, stand, &around)
        });
        let shown = self
            .scene
            .borrow_mut()
            .show(&frame, buttons.unwrap_or_default(), page::visual);
        self.failed.set((!shown).then(app::now));
        if !shown {
            return;
        }
        page::placed(self, &frame);
        self.stale.set(false);
        self.drawn_buttons.set(Some((stand, around.active)));
        if !same {
            *self.shown.borrow_mut() = Some(frame);
            self.access.update(&*self.content);
            self.texts.moved();
        }
    }

    pub fn redraw(&self) {
        self.stale.set(true);
    }
}

// Its frame.

fn packed(at: POINT) -> LPARAM {
    LPARAM(((at.y as u16 as isize) << 16) | at.x as u16 as isize)
}

fn unpacked(l: LPARAM) -> POINT {
    POINT {
        x: i32::from(l.0 as i16),
        y: i32::from((l.0 >> 16) as i16),
    }
}

/// Whether a taskbar that hides itself waits at this edge of a screen. It
/// comes out when the pointer touches the edge, which it could not if a
/// window covered it whole.
fn hidden_taskbar(edge: u32, screen: RECT) -> bool {
    let mut about = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        uEdge: edge,
        rc: screen,
        ..Default::default()
    };
    // SAFETY: asks the shell with a description that is whole.
    unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut about) != 0 }
}

impl Inner {
    fn metric(&self, which: SYSTEM_METRICS_INDEX) -> i32 {
        // SAFETY: asks for a number.
        unsafe { GetSystemMetricsForDpi(which, self.dpi()) }
    }

    /// How far the edge that resizes reaches.
    fn grip(&self) -> i32 {
        self.metric(SM_CYSIZEFRAME) + self.metric(SM_CXPADDEDBORDER)
    }

    /// The content takes the place of the title bar. The other three edges
    /// stay the system's: they are the clear strips beside the window that
    /// resize it, and with them the window keeps its shadow. Without the
    /// system's frame reaching into the content, that is: where it does, the
    /// layouts over the maximize button do not come.
    fn inside_of(&self, at: &mut RECT) {
        let top = at.top;
        let whole = *at;
        // SAFETY: the message as the system sends it, with a rectangle of ours.
        unsafe {
            let l = LPARAM((at as *mut RECT) as isize);
            DefWindowProcW(self.hwnd, WM_NCCALCSIZE, WPARAM(0), l);
        }
        at.top = top;
        if self.maximized() {
            // A maximized window hangs over the screen by its edges.
            at.top += self.grip();
            // SAFETY: asks which screen, and where it is.
            let screen = unsafe {
                let monitor = MonitorFromRect(&whole, MONITOR_DEFAULTTONEAREST);
                let mut about = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                let _ = GetMonitorInfoW(monitor, &mut about);
                about.rcMonitor
            };
            at.top += i32::from(hidden_taskbar(ABE_TOP, screen));
            at.bottom -= i32::from(hidden_taskbar(ABE_BOTTOM, screen));
            at.left += i32::from(hidden_taskbar(ABE_LEFT, screen));
            at.right -= i32::from(hidden_taskbar(ABE_RIGHT, screen));
        }
    }

    /// Where the title and its buttons are, which the system asks to put its
    /// layouts beside the button for them.
    fn title_bar(&self, about: &mut TITLEBARINFOEX) {
        let [wide, _] = self.size().map(|side| side as f32);
        let (tall, scale) = (self.title_tall(), self.scale());
        let mut corner = POINT::default();
        // SAFETY: asks about our own window.
        let _ = unsafe { ClientToScreen(self.hwnd, &mut corner) };
        let on_screen = |at: gui::geom::Rect| RECT {
            left: corner.x + at.x as i32,
            top: corner.y + at.y as i32,
            right: corner.x + at.right() as i32,
            bottom: corner.y + at.bottom() as i32,
        };
        about.rcTitleBar = on_screen(gui::geom::rect(0.0, 0.0, wide, tall));
        for button in caption::ALL {
            about.rgrect[button.in_title_bar()] =
                on_screen(caption::place(button, wide, tall, scale));
        }
    }

    /// Whether the person can give it another size.
    fn sizable(&self) -> bool {
        self.was.get().is_none()
    }

    /// The button here that can be pressed.
    fn button_at(&self, at: Point) -> Option<caption::Button> {
        let [width, _] = self.size().map(|side| side as f32);
        caption::at(at, width, self.title_tall(), self.scale())
            .filter(|button| self.sizable() || *button != caption::Button::Maximize)
    }

    /// What is at a place on the screen, for the system.
    fn hit(&self, screen: POINT) -> u32 {
        // SAFETY: the message as it came.
        let edge = unsafe { DefWindowProcW(self.hwnd, WM_NCHITTEST, WPARAM(0), packed(screen)) };
        let edge = edge.0 as u32;
        let at = self.client(screen);
        let top = self.sizable() && !self.maximized() && at.y < self.grip() as f32;
        match edge {
            HTLEFT if top => return HTTOPLEFT,
            HTRIGHT if top => return HTTOPRIGHT,
            HTCLIENT => {}
            _ => return edge,
        }
        let [width, _] = self.size().map(|side| side as f32);
        let corner = self.grip() as f32 * 2.0;
        if top {
            return match () {
                () if at.x < corner => HTTOPLEFT,
                () if at.x >= width - corner => HTTOPRIGHT,
                () => HTTOP,
            };
        }
        if let Some(button) = self.button_at(at) {
            return button.hit();
        }
        match self.content.under(at) {
            Under::Title => HTCAPTION,
            Under::Content | Under::Page(_) => HTCLIENT,
        }
    }
}

// The pointer.

/// The keys and buttons of a mouse message, as a page is told them.
fn held_bits(button: Button) -> u32 {
    match button {
        Button::Main => 1,
        Button::Second => 2,
        Button::Middle => 4,
        Button::Back => 8,
        Button::Forward => 16,
    }
}

const BUTTONS: [Button; 5] = [
    Button::Main,
    Button::Second,
    Button::Middle,
    Button::Back,
    Button::Forward,
];

/// The button of a mouse message, and whether it went down.
fn pressed(message: u32, w: WPARAM) -> Option<(Button, bool)> {
    let side = || match (w.0 >> 16) as u16 {
        2 => Button::Forward,
        _ => Button::Back,
    };
    Some(match message {
        WM_LBUTTONDOWN | WM_NCLBUTTONDOWN => (Button::Main, true),
        WM_LBUTTONUP | WM_NCLBUTTONUP => (Button::Main, false),
        WM_RBUTTONDOWN => (Button::Second, true),
        WM_RBUTTONUP => (Button::Second, false),
        WM_MBUTTONDOWN | WM_NCMBUTTONDOWN => (Button::Middle, true),
        WM_MBUTTONUP | WM_NCMBUTTONUP => (Button::Middle, false),
        WM_XBUTTONDOWN | WM_NCXBUTTONDOWN => (side(), true),
        WM_XBUTTONUP | WM_NCXBUTTONUP => (side(), false),
        _ => return None,
    })
}

impl Inner {
    pub fn told(&self, input: Input) {
        self.content.input(input, app::now());
    }

    fn told_press(&self, button: Button, at: Point, down: bool, clicks: u32) {
        let press = Press {
            at,
            button,
            clicks,
            modifiers: keys::modifiers(),
        };
        self.told(match down {
            true => Input::Down(press),
            false => Input::Up(press),
        });
    }

    /// Asks to be told when the pointer leaves the content, or the frame.
    fn watch_leaving(&self, frame: bool) {
        let inside = if frame {
            &self.inside_frame
        } else {
            &self.inside
        };
        if inside.replace(true) {
            return;
        }
        let mut how = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: if frame {
                TME_LEAVE | TME_NONCLIENT
            } else {
                TME_LEAVE
            },
            hwndTrack: self.hwnd,
            dwHoverTime: 0,
        };
        // SAFETY: a description that is whole.
        let _ = unsafe { TrackMouseEvent(&mut how) };
    }

    fn page_at(&self, at: Point) -> Option<u64> {
        match (
            self.pressed_page.get(),
            self.held.get(),
            self.content.under(at),
        ) {
            (Some(page), ..) => Some(page),
            (None, 0, Under::Page(page)) => Some(page),
            _ => None,
        }
    }

    fn over_buttons(&self, at: Point) {
        let mut stand = self.buttons.get();
        stand.over = self.button_at(at);
        self.buttons.set(stand);
    }

    fn moved(&self, message: u32, w: WPARAM, at: Point) {
        self.over_buttons(at);
        if self.buttons.get().held.is_some() {
            return;
        }
        self.told(Input::Moved(at));
        let page = self.page_at(at);
        page::pointer_over(page);
        if let Some(page) = page {
            page::pointer(page, message, w, at);
        }
    }

    fn press(&self, message: u32, w: WPARAM, button: Button, down: bool, at: Point) {
        let bit = held_bits(button);
        // SAFETY: our own window; numbers asked of the system.
        unsafe {
            if down {
                SetCapture(self.hwnd);
                self.held.set(self.held.get() | bit);
            } else if self.held.get() & bit == 0 {
                // Its going down was not ours: a drag or a menu took it.
                return;
            }
        }
        let clicks = if down {
            self.count(button, at)
        } else {
            self.clicks.get().count
        };
        let page = self.page_at(at).or(match self.content.under(at) {
            Under::Page(page) if down && self.held.get() == bit => Some(page),
            _ => None,
        });
        if !down {
            self.held.set(self.held.get() & !bit);
        }
        match page {
            Some(page) => {
                self.pressed_page
                    .set((self.held.get() != 0).then_some(page));
                page::pointer(page, message, w, at);
            }
            None => self.told_press(button, at, down, clicks),
        }
        if self.held.get() == 0 {
            // SAFETY: gives back what was taken above.
            let _ = unsafe { ReleaseCapture() };
        }
    }

    /// Which click in a row this one is.
    fn count(&self, button: Button, at: Point) -> u32 {
        let last = self.clicks.get();
        let at = POINT {
            x: at.x as i32,
            y: at.y as i32,
        };
        // SAFETY: numbers asked of the system.
        let (time, most) = unsafe { (GetMessageTime(), GetDoubleClickTime()) };
        let near = |one: i32, other: i32, reach| (one - other).abs() <= self.metric(reach) / 2;
        let again = last.button == button
            && time.wrapping_sub(last.time) as u32 <= most
            && near(at.x, last.at.x, SM_CXDOUBLECLK)
            && near(at.y, last.at.y, SM_CYDOUBLECLK);
        let count = if again { last.count + 1 } else { 1 };
        self.clicks.set(Clicks {
            button,
            at,
            time,
            count,
        });
        count
    }

    /// Every press still held is over, as another window took the pointer.
    fn let_go(&self) {
        let mut at = POINT::default();
        // SAFETY: asks where the pointer is, and gives it back.
        unsafe {
            let _ = GetCursorPos(&mut at);
        }
        let (at, held) = (self.client(at), self.held.take());
        self.pressed_page.set(None);
        self.buttons.set(Buttons::default());
        for button in BUTTONS {
            if held & held_bits(button) != 0 {
                self.told_press(button, at, false, 1);
            }
        }
        // SAFETY: gives back what a press took.
        let _ = unsafe { ReleaseCapture() };
    }

    fn wheel(&self, message: u32, w: WPARAM, l: LPARAM) {
        let at = self.client(unpacked(l));
        if let Some(page) = self.page_at(at) {
            return page::pointer(page, message, w, at);
        }
        let mut across = message == WM_MOUSEHWHEEL;
        let turned = f32::from((w.0 >> 16) as i16) / WHEEL_DELTA as f32;
        // To the right is above zero to the system, and below to us, whose
        // numbers say how far what is shown moves.
        let by = if across { -turned } else { turned } * self.notch(across);
        if !across && keys::modifiers().shift {
            across = true;
        }
        let by = by.round();
        self.told(Input::Scroll(Scroll {
            at,
            by: if across {
                point(by, 0.0)
            } else {
                point(0.0, by)
            },
            how: Scrolling::Wheel,
        }));
    }

    /// How far a notch of the wheel moves things, as browsers have it too.
    fn notch(&self, across: bool) -> f32 {
        let mut lines = 3u32;
        let which = match across {
            true => SPI_GETWHEELSCROLLCHARS,
            false => SPI_GETWHEELSCROLLLINES,
        };
        // SAFETY: the value is of the kind asked for.
        unsafe {
            let to = Some((&raw mut lines).cast());
            let _ = SystemParametersInfoW(which, 0, to, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        }
        match lines {
            // How the system says "a page".
            u32::MAX => self.size()[1] as f32 * 0.9,
            lines => lines as f32 * 100.0 / 3.0 * self.scale(),
        }
    }

    /// Fingers on a pad moved things by this much.
    pub fn scrolled(&self, at: Point, by: Point, how: Scrolling) {
        let Some(page) = self.page_at(at) else {
            return self.told(Input::Scroll(Scroll { at, by, how }));
        };
        // A page hears of nothing finer than a wheel, so it is given turns
        // worth this distance. Left to itself the system turns fingers into
        // wheel messages too, but they go several times as far as in a
        // browser.
        let held = keys::modifiers();
        let held = usize::from(held.shift) * MK_SHIFT.0 as usize
            + usize::from(held.control) * MK_CONTROL.0 as usize;
        let owed = self.owed.get();
        let turn = |message, by: f32| {
            let whole = by.round();
            if whole != 0.0 {
                let w = WPARAM(usize::from(whole as i16 as u16) << 16 | held);
                page::pointer(page, message, w, at);
            }
            by - whole
        };
        let turns = |across, by: f32| by / self.notch(across).max(1.0) * WHEEL_DELTA as f32;
        self.owed.set(point(
            turn(WM_MOUSEHWHEEL, owed.x - turns(true, by.x)),
            turn(WM_MOUSEWHEEL, owed.y + turns(false, by.y)),
        ));
    }

    fn point_with(&self, cursor: Cursor) {
        if self.inside.get() {
            self.shape(cursor);
        }
    }

    fn shape(&self, cursor: Cursor) {
        let mut at = POINT::default();
        // SAFETY: the system's own pointers, which are never let go of.
        unsafe {
            let _ = GetCursorPos(&mut at);
            let page = self.page_at(self.client(at)).and_then(page::cursor);
            let shape = page.or_else(|| {
                let name = match cursor {
                    Cursor::Arrow => IDC_ARROW,
                    Cursor::Hand => IDC_HAND,
                    Cursor::Text => IDC_IBEAM,
                    Cursor::Columns => IDC_SIZEWE,
                };
                LoadCursorW(None, name).ok()
            });
            SetCursor(shape);
        }
    }

    fn told_modifiers(&self, modifiers: Modifiers) {
        if self.modifiers.replace(modifiers) != modifiers {
            self.told(Input::Modifiers(modifiers));
        }
    }

    /// True when the key was dealt with.
    fn key(&self, message: u32, w: WPARAM, l: LPARAM) -> bool {
        self.told_modifiers(keys::modifiers());
        let code = w.0 as u16;
        let held = keys::modifiers();
        let field = matches!(self.keyboard.get(), Keyboard::Field(_));
        if field && self.texts.takes(w, l) {
            return true;
        }
        let typed = keys::typed(self.hwnd, message, w, l);
        if field && self.typed(&typed) {
            return true;
        }
        match (VIRTUAL_KEY(code), held.alt) {
            // An input method that is no text service has it.
            (VK_PROCESSKEY, _) => return true,
            (VK_F4, true) => return false,
            (VK_SPACE, true) => {
                let (w, l) = (WPARAM(SC_KEYMENU as usize), LPARAM(' ' as isize));
                // SAFETY: opens our own window's system menu.
                unsafe { DefWindowProcW(self.hwnd, WM_SYSCOMMAND, w, l) };
                return true;
            }
            _ => {}
        }
        let key = match VIRTUAL_KEY(code) {
            // What people press on a keyboard without the Menu key.
            VK_F10 if held.shift => Some(Key::Menu),
            _ => keys::key(code),
        };
        if let Some(key) = key {
            self.press_key(KeyPress {
                key,
                modifiers: held,
                repeat: l.0 & (1 << 30) != 0,
            });
        }
        true
    }

    pub fn press_key(&self, press: KeyPress) {
        self.back
            .set((press.key == Key::Tab).then_some(press.modifiers.shift));
        self.told(Input::Key(press));
        // Whatever it made the content want is seen to while that is known.
        self.look();
        self.back.set(None);
    }

    /// Whether these units typed anything.
    fn typed(&self, units: &[u16]) -> bool {
        if units.is_empty() {
            return false;
        }
        let (typed, half) = keys::words(self.half.take(), units);
        self.half.set(half);
        if let Some(field) = self.content.typing()
            && !typed.is_empty()
        {
            field.replace(None, &typed);
        }
        !typed.is_empty()
    }

    pub fn system_changed(&self) {
        // The app may go by a setting that no window is drawn by.
        app::wake();
        let look = Look::now();
        if self.look.replace(look) != look {
            look::menus_changed();
            self.dress();
            self.stands();
            self.redraw();
        }
    }
}

/// Where every message of the app's windows comes.
pub extern "system" fn procedure(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: the pointer is of a window the app keeps until the process ends.
    let window = unsafe {
        let at = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Inner;
        (!at.is_null()).then(|| {
            Rc::increment_strong_count(at);
            Rc::from_raw(at)
        })
    };
    let answer = window.and_then(|window| {
        let answer = window.message(message, w, l);
        if answer.is_some() {
            app::settle();
        }
        answer
    });
    // SAFETY: what is not for us goes to the system as it came.
    answer.unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, message, w, l) })
}

/// The keyboard came to the window, and what brought it has been seen to.
const CAME: u32 = WM_APP;
const DONE: Option<LRESULT> = Some(LRESULT(0));

impl Inner {
    /// None leaves it to the system.
    fn message(self: &Rc<Self>, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let framed = self.title_row.is_some();
        // One we draw, told of a message about the frame. Those of a title
        // bar of the system's are its own to press.
        let button = || caption::Button::of_hit(w.0 as u32).filter(|_| framed);
        match message {
            WM_NCCALCSIZE if framed && w.0 != 0 => {
                // SAFETY: what comes with this message.
                self.inside_of(unsafe { &mut (*(l.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0] });
                return DONE;
            }
            WM_NCHITTEST if framed => return Some(LRESULT(self.hit(unpacked(l)) as isize)),
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_PAINT => {
                // SAFETY: our own window: says it needs no painting.
                let _ = unsafe { ValidateRect(Some(self.hwnd), None) };
            }
            WM_GETMINMAXINFO => {
                let [x, y] = self.least();
                // SAFETY: what comes with this message.
                unsafe {
                    let about = &mut *(l.0 as *mut MINMAXINFO);
                    about.ptMinTrackSize = POINT { x, y };
                    if self.unseen {
                        // The system would keep it no larger than a display.
                        about.ptMaxTrackSize = POINT { x: 16000, y: 16000 };
                    }
                }
            }
            WM_SHOWWINDOW => {
                page::window_moved(self.hwnd, w.0 != 0);
                return None;
            }
            WM_MOVE => {
                // SAFETY: asks about our own window.
                let small = unsafe { IsIconic(self.hwnd) }.as_bool();
                page::window_moved(self.hwnd, !small);
                self.texts.moved();
            }
            WM_SIZE => {
                self.stands();
                // At once, so the picture grows with the window.
                self.draw();
            }
            WM_DPICHANGED => {
                // SAFETY: where the system would have the window, sent with it.
                unsafe {
                    let at = *(l.0 as *const RECT);
                    let (wide, tall) = (at.right - at.left, at.bottom - at.top);
                    let how = SWP_NOZORDER | SWP_NOACTIVATE;
                    let _ = SetWindowPos(self.hwnd, None, at.left, at.top, wide, tall, how);
                }
                self.stands();
            }
            // Its frame is to look like the front window's or not. Asking the
            // system at such a moment may still get the window before.
            WM_NCACTIVATE => {
                self.front.set(w.0 != 0);
                self.stands();
                app::settle();
                return None;
            }
            WM_SETFOCUS => {
                self.access.focused(true);
                self.texts.focused();
                // A press that brings the window to the front comes after
                // this, and may take the keyboard elsewhere.
                // SAFETY: a message to our own window.
                let _ = unsafe { PostMessageW(Some(self.hwnd), CAME, WPARAM(0), LPARAM(0)) };
            }
            CAME => {
                // SAFETY: asks who has the keyboard.
                let here = unsafe { GetFocus() } == self.hwnd;
                if let (true, Keyboard::Page(page)) = (here, self.keyboard.get()) {
                    page::take_keys(page, None);
                }
            }
            WM_KILLFOCUS => {
                self.access.focused(false);
                self.told_modifiers(Modifiers::default());
            }
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED => self.system_changed(),
            // The graphics device may have gone with either.
            WM_DISPLAYCHANGE | WM_POWERBROADCAST => {
                self.redraw();
                app::settle();
                return None;
            }
            WM_WTSSESSION_CHANGE => {
                match w.0 as u32 {
                    WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => {
                        self.locked.set(true);
                    }
                    WTS_SESSION_UNLOCK | WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => {
                        self.locked.set(false);
                    }
                    _ => {}
                }
                self.stands();
            }
            WM_CLOSE => {
                let window = Window(self.clone());
                window.hide();
                app::told_closed(&window);
            }
            WM_ENDSESSION if w.0 != 0 => {
                self.remember();
                app::told_quitting();
            }
            WM_SYSCOMMAND if w.0 as u32 & 0xFFF0 == SC_KEYMENU && l.0 == 0 => {
                // Alt or F10 alone would go to a menu bar, and there is none.
            }

            WM_MOUSEMOVE => {
                self.watch_leaving(false);
                self.moved(message, w, self.point_of(l));
            }
            WM_NCMOUSEMOVE => {
                self.watch_leaving(true);
                self.moved(message, w, self.client(unpacked(l)));
                // The system offers its layouts from here over the middle
                // button. It would name the others in a look from twenty
                // years ago.
                use caption::Button::{Close, Minimize};
                if !matches!(button(), Some(Minimize | Close)) {
                    app::settle();
                    return None;
                }
            }
            WM_NCRBUTTONUP if framed && w.0 as u32 == HTCAPTION => {
                menu::window(self.hwnd, unpacked(l));
            }
            WM_GETTITLEBARINFOEX if framed => {
                // SAFETY: the message as it came, with the room it came with.
                unsafe {
                    DefWindowProcW(self.hwnd, message, w, l);
                    self.title_bar(&mut *(l.0 as *mut TITLEBARINFOEX));
                }
                return Some(LRESULT(1));
            }
            WM_MOUSELEAVE | WM_NCMOUSELEAVE => {
                let frame = message == WM_NCMOUSELEAVE;
                let [this, other] = match frame {
                    true => [&self.inside_frame, &self.inside],
                    false => [&self.inside, &self.inside_frame],
                };
                this.set(false);
                if self.held.get() == 0 && !other.get() {
                    self.buttons.set(Buttons::default());
                    self.told(Input::Left);
                }
                page::pointer_over(None);
            }
            WM_NCLBUTTONDOWN => {
                if let Some(button) = button() {
                    // SAFETY: our own window: the release comes here wherever
                    // the pointer is by then.
                    unsafe { SetCapture(self.hwnd) };
                    self.buttons.set(Buttons {
                        over: Some(button),
                        held: Some(button),
                    });
                } else if w.0 as u32 == HTCAPTION && framed {
                    // The content hears of it first, as of any press, and
                    // asks for the window to be dragged.
                    let at = self.client(unpacked(l));
                    self.press(message, w, Button::Main, true, at);
                } else {
                    return None;
                }
            }
            WM_NCLBUTTONDBLCLK if button().is_some() => {
                return self.message(WM_NCLBUTTONDOWN, w, l);
            }
            WM_LBUTTONUP if self.buttons.get().held.is_some() => {
                self.over_buttons(self.point_of(l));
                let Buttons { over, held } = self.buttons.replace(Buttons::default());
                // SAFETY: our own window.
                unsafe {
                    let _ = ReleaseCapture();
                    if let Some(button) = held.filter(|held| over == Some(*held)) {
                        let command = WPARAM(button.command(self.maximized()) as usize);
                        let _ = PostMessageW(Some(self.hwnd), WM_SYSCOMMAND, command, l);
                    }
                }
            }
            WM_CAPTURECHANGED => {
                if l.0 != self.hwnd.0 as isize && self.held.get() != 0 {
                    self.let_go();
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN
            | WM_MBUTTONUP | WM_XBUTTONDOWN | WM_XBUTTONUP => {
                let (button, down) = pressed(message, w)?;
                self.press(message, w, button, down, self.point_of(l));
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => self.wheel(message, w, l),
            WM_SETCURSOR if l.0 as u16 == HTCLIENT as u16 => {
                self.shape(self.content.wants().cursor);
                return Some(LRESULT(1));
            }

            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if !self.key(message, w, l) {
                    return None;
                }
            }
            WM_KEYUP | WM_SYSKEYUP => {
                self.told_modifiers(keys::modifiers());
                if matches!(self.keyboard.get(), Keyboard::Field(_)) {
                    self.texts.takes_up(w, l);
                }
            }
            WM_CHAR => {
                // From another program, with no key pressed.
                if matches!(self.keyboard.get(), Keyboard::Field(_)) {
                    self.typed(&[w.0 as u16]);
                }
            }

            ASKED => {
                for request in self.access.asked() {
                    self.told(Input::Access(request));
                }
            }
            WM_GETOBJECT => return self.access.answer(w, l, &*self.content),
            _ => return self.pad.borrow().as_ref()?.message(message, w),
        }
        DONE
    }

    fn point_of(&self, l: LPARAM) -> Point {
        let at = unpacked(l);
        point(at.x as f32, at.y as f32)
    }
}

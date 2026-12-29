//! The view: what Android tells it, and what its content wants of Android.
//! `Native` in Kotlin names each call.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use accesskit_android::{Adapter, PlatformAction, QueuedEvents};
use gui::geom::{Round, point};
use gui::paint::{Data, Font, Frame, Layer, Paint, Pixels, What, new_id};
use gui::window::accesskit::{
    Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, Node, NodeId, Role,
    Toggled, TreeId, TreeUpdate,
};
use gui::window::{
    Around, Ask, Bounce, Clip, Content, Fingers, Input, Keyboard, MenuItem, MenuOf, Phone,
    ScrollBars, Time, Touch, Touching, Under, Window, for_fingers, page_name,
};
use jni::objects::{JClass, JFloatArray, JIntArray, JLongArray, JObject, JString, JValue, WeakRef};
use jni::sys::{jboolean, jfloat, jint, jlong};
use jni::{JNIEnv, JavaVM};

use crate::installed::path_of;
use crate::pack::{Packed, pack};
use crate::still;

/// The time now, on the clock every content is told the time by. A touch and
/// a frame are told by the same one.
pub fn now() -> Time {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
    Time::new(now.tv_sec as u64, now.tv_nsec as u32)
}

thread_local! {
    static HALVES: Cell<bool> = const { Cell::new(false) };
}

/// Whether the person has the time written as "3:04 PM" rather than "15:04".
pub fn halves() -> bool {
    HALVES.get()
}

thread_local! {
    /// Every view there is, by its number.
    static VIEWS: RefCell<HashMap<u64, Weak<View>>> = RefCell::default();
}

pub struct View {
    /// What Kotlin knows it by. A call that comes once the view is gone finds
    /// nothing under it.
    pub number: u64,
    content: Rc<dyn Content>,
    /// Its `PageView`, once there is one.
    host: OnceCell<(JavaVM, WeakRef)>,
    around: Cell<Option<Around>>,
    shown: RefCell<Option<Rc<Frame>>>,
    packed: RefCell<Packed>,
    access: RefCell<Adapter>,
    /// What TalkBack was last told of that has more to say than AccessKit does.
    more: RefCell<HashMap<NodeId, Node>>,
}

/// What the content asks of the view it is in.
struct Asks(Weak<View>);

impl Window for Asks {
    fn ask(&self, ask: Ask) {
        let Some(view) = self.0.upgrade() else {
            return;
        };
        match ask {
            Ask::Copy(clip) => {
                if let Some(text) = clip.text {
                    view.host(|env, host| {
                        let text = env.new_string(text)?;
                        env.call_method(host, "copy", "(Ljava/lang/String;)V", &[(&text).into()])?;
                        Ok(())
                    });
                }
            }
            Ask::Menu { items, at, of } => view.host(|env, host| {
                let of = of.unwrap_or(gui::geom::rect(at.x, at.y, 1.0, 1.0));
                let menu = MenuOf {
                    items,
                    of: of.into(),
                };
                let menu = menu_in_kotlin(env, &menu)?;
                let menu = JValue::from(&menu);
                env.call_method(host, "opens", "(Lsh/amux/drawn/PageMenu;)V", &[menu])?;
                Ok(())
            }),
            Ask::Paste => {
                let mut text = None;
                view.host(|env, host| {
                    let said = env.call_method(host, "pasted", "()Ljava/lang/String;", &[])?;
                    let said = JString::from(said.l()?);
                    if !said.is_null() {
                        text = Some(env.get_string(&said)?.into());
                    }
                    Ok(())
                });
                view.tell(Input::Pasted(Clip {
                    text,
                    ..Clip::default()
                }));
            }
            Ask::CanPaste => {
                let mut can = false;
                view.host(|env, host| {
                    can = env.call_method(host, "canPaste", "()Z", &[])?.z()?;
                    Ok(())
                });
                view.tell(Input::CanPaste(can));
            }
            // Only a window is dragged.
            Ask::DragWindow => {}
        }
    }
}

impl View {
    pub fn new(content: Rc<dyn Content>) -> Rc<Self> {
        let number = new_id();
        let view = Rc::new(Self {
            number,
            content,
            host: OnceCell::new(),
            around: Cell::new(None),
            shown: RefCell::default(),
            packed: RefCell::default(),
            access: RefCell::default(),
            more: RefCell::default(),
        });
        VIEWS.with_borrow_mut(|views| views.insert(number, Rc::downgrade(&view)));
        view
    }

    /// What the content's asks go to, for as long as the view is there.
    pub fn window(this: &Rc<Self>) -> Rc<dyn Window> {
        Rc::new(Asks(Rc::downgrade(this)))
    }

    /// Has the content's news be seen, where they came from elsewhere than
    /// the view.
    pub fn look(&self) {
        self.host(|env, host| {
            env.call_method(host, "follow", "()V", &[])?;
            Ok(())
        });
    }

    /// Calls its `PageView`, if there is one still.
    fn host(&self, tell: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<()>) {
        let Some((vm, host)) = self.host.get() else {
            return;
        };
        let mut env = vm.get_env().expect("the main thread is Java's");
        // Called from the looper there is no call of Java's whose end would
        // let go of what is made here.
        let told = env.with_local_frame(16, |env| match host.upgrade_local(env)? {
            Some(host) => tell(env, &host),
            None => Ok(()),
        });
        if let Err(why) = told {
            // Whatever Kotlin threw goes on up from here.
            if !matches!(why, jni::errors::Error::JavaException) {
                panic!("PageView: {why}");
            }
        }
    }

    fn tell(&self, input: Input) {
        self.content.input(input, now());
    }

    /// The page for TalkBack, but for the row past each edge: a finger would
    /// find it under the bars. TalkBack scrolls to it.
    fn told(&self) -> TreeUpdate {
        let mut told = self.content.access();
        let around = self.around.get();
        for_fingers(
            &mut told,
            Fingers::Android,
            around.map_or(1.0, |it| it.scale),
        );
        let tall = around.map_or(f64::MAX, |it| it.height.into());
        for (_, node) in &mut told.nodes {
            let at = node.bounds();
            let away = at.is_some_and(|at| at.y1 <= 0.0 || at.y0 >= tall);
            if away {
                node.set_hidden();
            } else if node.role() == Role::WebView {
                // The app's own view in it speaks for itself.
                node.set_role(Role::Group);
            }
        }
        let more = told.nodes.iter().filter(|(_, node)| {
            node.is_expanded().is_some()
                || node.role() == Role::Heading
                || node.description().is_some()
                || node.author_id().is_some()
                || !node.custom_actions().is_empty()
        });
        self.more.replace(more.cloned().collect());
        told
    }

    /// Which node TalkBack means by a number.
    fn meant(&self, env: &mut JNIEnv, id: jint) -> Option<NodeId> {
        let click = PlatformAction::from_java(env, CLICK, &JObject::null())?;
        let mut asked = Asked(None);
        let mut access = self.access.borrow_mut();
        access.perform_action(&mut asked, id, &click);
        asked.0
    }

    /// AccessKit does not say on Android whether something is open or a
    /// heading, why it is off, nor what actions there are. TalkBack says
    /// "collapsed" of what can be expanded.
    fn tell_more(
        &self,
        env: &mut JNIEnv,
        host: &JObject,
        id: jint,
        info: &JObject,
    ) -> jni::errors::Result<()> {
        if info.is_null() {
            return Ok(());
        }
        if id == HOST {
            return self.tell_of_views(env, host, info, None);
        }
        let node = self.meant(env, id);
        let more = self.more.borrow();
        let Some(node) = node.and_then(|node| more.get(&node)) else {
            return Ok(());
        };
        if let Some(place) = node.author_id() {
            self.tell_of_views(env, host, info, Some(place))?;
        }
        if let Some(open) = node.is_expanded() {
            let does = if open { COLLAPSE } else { EXPAND };
            env.call_method(info, "addAction", "(I)V", &[does.into()])?;
        }
        if node.role() == Role::Heading {
            env.call_method(info, "setHeading", "(Z)V", &[true.into()])?;
        }
        if let Some(why) = node.description() {
            // It is said in place of whether a switch is on.
            let why = match node.toggled() {
                Some(Toggled::True) => format!("On, {why}"),
                Some(_) => format!("Off, {why}"),
                None => why.to_owned(),
            };
            let why = env.new_string(why)?;
            let kind = "(Ljava/lang/CharSequence;)V";
            env.call_method(info, "setStateDescription", kind, &[(&why).into()])?;
        }
        for action in node.custom_actions() {
            let name = env.new_string(&action.description)?;
            let number = own(action.id);
            let with = [number.into(), (&name).into()];
            let action = env.new_object(ACTION, "(ILjava/lang/CharSequence;)V", &with)?;
            let kind = format!("(L{ACTION};)V");
            env.call_method(info, "addAction", kind, &[(&action).into()])?;
        }
        Ok(())
    }

    /// Lists the app's own view in this place of the page, so that it is read
    /// where it stands; with no place, those that the page does not tell of.
    fn tell_of_views(
        &self,
        env: &mut JNIEnv,
        host: &JObject,
        info: &JObject,
        place: Option<&str>,
    ) -> jni::errors::Result<()> {
        let more = self.more.borrow();
        let told: Vec<&str> = more.values().filter_map(|node| node.author_id()).collect();
        let shown = self.shown.borrow();
        for layer in shown.iter().flat_map(|frame| &frame.layers) {
            let Layer::Page(page) = layer else { continue };
            let name = page_name(page.page);
            let here = match place {
                Some(place) => place == name,
                None => !told.contains(&&*name),
            };
            if !here {
                continue;
            }
            let number = [JValue::from(page.page as i64)];
            let view = env.call_method(host, "hosted", "(J)Landroid/view/View;", &number)?;
            let view = view.l()?;
            if !view.is_null() {
                let kind = "(Landroid/view/View;)V";
                env.call_method(info, "addChild", kind, &[(&view).into()])?;
            }
        }
        Ok(())
    }

    /// Everything the frame last shown paints.
    fn painted<T>(&self, mut find: impl FnMut(&Paint) -> Option<T>) -> Option<T> {
        let shown = self.shown.borrow();
        let frame = shown.as_ref()?;
        let paints = frame.layers.iter().filter_map(|layer| match layer {
            Layer::Paint(paints) => Some(paints),
            Layer::Page(_) => None,
        });
        let breaths = frame.breaths.iter().map(|it| &it.paint);
        paints.flatten().chain(breaths).find_map(&mut find)
    }

    fn font(&self, id: jlong) -> Option<Arc<Font>> {
        self.painted(|paint| match &paint.what {
            What::Text(text) if text.font.id == id as u64 => Some(text.font.clone()),
            _ => None,
        })
    }

    fn pixels(&self, id: jlong) -> Option<Arc<Pixels>> {
        self.painted(|paint| match &paint.what {
            What::Picture(it) if it.pixels.id == id as u64 => Some(it.pixels.clone()),
            _ => None,
        })
    }
}

struct First<'a>(&'a View);

impl ActivationHandler for First<'_> {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(self.0.told())
    }
}

struct Acts<'a>(&'a View);

impl ActionHandler for Acts<'_> {
    fn do_action(&mut self, request: ActionRequest) {
        self.0.tell(Input::Access(request));
    }
}

/// Hears what an action is asked of, and does nothing.
struct Asked(Option<NodeId>);

impl ActionHandler for Asked {
    fn do_action(&mut self, request: ActionRequest) {
        self.0 = Some(request.target_node);
    }
}

const ACTION: &str = "android/view/accessibility/AccessibilityNodeInfo$AccessibilityAction";
/// `AccessibilityNodeProvider.HOST_VIEW_ID`: the `PageView` itself.
const HOST: jint = -1;
/// `AccessibilityNodeInfo`'s `ACTION_CLICK`, `ACTION_EXPAND` and
/// `ACTION_COLLAPSE`.
const CLICK: jint = 1 << 4;
const EXPAND: jint = 1 << 18;
const COLLAPSE: jint = 1 << 19;
/// The numbers of our own actions start here: Android keeps those without any
/// of the topmost eight bits for itself, and those of its own resources.
const OWN: jint = 0x7E00_0000;

/// An action's number as Android has it. A page may number its own by what
/// they do, so any number has to fit under ours.
fn own(id: i32) -> jint {
    OWN | (id & 0x00FF_FFFF)
}

fn menu_in_kotlin<'a>(env: &mut JNIEnv<'a>, menu: &MenuOf) -> jni::errors::Result<JObject<'a>> {
    let Round { rect, radii } = menu.of;
    let round = radii.into_iter().fold(0.0, f32::max);
    let places = [rect.x, rect.y, rect.right(), rect.bottom(), round].map(JValue::from);
    let made = env.new_object("sh/amux/drawn/PageMenu", "(FFFFF)V", &places)?;
    add_items(env, &made, &menu.items)?;
    Ok(made)
}

fn add_items(env: &mut JNIEnv, menu: &JObject, items: &[MenuItem]) -> jni::errors::Result<()> {
    for item in items {
        env.with_local_frame(8, |env| match item {
            MenuItem::Line => env.call_method(menu, "line", "()V", &[]).map(|_| ()),
            MenuItem::Title(said) => {
                let said = env.new_string(said)?;
                let of = "(Ljava/lang/String;)V";
                env.call_method(menu, "title", of, &[(&said).into()])
                    .map(|_| ())
            }
            MenuItem::Under { name, items } => {
                let name = env.new_string(name)?;
                let of = "(Ljava/lang/String;)Lsh/amux/drawn/PageMenu;";
                let under = env.call_method(menu, "under", of, &[(&name).into()])?;
                add_items(env, &under.l()?, items)
            }
            MenuItem::Item {
                number,
                name,
                off,
                ticked,
                more,
                warns,
                ..
            } => {
                let name = env.new_string(name)?;
                let under = off.as_ref().filter(|why| !why.is_empty()).or(more.as_ref());
                let under = match under {
                    Some(said) => env.new_string(said)?.into(),
                    None => JObject::null(),
                };
                let of = "(ILjava/lang/String;Ljava/lang/String;ZZZ)V";
                let number = JValue::from(*number as jint);
                let (off, ticked, warns) = (off.is_some(), *ticked, *warns);
                let how = [off, ticked, warns].map(JValue::from);
                let [off, ticked, warns] = how;
                let with = [number, (&name).into(), (&under).into(), off, ticked, warns];
                env.call_method(menu, "item", of, &with).map(|_| ())
            }
        })?;
    }
    Ok(())
}

impl Drop for View {
    fn drop(&mut self) {
        // The thread may be at its end.
        let _ = VIEWS.try_with(|views| views.borrow_mut().remove(&self.number));
    }
}

fn view(number: jlong) -> Option<Rc<View>> {
    VIEWS.with_borrow(|views| views.get(&(number as u64))?.upgrade())
}

fn raise(events: Option<QueuedEvents>, env: &mut JNIEnv, host: &JObject) -> jboolean {
    let some = events.is_some();
    if let Some(events) = events {
        events.raise(env, host);
    }
    some.into()
}

/// Defines what Kotlin's `Native` calls, each with the view it is about, and
/// nothing for one that is gone.
macro_rules! native {
    ($($(#[$doc:meta])* fn $name:ident = $java:ident
        ($env:ident, $view:ident $(, $arg:ident: $of:ty)*) $(-> $out:ty)? $body:block)*) => {$(
        $(#[$doc])*
        #[unsafe(no_mangle)]
        extern "system" fn $java<'a>(
            #[allow(unused_mut, unused_variables)] mut $env: JNIEnv<'a>,
            _: JClass<'a>,
            page: jlong
            $(, $arg: $of)*
        ) $(-> $out)? {
            let Some($view) = view(page) else {
                return Default::default();
            };
            $body
        }
    )*};
}

native! {
    /// This is its `PageView`, from here on.
    fn attach = Java_sh_amux_drawn_Native_attach(env, view, host: JObject<'a>) {
        let vm = env.get_java_vm().expect("there is one");
        let host = env.new_weak_ref(host).ok().flatten().expect("a view");
        still::found(&mut env);
        let _ = view.host.set((vm, host));
    }

    /// How the view stands, in pixels: its size, how many of them a point is,
    /// what the bars cover at each side and the keyboard at the foot, and how
    /// large the person reads. Whether that is new.
    fn stand = Java_sh_amux_drawn_Native_stand(
        env, view, now: jlong, sizes: JFloatArray<'a>, dark: jboolean, contrast: jboolean,
        still: jboolean, halves: jboolean
    ) -> jboolean {
        let mut of = [0.0; 9];
        env.get_float_array_region(&sizes, 0, &mut of).expect("nine");
        let [width, height, scale, top, right, bottom, left, keyboard, text] = of;
        let on = |it: jboolean| it != 0;
        let around = Around {
            width: width as u32,
            height: height as u32,
            scale,
            buttons: [0.0; 2],
            dark: on(dark),
            more_contrast: on(contrast),
            reduced_motion: on(still),
            scroll_bars: ScrollBars::Overlay,
            bounce: Bounce::Long,
            active: true,
            command: false,
            phone: Phone {
                edges: [top, right, bottom, left],
                title: 0.0,
                above: 0.0,
                kept: 0.0,
                free: 0.0,
                keyboard,
                text,
                fingers: Fingers::Android,
            },
        };
        let same = HALVES.replace(on(halves)) == on(halves);
        if same && view.around.get() == Some(around) {
            return false.into();
        }
        view.around.set(Some(around));
        view.content.around(around, time(now));
        true.into()
    }

    /// The one finger that is the page's: 0 down, 1 moved, 2 up, 3 taken.
    fn touch = Java_sh_amux_drawn_Native_touch(
        env, view, x: jfloat, y: jfloat, when: jlong, how: jint
    ) {
        view.tell(Input::Touch(Touch {
            at: point(x, y),
            when: time(when),
            how: match how {
                0 => Touching::Down,
                1 => Touching::Moved,
                2 => Touching::Up,
                _ => Touching::Taken,
            },
        }));
    }

    fn chosen = Java_sh_amux_drawn_Native_chosen(env, view, number: jint) {
        view.tell(Input::Chosen(number as u32));
    }

    fn menu_closed = Java_sh_amux_drawn_Native_menuClosed(env, view) {
        view.tell(Input::MenuClosed);
    }

    /// How tall, in pixels, one of the app's views wants to be at the width
    /// it has.
    fn tall = Java_sh_amux_drawn_Native_tall(env, view, number: jlong, height: jfloat) {
        view.tell(Input::PageTall { page: number as u64, height });
    }

    /// One of the app's views took the keyboard, or let it go.
    fn has_keys = Java_sh_amux_drawn_Native_hasKeys(env, view, number: jlong, has: jboolean) {
        let page = number as u64;
        view.tell(match has {
            0 => Input::PageLostKeys(page),
            _ => Input::PageHasKeys(page),
        });
    }

    /// When the next frame is wanted, or -1; which of the app's views has the
    /// keyboard, if `has`; how many ticks were to be felt so far; whether
    /// there is a menu beside selected words, more above the page's top, and
    /// anything in `grips`; and how often there has been something to
    /// announce.
    fn wants = Java_sh_amux_drawn_Native_wants(env, view, into: JLongArray<'a>) {
        let wants = view.content.wants();
        let frame = wants.frame.map_or(-1, |it| it.as_nanos() as jlong);
        let (has, keys) = match wants.keyboard {
            Keyboard::Page(number) => (1, number as jlong),
            _ => (0, 0),
        };
        let over = jlong::from(wants.over_words.is_some());
        let scrolled = wants.scrolled.into();
        let grips = jlong::from(!wants.grips.is_empty());
        let said = wants.announced.0.into();
        let all = [frame, has, keys, wants.ticks.into(), over, scrolled, grips, said];
        env.set_long_array_region(&into, 0, &all).expect("eight");
    }

    /// What there was last to announce.
    fn announcement = Java_sh_amux_drawn_Native_announcement(env, view) -> JString<'a> {
        let words = view.content.wants().announced.1;
        env.new_string(&*words).expect("room")
    }

    /// Where a finger at the edge of the screen is the page's: the sides of
    /// each such place, one place after another.
    fn grips = Java_sh_amux_drawn_Native_grips(env, view) -> JIntArray<'a> {
        let grips = view.content.wants().grips;
        let sides = grips.iter().flat_map(|it| [it.x, it.y, it.right(), it.bottom()]);
        let sides: Vec<_> = sides.map(|it| it.round() as jint).collect();
        let into = env.new_int_array(sides.len() as jint).expect("room");
        env.set_int_array_region(&into, 0, &sides).expect("as long");
        into
    }

    /// How tall all of it would be at the width it has.
    fn whole = Java_sh_amux_drawn_Native_whole(env, view) -> jfloat {
        view.content.tall()
    }

    /// The menu beside the words that are selected, if there is to be one.
    fn over_words = Java_sh_amux_drawn_Native_overWords(env, view) -> JObject<'a> {
        let menu = view.content.wants().over_words;
        let menu = menu.and_then(|menu| menu_in_kotlin(&mut env, &menu).ok());
        menu.unwrap_or(JObject::null())
    }

    /// The menu of what a finger is held on here.
    fn held = Java_sh_amux_drawn_Native_held(env, view, x: jfloat, y: jfloat) -> JObject<'a> {
        let menu = view.content.menu(point(x, y));
        let menu = menu.and_then(|menu| menu_in_kotlin(&mut env, &menu).ok());
        menu.unwrap_or(JObject::null())
    }

    /// Whether one of the app's views is what is seen here.
    fn is_view = Java_sh_amux_drawn_Native_isView(env, view, x: jfloat, y: jfloat) -> jboolean {
        matches!(view.content.under(point(x, y)), Under::Page(_)).into()
    }

    /// The frame for this moment, for `Painter`; nothing where it is the one
    /// that was last asked for.
    fn frame = Java_sh_amux_drawn_Native_frame(env, view, now: jlong) -> JIntArray<'a> {
        if view.around.get().is_none() {
            return JObject::null().into();
        }
        let frame = view.content.frame(time(now));
        let shown = view.shown.replace(Some(frame.clone()));
        if shown.is_some_and(|it| Rc::ptr_eq(&it, &frame)) {
            return JObject::null().into();
        }
        let packed = pack(&frame);
        let steps = env.new_int_array(packed.steps.len() as jint).expect("room");
        env.set_int_array_region(&steps, 0, &packed.steps).expect("as long");
        view.packed.replace(packed);
        steps
    }

    /// Where that frame's glyphs are.
    fn places = Java_sh_amux_drawn_Native_places(env, view) -> JFloatArray<'a> {
        let places = view.packed.take().places;
        let into = env.new_float_array(places.len() as jint).expect("room");
        env.set_float_array_region(&into, 0, &places).expect("as long");
        into
    }

    /// The file a font of the frame's is in, where the system has it.
    fn font_path = Java_sh_amux_drawn_Native_fontPath(env, view, id: jlong) -> JString<'a> {
        let path = view.font(id).and_then(|font| path_of((*font.file).as_ref()));
        let path = path.and_then(|path| env.new_string(path).ok());
        path.unwrap_or_else(|| JObject::null().into())
    }

    /// The bytes of one that came with the app.
    fn font_bytes = Java_sh_amux_drawn_Native_fontBytes(env, view, id: jlong) -> JObject<'a> {
        let Some(font) = view.font(id) else {
            return JObject::null();
        };
        let bytes: &[u8] = (*font.file).as_ref();
        let (at, long) = (bytes.as_ptr().cast_mut(), bytes.len());
        // The system reads them for as long as it likes. The app has a few,
        // each part of the program.
        std::mem::forget(font.file.clone());
        let bytes = unsafe { env.new_direct_byte_buffer(at, long) };
        bytes.expect("it is not empty").into()
    }

    /// Where a font stands on its file's axes, as Android writes it, after
    /// which face it is and how far it leans.
    fn font_ways = Java_sh_amux_drawn_Native_fontWays(env, view, id: jlong) -> JString<'a> {
        let Some(font) = view.font(id) else {
            return JObject::null().into();
        };
        let axes = font.axes.iter().map(|(tag, to)| {
            format!("'{}' {to}", String::from_utf8_lossy(tag))
        });
        let axes: Vec<_> = axes.collect();
        let ways = format!("{};{};{}", font.face, font.lean, axes.join(","));
        env.new_string(ways).expect("room")
    }

    /// A picture's width and height, and whether it is a mask.
    fn pixels_size = Java_sh_amux_drawn_Native_pixelsSize(
        env, view, id: jlong, into: JIntArray<'a>
    ) {
        if let Some(pixels) = view.pixels(id) {
            let mask = matches!(pixels.data, Data::Mask(_)).into();
            let all = [pixels.width as jint, pixels.height as jint, mask];
            env.set_int_array_region(&into, 0, &all).expect("three");
        }
    }

    /// Its pixels, there only until the next frame.
    fn pixels = Java_sh_amux_drawn_Native_pixels(env, view, id: jlong) -> JObject<'a> {
        let Some(pixels) = view.pixels(id) else {
            return JObject::null();
        };
        let (Data::Mask(bytes) | Data::Colour(bytes)) = &pixels.data;
        let (at, long) = (bytes.as_ptr().cast_mut(), bytes.len());
        let bytes = unsafe { env.new_direct_byte_buffer(at, long) };
        bytes.expect("it is not empty").into()
    }

    // TalkBack.

    /// Tells it of the frame last shown, if it listens.
    fn access_shown = Java_sh_amux_drawn_Native_accessShown(env, view, host: JObject<'a>) {
        let events = {
            let mut access = view.access.borrow_mut();
            access.update_if_active(|| view.told())
        };
        raise(events, &mut env, &host);
    }

    fn access_node = Java_sh_amux_drawn_Native_accessNode(
        env, view, host: JObject<'a>, id: jint
    ) -> JObject<'a> {
        let info = {
            let first = &mut First(&view);
            let mut access = view.access.borrow_mut();
            access.create_accessibility_node_info(first, &mut env, &host, id)
        };
        view.tell_more(&mut env, &host, id, &info).expect("Java has these");
        info
    }

    fn access_focus = Java_sh_amux_drawn_Native_accessFocus(
        env, view, host: JObject<'a>, of: jint
    ) -> JObject<'a> {
        let first = &mut First(&view);
        let mut access = view.access.borrow_mut();
        access.find_focus(first, &mut env, &host, of)
    }

    fn access_does = Java_sh_amux_drawn_Native_accessDoes(
        env, view, host: JObject<'a>, id: jint, action: jint, with: JObject<'a>
    ) -> jboolean {
        if action >= OWN {
            let Some(target_node) = view.meant(&mut env, id) else {
                return false.into();
            };
            let found = view.more.borrow().get(&target_node).and_then(|node| {
                let mut actions = node.custom_actions().iter();
                actions.find(|it| own(it.id) == action).map(|it| it.id)
            });
            let Some(id) = found else {
                return false.into();
            };
            view.tell(Input::Access(ActionRequest {
                action: Action::CustomAction,
                target_tree: TreeId::ROOT,
                target_node,
                data: Some(ActionData::CustomAction(id)),
            }));
            return true.into();
        }
        let action = match action {
            EXPAND | COLLAPSE => CLICK,
            action => action,
        };
        let Some(action) = PlatformAction::from_java(&mut env, action, &with) else {
            return false.into();
        };
        let events = {
            let mut access = view.access.borrow_mut();
            access.perform_action(&mut Acts(&view), id, &action)
        };
        raise(events, &mut env, &host)
    }

    fn access_hover = Java_sh_amux_drawn_Native_accessHover(
        env, view, host: JObject<'a>, action: jint, x: jfloat, y: jfloat
    ) -> jboolean {
        let events = {
            let first = &mut First(&view);
            let mut access = view.access.borrow_mut();
            access.on_hover_event(first, action, x, y)
        };
        raise(events, &mut env, &host)
    }
}

fn time(nanos: jlong) -> Time {
    Time::from_nanos(nanos as u64)
}

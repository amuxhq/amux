//! The phone app's pages, with plain stand-ins for what each system draws
//! around and over them: its bars, its keyboard, and the field one writes in.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use app_phone::{PhoneCore, PhonePlace, PhoneScreen, Tab};
use app_test::TestApp;
use app_world::World;
use gui::color::Shade;
use gui::el::{Align, El, Offer, by_hand, column, layers, mark, maybe, nothing, row, words};
use gui::geom::{Rect, rect, size};
use gui::paint::{Frame, Layer, PagePlace};
use gui::text::span;
use gui::turns::{App, Turns};
use gui::ui::{Theme, Ui};
use gui::window::{Around, Bounce, Content as _, Fingers, Input, Phone, ScrollBars, Time, Window};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use phone_ui::bar::{On, bar};
use phone_ui::{Do, Drawn, FromApp, Kept, Look, Now, System, WebNow, Written};
use ui_parts::shades::RAISED;
use ui_parts::{icons, middle};

use crate::play::{Shown, Shows};
use crate::{Args, Screen, signs};

const BAR: Shade = Shade::hex(0xFFFFFF, 0x0E0E0E);
const GROUND: Shade = Shade::hex(0xFFFFFF, 0x000000);
const KEYS: Shade = Shade::hex(0xD1D3D9, 0x2B2B2E);
const INK: Shade = ui_parts::shades::TEXT;
const QUIET: Shade = Shade::hex(0x85858E, 0x737373);

/// The phone app as the system sees it.
pub struct Handset<'a> {
    w: &'a mut World,
    app: &'a mut TestApp<PhoneCore>,
    look: Rc<Look>,
    halves: bool,
    drawn: Drawn,
    kept: Kept,
    unfolded: BTreeSet<String>,
    around: Around,
    /// The fields drawn so far, by the numbers of their places.
    fields: RefCell<HashMap<u64, Turns<Field>>>,
    /// How tall the page was told each is.
    told: RefCell<HashMap<u64, f32>>,
}

/// How a phone is around a page, in points: its size, its status bar, the
/// app's own bar under that, and what it keeps for itself at the foot.
struct Case {
    size: [f32; 2],
    status: f32,
    bar: f32,
    foot: f32,
    keyboard: f32,
}

fn case(system: System, screen: Screen) -> Case {
    let (size, status, bar, foot, keyboard) = match (system, screen) {
        (System::Iphone, Screen::Small) => ([375.0, 667.0], 20.0, 44.0, 0.0, 260.0),
        (System::Iphone, Screen::Usual) => ([402.0, 874.0], 62.0, 54.0, 34.0, 336.0),
        (System::Iphone, Screen::Large) => ([440.0, 956.0], 62.0, 54.0, 34.0, 346.0),
        (System::Android, Screen::Small) => ([360.0, 640.0], 24.0, 64.0, 24.0, 260.0),
        (System::Android, Screen::Usual) => ([412.0, 915.0], 24.0, 64.0, 24.0, 300.0),
        (System::Android, Screen::Large) => ([480.0, 1040.0], 24.0, 64.0, 24.0, 310.0),
    };
    Case {
        size,
        status,
        bar,
        foot,
        keyboard,
    }
}

pub fn show<'a>(
    args: &Args,
    w: &'a mut World,
    app: &'a mut TestApp<PhoneCore>,
) -> Result<Shown<Handset<'a>>, String> {
    let (system, fingers) = match args.android {
        true => (System::Android, Fingers::Android),
        false => (System::Iphone, Fingers::Apple),
    };
    let case = case(system, args.screen);
    let scale = args.scale.unwrap_or(3.0);
    let keyboard = if args.keyboard { case.keyboard } else { 0.0 };
    let around = Around {
        width: 0,
        height: 0,
        scale,
        buttons: [0.0; 2],
        dark: args.dark,
        more_contrast: false,
        reduced_motion: false,
        scroll_bars: ScrollBars::Overlay,
        bounce: Bounce::Long,
        active: true,
        command: false,
        phone: Phone {
            edges: [case.status + case.bar, 0.0, case.foot, 0.0].map(|it| it * scale),
            keyboard: keyboard * scale,
            text: args.text,
            fingers,
            ..Phone::NONE
        },
    };
    let mut handset = Handset {
        w,
        app,
        look: look(system, args.text),
        halves: args.halves,
        drawn: Drawn::default(),
        kept: Kept::default(),
        unfolded: BTreeSet::new(),
        around,
        fields: RefCell::default(),
        told: RefCell::default(),
    };
    handset.draw_all();
    if handset.page(&around).is_none() {
        let page = handset.app.screen().frame.stack.last();
        return Err(format!("this page is not drawn here yet: {page:?}"));
    }
    let mut shown = Shown::new(Turns::new(handset, phone_ui::theme()), around);
    let [width, height] = case.size;
    gui::steps::Player::resize(&mut shown, args.size.unwrap_or(size(width, height)));
    Ok(shown)
}

fn look(system: System, text: f32) -> Rc<Look> {
    Rc::new(match system {
        System::Iphone => Look::iphone(text),
        System::Android => Look::android(text),
    })
}

impl Handset<'_> {
    fn draw_all(&mut self) {
        let screen = self.app.screen();
        self.app.beside(|core| self.drawn.make_all(screen, core));
    }

    fn now(&self) -> Now {
        let now = Timestamp::from_millisecond(self.app.now()).expect("a story has a time");
        Now {
            at: now.to_zoned(TimeZone::UTC),
            halves: self.halves,
        }
    }

    /// What is on show. An iPhone slides a device's page over the list.
    fn place(&self, screen: &PhoneScreen) -> PhonePlace {
        let top = phone_ui::on_top(screen);
        let devices = screen.pages.devices.as_ref();
        let open = devices.and_then(|devices| devices.open.clone());
        let slides = self.look.system == System::Iphone && top == PhonePlace::Tab(Tab::Devices);
        open.filter(|_| slides).map_or(top, PhonePlace::Device)
    }

    fn page(&self, around: &Around) -> Option<(El<Do>, Vec<Written>)> {
        self.with(around, GROUND, |screen, app| {
            phone_ui::page(screen, &self.place(screen), app)
        })
    }

    /// What is in the sheet over the page, which keeps clear of the sheet's
    /// own head and of the screen's foot.
    fn sheet(&self, around: &Around) -> Option<(El<Do>, Vec<Written>)> {
        let mut around = *around;
        around.phone.edges[0] = 0.0;
        self.with(&around, RAISED, |screen, app| {
            let sheet = phone_ui::sheet_now(screen)?;
            phone_ui::page(screen, &PhonePlace::Sheet(sheet.id), app)
        })
    }

    /// A chat's overview, once it is open: until then the page is all there is
    /// to see of it.
    fn card(&self, around: &Around) -> Option<El<Do>> {
        self.with(around, RAISED, |screen, app| {
            let place = phone_ui::card_on_top(screen)?;
            let PhonePlace::Card(id) = &place else {
                return None;
            };
            let view = screen.chats.get(id)?.card.as_ref()?;
            let (what, _) = phone_ui::page(screen, &place, app).filter(|_| view.open)?;
            Some(card(what, app.look, around))
        })
    }

    fn with<T>(
        &self,
        around: &Around,
        ground: Shade,
        then: impl FnOnce(&PhoneScreen, &FromApp) -> T,
    ) -> T {
        let app = FromApp {
            around,
            ground,
            look: &self.look,
            now: &self.now(),
            drawn: &self.drawn,
            kept: &self.kept,
            searching: false,
            unfolded: &self.unfolded,
            attached: false,
            pinching: false,
            attaching: false,
            web: WebNow::default(),
        };
        then(self.app.screen(), &app)
    }

    /// The page's fields, of which none says where it stands.
    fn fields(&self) -> Vec<Written> {
        let shown = [self.page(&self.around), self.sheet(&self.around)];
        let shown = shown.into_iter().flatten();
        shown.flat_map(|(_, fields)| fields).collect()
    }

    /// What the system's bar has for a title.
    fn title(&self) -> String {
        let phone = On {
            look: &self.look,
            now: &self.now(),
            searching: false,
            web: phone_ui::WebNow::default(),
        };
        let screen = self.app.screen();
        let bar = bar(screen, &self.place(screen), &phone);
        [Some(bar.title), bar.under]
            .into_iter()
            .flatten()
            .filter(|said| !said.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

impl App for Handset<'_> {
    type Action = Do;
    type Effect = String;

    fn step(&mut self, action: Do) -> Vec<String> {
        println!("does {action:?}");
        let action = match action {
            Do::Core(action) => action,
            Do::EndSearch(Some(then)) => return self.step(*then),
            Do::Clear(field) => {
                self.app.write_over(&field, "");
                self.w.settle();
                self.draw_all();
                return Vec::new();
            }
            Do::Fold(name) => {
                if !self.unfolded.remove(&name) {
                    self.unfolded.insert(name);
                }
                return Vec::new();
            }
            action => return vec![format!("{action:?}")],
        };
        self.app.press_stale(action);
        self.w.settle();
        self.draw_all();
        let effects = self.app.effects();
        effects.iter().map(|effect| format!("{effect:?}")).collect()
    }

    fn screen(&self, around: &Around) -> El<Do> {
        let page = self.page(around);
        let page = maybe(page, |(page, _)| page);
        let card = maybe(self.card(around), |card| card);
        let sheet = maybe(self.sheet(around), |(what, _)| sheet(what, around));
        layers([page, card, self.bar(around), sheet, keyboard(around)])
    }

    fn carry_out(&mut self, effect: String, _: &dyn Window) {
        println!("asks its system: {effect}");
    }
}

impl Handset<'_> {
    /// The system's bar over the page, roughly.
    fn bar(&self, around: &Around) -> El<Do> {
        let [top, ..] = around.clear();
        let name = span(self.title(), self.look.body.sized(17.0).weight(600), INK);
        let name = words(name).lines(1);
        let back = |what: El<Do>| {
            let back = self.app.screen().frame.back.ready().cloned();
            let back = back.map_or(Offer::Hidden, |back| Offer::Ready(Do::Core(back)));
            what.name("Back").press(back)
        };
        match self.look.system {
            System::Iphone => {
                let round = |icon| {
                    middle(mark(icon, 20.0, INK))
                        .size(44.0, 44.0)
                        .round(22.0)
                        .fill(RAISED)
                        .border(0.5, QUIET.alpha(120, 120))
                };
                let bar = row([
                    back(round(icons::CHEVRON_LEFT)),
                    middle(name).grow(),
                    round(icons::ELLIPSIS),
                ]);
                let bar = bar.height(44.0).pad_xy(16.0, 0.0);
                let ground = GROUND;
                column([bar])
                    .pads([top - 54.0, 0.0, 10.0, 0.0])
                    .fade_down(ground, ground.alpha(0, 0))
                    .level(Align::Start)
            }
            System::Android => {
                let bar = row([
                    back(middle(mark(icons::ARROW_LEFT, 22.0, INK))),
                    name.grow(),
                    mark(icons::ELLIPSIS_VERTICAL, 22.0, INK),
                ]);
                let bar = bar.gap(20.0).height(64.0).pad_xy(18.0, 0.0);
                column([bar])
                    .pads([top - 64.0, 0.0, 0.0, 0.0])
                    .fill(BAR)
                    .level(Align::Start)
            }
        }
    }
}

/// How tall a sheet's own head is.
const HEAD: f32 = 24.0;

/// A sheet at the foot of the screen, as tall as what is in it, or as it can
/// be where that has no height of its own.
fn sheet(what: El<Do>, around: &Around) -> El<Do> {
    let [top, ..] = around.clear();
    let ground = RAISED;
    let handle = column([]).size(36.0, 5.0).round(2.5).fill(QUIET);
    let head = middle(handle).height(HEAD);
    let tall = around.height as f32 / around.scale - top;
    let sheet = column([head, what.grow_down()])
        .fill(ground)
        .rounds([26.0, 26.0, 0.0, 0.0]);
    let dim = column([]).fill(Shade::hex(0, 0).alpha(64, 115));
    by_hand([dim, sheet.clip()], move |room| {
        let height = room.height.unwrap_or(tall);
        let own = room.height_at(1, room.width);
        let sheet = if own > HEAD { own.min(tall) } else { tall };
        room.put(0, rect(0.0, 0.0, room.width, height));
        room.put(1, rect(0.0, height - sheet, room.width, sheet));
        height
    })
}

/// A card over the chat's foot, in from the side as far as it comes.
fn card(what: El<Do>, look: &Look, around: &Around) -> El<Do> {
    let [top, right, bottom, _] = around.clear();
    let what = what
        .border(look.hair, QUIET.alpha(80, 80))
        .round(22.0)
        .clip();
    let dim = column([]).fill(Shade::hex(0, 0).alpha(64, 115));
    let widest = if look.text >= 1.35 { 380.0 } else { 346.0 };
    by_hand([dim, what], move |room| {
        let height = room.height.unwrap_or_default();
        let wide = (room.width - 24.0).min(widest);
        let ends = height - bottom - 10.0;
        let tall = room.height_at(1, wide).min(ends - top - 8.0);
        room.put(0, rect(0.0, 0.0, room.width, height));
        room.put(
            1,
            rect(room.width - right - 12.0 - wide, ends - tall, wide, tall),
        );
        height
    })
}

fn keyboard(around: &Around) -> El<Do> {
    match around.phone.keyboard {
        0.0 => nothing(),
        tall => column([])
            .height(tall / around.scale)
            .fill(KEYS)
            .level(Align::End),
    }
}

impl Shows for Handset<'_> {
    fn passes(&mut self, ms: i64) {
        self.w.advance(ms);
    }

    fn reads_at(&mut self, text: f32) {
        self.look = look(self.look.system, text);
        self.around.phone.text = text;
    }

    /// The system draws the fields, where the page left them room, and says
    /// how tall each is there.
    fn frame(turns: &Turns<Self>, now: Time) -> Rc<Frame> {
        // Once to tell how tall they are, and once to draw them there.
        for _ in 0..2 {
            let frame = turns.frame(now);
            let tall = turns.look(|app, ui| app.measure(&frame, ui, now));
            if tall.is_empty() {
                break;
            }
            for (page, height) in tall {
                turns.input(Input::PageTall { page, height }, now);
            }
        }
        let mut frame = (*turns.frame(now)).clone();
        turns.look(|app, ui| {
            for layer in &mut frame.layers {
                if let Layer::Page(place) = layer {
                    *layer = app.field_at(place, ui.how_it_stands(), now);
                }
            }
        });
        Rc::new(frame)
    }

    fn writes(&mut self, to: Option<u64>, words: &str) -> bool {
        let mut fields = self.fields().into_iter();
        let field = fields.find(|field| to.is_none_or(|to| field.number == to));
        let Some(field) = field else {
            return false;
        };
        self.app.type_into(&field.field, words);
        self.w.settle();
        self.draw_all();
        true
    }
}

impl Handset<'_> {
    /// The fields that are not as tall as the page has them, and how tall
    /// they are, in pixels.
    fn measure(&self, frame: &Frame, ui: &Ui<Do>, now: Time) -> Vec<(u64, f32)> {
        let mut changed = Vec::new();
        for layer in &frame.layers {
            let Layer::Page(place) = layer else { continue };
            self.field_at(place, ui.how_it_stands(), now);
            let fields = self.fields.borrow();
            let Some(field) = fields.get(&place.page) else {
                continue;
            };
            let tall = field.look(|field, _| field.tall.get());
            if self.told.borrow_mut().insert(place.page, tall) != Some(tall) {
                changed.push((place.page, tall));
            }
        }
        changed
    }

    /// The field that has this place, drawn there.
    fn field_at(&self, place: &PagePlace, around: Around, now: Time) -> Layer {
        let all = self.fields();
        let first = all.first().is_some_and(|it| it.number == place.page);
        let shown = all.into_iter().find(|it| it.number == place.page);
        let Some(shown) = shown else {
            // A web page, or what types into a terminal.
            return Layer::Paint(Vec::new());
        };
        let mut fields = self.fields.borrow_mut();
        let turns = fields.entry(place.page).or_insert_with(|| {
            let turns = Turns::new(Field::default(), clear());
            turns.look(|_, ui| signs::from_system(ui));
            turns
        });
        turns.around(around, now);
        let look = self.look.clone();
        let keys = first && around.phone.keyboard > 0.0;
        let at = place.at;
        turns.raise(
            move |field| {
                let words = shown.given.words.text.replace('\u{FFFC}', "▢");
                field.written = !words.is_empty();
                field.said = match (field.written, shown.secret) {
                    (true, true) => "•".repeat(words.chars().count()),
                    (true, false) if shown.hides_keys => keys_as_dots(words),
                    (true, false) => words,
                    (false, _) => shown.hint,
                };
                field.code = matches!(shown.field, app_core::FieldId::SandboxText(_));
                field.keys = keys;
                field.at = at;
                field.look = Some(look);
                Vec::new()
            },
            now,
        );
        let frame = turns.frame(now);
        let paint = frame.layers.iter().filter_map(|layer| match layer {
            Layer::Paint(paint) => Some(paint.clone()),
            Layer::Page(_) => None,
        });
        let mut paint: Vec<_> = paint.flatten().collect();
        for one in &mut paint {
            // The system's view cuts what does not fit in it.
            one.clip = place.clip.both(place.at.into());
        }
        Layer::Paint(paint)
    }
}

/// `words` as before the person went anywhere in them.
fn keys_as_dots(mut words: String) -> String {
    for key in app_core::sandboxes::keys(&words).into_iter().rev() {
        let dots = "•".repeat(words[key.clone()].chars().count());
        words.replace_range(key, &dots);
    }
    words
}

/// A plain field, alone in a window of its own as large as the page's.
#[derive(Default)]
struct Field {
    said: String,
    written: bool,
    /// Its letters are all as wide.
    code: bool,
    /// It has the keyboard, and a caret.
    keys: bool,
    at: Rect,
    look: Option<Rc<Look>>,
    tall: Rc<Cell<f32>>,
}

impl App for Field {
    type Action = Do;
    type Effect = ();

    fn step(&mut self, _: Do) -> Vec<()> {
        Vec::new()
    }

    fn screen(&self, around: &Around) -> El<Do> {
        maybe(self.look.as_ref(), |look| {
            let ink = if self.written { INK } else { QUIET };
            let set = if self.code { look.mono } else { look.body };
            let said = words(span(self.said.clone(), set, ink));
            let caret = column([]).fill(ui_parts::shades::ACCENT).round(1.0);
            let (scale, tall, at) = (around.scale, self.tall.clone(), self.at);
            let (keys, written, line) = (self.keys, self.written, look.grown(20.0));
            by_hand([said, caret], move |room| {
                let width = at.width / scale;
                let height = room.height_at(0, width);
                tall.set(height * scale);
                room.put(0, rect(at.x / scale, at.y / scale, width, height));
                if keys {
                    let along = if written {
                        room.natural(0).min(width)
                    } else {
                        0.0
                    };
                    let y = (at.y / scale) + height - line;
                    room.put(1, rect(at.x / scale + along, y, 2.0, line));
                }
                at.bottom() / scale
            })
        })
    }

    fn carry_out(&mut self, (): (), _: &dyn Window) {}
}

fn clear() -> Theme<Do> {
    Theme {
        ground: Shade::hex(0, 0).alpha(0, 0),
        ..phone_ui::theme()
    }
}

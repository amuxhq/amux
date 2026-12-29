//! Pages of the phone drawn by our own toolkit, in views the app puts where
//! its own would be.
//!
//! A page draws from the core's screen as it is, so nothing of it is copied
//! for the native side; what the person does goes to the app, which sends it
//! as it does what its own pages say. All of it is for the main thread.

#[cfg(target_os = "android")]
mod android;
mod bar;
#[cfg(any(target_os = "ios", target_os = "android"))]
mod drawn;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(any(target_os = "ios", target_os = "android", test))]
mod newest;
#[cfg(any(target_os = "ios", target_os = "android", test))]
mod workers;

use std::sync::Arc;

#[cfg(target_os = "android")]
use android as system;
use app_core::FieldId;
use app_core::kit::{ChatId, Given, HostNews};
use app_phone::{PhoneIntent, PhonePlace, PhoneScreen};
pub use bar::{BarAct, BarButton, BarChanged, BarChoice, BarParent, BarPull, BarShows, DrawnBar};
#[cfg(target_os = "ios")]
use ios as system;

use crate::PhoneApp;

/// A field on a page, which the app draws where the page has room for it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DrawnField {
    /// The number of its place on the page.
    pub number: u64,
    pub field: FieldId,
    /// What is written in it.
    pub given: Given,
    /// What it says while nothing is written in it.
    pub hint: String,
    /// What a screen reader calls it.
    pub called: String,
    /// What is written is not shown.
    pub secret: bool,
    /// The keys in it are dots, but on the line the person is on.
    pub hides_keys: bool,
    /// It takes a number.
    pub number_wanted: bool,
}

/// Something of the app's that stands on a page beside its fields, by the
/// number of its place there.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum DrawnHosts {
    /// What has the keyboard for this view of a terminal, and gives the core
    /// what is typed. Nothing of it shows.
    Keys {
        number: u64,
        chat: ChatId,
        view: u64,
    },
    /// The web view of this page of a chat's.
    Web {
        number: u64,
        chat: ChatId,
        page: u64,
    },
}

/// How a page's web view stands.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct WebStands {
    /// What the page calls itself, where the bar over it says so.
    #[uniffi(default = None)]
    pub title: Option<String>,
    /// It can go to the page it was on before, and forward again.
    pub back: bool,
    pub forward: bool,
    /// How much of a load under way is done, to 1.
    pub loading: Option<f32>,
}

/// A sheet the app is to put up, with [`PhonePlace::Sheet`] in it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DrawnSheet {
    /// Another's is another sheet, which comes up as this one goes.
    pub id: u64,
    /// What pulling it down does, or going back; none where only what is on
    /// it answers it.
    pub shuts: Option<PhoneIntent>,
    /// It has no height of its own, and takes what there is.
    pub tall: bool,
}

impl DrawnSheet {
    /// The one there is to be over everything on the screen, if there is one.
    pub(crate) fn now(screen: &PhoneScreen) -> Option<Self> {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        return drawn::sheet(screen);
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let _ = screen;
            None
        }
    }
}

/// What a page has the app around it do. Called on the main thread.
#[uniffi::export(with_foreign)]
pub trait PageHost: Send + Sync {
    /// The person did something.
    fn does(&self, intent: PhoneIntent);
    /// Shows a page of the web in the person's browser.
    fn opens(&self, url: String);
    /// Asks the person which photos, or else which files, go with what they
    /// write in this field.
    fn picks(&self, photos: bool, field: FieldId);
    /// Puts up what the person picks photos or files from, beside
    /// [`DrawnPage::message_box`], and calls [`DrawnPage::attach_closed`] once it
    /// goes. Only an iPhone's page asks for it.
    fn attaches(&self, field: FieldId);
    /// Empties a field as the person would by hand: what they had written
    /// goes from it, and it says so to the core.
    fn clears(&self, field: FieldId);
    /// These are the fields the page has from now on.
    fn writes_in(&self, fields: Vec<DrawnField>);
    /// This is the bar over the page from now on. First told as the page is
    /// made.
    fn bar(&self, bar: DrawnBar);
    /// What is half written in the field is taken as it is: something is
    /// about to be done with its words.
    fn finishes_writing(&self);
    /// Freezes what is on screen and begins a report of it.
    fn reports(&self);
    /// Puts the keyboard away.
    fn leaves_field(&self);
    /// Has the page's web view go to the page it was on before, or forward
    /// again.
    fn turns_web(&self, forward: bool);
    /// Types what is on the clipboard where the page has the app's keyboard.
    fn pastes(&self);
    /// The core is to hear this of the page.
    fn hears(&self, news: HostNews);
}

/// A page, for as long as the app holds it.
#[derive(uniffi::Object)]
pub struct DrawnPage {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    held: system::OnMain<system::Held>,
}

/// Every page there is takes in the screen as it is now, which is not asked
/// for where there is none.
pub(crate) fn moved(screen: impl FnOnce() -> Option<Arc<PhoneScreen>>) {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    drawn::moved(screen);
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    let _ = screen;
}

impl DrawnPage {
    pub(crate) fn new(
        place: PhonePlace,
        screen: Arc<PhoneScreen>,
        app: &Arc<PhoneApp>,
        host: Arc<dyn PageHost>,
    ) -> Option<Self> {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        return system::Held::new(place, screen, app, host).map(|held| Self { held });
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let _ = (place, screen, app, host);
            None
        }
    }
}

/// A place on a page, in points.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct PageRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A bar that a page folds as it goes under it, in points.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct FoldingBar {
    /// Where its foot is while the page is at its beginning.
    pub foot: f64,
    /// How much of that folds away.
    pub title: f64,
    /// How much further down it comes when it is pulled, for a search field.
    pub above: f64,
}

// Views cross as the numbers their pointers are: UniFFI knows nothing of the
// system's objects.
#[uniffi::export]
impl DrawnPage {
    /// What the page holds and the app shows: on an iPhone its
    /// `UIScrollView`, on Android the number a `PageView` is made of.
    pub fn view(&self) -> u64 {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        return self.held.get_on_main(|it| it.pointer());
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        0
    }

    /// Whether it is on screen. One that is not takes in nothing new until it
    /// is again; the app keeps it so that it is as it was left.
    pub fn on_screen(&self, on: bool) {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        self.held.get_on_main(move |it| it.page.on_screen(on));
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let _ = on;
    }

    /// What of the app's is to stand on it beside its fields.
    pub fn hosts(&self) -> Option<DrawnHosts> {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        return self.held.get_on_main(|it| it.page.hosts());
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        None
    }

    /// How the web view on it stands now.
    pub fn web_stands(&self, now: WebStands) {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        self.held.get_on_main(move |it| it.page.web_stands(now));
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let _ = now;
    }

    /// Whether a keyboard of keys is connected.
    pub fn attached(&self, on: bool) {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        self.held.get_on_main(move |it| it.page.attached(on));
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let _ = on;
    }

    /// Whether two fingers set how large the code on it is.
    pub fn takes_pinch(&self) -> bool {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        return self.held.get_on_main(|it| it.page.takes_pinch());
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        false
    }

    /// Two fingers have the code `scale` times as large as it was when they
    /// came down, here and on every other page. Says how large that is, for
    /// the app to keep once they have lifted.
    pub fn pinched(&self, scale: f32, lifted: bool) -> f32 {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        return self
            .held
            .get_on_main(move |it| it.page.pinched(scale, lifted));
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let _ = lifted;
            scale
        }
    }

    /// How large fingers left the code, as the app has kept it.
    pub fn code_is(&self, size: f32) {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        self.held.get_on_main(move |_| drawn::code_is(size));
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let _ = size;
    }

    /// The screen as it froze for the report the page is of, as a picture's
    /// file.
    pub fn froze(&self, picture: Vec<u8>) {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        self.held.get_on_main(move |it| it.page.froze(picture));
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        let _ = picture;
    }

    /// The `UIView` that stands where the page has room for the field of this
    /// number, for the app to put its own in. The page places what is in it.
    pub fn field_place(&self, number: u64) -> u64 {
        #[cfg(target_os = "ios")]
        return self.held.get_on_main(|it| it.field_place(number));
        #[cfg(not(target_os = "ios"))]
        {
            let _ = number;
            0
        }
    }

    /// Where a chat's page has the edge its overview is pulled in by: on an
    /// iPhone the `UIView` that stands there, on Android the number its
    /// `PageView` has for the place. A view the app puts in it is laid out
    /// each time the page moves it.
    pub fn overview_place(&self) -> u64 {
        #[cfg(target_os = "ios")]
        return self.held.get_on_main(|it| it.overview_place());
        #[cfg(target_os = "android")]
        return phone_ui::OVERVIEW_TAB;
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        0
    }

    /// Has the page's scroll view stand at another offset than the page is at,
    /// for the bar to be measured as it is there, until this is told none.
    pub fn bar_tried(&self, offset: Option<f64>) {
        #[cfg(target_os = "ios")]
        self.held.get_on_main(move |it| it.bar_tried(offset));
        #[cfg(not(target_os = "ios"))]
        let _ = offset;
    }

    /// The bar over the page has these heights, or only the one it has.
    pub fn under_bar(&self, bar: Option<FoldingBar>) {
        #[cfg(target_os = "ios")]
        self.held.get_on_main(move |it| it.under_bar(bar));
        #[cfg(not(target_os = "ios"))]
        let _ = bar;
    }

    /// Where the box a message is written in stands, in points of the page.
    pub fn message_box(&self) -> Option<PageRect> {
        #[cfg(target_os = "ios")]
        return self.held.get_on_main(|it| it.message_box());
        #[cfg(not(target_os = "ios"))]
        None
    }

    /// What [`PageHost::attaches`] put up is going.
    pub fn attach_closed(&self) {
        #[cfg(target_os = "ios")]
        self.held.get_on_main(|it| it.page.attach_closed());
    }

    /// The page has no such field any more.
    pub fn field_gone(&self, number: u64) {
        #[cfg(target_os = "ios")]
        self.held.get_on_main(|it| it.field_gone(number));
        #[cfg(not(target_os = "ios"))]
        let _ = number;
    }

    /// How tall that view wants to be, in points, at the width it has.
    pub fn field_tall(&self, number: u64, height: f64) {
        #[cfg(target_os = "ios")]
        self.held.get_on_main(|it| it.field_tall(number, height));
        #[cfg(not(target_os = "ios"))]
        let _ = (number, height);
    }

    /// That view took the keyboard, or let it go.
    pub fn field_has_keyboard(&self, number: u64, has: bool) {
        #[cfg(target_os = "ios")]
        self.held
            .get_on_main(|it| it.field_has_keyboard(number, has));
        #[cfg(not(target_os = "ios"))]
        let _ = (number, has);
    }
}

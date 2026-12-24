//! Pages of the phone drawn by our own toolkit, in views the app puts where
//! its own would be.
//!
//! A page draws from the core's screen as it is, so nothing of it is copied
//! for the native side; what the person does goes to the app, which sends it
//! as it does what its own pages say. All of it is for the main thread.

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "ios", target_os = "android"))]
mod chat;
#[cfg(target_os = "ios")]
mod ios;

use std::sync::Arc;

#[cfg(target_os = "android")]
use android as system;
use app_core::FieldId;
use app_core::kit::{ChatId, Given};
use app_phone::{PhoneIntent, PhoneScreen};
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
    /// What is written is not shown.
    pub secret: bool,
    /// It takes a number.
    pub number_wanted: bool,
}

/// What a page has the app around it do. Called on the main thread.
#[uniffi::export(with_foreign)]
pub trait PageHost: Send + Sync {
    /// The person did something.
    fn does(&self, intent: PhoneIntent);
    /// Shows a page of the web in the person's browser.
    fn opens(&self, url: String);
    /// Asks the person which photos, or else which files, go with what they
    /// write.
    fn picks(&self, photos: bool);
    /// These are the fields the page has from now on.
    fn writes_in(&self, fields: Vec<DrawnField>);
    /// What is half written in the field is taken as it is: something is
    /// about to be done with its words.
    fn finishes_writing(&self);
    /// Puts the keyboard away.
    fn leaves_field(&self);
}

/// A page, for as long as the app holds it.
#[derive(uniffi::Object)]
pub struct DrawnPage {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    held: system::OnMain<system::Held>,
}

/// Every page there is takes in a newer screen.
pub(crate) fn moved(screen: &Arc<PhoneScreen>) {
    #[cfg(any(target_os = "ios", target_os = "android"))]
    chat::moved(screen);
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    let _ = screen;
}

impl DrawnPage {
    pub(crate) fn chat(
        chat: ChatId,
        screen: Arc<PhoneScreen>,
        app: &Arc<PhoneApp>,
        host: Arc<dyn PageHost>,
    ) -> Option<Self> {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        return system::Held::new(chat, screen, app, host).map(|held| Self { held });
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        {
            let _ = (chat, screen, app, host);
            None
        }
    }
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

    /// The number of the place the person writes the message in.
    pub fn field(&self) -> u64 {
        #[cfg(any(target_os = "ios", target_os = "android"))]
        return self.held.get_on_main(|it| it.page.field);
        #[cfg(not(any(target_os = "ios", target_os = "android")))]
        0
    }

    /// Has the `UIView` the person writes in stand where the page has room for
    /// it. The page holds it.
    pub fn has_field(&self, view: u64) {
        #[cfg(target_os = "ios")]
        self.held.get_on_main(|it| it.has_field(view));
        #[cfg(not(target_os = "ios"))]
        let _ = view;
    }

    /// How tall that view wants to be, in points, at the width it has.
    pub fn field_tall(&self, height: f64) {
        #[cfg(target_os = "ios")]
        self.held.get_on_main(|it| it.field_tall(height));
        #[cfg(not(target_os = "ios"))]
        let _ = height;
    }

    /// That view took the keyboard, or let it go.
    pub fn field_has_keyboard(&self, has: bool) {
        #[cfg(target_os = "ios")]
        self.held.get_on_main(|it| it.field_has_keyboard(has));
        #[cfg(not(target_os = "ios"))]
        let _ = has;
    }
}

use app_core::kit::{Effect, Offer};
use app_core::new_agent::NotMade;
use app_core::{FieldId, Gone, NativePages, ScreenMoved, SharedMoved, parts};

use crate::place::StackPage;
use crate::{PhoneIntent, SheetKind, Tab};

/// Something a person can do to get about. Disabled only where the gesture
/// must be taken and do nothing, as Back is under an account offer.
pub type PhoneOffer = Offer<PhoneIntent>;

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PhoneOfferView {
    Hidden,
    Disabled,
    Ready(PhoneIntent),
}

uniffi::custom_type!(PhoneOffer, PhoneOfferView, {
    remote,
    lower: |offer| match offer {
        Offer::Ready(go) => PhoneOfferView::Ready(go),
        Offer::Hidden => PhoneOfferView::Hidden,
        Offer::Disabled(()) => PhoneOfferView::Disabled,
    },
    try_lift: |view| Ok(match view {
        PhoneOfferView::Hidden => Offer::Hidden,
        PhoneOfferView::Disabled => Offer::Disabled(()),
        PhoneOfferView::Ready(go) => Offer::Ready(go),
    }),
});

parts! {
    /// Everything about the phone's screen that no other app has.
    #[derive(Default, uniffi::Record)]
    PhoneFrame by #[derive(uniffi::Enum)] PhonePart {
        tab: Tab(Tab),
        tabs: Tabs(Vec<PhoneTabView>),
        /// The pages of the tab on show, over its foot, the last on top.
        /// Each keeps its id while it is there, and a page that comes back
        /// is another.
        stack: Stack(Vec<StackPage>),
        /// What Back does now: puts away the sheet, leaves the page on top,
        /// or, where the phone has a Back of its own, steps back at the foot
        /// of a tab.
        back: Back(PhoneOffer),
        sheet: Sheet(Option<SheetView>),
        offers: Offers(PhoneOffers),
        /// How the message waiting in New Agent begins.
        waiting: Waiting(Option<String>),
        /// An agent that was not started, while the person was busy with
        /// something else.
        not_made: NotMade(Option<NotMade>),
        /// The agent whose pages closed because it is no longer there.
        gone: Gone(Option<GoneAgent>),
        /// The field that should have the keys, asked for once each time
        /// `ask` moves.
        keys: Keys(Option<KeysTo>),
        /// Whether the account offer in `pages.account` is up, over
        /// everything. It waits while a sheet is up or the person is in New
        /// Agent or Settings, and only its own buttons put it away.
        offer: AccountOffer(bool),
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PhoneTabView {
    pub tab: Tab,
    pub on: bool,
    pub select: PhoneOffer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SheetView {
    pub id: u64,
    pub kind: SheetKind,
    /// Its own way away: a swipe down, Cancel, a tap outside.
    pub put_away: PhoneOffer,
}

/// What the phone offers wherever the person is.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct PhoneOffers {
    pub new_agent: PhoneOffer,
    pub settings: PhoneOffer,
    pub accounts: PhoneOffer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GoneAgent {
    /// What it was called, where that was known.
    pub name: Option<String>,
    pub why: Gone,
    pub put_away: PhoneOffer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct KeysTo {
    pub field: FieldId,
    /// The page it is asked of: the same chat opened again is another.
    pub page: u64,
    pub ask: u64,
}

/// The screen when the app opens, its chats following on their own.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PhoneOpened {
    pub frame: PhoneFrame,
    pub pages: NativePages,
}

/// Everything the native app does to be level with the core: first its copy
/// of the screen, then what only the platform can do, in order.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct PhoneChanges {
    /// In the first alone, which starts the copy.
    pub opened: Option<PhoneOpened>,
    /// These and what moved in `shared` never speak of each other.
    pub frame: Vec<PhonePart>,
    pub shared: Vec<SharedMoved>,
    pub effects: Vec<Effect>,
}

impl PhoneChanges {
    pub fn new(moved: Vec<ScreenMoved<PhoneFrame, PhonePart>>, effects: Vec<Effect>) -> Self {
        let mut changes = Self {
            effects,
            ..Self::default()
        };
        for one in moved {
            match one {
                ScreenMoved::Whole(frame, pages) => {
                    changes.opened = Some(PhoneOpened { frame, pages });
                }
                ScreenMoved::Frame(part) => changes.frame.push(part),
                ScreenMoved::Shared(moved) => changes.shared.push(moved),
            }
        }
        changes
    }
}

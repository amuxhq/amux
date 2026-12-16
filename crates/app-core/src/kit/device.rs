//! What a phone says to its app and does for it beside the daemon: the
//! local network, notifications and the store. The core decides each of
//! them; the platform only says what it sees and does what it is asked.

use super::ProfileId;
use crate::accounts::Seller;

/// What the system lets the app see of the network the device is on. A
/// phone says it as it starts, and again whenever it changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LocalNetwork {
    /// The system asks the person the first time the app looks, and has
    /// not been answered: the app says why it looks before it does.
    Unasked,
    Allowed,
    /// The person said no. Only the system's settings undo it.
    Denied,
    /// The device is on no local network: Wi-Fi is off, or joins none.
    Off,
    /// The system would not start looking.
    Failed,
}

/// Whether the system lets the app notify the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Notifying {
    /// Never asked: asking shows the system's question.
    NotAsked,
    Allowed,
    /// The person said no, here or in the system's settings.
    Denied,
}

/// A page of the system's own settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SystemPage {
    /// The app's own page, where what it may do is allowed.
    App,
    Notifications,
    WiFi,
}

/// Where the platform's push service reaches this device.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct PushDevice {
    pub transport: PushTransport,
    /// A development build's token, which only the push service's sandbox
    /// takes.
    pub sandbox: bool,
    pub token: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PushTransport {
    Apns,
    Fcm,
}

/// The device's key for one host's notifications, as the platform holds it
/// where what decrypts them can read it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum NotificationKey {
    /// Its public half.
    Held(Vec<u8>),
    None,
    /// What holds it cannot be read now, as before the first unlock: that
    /// says nothing of whether one is held.
    Unreadable,
}

/// A purchase a store signed. It is carried whole to the account service,
/// which checks the signature: nothing here reads inside it.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SignedPurchase {
    pub store: Seller,
    /// The store's own id for it, by which it is finished.
    pub id: String,
    pub product: String,
    pub signed: String,
}

/// A subscription the store sells, as it prices it here.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct StorePlan {
    pub product: String,
    pub yearly: bool,
    /// In the store's words and currency.
    pub price: String,
    /// What a yearly plan saves over paying monthly, worked out where the
    /// prices are numbers; none where it saves nothing.
    pub saving: Option<String>,
}

/// What the store said.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StoreNews {
    /// After [`super::Effect::StorePlans`].
    Plans(Vec<StorePlan>),
    /// The store sells nothing here now, in its words.
    Closed(String),
    /// A purchase to record: one just made or restored, one the store still
    /// holds from before, or one approved later.
    Bought(SignedPurchase),
    Cancelled,
    /// Waiting on somebody else, as a parent's approval.
    Pending,
    /// A restore found nothing bought.
    NothingToRestore,
    Failed(String),
}

/// A call to the account service, which the driver makes with the
/// profile's own sign-in.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CloudCall {
    RegisterDevice(ProfileId),
    RemoveDevice(ProfileId),
    /// The purchase, by its store id.
    RecordPurchase(ProfileId, String),
    RefreshEntitlement(ProfileId),
}

/// How a call to the account service went.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum CloudWent {
    Done,
    /// The profile is signed in nowhere, or the service no longer takes
    /// its sign-in.
    SignedOut,
    /// The call never got an answer, in the network's words.
    Unreached(String),
    /// The service would not, in its words.
    Refused(String),
}

/// What only the app sees, which a hosted installation records for product
/// analytics on a profile's behalf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageEvent {
    /// The subscription page opened, from one of the app's tabs.
    PaywallViewed { from: PaywallFrom },
    /// A purchase began with the platform's store.
    PurchaseStarted { interval: BillingInterval },
    /// A one-tap sign-in offer was put in front of the person.
    SignInOfferShown { role: OfferRole },
}

/// Which side of a one-tap sign-in this device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfferRole {
    /// Signed in, offering a paired device its account.
    Offerer,
    /// Signed out, offered a paired device's account.
    Receiver,
}

/// The tab or page the subscription page was opened from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaywallFrom {
    Agents,
    Hosts,
    You,
}

/// How often a subscription bills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BillingInterval {
    Monthly,
    Yearly,
}

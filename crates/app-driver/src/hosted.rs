//! What an app that hosts its own installation, as a phone does, carries
//! beside the daemon's calls: the switches the installation reads as it
//! runs, the key a profile's notifications are sealed to, and the account
//! service's calls, made with each profile's own sign-in so the platform
//! never holds one.

use app_core::accounts::DeletionWent;
use app_core::kit::{CloudWent, ProfileId, PushDevice, SignedPurchase, UsageEvent};
use futures_util::future::BoxFuture;

/// The installation an app hosts, and the account service as it reaches it.
pub trait Hosted: Send + Sync + 'static {
    /// The usage counts and automatic reports switches, as they are now.
    fn sharing(&self, telemetry: bool, auto_reports: bool);

    fn want_notifications(&self, profile: &ProfileId, key: Option<Vec<u8>>);

    /// The service the profile is signed in to, with its session; none
    /// while it is signed in nowhere.
    fn session(&self, profile: &ProfileId) -> Option<Session>;

    fn account(&self, session: Session, call: AccountCall) -> BoxFuture<'static, CloudWent>;

    fn delete_account(&self, session: Session, email: String) -> BoxFuture<'static, DeletionWent>;

    /// Revokes a session nothing keeps. Whatever the service answers, it is
    /// let go.
    fn end_session(&self, session: Session) -> BoxFuture<'static, ()>;

    /// Asks the service now what the profile's account buys, over its relay
    /// link.
    fn refresh_entitlement(&self, profile: &ProfileId) -> BoxFuture<'static, CloudWent>;

    /// Records what only the app sees, for product analytics.
    fn record(&self, profile: Option<&ProfileId>, event: UsageEvent);
}

/// A sign-in at an account service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// The service's address.
    pub service: String,
    pub token: String,
}

/// A call made as one profile's account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountCall {
    RegisterDevice { host: Vec<u8>, device: PushDevice },
    RemoveDevice { host: Vec<u8> },
    RecordPurchase(SignedPurchase),
}

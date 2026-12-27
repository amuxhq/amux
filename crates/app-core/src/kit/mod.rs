//! What every feature uses to talk to the outside.
//!
//! - A call is made through the address it belongs to ([`Cx::host`] and its
//!   neighbours), so it cannot be aimed at the wrong place.
//! - What a feature needs to be told it declares, each time it settles
//!   ([`Cx::follow`]); the kit keeps the streams open and what they said in
//!   [`Told`].
//! - What becomes of a change is held by whoever asked for it
//!   ([`Outcome`]); one that nobody holds is a fault the kit reports.
//! - When a feature next has something to do by the clock it declares too
//!   ([`Cx::wake`]).

mod app;
pub mod calls;
mod cx;
mod device;
mod failure;
mod field;
mod flight;
mod keys;
mod line;
mod screen;
mod session;
mod told;
mod trace;

pub use app::{
    App, Broken, CopySaid, CopyStep, Effect, FileBytes, Hearing, HostNews, Input, LetInWent, Ms,
    Output, PageFile, ProxySaid, Seed, Zone,
};
pub use calls::{Kind, Request, Response};
pub use cx::{AtAgent, AtPlace, Cx, Declared, HostFacts, Interest, Kit};
pub use device::{
    BillingInterval, CloudCall, CloudWent, LocalNetwork, NotificationKey, Notifying, OfferRole,
    PaywallFrom, PushDevice, PushTransport, SignedPurchase, StoreNews, StorePlan, SystemPage,
    UsageEvent,
};
pub use failure::{AGAIN_MS, Failure, NotSent, RECONNECT_MS};
pub use field::{Edit, FILE, Field, FileId, Given, Words, making};
pub use flight::{Address, Asked, CallId, Landing, Listening, Outcome, Talking};
pub use keys::{Keyboard, KeysTarget, KeysWanted};
pub use screen::{
    Control, Handed, Keyed, Memo, Offer, Parts, RowsMoved, Shared, Tally, memos_off, move_rows,
    rows_moved, without_memos,
};
pub use session::{Blob, Depth, Older, SessionFollow, SessionWant, TRANSCRIPT_CHECK};
pub use told::{Follow, Have, Told};
pub use trace::Trace;

/// A profile, by its id.
pub type ProfileId = Vec<u8>;

/// One chat of one profile. Two profiles may both see the same agent, and
/// each has its own chat with it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChatId {
    pub profile: ProfileId,
    pub agent: ui_state::AgentKey,
}

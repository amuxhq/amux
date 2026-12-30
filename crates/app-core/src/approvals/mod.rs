//! What a person is asked to allow because it takes a key that whoever asks
//! must not see.
//!
//! - What waits for one site is one card, and one answer is to all of it. The
//!   person may allow only what reads.
//! - Whoever asks says for each secret that it is a saved one, by its name in
//!   whatever capitals, or a new one. The person may give another saved one. Nothing is
//!   picked for them by a name that is only like it or by the site: a near miss
//!   would put a key where it doesn't belong at one press.
//! - A new key is pasted, and so is one that no longer is there or that only
//!   another device opens. It goes the way a new secret's does, and is let go
//!   of with the card.
//! - A site that the secret isn't saved for looks like nothing else, since
//!   that is how somebody who tricked an agent would get a key out.
//!
//! `asked` is what waits and what fits it, `answering` what the person does
//! about it, and `view` what is shown, in `words`. The card itself is one of
//! [`crate::asks`].

use crate::asks::AsksView;
use crate::kit::ChatId;

pub(crate) mod answering;
pub(crate) mod asked;
pub(crate) mod past;
mod view;
pub(crate) mod words;

pub use asked::TypedNotice;
pub(crate) use view::in_use;
pub use view::{
    KeyLine, KeyLineKind, KeyOther, KeyPick, KeyScript, KeySlot, KeyTick, KeyUse, KeyView,
};

/// A command typed in a terminal of one of the person's devices, which waits
/// for them wherever they are.
#[derive(Clone, Debug, PartialEq)]
pub struct Typed {
    /// Stands for it where an agent's chat would, which its acts name.
    pub place: ChatId,
    pub asks: AsksView,
    /// Where it can be allowed, for an app that opens no secret: a line each.
    pub elsewhere: Vec<String>,
}

/// One press of the person's. A saved key is named here and never held: the
/// driver, which can open it, puts it in as the answer leaves, and opens it
/// once however many requests this is to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    /// Each request answered, oldest first.
    pub requests: Vec<Answered>,
    /// Kept before anything is answered.
    pub saves: Option<SavesSite>,
    /// What the person is asked to allow, where this takes opening a vault.
    pub why: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answered {
    pub request_id: Vec<u8>,
    /// A key for each secret the request takes; None refuses it.
    pub allowed: Option<Vec<Given>>,
}

/// Another website the saved secret with this id is for from now on. The
/// answer still names it by the id it had.
#[derive(Clone, Debug, PartialEq)]
pub struct SavesSite {
    pub secret: Vec<u8>,
    pub website: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Given {
    /// The secret of the request it is for, by its placeholder.
    pub placeholder: String,
    pub key: GivenKey,
}

#[derive(Clone, PartialEq)]
pub enum GivenKey {
    /// The key of the saved secret with this id.
    Saved(Vec<u8>),
    /// One the person typed, for this answer alone.
    Typed {
        name: String,
        description: String,
        key: String,
        /// Whether one of this name is among the saved ones, now or once this
        /// is: the agent asks for one that is not anew each time.
        saved: bool,
    },
}

/// Without the key.
impl std::fmt::Debug for GivenKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Saved(_) => "Saved",
            Self::Typed { .. } => "Typed",
        })
    }
}

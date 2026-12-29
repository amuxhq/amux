//! What an agent may use a person's key for.
//!
//! An agent asks for a call that takes a key: a web request or a command. Its
//! person answers, and the answer brings the keys. Then:
//!
//! - a command runs, and a request that may change something is made, that once
//!   and never again;
//! - a request that reads opens its website for reading, so that the next one
//!   there needs no answer. A change opens it too, for the agent to look at
//!   what it did.
//!
//! What is open stays so until the agent is done: the turn in which it took up
//! what came of the call has ended. It ends at once when the person stops it,
//! when the machine is to sleep and when the agent's process ends, as keys are
//! held in memory alone. What waits for an answer outlives all but the
//! person's stop.
//!
//! [`Uses`] is all of this for one agent. [`website`] says what a request
//! does, [`fill`] puts the keys in it, and [`Hidden`] takes them out of
//! whatever comes back.

mod command;
mod graphql;
mod hidden;
mod uses;
mod website;

pub use command::{command, may_name};
pub use hidden::{Hidden, Hiding, Key};
pub use uses::{
    Asked, Call, Calls, Do, Given, MOST_WAITING, Need, NotAllowed, RequestId, Uses, Which,
};
pub use website::{Filled, Unusable, fill, need, website};
use wire::approval_request::Wants;

impl Call for wire::ApprovalRequest {
    fn need(&self) -> Need {
        match &self.wants {
            Some(Wants::Website(asked)) => need(asked),
            Some(Wants::Run(_)) | None => Need::Runs,
        }
    }

    fn same(&self, other: &Self) -> bool {
        self.wants == other.wants && self.secrets().eq(other.secrets())
    }

    fn secrets(&self) -> impl Iterator<Item = (&str, Which)> {
        self.secrets.iter().map(|one| {
            let name = one.name.clone();
            let which = match one.new {
                Some(_) => Which::New(name),
                None => Which::Saved(name),
            };
            (one.placeholder.as_str(), which)
        })
    }
}

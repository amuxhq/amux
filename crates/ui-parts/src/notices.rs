//! What is said of something that did not happen.

use app_core::NotTaken;
use app_core::accounts::{AccountChange, OfferFailure, Seller};
use app_core::fleet::{Change, NotDone};
use app_core::new_agent::WhyNot;

/// Why taking an account `device` offered signed nobody in.
pub fn offer_failure(why: &OfferFailure, device: &str) -> String {
    match why {
        OfferFailure::OutOfReach => {
            format!("{device} is offline. Open amux there, then try again.")
        }
        OfferFailure::Other(why) => not_taken(why),
    }
}

/// Why something asked of amux was not done.
pub fn not_taken(why: &NotTaken) -> String {
    match why {
        NotTaken::NotRunning => "amux isn’t running.".to_owned(),
        NotTaken::Lost => "No answer came, so it may or may not have happened.".to_owned(),
        NotTaken::Said(words) => words.clone(),
    }
}

/// Why an agent was not started.
pub fn not_started(why: &WhyNot) -> String {
    match why {
        WhyNot::Refused(words) => format!("It wasn’t started: {words}"),
        WhyNot::OutOfReach(name) => {
            let device = name.as_deref().unwrap_or("its device");
            format!("It wasn’t started: {device} can’t be reached.")
        }
        WhyNot::Lost => "No answer came, so it may or may not have started.".to_owned(),
        WhyNot::NotKnown => "amux can’t tell whether it started.".to_owned(),
    }
}

/// Why something asked of an agent was not done.
pub fn not_done(why: &NotDone) -> String {
    match why {
        NotDone::Unreachable => "Its device can’t be reached.".to_owned(),
        NotDone::NotCarried(words) | NotDone::Unpaired(words) | NotDone::Refused(words) => {
            words.clone()
        }
        NotDone::MayHaveBeen => "No answer came, so it may have been done.".to_owned(),
    }
}

pub fn change(what: Change) -> &'static str {
    match what {
        Change::Pin => "Not pinned",
        Change::Unpin => "Not unpinned",
        Change::Settle => "Not settled",
        Change::PutBack => "Not put back",
        Change::Rename => "Not renamed",
        Change::Delete => "Not deleted",
    }
}

pub fn account_change(what: AccountChange, email: &str) -> String {
    let account = if email.is_empty() {
        "the account"
    } else {
        email
    };
    match what {
        AccountChange::SignOut => format!("Couldn’t sign out of {account}"),
        AccountChange::Remove => format!("Couldn’t remove {account}"),
        AccountChange::OpenPage => "Couldn’t open the account’s page".to_owned(),
    }
}

/// Who takes the money for a subscription, in a sentence.
pub fn seller(seller: Seller) -> &'static str {
    match seller {
        Seller::AppStore => "the App Store",
        Seller::GooglePlay => "Google Play",
        Seller::Web => "amux.sh",
    }
}

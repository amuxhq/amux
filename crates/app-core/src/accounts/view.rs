use wire::cloud_standing::Standing as InCloud;
use wire::relay_link::State;
use wire::{ByteKey, Profile, Tier};

use super::{
    AccountChange, Accounts, AccountsAct, Holder, LastSeen, OfferNotMade, Seller, SignInOfferView,
};
use crate::kit::{Given, ProfileId, Told};
use crate::{Act, NotTaken, Offer, Why};

/// How a profile stands with its account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Standing {
    /// Nobody has signed in on it.
    NoAccount,
    /// Signed out, and still the account's.
    SignedOut,
    /// Signed in, and not yet heard from its service since.
    Connecting,
    /// What the account pays for: whether other devices are reached through
    /// the relay.
    Free,
    Pro,
    /// Signed in, and the service cannot be reached just now.
    Retrying,
    /// The service no longer takes the sign-in. Only signing in to the same
    /// account again mends it; what is on this device goes on.
    SignInAgain,
    /// The service no longer serves a version this old.
    NeedsUpdate,
}

impl Standing {
    pub(super) fn of(profile: &Profile) -> Self {
        let cloud = profile.cloud.as_ref().and_then(|at| at.standing.as_ref());
        match cloud {
            None | Some(InCloud::Unbound(_)) => Self::NoAccount,
            Some(InCloud::SignedOut(_)) => Self::SignedOut,
            Some(InCloud::SignedIn(link)) => match &link.state {
                None | Some(State::Connecting(_)) => Self::Connecting,
                Some(State::Connected(on)) if on.tier() == Tier::Pro => Self::Pro,
                Some(State::Connected(_)) => Self::Free,
                Some(State::Retrying(_)) => Self::Retrying,
                Some(State::SignInAgain(_)) => Self::SignInAgain,
                Some(State::VersionMismatch(_)) => Self::NeedsUpdate,
            },
        }
    }

    pub(super) fn signed_in(self) -> bool {
        !matches!(self, Self::NoAccount | Self::SignedOut)
    }

    /// Signed in, with nothing for the person to mend by signing in.
    pub(super) fn works(self) -> bool {
        self.signed_in() && self != Self::SignInAgain
    }
}

/// The profiles on this device.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AccountsView {
    pub accounts: Vec<ProfileLine>,
    /// Signs in to one more.
    pub add: Offer,
    pub question: Option<LeavingQuestion>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ProfileLine {
    pub profile: ByteKey,
    /// The profile's own name, which is all there is where nobody has
    /// signed in.
    pub label: String,
    pub name: String,
    pub email: String,
    /// Empty when there is none.
    pub picture_url: String,
    pub standing: Standing,
    pub in_front: bool,
    /// This one is being signed in.
    pub signing_in: bool,
    /// As it last was in front, once it has been.
    pub seen: Option<LastSeen>,
    /// Puts it in front.
    pub switch: Offer,
    pub sign_in: Offer,
    pub sign_out: Offer,
    /// Hidden where Pro is bought in the app, and from an account that has
    /// it.
    pub get_pro: Offer,
    /// Takes it off this device.
    pub remove: Offer,
    /// Deletes it everywhere.
    pub delete: Offer,
}

/// Something asked before an account goes, over whatever is on screen.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum LeavingQuestion {
    /// This device forgets the account's devices. The account and its
    /// agents stay.
    Remove {
        profile: ByteKey,
        email: String,
        remove: Offer,
        cancel: Offer,
    },
    /// The account's email is typed to confirm it.
    Delete {
        profile: ByteKey,
        email: String,
        typed: Given,
        failed: Option<DeletionFailure>,
        delete: Offer,
        cancel: Offer,
    },
    /// Nothing is deleted while a subscription renews.
    Renews {
        profile: ByteKey,
        email: String,
        at: Seller,
        /// Goes to where it is stopped.
        stop: Offer,
        cancel: Offer,
    },
}

/// Why an account was not deleted.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DeletionFailure {
    Refused(String),
    /// No answer came, so it may have been.
    CouldNotTell,
    Unrecognised,
}

/// The account of the profile in front, and what there is to say about
/// signing in wherever the person is.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AccountView {
    pub account: ProfileLine,
    pub signing_in: Option<SigningInView>,
    /// How the last sign-in ended, where something is left to say of it.
    pub end: Option<SignInEnd>,
    pub offer: Option<SignInOfferView>,
    pub offer_not_made: Option<OfferNotMade>,
    pub problem: Option<AccountProblem>,
}

/// A sign-in under way.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SigningInView {
    /// None while an account is being added.
    pub profile: Option<ByteKey>,
    /// On a computer, once the service gave one.
    pub code: Option<SignInCodeView>,
    /// Hidden where the browser is over the app and closing it cancels.
    pub cancel: Offer,
}

/// What the person checks, or types, on the page they approve it on.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SignInCodeView {
    pub code: String,
    pub page: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SignInEnd {
    Failed {
        why: NotTaken,
        /// For the same account.
        try_again: Offer,
        put_away: Offer,
    },
    /// One account was to be signed back in to and another came back.
    /// Nothing is kept until they choose.
    SomebodyElse {
        wanted: String,
        came: String,
        keep: Offer,
        let_go: Offer,
    },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AccountProblem {
    pub profile: ByteKey,
    pub email: String,
    pub what: AccountChange,
    pub why: NotTaken,
    pub put_away: Offer,
}

impl Accounts {
    /// The page of them all.
    pub fn view(&self, holder: Holder, told: &Told) -> AccountsView {
        let listed = told.profiles().newest();
        let listed = listed.into_iter().flat_map(|told| &told.profiles);
        AccountsView {
            accounts: listed.map(|one| self.line(one, holder)).collect(),
            add: match holder {
                Holder::Daemon => Offer::Hidden,
                Holder::App => self.one_at_a_time(offer(AccountsAct::SignIn(None))),
            },
            question: self.leaving.view(told),
        }
    }

    /// Absent until there is a profile in front.
    pub fn around(&self, holder: Holder, told: &Told) -> Option<AccountView> {
        let current = self.current()?;
        let account = super::profile(current, told)?;
        let offers = self.offers.get(current);
        let received = offers.filter(|_| holder == Holder::App);
        let received = received.and_then(|offers| offers.received(current, told));
        let may_make = || offers.and_then(|offers| offers.may_make(current, account, holder, told));
        Some(AccountView {
            account: self.line(account, holder),
            signing_in: self.signing.view(),
            end: self.signing.end(told),
            offer: received.or_else(may_make),
            offer_not_made: offers.and_then(|offers| offers.not_made()),
            problem: self.problem.as_ref().map(|problem| AccountProblem {
                profile: ByteKey(problem.profile.clone()),
                email: super::profile(&problem.profile, told)
                    .map_or_else(String::new, |one| one.email.clone()),
                what: problem.what,
                why: problem.why.clone(),
                put_away: offer(AccountsAct::PutAwayProblem),
            }),
        })
    }

    fn line(&self, profile: &Profile, holder: Holder) -> ProfileLine {
        let id: &ProfileId = &profile.id;
        let key = || ByteKey(id.clone());
        let in_front = self.current() == Some(id);
        let standing = Standing::of(profile);
        // On a computer only the profile in front is signed in and out.
        let mine = in_front || holder == Holder::App;
        let leaves = self.leaving.leaves(id);
        let offer = |there: bool, act: AccountsAct| match there {
            false => Offer::Hidden,
            true if leaves => Offer::Disabled(Why::Working),
            true => self::offer(act),
        };
        let phone = holder == Holder::App && !profile.account_subject.is_empty();
        let signing = self.signing.view();
        ProfileLine {
            profile: key(),
            label: profile.label.clone(),
            name: profile.account_name.clone(),
            email: profile.email.clone(),
            picture_url: profile.picture_url.clone(),
            standing,
            in_front,
            signing_in: signing.is_some_and(|one| one.profile == Some(key())),
            seen: self.seen.get(id).copied(),
            switch: offer(!in_front, AccountsAct::Switch(key())),
            sign_in: self.one_at_a_time(offer(
                mine && !standing.works(),
                AccountsAct::SignIn(Some(key())),
            )),
            sign_out: offer(mine && standing.signed_in(), AccountsAct::SignOut(key())),
            get_pro: offer(
                holder == Holder::Daemon && mine && standing == Standing::Free,
                AccountsAct::GetPro(key()),
            ),
            remove: offer(phone, AccountsAct::Remove(key())),
            delete: offer(phone && standing.signed_in(), AccountsAct::Delete(key())),
        }
    }

    /// There is one sign-in, whoever it is for.
    fn one_at_a_time(&self, sign_in: Offer) -> Offer {
        match sign_in {
            Offer::Ready(_) if self.signing.working() => Offer::Disabled(Why::Working),
            sign_in => sign_in,
        }
    }
}

pub(super) fn offer(act: AccountsAct) -> Offer {
    Offer::Ready(Act::Accounts(act))
}

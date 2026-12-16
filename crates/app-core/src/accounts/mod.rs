//! The profiles on this device and the accounts they are signed in to.
//!
//! One profile is in front: every list, page and setting of one profile is
//! of that one. Only the person moves it, by picking another or by signing
//! in to an account that is new here, and it moves by itself only when the
//! one in front is gone.
//!
//! An account gives reach and nothing else. Signing out, a lapse or an
//! expired sign-in leaves the profile with its agents, its devices and its
//! drafts, and it stays in front.

mod leaving;
mod offers;
mod signing;
mod view;

use std::collections::{BTreeMap, BTreeSet};

use leaving::Leaving;
use offers::Offers;
pub use offers::{OfferFailure, OfferNotMade, SignInOfferView};
use prost::Message as _;
use signing::Signing;
pub use signing::{SignInWent, SignedIn};
pub use view::{
    AccountProblem, AccountView, AccountsView, DeletionFailure, LeavingQuestion, ProfileLine,
    SignInCodeView, SignInEnd, SigningInView, Standing,
};
use wire::{ByteKey, WebSignInLinkResponse};

use crate::NotTaken;
use crate::body::News;
use crate::kit::{Asked, Cx, Effect, Follow, Have, ProfileId, Told, Words};

/// The name this is kept under on the device.
const KEPT: &str = "accounts";
/// What Pro adds and what it costs, at the account service.
const PRO_PAGE: &str = "/offer";

/// Where an app's accounts are held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Holder {
    /// By a computer's daemon, whose profiles every client there shares. It
    /// signs a profile in by a code the person approves in their browser.
    #[default]
    Daemon,
    /// By the app, as on a phone: each account has a profile of its own,
    /// and the app signs in through the system's browser.
    App,
}

/// What a person does to it.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum AccountsAct {
    /// Puts this profile in front.
    Switch(ByteKey),
    /// Signs this profile in; with none, adds an account.
    SignIn(Option<ByteKey>),
    CancelSignIn,
    /// The same sign-in again, after one that failed.
    TryAgain,
    PutAwaySignIn,
    /// Carries on as the account that came back, though another was asked
    /// for.
    KeepOther,
    /// Lets it go instead.
    LetOtherGo,
    SignOut(ByteKey),
    /// What Pro adds, in the browser.
    GetPro(ByteKey),
    /// Asks whether to take this account off the device.
    Remove(ByteKey),
    /// Asks whether to delete this account everywhere.
    Delete(ByteKey),
    /// What the native field for the account's email holds.
    EmailTyped {
        words: Words,
        rev: u64,
    },
    /// Yes to what was asked.
    Confirm,
    /// Where a subscription that holds the account is stopped.
    StopRenewal,
    PutAwayQuestion,
    /// Takes the account this device offered, or turns it down.
    AnswerOffer {
        device: ByteKey,
        accept: bool,
    },
    /// Offers this account to a device just paired, or does not.
    Offer {
        device: ByteKey,
        make: bool,
    },
    PutAwayOffer,
    PutAwayProblem,
}

/// What the platform says of what only it can do with accounts.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AccountNews {
    /// After [`Effect::SignIn`], however long after.
    SignIn(SignInWent),
    /// After [`Effect::DeleteAccount`].
    Deletion(DeletionWent),
}

/// How deleting an account at its service went.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DeletionWent {
    Deleted,
    /// A subscription of its still renews, and is stopped at this address.
    Renews {
        at: Seller,
        url: String,
    },
    /// The service knows no such account, or no longer takes its sign-in.
    Unrecognised,
    /// Nothing was deleted, in the words of whoever said so.
    Refused(String),
    /// It was asked and no answer came.
    Lost,
}

/// Who takes the money for a subscription.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Seller {
    AppStore,
    GooglePlay,
    Web,
}

/// Something asked about an account that was not done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AccountChange {
    SignOut,
    Remove,
    /// Opening its page in the browser.
    OpenPage,
}

/// What a profile last listed. Only the one in front is followed, so this
/// is what the others are known by.
#[derive(Clone, Copy, PartialEq, Eq, prost::Message, uniffi::Record)]
pub struct LastSeen {
    /// The devices paired with it.
    #[prost(uint32, tag = "1")]
    pub devices: u32,
    /// Its agents that needed the person.
    #[prost(uint32, tag = "2")]
    pub need_you: u32,
    /// Whether this account last had Pro.
    #[prost(bool, tag = "3")]
    pub pro: bool,
}

/// What is kept between this app's runs.
#[derive(Clone, PartialEq, prost::Message)]
struct Kept {
    /// The profile in front.
    #[prost(bytes = "vec", tag = "1")]
    front: Vec<u8>,
    #[prost(message, repeated, tag = "2")]
    seen: Vec<SeenIn>,
}

#[derive(Clone, PartialEq, prost::Message)]
struct SeenIn {
    #[prost(bytes = "vec", tag = "1")]
    profile: Vec<u8>,
    #[prost(message, required, tag = "2")]
    seen: LastSeen,
}

#[derive(Debug, Default)]
pub struct Accounts {
    current: Option<ProfileId>,
    /// The one that was in front when this last settled.
    was: Option<ProfileId>,
    /// An account just signed in, which comes in front once it is listed.
    awaited: Option<ProfileId>,
    reading: Reading,
    kept: Kept,
    seen: BTreeMap<ProfileId, LastSeen>,
    signing: Signing,
    leaving: Leaving,
    offers: BTreeMap<ProfileId, Offers>,
    /// The page of an account that is to open in the browser.
    page: Option<(ProfileId, Option<Asked<WebSignInLinkResponse>>)>,
    problem: Option<Problem>,
}

/// What was kept from the last run.
#[derive(Debug, Default, PartialEq)]
enum Reading {
    #[default]
    Unasked,
    Asked,
    Read,
}

#[derive(Clone, Debug)]
struct Problem {
    profile: ProfileId,
    what: AccountChange,
    why: NotTaken,
}

impl Accounts {
    /// Signing in at `service`, the account service a daemon's sign-in
    /// goes to; empty is the daemon's own.
    pub fn at(service: String) -> Self {
        let mut accounts = Self::default();
        accounts.signing.service = service;
        accounts
    }

    /// The profile whose agents and devices are in front of the person.
    pub fn current(&self) -> Option<&ProfileId> {
        self.current.as_ref()
    }

    /// The accounts being signed out or taken off this device.
    pub fn leaving(&self) -> BTreeSet<ProfileId> {
        self.leaving.leaving().cloned().collect()
    }

    pub fn act(&mut self, act: AccountsAct, holder: Holder, cx: &mut Cx<'_>) {
        match act {
            AccountsAct::Switch(profile) => self.switch(profile.0),
            AccountsAct::SignIn(profile) => {
                let whom = profile.map(|profile| profile.0);
                let front = self.current.as_ref();
                if may_sign_in(whom.as_ref(), front, holder, cx.told()) {
                    self.signing.start(whom, holder, cx);
                }
            }
            AccountsAct::CancelSignIn => self.signing.cancel(),
            AccountsAct::TryAgain => self.signing.again(holder, cx),
            AccountsAct::PutAwaySignIn | AccountsAct::LetOtherGo => self.signing.put_away(cx),
            AccountsAct::KeepOther => self.signing.keep_other(),
            AccountsAct::SignOut(profile) => {
                self.solved(&profile.0, AccountChange::SignOut);
                self.leaving.sign_out(profile.0);
            }
            AccountsAct::GetPro(profile) => self.open_page(profile.0, cx),
            AccountsAct::Remove(profile) => self.leaving.ask_to_remove(profile.0),
            AccountsAct::Delete(profile) => self.leaving.ask_to_delete(profile.0),
            AccountsAct::EmailTyped { words, rev } => self.leaving.typed(words, rev),
            AccountsAct::Confirm => {
                if let Some(profile) = self.leaving.confirm(cx) {
                    self.solved(&profile, AccountChange::Remove);
                }
            }
            AccountsAct::StopRenewal => self.leaving.stop_renewal(cx),
            AccountsAct::PutAwayQuestion => self.leaving.put_away(),
            AccountsAct::AnswerOffer { device, accept } => {
                if let Some((profile, offers)) = self.offers_in_front() {
                    offers.answer(profile, device.0, accept, cx);
                }
            }
            AccountsAct::Offer { device, make } => {
                if let Some((profile, offers)) = self.offers_in_front() {
                    offers.make(profile, &device.0, make, cx);
                }
            }
            AccountsAct::PutAwayOffer => {
                if let Some((_, offers)) = self.offers_in_front() {
                    offers.put_away();
                }
            }
            AccountsAct::PutAwayProblem => self.problem = None,
        }
    }

    /// Puts a profile in front, as the person asked.
    pub fn switch(&mut self, profile: ProfileId) {
        self.current = Some(profile);
        self.awaited = None;
        self.signing.leave_behind();
    }

    /// A device was paired with this profile from here, just now.
    pub fn paired(&mut self, profile: ProfileId, device: Vec<u8>) {
        self.offers.entry(profile).or_default().paired(device);
    }

    /// What setting up shows on its sign-in step: an account a paired
    /// device offers this profile, which a computer shows nowhere else, or
    /// this one's to offer a device just paired.
    pub(crate) fn offer_in_setup(
        &self,
        id: &ProfileId,
        holder: Holder,
        told: &Told,
    ) -> Option<SignInOfferView> {
        let offers = self.offers.get(id)?;
        let account = profile(id, told)?;
        let received = offers.received(id, told);
        received.or_else(|| offers.may_make(id, account, holder, told))
    }

    /// Whether this profile may offer its account to a device just paired.
    pub(crate) fn may_offer(&self, id: &ProfileId, holder: Holder, told: &Told) -> bool {
        let offers = self.offers.get(id);
        let account = profile(id, told);
        let offers = offers.zip(account);
        offers.is_some_and(|(offers, account)| offers.may_make(id, account, holder, told).is_some())
    }

    /// The person said in setting up whether to offer the account to a
    /// device just paired.
    pub(crate) fn offer(&mut self, id: ProfileId, device: &[u8], make: bool, cx: &mut Cx<'_>) {
        let offers = self.offers.entry(id.clone()).or_default();
        offers.make(&id, device, make, cx);
    }

    pub(crate) fn signing_in(&self) -> bool {
        self.signing.working()
    }

    /// What the profile in front lists now.
    pub fn saw(&mut self, devices: u32, need_you: u32) {
        if let Some(current) = &self.current {
            let entry = self.seen.entry(current.clone()).or_default();
            entry.devices = devices;
            entry.need_you = need_you;
        }
    }

    fn offers_in_front(&mut self) -> Option<(&ProfileId, &mut Offers)> {
        let current = self.current.as_ref()?;
        Some((current, self.offers.entry(current.clone()).or_default()))
    }

    fn open_page(&mut self, profile: ProfileId, cx: &mut Cx<'_>) {
        if self.page.is_some() {
            return;
        }
        self.solved(&profile, AccountChange::OpenPage);
        let link = wire::WebSignInLinkRequest {
            profile_id: profile.clone(),
            path: PRO_PAGE.to_owned(),
        };
        self.page = Some((profile, Some(cx.installation().ask(link))));
    }

    /// It is being tried again, so what was wrong with it before is over.
    fn solved(&mut self, profile: &ProfileId, what: AccountChange) {
        self.problem
            .take_if(|problem| problem.profile == *profile && problem.what == what);
    }

    /// Says whether another profile came in front.
    /// `holds` says whether what needs an account's sign-in is still being
    /// done, which signing it out waits for.
    pub fn settle(
        &mut self,
        holds: &dyn Fn(&ProfileId) -> bool,
        holder: Holder,
        cx: &mut Cx<'_>,
    ) -> Option<News> {
        cx.follow(Follow::Profiles);
        self.read(cx);
        if let Some((_, call)) = &mut self.page
            && let Some(landed) = cx.landed(call)
        {
            let (profile, _) = self.page.take().expect("it is being opened");
            match landed {
                Ok(link) => cx.effect(Effect::OpenUrl(link.url)),
                Err(why) => {
                    self.problem = Some(Problem {
                        profile,
                        what: AccountChange::OpenPage,
                        why: why.into(),
                    });
                }
            }
        }
        for said in cx.account_news() {
            match said {
                AccountNews::SignIn(went) => self.signing.said(went),
                AccountNews::Deletion(went) => self.leaving.deletion_went(went),
            }
        }
        let listed = match cx.told().profiles() {
            Have::Have(told) => told.profiles.clone(),
            _ => return self.moved(),
        };
        for one in &listed {
            match Standing::of(one) {
                Standing::Pro => self.seen.entry(one.id.clone()).or_default().pro = true,
                Standing::Free => self.seen.entry(one.id.clone()).or_default().pro = false,
                _ => {}
            }
        }
        let front = self.current.as_ref();
        if let Some(signed_in) = self.signing.settle(&listed, front, cx) {
            self.awaited = Some(signed_in);
        }
        let undone = self.leaving.settle(&listed, holds, cx);
        self.problem = undone.or(self.problem.take());
        self.problem.take_if(|problem| {
            let profile = listed.iter().find(|one| one.id == problem.profile);
            profile.is_none_or(|profile| {
                problem.what == AccountChange::SignOut && !Standing::of(profile).signed_in()
            })
        });
        self.place(&listed);
        let account = self
            .current
            .as_ref()
            .and_then(|id| listed.iter().find(|one| one.id == *id));
        if let Some((profile, offers)) = self.offers_in_front() {
            offers.settle(profile, account, holder, cx);
        }
        self.moved()
    }

    /// Picks who is in front from those there are.
    fn place(&mut self, listed: &[wire::Profile]) {
        let is_listed = |id: &ProfileId| listed.iter().any(|one| one.id == *id);
        if self.awaited.as_ref().is_some_and(is_listed) {
            self.current = self.awaited.take();
        }
        if self.current.as_ref().is_some_and(is_listed) || self.reading != Reading::Read {
            return;
        }
        if is_listed(&self.kept.front) {
            self.current = Some(self.kept.front.clone());
            return;
        }
        let best = listed.iter().min_by_key(|one| match Standing::of(one) {
            Standing::NoAccount => 2,
            Standing::SignedOut => 1,
            _ => 0,
        });
        self.current = best.map(|best| best.id.clone());
    }

    fn moved(&mut self) -> Option<News> {
        if self.was == self.current {
            return None;
        }
        let was = std::mem::replace(&mut self.was, self.current.clone());
        was.map(|_| News::Switched)
    }

    /// Takes in what was kept the last time this app ran.
    fn read(&mut self, cx: &mut Cx<'_>) {
        if self.reading == Reading::Unasked {
            let name = KEPT.to_owned();
            cx.effect(Effect::ReadKept { name });
            self.reading = Reading::Asked;
        }
        if let Some(bytes) = cx.kept(KEPT) {
            let kept = bytes.and_then(|bytes| Kept::decode(&*bytes).ok());
            self.kept = kept.unwrap_or_default();
            for one in &self.kept.seen {
                self.seen.entry(one.profile.clone()).or_insert(one.seen);
            }
            self.reading = Reading::Read;
        }
    }

    /// Keeps who is in front and what each profile last listed, once either
    /// moved.
    pub fn keep(&mut self, cx: &mut Cx<'_>) {
        let Some(front) = self.current.clone() else {
            return;
        };
        if self.reading != Reading::Read {
            return;
        }
        if let Have::Have(told) = cx.told().profiles() {
            let there = |id: &ProfileId| told.profiles.iter().any(|one| one.id == *id);
            self.seen.retain(|id, _| there(id));
            self.offers.retain(|id, _| there(id));
        }
        let seen = self.seen.iter().map(|(profile, seen)| SeenIn {
            profile: profile.clone(),
            seen: *seen,
        });
        let kept = Kept {
            front,
            seen: seen.collect(),
        };
        if self.kept != kept {
            cx.effect(Effect::Keep {
                name: KEPT.to_owned(),
                bytes: Some(kept.encode_to_vec()),
            });
            self.kept = kept;
        }
    }
}

/// Whether a sign-in may be started for this profile, or to add an account.
/// On a computer only the profile in front is signed in: what it already
/// holds goes to the account with no question, as the person is looking at
/// it.
fn may_sign_in(
    whom: Option<&ProfileId>,
    front: Option<&ProfileId>,
    holder: Holder,
    told: &Told,
) -> bool {
    let Some(whom) = whom else {
        return holder == Holder::App;
    };
    let Some(profile) = profile(whom, told) else {
        return false;
    };
    let mine = holder == Holder::App || front == Some(whom);
    mine && !Standing::of(profile).works()
}

pub(crate) fn profile<'a>(id: &ProfileId, told: &'a Told) -> Option<&'a wire::Profile> {
    let told = told.profiles().newest()?;
    told.profiles.iter().find(|one| one.id == *id)
}

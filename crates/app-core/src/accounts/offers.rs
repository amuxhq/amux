//! One account used on two devices that are paired: what a paired device
//! offers this profile, and what this profile may offer one it just paired.
//!
//! Only devices on one account meet through the relay, so a device paired
//! with a signed-in one would otherwise sign in a second time to be reached
//! from anywhere. Pairing is the only decision about trust. An offer adds a
//! way to reach, and each side's person says yes with the account's address
//! in front of them.

use ui_state::FleetState;
use wire::{AnswerSignInOfferResponse, ByteKey, OfferSignInResponse, Profile, SignInOffer};

use super::view::{Standing, offer as ready};
use super::{AccountsAct, Holder};
use crate::kit::{Cx, Failure, Follow, NotSent, OfferRole, Outcome, ProfileId, Told, UsageEvent};
use crate::{NotTaken, Offer, Why};

#[derive(Debug, Default)]
pub(super) struct Offers {
    /// Devices paired from here that were not offered this account yet.
    paired: Vec<Vec<u8>>,
    answering: Option<Answering>,
    failed: Option<(Vec<u8>, OfferFailure)>,
    making: Vec<(String, Option<Outcome<OfferSignInResponse>>)>,
    not_made: Option<(String, NotTaken)>,
    /// The offer currently shown on a phone, so showing it is counted once.
    shown: Option<(Vec<u8>, OfferRole)>,
}

#[derive(Debug)]
struct Answering {
    device: Vec<u8>,
    call: Option<Outcome<AnswerSignInOfferResponse>>,
}

/// Why accepting an offer signed nobody in. The offer stands.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum OfferFailure {
    /// The device that made it is out of reach just now.
    OutOfReach,
    Other(NotTaken),
}

/// An account offered from one device to another.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum SignInOfferView {
    /// A paired device offers this one its account.
    Received {
        device: ByteKey,
        device_name: String,
        email: String,
        account_name: String,
        /// Why the last try to take it did not sign this device in.
        failed: Option<OfferFailure>,
        accept: Offer,
        decline: Offer,
    },
    /// This device may offer its account to one it just paired.
    MayMake {
        device: ByteKey,
        device_name: String,
        email: String,
        make: Offer,
        not_now: Offer,
    },
}

/// The account could not be offered to a device.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct OfferNotMade {
    pub device_name: String,
    pub why: NotTaken,
    pub put_away: Offer,
}

impl Offers {
    pub fn paired(&mut self, device: Vec<u8>) {
        if !self.paired.contains(&device) {
            self.paired.push(device);
        }
    }

    pub fn answer(&mut self, profile: &ProfileId, device: Vec<u8>, accept: bool, cx: &mut Cx<'_>) {
        if self.answering.is_some() {
            return;
        }
        self.failed = None;
        let answer = wire::AnswerSignInOfferRequest {
            host_id: device.clone(),
            accept,
        };
        self.answering = Some(Answering {
            device,
            call: Some(cx.profile(profile).change(answer)),
        });
    }

    /// Asked once: whatever they say, it is not asked of this device again.
    pub fn make(&mut self, profile: &ProfileId, device: &[u8], make: bool, cx: &mut Cx<'_>) {
        let asked = self.paired.len();
        self.paired.retain(|one| one != device);
        if !make || self.paired.len() == asked {
            return;
        }
        let name = cx.told().fleet_so_far(profile);
        let name = name.map_or_else(String::new, |fleet| name_of(fleet, device));
        let offer = wire::OfferSignInRequest {
            host_id: device.to_vec(),
        };
        self.not_made = None;
        (self.making).push((name, Some(cx.profile(profile).change(offer))));
    }

    pub fn put_away(&mut self) {
        (self.failed, self.not_made) = (None, None);
    }

    pub fn settle(
        &mut self,
        profile: &ProfileId,
        account: Option<&Profile>,
        holder: Holder,
        cx: &mut Cx<'_>,
    ) {
        cx.follow(Follow::SignInOffers(profile.clone()));
        if let Some(answering) = &mut self.answering
            && let Some(landed) = cx.landed(&mut answering.call)
        {
            let answered = self.answering.take().expect("it is being answered");
            self.failed = landed.err().map(|why| {
                let out_of_reach = match &why {
                    Failure::Refused(error) => error.code() == wire::ErrorCode::Unavailable,
                    why => matches!(why, Failure::NotSent(NotSent::Unreachable)),
                };
                let why = match out_of_reach {
                    true => OfferFailure::OutOfReach,
                    false => OfferFailure::Other(why.into()),
                };
                (answered.device, why)
            });
        }
        self.making.retain_mut(|(name, call)| {
            let Some(landed) = cx.landed(call) else {
                return true;
            };
            if let Err(why) = landed {
                self.not_made = Some((std::mem::take(name), why.into()));
            }
            false
        });
        if let Some(told) = cx.told().sign_in_offers(profile).newest() {
            let stands = |device: &[u8]| told.offers.iter().any(|one| one.host_id == device);
            self.failed.take_if(|(device, _)| !stands(device));
        }
        if holder == Holder::App {
            let shown = self
                .received(profile, cx.told())
                .or_else(|| {
                    account.and_then(|account| self.may_make(profile, account, holder, cx.told()))
                })
                .map(|offer| match offer {
                    SignInOfferView::Received { device, .. } => (device.0, OfferRole::Receiver),
                    SignInOfferView::MayMake { device, .. } => (device.0, OfferRole::Offerer),
                });
            if shown != self.shown {
                if let Some((_, role)) = &shown {
                    cx.record(
                        Some(profile.clone()),
                        UsageEvent::SignInOfferShown { role: *role },
                    );
                }
                self.shown = shown;
            }
        }
    }

    /// The oldest offer made to this device.
    pub fn received(&self, profile: &ProfileId, told: &Told) -> Option<SignInOfferView> {
        let offers = told.sign_in_offers(profile).newest()?;
        let offer: &SignInOffer = offers.offers.first()?;
        let answer = |accept| match self.answering.is_some() {
            true => Offer::Disabled(Why::Working),
            false => ready(AccountsAct::AnswerOffer {
                device: ByteKey(offer.host_id.clone()),
                accept,
            }),
        };
        let failed = self.failed.as_ref();
        let failed = failed.filter(|(device, _)| *device == offer.host_id);
        Some(SignInOfferView::Received {
            device: ByteKey(offer.host_id.clone()),
            device_name: offer.host_name.clone(),
            email: offer.email.clone(),
            account_name: offer.account_name.clone(),
            failed: failed.map(|(_, why)| why.clone()),
            accept: answer(true),
            decline: answer(false),
        })
    }

    /// The first device paired just now that has not said it is signed in:
    /// one that goes quiet right after pairing is offered all the same, and
    /// its daemon drops the offer if it has an account. A computer offers
    /// its account to phones only: another computer has its own person at it
    /// to sign it in.
    pub fn may_make(
        &self,
        profile: &ProfileId,
        account: &Profile,
        holder: Holder,
        told: &Told,
    ) -> Option<SignInOfferView> {
        if !Standing::of(account).works() || account.email.is_empty() {
            return None;
        }
        let fleet = told.fleet(profile).newest()?;
        let device = self.paired.iter().find(|device| {
            let host = fleet.host(device).filter(|entry| entry.trusted().is_some());
            let host = host.and_then(|entry| entry.host.as_ref());
            host.is_some_and(|host| {
                host.account_signed_in != Some(true)
                    && (holder == Holder::App || host.platform().is_phone())
            })
        })?;
        let answer = |make| {
            ready(AccountsAct::Offer {
                device: ByteKey(device.clone()),
                make,
            })
        };
        Some(SignInOfferView::MayMake {
            device: ByteKey(device.clone()),
            device_name: name_of(fleet, device),
            email: account.email.clone(),
            make: answer(true),
            not_now: answer(false),
        })
    }

    pub fn not_made(&self) -> Option<OfferNotMade> {
        let (device_name, why) = self.not_made.clone()?;
        Some(OfferNotMade {
            device_name,
            why,
            put_away: ready(AccountsAct::PutAwayOffer),
        })
    }
}

fn name_of(fleet: &FleetState, device: &[u8]) -> String {
    let host = fleet.host(device).and_then(|entry| entry.host.as_ref());
    host.map_or_else(String::new, |host| host.name.clone())
}

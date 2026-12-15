//! Buying Pro in a phone's own store, where only the store's sheet may take
//! the money.
//!
//! Bought is not yet Pro. What an account may do is the account service's
//! to say, so a purchase goes to it first and only then is finished with
//! the store: a purchase finished before the service has it is one the
//! store never offers again, and the subscription somebody paid for would
//! exist nowhere but on their bank statement. Until the service takes it,
//! the purchase is held and offered again: from the page, or as the store
//! says it again at the next start. Once it has, the account's standing is
//! read again at once, rather than when the relay link next renews.

use crate::accounts::Standing;
use crate::kit::{
    CloudCall, CloudWent, Cx, Effect, ProfileId, SignedPurchase, StoreNews, StorePlan,
};
use crate::{Act, Offer, Why};

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum BuyingAct {
    /// The yearly plan, or the monthly.
    Choose {
        yearly: bool,
    },
    Buy,
    /// Puts back a subscription the store's account already has, as on a
    /// new phone.
    Restore,
    /// Offers a purchase the service has not taken to it again, or reads
    /// the account's standing again where nothing is held.
    Retry,
}

/// The page that sells Pro.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ProView {
    /// None until the store has said what it sells.
    pub plans: Option<Vec<PlanLine>>,
    pub stage: BuyingStage,
    pub buy: Offer,
    pub restore: Offer,
    pub retry: Offer,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PlanLine {
    pub plan: StorePlan,
    pub chosen: bool,
    pub choose: Offer,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum BuyingStage {
    Ready,
    /// The store's own sheet is up; what happens next is the store's to say.
    Buying,
    /// Taken but not finished: a parent's approval, or a bank's second
    /// factor. Buying again would be a second charge.
    AwaitingApproval,
    /// The store took the money and the service has not answered yet.
    Confirming,
    /// Bought, and the service has not taken it. The purchase is held.
    Unconfirmed(Unconfirmed),
    /// A restore found nothing bought with the store's account.
    NothingToRestore,
    /// The store would not, in its words.
    Failed(String),
    /// The account has Pro, bought here or anywhere else.
    Pro,
}

/// Why a purchase that went through has not become Pro.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Unconfirmed {
    /// The phone did not get through, or nobody is signed in to record it
    /// against.
    Unreachable,
    /// The service would not take it, in its words.
    Refused(String),
    /// The service took it, and the account still has no Pro: the store
    /// tells the service on its own as well, which can be minutes apart.
    SwitchingOn,
}

#[derive(Debug, Default)]
pub struct Buying {
    plans: Option<Vec<StorePlan>>,
    asked_plans: bool,
    monthly: bool,
    stage: Stage,
    /// Bought, and not yet taken by the service, oldest first.
    held: Vec<SignedPurchase>,
    /// The one with the service now, and for whom.
    recording: Option<(ProfileId, String)>,
    /// The account whose standing is being read again.
    refreshing: Option<ProfileId>,
}

#[derive(Debug, Default, Clone, PartialEq)]
enum Stage {
    #[default]
    Ready,
    Buying,
    AwaitingApproval,
    Confirming,
    Unconfirmed(Unconfirmed),
    NothingToRestore,
    Failed(String),
}

impl Buying {
    pub fn act(&mut self, act: BuyingAct, front: Option<&ProfileId>, cx: &mut Cx<'_>) {
        match act {
            BuyingAct::Choose { yearly } => {
                if !self.working() {
                    self.monthly = !yearly;
                }
            }
            BuyingAct::Buy => {
                if let Some(plan) = self.plan().filter(|_| !self.working()) {
                    cx.effect(Effect::Buy {
                        product: plan.product.clone(),
                    });
                    self.stage = Stage::Buying;
                }
            }
            BuyingAct::Restore => {
                if !self.working() {
                    cx.effect(Effect::RestorePurchases);
                    self.stage = Stage::Buying;
                }
            }
            BuyingAct::Retry => {
                if !matches!(self.stage, Stage::Unconfirmed(_)) {
                    return;
                }
                self.stage = Stage::Confirming;
                if self.held.is_empty()
                    && let Some(profile) = front
                {
                    self.refresh(profile.clone(), cx);
                }
            }
        }
    }

    fn plan(&self) -> Option<&StorePlan> {
        let plans = self.plans.as_deref().unwrap_or_default();
        let yearly = !self.monthly;
        plans
            .iter()
            .find(|plan| plan.yearly == yearly)
            .or(plans.first())
    }

    /// The store's sheet is up, or the service is being told.
    fn working(&self) -> bool {
        matches!(self.stage, Stage::Buying | Stage::Confirming)
    }

    fn refresh(&mut self, profile: ProfileId, cx: &mut Cx<'_>) {
        cx.effect(Effect::RefreshEntitlement {
            profile: profile.clone(),
        });
        self.refreshing = Some(profile);
    }

    /// `shown` is whether the page is on screen; purchases are recorded for
    /// `front`, the account in front.
    pub fn settle(&mut self, shown: bool, front: Option<&ProfileId>, cx: &mut Cx<'_>) {
        if shown && !self.asked_plans {
            cx.effect(Effect::StorePlans);
            self.asked_plans = true;
        }
        for news in cx.store_news() {
            match news {
                StoreNews::Plans(plans) => self.plans = Some(plans),
                StoreNews::Closed(words) | StoreNews::Failed(words) => {
                    self.stage = Stage::Failed(words);
                }
                StoreNews::Bought(purchase) => {
                    if !self.held.iter().any(|held| held.id == purchase.id) {
                        self.held.push(purchase);
                    }
                    self.stage = Stage::Confirming;
                }
                StoreNews::Cancelled => self.stage = Stage::Ready,
                StoreNews::Pending => self.stage = Stage::AwaitingApproval,
                StoreNews::NothingToRestore => self.stage = Stage::NothingToRestore,
            }
        }
        let ours = |call: &CloudCall| {
            matches!(
                call,
                CloudCall::RecordPurchase(..) | CloudCall::RefreshEntitlement(_)
            )
        };
        for (call, went) in cx.cloud_news(ours) {
            match call {
                CloudCall::RecordPurchase(profile, id) => {
                    self.recording = None;
                    match went {
                        CloudWent::Done => {
                            self.held.retain(|held| held.id != id);
                            cx.effect(Effect::FinishPurchase { id });
                            self.refresh(profile, cx);
                        }
                        went => self.stage = Stage::Unconfirmed(unconfirmed(went)),
                    }
                }
                CloudCall::RefreshEntitlement(profile) => {
                    if self.refreshing.as_ref() != Some(&profile) {
                        continue;
                    }
                    self.refreshing = None;
                    if self.stage == Stage::Confirming {
                        let pro = crate::accounts::profile(&profile, cx.told())
                            .is_some_and(|one| Standing::of(one) == Standing::Pro);
                        self.stage = match went {
                            _ if pro => Stage::Ready,
                            CloudWent::Done => Stage::Unconfirmed(Unconfirmed::SwitchingOn),
                            _ => Stage::Unconfirmed(Unconfirmed::Unreachable),
                        };
                    }
                }
                CloudCall::RegisterDevice(_) | CloudCall::RemoveDevice(_) => {}
            }
        }
        // One at a time, while the person waits for it or would retry it.
        let first = self.held.first();
        if self.recording.is_none()
            && self.stage == Stage::Confirming
            && let Some(purchase) = first
        {
            match front {
                Some(profile) => {
                    let purchase = purchase.clone();
                    self.recording = Some((profile.clone(), purchase.id.clone()));
                    cx.effect(Effect::RecordPurchase {
                        profile: profile.clone(),
                        purchase,
                    });
                }
                None => self.stage = Stage::Unconfirmed(Unconfirmed::Unreachable),
            }
        }
    }

    /// `pro` is whether the account in front has Pro.
    pub fn view(&self, pro: bool) -> ProView {
        let of = |act| Offer::Ready(Act::Buying(act));
        let chosen = self.plan().map(|plan| plan.product.clone());
        let stage = match &self.stage {
            _ if pro => BuyingStage::Pro,
            Stage::Ready => BuyingStage::Ready,
            Stage::Buying => BuyingStage::Buying,
            Stage::AwaitingApproval => BuyingStage::AwaitingApproval,
            Stage::Confirming => BuyingStage::Confirming,
            Stage::Unconfirmed(why) => BuyingStage::Unconfirmed(why.clone()),
            Stage::NothingToRestore => BuyingStage::NothingToRestore,
            Stage::Failed(words) => BuyingStage::Failed(words.clone()),
        };
        let busy = |offer| match () {
            _ if pro => Offer::Hidden,
            _ if self.working() => Offer::Disabled(Why::Working),
            _ => offer,
        };
        ProView {
            plans: self.plans.as_ref().map(|plans| {
                plans
                    .iter()
                    .map(|plan| PlanLine {
                        plan: plan.clone(),
                        chosen: chosen.as_ref() == Some(&plan.product),
                        choose: busy(of(BuyingAct::Choose {
                            yearly: plan.yearly,
                        })),
                    })
                    .collect()
            }),
            buy: match (self.plan(), &self.stage) {
                (None, _) => Offer::Hidden,
                // Bought already, or waiting on somebody's approval.
                (_, Stage::AwaitingApproval | Stage::Unconfirmed(_)) => Offer::Hidden,
                _ => busy(of(BuyingAct::Buy)),
            },
            restore: busy(of(BuyingAct::Restore)),
            retry: match &self.stage {
                Stage::Unconfirmed(_) if !pro => of(BuyingAct::Retry),
                _ => Offer::Hidden,
            },
            stage,
        }
    }
}

fn unconfirmed(went: CloudWent) -> Unconfirmed {
    match went {
        CloudWent::Refused(words) => Unconfirmed::Refused(words),
        CloudWent::Done | CloudWent::SignedOut | CloudWent::Unreached(_) => {
            Unconfirmed::Unreachable
        }
    }
}

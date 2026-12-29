use wire::ByteKey;

use super::activity::Activity;
use super::{ResetOf, SandboxCharges, Usage, UsageAct, UsageList, here};
use crate::kit::{Memo, ProfileId, Shared, Told};
use crate::{
    Act, ActivityBar, ActivityRange, ActivitySummary, AgentUse, ModelUse, Offer, ProviderPart,
    RepositoryUse, ResetRedeemed, ResetView, UsageAccount, UsedView,
};

/// The Usage page.
#[derive(Clone, Debug, PartialEq)]
pub struct UsagePage {
    /// The devices are still being listed, so no account is known.
    pub loading: bool,
    pub accounts: Vec<AccountLine>,
    /// The one nearest its limit, by its place in `accounts`.
    pub nearest: Option<u32>,
    /// What the companies the person's sandboxes run at charge; absent with none
    /// connected.
    pub sandboxes: Option<SandboxCharges>,
    /// The account whose own page is up.
    pub open: Option<AccountPage>,
    pub ranges: Vec<RangeLine>,
    /// What was used on every account over the range picked, as it was last
    /// answered; absent until it has been.
    pub activity: Option<Shared<ActivityPage>>,
    pub question: Option<RedeemQuestion>,
    /// Models, repositories and agents, in that order.
    pub lists: Vec<ListLine>,
}

/// Whether a list of what was used shows whole, and what shows it so.
#[derive(Clone, Debug, PartialEq)]
pub struct ListLine {
    pub list: UsageList,
    pub whole: bool,
    pub show_all: Offer,
}

impl UsagePage {
    /// What was used on the account open, or on every one.
    pub fn shown_activity(&self) -> Option<&Shared<ActivityPage>> {
        match &self.open {
            Some(open) => open.activity.as_ref(),
            None => self.activity.as_ref(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AccountLine {
    pub account: UsageAccount,
    pub open: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AccountPage {
    pub account: UsageAccount,
    pub resets: Vec<ResetLine>,
    /// What is becoming, or became, of a reset redeemed of it.
    pub redeem: Option<RedeemStanding>,
    /// What was used on it alone, absent until it has been answered.
    pub activity: Option<Shared<ActivityPage>>,
    pub close: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResetLine {
    pub reset: ResetView,
    pub redeem: Offer,
}

/// How redeeming a reset stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RedeemStanding {
    UnderWay,
    Came(ResetRedeemed),
    /// Its device was not heard from: it may have been redeemed. No more can
    /// be until what is left has been read.
    MayHave,
    /// It was not redeemed, and why, in the device's own words.
    Failed(String),
}

/// Whether to redeem a reset, with what is left of the account now. No
/// client lets the key that asked for it answer it.
#[derive(Clone, Debug, PartialEq)]
pub struct RedeemQuestion {
    pub account: UsageAccount,
    /// Absent once the account no longer lists it.
    pub reset: Option<ResetView>,
    pub yes: Offer,
    pub no: Offer,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RangeLine {
    pub range: ActivityRange,
    pub picked: bool,
    pub pick: Offer,
}

/// Whether anything was used, as far as anybody knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Summed {
    /// No device answered, so nobody knows.
    Unanswered,
    Nothing,
    Some,
}

/// What agents used over one range, on every account or on one.
/// Each list is most tokens first.
#[derive(Clone, Debug, PartialEq)]
pub struct ActivityPage {
    pub range: ActivityRange,
    pub summed: Summed,
    pub used: UsedView,
    pub bars: Vec<ActivityBar>,
    /// The chart's legend.
    pub providers: Vec<ProviderPart>,
    pub models: Vec<ModelUse>,
    pub repositories: Vec<RepositoryUse>,
    pub agents: Vec<AgentLine>,
    /// How many devices run agents.
    pub devices: u32,
    /// Those of them this leaves out, by name.
    pub missing: Vec<String>,
    /// It counts what sandboxes used, or would.
    pub sandboxes: bool,
}

impl ActivityPage {
    /// Whose work this is, where every device answered: "3 devices and their
    /// sandboxes". Nothing for somebody without sandboxes.
    pub fn whose(&self) -> Option<String> {
        if !self.sandboxes || !self.missing.is_empty() {
            return None;
        }
        Some(match self.devices {
            0 => "Your sandboxes".to_owned(),
            1 => "1 device and its sandboxes".to_owned(),
            devices => format!("{devices} devices and their sandboxes"),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentLine {
    pub used: AgentUse,
    /// Hidden for an agent that is no longer there.
    pub open: Offer,
}

/// What was used on every account, and on the open one.
#[derive(Debug)]
pub(super) struct Pages {
    all: Shared<ActivityPage>,
    open: Option<Shared<ActivityPage>>,
}

/// The pages built last, by the fleet, the answer and the account open.
pub(super) type Drawn = Memo<(u64, u64, Option<Vec<u8>>), Pages>;

impl Usage {
    pub fn view(&self, profile: &ProfileId, told: &Told) -> UsagePage {
        let of = |act| Offer::Ready(Act::Usage(ByteKey(profile.clone()), act));
        let left = self.accounts(profile, told);
        let accounts = left.iter().flat_map(|left| &left.accounts);
        let find = |key: &[u8]| accounts.clone().find(|account| account.key.0 == key);
        let redeem = |account: &UsageAccount, act: fn(ResetOf) -> UsageAct, reset: &str| {
            let reset = ResetOf {
                account: account.key.clone(),
                reset: reset.to_owned(),
            };
            match self.may_redeem(&account.key.0, profile, told) {
                Ok(_) => of(act(reset)),
                Err(why) => Offer::Disabled(why),
            }
        };
        let drawn = self.drawn(profile, told);
        let ranges = [
            ActivityRange::Today,
            ActivityRange::Week,
            ActivityRange::Month,
        ];
        UsagePage {
            loading: left.is_none(),
            accounts: accounts
                .clone()
                .map(|account| AccountLine {
                    account: account.clone(),
                    open: of(UsageAct::OpenAccount(account.key.clone())),
                })
                .collect(),
            sandboxes: self.charges(profile, told),
            nearest: left.as_ref().and_then(|left| left.nearest),
            open: (self.open.as_deref().and_then(find)).map(|account| AccountPage {
                account: account.clone(),
                resets: account
                    .resets
                    .iter()
                    .map(|reset| ResetLine {
                        reset: reset.clone(),
                        redeem: redeem(account, UsageAct::Redeem, &reset.id),
                    })
                    .collect(),
                redeem: self.standing(&account.key.0),
                activity: drawn.as_ref().and_then(|drawn| drawn.open.clone()),
                close: of(UsageAct::CloseAccount),
            }),
            ranges: ranges
                .map(|range| RangeLine {
                    range,
                    picked: range == self.range,
                    pick: of(UsageAct::Pick(range)),
                })
                .to_vec(),
            activity: drawn.as_ref().map(|drawn| drawn.all.clone()),
            lists: [
                UsageList::Models,
                UsageList::Repositories,
                UsageList::Agents,
            ]
            .map(|list| ListLine {
                list,
                whole: self.whole.contains(&list),
                show_all: of(UsageAct::ShowAll(list)),
            })
            .to_vec(),
            question: self.question.as_ref().and_then(|asked| {
                let account = find(&asked.account.0)?;
                let mut resets = account.resets.iter();
                Some(RedeemQuestion {
                    account: account.clone(),
                    reset: resets.find(|reset| reset.id == asked.reset).cloned(),
                    yes: redeem(account, UsageAct::Confirm, &asked.reset),
                    no: of(UsageAct::Cancel),
                })
            }),
        }
    }

    fn standing(&self, account: &[u8]) -> Option<RedeemStanding> {
        let under_way = self.redeeming.as_ref();
        if under_way.is_some_and(|under_way| under_way.account == account) {
            return Some(RedeemStanding::UnderWay);
        }
        Some(self.came.get(account)?.what.clone())
    }

    fn drawn(&self, profile: &ProfileId, told: &Told) -> Option<Shared<Pages>> {
        let answered = self
            .activity
            .get(&self.range)
            .and_then(Activity::answered)?;
        let fleet = told.fleet(profile).newest()?;
        let key = (told.fleet_revision(profile), answered.id, self.open.clone());
        Some(self.drawn.get(key, || {
            let all = crate::activity_view(
                fleet,
                here(fleet),
                self.range,
                answered.edges(),
                &answered.answers,
            );
            let page = |summary: ActivitySummary| {
                let ActivitySummary {
                    used,
                    bars,
                    providers,
                    models,
                    repositories,
                    agents,
                } = summary;
                let summed = if !agents.is_empty() {
                    Summed::Some
                } else if all.missing.len() == all.devices as usize {
                    Summed::Unanswered
                } else {
                    Summed::Nothing
                };
                let agents = agents.into_iter().map(|used| AgentLine {
                    open: match fleet.agent(&used.agent) {
                        Some(_) if !used.deleted => Offer::Ready(Act::Usage(
                            ByteKey(profile.clone()),
                            UsageAct::OpenAgent(used.agent.clone()),
                        )),
                        _ => Offer::Hidden,
                    },
                    used,
                });
                Shared::new(ActivityPage {
                    range: self.range,
                    summed,
                    used,
                    bars,
                    providers,
                    models,
                    repositories,
                    agents: agents.collect(),
                    devices: all.devices,
                    missing: all.missing.clone(),
                    sandboxes: all.sandboxes,
                })
            };
            let open = self.open.as_ref().map(|key| {
                let mut accounts = all.accounts.into_iter();
                let of = accounts.find(|of| of.key.0 == *key);
                page(of.map(|of| of.activity).unwrap_or_default())
            });
            Pages {
                all: page(all.all),
                open,
            }
        }))
    }
}
